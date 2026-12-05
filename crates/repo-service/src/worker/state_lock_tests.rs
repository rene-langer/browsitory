use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use git2::Repository;
use tempfile::TempDir;

use super::state_lock::{Acquire, StateGuard, StateLock, CONTENDED_WAIT, LOCK_WAIT};
use super::undo::{DISCARD_BUSY, UNDO_BUSY};
use super::{UndoOutcome, UndoState, Worker};

fn init_repo() -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let repo = Repository::init(dir.path()).unwrap();
    {
        let mut config = repo.config().unwrap();
        config.set_str("user.name", "Test User").unwrap();
        config.set_str("user.email", "test@example.com").unwrap();
        config.set_bool("commit.gpgSign", false).unwrap();
    }
    (dir, repo)
}

fn write_file(dir: &Path, name: &str, contents: &str) {
    std::fs::write(dir.join(name), contents).unwrap();
}

fn commit_all(repo: &Repository, message: &str) -> git2::Oid {
    let mut index = repo.index().unwrap();
    index
        .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
        .unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let sig = repo.signature().unwrap();
    let parent = repo.head().ok().and_then(|head| head.peel_to_commit().ok());
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parents)
        .unwrap()
}

fn hold(repo: &Repository) -> StateGuard {
    match StateLock::open(repo).acquire(Duration::ZERO) {
        Acquire::Held(guard) => guard,
        other => panic!("{other:?}"),
    }
}

fn no_undo() -> UndoState {
    UndoState {
        undo: None,
        redo: None,
    }
}

/// `main` and `feature` both change `a.txt`; HEAD on main.
fn conflicting_branches() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    commit_all(&repo, "base");
    let base_branch = repo.head().unwrap().name().unwrap().to_string();
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("feature", &head, false).unwrap();
    }
    repo.set_head("refs/heads/feature").unwrap();
    write_file(dir.path(), "a.txt", "feature\n");
    commit_all(&repo, "feature change");
    repo.set_head(&base_branch).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    write_file(dir.path(), "a.txt", "main\n");
    commit_all(&repo, "main change");
    (dir, repo)
}

/// Starts a cherry-pick sequence of `side_commits_with_a_conflict` through git-core, as the
/// other window's worker would, and stores it. Returns the branch it runs on.
fn start_sequence_outside(repo: &Repository, ids: Vec<String>) -> String {
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let store = super::sequence_store::SequenceStore::open(repo);
    let cancelled = super::CancelRegistry::default();
    assert!(matches!(
        super::history::pick_many(
            repo,
            &store,
            git_core::pick::SequenceKind::CherryPick,
            ids,
            super::remote::TransferOp::new(cancelled.allocate("pick")),
            mpsc::channel().0,
        )
        .unwrap(),
        git_core::pick::SequenceOutcome::Conflicted { .. }
    ));
    branch
}

fn in_progress() -> String {
    git_core::pick::PickError::OperationInProgress.to_string()
}

/// The worker waits on the lock (`PauseControl::wait_reached`, #274) before the outside
/// change lands, and its wait starts only after `go`, so neither a slow runner nor a slow
/// outside change lets the command run before the change is complete.
#[test]
fn stash_save_waits_for_the_lock_and_sees_a_sequence_stored_meanwhile() {
    let (dir, repo, ids) = super::tests::side_commits_with_a_conflict();
    let (worker, pause) = Worker::spawn_with_pause_on_lock_wait(dir.path().to_path_buf());
    let handle = worker.handle();

    let guard = hold(&repo);
    pause.arm();
    let saving = {
        let handle = handle.clone();
        std::thread::spawn(move || handle.save_stash(Default::default()))
    };
    pause.wait_reached();
    start_sequence_outside(&repo, ids);
    write_file(dir.path(), "b.txt", "edited\n");
    drop(guard);
    pause.go();
    assert_eq!(
        saving.join().unwrap(),
        Err(crate::wire::ErrorDto::from(in_progress()))
    );
    assert!(repo.find_reference("refs/stash").is_err());
}

#[test]
fn worktree_add_waits_for_the_lock_and_sees_a_sequence_stored_meanwhile() {
    let (dir, repo, ids) = super::tests::side_commits_with_a_conflict();
    let (worker, pause) = Worker::spawn_with_pause_on_lock_wait(dir.path().to_path_buf());
    let handle = worker.handle();
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let path = dir.path().with_extension("wt");

    let guard = hold(&repo);
    pause.arm();
    let adding = {
        let (handle, path) = (handle.clone(), path.clone());
        std::thread::spawn(move || handle.create_worktree("wt".into(), path, branch, None))
    };
    pause.wait_reached();
    start_sequence_outside(&repo, ids);
    drop(guard);
    pause.go();
    assert_eq!(
        adding.join().unwrap(),
        Err(crate::wire::ErrorDto::from(in_progress()))
    );
    assert!(!path.exists());
}

