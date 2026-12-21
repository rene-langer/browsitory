//! SSH remotes through an SSH program the user picks in Preferences (#1264), such as OpenSSH's
//! `ssh` or PuTTY's `plink`, so `~/.ssh/config`, ProxyJump, hardware keys and the program's own
//! known-hosts handling apply. Without one, libgit2's built-in transport (libssh2) handles SSH
//! remotes, as before.
//!
//! `register` (from `repo::configure_libgit2`) puts a transport factory in front of libgit2's
//! `ssh://`, `ssh+git://` and `git+ssh://` (libgit2 also uses the `ssh://` entry for scp-like
//! `host:path` URLs). On each connection the factory asks the source the hosts install
//! (`set_program_source`): no program gives libgit2's own SSH subtransport, exactly what libgit2
//! picks without the registration; a program gives `ProgramSubtransport`, which starts it with
//! an argv array, never through a shell. A program that can't be found, or a setting that can't
//! be read, fails the connection: it never falls back to the built-in transport. `core.sshCommand`,
//! `GIT_SSH_COMMAND` and `GIT_SSH` are never read (see `docs/ARCHITECTURE.md`).

use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use libgit2_sys as raw;
use url::Url;

use crate::process::{self, TailBuffer, DRAIN_GRACE, POLL_INTERVAL, REPO_PINNING_ENV};

/// How the program takes its options: OpenSSH's (`-p PORT`), or PuTTY's (`-P PORT`, `-batch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshStyle {
    OpenSsh,
    Plink,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshProgram {
    pub path: PathBuf,
    pub style: SshStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoteService {
    UploadPack,
    ReceivePack,
    /// Git LFS's `git-lfs-authenticate <path> <operation>` (#1470).
    LfsAuthenticate(&'static str),
}

const STDERR_LIMIT: usize = 64 << 10;
const READ_CHUNK: usize = 64 << 10;

/// The style git would pick from the program's file name: `plink` and `tortoiseplink` (any case,
/// `.exe` optional) are PuTTY's; anything else takes OpenSSH's options.
pub fn style_of(program: &str) -> SshStyle {
    let name = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    if matches!(stem, "plink" | "tortoiseplink") {
        SshStyle::Plink
    } else {
        SshStyle::OpenSsh
    }
}

/// The program `setting` names: an absolute path, or a bare name found in an absolute `PATH`
/// entry (`process::find_program`), so the current folder or a work tree can never supply it.
pub fn resolve_ssh_program(setting: &str) -> Result<SshProgram, String> {
    let setting = setting.trim();
    if setting.chars().any(char::is_control) {
        return Err("The SSH program contains a control character.".to_string());
    }
    let path = process::find_program(setting).ok_or_else(|| {
        format!(
            "Couldn't find the SSH program '{setting}'. Use an absolute path, or the name of a \
             program on PATH."
        )
    })?;
    Ok(SshProgram {
        path,
        style: style_of(setting),
    })
}

/// Whether the hosts may save `setting`: unset or blank (the built-in transport), or a program
/// `resolve_ssh_program` finds.
pub fn check_ssh_program(setting: Option<&str>) -> Result<(), String> {
    match setting.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(()),
        Some(setting) => resolve_ssh_program(setting).map(drop),
    }
}

type ProgramSource = Box<dyn Fn() -> Result<Option<String>, String> + Send + Sync>;

static SOURCE: OnceLock<ProgramSource> = OnceLock::new();

/// Where each SSH connection reads the program setting: `Ok(None)` (or blank) for the built-in
/// transport. The hosts read `config.toml` here, so a change applies to the next connection in
/// every running window. Only the first call counts (`false` for later ones); without one every
/// SSH remote uses the built-in transport.
pub fn set_program_source<F>(source: F) -> bool
where
    F: Fn() -> Result<Option<String>, String> + Send + Sync + 'static,
{
    SOURCE.set(Box::new(source)).is_ok()
}

thread_local! {
    static NO_PROMPTS: Cell<bool> = const { Cell::new(false) };
}

/// While alive, programs started for SSH connections on this thread may not ask the user for
/// anything (the background fetch): OpenSSH gets `BatchMode=yes`, and `SSH_ASKPASS_REQUIRE=never`.
pub(crate) struct NoPrompts {
    previous: bool,
}

impl NoPrompts {
    pub(crate) fn enter() -> Self {
        Self {
            previous: NO_PROMPTS.with(|flag| flag.replace(true)),
        }
    }
}

impl Drop for NoPrompts {
    fn drop(&mut self) {
        NO_PROMPTS.with(|flag| flag.set(self.previous));
    }
}

/// Whether a program or SSH connection started on this thread may ask the user for anything
/// or leave something for them to answer: not inside [`NoPrompts`] (the background fetch).
pub(crate) fn prompts_allowed() -> bool {
    !NO_PROMPTS.with(Cell::get)
}

/// The program for a new SSH connection, `None` for the built-in transport.
pub(crate) fn chosen_program() -> Result<Option<SshProgram>, String> {
    let Some(source) = SOURCE.get() else {
        return Ok(None);
    };
    let setting =
        source().map_err(|error| format!("Couldn't read the SSH program setting: {error}"))?;
    match setting.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(setting) => resolve_ssh_program(setting).map(Some).map_err(|error| {
            format!("{error} Change it in Preferences → External tools → SSH program.")
        }),
    }
}

/// libgit2's server timeout (#1064), which the program's reads and writes honour too; `None`
/// when it is off.
fn server_timeout() -> Option<Duration> {
    // SAFETY: reads one integer libgit2 sets only at startup (`repo::configure_libgit2`).
    let millis = unsafe { git2::opts::get_server_timeout_in_milliseconds() }.unwrap_or(0);
    u64::try_from(millis)
        .ok()
        .filter(|&millis| millis > 0)
        .map(Duration::from_millis)
}

/// Where an SSH remote URL points.
#[derive(Debug)]
pub(crate) struct Target {
    pub(crate) user: Option<String>,
    pub(crate) host: String,
    pub(crate) port: Option<u16>,
    pub(crate) path: String,
}

