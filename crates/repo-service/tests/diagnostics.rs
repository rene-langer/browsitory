//! #1491: the backend's warnings reach the `log` records the hosts write to their log (the
//! desktop app's `browsitory.log`, the sidecar's stderr). Its own test binary, so its own
//! process: the logger installed here touches no other test.

// Hide the developer's / CI runner's global and system git config from every test (#111).
test_support::hermetic_git!();

use std::sync::{Mutex, OnceLock};

use repo_service::worker::Worker;

#[derive(Debug, Clone)]
struct Record {
    level: log::Level,
    thread: Option<String>,
    message: String,
}

struct Capture(Mutex<Vec<Record>>);

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        self.0.lock().unwrap().push(Record {
            level: record.level(),
            thread: std::thread::current().name().map(str::to_string),
            message: record.args().to_string(),
        });
    }

    fn flush(&self) {}
}

fn captured() -> &'static Capture {
    static CAPTURE: OnceLock<&'static Capture> = OnceLock::new();
    CAPTURE.get_or_init(|| {
        let capture: &'static Capture = Box::leak(Box::new(Capture(Mutex::new(Vec::new()))));
        log::set_logger(capture).expect("the only logger of this test binary");
        log::set_max_level(log::LevelFilter::Trace);
        capture
    })
}

fn records_with(text: &str) -> Vec<Record> {
    captured()
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|record| record.message.contains(text))
        .cloned()
        .collect()
}

#[test]
fn the_start_line_is_logged_as_a_note() {
    captured();
    repo_service::diagnostics::log_startup("test host #1491", "4.5.6");
    let lines = records_with("(test host #1491)");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].level, log::Level::Info);
    assert_eq!(
        lines[0].message,
        repo_service::diagnostics::startup_report("test host #1491", "4.5.6")
    );
}

#[test]
fn an_unreadable_undo_history_is_a_warning_from_the_repositorys_worker_thread() {
    captured();
    let dir = tempfile::tempdir().unwrap();
    let repo = git2::Repository::init(dir.path()).unwrap();
    std::fs::create_dir_all(repo.path().join("browsitory")).unwrap();
    std::fs::write(repo.path().join("browsitory/undo.json"), "not json").unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    worker.handle().reads().get_undo_state().unwrap();

    let key = std::fs::canonicalize(dir.path()).unwrap();
    let thread = format!("repo worker {}", key.to_string_lossy());
    let warnings: Vec<Record> = records_with("ignoring unreadable undo history")
        .into_iter()
        .filter(|record| record.thread.as_deref() == Some(thread.as_str()))
        .collect();
    assert_eq!(warnings.len(), 1, "{:?}", records_with("undo history"));
    assert_eq!(warnings[0].level, log::Level::Warn);
    assert!(
        !warnings[0].message.starts_with("browsitory:"),
        "the sidecar's logger adds the prefix: {}",
        warnings[0].message
    );
}

/// Undoing a pick without committing removes the MERGE_MSG it left; one already gone (the
/// commit box was cleared) is nothing to warn about.
#[test]
fn undoing_a_pick_whose_message_is_gone_logs_no_warning() {
    captured();
    let dir = tempfile::tempdir().unwrap();
    let repo = git2::Repository::init(dir.path()).unwrap();
    let signature = git2::Signature::now("Test", "test@example.com").unwrap();
    let commit = |file: &str, parents: &[&git2::Commit], update: Option<&str>| {
        std::fs::write(dir.path().join(file), "text\n").unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(std::path::Path::new(file)).unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        repo.commit(update, &signature, &signature, file, &tree, parents)
            .unwrap()
    };
    let base = repo
        .find_commit(commit("a.txt", &[], Some("HEAD")))
        .unwrap();
    let picked = commit("b.txt", &[&base], None);
    let mut index = repo.index().unwrap();
    index.remove_path(std::path::Path::new("b.txt")).unwrap();
    index.write().unwrap();
    std::fs::remove_file(dir.path().join("b.txt")).unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .apply_without_commit(
            git_core::pick::SequenceKind::CherryPick,
            vec![picked.to_string()],
            None,
            false,
        )
        .unwrap();
    std::fs::remove_file(repo.path().join("MERGE_MSG")).unwrap();
    assert!(matches!(
        handle.undo().unwrap(),
        repo_service::worker::UndoOutcome::Done { .. }
    ));

    let warnings = records_with("MERGE_MSG");
    assert!(warnings.is_empty(), "{warnings:?}");
}