/// #198: worktree add checks the gate and adds the worktree's entry under the state lock, then
/// checks the new worktree's files out without it. Meanwhile the other window's changes run and
/// are recorded instead of waiting (and running unrecorded after `LOCK_WAIT`), and the new
/// worktree already holds its branch, so nothing can take it away before the files are there.
#[test]
fn worktree_add_checks_its_files_out_without_holding_the_state_lock() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "b.txt", "b\n");
    let (worker, pause) = Worker::spawn_with_pause_unlocked(dir.path().to_path_buf());
    let other = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let path = dir.path().with_extension("wt");

    pause.arm();
    let adding = {
        let (handle, path) = (worker.handle(), path.clone());
        std::thread::spawn(move || {
            handle.create_worktree("wt".into(), path, "topic".into(), Some("HEAD".into()))
        })
    };
    pause.wait_reached();

    drop(hold(&repo));
    other.handle().stage_file("b.txt".into()).unwrap();
    assert_eq!(
        other.handle().get_undo_state().unwrap().undo,
        Some("Stage b.txt".into())
    );
    assert!(other.handle().delete_branch("topic".into(), true).is_err());
    assert!(repo.find_branch("topic", git2::BranchType::Local).is_ok());
    pause.go();

    assert_eq!(adding.join().unwrap(), Ok(()));
    assert_eq!(std::fs::read_to_string(path.join("a.txt")).unwrap(), "a\n");
    let added = Repository::open(&path).unwrap();
    assert_eq!(added.head().unwrap().shorthand().unwrap(), "topic");
    assert!(added.statuses(None).unwrap().is_empty());
    std::fs::remove_dir_all(&path).unwrap();
}

/// #274: with both a stored sequence and index conflicts, a stash save names the operation
/// (the worker's gate runs before git-core's conflict check), not the conflicts.
#[test]
fn stash_save_names_the_operation_when_it_also_has_conflicts() {
    let (dir, repo, ids) = super::tests::side_commits_with_a_conflict();
    start_sequence_outside(&repo, ids);
    assert!(repo.index().unwrap().has_conflicts());
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    assert_eq!(
        worker.handle().save_stash(Default::default()),
        Err(crate::wire::ErrorDto::from(in_progress()))
    );
    assert!(repo.find_reference("refs/stash").is_err());
}

#[test]
fn a_rebase_continued_while_another_worker_reads_is_still_one_undo_entry() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    let base = commit_all(&repo, "base");
    write_file(dir.path(), "a.txt", "a\n");
    let a = commit_all(&repo, "a");
    // `onto` is base + h.txt, off the branch.
    let onto = {
        let base = repo.find_commit(base).unwrap();
        let mut tree = repo.treebuilder(Some(&base.tree().unwrap())).unwrap();
        tree.insert("h.txt", repo.blob(b"h\n").unwrap(), 0o100644)
            .unwrap();
        let tree = repo.find_tree(tree.write().unwrap()).unwrap();
        let sig = repo.signature().unwrap();
        repo.commit(None, &sig, &sig, "h", &tree, &[&base]).unwrap()
    };

    let (worker_a, pause) = Worker::spawn_with_pause_before_finish(dir.path().to_path_buf());
    let worker_b = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let (handle_a, handle_b) = (worker_a.handle(), worker_b.handle());
    let plan = vec![git_core::rebase::RebasePlanEntry {
        commit_id: a.to_string(),
        action: git_core::rebase::RebaseAction::Edit,
        combined_message: None,
    }];
    assert_eq!(
        handle_a.start_rebase(onto.to_string(), plan, None).unwrap(),
        git_core::rebase::RebaseStepResult::PausedForEdit
    );
    assert_eq!(handle_b.get_undo_state().unwrap(), no_undo());

    pause.arm();
    let continuing = {
        let handle_a = handle_a.clone();
        std::thread::spawn(move || handle_a.rebase_continue())
    };
    pause.wait_reached();
    assert!(!repo.path().join("browsitory/rebase.json").exists());
    // The file watcher in the other window triggers reads in this gap.
    handle_b.get_status().unwrap();
    handle_b.get_head_info().unwrap();
    pause.go();
    assert_eq!(
        continuing.join().unwrap().unwrap(),
        git_core::rebase::RebaseStepResult::Done
    );

    let label = format!("Rebase onto {}", &onto.to_string()[..7]);
    assert_eq!(handle_a.get_undo_state().unwrap().undo, Some(label.clone()));
    assert_eq!(handle_b.get_undo_state().unwrap().undo, Some(label));
}

