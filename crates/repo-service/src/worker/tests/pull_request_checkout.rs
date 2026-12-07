//! Check out pull request and Fetch only through the worker (#1348): the fetch is a transfer
//! (progress events, a Fetch in the operation log), the branch one undo step.

use super::*;
use crate::pull_requests::{PullRequestBranchOutcome, PullRequestCheckout};
use git_core::branch::PullRequestBranch;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// A bare forge with `main` (a) and `fix` (a, f), `refs/pull/12/head` at a fork's commit (a,
/// p) and `refs/pull/13/head` at `fix`; the local clone tracks it as `origin`, fetched before
/// the pull refs existed. Returns (forge, local dir, fork commit, fix commit).
fn forge() -> (TempDir, TempDir, String, String) {
    let work = TempDir::new().unwrap();
    let path = work.path();
    git(path, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
    ] {
        git(path, &["config", key, value]);
    }
    write_file(path, "a", "a\n");
    git(path, &["add", "a"]);
    git(path, &["commit", "-q", "-m", "a"]);
    git(path, &["switch", "-q", "-c", "fix"]);
    write_file(path, "f", "f\n");
    git(path, &["add", "f"]);
    git(path, &["commit", "-q", "-m", "f"]);
    let fix = git(path, &["rev-parse", "HEAD"]);
    git(path, &["switch", "-q", "-c", "fork", "main"]);
    write_file(path, "p", "p\n");
    git(path, &["add", "p"]);
    git(path, &["commit", "-q", "-m", "p"]);
    let fork = git(path, &["rev-parse", "HEAD"]);
    let bare = TempDir::new().unwrap();
    git(
        bare.path(),
        &["clone", "-q", "--bare", path.to_str().unwrap(), "."],
    );
    git(bare.path(), &["update-ref", "-d", "refs/heads/fork"]);
    let local = TempDir::new().unwrap();
    git(
        local.path(),
        &["clone", "-q", bare.path().to_str().unwrap(), "."],
    );
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
    ] {
        git(local.path(), &["config", key, value]);
    }
    git(bare.path(), &["update-ref", "refs/pull/12/head", &fork]);
    git(bare.path(), &["update-ref", "refs/pull/13/head", &fix]);
    (bare, local, fork, fix)
}

fn github(number: u64, source: &str, same: bool) -> PullRequestCheckout {
    PullRequestCheckout {
        provider: ForgeProvider::GitHub,
        number,
        source_branch: source.into(),
        same_repository: same,
        head_repository: Some(if same { "acme/widget" } else { "ada/widget" }.into()),
    }
}

fn target(dir: &Path, refname: &str) -> Option<String> {
    let output = test_support::git(dir, &["rev-parse", "-q", "--verify", refname]);
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap().trim().to_string())
}

#[test]
fn a_pull_request_from_a_fork_is_fetched_and_gets_its_branch_as_one_undo_step() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_bare, local, fork, _fix) = forge();
    let worker = Worker::spawn(local.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let (events_tx, events_rx) = mpsc::channel();

    let head = handle
        .fetch_pull_request("origin".into(), github(12, "feature", false), events_tx)
        .unwrap();

    assert_eq!(head.commit_id, fork);
    assert_eq!(head.ref_name, "refs/remotes/origin/pr/12");
    assert_eq!(head.upstream, None);
    let events: Vec<TransferEvent> = events_rx.try_iter().collect();
    assert!(
        events.iter().any(|event| matches!(
            event,
            TransferEvent::Completed {
                operation: TransferOperation::Fetch,
                error: None,
                ..
            }
        )),
        "{events:?}"
    );
    let undo_before = handle.get_undo_state().unwrap().undo;

    let outcome = handle
        .set_pull_request_branch(12, "feature".into(), head.commit_id.clone(), None, false)
        .unwrap();

    assert_eq!(
        outcome,
        PullRequestBranchOutcome {
            name: "pr/12-feature".into(),
            outcome: PullRequestBranch::Created,
        }
    );
    assert_eq!(target(local.path(), "refs/heads/pr/12-feature"), Some(fork));
    assert_ne!(handle.get_undo_state().unwrap().undo, undo_before);
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Branch pr/12-feature for pull request #12")
    );

    assert!(matches!(handle.undo().unwrap(), UndoOutcome::Done { .. }));
    assert_eq!(target(local.path(), "refs/heads/pr/12-feature"), None);
}

/// A same-repository pull request's branch tracks the source branch, so pull and push work.
#[test]
fn a_pull_request_from_the_same_repository_tracks_its_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_bare, local, _fork, fix) = forge();
    let worker = Worker::spawn(local.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let head = handle
        .fetch_pull_request("origin".into(), github(13, "fix", true), mpsc::channel().0)
        .unwrap();
    assert_eq!(head.upstream, Some(("origin".into(), "fix".into())));
    let outcome = handle
        .set_pull_request_branch(13, "fix".into(), head.commit_id, head.upstream, false)
        .unwrap();

    assert_eq!(outcome.name, "pr/13-fix");
    assert_eq!(target(local.path(), "refs/heads/pr/13-fix"), Some(fix));
    assert_eq!(
        git(local.path(), &["config", "branch.pr/13-fix.remote"]),
        "origin"
    );
    assert_eq!(
        git(local.path(), &["config", "branch.pr/13-fix.merge"]),
        "refs/heads/fix"
    );
}

