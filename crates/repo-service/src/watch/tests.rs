//! The watcher against real temp-dir repositories. Each test waits for what it expects with a
//! generous timeout and never sleeps for an exact time, so a slow CI runner only makes it slower.
//! Where a test checks that a change is *not* reported, it follows what the watcher's thread
//! does (`Log`): it makes that change, waits until the watcher has handled it, makes a change
//! that is reported, and checks what the watcher made of each path and that it reported nothing
//! without a reason (`every_report_has_a_reason`). Events from before the test's changes (macOS
//! may deliver the setup's late) and lost events don't count against it (#1233). Lost events
//! may include the very ones the test waits for: such a run shows nothing, and the test runs
//! again with a fresh repository (`without_lost_events`), after a pause that grows, as macOS may
//! drop events for longer than ten runs in a row take.

use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use git2::Repository;
use tempfile::TempDir;

use super::{
    RepoWatcher, RepoWatchers, Seen, SyncError, WatchError, WatchEvent, DEBOUNCE, MAX_FOLDERS,
};

/// Far longer than an event ever takes, so a busy runner doesn't fail the test.
const TIMEOUT: Duration = Duration::from_secs(20);
/// How many runs of a test may lose events before it fails.
const ATTEMPTS: u32 = 10;
/// The pause after the first run that lost events; each one after it is twice as long, up to
/// `LONGEST_PAUSE`. Together about 90 seconds.
const FIRST_PAUSE: Duration = Duration::from_millis(250);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

fn repo_with_commit() -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let repo = Repository::init(dir.path()).unwrap();
    std::fs::write(dir.path().join(".gitignore"), "build/\n*.log\n").unwrap();
    std::fs::write(dir.path().join("a.txt"), "a\n").unwrap();
    {
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("a.txt")).unwrap();
        index.add_path(Path::new(".gitignore")).unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let signature = git2::Signature::now("Test User", "test@example.com").unwrap();
        repo.commit(Some("HEAD"), &signature, &signature, "base", &tree, &[])
            .unwrap();
    }
    (dir, repo)
}

/// The events of a watcher, with the time each arrived.
type Events = mpsc::Receiver<(WatchEvent, Instant)>;

fn start(path: &Path) -> (RepoWatcher, Events) {
    let (tx, rx) = mpsc::channel();
    let watcher = RepoWatcher::start(path, move |event| {
        let _ = tx.send((event, Instant::now()));
    })
    .unwrap();
    (watcher, rx)
}

fn next(events: &Events) -> (WatchEvent, Instant) {
    events
        .recv_timeout(TIMEOUT)
        .expect("the watcher reports a change")
}

/// Waits until nothing has been reported for a while, so the next event is caused by what the
/// test does next (a watch may report its own start on some platforms).
fn settle(events: &Events) {
    while events.recv_timeout(DEBOUNCE * 4).is_ok() {}
}

/// Everything a watcher's thread did, for a test to wait on.
#[derive(Clone, Default)]
struct Log(Arc<(Mutex<Vec<Seen>>, Condvar)>);

impl Log {
    fn push(&self, seen: Seen) {
        let (log, changed) = &*self.0;
        log.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(seen);
        changed.notify_all();
    }

    /// Waits until `done` holds for the log and returns it, or `None` once events were lost
    /// first: what `done` waits for may then never come.
    fn wait_until(&self, done: impl Fn(&[Seen]) -> bool) -> Option<Vec<Seen>> {
        let (log, changed) = &*self.0;
        let log = log.lock().unwrap_or_else(PoisonError::into_inner);
        let (log, _) = changed
            .wait_timeout_while(log, TIMEOUT, |log| !done(log) && !log.contains(&Seen::Lost))
            .unwrap_or_else(PoisonError::into_inner);
        let log = log.clone();
        if done(&log) {
            Some(log)
        } else if log.contains(&Seen::Lost) {
            None
        } else {
            panic!("the watcher never got there: {log:?}")
        }
    }
}

/// Runs `attempt`, each time with its own repository and watcher, until one isn't cut short by
/// lost events (`None`). FSEvents drops events when the system writes many files at once, as
/// the workspace's tests do (#1233), so there is a growing pause between the runs.
fn without_lost_events(attempt: impl Fn() -> Option<()>) {
    without_lost_events_pausing(attempt, std::thread::sleep);
}

