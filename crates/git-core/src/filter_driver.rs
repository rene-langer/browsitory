//! Runs filter drivers from the user's own config (#1470): `filter.<name>.clean`, `.smudge`
//! and git's long-running `.process` protocol, as git runs them.
//!
//! [`register`] puts one filter into libgit2's process-wide registry for every `filter=<name>`
//! attribute (its `*` wildcard), at libgit2's driver priority: it runs after the CRLF and
//! `ident` filters on the way into the work tree and before them on the way into the
//! repository, as git orders a driver. So every write libgit2 makes for the app goes through
//! it: checkouts (switch, reset, discard, merge, cherry-pick, revert, rebase, stash apply,
//! clone, worktree add), staging (`Index::add_path`, blobs written with a path hint), the work
//! tree side of a status or diff, and libgit2's own stash. Its `check` passes a path through
//! untouched unless `external_filter::runnable` says the driver runs; the drivers it doesn't run
//! stay refused before anything is written (`external_filter`).
//!
//! What git does, kept here:
//!
//! - `process` wins over `clean` and `smudge`. Its process starts once and serves every file
//!   until it has been idle for [`IDLE`]; a process that lacks the capability passes the file
//!   through, as git does.
//! - `clean` and `smudge` run through `sh -c` (Git for Windows' `sh.exe` on Windows), `%f`
//!   replaced by the path, shell-quoted, and `%%` by `%`.
//! - The command runs in the work tree's top folder. A driver that fails (it exits
//!   unsuccessfully, answers `status=error` or `abort`, or breaks the protocol) passes the file
//!   through as it is and logs a warning, unless `filter.<name>.required` is set: then the
//!   operation fails with the driver's last lines of error output.
//!
//! A Git LFS driver (its `process`, else its `smudge`, command is `git-lfs`, see
//! `external_filter::is_git_lfs`) cleans through git-lfs, but Browsitory checks a pointer's
//! object out of the repository's LFS store (`<git common dir>/lfs/objects`) itself
//! ([`lfs_smudge`]): git-lfs's smudge would download a missing object, with the server, proxy,
//! TLS and credential settings of the repository's own config, and with `GIT_LFS_SKIP_SMUDGE`
//! it writes the pointer even of an object it has. An object that isn't in the store, or whose
//! content doesn't match its id, keeps its pointer, as `GIT_LFS_SKIP_SMUDGE=1 git checkout`
//! leaves it; content that isn't a canonical pointer (one with extensions too) is written as
//! it is. `lfs.storage` isn't read. Every driver still runs with `GIT_LFS_SKIP_SMUDGE=1`, so
//! one that wraps git-lfs never downloads either.
//!
//! Content goes through a spooled temporary file ([`SPOOL`] bytes in memory, then on disk), in
//! both directions, so a large file costs no more memory than libgit2's own reading of it.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::io::{BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use git2::{Binding, Repository};
use tempfile::SpooledTempFile;

use crate::external_filter::RunnableDriver;
use crate::process::TailBuffer;

/// libgit2's `git_writestream` (`git2/types.h`).
#[repr(C)]
struct RawStream {
    write: Option<unsafe extern "C" fn(*mut RawStream, *const c_char, usize) -> c_int>,
    close: Option<unsafe extern "C" fn(*mut RawStream) -> c_int>,
    free: Option<unsafe extern "C" fn(*mut RawStream)>,
}

/// libgit2's `git_filter` (`git2/sys/filter.h`, built without `GIT_DEPRECATE_HARD`), which git2
/// doesn't wrap.
#[repr(C)]
struct RawFilter {
    version: c_uint,
    attributes: *const c_char,
    initialize: Option<unsafe extern "C" fn(*mut RawFilter) -> c_int>,
    shutdown: Option<unsafe extern "C" fn(*mut RawFilter)>,
    check: Option<
        unsafe extern "C" fn(
            *mut RawFilter,
            *mut *mut c_void,
            *const c_void,
            *mut *const c_char,
        ) -> c_int,
    >,
    /// The buffered `apply` libgit2 still has; unused, so it calls `stream`.
    apply: *const c_void,
    stream: Option<
        unsafe extern "C" fn(
            *mut *mut RawStream,
            *mut RawFilter,
            *mut *mut c_void,
            *const c_void,
            *mut RawStream,
        ) -> c_int,
    >,
    cleanup: Option<unsafe extern "C" fn(*mut RawFilter, *mut c_void)>,
}

