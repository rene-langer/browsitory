//! Running programs that are not git.
//!
//! Two shapes live here:
//! - `run_captured` (batch 4e, hooks): combined, size-capped output, a timeout and a cancel
//!   check. Stdout and stderr go through one pipe (true `2>&1` ordering), only the last `limit`
//!   bytes are kept, the child is polled for exit / cancel / deadline, and on Unix it starts a
//!   new session (`setsid`, no controlling terminal) whose process group a timeout or cancel
//!   kills (`killpg`), taking its children down with it. The child is always reaped before this
//!   returns, so no zombie is left behind. `run_captured_split` (signing programs) does the same
//!   with stdout and stderr kept apart.
//! - `spawn` / `spawn_detached` (batch 4f, external tools): long-lived programs (editors,
//!   terminals, diff/merge tools) with stdin/stdout closed and stderr optionally drained into a
//!   tail buffer (`drain_tail`).
//!
//! Nothing here goes through a shell. User-configured command lines are split into argv by
//! `split_command_line` (POSIX or Windows rules) and programs are resolved to absolute paths by
//! `find_program`, which only searches absolute `PATH` entries, so neither the current directory
//! nor a repository's work tree can shadow a program. See
//! `docs/superpowers/specs/2026-10-27-parity-batch4e-design.md` and
//! `docs/superpowers/specs/2026-10-27-parity-batch4f-design.md`.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use thiserror::Error;

#[cfg(windows)]
mod job_windows;
mod runs;

pub use runs::{current_run_log, record_runs, ProgramRun, ProgramRunStatus, RunLog};

/// The Windows job object holding a hook's process tree (#122). Uninhabited elsewhere, so
/// `Option<&Job>` is always `None` there and one signature serves every platform.
#[cfg(windows)]
use job_windows::Job;
#[cfg(not(windows))]
enum Job {}

pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(20);
/// How long to keep reading after the program exited. A background grandchild that inherited
/// the pipe (and escaped the process group) would otherwise keep it open, and this call
/// blocked, for as long as it lives.
pub(crate) const DRAIN_GRACE: Duration = Duration::from_secs(2);
const OMITTED: &str = "[… earlier output omitted …]\n";

#[derive(Debug)]
pub(crate) struct Captured {
    pub success: bool,
    /// The exit code; `None` when the program was killed (by the time limit, or a signal).
    pub code: Option<i32>,
    pub output: String,
    pub timed_out: bool,
}

#[derive(Debug)]
pub(crate) enum RunError {
    Spawn(std::io::Error),
    Wait(std::io::Error),
    Cancelled,
}

/// Keeps the last `limit` bytes: a failing program prints its error at the end.
pub(crate) struct TailBuffer {
    limit: usize,
    bytes: Vec<u8>,
    truncated: bool,
}

impl TailBuffer {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            bytes: Vec::new(),
            truncated: false,
        }
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.bytes.extend_from_slice(chunk);
        // Trim in batches (at 2x the limit) so a chatty program costs amortized O(1) per byte
        // while memory stays bounded.
        if self.bytes.len() > self.limit.saturating_mul(2) {
            self.trim();
        }
    }

    fn trim(&mut self) {
        if self.bytes.len() > self.limit {
            let excess = self.bytes.len() - self.limit;
            self.bytes.drain(..excess);
            self.truncated = true;
        }
    }

    /// The last `limit` bytes seen so far.
    pub(crate) fn tail_bytes(&self) -> &[u8] {
        &self.bytes[self.bytes.len().saturating_sub(self.limit)..]
    }

    pub(crate) fn into_text(mut self) -> String {
        self.trim();
        let text = clean_output(&String::from_utf8_lossy(&self.bytes));
        if self.truncated {
            format!("{OMITTED}{text}")
        } else {
            text
        }
    }
}

