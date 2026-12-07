//! The reflog messages of a fast-forward (#1367), compared with git in a twin: a merge writes
//! `merge <name>: Fast-forward` (the name as given to `git merge`), a pull `pull: Fast-forward`,
//! in the branch's reflog and HEAD's.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::merge::{start_merge, MergeOptions, MergeOutcome};
use git_core::remote::PullOutcome;

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn commit_file(dir: &Path, name: &str, contents: &str) {
    common::write_file(dir, name, contents);
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", name]);
}

/// The newest reflog message of `refname`.
fn newest(dir: &Path, refname: &str) -> String {
    let output = test_support::git(dir, &["reflog", "show", "-n", "1", "--format=%gs", refname]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Runs `git <args>` in a twin of `dir` and `app` on `repo`; the newest reflog messages of
/// `refs/heads/main` and HEAD must match. Returns the branch's.
fn assert_reflog_as_git(
    dir: &Path,
    repo: &Repository,
    args: &[&str],
    app: impl FnOnce(&Repository),
) -> String {
    let (twin_dir, _twin) = common::twin(dir);
    let output = test_support::git(twin_dir.path(), args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    app(repo);
    for refname in ["refs/heads/main", "HEAD"] {
        assert_eq!(
            newest(dir, refname),
            newest(twin_dir.path(), refname),
            "{refname} after git {args:?}"
        );
    }
    newest(dir, "refs/heads/main")
}

/// `main` at a, `feature` at a, b; HEAD on `main`.
fn repo() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    commit_file(path, "a", "a\n");
    git(path, &["switch", "-q", "-c", "feature"]);
    commit_file(path, "b", "b\n");
    git(path, &["switch", "-q", "main"]);
    (dir, repo)
}

#[test]
fn a_fast_forward_merge_writes_the_reflog_message_git_writes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let message = assert_reflog_as_git(dir.path(), &repo, &["merge", "feature"], |repo| {
        let outcome = start_merge(repo, "feature", MergeOptions::default()).unwrap();
        assert_eq!(outcome, MergeOutcome::FastForwarded);
    });
    assert_eq!(message, "merge feature: Fast-forward\n");
}

/// The "Pull has diverged → Merge" path passes the full ref; git names it as typed.
#[test]
fn a_fast_forward_merge_of_a_remote_branch_writes_the_reflog_message_git_writes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(
        dir.path(),
        &["update-ref", "refs/remotes/origin/feature", "feature"],
    );
    let message = assert_reflog_as_git(dir.path(), &repo, &["merge", "origin/feature"], |repo| {
        let outcome =
            start_merge(repo, "refs/remotes/origin/feature", MergeOptions::default()).unwrap();
        assert_eq!(outcome, MergeOutcome::FastForwarded);
    });
    assert_eq!(message, "merge origin/feature: Fast-forward\n");
}

/// `up` (a, then u1) cloned before u1, then fetched: `main` can fast-forward to `origin/main`.
fn clone_behind() -> (tempfile::TempDir, tempfile::TempDir, Repository) {
    let (up_dir, _up) = common::init_repo();
    git(up_dir.path(), &["checkout", "-q", "-b", "main"]);
    commit_file(up_dir.path(), "a", "a\n");
    let clone_dir = tempfile::TempDir::new().unwrap();
    git(
        clone_dir.path(),
        &["clone", "-q", up_dir.path().to_str().unwrap(), "."],
    );
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(clone_dir.path(), &["config", key, value]);
    }
    commit_file(up_dir.path(), "u1", "u1\n");
    git(clone_dir.path(), &["fetch", "-q"]);
    let repo = Repository::open(clone_dir.path()).unwrap();
    (up_dir, clone_dir, repo)
}

#[test]
fn a_fast_forward_pull_writes_the_reflog_message_git_writes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = clone_behind();
    let message = assert_reflog_as_git(dir.path(), &repo, &["pull"], |repo| {
        let outcome = git_core::remote::pull_after_fetch(repo, "origin", "main").unwrap();
        assert!(matches!(outcome, PullOutcome::FastForwarded { .. }));
    });
    assert_eq!(message, "pull: Fast-forward\n");
}

/// A pull that rebases fast-forwards with `git merge --ff-only` when it can: the same message.
#[test]
fn a_fast_forward_pull_with_rebase_writes_the_reflog_message_git_writes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = clone_behind();
    git(dir.path(), &["config", "pull.rebase", "true"]);
    let message = assert_reflog_as_git(dir.path(), &repo, &["pull"], |repo| {
        let outcome = git_core::remote::pull_after_fetch(repo, "origin", "main").unwrap();
        assert!(matches!(outcome, PullOutcome::FastForwarded { .. }));
    });
    assert_eq!(message, "pull: Fast-forward\n");
}