fn without_lost_events_pausing(attempt: impl Fn() -> Option<()>, pause: impl Fn(Duration)) {
    for run in 0..ATTEMPTS {
        if run > 0 {
            pause((FIRST_PAUSE * 2u32.pow(run - 1)).min(LONGEST_PAUSE));
        }
        if attempt().is_some() {
            return;
        }
    }
    panic!("events were lost in each of {ATTEMPTS} runs");
}

/// Starts a watcher whose thread writes to a `Log`. The paths in it are canonical, as the
/// operating system reports them for the watched folders (`paths::Layout`).
fn start_logged(path: &Path) -> (RepoWatcher, Log) {
    let log = Log::default();
    let (seen, reports) = (log.clone(), log.clone());
    let watcher = RepoWatcher::start_seen(
        path,
        move |what| seen.push(what),
        move |event| reports.push(Seen::Reported(event)),
    )
    .unwrap();
    (watcher, log)
}

/// Whether the watcher handled `path` as a change that may change the stamp and reported the
/// batch it was in.
fn reported_with(log: &[Seen], path: &Path) -> bool {
    log.iter()
        .position(|seen| *seen == Seen::Path(path.to_path_buf(), true))
        .is_some_and(|at| {
            log[at..]
                .iter()
                .any(|seen| matches!(seen, Seen::Reported(_)))
        })
}

fn handled(log: &[Seen], path: &Path) -> bool {
    log.iter()
        .any(|seen| matches!(seen, Seen::Path(seen, _) if seen == path))
}

/// Each report follows, since the one before, a path that may change the stamp or lost events:
/// paths that can't change it were never reported on their own.
fn every_report_has_a_reason(log: &[Seen]) -> bool {
    let mut reason = false;
    for seen in log {
        match seen {
            Seen::Path(_, relevant) => reason |= *relevant,
            Seen::Lost => reason = true,
            Seen::Reported(_) if !reason => return false,
            Seen::Reported(_) => reason = false,
        }
    }
    true
}

/// A test whose events were lost in every run fails; none passes without one full run.
#[test]
fn runs_that_lose_events_pause_longer_each_time_and_never_pass() {
    use std::cell::{Cell, RefCell};
    let pauses = RefCell::new(Vec::new());
    let runs = Cell::new(0);
    let until = |full_run: u32| {
        runs.set(0);
        pauses.borrow_mut().clear();
        without_lost_events_pausing(
            || {
                runs.set(runs.get() + 1);
                (runs.get() == full_run).then_some(())
            },
            |pause| pauses.borrow_mut().push(pause.as_millis()),
        );
    };

    until(1);
    assert_eq!((runs.get(), pauses.borrow().len()), (1, 0));
    until(4);
    assert_eq!(runs.get(), 4);
    assert_eq!(*pauses.borrow(), [250, 500, 1000]);
    until(ATTEMPTS);
    assert_eq!(pauses.borrow()[6..], [16_000, 30_000, 30_000]);
    let never = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| until(ATTEMPTS + 1)));
    assert!(never.is_err());
    assert_eq!(runs.get(), ATTEMPTS);
}

#[test]
fn a_new_file_in_the_work_tree_is_reported() {
    let (dir, _repo) = repo_with_commit();
    let (_watcher, events) = start(dir.path());
    settle(&events);

    std::fs::write(dir.path().join("new.txt"), "new\n").unwrap();

    assert_eq!(next(&events).0, WatchEvent::Changed);
}

#[test]
fn a_folder_created_after_the_start_is_watched_too() {
    let (dir, _repo) = repo_with_commit();
    let (_watcher, events) = start(dir.path());
    settle(&events);

    std::fs::create_dir_all(dir.path().join("src/deep")).unwrap();
    assert_eq!(next(&events).0, WatchEvent::Changed);
    settle(&events);
    std::fs::write(dir.path().join("src/deep/lib.rs"), "fn f() {}\n").unwrap();

    assert_eq!(next(&events).0, WatchEvent::Changed);
}