#[test]
fn a_merge_restarted_outside_with_the_same_heads_does_not_reuse_the_old_pending_entry() {
    let (dir, repo) = conflicting_branches();
    {
        let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
        let outcome = worker
            .handle()
            .start_merge(
                "feature".into(),
                git_core::merge::MergeOptions::default(),
                std::sync::mpsc::channel().0,
            )
            .unwrap();
        assert!(matches!(
            outcome,
            git_core::merge::MergeOutcome::Conflicted { .. }
        ));
    }
    // `git merge --abort` in a terminal while the app is closed...
    repo.cleanup_state().unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.reset(head.as_object(), git2::ResetType::Hard, None)
        .unwrap();
    // ...and the same merge started again there.
    let feature = repo.find_reference("refs/heads/feature").unwrap();
    let theirs = repo.reference_to_annotated_commit(&feature).unwrap();
    repo.merge(&[&theirs], None, None).unwrap();
    let merge_head = std::fs::File::options()
        .write(true)
        .open(repo.path().join("MERGE_HEAD"))
        .unwrap();
    merge_head
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(2))
        .unwrap();
    drop(merge_head);

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .resolve_conflict("a.txt".into(), "resolved\n".into())
        .unwrap();
    handle
        .commit("Merge feature".into(), false, Vec::new(), mpsc::channel().0)
        .unwrap();
    assert_eq!(handle.get_undo_state().unwrap(), no_undo());
}

#[test]
fn a_merge_committed_outside_while_the_other_window_held_the_lock_is_not_recorded() {
    let (dir, repo) = conflicting_branches();
    let (worker, pause) = Worker::spawn_with_pause_before_finish(dir.path().to_path_buf());
    let handle = worker.handle();
    assert!(matches!(
        handle
            .start_merge(
                "feature".into(),
                git_core::merge::MergeOptions::default(),
                std::sync::mpsc::channel().0
            )
            .unwrap(),
        git_core::merge::MergeOutcome::Conflicted { .. }
    ));
    // `git commit` in a terminal ends the merge.
    write_file(dir.path(), "a.txt", "resolved\n");
    {
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("a.txt")).unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let sig = repo.signature().unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let theirs = repo
            .find_reference("refs/heads/feature")
            .unwrap()
            .peel_to_commit()
            .unwrap();
        repo.commit(
            Some("HEAD"),
            &sig,
            &sig,
            "Merge feature",
            &tree,
            &[&head, &theirs],
        )
        .unwrap();
        repo.cleanup_state().unwrap();
    }

    // The other window holds the lock while this one's file watcher reads the status: its
    // `settle` can't drop the stale entry, and the lock is free again by its `finish`.
    let guard = hold(&repo);
    pause.arm();
    let reading = {
        let handle = handle.clone();
        std::thread::spawn(move || handle.get_status())
    };
    pause.wait_reached();
    drop(guard);
    pause.go();
    reading.join().unwrap().unwrap();
    assert_eq!(handle.get_undo_state().unwrap(), no_undo());
}

/// A read while a merge is paused is tracked (an entry is pending) but doesn't hold its reply:
/// the reply arrives before the undo `finish`, so reads never wait for the "after" snapshot.
#[test]
fn a_read_during_a_paused_operation_replies_before_the_undo_finish() {
    let (dir, _repo) = conflicting_branches();
    let (worker, pause) = Worker::spawn_with_pause_before_finish(dir.path().to_path_buf());
    let handle = worker.handle();
    assert!(matches!(
        handle
            .start_merge(
                "feature".into(),
                git_core::merge::MergeOptions::default(),
                std::sync::mpsc::channel().0
            )
            .unwrap(),
        git_core::merge::MergeOutcome::Conflicted { .. }
    ));

    pause.arm();
    let (replied_tx, replied_rx) = mpsc::channel();
    let reading = {
        let handle = handle.clone();
        std::thread::spawn(move || {
            let _ = replied_tx.send(handle.get_status());
        })
    };
    pause.wait_reached();
    let replied = replied_rx.recv_timeout(Duration::from_secs(5));
    pause.go();
    reading.join().unwrap();
    assert!(
        replied
            .expect("the read's reply waited for the undo finish")
            .is_ok(),
        "the read failed"
    );
}

