//! #1491: the VSCode sidecar's logger. Its own test binary, so its own process: the logger it
//! installs touches no other test. What it writes to stderr is checked on the sidecar itself
//! (`vscode-sidecar`'s `tests/diagnostics.rs`).

struct Other;

impl log::Log for Other {
    fn enabled(&self, _: &log::Metadata) -> bool {
        false
    }

    fn log(&self, _: &log::Record) {}

    fn flush(&self) {}
}

#[test]
fn the_sidecar_logger_takes_the_process_notes_and_is_set_once() {
    repo_service::diagnostics::init_stderr_logger();
    assert_eq!(log::max_level(), log::LevelFilter::Info);
    assert!(log::set_logger(&Other).is_err());
    // A second call leaves the first logger in place instead of failing.
    repo_service::diagnostics::init_stderr_logger();
    assert_eq!(log::max_level(), log::LevelFilter::Info);
}