extern "C" {
    fn git_filter_register(name: *const c_char, filter: *mut RawFilter, priority: c_int) -> c_int;
    fn git_filter_source_repo(source: *const c_void) -> *mut c_void;
    fn git_filter_source_path(source: *const c_void) -> *const c_char;
    fn git_filter_source_mode(source: *const c_void) -> c_int;
}

const GIT_FILTER_VERSION: c_uint = 1;
/// `GIT_FILTER_DRIVER_PRIORITY`: after CRLF (0) and `ident` (100) into the work tree, before
/// them into the repository.
const DRIVER_PRIORITY: c_int = 200;
/// `GIT_FILTER_TO_WORKTREE`.
const TO_WORKTREE: c_int = 0;
const GIT_PASSTHROUGH: c_int = -30;

/// How long a `process` driver may wait for its next file before it is stopped.
const IDLE: Duration = Duration::from_secs(1);
/// What the spooled content keeps in memory before it moves to a temporary file.
const SPOOL: usize = 8 << 20;
/// What a driver's error output keeps for the message: its last lines.
const STDERR_LIMIT: usize = 16 << 10;
/// The longest pkt-line payload (65520 - 4).
const MAX_PACKET_DATA: usize = 65516;

/// Registers the filter once per process. libgit2 must be initialised before (any repository
/// opened, or `repo::configure_libgit2` called).
pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let filter = Box::leak(Box::new(RawFilter {
            version: GIT_FILTER_VERSION,
            attributes: c"filter=*".as_ptr(),
            initialize: None,
            shutdown: None,
            check: Some(check),
            apply: std::ptr::null(),
            stream: Some(stream),
            cleanup: Some(cleanup),
        }));
        // SAFETY: the name and attributes are NUL-terminated literals and the filter lives for
        // the rest of the process, as libgit2 requires.
        unsafe {
            git_filter_register(c"browsitory-driver".as_ptr(), filter, DRIVER_PRIORITY);
        }
    });
}

/// Which way a file goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    /// Into the repository: `clean`.
    Clean,
    /// Into the work tree: `smudge`.
    Smudge,
}

impl Direction {
    fn word(self) -> &'static str {
        match self {
            Direction::Clean => "clean",
            Direction::Smudge => "smudge",
        }
    }
}

/// What to run for one file.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Run {
    Process(String),
    Single(String),
    /// No command for this direction, but `required`: git fails.
    Missing,
    /// A Git LFS checkout, from the LFS store (this folder) without git-lfs; an object the
    /// store lacks is downloaded first (`lfs::fetch_for_checkout`).
    LfsSmudge(PathBuf),
}

/// One file's filtering, decided by `check`.
#[derive(Debug)]
struct Job {
    name: String,
    run: Run,
    required: bool,
    direction: Direction,
    path: String,
    workdir: PathBuf,
    /// The repository the file is filtered for, borrowed from libgit2 for the job's life: the
    /// source's repository outlives every filter stream of it.
    repo: *mut libgit2_sys::git_repository,
}

/// What `driver` runs for `direction`; `None` passes the file through. `lfs_store`: the
/// repository's LFS store, for a Git LFS checkout.
fn run_for(driver: &RunnableDriver, direction: Direction, lfs_store: &Path) -> Option<Run> {
    let smudge_program = driver.process.as_ref().or(driver.smudge.as_ref());
    if direction == Direction::Smudge
        && smudge_program
            .is_some_and(|command| crate::external_filter::is_git_lfs(command.as_bytes()))
    {
        return Some(Run::LfsSmudge(lfs_store.to_path_buf()));
    }
    if let Some(process) = &driver.process {
        return Some(Run::Process(process.clone()));
    }
    let single = match direction {
        Direction::Clean => &driver.clean,
        Direction::Smudge => &driver.smudge,
    };
    match single {
        Some(command) => Some(Run::Single(command.clone())),
        None if driver.required => Some(Run::Missing),
        None => None,
    }
}

/// libgit2's call for each path with a `filter` attribute, when it loads the filters for it.
unsafe extern "C" fn check(
    _filter: *mut RawFilter,
    payload: *mut *mut c_void,
    source: *const c_void,
    values: *mut *const c_char,
) -> c_int {
    let job = std::panic::catch_unwind(|| {
        // SAFETY: libgit2 passes one value per attribute the filter names (one here), a live
        // source whose repository outlives this call, and its path as NUL-terminated strings.
        let name = unsafe { *values };
        if name.is_null() {
            return None;
        }
        let name = unsafe { CStr::from_ptr(name) }.to_bytes();
        let path = unsafe { git_filter_source_path(source) };
        if path.is_null() {
            return None;
        }
        let path = unsafe { CStr::from_ptr(path) }
            .to_string_lossy()
            .into_owned();
        let direction = match unsafe { git_filter_source_mode(source) } {
            TO_WORKTREE => Direction::Smudge,
            _ => Direction::Clean,
        };
        let raw = unsafe { git_filter_source_repo(source) };
        // Borrowed, never freed here.
        let repo = std::mem::ManuallyDrop::new(unsafe { Repository::from_raw(raw.cast()) });
        job_for(&repo, name, path, direction)
    });
    match job {
        Ok(Some(job)) => {
            // SAFETY: libgit2 hands `cleanup` this pointer once the file is done.
            unsafe { *payload = Box::into_raw(Box::new(job)).cast() };
            0
        }
        _ => GIT_PASSTHROUGH,
    }
}