#[test]
fn a_locked_command_is_refused_after_the_wait_when_the_lock_stays_held() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    write_file(dir.path(), "a.txt", "edited\n");

    let _guard = hold(&repo);
    let start = Instant::now();
    assert_eq!(handle.stage_file("a.txt".into()), repo_busy());
    assert!(start.elapsed() >= LOCK_WAIT);
    let status = Repository::open(dir.path())
        .unwrap()
        .status_file(Path::new("a.txt"))
        .unwrap();
    assert_eq!(status, git2::Status::WT_MODIFIED);
    assert_eq!(handle.get_undo_state().unwrap(), no_undo());
}

#[test]
fn only_the_first_locked_command_waits_long_while_the_lock_stays_held() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    write_file(dir.path(), "a.txt", "edited\n");
    write_file(dir.path(), "b.txt", "edited\n");

    let guard = hold(&repo);
    assert_eq!(handle.stage_file("a.txt".into()), repo_busy());
    let start = Instant::now();
    assert_eq!(handle.stage_file("b.txt".into()), repo_busy());
    let elapsed = start.elapsed();
    assert!(elapsed >= CONTENDED_WAIT, "{elapsed:?}");
    assert!(elapsed < LOCK_WAIT, "{elapsed:?}");
    drop(guard);
    // Once the lock is free again, commands wait for it (and record) as usual.
    handle.stage_file("b.txt".into()).unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some("Stage b.txt".into())
    );
}

#[test]
fn after_a_timeout_a_locked_command_waits_briefly_for_the_lock() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    write_file(dir.path(), "a.txt", "edited\n");
    write_file(dir.path(), "b.txt", "edited\n");

    let guard = hold(&repo);
    assert_eq!(handle.stage_file("a.txt".into()), repo_busy()); // after LOCK_WAIT
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        drop(guard);
    });
    handle.stage_file("b.txt".into()).unwrap();
    releaser.join().unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some("Stage b.txt".into())
    );
}

/// `a.txt`…`h.txt` committed and edited, a worker on it, and the lock held by "the other
/// window"; staging `a.txt` and `b.txt` already refused, so the first `LOCK_WAIT` and the first
/// `CONTENDED_WAIT` are behind.
fn contended_worker() -> (TempDir, Worker, StateGuard) {
    let (dir, repo) = init_repo();
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    for name in names {
        write_file(dir.path(), &format!("{name}.txt"), "x\n");
    }
    commit_all(&repo, "files");
    for name in names {
        write_file(dir.path(), &format!("{name}.txt"), "edited\n");
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let guard = hold(&repo);
    assert_eq!(handle.stage_file("a.txt".into()), repo_busy()); // LOCK_WAIT
    assert_eq!(handle.stage_file("b.txt".into()), repo_busy()); // CONTENDED_WAIT
    (dir, worker, guard)
}

/// #197, #233: while the lock keeps being found busy, each queued locked command waits
/// `CONTENDED_WAIT`, not `LOCK_WAIT`, then is refused: none of them runs without the lock.
///
/// #736: this compares the waits the worker chose, not elapsed time against a baseline. All
/// commands are queued at once.
#[test]
fn queued_locked_commands_each_wait_briefly_while_the_lock_stays_held() {
    let (dir, repo) = init_repo();
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    for name in names.iter().chain(&["n"]) {
        write_file(dir.path(), &format!("{name}.txt"), "x\n");
    }
    commit_all(&repo, "files");
    for name in names.iter().chain(&["n"]) {
        write_file(dir.path(), &format!("{name}.txt"), "edited\n");
    }
    // The pause is never armed: the worker only records the lock waits it chooses.
    let (worker, pause) = Worker::spawn_with_pause_before_finish(dir.path().to_path_buf());
    let handle = worker.handle();
    handle.stage_file("n.txt".into()).unwrap(); // the lock is free: recorded
    let _guard = hold(&repo);
    let replies: Vec<_> = names
        .iter()
        .map(|name| {
            let (reply, rx) = mpsc::channel();
            handle
                .reads
                .tx
                .send(super::Command::StageFile {
                    path: format!("{name}.txt"),
                    reply,
                })
                .unwrap();
            rx
        })
        .collect();
    for rx in replies {
        assert_eq!(rx.recv().unwrap(), repo_busy());
    }
    // `a.txt` waits `LOCK_WAIT` in vain, the rest `CONTENDED_WAIT` each.
    let mut expected = vec![LOCK_WAIT, LOCK_WAIT];
    expected.extend([CONTENDED_WAIT; 7]);
    assert_eq!(pause.lock_waits(), expected);
    for name in names {
        let status = repo.status_file(Path::new(&format!("{name}.txt"))).unwrap();
        assert_eq!(status, git2::Status::WT_MODIFIED, "{name}");
    }
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some("Stage n.txt".into())
    );
}