/// Removes ANSI escape sequences (CSI `ESC [ … final`, OSC `ESC ] … BEL|ESC \`, two-byte
/// `ESC x`), turns `\r\n` into `\n`, and keeps only the text after the last `\r` of each line so
/// progress redraws collapse to their final state.
pub(crate) fn clean_output(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for next in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&next) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(next) = chars.next() {
                    if next == '\u{7}' {
                        break;
                    }
                    if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    plain
        .replace("\r\n", "\n")
        .split('\n')
        .map(|line| line.rsplit('\r').next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(unix)]
pub(crate) fn spawn_retrying(command: &mut Command) -> std::io::Result<Child> {
    // ETXTBSY: a script written a moment ago can still be open for writing in a child forked by
    // another thread (parallel tests, or the user's editor). It clears within milliseconds.
    const ETXTBSY: i32 = 26;
    let mut attempts = 0;
    loop {
        match command.spawn() {
            Err(error) if error.raw_os_error() == Some(ETXTBSY) && attempts < 5 => {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

#[cfg(not(unix))]
pub(crate) fn spawn_retrying(command: &mut Command) -> std::io::Result<Child> {
    command.spawn()
}

/// Kills the program and, on Unix, every process in its group (it leads its own session and
/// process group, see `detach`), so a hook's test runner or linter dies with it. Only called
/// while the child is not yet reaped, so its pid (and therefore the group id) cannot have been
/// reused. On Windows a hook's `job` is terminated first, which takes every process the hook
/// started with it (#122); without a job only the direct child is terminated.
fn kill_tree(child: &mut Child, job: Option<&Job>) {
    #[cfg(windows)]
    if let Some(job) = job {
        job.terminate();
    }
    #[cfg(not(windows))]
    let _ = job;
    #[cfg(unix)]
    let group = child.id() as libc::pid_t;
    #[cfg(unix)]
    // SAFETY: plain syscall; the group id is the unreaped child's pid (see above).
    unsafe {
        libc::killpg(group, libc::SIGKILL);
    }
    let _ = child.kill();
    // A second sweep, once the program is dead (#349). On macOS, a `killpg` that lands while
    // the program is forking is believed to be able to miss the new child (Linux restarts such
    // a fork instead), and that child (a hook's background job) would outlive the cancel. Once
    // the program has exited, every fork it started has finished and its children are in the
    // group, so this sweep catches them. It covers only the program's own forks: a child of
    // another group member that was forking at the first `killpg` can still escape. The program
    // is not reaped yet, so its pid (the group id) can't have been reused.
    #[cfg(unix)]
    if exited_unreaped(group) {
        // SAFETY: as above.
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
}

/// Waits until the child `pid` has exited, without reaping it (`WNOWAIT`), so its pid stays
/// taken. False if that can't be waited for (then the caller's reap reports the error).
#[cfg(unix)]
fn exited_unreaped(pid: libc::pid_t) -> bool {
    loop {
        // SAFETY: `info` is a valid, zeroed out-parameter; `WNOWAIT` leaves the child unreaped.
        let result = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if result == 0 {
            return true;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return false;
        }
    }
}

/// Kills `child` and, on Unix, its process group (it was started `detach`ed), and reaps it.
pub(crate) fn kill_process_tree(child: &mut Child) {
    let _ = kill_and_reap(child, None);
}

/// Kills and reaps: never leaves a zombie behind.
fn kill_and_reap(child: &mut Child, job: Option<&Job>) -> std::io::Result<ExitStatus> {
    kill_tree(child, job);
    child.wait()
}

/// On Unix the program starts a new session (`setsid`): it leads its own process group, so
/// timeout/cancel can kill the whole tree (`kill_tree`), and it has no controlling terminal, so
/// a program that opens `/dev/tty` fails at once (`ENXIO`) instead of being stopped by `SIGTTIN`
/// when Browsitory was started from a terminal (#126). On Windows it gets no console window.
pub(crate) fn detach(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Not combined with `process_group(0)`: std applies that `setpgid` before `pre_exec`
        // closures, and a group leader can't call `setsid` (`EPERM`).
        // SAFETY: `setsid` is async-signal-safe; nothing else runs between fork and exec.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Windows `CreateProcess` flag: no console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Starts a hook suspended and puts it in a new job object (#122), so it can't start anything
/// outside the job (#180). The caller resumes it ([`job_windows::resume`]). Replaces `detach`'s
/// creation flags (`CREATE_NO_WINDOW` is kept).
#[cfg(windows)]
fn spawn_suspended_in_job(command: &mut Command) -> std::io::Result<(Child, Option<Job>)> {
    use std::os::windows::process::CommandExt;
    command.creation_flags(CREATE_NO_WINDOW | job_windows::CREATE_SUSPENDED);
    let child = spawn_retrying(command)?;
    let job = Job::assign(&child);
    Ok((child, job))
}

/// Starts a hook in its job and lets it run. A hook that can't be resumed is killed rather than
/// left suspended until the time limit.
#[cfg(windows)]
fn spawn_in_job(command: &mut Command) -> Result<(Child, Option<Job>), RunError> {
    spawn_in_job_with(command, &job_windows::resume)
}

/// `spawn_in_job` with `resume` in place of [`job_windows::resume`] (a test seam, #195).
#[cfg(windows)]
fn spawn_in_job_with(
    command: &mut Command,
    resume: &dyn Fn(&Child) -> std::io::Result<()>,
) -> Result<(Child, Option<Job>), RunError> {
    let (mut child, job) = spawn_suspended_in_job(command).map_err(RunError::Spawn)?;
    if let Err(error) = resume(&child) {
        let _ = kill_and_reap(&mut child, job.as_ref());
        return Err(RunError::Spawn(error));
    }
    Ok((child, job))
}

/// Writes `stdin` from its own thread so a program that prints a lot before reading stdin cannot
/// deadlock against us. A program that exits without reading closes its end (EPIPE, ignored);
/// that is reported through its exit status.
fn feed_stdin(child: &mut Child, stdin: Option<&[u8]>) {
    if let Some(input) = stdin {
        if let Some(mut child_stdin) = child.stdin.take() {
            let input = input.to_vec();
            std::thread::spawn(move || {
                let _ = child_stdin.write_all(&input);
            });
        }
    }
}

/// Polls `child` for exit, `cancel()` and the deadline. On cancel or timeout the program (and on
/// Unix its process group) is killed and reaped. Returns the exit status and whether it timed out.
fn wait_bounded(
    child: &mut Child,
    cancel: &dyn Fn() -> bool,
    timeout: Duration,
    job: Option<&Job>,
) -> Result<(ExitStatus, bool), RunError> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok((status, false)),
            Ok(None) => {}
            Err(error) => {
                let _ = kill_and_reap(child, job);
                return Err(RunError::Wait(error));
            }
        }
        if cancel() {
            let _ = kill_and_reap(child, job);
            return Err(RunError::Cancelled);
        }
        if started.elapsed() >= timeout {
            return kill_and_reap(child, job)
                .map(|status| (status, true))
                .map_err(RunError::Wait);
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

pub(crate) fn run_captured(
    command: Command,
    stdin: Option<&[u8]>,
    cancel: &dyn Fn() -> bool,
    timeout: Duration,
    limit: usize,
) -> Result<Captured, RunError> {
    let noting = runs::describe(&command);
    let result = run_captured_unnoted(command, stdin, cancel, timeout, limit);
    if let Some(noting) = noting {
        match &result {
            Ok(captured) => noting.note(
                captured.output.clone(),
                runs::exit_status(captured.success, captured.timed_out),
            ),
            Err(error) => noting.note_error(error),
        }
    }
    result
}

fn run_captured_unnoted(
    mut command: Command,
    stdin: Option<&[u8]>,
    cancel: &dyn Fn() -> bool,
    timeout: Duration,
    limit: usize,
) -> Result<Captured, RunError> {
    let (mut reader, writer) = std::io::pipe().map_err(RunError::Spawn)?;
    let writer_for_stderr = writer.try_clone().map_err(RunError::Spawn)?;
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(writer)
        .stderr(writer_for_stderr);
    detach(&mut command);
    #[cfg(windows)]
    let spawned = spawn_in_job(&mut command);
    #[cfg(not(windows))]
    let spawned = spawn_retrying(&mut command)
        .map(|child| (child, None::<Job>))
        .map_err(RunError::Spawn);
    // `command` still owns the pipe's write ends; until they close the reader never sees EOF.
    drop(command);
    let (mut child, job) = spawned?;

    // The reader drains the pipe continuously, so a chatty program never blocks on a full pipe.
    let buffer = Arc::new(Mutex::new(TailBuffer::new(limit)));
    let (done_tx, done_rx) = mpsc::channel();
    {
        let buffer = Arc::clone(&buffer);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => buffer
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push(&chunk[..read]),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = done_tx.send(());
        });
    }
    feed_stdin(&mut child, stdin);
    let (status, timed_out) = wait_bounded(&mut child, cancel, timeout, job.as_ref())?;
    let _ = done_rx.recv_timeout(DRAIN_GRACE);
    let collected = std::mem::replace(
        &mut *buffer.lock().unwrap_or_else(|error| error.into_inner()),
        TailBuffer::new(0),
    );
    Ok(Captured {
        success: status.success() && !timed_out,
        code: if timed_out { None } else { status.code() },
        output: collected.into_text(),
        timed_out,
    })
}

/// What `run_captured_split` collected.
#[derive(Debug)]
pub(crate) struct SplitCaptured {
    pub success: bool,
    pub timed_out: bool,
    /// The first `stdout_limit` bytes of stdout.
    pub stdout: Vec<u8>,
    /// More than `stdout_limit` bytes arrived: `stdout` is incomplete.
    pub stdout_overflowed: bool,
    /// The last `stderr_limit` bytes of stderr.
    pub stderr: String,
    /// Both pipes reached end-of-file. False when a process that inherited them (a background
    /// grandchild) kept them open past `DRAIN_GRACE`: `stdout` may then be incomplete.
    pub drained: bool,
}

/// Like `run_captured`, but with stdout and stderr kept apart, for programs whose stdout is data
/// (a signature) and whose stderr is diagnostics. Stdout keeps its *head* and reports overflow,
/// so a caller never mistakes a truncated result for a complete one; stderr keeps its tail.
pub(crate) fn run_captured_split(
    command: Command,
    stdin: Option<&[u8]>,
    cancel: &dyn Fn() -> bool,
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<SplitCaptured, RunError> {
    let noting = runs::describe(&command);
    let result =
        run_captured_split_unnoted(command, stdin, cancel, timeout, stdout_limit, stderr_limit);
    if let Some(noting) = noting {
        match &result {
            // Stdout is data (a signature); stderr says what the program did.
            Ok(captured) => noting.note(
                captured.stderr.clone(),
                runs::exit_status(captured.success, captured.timed_out),
            ),
            Err(error) => noting.note_error(error),
        }
    }
    result
}

fn run_captured_split_unnoted(
    mut command: Command,
    stdin: Option<&[u8]>,
    cancel: &dyn Fn() -> bool,
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<SplitCaptured, RunError> {
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    detach(&mut command);
    let mut child = spawn_retrying(&mut command).map_err(RunError::Spawn)?;
    drop(command);

    // Both pipes drain continuously, so a chatty program never blocks on a full pipe.
    let (done_tx, done_rx) = mpsc::channel();
    let head = Arc::new(Mutex::new((Vec::new(), false)));
    if let Some(mut out) = child.stdout.take() {
        let head = Arc::clone(&head);
        let done_tx = done_tx.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match out.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => {
                        let mut head = head.lock().unwrap_or_else(|error| error.into_inner());
                        let (bytes, overflowed) = &mut *head;
                        let room = stdout_limit.saturating_sub(bytes.len());
                        bytes.extend_from_slice(&chunk[..read.min(room)]);
                        if read > room {
                            *overflowed = true;
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = done_tx.send(());
        });
    } else {
        let _ = done_tx.send(());
    }
    let tail = Arc::new(Mutex::new(TailBuffer::new(stderr_limit)));
    if let Some(mut err) = child.stderr.take() {
        let tail = Arc::clone(&tail);
        let done_tx = done_tx.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match err.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => tail
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push(&chunk[..read]),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = done_tx.send(());
        });
    } else {
        let _ = done_tx.send(());
    }
    drop(done_tx);
    feed_stdin(&mut child, stdin);
    // No job for signing programs: a job kill on a signing timeout would also end a `gpg-agent`
    // that gpg auto-started during the call.
    let (status, timed_out) = wait_bounded(&mut child, cancel, timeout, None)?;
    // Both drains, sharing one grace period.
    let deadline = Instant::now() + DRAIN_GRACE;
    let mut drained = true;
    for _ in 0..2 {
        let left = deadline.saturating_duration_since(Instant::now());
        if done_rx.recv_timeout(left).is_err() {
            drained = false;
            break;
        }
    }
    let (stdout, stdout_overflowed) =
        std::mem::take(&mut *head.lock().unwrap_or_else(|error| error.into_inner()));
    let stderr = std::mem::replace(
        &mut *tail.lock().unwrap_or_else(|error| error.into_inner()),
        TailBuffer::new(0),
    );
    Ok(SplitCaptured {
        success: status.success() && !timed_out,
        timed_out,
        stdout,
        stdout_overflowed,
        stderr: stderr.into_text(),
        drained,
    })
}

// ---------------------------------------------------------------------------------------------
// External tools (batch 4f): command-line splitting, program lookup, detached spawn.
// ---------------------------------------------------------------------------------------------

/// Which quoting rules `split_command_line` applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandStyle {
    /// POSIX shell word splitting without any expansion: `'…'`, `"…"` (with `\"`, `\\`, `\$`,
    /// `` \` `` escapes) and a backslash escaping the next character outside quotes.
    Posix,
    /// `CommandLineToArgvW`: backslashes are literal unless they precede a `"`.
    Windows,
}

impl CommandStyle {
    pub fn native() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Posix
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SplitError {
    #[error("The command is empty.")]
    Empty,
    #[error("The command has an unclosed quote.")]
    UnclosedQuote,
}

#[derive(Debug, Error)]
pub enum LaunchError {
    #[error("Couldn't find the program '{0}'.")]
    NotFound(String),
    #[error(transparent)]
    Split(#[from] SplitError),
    #[error("Couldn't start '{program}': {source}")]
    Io {
        program: String,
        source: std::io::Error,
    },
}

/// Splits a user-configured command line into argv. Nothing is expanded: `$VAR`, `~`, globs,
/// `;`, `|` and backticks stay literal characters, because the result is never given to a
/// shell.
pub fn split_command_line(input: &str, style: CommandStyle) -> Result<Vec<String>, SplitError> {
    let words = match style {
        CommandStyle::Posix => split_posix(input)?,
        CommandStyle::Windows => split_windows(input)?,
    };
    if words.is_empty() {
        return Err(SplitError::Empty);
    }
    Ok(words)
}

fn split_posix(input: &str) -> Result<Vec<String>, SplitError> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => current.push(c),
                        None => return Err(SplitError::UnclosedQuote),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\' | '$' | '`')) => current.push(c),
                            Some(c) => {
                                current.push('\\');
                                current.push(c);
                            }
                            None => return Err(SplitError::UnclosedQuote),
                        },
                        Some(c) => current.push(c),
                        None => return Err(SplitError::UnclosedQuote),
                    }
                }
            }
            '\\' => {
                in_word = true;
                if let Some(c) = chars.next() {
                    current.push(c);
                }
            }
            c => {
                in_word = true;
                current.push(c);
            }
        }
    }
    if in_word {
        words.push(current);
    }
    Ok(words)
}

/// `CommandLineToArgvW` rules: 2n backslashes + `"` → n backslashes and a quote toggle; 2n+1
/// backslashes + `"` → n backslashes and a literal `"`; other backslashes are literal; `""`
/// inside quotes is a literal `"`. An unclosed quote is an error here (Windows tolerates it).
fn split_windows(input: &str) -> Result<Vec<String>, SplitError> {
    let chars: Vec<char> = input.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quoted = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            let start = i;
            while i < chars.len() && chars[i] == '\\' {
                i += 1;
            }
            let n = i - start;
            in_word = true;
            if i < chars.len() && chars[i] == '"' {
                current.extend(std::iter::repeat_n('\\', n / 2));
                if n % 2 == 1 {
                    current.push('"');
                    i += 1;
                }
            } else {
                current.extend(std::iter::repeat_n('\\', n));
            }
            continue;
        }
        if c == '"' {
            in_word = true;
            if quoted && chars.get(i + 1) == Some(&'"') {
                current.push('"');
                i += 2;
                continue;
            }
            quoted = !quoted;
            i += 1;
            continue;
        }
        if c.is_whitespace() && !quoted {
            if in_word {
                words.push(std::mem::take(&mut current));
                in_word = false;
            }
            i += 1;
            continue;
        }
        in_word = true;
        current.push(c);
        i += 1;
    }
    if quoted {
        return Err(SplitError::UnclosedQuote);
    }
    if in_word {
        words.push(current);
    }
    Ok(words)
}

/// Resolves `name` to an absolute program path through `PATH` (and `PATHEXT` on Windows).
pub fn find_program(name: &str) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string())
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        Vec::new()
    };
    find_program_in(name, &dirs, &exts)
}

/// `name` containing a path separator must be absolute and is returned when it exists (trying
/// `exts` too). A bare name is looked up in each **absolute** entry of `dirs`, in order. Relative
/// entries (`.`, `bin`) are skipped: they would resolve against Browsitory's current directory,
/// and a program must never be picked up from wherever that happens to be.
pub fn find_program_in(name: &str, dirs: &[PathBuf], exts: &[String]) -> Option<PathBuf> {
    let candidates = |base: PathBuf| -> Vec<PathBuf> {
        let mut out = Vec::new();
        if exts.is_empty() || base.extension().is_some() {
            out.push(base.clone());
        }
        for ext in exts {
            let mut with_ext = base.clone().into_os_string();
            with_ext.push(ext);
            out.push(PathBuf::from(with_ext));
        }
        out
    };
    if name.is_empty() {
        return None;
    }
    if name.contains('/') || name.contains('\\') {
        let path = PathBuf::from(name);
        if !path.is_absolute() {
            return None;
        }
        return candidates(path).into_iter().find(|p| is_program(p));
    }
    dirs.iter()
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| candidates(dir.join(name)))
        .find(|p| is_program(p))
}

