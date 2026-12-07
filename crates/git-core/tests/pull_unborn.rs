//! Pull into a branch without commits (#1366): `git pull` on an unborn branch with an upstream
//! (a fresh `git init` with a remote, `git switch --orphan` with `branch.<name>.merge`) checks out
//! the upstream's tree, refusing what it would overwrite, and creates the branch with the reflog
//! message "initial pull"; no `ORIG_HEAD`. With a rebase configured, git refuses while the index
//! holds staged changes. Compared with git in a twin.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::remote::{pull_after_fetch, PullOutcome, RemoteError};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn git_out(dir: &Path, args: &[&str]) -> (bool, String) {
    let output = test_support::git(dir, args);
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn commit_file(dir: &Path, name: &str, contents: &str) {
    common::write_file(dir, name, contents);
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", name]);
}

/// The upstream: `main` with a, b.
fn upstream() -> tempfile::TempDir {
    let (dir, _repo) = common::init_repo();
    git(dir.path(), &["checkout", "-q", "-b", "main"]);
    commit_file(dir.path(), "a", "a\n");
    commit_file(dir.path(), "b", "b\n");
    dir
}

/// A fresh `git init` on `main` with `origin` (the upstream) fetched and `main` tracking
/// `origin/main`: no commit of its own yet.
fn fresh_clone(up: &Path) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(path, &["remote", "add", "origin", up.to_str().unwrap()]);
    git(path, &["fetch", "-q", "origin"]);
    git(path, &["config", "branch.main.remote", "origin"]);
    git(path, &["config", "branch.main.merge", "refs/heads/main"]);
    (dir, repo)
}

/// HEAD's ref and commit, the branch's and HEAD's reflogs, ORIG_HEAD, the status and the stash.
fn snapshot(dir: &Path, branch: &str) -> Vec<(bool, String)> {
    let branch_ref = format!("refs/heads/{branch}");
    [
        &["symbolic-ref", "HEAD"][..],
        &["rev-parse", "-q", "--verify", "HEAD"],
        &["reflog", "show", "--format=%gs", &branch_ref],
        &["reflog", "show", "-n", "1", "--format=%gs", "HEAD"],
        &["rev-parse", "-q", "--verify", "ORIG_HEAD"],
        &["status", "--porcelain"],
        &["rev-parse", "-q", "--verify", "refs/stash"],
    ]
    .iter()
    .map(|args| git_out(dir, args))
    .collect()
}

/// Runs `git pull` in a twin and `app` here; both snapshots must match. Returns whether git's
/// pull succeeded.
fn assert_as_git(
    dir: &Path,
    repo: &Repository,
    branch: &str,
    app: impl FnOnce(&Repository),
) -> bool {
    let (twin_dir, _twin) = common::twin(dir);
    let pulled = test_support::git(twin_dir.path(), &["pull", "-q"])
        .status
        .success();
    app(repo);
    assert_eq!(
        snapshot(dir, branch),
        snapshot(twin_dir.path(), branch),
        "after git pull"
    );
    pulled
}

#[test]
fn a_pull_into_a_fresh_repository_creates_the_branch_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = fresh_clone(up.path());
    let pulled = assert_as_git(dir.path(), &repo, "main", |repo| {
        let outcome = pull_after_fetch(repo, "origin", "main").unwrap();
        assert_eq!(
            outcome,
            PullOutcome::FastForwarded {
                upstream_ref: "refs/remotes/origin/main".into()
            }
        );
    });
    assert!(pulled);
    assert_eq!(
        git_out(
            dir.path(),
            &["reflog", "show", "--format=%gs", "refs/heads/main"]
        )
        .1,
        "initial pull\n"
    );
    assert_eq!(common::read(dir.path(), "b"), "b\n");
    assert!(!dir.path().join(".git/ORIG_HEAD").exists());
}

