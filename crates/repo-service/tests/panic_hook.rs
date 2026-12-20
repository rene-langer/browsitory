//! #1491: a panic reaches the `log` records the hosts write to their log, with its thread and a
//! backtrace. Its own test binary, so its own process: the logger and the panic hook installed
//! here touch no other test.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

struct Capture(Mutex<Vec<(log::Level, String)>>);

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        let entry = (record.level(), record.args().to_string());
        self.0.lock().unwrap().push(entry);
    }

    fn flush(&self) {}
}

#[test]
fn a_panic_is_logged_with_its_thread_message_and_backtrace_then_the_previous_hook_runs() {
    let capture: &'static Capture = Box::leak(Box::new(Capture(Mutex::new(Vec::new()))));
    log::set_logger(capture).expect("the only logger of this test binary");
    log::set_max_level(log::LevelFilter::Trace);
    let previous_ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&previous_ran);
    std::panic::set_hook(Box::new(move |_| flag.store(true, Ordering::SeqCst)));
    repo_service::diagnostics::install_panic_hook(true);

    let result = std::thread::Builder::new()
        .name("repo worker /tmp/panicking".into())
        .spawn(|| panic!("the worker gave up #1491"))
        .unwrap()
        .join();
    let _ = std::panic::take_hook();

    assert!(result.is_err());
    let panics: Vec<(log::Level, String)> = capture
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, message)| message.contains("the worker gave up #1491"))
        .cloned()
        .collect();
    assert_eq!(panics.len(), 1, "{panics:?}");
    let (level, message) = &panics[0];
    assert_eq!(*level, log::Level::Error);
    assert!(
        message.starts_with("panic on thread 'repo worker /tmp/panicking': "),
        "{message}"
    );
    // Where it panicked, as Rust writes the path: `\` between folders on Windows.
    let file =
        ["crates", "repo-service", "tests", "panic_hook.rs"].join(std::path::MAIN_SEPARATOR_STR);
    assert!(message.contains(&format!("{file}:")), "{message}");
    assert!(message.contains("\nstack backtrace:\n"), "{message}");
    assert!(previous_ran.load(Ordering::SeqCst));
}