/// #197: while the lock stays busy, a command that refuses with its own text (Undo, a discard)
/// still waits `CONTENDED_WAIT` for the lock before it refuses.
#[test]
fn while_the_lock_stays_held_a_refusing_command_still_waits() {
    let (dir, worker, _guard) = contended_worker();
    let handle = worker.handle();
    let start = Instant::now();
    assert_eq!(
        handle.discard_file("d.txt".into()),
        Err(crate::wire::ErrorDto::from(DISCARD_BUSY))
    );
    let elapsed = start.elapsed();
    assert!(elapsed >= CONTENDED_WAIT, "{elapsed:?}");
    assert!(elapsed < LOCK_WAIT, "{elapsed:?}");
    let start = Instant::now();
    assert!(matches!(
        handle.undo(),
        Err(error) if error.message == UNDO_BUSY
    ));
    assert!(start.elapsed() >= CONTENDED_WAIT, "{:?}", start.elapsed());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("d.txt")).unwrap(),
        "edited\n"
    );
}

/// #197: after a quiet moment, the next locked command still waits for the lock (briefly, as
/// the lock wasn't taken since), so a lone click still waits out a brief hold.
#[test]
fn after_a_quiet_moment_a_locked_command_waits_again() {
    let (_dir, worker, _guard) = contended_worker();
    let handle = worker.handle();
    std::thread::sleep(CONTENDED_WAIT + Duration::from_millis(100));
    let start = Instant::now();
    assert_eq!(handle.stage_file("d.txt".into()), repo_busy());
    let elapsed = start.elapsed();
    assert!(elapsed >= CONTENDED_WAIT, "{elapsed:?}");
    assert!(elapsed < LOCK_WAIT, "{elapsed:?}");
}

#[test]
fn work_tree_destroying_commands_are_refused_while_the_lock_stays_held() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    let first = commit_all(&repo, "a");
    write_file(dir.path(), "a.txt", "b\n");
    let second = commit_all(&repo, "b");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    write_file(dir.path(), "a.txt", "my edit\n");
    let edited = || std::fs::read_to_string(dir.path().join("a.txt")).unwrap();

    let guard = hold(&repo);
    let busy = Err(crate::wire::ErrorDto::from(DISCARD_BUSY));
    assert_eq!(handle.discard_file("a.txt".into()), busy);
    assert_eq!(handle.discard_all_unstaged(vec!["a.txt".into()]), busy);
    assert_eq!(
        handle.reset_to_commit(first.to_string(), git_core::reset::ResetMode::Hard),
        busy
    );
    assert_eq!(edited(), "my edit\n");
    // A mixed reset keeps the work tree, but moves HEAD under the other window: refused too
    // (#233), with the repository's reply.
    assert_eq!(
        handle.reset_to_commit(first.to_string(), git_core::reset::ResetMode::Mixed),
        repo_busy()
    );
    assert_eq!(repo.head().unwrap().target(), Some(second));
    assert_eq!(edited(), "my edit\n");
    assert_eq!(handle.get_undo_state().unwrap(), no_undo());
    drop(guard);
    handle.discard_file("a.txt".into()).unwrap();
    assert_eq!(edited(), "b\n");
}

#[test]
fn discard_busy_copy_is_exact() {
    assert_eq!(
        DISCARD_BUSY,
        "Another Browsitory window is changing this repository's undo history. Try again in \
         a moment, so this change can be undone."
    );
}

#[test]
fn reads_never_wait_for_the_lock() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.get_status().unwrap(); // warm up

    let _guard = hold(&repo);
    let start = Instant::now();
    handle.get_status().unwrap();
    handle.get_undo_state().unwrap();
    assert!(start.elapsed() < Duration::from_millis(200));
}

#[test]
fn undo_replies_busy_while_another_holder_keeps_the_lock() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "a");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .create_branch("x".into(), "HEAD".into(), true)
        .unwrap();

    let guard = hold(&repo);
    assert_eq!(handle.undo(), Err(crate::wire::ErrorDto::from(UNDO_BUSY)));
    assert_eq!(handle.redo(), Err(crate::wire::ErrorDto::from(UNDO_BUSY)));
    assert!(repo.find_branch("x", git2::BranchType::Local).is_ok());
    drop(guard);
    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Create branch x".into()
        }
    );
}