/// Reads `ssh://`, `ssh+git://`, `git+ssh://` and scp-like `[user@]host:path` URLs (the host
/// may be `[bracketed]`), as libgit2's own SSH transport does.
pub(crate) fn parse_target(url: &str) -> Result<Target, String> {
    let lower = url.to_ascii_lowercase();
    if ["ssh://", "ssh+git://", "git+ssh://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        let parsed = Url::parse(url)
            .map_err(|error| format!("Couldn't read the SSH remote's URL: {error}"))?;
        let host = match parsed.host() {
            Some(url::Host::Ipv6(address)) => address.to_string(),
            Some(host) => host.to_string(),
            None => String::new(),
        };
        let user = Some(percent_decode(parsed.username())).filter(|user| !user.is_empty());
        let mut path = percent_decode(parsed.path());
        if path.starts_with("/~") {
            path.remove(0);
        }
        return Ok(Target {
            user,
            host,
            port: parsed.port(),
            path,
        });
    }
    let (user, rest) = match url.split_once('@') {
        Some((user, rest)) if !user.contains(':') => (Some(user.to_string()), rest),
        _ => (None, url),
    };
    let (host, path) = match rest.strip_prefix('[') {
        Some(bracketed) => {
            let (host, after) = bracketed
                .split_once(']')
                .ok_or("The SSH remote's URL has an unclosed '['.")?;
            let path = after
                .strip_prefix(':')
                .ok_or("The SSH remote's URL has no ':' after its host.")?;
            (host, path)
        }
        None => rest
            .split_once(':')
            .ok_or("The SSH remote's URL has no ':' after its host.")?,
    };
    Ok(Target {
        user,
        host: host.to_string(),
        port: None,
        path: path.to_string(),
    })
}

