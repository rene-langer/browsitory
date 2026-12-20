//! #1491: without `chain`, the panic hook only logs; the hook installed before it (Rust's default,
//! which prints to stderr) doesn't run, so the sidecar's stderr shows the panic once. Its own test
//! binary, so its own process: the logger and the panic hook installed here touch no other test.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

struct Capture(Mutex<Vec<String>>);

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        self.0.lock().unwrap().push(record.args().to_string());
    }

    fn flush(&self) {}
}

#[test]
fn an_unchained_panic_hook_logs_the_panic_and_leaves_the_previous_hook_out() {
    let capture: &'static Capture = Box::leak(Box::new(Capture(Mutex::new(Vec::new()))));
    log::set_logger(capture).expect("the only logger of this test binary");
    log::set_max_level(log::LevelFilter::Trace);
    let previous_ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&previous_ran);
    std::panic::set_hook(Box::new(move |_| flag.store(true, Ordering::SeqCst)));
    repo_service::diagnostics::install_panic_hook(false);

    let result = std::thread::spawn(|| panic!("an unchained panic #1491")).join();
    let _ = std::panic::take_hook();

    assert!(result.is_err());
    let logged = capture.0.lock().unwrap().clone();
    assert!(
        logged
            .iter()
            .any(|message| message.contains("an unchained panic #1491")),
        "{logged:?}"
    );
    assert!(!previous_ran.load(Ordering::SeqCst));
}