/// What a locked command answers while another window or app keeps the state lock past its wait
/// (#233).
const REPO_BUSY_TEXT: &str = "Another Browsitory window (VSCode or the desktop app) is busy with \
this repository. Try again when it finishes.";

fn repo_busy() -> Result<(), crate::wire::ErrorDto> {
    Err(crate::wire::ErrorDto::from(REPO_BUSY_TEXT))
}

/// `a.txt` and `b.txt` conflicted in a merge of `feature` started outside the app.
fn two_conflicts() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    write_file(dir.path(), "b.txt", "base\n");
    commit_all(&repo, "base");
    let main = repo.head().unwrap().name().unwrap().to_string();
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("feature", &head, false).unwrap();
    }
    repo.set_head("refs/heads/feature").unwrap();
    write_file(dir.path(), "a.txt", "feature\n");
    write_file(dir.path(), "b.txt", "feature\n");
    let theirs = commit_all(&repo, "feature change");
    repo.set_head(&main).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    write_file(dir.path(), "a.txt", "main\n");
    write_file(dir.path(), "b.txt", "main\n");
    commit_all(&repo, "main change");
    {
        let annotated = repo.find_annotated_commit(theirs).unwrap();
        repo.merge(&[&annotated], None, None).unwrap();
    }
    assert_eq!(conflicted(&repo), ["a.txt", "b.txt"]);
    (dir, repo)
}

/// The conflicted paths in the index on disk.
fn conflicted(repo: &Repository) -> Vec<String> {
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    let mut paths: Vec<String> = index
        .conflicts()
        .unwrap()
        .map(|conflict| {
            let conflict = conflict.unwrap();
            let entry = conflict
                .our
                .or(conflict.their)
                .or(conflict.ancestor)
                .unwrap();
            String::from_utf8(entry.path).unwrap()
        })
        .collect();
    paths.dedup();
    paths
}

/// `stash@{0}` changes `x.txt` and `stash@{1}` changes `y.txt`; returns their ids.
fn two_stashes() -> (TempDir, Repository, git2::Oid, git2::Oid) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "x.txt", "x\n");
    write_file(dir.path(), "y.txt", "y\n");
    commit_all(&repo, "base");
    let mut stashing = Repository::open(dir.path()).unwrap();
    let sig = stashing.signature().unwrap();
    write_file(dir.path(), "y.txt", "y changed\n");
    let y = stashing.stash_save(&sig, "Y", None).unwrap();
    write_file(dir.path(), "x.txt", "x changed\n");
    let x = stashing.stash_save(&sig, "X", None).unwrap();
    (dir, repo, x, y)
}

fn stash_ids(dir: &Path) -> Vec<git2::Oid> {
    let mut repo = Repository::open(dir).unwrap();
    let mut ids = Vec::new();
    repo.stash_foreach(|_, _, id| {
        ids.push(*id);
        true
    })
    .unwrap();
    ids
}

fn stash_list_changed<T>() -> Result<T, crate::wire::ErrorDto> {
    Err(crate::wire::ErrorDto::from_error(
        git_core::stash::StashError::StashListChanged,
    ))
}

/// #233: a pop checks which stash sits at its index, applies and drops it under the state lock,
/// so the other window popping that stash meanwhile can't make it pop the next one.
#[test]
fn a_stash_pop_waits_for_the_lock_and_sees_the_stash_popped_meanwhile() {
    let (dir, repo, x, y) = two_stashes();
    let (worker, pause) = Worker::spawn_with_pause_on_lock_wait(dir.path().to_path_buf());
    let handle = worker.handle();

    let guard = hold(&repo);
    pause.arm();
    let popping = {
        let handle = handle.clone();
        std::thread::spawn(move || handle.pop_stash(0, x.to_string(), false))
    };
    pause.wait_reached();
    // The other window pops X: applied and dropped, so Y moves to `stash@{0}`.
    git_core::stash::pop_stash(
        &mut Repository::open(dir.path()).unwrap(),
        0,
        Some(&x.to_string()),
        false,
    )
    .unwrap();
    drop(guard);
    pause.go();
    assert_eq!(popping.join().unwrap(), stash_list_changed());
    assert_eq!(stash_ids(dir.path()), [y]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("y.txt")).unwrap(),
        "y\n"
    );
}