fn percent_decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    // Each step consumes at least one byte of `rest`, so the loop always ends.
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let hex = tail
            .get(..2)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (first, hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                rest = &tail[2..];
            }
            _ => {
                out.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `text` in single quotes for the remote shell, as git's `sq_quote`: `'` and `!` leave the
/// quotes, escaped.
fn sq_quote(text: &str) -> String {
    let mut quoted = String::from("'");
    for c in text.chars() {
        match c {
            '\'' => quoted.push_str(r"'\''"),
            '!' => quoted.push_str(r"'\!'"),
            c => quoted.push(c),
        }
    }
    quoted.push('\'');
    quoted
}

/// The program's arguments for `service` on `url`, as git builds them: options, `[user@]host`,
/// then the remote command. A user, host or path starting with `-` is refused, as git does
/// (CVE-2017-1000117): the program would read it as an option.
pub(crate) fn ssh_args(
    style: SshStyle,
    url: &str,
    service: RemoteService,
    batch: bool,
) -> Result<Vec<String>, String> {
    let target = parse_target(url)?;
    if target.host.is_empty() {
        return Err("The SSH remote's URL names no host.".to_string());
    }
    for (what, value) in [
        ("user name", target.user.as_deref().unwrap_or("")),
        ("host", &target.host),
        ("path", &target.path),
    ] {
        if value.starts_with('-') {
            return Err(format!(
                "The SSH remote's {what} '{value}' looks like an option, so Browsitory doesn't \
                 pass it to the SSH program."
            ));
        }
    }
    let mut args: Vec<String> = Vec::new();
    let port = target.port.map(|port| port.to_string());
    match style {
        SshStyle::OpenSsh => {
            if batch {
                args.extend(["-o".to_string(), "BatchMode=yes".to_string()]);
            }
            if let Some(port) = port {
                args.extend(["-p".to_string(), port]);
            }
        }
        SshStyle::Plink => {
            // Always: without a console a prompt would wait forever.
            args.push("-batch".to_string());
            if let Some(port) = port {
                args.extend(["-P".to_string(), port]);
            }
        }
    }
    args.push(match &target.user {
        Some(user) => format!("{user}@{}", target.host),
        None => target.host.clone(),
    });
    args.push(remote_command(service, &target.path));
    Ok(args)
}

/// The command the server runs for `service` on the repository at `path`, as git and git-lfs
/// send it: git quotes the path; git-lfs sends it as it is, so it is quoted only when it holds
/// something a shell would read.
fn remote_command(service: RemoteService, path: &str) -> String {
    match service {
        RemoteService::UploadPack => format!("git-upload-pack {}", sq_quote(path)),
        RemoteService::ReceivePack => format!("git-receive-pack {}", sq_quote(path)),
        RemoteService::LfsAuthenticate(operation) => {
            let plain = !path.is_empty()
                && path
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"/._~-+@:,=".contains(&byte));
            let path = if plain {
                path.to_string()
            } else {
                sq_quote(path)
            };
            format!("git-lfs-authenticate {path} {operation}")
        }
    }
}

/// Runs `service` (a command that answers and exits, `git-lfs-authenticate`) on the server of
/// the SSH remote `url`, through the SSH program the user picked or the built-in transport
/// (`ssh_exec`, signing in with `credentials`); its standard output.
pub(crate) fn run_command(
    url: &str,
    service: RemoteService,
    credentials: &mut dyn crate::remote::CredentialProvider,
) -> Result<Vec<u8>, String> {
    let target = parse_target(url)?;
    match chosen_program()? {
        None => crate::ssh_exec::run(url, &remote_command(service, &target.path), credentials),
        Some(program) => {
            let batch = !prompts_allowed();
            let args = ssh_args(program.style, url, service, batch)?;
            let mut session = Session::start(&program.path, &args, batch, server_timeout())?;
            let mut output = Vec::new();
            let mut buffer = [0u8; 8192];
            loop {
                let read = session.read(&mut buffer)?;
                if read == 0 {
                    return Ok(output);
                }
                output.extend_from_slice(&buffer[..read]);
                if output.len() > 1 << 20 {
                    return Err("The SSH program's answer is too long.".to_string());
                }
            }
        }
    }
}

fn seconds(duration: Duration) -> String {
    let seconds = duration.as_secs_f64();
    if seconds.fract() == 0.0 {
        format!("{seconds:.0}")
    } else {
        format!("{seconds}")
    }
}

/// One run of the program: the pack protocol goes through its stdin and stdout, each on its own
/// thread so a read or a write that gets nothing for `timeout` can stop it.
pub(crate) struct Session {
    child: Child,
    program: PathBuf,
    input: Option<Sender<Vec<u8>>>,
    written: Receiver<std::io::Result<()>>,
    chunks: Receiver<std::io::Result<Vec<u8>>>,
    pending: Vec<u8>,
    offset: usize,
    at_end: bool,
    failure: Option<String>,
    stderr: Arc<Mutex<TailBuffer>>,
    stderr_thread: JoinHandle<()>,
    timeout: Option<Duration>,
}

impl Session {
    /// Starts `program args…`, with no shell, no terminal (Unix: its own session) and no console
    /// window (Windows), without the variables that pin git to one repository. `batch` also
    /// sets `SSH_ASKPASS_REQUIRE=never`.
    pub(crate) fn start(
        program: &Path,
        args: &[String],
        batch: bool,
        timeout: Option<Duration>,
    ) -> Result<Session, String> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for key in REPO_PINNING_ENV {
            command.env_remove(key);
        }
        if batch {
            command.env("SSH_ASKPASS_REQUIRE", "never");
        }
        process::detach(&mut command);
        let mut child = process::spawn_retrying(&mut command).map_err(|error| {
            format!(
                "Couldn't start the SSH program {}: {error}",
                program.display()
            )
        })?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            process::kill_process_tree(&mut child);
            return Err(format!(
                "Couldn't connect to the SSH program {}.",
                program.display()
            ));
        };
        let (stderr, stderr_thread) = process::drain_tail(stderr, STDERR_LIMIT);
        let (chunks_tx, chunks) = mpsc::sync_channel(4);
        std::thread::spawn(move || read_chunks(stdout, chunks_tx));
        let (input, input_rx) = mpsc::channel();
        let (written_tx, written) = mpsc::channel();
        std::thread::spawn(move || write_chunks(stdin, input_rx, written_tx));
        Ok(Session {
            child,
            program: program.to_path_buf(),
            input: Some(input),
            written,
            chunks,
            pending: Vec::new(),
            offset: 0,
            at_end: false,
            failure: None,
            stderr,
            stderr_thread,
            timeout,
        })
    }

    pub(crate) fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        if self.offset == self.pending.len() && !self.at_end {
            let next = match self.timeout {
                Some(timeout) => self.chunks.recv_timeout(timeout),
                None => self
                    .chunks
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Ok(chunk)) if !chunk.is_empty() => {
                    self.pending = chunk;
                    self.offset = 0;
                }
                Ok(Ok(_)) | Err(RecvTimeoutError::Disconnected) => self.at_end = true,
                Ok(Err(error)) => {
                    return Err(self.fail(format!(
                        "Couldn't read from the SSH program {}: {error}",
                        self.program.display()
                    )))
                }
                Err(RecvTimeoutError::Timeout) => return Err(self.stop("sent nothing")),
            }
        }
        if self.offset == self.pending.len() {
            return match self.exit_failure() {
                Some(failure) => Err(self.fail(failure)),
                None => Ok(0),
            };
        }
        let n = buf.len().min(self.pending.len() - self.offset);
        buf[..n].copy_from_slice(&self.pending[self.offset..self.offset + n]);
        self.offset += n;
        Ok(n)
    }

    pub(crate) fn write(&mut self, data: &[u8]) -> Result<(), String> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        let sent = self
            .input
            .as_ref()
            .is_some_and(|input| input.send(data.to_vec()).is_ok());
        let answer = if !sent {
            Err(RecvTimeoutError::Disconnected)
        } else {
            match self.timeout {
                Some(timeout) => self.written.recv_timeout(timeout),
                None => self
                    .written
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
            }
        };
        match answer {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                let failure = self.exit_failure().unwrap_or_else(|| {
                    format!(
                        "The SSH program {} stopped reading what Browsitory sent.",
                        self.program.display()
                    )
                });
                Err(self.fail(failure))
            }
            Err(RecvTimeoutError::Timeout) => Err(self.stop("took nothing")),
        }
    }

    fn fail(&mut self, failure: String) -> String {
        self.failure = Some(failure.clone());
        failure
    }

    /// Kills the program's process group after a read or write got nothing for the timeout.
    fn stop(&mut self, what: &str) -> String {
        process::kill_process_tree(&mut self.child);
        let seconds = seconds(self.timeout.unwrap_or_default());
        let failure = format!(
            "The SSH program {} {what} for {seconds} s and was stopped.",
            self.program.display()
        );
        self.fail(failure)
    }

    /// Whether the program exited within `grace` (reaping it).
    fn exited_within(&mut self, grace: Duration) -> Option<std::process::ExitStatus> {
        let deadline = Instant::now() + grace;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL_INTERVAL),
                _ => return None,
            }
        }
    }

    /// The message for a program that ended unsuccessfully, with its last stderr lines; `None`
    /// when it succeeded or still runs.
    fn exit_failure(&mut self) -> Option<String> {
        let status = self.exited_within(DRAIN_GRACE)?;
        if status.success() {
            return None;
        }
        let deadline = Instant::now() + DRAIN_GRACE;
        while !self.stderr_thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(POLL_INTERVAL);
        }
        let tail = {
            let stderr = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
            process::tail_text(stderr.tail_bytes())
        };
        let program = self.program.display();
        Some(match status.code() {
            Some(code) => format!("The SSH program {program} exited with code {code}: {tail}"),
            None => format!("The SSH program {program} was stopped by a signal: {tail}"),
        })
    }
}

impl Drop for Session {
    /// Closes the program's input and gives it `DRAIN_GRACE` to exit, then kills it; it is always
    /// reaped.
    fn drop(&mut self) {
        self.input = None;
        if self.exited_within(DRAIN_GRACE).is_none() {
            process::kill_process_tree(&mut self.child);
        }
    }
}

fn read_chunks(mut stdout: ChildStdout, chunks: SyncSender<std::io::Result<Vec<u8>>>) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        let chunk = match stdout.read(&mut buf) {
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => Err(error),
        };
        let last = !matches!(&chunk, Ok(bytes) if !bytes.is_empty());
        if chunks.send(chunk).is_err() || last {
            return;
        }
    }
}

fn write_chunks(
    mut stdin: ChildStdin,
    input: Receiver<Vec<u8>>,
    written: Sender<std::io::Result<()>>,
) {
    for data in input {
        let result = stdin.write_all(&data).and_then(|()| stdin.flush());
        let failed = result.is_err();
        if written.send(result).is_err() || failed {
            return;
        }
    }
}

extern "C" {
    /// libgit2's own SSH subtransport (libssh2), public in `git2/sys/transport.h`.
    fn git_smart_subtransport_ssh(
        out: *mut *mut raw::git_smart_subtransport,
        owner: *mut raw::git_transport,
        param: *mut c_void,
    ) -> c_int;
}

/// Registers the SSH transport factory once per process. `repo::configure_libgit2` calls it at
/// startup: libgit2 doesn't lock its list of transports, so this must run before any other thread
/// connects to a remote.
pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        raw::init();
        for scheme in [c"ssh", c"ssh+git", c"git+ssh"] {
            // SAFETY: see above; libgit2 copies the scheme and keeps the plain function pointer.
            unsafe {
                raw::git_transport_register(scheme.as_ptr(), Some(factory), std::ptr::null_mut());
            }
        }
    });
}

fn set_error(message: &str) {
    let message = CString::new(message.replace('\0', " ")).unwrap_or_default();
    // SAFETY: libgit2 copies the NUL-terminated message.
    unsafe {
        raw::git_error_set_str(raw::GIT_ERROR_SSH as c_int, message.as_ptr());
    }
}

/// Runs a callback body for libgit2: an error becomes libgit2's error message and `-1`; a panic
/// never unwinds into C.
fn guarded(body: impl FnOnce() -> Result<(), String>) -> c_int {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => 0,
        Ok(Err(message)) => {
            set_error(&message);
            -1
        }
        Err(_) => {
            set_error("The SSH program transport failed unexpectedly.");
            -1
        }
    }
}

extern "C" fn factory(
    out: *mut *mut raw::git_transport,
    owner: *mut raw::git_remote,
    _param: *mut c_void,
) -> c_int {
    let chosen = catch_unwind(chosen_program)
        .unwrap_or_else(|_| Err("Couldn't read the SSH program setting.".to_string()));
    match chosen {
        Ok(None) => {
            let mut definition = raw::git_smart_subtransport_definition {
                callback: Some(builtin_subtransport),
                rpc: 0,
                param: std::ptr::null_mut(),
            };
            // SAFETY: libgit2 reads the definition only during this call.
            unsafe {
                raw::git_transport_smart(
                    out,
                    owner,
                    (&mut definition as *mut raw::git_smart_subtransport_definition).cast(),
                )
            }
        }
        Ok(Some(program)) => {
            let batch = NO_PROMPTS.with(Cell::get);
            let mut handoff = Some(Box::new(ProgramSubtransport::new(
                program,
                batch,
                server_timeout(),
            )));
            let mut definition = raw::git_smart_subtransport_definition {
                callback: Some(program_subtransport),
                rpc: 0,
                param: (&mut handoff as *mut Option<Box<ProgramSubtransport>>).cast(),
            };
            // SAFETY: libgit2 reads the definition, and calls `program_subtransport` with
            // `handoff`, only during this call; a subtransport it didn't take is dropped here.
            unsafe {
                raw::git_transport_smart(
                    out,
                    owner,
                    (&mut definition as *mut raw::git_smart_subtransport_definition).cast(),
                )
            }
        }
        Err(message) => {
            set_error(&message);
            -1
        }
    }
}

extern "C" fn builtin_subtransport(
    out: *mut *mut raw::git_smart_subtransport,
    owner: *mut raw::git_transport,
    param: *mut c_void,
) -> c_int {
    let mut inner: *mut raw::git_smart_subtransport = std::ptr::null_mut();
    // SAFETY: libgit2's arguments, passed on unchanged.
    let error = unsafe { git_smart_subtransport_ssh(&mut inner, owner, param) };
    if error < 0 {
        return error;
    }
    let wrapper = Box::new(BuiltinSubtransport {
        raw: raw::git_smart_subtransport {
            action: Some(builtin_action),
            close: Some(builtin_close),
            free: Some(builtin_free),
        },
        inner,
        url: None,
    });
    // SAFETY: `out` is libgit2's slot; `raw` is the struct's first field.
    unsafe { *out = Box::into_raw(wrapper).cast() };
    0
}

/// libgit2's own SSH subtransport, given the remote's URL with `~/.ssh/config`'s `HostName`,
/// `Port` and `User` applied, and marking each connection for `ssh_keys` (#1467).
#[repr(C)]
struct BuiltinSubtransport {
    raw: raw::git_smart_subtransport,
    inner: *mut raw::git_smart_subtransport,
    /// The URL the listing action connected with, for the action after it.
    url: Option<CString>,
}

/// `url` with the host alias resolved through `~/.ssh/config`, and the connection marked for
/// `ssh_keys`. A URL that needs no change is passed on as it is.
fn resolve_alias(url: &str) -> Result<String, String> {
    let target = parse_target(url)?;
    let host = crate::ssh_config::resolve(&target.host);
    let port = target.port.unwrap_or(host.port);
    let user = target.user.clone().or_else(|| host.user.clone());
    let unchanged = host.host_name == target.host.to_ascii_lowercase()
        && port == target.port.unwrap_or(22)
        && user == target.user;
    let resolved = if unchanged {
        url.to_string()
    } else {
        let path = url_path_as_written(url).unwrap_or_else(|| target.path.clone());
        target_url(user.as_deref(), &host.host_name, port, &path)
    };
    crate::ssh_keys::begin_connection(&target.host, host, port);
    Ok(resolved)
}

/// The path of an `ssh://` URL as libgit2 reads it: not percent-decoded, ending at a `?` or `#`
/// (with `/~` read as `~`). `None` for an scp-like URL, whose path `parse_target` keeps as is.
fn url_path_as_written(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let path = rest.find('/').map_or("", |slash| &rest[slash..]);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    Some(
        path.strip_prefix('/')
            .filter(|p| p.starts_with('~'))
            .unwrap_or(path)
            .to_string(),
    )
}

/// An `ssh://` URL libgit2 reads back as `user`, `host`, `port` and `path`: libgit2 decodes the
/// user but not the path, so only the user is escaped (a relative path becomes `/~/path`, which
/// libgit2 hands the server as `~/path`).
fn target_url(user: Option<&str>, host: &str, port: u16, path: &str) -> String {
    let encode = |text: &str| {
        let mut out = String::with_capacity(text.len());
        for byte in text.bytes() {
            if byte <= b' ' || byte >= 0x7f || b"%#?@\"".contains(&byte) {
                out.push_str(&format!("%{byte:02X}"));
            } else {
                out.push(byte as char);
            }
        }
        out
    };
    let user = user
        .map(|user| format!("{}@", encode(user).replace(':', "%3A")))
        .unwrap_or_default();
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let path = if path.starts_with('/') {
        path.to_string()
    } else if path.starts_with('~') {
        format!("/{path}")
    } else {
        format!("/~/{path}")
    };
    format!("ssh://{user}{host}:{port}{path}")
}

fn last_error_message() -> String {
    // SAFETY: libgit2's thread-local last error, read before anything else replaces it.
    unsafe {
        let error = raw::git_error_last();
        if error.is_null() || (*error).message.is_null() {
            String::new()
        } else {
            CStr::from_ptr((*error).message)
                .to_string_lossy()
                .into_owned()
        }
    }
}

extern "C" fn builtin_action(
    out: *mut *mut raw::git_smart_subtransport_stream,
    subtransport: *mut raw::git_smart_subtransport,
    url: *const c_char,
    service: raw::git_smart_service_t,
) -> c_int {
    // SAFETY: libgit2 passes back the subtransport `builtin_subtransport` made.
    let wrapper = unsafe { &mut *subtransport.cast::<BuiltinSubtransport>() };
    let listing = matches!(
        service,
        raw::GIT_SERVICE_UPLOADPACK_LS | raw::GIT_SERVICE_RECEIVEPACK_LS
    );
    if listing || wrapper.url.is_none() {
        let resolved = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: the remote's URL, a NUL-terminated string.
            let original = unsafe { CStr::from_ptr(url) }
                .to_str()
                .map_err(|_| "The SSH remote's URL isn't valid UTF-8.".to_string())?;
            let resolved = resolve_alias(original)?;
            CString::new(resolved).map_err(|_| "The SSH remote's URL holds a NUL.".to_string())
        }));
        match resolved {
            Ok(Ok(resolved)) => wrapper.url = Some(resolved),
            Ok(Err(message)) => {
                set_error(&message);
                return -1;
            }
            Err(_) => {
                set_error("The SSH transport failed unexpectedly.");
                return -1;
            }
        }
    }
    let url = wrapper
        .url
        .as_ref()
        .map_or(url, |resolved| resolved.as_ptr());
    let inner = wrapper.inner;
    // SAFETY: the inner subtransport is libgit2's own, alive until `builtin_free`.
    let error = unsafe {
        match (*inner).action {
            Some(action) => action(out, inner, url, service),
            None => -1,
        }
    };
    if error < 0 {
        let message = last_error_message();
        match catch_unwind(|| crate::ssh_keys::connection_failed(&message)) {
            Ok(crate::ssh_keys::Failure::HostKey(message)) => set_error(&message),
            Ok(crate::ssh_keys::Failure::Passphrase) => {
                set_error(crate::remote::SSH_KEY_PASSPHRASE_ERROR)
            }
            _ => {}
        }
    }
    error
}