#[test]
fn changes_git_ignores_are_not_reported() {
    without_lost_events(|| {
        let (dir, _repo) = repo_with_commit();
        let root = dir.path().canonicalize().unwrap();
        let (_watcher, log) = start_logged(dir.path());
        let (build, debug_log, a_txt) = (
            root.join("build"),
            root.join("debug.log"),
            root.join("a.txt"),
        );

        std::fs::create_dir(&build).unwrap();
        std::fs::write(build.join("out.o"), "o").unwrap();
        std::fs::write(&debug_log, "log").unwrap();
        // The last of them: the watcher has handled all of them once it has handled this one.
        let from = log.wait_until(|log| handled(log, &debug_log))?.len();
        std::fs::write(&a_txt, "changed\n").unwrap();

        let log = log.wait_until(|log| reported_with(&log[from..], &a_txt))?;
        assert!(
            every_report_has_a_reason(&log),
            "an ignored change was reported: {log:?}"
        );
        assert!(log.contains(&Seen::Path(build.clone(), false)), "{log:?}");
        assert!(
            log.contains(&Seen::Path(debug_log.clone(), false)),
            "{log:?}"
        );
        assert!(
            !log.iter().any(|seen| matches!(
                seen,
                Seen::Path(path, true) if path.starts_with(&build) || *path == debug_log
            )),
            "an ignored change may change the stamp: {log:?}"
        );
        Some(())
    });
}

/// The work tree's root folder changing (its permissions here) changes no file the stamp reads.
/// Windows reports nothing for the watched folder itself.
#[cfg(unix)]
#[test]
fn a_change_to_the_root_folder_itself_is_not_reported() {
    use std::os::unix::fs::PermissionsExt;

    without_lost_events(|| {
        let (dir, _repo) = repo_with_commit();
        let root = dir.path().canonicalize().unwrap();
        let (_watcher, log) = start_logged(dir.path());
        let a_txt = root.join("a.txt");

        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let from = log.wait_until(|log| handled(log, &root))?.len();
        std::fs::write(&a_txt, "changed\n").unwrap();

        let log = log.wait_until(|log| reported_with(&log[from..], &a_txt))?;
        assert!(
            every_report_has_a_reason(&log),
            "the root folder's change was reported: {log:?}"
        );
        assert!(!log.contains(&Seen::Path(root.clone(), true)), "{log:?}");
        Some(())
    });
}

#[test]
fn a_new_commit_is_reported() {
    let (dir, repo) = repo_with_commit();
    let (_watcher, events) = start(dir.path());
    settle(&events);

    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let signature = git2::Signature::now("Test User", "test@example.com").unwrap();
    repo.commit(
        Some("HEAD"),
        &signature,
        &signature,
        "second",
        &head.tree().unwrap(),
        &[&head],
    )
    .unwrap();

    assert_eq!(next(&events).0, WatchEvent::Changed);
}

#[test]
fn new_objects_alone_are_not_reported() {
    without_lost_events(|| {
        let (dir, repo) = repo_with_commit();
        let root = dir.path().canonicalize().unwrap();
        let (_watcher, log) = start_logged(dir.path());
        let git = root.join(".git");
        let (objects, fetch_head) = (git.join("objects"), git.join("FETCH_HEAD"));
        let other = git.join("refs").join("heads").join("other");

        repo.blob(b"only an object").unwrap();
        std::fs::write(&fetch_head, "x\n").unwrap();
        // The last of them: the watcher has handled all of them once it has handled this one.
        let from = log.wait_until(|log| handled(log, &fetch_head))?.len();
        repo.reference(
            "refs/heads/other",
            repo.head().unwrap().target().unwrap(),
            false,
            "test",
        )
        .unwrap();

        let log = log.wait_until(|log| reported_with(&log[from..], &other))?;
        assert!(
            every_report_has_a_reason(&log),
            "a new object was reported: {log:?}"
        );
        assert!(
            log.contains(&Seen::Path(fetch_head.clone(), false)),
            "{log:?}"
        );
        assert!(
            !log.iter().any(|seen| matches!(
                seen,
                Seen::Path(path, true) if path.starts_with(&objects) || *path == fetch_head
            )),
            "a new object may change the stamp: {log:?}"
        );
        Some(())
    });
}

#[test]
fn a_dropped_watcher_reports_nothing_more() {
    let (dir, _repo) = repo_with_commit();
    let (watcher, events) = start(dir.path());

    drop(watcher);

    // The watcher's thread ends and drops its callback, which closes the channel.
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(_) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("the watcher's thread didn't end"),
        }
    }
}

#[test]
fn a_path_outside_a_repository_is_not_watched() {
    let dir = TempDir::new().unwrap();

    let result = RepoWatcher::start(&dir.path().join("missing"), |_| {});

    assert!(matches!(result, Err(WatchError::NotARepository(_))));
}