/// A regular file with an execute bit (Unix, like a shell's `PATH` search), or on Windows any
/// file, including an app execution alias such as `WindowsApps\wt.exe`, which `metadata`
/// cannot follow.
fn is_program(path: &std::path::Path) -> bool {
    match std::fs::metadata(path) {
        #[cfg(unix)]
        Ok(meta) => {
            use std::os::unix::fs::PermissionsExt;
            meta.is_file() && meta.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        Ok(meta) => meta.is_file(),
        Err(_) => cfg!(windows) && std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_dir()),
    }
}

/// Git for Windows' `sh.exe`: next to the `git.exe` found on `PATH` (see
/// `hooks::sh_candidates`), else an `sh.exe` on `PATH`.
#[cfg(windows)]
pub fn find_sh() -> Option<PathBuf> {
    find_program("git.exe")
        .and_then(|git| {
            crate::hooks::sh_candidates(&git)
                .into_iter()
                .find(|path| path.is_file())
        })
        .or_else(|| find_program("sh.exe"))
}

/// A batch file (`.cmd`/`.bat`, such as VS Code's `code.cmd`) runs in `cmd.exe`, which would
/// flash or keep open a console window on Windows while the program waits (`code --wait`).
pub fn hides_console(program: &std::path::Path) -> bool {
    program
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
}

/// Variables that pin git to one repository/index/prefix. Removed from every spawned program:
/// a tool or terminal opened for one repository must not operate on whichever repository
/// Browsitory itself was launched for (from a git hook or alias, say).
pub(crate) const REPO_PINNING_ENV: [&str; 4] =
    ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"];

/// A program to start. `program` should be absolute (see `find_program`); `args` reach it
/// verbatim, with no shell in between.
#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, OsString)>,
    /// Windows `CREATE_NEW_CONSOLE` (a terminal such as `cmd /K`).
    pub new_console: bool,
    /// Windows `CREATE_NO_WINDOW` (`sh.exe` running a GUI tool).
    pub no_window: bool,
    pub capture_stderr: bool,
}

/// Starts `spec` as [`command`] sets it up.
pub fn spawn(spec: &SpawnSpec) -> Result<Child, LaunchError> {
    spawn_retrying(&mut command(spec)).map_err(|source| launch_error(&spec.program, source))
}

