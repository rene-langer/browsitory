//! `git maintenance run --auto` after the commands git runs it after (#1438), in the background
//! once the command answered. Observed through a repository with three packs and
//! `gc.autoPackLimit=2`, where that run repacks them: git 2.56 runs it after a commit, a fetch
//! (also one that brings nothing) and a fast-forward merge, and not after a cherry-pick or a
//! commit a hook refused.

use std::time::Instant;

use super::*;

fn git_ok(dir: &Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn packs(dir: &Path) -> usize {
    std::fs::read_dir(dir.join(".git/objects/pack"))
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "pack"))
                .count()
        })
        .unwrap_or(0)
}

/// A repository with three packs, one commit each, whose `git maintenance run --auto` repacks
/// them (`gc.autoPackLimit=2`). Unit tests run maintenance only where the repository asks for it
/// (`maintenance.auto=true`), as this one does.
fn packed_repo() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    for round in 0..3 {
        write_file(dir.path(), "file.txt", &format!("{round}\n"));
        commit_all(&repo, &format!("commit {round}"));
        git_ok(dir.path(), &["repack", "-q"]);
    }
    assert_eq!(packs(dir.path()), 3);
    let mut config = repo.config().unwrap();
    config.set_i32("gc.autoPackLimit", 2).unwrap();
    config.set_bool("maintenance.auto", true).unwrap();
    (dir, repo)
}

/// Whether the three packs were repacked within `limit`: fewer packs, or (on Windows, where the
/// worker's open repository keeps git from deleting the packs it replaced) a new one beside them.
fn repacked_within(dir: &Path, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if packs(dir) != 3 {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    packs(dir) != 3
}

const RUNS: Duration = Duration::from_secs(20);
/// How long a test that expects no run waits for one.
const STAYS: Duration = Duration::from_secs(2);

fn stage_a_change(dir: &Path) {
    write_file(dir, "file.txt", "changed\n");
    git_ok(dir, &["add", "file.txt"]);
}

#[test]
fn a_commit_runs_maintenance_afterwards() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _repo) = packed_repo();
    stage_a_change(dir.path());
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let (events, _rx) = mpsc::channel();

    let outcome = worker
        .handle()
        .commit("change".into(), false, Vec::new(), events)
        .unwrap();

    assert!(
        matches!(outcome, git_core::commit::CommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    assert!(
        repacked_within(dir.path(), RUNS),
        "{} packs",
        packs(dir.path())
    );
}

#[test]
fn a_fetch_runs_maintenance_afterwards_also_when_it_brings_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = packed_repo();
    let remote = TempDir::new().unwrap();
    Repository::init_bare(remote.path()).unwrap();
    repo.remote("origin", remote.path().to_str().unwrap())
        .unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let (events, rx) = mpsc::channel();

    worker
        .handle()
        .fetch_remote("origin".into(), None, events)
        .unwrap();
    let events: Vec<_> = rx.iter().collect();

    assert!(
        matches!(
            events.last(),
            Some(TransferEvent::Completed { error: None, .. })
        ),
        "{events:?}"
    );
    assert!(
        repacked_within(dir.path(), RUNS),
        "{} packs",
        packs(dir.path())
    );
}

#[test]
fn a_fast_forward_merge_runs_maintenance_afterwards() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = packed_repo();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let main = repo.head().unwrap().shorthand().unwrap().to_string();
    repo.branch("ahead", &head, false).unwrap();
    git_ok(dir.path(), &["checkout", "-q", "ahead"]);
    git_ok(
        dir.path(),
        &[
            "-c",
            "maintenance.auto=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "ahead",
        ],
    );
    git_ok(dir.path(), &["checkout", "-q", &main]);
    assert_eq!(packs(dir.path()), 3);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let (events, _rx) = mpsc::channel();

    let outcome = worker
        .handle()
        .start_merge("ahead".into(), Default::default(), events)
        .unwrap();

    assert_eq!(outcome, MergeOutcome::FastForwarded);
    assert!(
        repacked_within(dir.path(), RUNS),
        "{} packs",
        packs(dir.path())
    );
}

#[test]
fn maintenance_auto_false_runs_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = packed_repo();
    repo.config()
        .unwrap()
        .set_bool("maintenance.auto", false)
        .unwrap();
    stage_a_change(dir.path());
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let (events, _rx) = mpsc::channel();

    worker
        .handle()
        .commit("change".into(), false, Vec::new(), events)
        .unwrap();

    assert!(!repacked_within(dir.path(), STAYS));
}

#[test]
fn a_cherry_pick_runs_no_maintenance() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = packed_repo();
    let main = repo.head().unwrap().shorthand().unwrap().to_string();
    git_ok(dir.path(), &["checkout", "-q", "-b", "side", "HEAD~1"]);
    write_file(dir.path(), "other.txt", "side\n");
    git_ok(dir.path(), &["add", "other.txt"]);
    git_ok(
        dir.path(),
        &["-c", "maintenance.auto=false", "commit", "-q", "-m", "side"],
    );
    let side = repo.revparse_single("side").unwrap().id().to_string();
    git_ok(dir.path(), &["checkout", "-q", &main]);
    assert_eq!(packs(dir.path()), 3);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let (events, _rx) = mpsc::channel();

    let outcome = worker.handle().cherry_pick(side, None, events).unwrap();

    assert!(
        matches!(outcome, git_core::pick::PickOutcome::Committed { .. }),
        "{outcome:?}"
    );
    assert!(!repacked_within(dir.path(), STAYS));
}

#[cfg(unix)]
#[test]
fn a_commit_a_hook_refused_runs_no_maintenance() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = packed_repo();
    install_hook(&repo, "pre-commit", "exit 1");
    stage_a_change(dir.path());
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let (events, _rx) = mpsc::channel();

    let outcome = worker
        .handle()
        .commit("change".into(), false, Vec::new(), events)
        .unwrap();

    assert!(
        matches!(outcome, git_core::commit::CommitOutcome::HookFailed { .. }),
        "{outcome:?}"
    );
    assert!(!repacked_within(dir.path(), STAYS));
}

/// In an untrusted VSCode workspace git's maintenance, which reads the repository's config and
/// can run its `pre-auto-gc` hook, is skipped without a word: the commit itself goes through.
#[test]
fn an_untrusted_workspace_s_commit_runs_no_maintenance() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _repo) = packed_repo();
    stage_a_change(dir.path());
    let worker = Worker::spawn_with_trust(
        dir.path().to_path_buf(),
        crate::worker::WorkspaceTrust::restricted(),
    )
    .unwrap();
    let (events, _rx) = mpsc::channel();

    let outcome = worker
        .handle()
        .commit("change".into(), false, Vec::new(), events)
        .unwrap();

    assert!(
        matches!(outcome, git_core::commit::CommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    assert!(!repacked_within(dir.path(), STAYS));
}
