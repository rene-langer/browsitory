//! What the hosts write to their log for a bug report (#1491): the start line (app version, OS,
//! libgit2), panics with their thread and a backtrace, and the stderr logger the VSCode sidecar
//! uses. The desktop app's log plugin writes the same `log` records to `browsitory.log`.

use std::backtrace::Backtrace;
use std::fmt::Display;
use std::io::Write;

/// The start line: the app's version, the host, the OS and its architecture, and libgit2's version.
pub fn startup_report(host: &str, version: &str) -> String {
    let (major, minor, rev) = git2::Version::get().libgit2_version();
    format!(
        "Browsitory {version} ({host}) on {} {}, libgit2 {major}.{minor}.{rev}",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// Logs `startup_report` once, at the start of the host.
pub fn log_startup(host: &str, version: &str) {
    log::info!("{}", startup_report(host, version));
}

/// A panic's log entry: the thread it happened on (a repository's worker names its repository),
/// the panic's message and location, and the backtrace.
pub fn panic_report(thread: Option<&str>, panic: &dyn Display, backtrace: &dyn Display) -> String {
    let thread = thread.unwrap_or("<unnamed>");
    format!("panic on thread '{thread}': {panic}\nstack backtrace:\n{backtrace}")
}

/// Logs every panic as an error with `panic_report`. With `chain`, the hook that was installed
/// before (Rust's default prints to stderr) runs after it.
pub fn install_panic_hook(chain: bool) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let backtrace = Backtrace::force_capture();
        log::error!("{}", panic_report(thread.name(), info, &backtrace));
        log::logger().flush();
        if chain {
            previous(info);
        }
    }));
}

/// The name of the worker thread of the repository `key` names.
pub(crate) fn worker_thread_name(key: &str) -> String {
    format!("repo worker {key}")
}

/// One stderr line of the sidecar's logger, which the extension shows in its output channel.
pub fn stderr_line(level: log::Level, message: &dyn Display) -> String {
    match level {
        log::Level::Error => format!("browsitory: error: {message}"),
        _ => format!("browsitory: {message}"),
    }
}

struct StderrLogger;

impl log::Log for StderrLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            // One write per line, so lines from several threads don't interleave.
            let line = format!("{}\n", stderr_line(record.level(), record.args()));
            let _ = std::io::stderr().lock().write_all(line.as_bytes());
        }
    }

    fn flush(&self) {
        let _ = std::io::stderr().flush();
    }
}

/// The VSCode sidecar's logger: warnings and notes to stderr, which the extension's output
/// channel shows. Does nothing when a logger is already set.
pub fn init_stderr_logger() {
    if log::set_logger(&StderrLogger).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_report_names_the_version_host_os_architecture_and_libgit2() {
        let report = startup_report("desktop app", "1.2.3");
        let (major, minor, rev) = git2::Version::get().libgit2_version();
        assert_eq!(
            report,
            format!(
                "Browsitory 1.2.3 (desktop app) on {} {}, libgit2 {major}.{minor}.{rev}",
                std::env::consts::OS,
                std::env::consts::ARCH
            )
        );
    }

    #[test]
    fn a_panic_report_names_the_thread_and_carries_the_message_and_backtrace() {
        let report = panic_report(
            Some("repo worker /home/me/project"),
            &"panicked at src/worker.rs:10:5:\nboom",
            &"   0: repo_service::worker::run",
        );
        assert_eq!(
            report,
            "panic on thread 'repo worker /home/me/project': panicked at src/worker.rs:10:5:\nboom\n\
             stack backtrace:\n   0: repo_service::worker::run"
        );
    }

    #[test]
    fn a_panic_report_on_an_unnamed_thread_says_so() {
        let report = panic_report(None, &"boom", &"<backtrace>");
        assert!(
            report.starts_with("panic on thread '<unnamed>': boom\n"),
            "{report}"
        );
    }

    #[test]
    fn a_worker_thread_is_named_after_its_repository() {
        assert_eq!(
            worker_thread_name("/home/me/project"),
            "repo worker /home/me/project"
        );
    }

    #[test]
    fn the_sidecar_logs_notes_warnings_and_errors_but_no_debug_output() {
        use log::Log;
        let enabled = |level| StderrLogger.enabled(&log::Metadata::builder().level(level).build());
        assert!(enabled(log::Level::Error));
        assert!(enabled(log::Level::Warn));
        assert!(enabled(log::Level::Info));
        assert!(!enabled(log::Level::Debug));
        assert!(!enabled(log::Level::Trace));
    }

    #[test]
    fn the_sidecar_writes_warnings_as_before_and_names_errors() {
        assert_eq!(
            stderr_line(log::Level::Warn, &"could not save undo history: denied"),
            "browsitory: could not save undo history: denied"
        );
        assert_eq!(
            stderr_line(log::Level::Info, &"Browsitory 1.2.3"),
            "browsitory: Browsitory 1.2.3"
        );
        assert_eq!(
            stderr_line(log::Level::Error, &"panic on thread 'main': boom"),
            "browsitory: error: panic on thread 'main': boom"
        );
    }
}