extern "C" fn builtin_close(subtransport: *mut raw::git_smart_subtransport) -> c_int {
    // SAFETY: as in `builtin_action`.
    let wrapper = unsafe { &mut *subtransport.cast::<BuiltinSubtransport>() };
    wrapper.url = None;
    let inner = wrapper.inner;
    // SAFETY: as in `builtin_action`.
    unsafe {
        match (*inner).close {
            Some(close) => close(inner),
            None => 0,
        }
    }
}

extern "C" fn builtin_free(subtransport: *mut raw::git_smart_subtransport) {
    // SAFETY: made by `Box::into_raw` in `builtin_subtransport`; libgit2 frees it once, after
    // the streams of its inner subtransport.
    let wrapper = unsafe { Box::from_raw(subtransport.cast::<BuiltinSubtransport>()) };
    let inner = wrapper.inner;
    // SAFETY: libgit2's own subtransport, freed once here.
    unsafe {
        if let Some(free) = (*inner).free {
            free(inner);
        }
    }
}

extern "C" fn program_subtransport(
    out: *mut *mut raw::git_smart_subtransport,
    _owner: *mut raw::git_transport,
    param: *mut c_void,
) -> c_int {
    // SAFETY: `param` is `factory`'s `handoff`, alive during this call.
    let handoff = unsafe { &mut *param.cast::<Option<Box<ProgramSubtransport>>>() };
    match handoff.take() {
        Some(subtransport) => {
            // SAFETY: `out` is libgit2's slot; `raw` is the struct's first field.
            unsafe { *out = Box::into_raw(subtransport).cast() };
            0
        }
        None => -1,
    }
}

