//! What the hosts write to their log for a bug report (#1491): the start line (app version, OS,
//! libgit2), panics with their thread and a backtrace, and the stderr logger the VSCode sidecar
//! uses. The desktop app's log plugin writes the same `log` records to `browsitory.log`.

use std::fmt::Display;

/// The start line: the app's version, the host, the OS and its architecture, and libgit2's version.
pub fn startup_report(host: &str, version: &str) -> String {
    let _ = (host, version);
    String::new()
}

/// Logs `startup_report` once, at the start of the host.
pub fn log_startup(host: &str, version: &str) {
    log::info!("{}", startup_report(host, version));
}

/// A panic's log entry: the thread it happened on (a repository's worker names its repository),
/// the panic's message and location, and the backtrace.
pub fn panic_report(thread: Option<&str>, panic: &dyn Display, backtrace: &dyn Display) -> String {
    let _ = (thread, panic, backtrace);
    String::new()
}

/// Logs every panic as an error with `panic_report`. With `chain`, the hook that was installed
/// before (Rust's default prints to stderr) runs after it.
pub fn install_panic_hook(chain: bool) {
    let _ = chain;
}

/// The name of the worker thread of the repository `key` names.
pub(crate) fn worker_thread_name(key: &str) -> String {
    let _ = key;
    String::new()
}

/// One stderr line of the sidecar's logger, which the extension shows in its output channel.
pub fn stderr_line(level: log::Level, message: &dyn Display) -> String {
    let _ = (level, message);
    String::new()
}

/// The VSCode sidecar's logger: warnings and notes to stderr, which the extension's output
/// channel shows. Does nothing when a logger is already set.
pub fn init_stderr_logger() {}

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