/// inotify needs a watch per folder; the other platforms watch the tree with one.
#[cfg(target_os = "linux")]
#[test]
fn a_work_tree_with_too_many_folders_is_not_watched() {
    let (dir, _repo) = repo_with_commit();
    for name in ["one", "two", "three", "four"] {
        std::fs::create_dir(dir.path().join(name)).unwrap();
    }
    // Ignored folders don't count.
    std::fs::create_dir_all(dir.path().join("build/a/b/c/d")).unwrap();

    let too_many = RepoWatcher::start_with(dir.path(), 4, |_| {});
    let enough = RepoWatcher::start_with(dir.path(), 5, |_| {});

    assert!(matches!(too_many, Err(WatchError::TooManyFolders)));
    assert!(enough.is_ok());
}

#[cfg(target_os = "linux")]
#[test]
fn growing_past_the_folder_limit_stops_the_watcher() {
    let (dir, _repo) = repo_with_commit();
    let (tx, events) = mpsc::channel();
    let watcher = RepoWatcher::start_with(dir.path(), 2, move |event| {
        let _ = tx.send((event, Instant::now()));
    })
    .unwrap();

    std::fs::create_dir_all(dir.path().join("x/y/z")).unwrap();

    let stopped = loop {
        match events.recv_timeout(TIMEOUT) {
            Ok((WatchEvent::Stopped, _)) => break true,
            Ok(_) => continue,
            Err(_) => break false,
        }
    };
    assert!(stopped);
    assert!(!watcher.is_alive());
}

/// A watcher is no longer alive by the time it reports `Stopped` (#797), so a `watch` called
/// right after (from the sink, or by a frontend that got the event) starts a new one instead of
/// keeping the stopped one. The sink holds the watcher's thread for a while after sending the
/// event, which makes the order "report, then mark stopped" fail every time.
#[cfg(target_os = "linux")]
#[test]
fn a_watcher_is_no_longer_alive_when_it_reports_stopped() {
    let (dir, _repo) = repo_with_commit();
    let (tx, events) = mpsc::channel();
    let watcher = RepoWatcher::start_with(dir.path(), 2, move |event| {
        let _ = tx.send(event);
        if event == WatchEvent::Stopped {
            std::thread::sleep(Duration::from_secs(1));
        }
    })
    .unwrap();

    std::fs::create_dir_all(dir.path().join("x/y/z")).unwrap();

    loop {
        match events.recv_timeout(TIMEOUT) {
            Ok(WatchEvent::Stopped) => break,
            Ok(WatchEvent::Changed) => continue,
            Err(error) => panic!("no Stopped event: {error}"),
        }
    }
    assert!(!watcher.is_alive());
}

#[test]
fn a_linked_worktree_reports_its_own_changes() {
    let (dir, repo) = repo_with_commit();
    let parent = TempDir::new().unwrap();
    let linked = parent.path().join("wt");
    repo.worktree("wt", &linked, None).unwrap();
    let (_watcher, events) = start(&linked);
    settle(&events);

    std::fs::write(linked.join("new.txt"), "new\n").unwrap();
    assert_eq!(next(&events).0, WatchEvent::Changed);
    settle(&events);
    // A branch made in the main work tree shows in the linked one's branch list.
    repo.reference(
        "refs/heads/from-main",
        repo.head().unwrap().target().unwrap(),
        false,
        "test",
    )
    .unwrap();
    assert_eq!(next(&events).0, WatchEvent::Changed);
    drop(dir);
}

fn collecting_watchers() -> (RepoWatchers, mpsc::Receiver<(String, WatchEvent)>) {
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let watchers = RepoWatchers::new(Arc::new(move |path: &str, event| {
        let _ = tx.lock().unwrap().send((path.to_string(), event));
    }));
    (watchers, rx)
}

#[test]
fn repo_watchers_report_the_path_the_repository_was_watched_with() {
    let (dir, _repo) = repo_with_commit();
    let (watchers, events) = collecting_watchers();
    let path = format!("{}{}", dir.path().display(), std::path::MAIN_SEPARATOR);

    assert!(watchers.watch(&path));
    assert!(watchers.watch(&path), "watching again keeps the watcher");
    assert!(watchers.is_watching(&path));
    while events.recv_timeout(DEBOUNCE * 4).is_ok() {}
    std::fs::write(dir.path().join("new.txt"), "new\n").unwrap();

    let (reported, event) = events.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(reported, path);
    assert_eq!(event, WatchEvent::Changed);
}

#[test]
fn repo_watchers_stop_on_unwatch() {
    let (dir, _repo) = repo_with_commit();
    let (watchers, _events) = collecting_watchers();
    let path = dir.path().display().to_string();
    watchers.watch(&path);

    watchers.unwatch(&path);
    watchers.unwatch(&path);

    assert!(!watchers.is_watching(&path));
}