/// Bitbucket has no pull refs: a same-repository pull request fetches its branch.
#[test]
fn a_bitbucket_pull_request_from_the_same_repository_fetches_its_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_bare, local, _fork, fix) = forge();
    git(
        local.path(),
        &["update-ref", "-d", "refs/remotes/origin/fix"],
    );
    let worker = Worker::spawn(local.path().to_path_buf()).unwrap();
    let checkout = PullRequestCheckout {
        provider: ForgeProvider::Bitbucket,
        number: 13,
        source_branch: "fix".into(),
        same_repository: true,
        head_repository: Some("acme/widget".into()),
    };

    let head = worker
        .handle()
        .fetch_pull_request("origin".into(), checkout, mpsc::channel().0)
        .unwrap();

    assert_eq!(head.commit_id, fix);
    assert_eq!(head.ref_name, "refs/remotes/origin/fix");
}

/// A Bitbucket fork the answer doesn't name can't be fetched: nothing is tried.
#[test]
fn a_bitbucket_pull_request_from_an_unnamed_fork_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_bare, local, _fork, _fix) = forge();
    let worker = Worker::spawn(local.path().to_path_buf()).unwrap();
    let checkout = PullRequestCheckout {
        provider: ForgeProvider::Bitbucket,
        number: 12,
        source_branch: "feature".into(),
        same_repository: false,
        head_repository: None,
    };

    let error = worker
        .handle()
        .fetch_pull_request("origin".into(), checkout, mpsc::channel().0)
        .unwrap_err();

    assert_eq!(
        error.message,
        "Browsitory can't tell which repository pull request #12 comes from."
    );
}

/// A pull ref the forge doesn't have: the reply names it, and nothing is written.
#[test]
fn a_missing_pull_request_is_reported_by_name() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_bare, local, _fork, _fix) = forge();
    let worker = Worker::spawn(local.path().to_path_buf()).unwrap();

    let error = worker
        .handle()
        .fetch_pull_request(
            "origin".into(),
            github(99, "gone", false),
            mpsc::channel().0,
        )
        .unwrap_err();

    assert_eq!(
        error.message,
        "the remote has no refs/pull/99/head; the pull request may be closed or its branch deleted"
    );
    assert_eq!(target(local.path(), "refs/remotes/origin/pr/99"), None);
}

/// The operation log shows a diverged or checked-out pull request branch as stopped, saying why.
#[test]
fn the_operation_log_shows_a_branch_left_alone_as_stopped() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_bare, local, fork, fix) = forge();
    git(local.path(), &["branch", "pr/12-feature", &fix]);
    let worker = Worker::spawn(local.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let last = |handle: &super::super::WorkerHandle| {
        handle.get_status().unwrap();
        let entry = handle.operation_log(None, 1).entries.remove(0);
        assert_eq!(entry.name, "Pull request branch");
        (entry.outcome, entry.message)
    };

    handle
        .set_pull_request_branch(12, "feature".into(), fork.clone(), None, false)
        .unwrap();
    assert_eq!(
        last(&handle),
        (
            crate::oplog::OperationOutcome::Stopped,
            Some("The branch has diverged from the pull request.".to_string())
        )
    );

    let main = git(local.path(), &["rev-parse", "origin/main"]);
    git(local.path(), &["switch", "-q", "pr/12-feature"]);
    handle
        .set_pull_request_branch(12, "feature".into(), main, None, true)
        .unwrap();
    assert_eq!(
        last(&handle),
        (
            crate::oplog::OperationOutcome::Stopped,
            Some("The branch is checked out.".to_string())
        )
    );
}

/// A branch that diverged from the pull request is kept unless reset is asked for.
#[test]
fn a_diverged_pull_request_branch_is_kept_unless_reset() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_bare, local, fork, fix) = forge();
    git(local.path(), &["branch", "pr/12-feature", &fix]);
    let worker = Worker::spawn(local.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let kept = handle
        .set_pull_request_branch(12, "feature".into(), fork.clone(), None, false)
        .unwrap();
    assert_eq!(kept.outcome, PullRequestBranch::Diverged);
    assert_eq!(target(local.path(), "refs/heads/pr/12-feature"), Some(fix));

    let reset = handle
        .set_pull_request_branch(12, "feature".into(), fork.clone(), None, true)
        .unwrap();
    assert_eq!(reset.outcome, PullRequestBranch::Reset);
    assert_eq!(target(local.path(), "refs/heads/pr/12-feature"), Some(fork));
}