/// libgit2's view of a connection through the program. Like libgit2's own SSH transports it is
/// stateful: the `…_LS` action starts the program, and the action after it reuses its stream.
#[repr(C)]
struct ProgramSubtransport {
    raw: raw::git_smart_subtransport,
    program: SshProgram,
    batch: bool,
    timeout: Option<Duration>,
    started: Option<RemoteService>,
    session: Option<Session>,
    stream: *mut ProgramStream,
}

#[repr(C)]
struct ProgramStream {
    raw: raw::git_smart_subtransport_stream,
}

impl ProgramSubtransport {
    fn new(program: SshProgram, batch: bool, timeout: Option<Duration>) -> Self {
        Self {
            raw: raw::git_smart_subtransport {
                action: Some(subtransport_action),
                close: Some(subtransport_close),
                free: Some(subtransport_free),
            },
            program,
            batch,
            timeout,
            started: None,
            session: None,
            stream: std::ptr::null_mut(),
        }
    }

    fn action(
        &mut self,
        url: &str,
        service: raw::git_smart_service_t,
    ) -> Result<*mut ProgramStream, String> {
        let (listing, remote_service) = match service {
            raw::GIT_SERVICE_UPLOADPACK_LS => (true, RemoteService::UploadPack),
            raw::GIT_SERVICE_RECEIVEPACK_LS => (true, RemoteService::ReceivePack),
            raw::GIT_SERVICE_UPLOADPACK => (false, RemoteService::UploadPack),
            raw::GIT_SERVICE_RECEIVEPACK => (false, RemoteService::ReceivePack),
            _ => return Err("The SSH transport was asked for an unknown service.".to_string()),
        };
        if !listing {
            return if self.started == Some(remote_service) && !self.stream.is_null() {
                Ok(self.stream)
            } else {
                Err("The SSH transport was used out of order.".to_string())
            };
        }
        if self.started.is_some() {
            return Err("The SSH transport is already connected.".to_string());
        }
        let args = ssh_args(self.program.style, url, remote_service, self.batch)?;
        self.session = Some(Session::start(
            &self.program.path,
            &args,
            self.batch,
            self.timeout,
        )?);
        let subtransport: *mut raw::git_smart_subtransport = (self as *mut Self).cast();
        self.stream = Box::into_raw(Box::new(ProgramStream {
            raw: raw::git_smart_subtransport_stream {
                subtransport,
                read: Some(stream_read),
                write: Some(stream_write),
                free: Some(stream_free),
            },
        }));
        self.started = Some(remote_service);
        Ok(self.stream)
    }

    fn session(&mut self) -> Result<&mut Session, String> {
        self.session
            .as_mut()
            .ok_or_else(|| "The SSH program isn't running.".to_string())
    }
}

/// The subtransport a stream belongs to.
///
/// # Safety
/// `stream` is one of `ProgramSubtransport::action`'s streams, which libgit2 frees before the
/// subtransport.
unsafe fn owner_of<'a>(
    stream: *mut raw::git_smart_subtransport_stream,
) -> &'a mut ProgramSubtransport {
    unsafe { &mut *(*stream).subtransport.cast::<ProgramSubtransport>() }
}