#[test]
fn repo_watchers_do_not_watch_a_folder_outside_a_repository() {
    let dir = TempDir::new().unwrap();
    let (watchers, _events) = collecting_watchers();
    let path = dir.path().join("missing").display().to_string();

    assert!(!watchers.watch(&path));
    assert!(!watchers.is_watching(&path));
}

#[test]
fn a_folder_deleted_and_made_again_is_watched_again() {
    let (dir, _repo) = repo_with_commit();
    let (_watcher, events) = start(dir.path());
    settle(&events);
    let sub = dir.path().join("sub");

    std::fs::create_dir(&sub).unwrap();
    assert_eq!(next(&events).0, WatchEvent::Changed);
    settle(&events);
    std::fs::remove_dir(&sub).unwrap();
    assert_eq!(next(&events).0, WatchEvent::Changed);
    settle(&events);
    std::fs::create_dir(&sub).unwrap();
    assert_eq!(next(&events).0, WatchEvent::Changed);
    settle(&events);
    std::fs::write(sub.join("f.txt"), "f\n").unwrap();

    assert_eq!(next(&events).0, WatchEvent::Changed);
}

/// Deleted folders stop counting towards the limit.
#[cfg(target_os = "linux")]
#[test]
fn deleted_folders_free_their_place_under_the_limit() {
    let (dir, _repo) = repo_with_commit();
    let (tx, events) = mpsc::channel();
    let _watcher = RepoWatcher::start_with(dir.path(), 2, move |event| {
        let _ = tx.send((event, Instant::now()));
    })
    .unwrap();
    settle(&events);

    for round in 0..3 {
        let folder = dir.path().join(format!("f{round}"));
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(next(&events).0, WatchEvent::Changed);
        settle(&events);
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(next(&events).0, WatchEvent::Changed);
        settle(&events);
    }
    std::fs::create_dir(dir.path().join("last")).unwrap();

    assert_eq!(next(&events).0, WatchEvent::Changed);
}

#[test]
fn a_folder_no_longer_ignored_is_watched() {
    let (dir, _repo) = repo_with_commit();
    std::fs::create_dir_all(dir.path().join("build/x")).unwrap();
    let (_watcher, events) = start(dir.path());
    settle(&events);

    std::fs::write(dir.path().join(".gitignore"), "*.log\n").unwrap();
    assert_eq!(next(&events).0, WatchEvent::Changed);
    settle(&events);
    std::fs::write(dir.path().join("build/x/out.txt"), "o").unwrap();

    assert_eq!(next(&events).0, WatchEvent::Changed);
}

#[test]
fn a_folder_no_longer_excluded_is_watched() {
    let (dir, _repo) = repo_with_commit();
    let exclude = dir.path().join(".git/info/exclude");
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    std::fs::write(&exclude, "local/\n").unwrap();
    std::fs::create_dir_all(dir.path().join("local/x")).unwrap();
    let (_watcher, events) = start(dir.path());
    settle(&events);

    std::fs::write(&exclude, "").unwrap();
    assert_eq!(next(&events).0, WatchEvent::Changed);
    settle(&events);
    std::fs::write(dir.path().join("local/x/out.txt"), "o").unwrap();

    assert_eq!(next(&events).0, WatchEvent::Changed);
}

#[test]
fn each_unwatch_moves_the_epoch_on() {
    let (watchers, _events) = collecting_watchers();

    watchers.unwatch("/r");
    let first = watchers.epoch("/r");
    watchers.unwatch("/r");

    assert_ne!(first, 0);
    assert_ne!(watchers.epoch("/r"), first);
}

#[test]
fn the_reasons_name_the_folder_limit() {
    let limit = MAX_FOLDERS.to_string();
    assert!(WatchError::TooManyFolders.to_string().contains(&limit));
    assert!(SyncError::TooMany.to_string().contains(&limit));
    assert_eq!(WatchError::Watcher("no".into()).to_string(), "no");
    assert_eq!(
        WatchError::NotARepository("none".into()).to_string(),
        "none"
    );
    assert_eq!(SyncError::Watch("full".into()).to_string(), "full");
}