/// The job for `path` under the driver `name` in `repo`, when the driver runs and has
/// something to run for `direction`.
fn job_for(repo: &Repository, name: &[u8], path: String, direction: Direction) -> Option<Job> {
    let workdir = repo.workdir()?.to_path_buf();
    let config = crate::remote_url_includes::config(repo)
        .ok()?
        .snapshot()
        .ok()?;
    let driver = crate::external_filter::runnable(&config, name)?;
    let run = run_for(&driver, direction, &repo.commondir().join("lfs"))?;
    Some(Job {
        name: String::from_utf8_lossy(name).into_owned(),
        run,
        required: driver.required,
        direction,
        path,
        workdir,
        repo: git2::Binding::raw(repo),
    })
}

unsafe extern "C" fn cleanup(_filter: *mut RawFilter, payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `check` made this pointer from a `Box<Job>`; libgit2 hands it back once.
        drop(unsafe { Box::from_raw(payload.cast::<Job>()) });
    }
}

/// The stream libgit2 writes one file's content into; `parent` first, so a pointer to it is a
/// pointer to the whole.
#[repr(C)]
struct Stream {
    parent: RawStream,
    next: *mut RawStream,
    job: *const Job,
    input: Option<SpooledTempFile>,
    failed: bool,
}

unsafe extern "C" fn stream(
    out: *mut *mut RawStream,
    _filter: *mut RawFilter,
    payload: *mut *mut c_void,
    _source: *const c_void,
    next: *mut RawStream,
) -> c_int {
    // SAFETY: `payload` holds what `check` stored, alive until `cleanup`, after this stream.
    let job = unsafe { *payload }.cast::<Job>().cast_const();
    let stream = Box::new(Stream {
        parent: RawStream {
            write: Some(stream_write),
            close: Some(stream_close),
            free: Some(stream_free),
        },
        next,
        job,
        input: Some(SpooledTempFile::new(SPOOL)),
        failed: false,
    });
    // SAFETY: libgit2 frees it through `free`.
    unsafe { *out = Box::into_raw(stream).cast() };
    0
}

unsafe extern "C" fn stream_write(raw: *mut RawStream, buffer: *const c_char, len: usize) -> c_int {
    // SAFETY: `raw` is a `Stream` made by `stream`; libgit2 passes `len` readable bytes.
    let stream = unsafe { &mut *raw.cast::<Stream>() };
    let bytes = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), len) };
    let written = stream
        .input
        .as_mut()
        .is_some_and(|input| input.write_all(bytes).is_ok());
    if written {
        0
    } else {
        stream.failed = true;
        set_error("Browsitory could not keep a file's content for its filter driver");
        -1
    }
}

unsafe extern "C" fn stream_close(raw: *mut RawStream) -> c_int {
    // SAFETY: as in `stream_write`; `job` and `next` outlive the stream.
    let stream = unsafe { &mut *raw.cast::<Stream>() };
    let job = unsafe { &*stream.job };
    let next = stream.next;
    let input = stream.input.take();
    let result = if stream.failed {
        Err(())
    } else {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let input = input.ok_or(())?;
            filtered(job, input).map_err(|message| set_error(&message))
        }))
        .unwrap_or_else(|_| {
            set_error("Browsitory's filter driver support failed");
            Err(())
        })
    };
    let written = match result {
        Ok(mut output) => forward(next, &mut output),
        Err(()) => Err(()),
    };
    // SAFETY: `next` is libgit2's next stream, closed once, as libgit2's own streams do.
    let closed = unsafe { ((*next).close.expect("a close callback"))(next) };
    match written {
        Ok(()) => closed,
        Err(()) => -1,
    }
}

unsafe extern "C" fn stream_free(raw: *mut RawStream) {
    // SAFETY: `raw` came from `Box::into_raw` in `stream`; libgit2 frees it once.
    drop(unsafe { Box::from_raw(raw.cast::<Stream>()) });
}