/// An orphan branch whose upstream is configured, in a repository with commits of its own.
#[test]
fn a_pull_into_an_orphan_branch_creates_it_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = fresh_clone(up.path());
    let path = dir.path();
    git(path, &["symbolic-ref", "HEAD", "refs/heads/other"]);
    commit_file(path, "o", "o\n");
    git(path, &["switch", "-q", "--orphan", "o1"]);
    git(path, &["config", "branch.o1.remote", "origin"]);
    git(path, &["config", "branch.o1.merge", "refs/heads/main"]);
    let pulled = assert_as_git(path, &repo, "o1", |repo| {
        let outcome = pull_after_fetch(repo, "origin", "main").unwrap();
        assert!(matches!(outcome, PullOutcome::FastForwarded { .. }));
    });
    assert!(pulled);
    assert_eq!(common::read(path, "a"), "a\n");
}

/// A staged new file the upstream doesn't have stays staged, as in git.
#[test]
fn a_pull_into_an_unborn_branch_keeps_a_staged_new_file_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = fresh_clone(up.path());
    common::write_file(dir.path(), "x", "x\n");
    git(dir.path(), &["add", "x"]);
    let pulled = assert_as_git(dir.path(), &repo, "main", |repo| {
        pull_after_fetch(repo, "origin", "main").unwrap();
    });
    assert!(pulled);
    assert_eq!(git_out(dir.path(), &["status", "--porcelain"]).1, "A  x\n");
}

/// An untracked file where the upstream has one: git refuses and nothing changes.
#[test]
fn a_pull_into_an_unborn_branch_refuses_an_untracked_file_in_the_way_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = fresh_clone(up.path());
    common::write_file(dir.path(), "b", "mine\n");
    let pulled = assert_as_git(dir.path(), &repo, "main", |repo| {
        let error = pull_after_fetch(repo, "origin", "main").unwrap_err();
        assert!(
            matches!(&error, RemoteError::DirtyWorktree { paths } if paths == &["b"]),
            "{error:?}"
        );
    });
    assert!(!pulled);
    assert_eq!(common::read(dir.path(), "b"), "mine\n");
}

/// With `pull.rebase`, git refuses to pull into an unborn branch whose index holds staged
/// changes ("Updating an unborn branch with changes added to the index").
#[test]
fn a_rebasing_pull_into_an_unborn_branch_with_staged_changes_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = fresh_clone(up.path());
    git(dir.path(), &["config", "pull.rebase", "true"]);
    common::write_file(dir.path(), "x", "x\n");
    git(dir.path(), &["add", "x"]);
    let pulled = assert_as_git(dir.path(), &repo, "main", |repo| {
        let error = pull_after_fetch(repo, "origin", "main").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Updating an unborn branch with changes added to the index isn't possible when the \
             pull rebases. Unstage them, then try again."
        );
    });
    assert!(!pulled);
}

/// With `pull.rebase` and nothing staged, git creates the branch as without it.
#[test]
fn a_rebasing_pull_into_an_unborn_branch_creates_it_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = fresh_clone(up.path());
    git(dir.path(), &["config", "pull.rebase", "true"]);
    let pulled = assert_as_git(dir.path(), &repo, "main", |repo| {
        let outcome = pull_after_fetch(repo, "origin", "main").unwrap();
        assert!(matches!(outcome, PullOutcome::FastForwarded { .. }));
    });
    assert!(pulled);
}

/// The toolbar's Pull needs the upstream: a branch without commits reports the one it has
/// configured, with no counts (there is nothing of its own to count from).
#[test]
fn an_unborn_branch_reports_its_configured_upstream_without_counts() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (_dir, repo) = fresh_clone(up.path());
    let upstream = git_core::remote::current_upstream(&repo).unwrap().unwrap();
    assert_eq!(
        (
            upstream.local_branch.as_str(),
            upstream.remote_name.as_str(),
            upstream.remote_branch.as_str(),
            upstream.ahead,
            upstream.behind,
            upstream.push_remote.as_str(),
        ),
        ("main", "origin", "main", None, None, "origin")
    );
}