/// What a failed start of `program` reports: [`LaunchError::NotFound`] for a missing program.
pub fn launch_error(program: &std::path::Path, source: std::io::Error) -> LaunchError {
    let program = program.display().to_string();
    if source.kind() == std::io::ErrorKind::NotFound {
        LaunchError::NotFound(program)
    } else {
        LaunchError::Io { program, source }
    }
}

/// The command that starts `spec`: stdin/stdout null; stderr null or piped. Unix: its own
/// process group, so a Ctrl+C in the terminal Browsitory was started from does not take the
/// tool down. Windows: `CREATE_NEW_PROCESS_GROUP` plus the console flags above.
pub fn command(spec: &SpawnSpec) -> Command {
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(if spec.capture_stderr {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    for key in REPO_PINNING_ENV {
        command.env_remove(key);
    }
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let mut flags = CREATE_NEW_PROCESS_GROUP;
        if spec.new_console {
            flags |= CREATE_NEW_CONSOLE;
        } else if spec.no_window {
            flags |= CREATE_NO_WINDOW;
        }
        command.creation_flags(flags);
    }
    command
}

/// Whether a process with this id is running (#129). `false` for 0 and ids no process can
/// have. A reused id reads as running: callers use this only to keep something longer.
#[cfg(unix)]
pub(crate) fn process_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 sends nothing; it only checks that the process exists.
    let result = unsafe { libc::kill(pid, 0) };
    // EPERM: it exists but belongs to someone else.
    result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Whether a process with this id is running (#129). `false` for 0 and ids no process can
/// have. A reused id reads as running: callers use this only to keep something longer.
#[cfg(windows)]
pub(crate) fn process_alive(pid: u32) -> bool {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const ERROR_ACCESS_DENIED: i32 = 5;
    if pid == 0 {
        return false;
    }
    // SAFETY: plain Win32 calls; the handle is closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            // A process we may not query still exists; anything else (no such id) doesn't.
            return std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED);
        }
        let mut code = 0;
        let ok = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        ok != 0 && code == STILL_ACTIVE
    }
}