/// #233: likewise a drop: the stash it names is gone, so the next one stays.
#[test]
fn a_stash_drop_waits_for_the_lock_and_sees_the_stash_dropped_meanwhile() {
    let (dir, repo, x, y) = two_stashes();
    let (worker, pause) = Worker::spawn_with_pause_on_lock_wait(dir.path().to_path_buf());
    let handle = worker.handle();

    let guard = hold(&repo);
    pause.arm();
    let dropping = {
        let handle = handle.clone();
        std::thread::spawn(move || handle.drop_stash(0, x.to_string()))
    };
    pause.wait_reached();
    git_core::stash::drop_stash(
        &mut Repository::open(dir.path()).unwrap(),
        0,
        Some(&x.to_string()),
    )
    .unwrap();
    drop(guard);
    pause.go();
    assert_eq!(dropping.join().unwrap(), stash_list_changed());
    assert_eq!(stash_ids(dir.path()), [y]);
}

/// #233: a conflict resolution reads and writes the index under the state lock, so a
/// resolution the other window wrote meanwhile stays.
#[test]
fn a_conflict_resolution_waits_for_the_lock_and_keeps_the_other_windows_resolution() {
    let (dir, repo) = two_conflicts();
    let (worker, pause) = Worker::spawn_with_pause_on_lock_wait(dir.path().to_path_buf());
    let handle = worker.handle();

    let guard = hold(&repo);
    pause.arm();
    let resolving = {
        let handle = handle.clone();
        std::thread::spawn(move || {
            handle.resolve_whole_file("a.txt".into(), git_core::merge::ConflictSide::Ours)
        })
    };
    pause.wait_reached();
    git_core::merge::resolve_whole_file(
        &Repository::open(dir.path()).unwrap(),
        "b.txt",
        git_core::merge::ConflictSide::Theirs,
    )
    .unwrap();
    drop(guard);
    pause.go();
    assert_eq!(resolving.join().unwrap(), Ok(()));
    assert!(conflicted(&repo).is_empty(), "{:?}", conflicted(&repo));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "feature\n"
    );
}

/// #233: conflict resolution is refused, not run without the lock, while the other window keeps
/// it past the wait.
#[test]
fn conflict_resolution_is_refused_while_the_lock_stays_held() {
    let (dir, repo) = two_conflicts();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let guard = hold(&repo);
    let start = Instant::now();
    assert_eq!(
        handle.resolve_whole_file("a.txt".into(), git_core::merge::ConflictSide::Ours),
        repo_busy()
    );
    assert!(start.elapsed() >= LOCK_WAIT, "{:?}", start.elapsed());
    assert_eq!(
        handle.resolve_conflict("b.txt".into(), "resolved\n".into()),
        repo_busy()
    );
    assert_eq!(
        handle.mark_resolved("a.txt".into(), true).map(|_| ()),
        repo_busy()
    );
    assert_eq!(
        handle
            .resolve_add_delete_conflict("a.txt".into(), git_core::merge::FileConflictChoice::Ours),
        repo_busy()
    );
    assert_eq!(conflicted(&repo), ["a.txt", "b.txt"]);
    drop(guard);
    handle
        .resolve_whole_file("a.txt".into(), git_core::merge::ConflictSide::Ours)
        .unwrap();
    assert_eq!(conflicted(&repo), ["b.txt"]);
}

/// #233: stash apply, pop and drop are refused while the other window keeps the lock past the
/// wait.
#[test]
fn stash_apply_pop_and_drop_are_refused_while_the_lock_stays_held() {
    let (dir, repo, x, y) = two_stashes();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let guard = hold(&repo);
    assert_eq!(
        handle.apply_stash(0, x.to_string(), false).map(|_| ()),
        repo_busy()
    );
    assert_eq!(
        handle.pop_stash(0, x.to_string(), false).map(|_| ()),
        repo_busy()
    );
    assert_eq!(handle.drop_stash(0, x.to_string()), repo_busy());
    assert_eq!(stash_ids(dir.path()), [x, y]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("x.txt")).unwrap(),
        "x\n"
    );
    drop(guard);
    handle.drop_stash(0, x.to_string()).unwrap();
    assert_eq!(stash_ids(dir.path()), [y]);
}

/// #233: the other local writers the undo stack doesn't cover take the lock too: a new root
/// file, worktree removal and pruning, submodule init and update.
#[test]
fn other_local_writers_are_refused_while_the_lock_stays_held() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let guard = hold(&repo);
    assert_eq!(
        handle.create_root_file(".gitattributes".into()),
        repo_busy()
    );
    assert_eq!(handle.prune_worktrees(), repo_busy());
    assert_eq!(handle.remove_worktree("wt".into()), repo_busy());
    assert_eq!(handle.init_submodule("sub".into()), repo_busy());
    assert_eq!(handle.update_submodule("sub".into(), false), repo_busy());
    assert!(!dir.path().join(".gitattributes").exists());
    drop(guard);
    handle.create_root_file(".gitattributes".into()).unwrap();
    assert!(dir.path().join(".gitattributes").exists());
}