/// Writes all of `content` (from its start) to libgit2's `next` stream.
fn forward(next: *mut RawStream, content: &mut SpooledTempFile) -> Result<(), ()> {
    content.rewind().map_err(|_| ())?;
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        let read = match content.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(()),
        };
        // SAFETY: `next` is a live libgit2 stream; the chunk is `read` initialised bytes.
        let code = unsafe {
            ((*next).write.expect("a write callback"))(next, chunk.as_ptr().cast(), read)
        };
        if code < 0 {
            return Err(());
        }
    }
}

fn set_error(message: &str) {
    let text = std::ffi::CString::new(message.replace('\0', " ")).unwrap_or_default();
    // SAFETY: a NUL-terminated message; libgit2 copies it into its thread's error.
    unsafe {
        libgit2_sys::git_error_set_str(libgit2_sys::GIT_ERROR_FILTER as c_int, text.as_ptr());
    }
}

/// The content libgit2 gets for `job`: the driver's output, or `input` as it is when the
/// driver failed and isn't required. `Err`: the message for a failed required driver.
fn filtered(job: &Job, mut input: SpooledTempFile) -> Result<SpooledTempFile, String> {
    input.rewind().map_err(|error| error.to_string())?;
    let (outcome, input) = match &job.run {
        Run::Single(command) => run_single(job, command, input),
        Run::Process(command) => run_process(job, command, input),
        Run::Missing => (
            Err(format!(
                "filter.{}.{} isn't set",
                job.name,
                job.direction.word()
            )),
            input,
        ),
        Run::LfsSmudge(store) => {
            let fetch = |oid: &str, size: u64, pointer: &[u8]| {
                // SAFETY: the job's repository, alive while libgit2 filters it; borrowed, never
                // freed here.
                let repo = std::mem::ManuallyDrop::new(unsafe { Repository::from_raw(job.repo) });
                crate::lfs::fetch_for_checkout(&repo, oid, size, &job.path, pointer)
            };
            (lfs_smudge(store, &mut input, &fetch), input)
        }
    };
    match outcome {
        Ok(output) => Ok(output),
        Err(reason) => {
            let message = format!(
                "'{}': the {} command of the '{}' filter failed: {reason}",
                job.path,
                job.direction.word(),
                job.name
            );
            if job.required {
                Err(message)
            } else {
                log::warn!("{message}; the file was used as it is");
                let mut input = input;
                input.rewind().map_err(|error| error.to_string())?;
                Ok(input)
            }
        }
    }
}

/// The content git-lfs's smudge writes for `input`: the object a canonical pointer names, from
/// `store`, when it is there with the pointer's size and id, or once
/// `fetch(oid, size, pointer)` downloaded it there; else `input` itself.
fn lfs_smudge(
    store: &Path,
    input: &mut SpooledTempFile,
    fetch: &dyn Fn(&str, u64, &[u8]) -> bool,
) -> Result<SpooledTempFile, String> {
    let as_is = |input: &mut SpooledTempFile| -> Result<SpooledTempFile, String> {
        let mut copy = SpooledTempFile::new(SPOOL);
        input.rewind().map_err(|error| error.to_string())?;
        std::io::copy(input, &mut copy).map_err(|error| error.to_string())?;
        Ok(copy)
    };
    let limit = crate::external_filter::MAX_POINTER_LEN;
    let mut head = Vec::with_capacity(limit + 1);
    (&mut *input)
        .take(limit as u64 + 1)
        .read_to_end(&mut head)
        .map_err(|error| error.to_string())?;
    let pointer = (head.len() <= limit)
        .then(|| crate::external_filter::canonical_pointer(&head))
        .flatten()
        .filter(|(oid, _)| is_object_id(oid));
    let Some((oid, size)) = pointer else {
        return as_is(input);
    };
    if let Some(output) = from_store(store, &oid, size)? {
        return Ok(output);
    }
    if fetch(&oid, size, &head) {
        if let Some(output) = from_store(store, &oid, size)? {
            return Ok(output);
        }
    }
    as_is(input)
}