extern "C" fn subtransport_action(
    out: *mut *mut raw::git_smart_subtransport_stream,
    subtransport: *mut raw::git_smart_subtransport,
    url: *const c_char,
    service: raw::git_smart_service_t,
) -> c_int {
    guarded(|| {
        // SAFETY: libgit2 passes back the subtransport `program_subtransport` made, and the
        // remote's URL as a NUL-terminated string.
        let subtransport = unsafe { &mut *subtransport.cast::<ProgramSubtransport>() };
        let url = unsafe { CStr::from_ptr(url) }
            .to_str()
            .map_err(|_| "The SSH remote's URL isn't valid UTF-8.".to_string())?;
        let stream = subtransport.action(url, service)?;
        // SAFETY: `out` is libgit2's slot; `raw` is the stream's first field.
        unsafe { *out = stream.cast() };
        Ok(())
    })
}

extern "C" fn subtransport_close(subtransport: *mut raw::git_smart_subtransport) -> c_int {
    guarded(|| {
        // SAFETY: as in `subtransport_action`.
        let subtransport = unsafe { &mut *subtransport.cast::<ProgramSubtransport>() };
        subtransport.session = None;
        subtransport.started = None;
        Ok(())
    })
}

extern "C" fn subtransport_free(subtransport: *mut raw::git_smart_subtransport) {
    let _ = catch_unwind(|| {
        // SAFETY: made by `Box::into_raw` in `program_subtransport`; libgit2 frees it once.
        drop(unsafe { Box::from_raw(subtransport.cast::<ProgramSubtransport>()) });
    });
}

extern "C" fn stream_read(
    stream: *mut raw::git_smart_subtransport_stream,
    buffer: *mut c_char,
    size: usize,
    bytes_read: *mut usize,
) -> c_int {
    guarded(|| {
        // SAFETY: see `owner_of`; libgit2 passes a buffer of `size` bytes and a result slot.
        let subtransport = unsafe { owner_of(stream) };
        let buf = unsafe { std::slice::from_raw_parts_mut(buffer.cast::<u8>(), size) };
        let n = subtransport.session()?.read(buf)?;
        unsafe { *bytes_read = n };
        Ok(())
    })
}

extern "C" fn stream_write(
    stream: *mut raw::git_smart_subtransport_stream,
    buffer: *const c_char,
    len: usize,
) -> c_int {
    guarded(|| {
        if len == 0 {
            return Ok(());
        }
        // SAFETY: see `owner_of`; libgit2 passes `len` readable bytes.
        let subtransport = unsafe { owner_of(stream) };
        let data = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), len) };
        subtransport.session()?.write(data)
    })
}