/// #1258, #1262: Add submodule and the Submodules section's Sync, Initialize all and Update all
/// are local writers like submodule init and update.
#[test]
fn submodule_section_actions_are_refused_while_the_lock_stays_held() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let guard = hold(&repo);
    assert_eq!(
        handle.add_submodule("https://example.test/r.git".into(), "r".into(), None),
        repo_busy()
    );
    assert_eq!(handle.sync_submodules(false), repo_busy());
    assert_eq!(handle.init_all_submodules(true), repo_busy());
    assert_eq!(handle.update_all_submodules(true), repo_busy());
    assert!(!dir.path().join(".gitmodules").exists());
    assert!(!dir.path().join("r").exists());
    drop(guard);
    handle.sync_submodules(false).unwrap();
}

/// #233: while one window's commit waits in its `pre-commit` hook (holding the lock), the other
/// window's stage and commit are refused instead of landing inside that commit's undo entry,
/// whose Undo would take them away too.
#[cfg(unix)]
#[test]
fn the_other_windows_commit_is_refused_while_a_commit_hook_runs() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    let base = commit_all(&repo, "base");
    write_file(dir.path(), "a.txt", "a\n");
    write_file(dir.path(), "b.txt", "b\n");
    let release = repo.path().join("release");
    let hooks = git_core::hooks::hooks_dir(&repo).unwrap();
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("pre-commit");
    std::fs::write(
        &hook,
        format!("#!/bin/sh\n{}\n", test_support::wait_for_release(&release)),
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let a = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let b = Worker::spawn(dir.path().to_path_buf()).unwrap();
    a.handle().stage_file("a.txt".into()).unwrap();

    let (events, started) = mpsc::channel();
    let committing = {
        let handle = a.handle();
        std::thread::spawn(move || handle.commit("A".into(), false, Vec::new(), events))
    };
    assert!(matches!(
        started.recv_timeout(Duration::from_secs(10)).unwrap(),
        super::HookEvent::Started { .. }
    ));
    let b_stage = b.handle().stage_file("b.txt".into());
    let b_commit = b
        .handle()
        .commit("B".into(), true, Vec::new(), mpsc::channel().0)
        .map(|_| ());
    std::fs::write(&release, "").unwrap();
    committing.join().unwrap().unwrap();
    assert_eq!(b_stage, repo_busy());
    assert_eq!(b_commit, repo_busy());
    assert_eq!(
        a.handle().undo().unwrap(),
        UndoOutcome::Done {
            label: "Commit “A”".into()
        }
    );
    let repo = Repository::open(dir.path()).unwrap();
    assert_eq!(repo.head().unwrap().target(), Some(base));
    let messages: Vec<String> = repo
        .reflog("HEAD")
        .unwrap()
        .iter()
        .filter_map(|entry| entry.message().ok().flatten().map(str::to_string))
        .collect();
    assert!(
        !messages.iter().any(|message| message == "commit: B"),
        "{messages:?}"
    );
    assert_eq!(
        repo.status_file(Path::new("b.txt")).unwrap(),
        git2::Status::WT_NEW
    );
}

/// #1278: bisect moves HEAD and writes refs, so it waits for the lock like a checkout.
#[test]
fn bisect_is_refused_while_the_lock_stays_held() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    let first = commit_all(&repo, "first");
    write_file(dir.path(), "a.txt", "b\n");
    let second = commit_all(&repo, "second");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let guard = hold(&repo);
    assert_eq!(
        handle.bisect_start(
            second.to_string(),
            Some(first.to_string()),
            mpsc::channel().0
        ),
        repo_busy()
    );
    assert_eq!(
        handle.bisect_mark(
            git_core::bisect::BisectMark::Good,
            first.to_string(),
            mpsc::channel().0
        ),
        repo_busy()
    );
    assert_eq!(handle.bisect_reset(mpsc::channel().0), repo_busy());
    assert!(!repo.path().join("BISECT_START").exists());
    drop(guard);
    handle
        .bisect_start(second.to_string(), None, mpsc::channel().0)
        .unwrap();
    assert!(repo.path().join("BISECT_START").exists());
}