/// A watcher's state whose notify watcher reports to nowhere: the test feeds `run` its own
/// events.
#[cfg(target_os = "linux")]
fn state_fed_by_the_test(path: &Path) -> super::State {
    let repo = git_core::repo::open(path).unwrap();
    let layout = super::paths::Layout::of(&repo);
    let watcher = notify::recommended_watcher(|_: notify::Result<notify::Event>| {}).unwrap();
    let mut state = super::State {
        repo,
        layout,
        watcher: Arc::new(std::sync::Mutex::new(Some(watcher))),
        folders: std::collections::HashSet::new(),
        work_folders: 0,
        max_folders: MAX_FOLDERS,
        walks: 0,
        seen: None,
    };
    assert!(state.watch_initial().is_ok());
    state
}

/// Running out of the system's watches stops the watcher (it would miss changes from then on, and
/// the tab falls back to checking every few seconds); any other error from the operating system
/// only makes the batch count, to be safe.
#[cfg(target_os = "linux")]
#[test]
fn only_the_watch_limit_stops_the_watcher() {
    let (dir, _repo) = repo_with_commit();
    let root = dir.path().canonicalize().unwrap();
    let mut state = state_fed_by_the_test(&root);

    let limit = notify::Error::new(notify::ErrorKind::MaxFilesWatch);
    assert!(state.handle(Err(limit)).is_err());
    let other = notify::Error::generic("the queue overflowed");
    let handled = state.handle(Err(other));
    assert!(matches!(handled, Ok(super::Handled { relevant: true, .. })));
}

/// One editor save of a `.gitignore` brings several events, and a branch switch one per changed
/// `.gitignore`: the tree is walked again once for the whole debounced batch, not once per event
/// (#1068), and still before the batch's change is reported.
#[cfg(target_os = "linux")]
#[test]
fn a_burst_of_ignore_rule_changes_walks_the_tree_once() {
    use notify::event::{DataChange, EventKind, ModifyKind};

    let (dir, _repo) = repo_with_commit();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("build/x")).unwrap();
    let mut state = state_fed_by_the_test(&root);
    let walks_at_start = state.walks;
    assert!(!state.folders.contains(&root.join("build/x")));
    std::fs::write(root.join(".gitignore"), "*.log\n").unwrap();

    let (events_tx, events_rx) = mpsc::channel();
    for _ in 0..50 {
        let event = notify::Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(root.join(".gitignore"));
        events_tx.send(Ok(event)).unwrap();
    }
    // Ends `run` once the batch is reported: dropping the sender is what a dropped watcher does.
    let (reported_tx, reported_rx) = mpsc::channel();
    let feeder = std::thread::spawn(move || {
        let reported: Vec<WatchEvent> = reported_rx.recv_timeout(TIMEOUT).into_iter().collect();
        drop(events_tx);
        reported
    });
    let stopped = state.run(events_rx, &move |event| {
        let _ = reported_tx.send(event);
    });

    assert!(!stopped);
    assert_eq!(feeder.join().unwrap(), vec![WatchEvent::Changed]);
    assert_eq!(state.walks - walks_at_start, 1);
    assert!(state.folders.contains(&root.join("build/x")));
}

/// A batch that starts with an ordinary change and changes the ignore rules later still walks
/// the tree before it is reported.
#[cfg(target_os = "linux")]
#[test]
fn an_ignore_rule_change_late_in_a_batch_walks_the_tree() {
    use notify::event::{DataChange, EventKind, ModifyKind};

    let (dir, _repo) = repo_with_commit();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("build/x")).unwrap();
    let mut state = state_fed_by_the_test(&root);
    let walks_at_start = state.walks;
    std::fs::write(root.join(".gitignore"), "*.log\n").unwrap();

    let (events_tx, events_rx) = mpsc::channel();
    for (file, times) in [("a.txt", 1), (".gitignore", 1), ("a.txt", 3)] {
        for _ in 0..times {
            let event =
                notify::Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
                    .add_path(root.join(file));
            events_tx.send(Ok(event)).unwrap();
        }
    }
    let (reported_tx, reported_rx) = mpsc::channel();
    let feeder = std::thread::spawn(move || {
        let reported: Vec<WatchEvent> = reported_rx.recv_timeout(TIMEOUT).into_iter().collect();
        drop(events_tx);
        reported
    });
    let stopped = state.run(events_rx, &move |event| {
        let _ = reported_tx.send(event);
    });

    assert!(!stopped);
    assert_eq!(feeder.join().unwrap(), vec![WatchEvent::Changed]);
    assert_eq!(state.walks - walks_at_start, 1);
    assert!(state.folders.contains(&root.join("build/x")));
}