/// The object `oid` from `store`, when it is there with `size` bytes and that SHA-256.
fn from_store(store: &Path, oid: &str, size: u64) -> Result<Option<SpooledTempFile>, String> {
    let path = store
        .join("objects")
        .join(&oid[..2])
        .join(&oid[2..4])
        .join(oid);
    let Ok(mut object) = std::fs::File::open(&path) else {
        return Ok(None);
    };
    if !object
        .metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() == size)
    {
        return Ok(None);
    }
    let mut output = HashingSpool {
        spool: SpooledTempFile::new(SPOOL),
        hash: <sha2::Sha256 as sha2::Digest>::new(),
    };
    // One byte past `size`: a file that grew since its length was read doesn't match.
    let copied = std::io::copy(&mut (&mut object).take(size + 1), &mut output)
        .map_err(|error| error.to_string())?;
    let digest: String = sha2::Digest::finalize(output.hash)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((copied == size && digest == oid).then_some(output.spool))
}

/// 64 lowercase hexadecimal digits: an id that names a file in the store, nothing else.
fn is_object_id(oid: &str) -> bool {
    oid.len() == 64
        && oid
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A spool that hashes what it keeps.
struct HashingSpool {
    spool: SpooledTempFile,
    hash: sha2::Sha256,
}

impl Write for HashingSpool {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.spool.write(buf)?;
        sha2::Digest::update(&mut self.hash, &buf[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.spool.flush()
    }
}

/// `sh -c <command>` in the work tree, with what every driver gets.
fn shell(command: &str, workdir: &Path) -> Result<Command, String> {
    #[cfg(unix)]
    let mut shell = Command::new("sh");
    #[cfg(windows)]
    let mut shell = Command::new(
        crate::process::find_sh()
            .ok_or("Browsitory could not find sh.exe (install Git for Windows) to run it")?,
    );
    shell.arg("-c").arg(command).current_dir(workdir);
    for key in crate::process::REPO_PINNING_ENV {
        shell.env_remove(key);
    }
    shell.env("GIT_LFS_SKIP_SMUDGE", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        shell.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(shell)
}

/// git's expansion of a `clean` or `smudge` command: `%f` is the path, shell-quoted, `%%` a
/// `%`; any other `%` stays.
fn expand(command: &str, path: &str) -> String {
    let mut expanded = String::with_capacity(command.len() + path.len());
    let mut rest = command;
    while let Some(at) = rest.find('%') {
        expanded.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(after) = after.strip_prefix('f') {
            expanded.push_str(&sq_quote(path));
            rest = after;
        } else if let Some(after) = after.strip_prefix('%') {
            expanded.push('%');
            rest = after;
        } else {
            expanded.push('%');
            rest = after;
        }
    }
    expanded.push_str(rest);
    expanded
}

/// git's `sq_quote_buf`: in single quotes, a `'` or `!` closed out and escaped.
fn sq_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        if c == '\'' || c == '!' {
            quoted.push('\'');
            quoted.push('\\');
            quoted.push(c);
            quoted.push('\'');
        } else {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

type Outcome = (Result<SpooledTempFile, String>, SpooledTempFile);

/// Runs a `clean` or `smudge` command on `input`: written to its stdin from a thread of its
/// own while its stdout is read, so neither side can block the other.
fn run_single(job: &Job, command: &str, input: SpooledTempFile) -> Outcome {
    let mut shell = match shell(&expand(command, &job.path), &job.workdir) {
        Ok(shell) => shell,
        Err(error) => return (Err(error), input),
    };
    shell
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match crate::process::spawn_retrying(&mut shell) {
        Ok(child) => child,
        Err(error) => return (Err(format!("it could not start ({error})")), input),
    };
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let errors = stderr.map(|stderr| crate::process::drain_tail(stderr, STDERR_LIMIT));
    let writer = std::thread::spawn(move || {
        let mut input = input;
        if let Some(mut stdin) = stdin {
            // A command that exits without reading all of it is judged by its exit status.
            let _ = std::io::copy(&mut input, &mut stdin);
        }
        input
    });
    let mut output = SpooledTempFile::new(SPOOL);
    let copied = match stdout {
        Some(mut stdout) => std::io::copy(&mut stdout, &mut output).map(|_| ()),
        None => Ok(()),
    };
    let status = child.wait();
    let input = writer
        .join()
        .unwrap_or_else(|_| SpooledTempFile::new(SPOOL));
    let errors = errors.map(|(tail, handle)| {
        let _ = handle.join();
        error_lines(&tail)
    });
    let outcome = match (status, copied) {
        (Ok(status), Ok(())) if status.success() => Ok(output),
        (Ok(status), _) => Err(format!(
            "it exited with {status}: {}",
            errors.unwrap_or_default()
        )),
        (Err(error), _) => Err(error.to_string()),
    };
    (outcome, input)
}

fn error_lines(tail: &Mutex<TailBuffer>) -> String {
    let tail = tail.lock().unwrap_or_else(|error| error.into_inner());
    crate::process::tail_text(tail.tail_bytes())
}

/// A running `process` driver.
struct Running {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    errors: Arc<Mutex<TailBuffer>>,
    clean: bool,
    smudge: bool,
}

/// Which running driver serves a file: its command in its work tree.
type Key = (String, PathBuf);

/// Idle `process` drivers, each with when it was last used.
static POOL: Mutex<Vec<(Key, Instant, Running)>> = Mutex::new(Vec::new());
/// Whether the thread that stops idle drivers runs.
static REAPING: Mutex<bool> = Mutex::new(false);

fn pool() -> std::sync::MutexGuard<'static, Vec<(Key, Instant, Running)>> {
    POOL.lock().unwrap_or_else(|error| error.into_inner())
}

/// Hands a driver back for the next file, and makes sure idle ones are stopped.
fn give_back(key: Key, running: Running) {
    pool().push((key, Instant::now(), running));
    let mut reaping = REAPING.lock().unwrap_or_else(|error| error.into_inner());
    if *reaping {
        return;
    }
    let started = std::thread::Builder::new()
        .name("filter-driver-reaper".into())
        .spawn(reap)
        .is_ok();
    *reaping = started;
}

/// Stops each driver idle for [`IDLE`]; ends once none is left.
fn reap() {
    loop {
        std::thread::sleep(IDLE / 2);
        let idle: Vec<Running> = {
            let mut pool = pool();
            let (idle, busy): (Vec<_>, Vec<_>) = std::mem::take(&mut *pool)
                .into_iter()
                .partition(|(_, since, _)| since.elapsed() >= IDLE);
            *pool = busy;
            idle.into_iter().map(|(_, _, running)| running).collect()
        };
        for running in idle {
            stop(running);
        }
        let mut reaping = REAPING.lock().unwrap_or_else(|error| error.into_inner());
        if pool().is_empty() {
            *reaping = false;
            return;
        }
    }
}

/// Closes a driver's stdin, which ends it; one that doesn't end soon is killed. Always reaped.
fn stop(running: Running) {
    let Running {
        mut child, stdin, ..
    } = running;
    drop(stdin);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A pkt-line read: data, or a flush packet.
#[derive(Debug, PartialEq, Eq)]
enum Packet {
    Data(Vec<u8>),
    Flush,
}

fn read_packet(reader: &mut impl Read) -> std::io::Result<Packet> {
    let mut length = [0u8; 4];
    reader.read_exact(&mut length)?;
    let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid pkt-line");
    let text = std::str::from_utf8(&length).map_err(|_| invalid())?;
    let length = usize::from_str_radix(text, 16).map_err(|_| invalid())?;
    match length {
        0 => Ok(Packet::Flush),
        1..=4 => Err(invalid()),
        _ => {
            let mut data = vec![0u8; length - 4];
            reader.read_exact(&mut data)?;
            Ok(Packet::Data(data))
        }
    }
}

fn write_packet(writer: &mut impl Write, data: &[u8]) -> std::io::Result<()> {
    write!(writer, "{:04x}", data.len() + 4)?;
    writer.write_all(data)
}

fn write_flush(writer: &mut impl Write) -> std::io::Result<()> {
    writer.write_all(b"0000")
}

/// The text lines up to a flush packet, each without its trailing newline.
fn read_lines(reader: &mut impl Read) -> std::io::Result<Vec<String>> {
    let mut lines = Vec::new();
    loop {
        match read_packet(reader)? {
            Packet::Flush => return Ok(lines),
            Packet::Data(data) => {
                let text = String::from_utf8_lossy(&data);
                lines.push(text.strip_suffix('\n').unwrap_or(&text).to_string());
            }
        }
    }
}

/// The last `status=` of `lines`, if any.
fn status_of(lines: &[String]) -> Option<&str> {
    lines
        .iter()
        .rev()
        .find_map(|line| line.strip_prefix("status="))
}

/// Starts `command` and runs git's handshake (version 2, `clean` and `smudge` asked for).
fn start(command: &str, workdir: &Path) -> Result<Running, String> {
    let mut shell = shell(command, workdir)?;
    shell
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = crate::process::spawn_retrying(&mut shell)
        .map_err(|error| format!("it could not start ({error})"))?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
        crate::process::kill_process_tree(&mut child);
        return Err("it could not start".into());
    };
    let errors = match stderr {
        Some(stderr) => crate::process::drain_tail(stderr, STDERR_LIMIT).0,
        None => Arc::new(Mutex::new(TailBuffer::new(STDERR_LIMIT))),
    };
    let mut running = Running {
        child,
        stdin,
        stdout: BufReader::new(stdout),
        errors,
        clean: false,
        smudge: false,
    };
    match handshake(&mut running) {
        Ok(()) => Ok(running),
        Err(error) => {
            let message = format!("{error}: {}", error_lines(&running.errors));
            stop(running);
            Err(message)
        }
    }
}

fn handshake(running: &mut Running) -> std::io::Result<()> {
    let protocol = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, what);
    let stdin = &mut running.stdin;
    write_packet(stdin, b"git-filter-client\n")?;
    write_packet(stdin, b"version=2\n")?;
    write_flush(stdin)?;
    stdin.flush()?;
    let welcome = read_lines(&mut running.stdout)?;
    if welcome.first().map(String::as_str) != Some("git-filter-server")
        || !welcome.iter().any(|line| line == "version=2")
    {
        return Err(protocol("it doesn't speak git's filter protocol version 2"));
    }
    write_packet(&mut running.stdin, b"capability=clean\n")?;
    write_packet(&mut running.stdin, b"capability=smudge\n")?;
    write_flush(&mut running.stdin)?;
    running.stdin.flush()?;
    for line in read_lines(&mut running.stdout)? {
        match line.as_str() {
            "capability=clean" => running.clean = true,
            "capability=smudge" => running.smudge = true,
            _ => {}
        }
    }
    Ok(())
}

/// What a `process` driver answered for one file.
enum Answer {
    Done(SpooledTempFile),
    /// `status=error` (or anything but `success`): this file failed.
    Error(String),
    /// `status=abort`: this file failed, and the driver takes no more of this direction.
    Abort,
}

/// Sends one file to a running driver and reads its answer.
fn exchange(
    running: &mut Running,
    direction: Direction,
    path: &str,
    input: &mut SpooledTempFile,
) -> std::io::Result<Answer> {
    let stdin = &mut running.stdin;
    write_packet(stdin, format!("command={}\n", direction.word()).as_bytes())?;
    write_packet(stdin, format!("pathname={path}\n").as_bytes())?;
    write_flush(stdin)?;
    let mut chunk = vec![0u8; MAX_PACKET_DATA];
    loop {
        let read = input.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        write_packet(stdin, &chunk[..read])?;
    }
    write_flush(stdin)?;
    stdin.flush()?;
    let first = read_lines(&mut running.stdout)?;
    match status_of(&first) {
        Some("success") => {}
        Some("abort") => return Ok(Answer::Abort),
        other => {
            return Ok(Answer::Error(format!(
                "it answered status={}",
                other.unwrap_or("")
            )))
        }
    }
    let mut output = SpooledTempFile::new(SPOOL);
    loop {
        match read_packet(&mut running.stdout)? {
            Packet::Flush => break,
            Packet::Data(data) => output.write_all(&data)?,
        }
    }
    // An empty list keeps `success`.
    let last = read_lines(&mut running.stdout)?;
    Ok(match status_of(&last) {
        None | Some("success") => Answer::Done(output),
        Some("abort") => Answer::Abort,
        Some(other) => Answer::Error(format!("it answered status={other}")),
    })
}

/// Runs one file through the `process` driver `command`: an idle one for the same command and
/// work tree, else a new one.
fn run_process(job: &Job, command: &str, mut input: SpooledTempFile) -> Outcome {
    let key: Key = (command.to_string(), job.workdir.clone());
    let idle = {
        let mut pool = pool();
        pool.iter()
            .position(|(known, _, _)| *known == key)
            .map(|at| pool.swap_remove(at).2)
    };
    let mut running = match idle {
        Some(running) => running,
        None => match start(command, &job.workdir) {
            Ok(running) => running,
            Err(error) => return (Err(error), input),
        },
    };
    let capable = match job.direction {
        Direction::Clean => running.clean,
        Direction::Smudge => running.smudge,
    };
    if !capable {
        // git passes a file through when the driver lacks the capability, required or not.
        give_back(key, running);
        let mut output = input;
        let outcome = output.rewind().map(|()| output).map_err(|e| e.to_string());
        return (outcome, SpooledTempFile::new(0));
    }
    let answer = exchange(&mut running, job.direction, &job.path, &mut input);
    let outcome = match answer {
        Ok(Answer::Done(output)) => {
            give_back(key, running);
            Ok(output)
        }
        Ok(Answer::Error(reason)) => {
            give_back(key, running);
            Err(reason)
        }
        Ok(Answer::Abort) => {
            match job.direction {
                Direction::Clean => running.clean = false,
                Direction::Smudge => running.smudge = false,
            }
            give_back(key, running);
            Err("it answered status=abort".into())
        }
        Err(error) => {
            let message = format!("{error}: {}", error_lines(&running.errors));
            stop(running);
            Err(message)
        }
    };
    (outcome, input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_gets_the_path_quoted_for_each_percent_f() {
        assert_eq!(
            expand("tool --path %f -x %f", "a b.txt"),
            "tool --path 'a b.txt' -x 'a b.txt'"
        );
        assert_eq!(expand("tool %% %d %", "p"), "tool % %d %");
        assert_eq!(expand("tool", "p"), "tool");
    }

    #[test]
    fn quoting_closes_out_a_quote_and_an_exclamation_mark() {
        assert_eq!(sq_quote("it's"), r"'it'\''s'");
        assert_eq!(sq_quote("a!b"), r"'a'\!'b'");
        assert_eq!(sq_quote(""), "''");
    }

    #[test]
    fn a_driver_with_a_process_runs_it_in_both_directions() {
        let driver = RunnableDriver {
            process: Some("p".into()),
            clean: Some("c".into()),
            smudge: Some("s".into()),
            required: false,
        };
        assert_eq!(
            run_for(&driver, Direction::Clean, Path::new("lfs")),
            Some(Run::Process("p".into()))
        );
        assert_eq!(
            run_for(&driver, Direction::Smudge, Path::new("lfs")),
            Some(Run::Process("p".into()))
        );
    }

    #[test]
    fn a_missing_command_passes_through_unless_required() {
        let mut driver = RunnableDriver {
            process: None,
            clean: Some("c".into()),
            smudge: None,
            required: false,
        };
        assert_eq!(
            run_for(&driver, Direction::Clean, Path::new("lfs")),
            Some(Run::Single("c".into()))
        );
        assert_eq!(run_for(&driver, Direction::Smudge, Path::new("lfs")), None);
        driver.required = true;
        assert_eq!(
            run_for(&driver, Direction::Smudge, Path::new("lfs")),
            Some(Run::Missing)
        );
    }

    #[test]
    fn a_git_lfs_driver_checks_out_from_the_store_and_cleans_through_git_lfs() {
        let driver = RunnableDriver {
            process: Some("/usr/bin/git-lfs filter-process".into()),
            clean: None,
            smudge: None,
            required: true,
        };
        let store = Path::new("store");
        assert_eq!(
            run_for(&driver, Direction::Smudge, store),
            Some(Run::LfsSmudge(store.to_path_buf()))
        );
        assert_eq!(
            run_for(&driver, Direction::Clean, store),
            Some(Run::Process("/usr/bin/git-lfs filter-process".into()))
        );
        let single = RunnableDriver {
            process: None,
            clean: Some("git-lfs clean -- %f".into()),
            smudge: Some("git-lfs smudge -- %f".into()),
            required: true,
        };
        assert_eq!(
            run_for(&single, Direction::Smudge, store),
            Some(Run::LfsSmudge(store.to_path_buf()))
        );
    }

    #[test]
    fn only_64_lowercase_hex_digits_are_an_object_id() {
        assert!(is_object_id(&"0123456789abcdef".repeat(4)));
        assert!(!is_object_id(&"0123456789ABCDEF".repeat(4)));
        assert!(!is_object_id(&"0".repeat(63)));
        assert!(!is_object_id(&format!("../{}", "0".repeat(61))));
        assert!(!is_object_id(&"g".repeat(64)));
    }

    #[test]
    fn packets_round_trip_and_a_flush_ends_a_list() {
        let mut wire = Vec::new();
        write_packet(&mut wire, b"status=success\n").unwrap();
        write_packet(&mut wire, b"x").unwrap();
        write_flush(&mut wire).unwrap();
        assert_eq!(&wire[..4], b"0013");
        let mut reader = &wire[..];
        assert_eq!(
            read_lines(&mut reader).unwrap(),
            vec!["status=success".to_string(), "x".to_string()]
        );
        assert!(reader.is_empty());
    }

    #[test]
    fn a_length_below_five_other_than_a_flush_is_invalid() {
        for bad in [&b"0001"[..], b"0004", b"zzzz"] {
            let mut reader = bad;
            assert!(read_packet(&mut reader).is_err(), "{bad:?}");
        }
        let mut reader = &b"0000"[..];
        assert_eq!(read_packet(&mut reader).unwrap(), Packet::Flush);
    }

    #[test]
    fn the_last_status_counts() {
        let lines = vec!["status=success".to_string(), "status=error".to_string()];
        assert_eq!(status_of(&lines), Some("error"));
        assert_eq!(status_of(&[]), None);
    }
}