extern "C" fn stream_free(stream: *mut raw::git_smart_subtransport_stream) {
    let _ = catch_unwind(|| {
        // SAFETY: see `owner_of`; made by `Box::into_raw` in `action`, freed once by libgit2.
        let subtransport = unsafe { owner_of(stream) };
        if subtransport.stream == stream.cast() {
            subtransport.stream = std::ptr::null_mut();
        }
        drop(unsafe { Box::from_raw(stream.cast::<ProgramStream>()) });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use RemoteService::{ReceivePack, UploadPack};
    use SshStyle::{OpenSsh, Plink};

    fn args(style: SshStyle, url: &str, service: RemoteService, batch: bool) -> Vec<String> {
        ssh_args(style, url, service, batch).unwrap_or_else(|error| panic!("{url}: {error}"))
    }

    /// libgit2 decodes an `ssh://` URL's user but sends its path on as written.
    #[test]
    fn a_resolved_url_escapes_the_user_and_keeps_the_path() {
        assert_eq!(
            target_url(Some("a@b c:d%"), "h", 22, "/p q %41"),
            "ssh://a%40b%20c%3Ad%25@h:22/p q %41"
        );
        assert_eq!(
            target_url(None, "::1", 2222, "repo"),
            "ssh://[::1]:2222/~/repo"
        );
    }

    #[test]
    fn an_ssh_url_names_the_user_host_and_quoted_path() {
        assert_eq!(
            args(
                OpenSsh,
                "ssh://git@example.com/org/repo.git",
                UploadPack,
                false
            ),
            ["git@example.com", "git-upload-pack '/org/repo.git'"]
        );
    }

    #[test]
    fn a_port_goes_before_the_host_and_a_push_runs_receive_pack() {
        assert_eq!(
            args(
                OpenSsh,
                "ssh://git@example.com:2222/org/repo.git",
                ReceivePack,
                false
            ),
            [
                "-p",
                "2222",
                "git@example.com",
                "git-receive-pack '/org/repo.git'"
            ]
        );
    }

    #[test]
    fn the_other_ssh_schemes_read_like_ssh() {
        for url in ["git+ssh://example.com/r.git", "ssh+git://example.com/r.git"] {
            assert_eq!(
                args(OpenSsh, url, UploadPack, false),
                ["example.com", "git-upload-pack '/r.git'"]
            );
        }
    }

    #[test]
    fn scp_like_urls_keep_their_relative_or_absolute_path() {
        assert_eq!(
            args(OpenSsh, "git@example.com:org/repo.git", UploadPack, false),
            ["git@example.com", "git-upload-pack 'org/repo.git'"]
        );
        assert_eq!(
            args(OpenSsh, "example.com:/srv/repo.git", UploadPack, false),
            ["example.com", "git-upload-pack '/srv/repo.git'"]
        );
    }

    #[test]
    fn a_home_relative_path_in_an_ssh_url_loses_its_leading_slash() {
        assert_eq!(
            args(
                OpenSsh,
                "ssh://example.com/~alice/repo.git",
                UploadPack,
                false
            ),
            ["example.com", "git-upload-pack '~alice/repo.git'"]
        );
    }

    #[test]
    fn ipv6_hosts_lose_their_brackets() {
        assert_eq!(
            args(OpenSsh, "ssh://[::1]:22/repo", UploadPack, false),
            ["-p", "22", "::1", "git-upload-pack '/repo'"]
        );
        assert_eq!(
            args(OpenSsh, "git@[::1]:repo", UploadPack, false),
            ["git@::1", "git-upload-pack 'repo'"]
        );
    }

    #[test]
    fn quotes_and_exclamation_marks_in_the_path_are_escaped_for_the_remote_shell() {
        assert_eq!(
            args(OpenSsh, "h:it's!.git", UploadPack, false),
            ["h", r"git-upload-pack 'it'\''s'\!'.git'"]
        );
    }

    #[test]
    fn callbacks_answer_libgit2_with_zero_or_a_negative_error_and_its_message() {
        assert_eq!(guarded(|| Ok(())), 0);
        assert_eq!(guarded(|| Err("The SSH program broke.".to_string())), -1);
        assert_eq!(
            git2::Error::last_error(-1).message(),
            "The SSH program broke."
        );
        assert_eq!(guarded(|| panic!("boom")), -1);
        assert_eq!(
            git2::Error::last_error(-1).message(),
            "The SSH program transport failed unexpectedly."
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_connection_serves_only_the_service_it_was_started_for() {
        let mut subtransport = Box::new(ProgramSubtransport::new(
            SshProgram {
                path: PathBuf::from("/bin/sh"),
                style: OpenSsh,
            },
            false,
            Some(Duration::from_secs(10)),
        ));
        assert!(subtransport
            .action("h:repo", raw::GIT_SERVICE_UPLOADPACK)
            .is_err());
        let stream = subtransport
            .action("h:repo", raw::GIT_SERVICE_UPLOADPACK_LS)
            .unwrap();
        assert_eq!(
            subtransport.action("h:repo", raw::GIT_SERVICE_UPLOADPACK),
            Ok(stream)
        );
        assert!(subtransport
            .action("h:repo", raw::GIT_SERVICE_RECEIVEPACK)
            .is_err());
        assert!(subtransport
            .action("h:repo", raw::GIT_SERVICE_UPLOADPACK_LS)
            .is_err());
        stream_free(stream.cast());
        assert!(subtransport
            .action("h:repo", raw::GIT_SERVICE_UPLOADPACK)
            .is_err());

        // Closing ends the program and makes the subtransport ready for a new connection.
        let raw_subtransport: *mut raw::git_smart_subtransport =
            (&mut *subtransport as *mut ProgramSubtransport).cast();
        assert_eq!(subtransport_close(raw_subtransport), 0);
        assert!(subtransport.session.is_none());
        let stream = subtransport
            .action("h:repo", raw::GIT_SERVICE_RECEIVEPACK_LS)
            .unwrap();
        stream_free(stream.cast());
    }

    #[cfg(unix)]
    #[test]
    fn freeing_a_connection_ends_its_program() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = executable(dir.path(), "ssh");
        std::fs::write(&program, "#!/bin/sh\necho $$\nexec sleep 30\n").unwrap();
        let mut subtransport = Box::new(ProgramSubtransport::new(
            SshProgram {
                path: program,
                style: OpenSsh,
            },
            false,
            Some(Duration::from_secs(10)),
        ));
        let stream = subtransport
            .action("h:repo", raw::GIT_SERVICE_UPLOADPACK_LS)
            .unwrap();
        let pid = pid_of(subtransport.session().unwrap());
        stream_free(stream.cast());
        subtransport_free(Box::into_raw(subtransport).cast());
        assert_gone(pid);
    }

    #[test]
    fn an_at_sign_in_an_scp_like_path_is_not_a_user_name() {
        assert_eq!(
            args(OpenSsh, "example.com:org/a@b.git", UploadPack, false),
            ["example.com", "git-upload-pack 'org/a@b.git'"]
        );
    }

    #[test]
    fn a_percent_encoded_path_is_decoded() {
        assert_eq!(
            args(OpenSsh, "ssh://h/a%20b.git", UploadPack, false),
            ["h", "git-upload-pack '/a b.git'"]
        );
    }

    #[test]
    fn a_user_host_or_path_that_looks_like_an_option_is_refused() {
        for url in [
            "ssh://-oProxyCommand=x/repo",
            "-oProxyCommand=x:repo",
            "ssh://-l@host/repo",
            "-l@host:repo",
            "host:-repo",
        ] {
            assert!(
                ssh_args(OpenSsh, url, UploadPack, false).is_err(),
                "{url} must be refused"
            );
        }
    }

    #[test]
    fn a_url_without_a_host_is_refused() {
        for url in ["ssh:///repo", ":repo", "ssh://user@/repo"] {
            assert!(ssh_args(OpenSsh, url, UploadPack, false).is_err(), "{url}");
        }
    }

    #[test]
    fn plink_never_prompts_and_takes_the_port_as_capital_p() {
        assert_eq!(
            args(Plink, "ssh://git@h:2222/r", UploadPack, false),
            ["-batch", "-P", "2222", "git@h", "git-upload-pack '/r'"]
        );
        assert_eq!(
            args(Plink, "ssh://h/r", UploadPack, true),
            ["-batch", "h", "git-upload-pack '/r'"]
        );
    }

    #[test]
    fn batch_mode_turns_off_openssh_prompts() {
        assert_eq!(
            args(OpenSsh, "ssh://h:2222/r", UploadPack, true),
            [
                "-o",
                "BatchMode=yes",
                "-p",
                "2222",
                "h",
                "git-upload-pack '/r'"
            ]
        );
    }

    #[test]
    fn the_style_follows_the_program_name() {
        for program in [
            "plink",
            "plink.exe",
            "PLINK.EXE",
            r"C:\Program Files\PuTTY\plink.exe",
            "/usr/bin/plink",
            "TortoisePlink.exe",
            "tortoiseplink",
        ] {
            assert_eq!(style_of(program), Plink, "{program}");
        }
        for program in [
            "ssh",
            "ssh.exe",
            "/usr/bin/ssh",
            r"C:\Windows\System32\OpenSSH\ssh.exe",
            "/opt/plink-wrapper/ssh",
            "plinky",
        ] {
            assert_eq!(style_of(program), OpenSsh, "{program}");
        }
    }

    #[cfg(unix)]
    fn executable(dir: &Path, name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn an_absolute_program_path_resolves_with_its_style() {
        let dir = tempfile::TempDir::new().unwrap();
        let plink = executable(dir.path(), "plink");
        let setting = format!("  {}  ", plink.display());
        assert_eq!(
            resolve_ssh_program(&setting),
            Ok(SshProgram {
                path: plink,
                style: Plink
            })
        );
        assert_eq!(check_ssh_program(Some(&setting)), Ok(()));
    }

    #[cfg(unix)]
    #[test]
    fn a_bare_name_is_looked_up_on_path() {
        let resolved = resolve_ssh_program("sh").unwrap();
        assert!(resolved.path.is_absolute());
        assert_eq!(resolved.path.file_name().unwrap(), "sh");
        assert_eq!(resolved.style, OpenSsh);
    }

    #[test]
    fn a_missing_program_is_refused_with_its_name() {
        let error = resolve_ssh_program("/no/such/dir/browsitory-ssh").unwrap_err();
        assert_eq!(
            error,
            "Couldn't find the SSH program '/no/such/dir/browsitory-ssh'. Use an absolute path, \
             or the name of a program on PATH."
        );
        assert_eq!(
            check_ssh_program(Some("/no/such/dir/browsitory-ssh")),
            Err(error)
        );
    }

    #[test]
    fn a_relative_path_and_a_folder_are_refused() {
        assert!(resolve_ssh_program("bin/ssh").is_err());
        let dir = tempfile::TempDir::new().unwrap();
        assert!(resolve_ssh_program(dir.path().to_str().unwrap()).is_err());
    }

    #[test]
    fn a_control_character_is_refused_before_any_lookup() {
        assert_eq!(
            resolve_ssh_program("ssh\n-oProxyCommand=x"),
            Err("The SSH program contains a control character.".to_string())
        );
    }

    #[test]
    fn no_program_or_a_blank_one_means_the_built_in_transport() {
        assert_eq!(check_ssh_program(None), Ok(()));
        assert_eq!(check_ssh_program(Some("   ")), Ok(()));
    }

    #[cfg(unix)]
    fn sh(script: &str, timeout: Option<Duration>) -> Session {
        Session::start(
            Path::new("/bin/sh"),
            &["-c".to_string(), script.to_string()],
            false,
            timeout,
        )
        .unwrap()
    }

    #[cfg(unix)]
    fn read_all(session: &mut Session) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut buf = [0u8; 7];
        loop {
            let n = session.read(&mut buf)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..n]);
            // A session that keeps answering the same bytes must fail, not fill the memory.
            assert!(out.len() < 1 << 16, "the session never ends");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_session_passes_bytes_both_ways() {
        let mut session = sh("head -c 11; printf ' back'", Some(Duration::from_secs(10)));
        session.write(b"hello ").unwrap();
        session.write(b"world").unwrap();
        assert_eq!(read_all(&mut session).unwrap(), b"hello world back");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_fails_reports_its_exit_code_and_last_lines() {
        let mut session = sh(
            "echo noise >&2; echo 'Permission denied (publickey).' >&2; exit 255",
            Some(Duration::from_secs(10)),
        );
        let error = read_all(&mut session).unwrap_err();
        assert_eq!(
            error,
            "The SSH program /bin/sh exited with code 255: noise\nPermission denied (publickey)."
        );
    }

    #[cfg(unix)]
    fn assert_gone(pid: i32) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        // SAFETY: signal 0 only checks that the process exists.
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(std::time::Instant::now() < deadline, "{pid} still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    fn pid_of(session: &mut Session) -> i32 {
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while session.read(&mut byte).unwrap() == 1 && byte[0] != b'\n' {
            line.push(byte[0]);
            assert!(line.len() < 32, "no pid line");
        }
        String::from_utf8(line).unwrap().parse().unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_silent_program_times_out_and_its_whole_group_is_killed() {
        let mut session = sh("sleep 30 & echo $!; wait", Some(Duration::from_millis(300)));
        let sleeper = pid_of(&mut session);
        let started = std::time::Instant::now();
        let error = session.read(&mut [0u8; 16]).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            error,
            "The SSH program /bin/sh sent nothing for 0.3 s and was stopped."
        );
        assert_gone(sleeper);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_reads_nothing_times_out_a_write() {
        let mut session = sh("echo $$; exec sleep 30", Some(Duration::from_millis(300)));
        let pid = pid_of(&mut session);
        let started = std::time::Instant::now();
        let chunk = vec![b'x'; 1 << 20];
        let error = (0..8)
            .find_map(|_| session.write(&chunk).err())
            .expect("a write times out");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            error,
            "The SSH program /bin/sh took nothing for 0.3 s and was stopped."
        );
        assert_gone(pid);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_fails_a_moment_after_closing_its_output_still_reports_it() {
        let mut session = sh(
            "exec 1>&-; sleep 0.3; echo 'Connection closed by remote host' >&2; exit 255",
            Some(Duration::from_secs(10)),
        );
        assert_eq!(
            read_all(&mut session).unwrap_err(),
            "The SSH program /bin/sh exited with code 255: Connection closed by remote host"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_failure_waits_for_the_last_error_output() {
        let mut session = sh(
            "(exec 1>&-; sleep 0.3; echo 'late reason' >&2) & exit 255",
            Some(Duration::from_secs(10)),
        );
        assert_eq!(
            read_all(&mut session).unwrap_err(),
            "The SSH program /bin/sh exited with code 255: late reason"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failure_is_reported_as_soon_as_its_output_ends() {
        let mut session = sh("echo refused >&2; exit 255", Some(Duration::from_secs(10)));
        let started = std::time::Instant::now();
        assert!(read_all(&mut session).is_err());
        assert!(
            started.elapsed() < DRAIN_GRACE / 2,
            "took {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn closing_a_session_lets_the_program_finish_after_its_input_closes() {
        let dir = tempfile::TempDir::new().unwrap();
        let marker = dir.path().join("finished");
        let session = sh(
            &format!("cat >/dev/null; sleep 0.3; touch '{}'", marker.display()),
            Some(Duration::from_secs(10)),
        );
        drop(session);
        assert!(marker.exists(), "the program was killed before it finished");
    }

    #[cfg(unix)]
    #[test]
    fn closing_a_session_ends_a_program_that_ignores_its_input_closing() {
        let mut session = sh("echo $$; exec sleep 30", Some(Duration::from_secs(60)));
        let pid = pid_of(&mut session);
        let started = std::time::Instant::now();
        drop(session);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_gone(pid);
    }

    #[cfg(unix)]
    #[test]
    fn an_interactive_session_leaves_askpass_alone() {
        let mut session = sh(
            "printf %s \"${SSH_ASKPASS_REQUIRE-unset}\"",
            Some(Duration::from_secs(10)),
        );
        assert_eq!(read_all(&mut session).unwrap(), b"unset");
    }

    #[cfg(unix)]
    #[test]
    fn a_batch_session_turns_off_askpass() {
        let mut session = Session::start(
            Path::new("/bin/sh"),
            &[
                "-c".to_string(),
                "printf %s \"${SSH_ASKPASS_REQUIRE-unset}\"".to_string(),
            ],
            true,
            Some(Duration::from_secs(10)),
        )
        .unwrap();
        assert_eq!(read_all(&mut session).unwrap(), b"never");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_without_a_terminal_cannot_open_dev_tty() {
        let mut session = sh(
            "if (exec </dev/tty) 2>/dev/null; then printf tty; else printf none; fi",
            Some(Duration::from_secs(10)),
        );
        assert_eq!(read_all(&mut session).unwrap(), b"none");
    }
}