/// Spawns and reaps on a background thread, so no zombie is left behind.
pub fn spawn_detached(spec: &SpawnSpec) -> Result<(), LaunchError> {
    let mut child = spawn(spec)?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Reads `source` until EOF on its own thread, keeping only the last `cap` bytes. Draining to
/// the end means a chatty tool never blocks on (or dies of `SIGPIPE` from) a full pipe.
pub(crate) fn drain_tail(
    mut source: impl Read + Send + 'static,
    cap: usize,
) -> (Arc<Mutex<TailBuffer>>, JoinHandle<()>) {
    let tail = Arc::new(Mutex::new(TailBuffer::new(cap)));
    let sink = Arc::clone(&tail);
    let handle = std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match source.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => sink
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(&chunk[..n]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    (tail, handle)
}

/// The last three non-empty lines (escape sequences removed, lossy UTF-8), or "no output".
pub fn tail_text(bytes: &[u8]) -> String {
    let text = clean_output(&String::from_utf8_lossy(bytes));
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = lines[lines.len().saturating_sub(3)..].join("\n");
    if tail.is_empty() {
        "no output".to_string()
    } else {
        tail
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use CommandStyle::{Posix, Windows};

    fn split(input: &str, style: CommandStyle) -> Vec<String> {
        split_command_line(input, style).unwrap()
    }

    #[test]
    fn posix_splits_on_whitespace_and_honours_quotes_and_escapes() {
        assert_eq!(
            split("code  --goto \"{file}:{line}\"", Posix),
            ["code", "--goto", "{file}:{line}"]
        );
        assert_eq!(
            split(r#"'a b' c\ d "e\"f" "g\h" '\n'"#, Posix),
            ["a b", "c d", "e\"f", "g\\h", "\\n"]
        );
        assert_eq!(split(r#"x "" y"#, Posix), ["x", "", "y"]);
        // No shell: `$`, `;`, `|` and backticks are plain characters.
        assert_eq!(
            split("ed $HOME;rm `x` | y", Posix),
            ["ed", "$HOME;rm", "`x`", "|", "y"]
        );
    }

    #[test]
    fn posix_rejects_empty_and_unclosed_quotes() {
        assert_eq!(split_command_line("   ", Posix), Err(SplitError::Empty));
        assert_eq!(
            split_command_line("\"abc", Posix),
            Err(SplitError::UnclosedQuote)
        );
        assert_eq!(
            split_command_line("'abc", Posix),
            Err(SplitError::UnclosedQuote)
        );
    }

    #[test]
    fn windows_keeps_backslashes_literal_except_before_quotes() {
        assert_eq!(
            split(
                r#""C:\Program Files\Sublime Text\subl.exe" {file}:{line}"#,
                Windows
            ),
            [r"C:\Program Files\Sublime Text\subl.exe", "{file}:{line}"]
        );
        assert_eq!(split(r#"a\\\"b"#, Windows), [r#"a\"b"#]);
        assert_eq!(split(r#""a\\" b"#, Windows), [r"a\", "b"]);
        assert_eq!(split(r"C:\dir\ x", Windows), [r"C:\dir\", "x"]);
        assert_eq!(split(r#""say ""hi""""#, Windows), [r#"say "hi""#]);
        assert_eq!(split_command_line("  ", Windows), Err(SplitError::Empty));
        assert_eq!(
            split_command_line("\"abc", Windows),
            Err(SplitError::UnclosedQuote)
        );
    }

    #[test]
    fn find_program_in_searches_absolute_dirs_and_tries_extensions() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("tool"), "").unwrap();
        std::fs::write(dir.path().join("code.cmd"), "").unwrap();
        make_executable(&dir.path().join("tool"));
        make_executable(&dir.path().join("code.cmd"));
        let dirs = vec![
            PathBuf::from("/definitely/missing"),
            dir.path().to_path_buf(),
        ];
        assert_eq!(
            find_program_in("tool", &dirs, &[]),
            Some(dir.path().join("tool"))
        );
        let exts = vec![".EXE".to_string(), ".cmd".to_string()];
        assert_eq!(
            find_program_in("code", &dirs, &exts),
            Some(dir.path().join("code.cmd"))
        );
        assert_eq!(find_program_in("nope", &dirs, &exts), None);
        let explicit = dir.path().join("tool");
        assert_eq!(
            find_program_in(explicit.to_str().unwrap(), &[], &[]),
            Some(explicit)
        );
    }

    #[test]
    fn find_program_in_never_resolves_relative_to_the_current_directory() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join("bin")).unwrap();
        std::fs::write(dir.path().join("bin").join("tool"), "").unwrap();
        make_executable(&dir.path().join("bin").join("tool"));
        // A relative `PATH` entry (".", "bin") is skipped, and a relative explicit path is not
        // a program: either would resolve against whatever directory Browsitory runs in.
        let relative = vec![PathBuf::from("."), PathBuf::from("bin")];
        assert_eq!(find_program_in("tool", &relative, &[]), None);
        assert_eq!(find_program_in("bin/tool", &[], &[]), None);
        assert_eq!(find_program_in("./tool", &[], &[]), None);
    }

    fn make_executable(path: &std::path::Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(not(unix))]
        let _ = path;
    }

    #[cfg(unix)]
    #[test]
    fn find_program_in_skips_files_without_an_execute_bit() {
        let first = tempfile::TempDir::new().unwrap();
        let second = tempfile::TempDir::new().unwrap();
        std::fs::write(first.path().join("tool"), "").unwrap();
        std::fs::write(second.path().join("tool"), "").unwrap();
        make_executable(&second.path().join("tool"));
        let dirs = vec![first.path().to_path_buf(), second.path().to_path_buf()];
        assert_eq!(
            find_program_in("tool", &dirs, &[]),
            Some(second.path().join("tool"))
        );
    }

    #[test]
    fn drain_tail_keeps_only_the_last_bytes() {
        let input: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        let (tail, reader) = drain_tail(std::io::Cursor::new(input.clone()), 4096);
        reader.join().unwrap();
        let kept = tail.lock().unwrap().tail_bytes().to_vec();
        assert_eq!(kept, input[input.len() - 4096..].to_vec());
    }

    #[test]
    fn tail_text_keeps_the_last_three_non_empty_lines() {
        assert_eq!(tail_text(b"a\n\nb\nc\n  d  \n\n"), "b\nc\nd");
        assert_eq!(tail_text(b"\x1b[31moops\x1b[0m\r\n"), "oops");
        assert_eq!(tail_text(b""), "no output");
    }

    #[cfg(unix)]
    fn spec(program: &str, args: &[&str]) -> SpawnSpec {
        SpawnSpec {
            program: PathBuf::from(program),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: std::env::temp_dir(),
            env: vec![("BROWSITORY_TEST_VAR".into(), "a value".into())],
            new_console: false,
            no_window: false,
            capture_stderr: true,
        }
    }

    #[cfg(unix)]
    #[test]
    fn spawn_passes_argv_verbatim_and_sets_env() {
        // `$1` is a literal argument: no shell ever sees it.
        let mut child = spawn(&spec(
            "/bin/sh",
            &[
                "-c",
                "printf '%s|%s' \"$1\" \"$BROWSITORY_TEST_VAR\" >&2",
                "sh",
                "$(touch /nonexistent); x",
            ],
        ))
        .unwrap();
        let (tail, reader) = drain_tail(child.stderr.take().unwrap(), 4096);
        assert!(child.wait().unwrap().success());
        reader.join().unwrap();
        let text = String::from_utf8(tail.lock().unwrap().tail_bytes().to_vec()).unwrap();
        assert_eq!(text, "$(touch /nonexistent); x|a value");
    }

    #[test]
    fn spawning_a_missing_program_is_not_found() {
        let err = spawn(&SpawnSpec {
            program: PathBuf::from("browsitory-no-such-program"),
            args: Vec::new(),
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            new_console: false,
            no_window: false,
            capture_stderr: false,
        })
        .unwrap_err();
        assert!(matches!(err, LaunchError::NotFound(_)), "{err}");
    }

    #[test]
    fn tail_buffer_keeps_the_last_bytes_and_marks_truncation() {
        let mut buffer = TailBuffer::new(4);
        buffer.push(b"abc");
        buffer.push(b"defgh");
        assert_eq!(buffer.into_text(), "[… earlier output omitted …]\nefgh");

        let mut short = TailBuffer::new(8);
        short.push(b"ok\n");
        assert_eq!(short.into_text(), "ok\n");
    }

    #[test]
    fn tail_buffer_stays_bounded_for_a_chatty_program() {
        let mut buffer = TailBuffer::new(16);
        for _ in 0..10_000 {
            buffer.push(b"0123456789");
        }
        assert!(buffer.bytes.len() <= 32);
    }

    #[test]
    fn clean_output_strips_escapes_and_carriage_return_redraws() {
        assert_eq!(
            clean_output("\u{1b}[31merror\u{1b}[0m: bad\r\n"),
            "error: bad\n"
        );
        assert_eq!(clean_output("\u{1b}]0;title\u{7}done"), "done");
        assert_eq!(clean_output("10%\r50%\r100%\nnext"), "100%\nnext");
    }

    #[cfg(unix)]
    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[cfg(unix)]
    #[test]
    fn combines_stdout_and_stderr_in_order() {
        let captured = run_captured(
            sh("echo one; echo two >&2; echo three"),
            None,
            &|| false,
            Duration::from_secs(30),
            1024,
        )
        .unwrap();
        assert!(captured.success);
        assert!(!captured.timed_out);
        assert_eq!(captured.output, "one\ntwo\nthree\n");
    }

    #[cfg(unix)]
    #[test]
    fn delivers_stdin_and_reports_failure() {
        let captured = run_captured(
            sh("cat; exit 3"),
            Some(b"from stdin\n"),
            &|| false,
            Duration::from_secs(30),
            1024,
        )
        .unwrap();
        assert!(!captured.success);
        assert_eq!(captured.output, "from stdin\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_fills_the_pipe_does_not_deadlock() {
        // ~1 MiB of output, far beyond a pipe buffer, while we keep only the tail.
        let captured = run_captured(
            sh("i=0; while [ $i -lt 20000 ]; do echo 'line of output padding padding padding'; i=$((i+1)); done; echo last"),
            None,
            &|| false,
            Duration::from_secs(60),
            1024,
        )
        .unwrap();
        assert!(captured.success);
        assert!(captured
            .output
            .starts_with("[… earlier output omitted …]\n"));
        assert!(captured.output.ends_with("last\n"));
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_a_process_whose_grandchild_holds_the_pipe() {
        let timeout = Duration::from_millis(500);
        let started = Instant::now();
        let captured = run_captured(
            sh("sleep 30 & echo started; sleep 30"),
            None,
            &|| false,
            timeout,
            1024,
        )
        .unwrap();
        assert!(captured.timed_out);
        assert!(!captured.success);
        assert_eq!(captured.output, "started\n");
        // The output is the same if `killpg` missed the grandchild; only the time tells: a
        // surviving `sleep 30` holds the pipe open for the whole `DRAIN_GRACE` (#179), so the
        // call can't return before `timeout + DRAIN_GRACE`.
        assert!(
            started.elapsed() < timeout + DRAIN_GRACE,
            "waited for the pipe: the grandchild survived ({:?})",
            started.elapsed()
        );
    }

    /// A hook's background job that redirects its output (so it doesn't hold the pipe), says it
    /// started (`$MARKER.started`), and once the test has stopped the hook (`$MARKER.stopped`)
    /// writes `$MARKER`, then `$MARKER.done` once `$MARKER` is closed: a timeout or cancel must
    /// kill it too (#179). It waits for the test, not for a clock, so a slow runner can't let it
    /// write `$MARKER` before the kill (#349). It stops waiting when its temp dir is gone or
    /// after 30 seconds, so a failed test leaves no endless loop behind. On Unix a
    /// non-interactive `sh` has no job control, so the job stays in the hook's process group,
    /// which `kill_tree` kills with `killpg`; on Windows it is in the hook's job. The foreground
    /// command sleeps `foreground` seconds.
    #[cfg(any(unix, windows))]
    fn grandchild_script(foreground: u32) -> String {
        format!(
            r#"(: > "$MARKER.started"; i=0; while [ -e "$MARKER.started" ] && [ ! -e "$MARKER.stopped" ] && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done; echo alive > "$MARKER"; : > "$MARKER.done") >/dev/null 2>&1 & sleep {foreground}"#
        )
    }

    /// The time limits a marker timeout test tries, shortest first, until the background job
    /// had started before the limit hit (see `assert_a_timeout_kills_the_background_job`).
    #[cfg(any(unix, windows))]
    const MARKER_TIMEOUTS: [Duration; 4] = [
        Duration::from_millis(500),
        Duration::from_secs(2),
        Duration::from_secs(8),
        Duration::from_secs(30),
    ];

    /// How long to wait, after telling the hook's background job the hook was stopped, for a
    /// job that survived to write its marker (it looks every 0.1 seconds).
    #[cfg(any(unix, windows))]
    const MARKER_WAIT: Duration = Duration::from_secs(3);

    /// A temp dir for a marker test's files, with `marker` (`$MARKER`) in it. Dropping it, also
    /// when the test panics, creates `$MARKER.stopped` and then deletes the dir, so a background
    /// job that survived stops waiting and exits.
    #[cfg(any(unix, windows))]
    struct MarkerDir {
        marker: std::path::PathBuf,
        _dir: tempfile::TempDir,
    }

    #[cfg(any(unix, windows))]
    impl MarkerDir {
        fn new() -> Self {
            let dir = tempfile::TempDir::new().unwrap();
            MarkerDir {
                marker: dir.path().join("alive"),
                _dir: dir,
            }
        }
    }

    #[cfg(any(unix, windows))]
    impl Drop for MarkerDir {
        fn drop(&mut self) {
            let _ = std::fs::write(marker_with(&self.marker, ".stopped"), "");
        }
    }

    /// `marker` with `suffix` appended.
    #[cfg(any(unix, windows))]
    fn marker_with(marker: &std::path::Path, suffix: &str) -> std::path::PathBuf {
        let mut name = marker.as_os_str().to_owned();
        name.push(suffix);
        std::path::PathBuf::from(name)
    }

    /// `$MARKER.started`: without it, a test whose background job never ran would pass.
    #[cfg(any(unix, windows))]
    fn started_marker(marker: &std::path::Path) -> std::path::PathBuf {
        marker_with(marker, ".started")
    }

    /// A cancel that fires once the background job has started, so the test doesn't depend on
    /// how fast the runner starts it (#349).
    #[cfg(any(unix, windows))]
    fn cancel_once_started(marker: &std::path::Path) -> impl Fn() -> bool {
        let started = started_marker(marker);
        move || started.exists()
    }

    /// Tells a background job that survived to write `$MARKER` now (`$MARKER.stopped`), and
    /// waits up to `MARKER_WAIT` for it to finish (`$MARKER.done`).
    #[cfg(any(unix, windows))]
    fn release_survivor(marker: &std::path::Path) {
        std::fs::write(marker_with(marker, ".stopped"), "").unwrap();
        let done = marker_with(marker, ".done");
        let deadline = Instant::now() + MARKER_WAIT;
        while !done.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The marker test's verdict, after the hook was stopped.
    #[cfg(any(unix, windows))]
    fn assert_background_job_was_killed(marker: &std::path::Path) {
        assert!(
            started_marker(marker).exists(),
            "the background job never started, so this test proves nothing"
        );
        release_survivor(marker);
        assert!(!marker.exists(), "the background process survived");
    }

    /// A timeout test, without a race against the clock: `run` starts the hook
    /// (`grandchild_script`) with the given time limit and says whether it timed out. If the
    /// limit hit before the background job started, the try proves nothing and the next, longer
    /// limit is tried, so a fast runner needs only the first 500 ms (#349).
    #[cfg(any(unix, windows))]
    fn assert_a_timeout_kills_the_background_job(run: impl Fn(&std::path::Path, Duration) -> bool) {
        for limit in MARKER_TIMEOUTS {
            let dir = MarkerDir::new();
            assert!(run(&dir.marker, limit), "the hook didn't time out");
            if started_marker(&dir.marker).exists() {
                assert_background_job_was_killed(&dir.marker);
                return;
            }
        }
        panic!(
            "the background job never started before the time limit, so this test proves nothing"
        );
    }

    /// `sh -c script` with `MARKER` pointing at `marker`.
    #[cfg(unix)]
    fn sh_with_marker(script: &str, marker: &std::path::Path) -> Command {
        let mut command = sh(script);
        command.env("MARKER", marker);
        command
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_a_hooks_background_grandchild_on_unix() {
        assert_a_timeout_kills_the_background_job(|marker, limit| {
            run_captured(
                sh_with_marker(&grandchild_script(30), marker),
                None,
                &|| false,
                limit,
                1024,
            )
            .unwrap()
            .timed_out
        });
    }

    #[cfg(unix)]
    #[test]
    fn cancel_kills_a_hooks_background_grandchild_on_unix() {
        let dir = MarkerDir::new();
        let result = run_captured(
            sh_with_marker(&grandchild_script(30), &dir.marker),
            None,
            &cancel_once_started(&dir.marker),
            Duration::from_secs(60),
            1024,
        );
        assert!(matches!(result, Err(RunError::Cancelled)));
        assert_background_job_was_killed(&dir.marker);
    }

    /// The control for the marker tests above (#179, D2-A): the same hook started without its
    /// own process group (no `detach`), so `killpg` finds no group and only `sh` is killed. Its
    /// background job then survives and writes the marker, which shows the marker tests can
    /// fail. The survivor exits right after writing the marker, and the orphaned foreground
    /// `sleep 5` a few seconds later.
    #[cfg(unix)]
    #[test]
    fn without_its_own_group_a_background_grandchild_survives() {
        let dir = MarkerDir::new();
        let marker = &dir.marker;
        let mut command = sh_with_marker(&grandchild_script(5), marker);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = spawn_retrying(&mut command).unwrap();
        let result = wait_bounded(
            &mut child,
            &cancel_once_started(marker),
            Duration::from_secs(60),
            None,
        );
        assert!(matches!(result, Err(RunError::Cancelled)));
        release_survivor(marker);
        assert!(
            marker.exists(),
            "the background process died without a process group kill: the marker tests prove nothing"
        );
    }

    /// `exited_unreaped(pid)` on a thread; `None` if it hasn't returned within 30 seconds.
    #[cfg(unix)]
    fn exited_unreaped_within_30s(pid: libc::pid_t) -> Option<bool> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(exited_unreaped(pid));
        });
        rx.recv_timeout(Duration::from_secs(30)).ok()
    }

    /// `kill_tree`'s second sweep (#349) needs the program dead but its pid still taken.
    #[cfg(unix)]
    #[test]
    fn exited_unreaped_waits_for_the_exit_and_leaves_the_child_to_reap() {
        let mut child = spawn_retrying(&mut sh("sleep 0.3; exit 3")).unwrap();
        let Some(exited) = exited_unreaped_within_30s(child.id() as libc::pid_t) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("exited_unreaped didn't return within 30 s");
        };
        assert!(exited);
        // It has exited (no waiting here) and nobody reaped it yet.
        let status = child.try_wait().unwrap().expect("the child has exited");
        assert_eq!(status.code(), Some(3));
        // Not our child (`init`): nothing to wait for.
        assert_eq!(exited_unreaped_within_30s(1), Some(false));
    }

    #[cfg(unix)]
    #[test]
    fn cancel_stops_the_process() {
        let started = Instant::now();
        let result = run_captured(
            sh("sleep 30"),
            None,
            &|| true,
            Duration::from_secs(60),
            1024,
        );
        assert!(matches!(result, Err(RunError::Cancelled)));
        // Generous bound: only proves we did not wait for `sleep 30`.
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_missing_program_is_a_spawn_error() {
        let result = run_captured(
            Command::new("browsitory-no-such-program"),
            None,
            &|| false,
            Duration::from_secs(1),
            1024,
        );
        assert!(
            matches!(result, Err(RunError::Spawn(ref error)) if error.kind() == std::io::ErrorKind::NotFound)
        );
    }

    #[cfg(unix)]
    #[test]
    fn split_keeps_stdout_and_stderr_apart() {
        let captured = run_captured_split(
            sh("printf out; printf err >&2"),
            None,
            &|| false,
            Duration::from_secs(30),
            1024,
            1024,
        )
        .unwrap();
        assert!(captured.success);
        assert!(captured.drained);
        assert_eq!(captured.stdout, b"out");
        assert_eq!(captured.stderr, "err");
        assert!(!captured.stdout_overflowed);
    }

    #[cfg(unix)]
    #[test]
    fn split_feeds_stdin() {
        let captured = run_captured_split(
            sh("cat"),
            Some(b"payload"),
            &|| false,
            Duration::from_secs(30),
            1024,
            1024,
        )
        .unwrap();
        assert_eq!(captured.stdout, b"payload");
    }

    #[cfg(unix)]
    #[test]
    fn split_times_out_and_kills_the_group() {
        let captured = run_captured_split(
            sh("sleep 30 & echo started; sleep 30"),
            None,
            &|| false,
            Duration::from_millis(300),
            1024,
            1024,
        )
        .unwrap();
        assert!(captured.timed_out);
        assert!(!captured.success);
        assert_eq!(captured.stdout, b"started\n");
        // A surviving grandchild would hold the pipes past `DRAIN_GRACE`, so they wouldn't have
        // reached end-of-file (#179).
        assert!(
            captured.drained,
            "the grandchild survived and held the pipes"
        );
    }

    #[cfg(unix)]
    #[test]
    fn split_timeout_kills_a_background_grandchild() {
        assert_a_timeout_kills_the_background_job(|marker, limit| {
            run_captured_split(
                sh_with_marker(&grandchild_script(30), marker),
                None,
                &|| false,
                limit,
                1024,
                1024,
            )
            .unwrap()
            .timed_out
        });
    }

    #[cfg(unix)]
    #[test]
    fn split_cancel_kills_a_background_grandchild() {
        let dir = MarkerDir::new();
        let result = run_captured_split(
            sh_with_marker(&grandchild_script(30), &dir.marker),
            None,
            &cancel_once_started(&dir.marker),
            Duration::from_secs(60),
            1024,
            1024,
        );
        assert!(matches!(result, Err(RunError::Cancelled)));
        assert_background_job_was_killed(&dir.marker);
    }

    #[cfg(unix)]
    #[test]
    fn split_cancel_stops_the_program() {
        let started = Instant::now();
        let result = run_captured_split(
            sh("sleep 30"),
            None,
            &|| started.elapsed() > Duration::from_millis(100),
            Duration::from_secs(60),
            1024,
            1024,
        );
        assert!(matches!(result, Err(RunError::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[cfg(unix)]
    #[test]
    fn split_reports_stdout_overflow_and_keeps_the_head() {
        let captured = run_captured_split(
            sh("head -c 2000 /dev/zero; echo tail >&2"),
            None,
            &|| false,
            Duration::from_secs(30),
            1000,
            1024,
        )
        .unwrap();
        assert!(captured.stdout_overflowed);
        assert_eq!(captured.stdout.len(), 1000);
        assert_eq!(captured.stderr, "tail\n");
    }

    #[test]
    fn split_spawn_failure_is_a_spawn_error() {
        let result = run_captured_split(
            Command::new("browsitory-no-such-program"),
            None,
            &|| false,
            Duration::from_secs(1),
            1024,
            1024,
        );
        assert!(
            matches!(result, Err(RunError::Spawn(ref error)) if error.kind() == std::io::ErrorKind::NotFound)
        );
    }

    /// `pid pgrp sid tty_nr` of the shell, from `/proc/$$/stat` (field 2, the command name, may
    /// contain spaces, so everything up to ") " is dropped first).
    #[cfg(target_os = "linux")]
    const SESSION_PROBE: &str = r#"read -r s < /proc/$$/stat; set -- ${s#*) }; echo "$$ $3 $4 $5""#;

    #[cfg(target_os = "linux")]
    fn assert_leads_its_own_session_without_a_terminal(line: &str) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(fields.len(), 4, "unexpected probe output {line:?}");
        let (pid, pgrp, sid, tty_nr) = (fields[0], fields[1], fields[2], fields[3]);
        assert_eq!(pid, pgrp, "the program leads its process group");
        assert_eq!(pid, sid, "the program leads its own session");
        assert_eq!(tty_nr, "0", "the program has no controlling terminal");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn captured_program_leads_its_own_session_without_a_terminal() {
        let captured = run_captured(
            sh(SESSION_PROBE),
            None,
            &|| false,
            Duration::from_secs(10),
            1024,
        )
        .unwrap();
        assert!(captured.success, "{}", captured.output);
        assert_leads_its_own_session_without_a_terminal(&captured.output);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn split_program_leads_its_own_session_without_a_terminal() {
        let captured = run_captured_split(
            sh(SESSION_PROBE),
            None,
            &|| false,
            Duration::from_secs(10),
            1024,
            1024,
        )
        .unwrap();
        assert!(captured.success, "{}", captured.stderr);
        assert_leads_its_own_session_without_a_terminal(&String::from_utf8_lossy(&captured.stdout));
    }

    #[cfg(unix)]
    const TTY_PROBE: &str = "if (: < /dev/tty) 2>/dev/null; then echo tty; else echo none; fi";

    /// Only discriminates when the test runner has a controlling terminal: without one (CI),
    /// `/dev/tty` fails either way. With one, a program in a background process group of that
    /// terminal's session would be stopped by `SIGTTIN` instead.
    /// `a_program_opening_dev_tty_fails_at_once_under_a_terminal` runs the same check under a
    /// terminal it creates, so it discriminates everywhere (#179).
    #[cfg(unix)]
    #[test]
    fn a_program_opening_dev_tty_fails_at_once() {
        let started = Instant::now();
        let captured = run_captured(
            sh(TTY_PROBE),
            None,
            &|| false,
            Duration::from_secs(30),
            1024,
        )
        .unwrap();
        assert_eq!(captured.output, "none\n");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// The inner half of `a_program_opening_dev_tty_fails_at_once_under_a_terminal`, which runs
    /// this test binary again with only this test, in a new session whose controlling terminal
    /// is a pty. Does nothing when run any other way.
    #[cfg(unix)]
    #[test]
    #[ignore = "run by a_program_opening_dev_tty_fails_at_once_under_a_terminal"]
    fn tty_probe_inner() {
        if std::env::var_os("BROWSITORY_TTY_PROBE").is_none() {
            return;
        }
        assert!(
            std::fs::File::open("/dev/tty").is_ok(),
            "the probe has no controlling terminal, so it proves nothing"
        );
        let started = Instant::now();
        let captured = run_captured(
            sh(TTY_PROBE),
            None,
            &|| false,
            Duration::from_secs(30),
            1024,
        )
        .unwrap();
        assert_eq!(captured.output, "none\n", "the hook could open /dev/tty");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// #179 (D1-A): `/dev/tty` with a real controlling terminal, also on CI. Creates a pty, starts
    /// `tty_probe_inner` in a new session with the pty as its controlling terminal, and checks
    /// that it passed: a hook started from there can't open `/dev/tty`.
    #[cfg(unix)]
    #[test]
    fn a_program_opening_dev_tty_fails_at_once_under_a_terminal() {
        use std::ffi::{CStr, OsStr};
        use std::os::fd::{FromRawFd, OwnedFd};
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::process::CommandExt;

        // Close-on-exec, so programs started by other tests running in parallel don't inherit
        // the master (Linux takes the flag at open; elsewhere `fcntl` sets it right after).
        #[cfg(target_os = "linux")]
        const MASTER_FLAGS: libc::c_int = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
        #[cfg(not(target_os = "linux"))]
        const MASTER_FLAGS: libc::c_int = libc::O_RDWR | libc::O_NOCTTY;

        // SAFETY: plain libc calls on a descriptor owned here. Linux uses the reentrant
        // `ptsname_r`; elsewhere `ptsname`'s static buffer is copied at once (no other test
        // calls it).
        let (master, slave_name) = unsafe {
            let fd = libc::posix_openpt(MASTER_FLAGS);
            assert!(fd >= 0, "posix_openpt: {}", std::io::Error::last_os_error());
            let master = OwnedFd::from_raw_fd(fd);
            assert_ne!(
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC),
                -1,
                "{}",
                std::io::Error::last_os_error()
            );
            assert_eq!(libc::grantpt(fd), 0, "{}", std::io::Error::last_os_error());
            assert_eq!(libc::unlockpt(fd), 0, "{}", std::io::Error::last_os_error());
            #[cfg(target_os = "linux")]
            let name = {
                let mut buffer = [0 as libc::c_char; 128];
                let result = libc::ptsname_r(fd, buffer.as_mut_ptr(), buffer.len());
                assert_eq!(
                    result,
                    0,
                    "ptsname_r: {}",
                    std::io::Error::from_raw_os_error(result)
                );
                OsStr::from_bytes(CStr::from_ptr(buffer.as_ptr()).to_bytes()).to_owned()
            };
            #[cfg(not(target_os = "linux"))]
            let name = {
                let name = libc::ptsname(fd);
                assert!(!name.is_null(), "{}", std::io::Error::last_os_error());
                OsStr::from_bytes(CStr::from_ptr(name).to_bytes()).to_owned()
            };
            (master, name)
        };
        let slave = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY)
            .open(&slave_name)
            .unwrap();

        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "process::tests::tty_probe_inner",
                "--ignored",
                "--nocapture",
                "--color",
                "never",
            ])
            .env("BROWSITORY_TTY_PROBE", "1")
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave));
        // SAFETY: `setsid` and `ioctl` are async-signal-safe; stdio is already the pty slave.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().unwrap();
        // Our copies of the slave must close, or reading the master never ends.
        drop(command);

        let (output_tx, output_rx) = mpsc::channel();
        let mut master = std::fs::File::from(master);
        std::thread::spawn(move || {
            let mut output = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match master.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => output.extend_from_slice(&chunk[..read]),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    // Linux: EIO once every slave descriptor is closed.
                    Err(_) => break,
                }
            }
            let _ = output_tx.send(output);
        });

        let deadline = Instant::now() + Duration::from_secs(30);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the probe under a terminal didn't finish within 30 s");
            }
            std::thread::sleep(POLL_INTERVAL);
        };
        let output = output_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_default();
        let output = String::from_utf8_lossy(&output);
        assert!(status.success(), "the probe failed: {output}");
        // An exact filter that matched nothing would also succeed.
        assert!(
            output.contains("1 passed"),
            "the probe didn't run: {output}"
        );
    }

    /// Git for Windows' `sh.exe` running `script`, with `MARKER` pointing at `marker`; None
    /// when sh.exe is missing, which fails the test on CI (`test_support::require`, #1113).
    #[cfg(windows)]
    fn windows_sh(script: &str, marker: &std::path::Path) -> Option<Command> {
        let sh = find_sh();
        if !test_support::require("Git for Windows' sh.exe", sh.is_some()) {
            return None;
        }
        let sh = sh?;
        let mut command = Command::new(sh);
        command.args(["-c", script]).env("MARKER", marker);
        Some(command)
    }

    #[cfg(windows)]
    #[test]
    fn timeout_kills_a_hooks_background_grandchild_on_windows() {
        if !test_support::require("Git for Windows' sh.exe", find_sh().is_some()) {
            return;
        }
        assert_a_timeout_kills_the_background_job(|marker, limit| {
            let command = windows_sh(&grandchild_script(30), marker).unwrap();
            run_captured(command, None, &|| false, limit, 1024)
                .unwrap()
                .timed_out
        });
    }

    #[cfg(windows)]
    #[test]
    fn cancel_kills_a_hooks_background_grandchild_on_windows() {
        let dir = MarkerDir::new();
        let Some(command) = windows_sh(&grandchild_script(30), &dir.marker) else {
            return;
        };
        let result = run_captured(
            command,
            None,
            &cancel_once_started(&dir.marker),
            Duration::from_secs(60),
            1024,
        );
        assert!(matches!(result, Err(RunError::Cancelled)));
        assert_background_job_was_killed(&dir.marker);
    }

    /// The control for the job tests above (#179, D2-A): the same hook started without a job
    /// (`detach` only, as before #122), so a cancel kills only `sh.exe`. Its background job then
    /// survives and writes the marker, which shows those tests can fail. `release_survivor`
    /// waits for `$MARKER.done`, written once the marker is closed, so the temp dir's cleanup
    /// doesn't race a file still open. The orphaned foreground `sleep 5` exits a few seconds
    /// later by itself.
    #[cfg(windows)]
    #[test]
    fn without_a_job_a_background_grandchild_survives_on_windows() {
        let dir = MarkerDir::new();
        let marker = &dir.marker;
        let Some(mut command) = windows_sh(&grandchild_script(5), marker) else {
            return;
        };
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        detach(&mut command);
        let mut child = spawn_retrying(&mut command).unwrap();
        let result = wait_bounded(
            &mut child,
            &cancel_once_started(marker),
            Duration::from_secs(60),
            None,
        );
        assert!(matches!(result, Err(RunError::Cancelled)));
        release_survivor(marker);
        assert!(
            marker.exists() && marker_with(marker, ".done").exists(),
            "the background process died without a job: the job tests prove nothing"
        );
    }

    #[cfg(windows)]
    #[link(name = "kernel32")]
    extern "system" {
        fn IsProcessInJob(
            process: *mut std::ffi::c_void,
            job: *mut std::ffi::c_void,
            result: *mut i32,
        ) -> i32;
        fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> *mut std::ffi::c_void;
        fn WaitForSingleObject(handle: *mut std::ffi::c_void, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(process: *mut std::ffi::c_void, exit_code: *mut u32) -> i32;
    }

    /// #195: a hook whose threads can't be resumed is killed at once (with its job) and the
    /// spawn fails with the resume's error, rather than the hook sitting suspended until its
    /// time limit. The resume failure is injected; `cmd /C exit 0` would exit with 0 had it run.
    #[cfg(windows)]
    #[test]
    fn a_hook_that_cannot_be_resumed_is_killed() {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        const SYNCHRONIZE: u32 = 0x0010_0000;
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        let mut command = Command::new("cmd");
        command
            .args(["/C", "exit", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        detach(&mut command);
        let process = std::cell::RefCell::new(None);
        let result = spawn_in_job_with(&mut command, &|child| {
            let access = SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
            // SAFETY: plain call; the result is checked before use.
            let handle = unsafe { OpenProcess(access, 0, child.id()) };
            assert!(!handle.is_null(), "{}", std::io::Error::last_os_error());
            // SAFETY: a new, valid handle nothing else owns; closed exactly once, on drop.
            *process.borrow_mut() = Some(unsafe { OwnedHandle::from_raw_handle(handle) });
            Err(std::io::Error::other("resume refused"))
        });
        let error = match result {
            Err(RunError::Spawn(error)) => error,
            Err(other) => panic!("not a spawn error: {other:?}"),
            Ok((child, _job)) => {
                drop(job_windows::KillOnDrop(child));
                panic!("the hook was started although it couldn't be resumed");
            }
        };
        assert_eq!(error.to_string(), "resume refused");
        let process = process.into_inner().expect("resume was never called");
        // SAFETY: the handle is open and has SYNCHRONIZE access.
        let waited = unsafe { WaitForSingleObject(process.as_raw_handle(), 0) };
        assert_eq!(
            waited, 0,
            "the hook is still there (WAIT_OBJECT_0 expected)"
        );
        let mut exit_code = 0;
        // SAFETY: the handle is open with query access; `exit_code` is a writable DWORD.
        let ok = unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut exit_code) };
        assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
        assert_eq!(exit_code, 1, "the hook ran instead of being killed");
    }

    /// #180: the hook is in its job before it has run a single instruction, so nothing it starts
    /// can escape the job.
    #[cfg(windows)]
    #[test]
    fn a_hook_is_in_its_job_before_it_runs() {
        use std::os::windows::io::AsRawHandle;
        let mut command = Command::new("cmd");
        command
            .args(["/C", "exit", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        detach(&mut command);
        let (child, job) = spawn_suspended_in_job(&mut command).unwrap();
        // Killed and reaped on drop, so a failing assertion never leaves a suspended cmd.exe.
        let mut child = job_windows::KillOnDrop(child);
        let job = job.expect("no job");
        let mut in_job = 0;
        // SAFETY: both handles are open (`child` is not yet waited on, `job` is owned here);
        // `in_job` is a writable BOOL.
        let ok = unsafe { IsProcessInJob(child.0.as_raw_handle(), job.handle(), &mut in_job) };
        assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
        assert_ne!(in_job, 0, "the hook is not in its job");
        // The real regression check: `IsProcessInJob` above would also pass for a hook assigned
        // right after an unsuspended spawn (the #180 race is too short to lose reliably), but
        // `cmd /C exit 0` that hasn't exited after 300 ms proves it was still suspended.
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "the hook ran before it was resumed"
        );
        job_windows::resume(&child.0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while child.0.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the hook never ran after resume");
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    /// A hook started suspended still runs to completion, with its output (#180).
    #[cfg(windows)]
    #[test]
    fn run_captured_runs_a_windows_program() {
        let mut command = Command::new("cmd");
        command.args(["/C", "echo", "ran"]);
        let captured =
            run_captured(command, None, &|| false, Duration::from_secs(30), 1024).unwrap();
        assert!(!captured.timed_out);
        assert!(captured.success, "{}", captured.output);
        assert_eq!(captured.output.trim_end(), "ran");
    }

    /// D6-A: only a timeout or cancel kills the job, as on Unix.
    #[cfg(windows)]
    #[test]
    fn a_normal_exit_leaves_a_hooks_background_process_running_on_windows() {
        let dir = MarkerDir::new();
        let marker = &dir.marker;
        let Some(command) = windows_sh(
            r#"(sleep 2; echo alive > "$MARKER") >/dev/null 2>&1 & exit 0"#,
            marker,
        ) else {
            return;
        };
        let captured =
            run_captured(command, None, &|| false, Duration::from_secs(30), 1024).unwrap();
        assert!(captured.success, "{}", captured.output);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !marker.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(marker.exists(), "the background process was killed");
    }
}
