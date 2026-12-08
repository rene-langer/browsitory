//! Merge into an unborn branch (#1361): `git merge <branch>` on a branch without commits (a
//! fresh `git init`, `git switch --orphan`) checks out the branch's tree, refusing what it would
//! overwrite, and creates the unborn branch at the merged commit with the reflog message
//! "initial pull"; `--no-ff` and `--squash` are refused. Compared with git in a twin.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::merge::{start_merge, FastForward, MergeOptions, MergeOutcome};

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

/// `main`: a, b, with `feature` at b; HEAD on the unborn `o1` (no files), `ORIG_HEAD` at a.
fn repo() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    commit_file(path, "a", "a\n");
    commit_file(path, "b", "b\n");
    git(path, &["branch", "feature"]);
    git(path, &["update-ref", "ORIG_HEAD", "main~1"]);
    git(path, &["switch", "-q", "--orphan", "o1"]);
    (dir, repo)
}

/// What the comparisons look at: HEAD's ref and commit, the reflogs of `o1` and HEAD, ORIG_HEAD,
/// the status and the stash.
fn snapshot(dir: &Path) -> Vec<(bool, String)> {
    [
        &["symbolic-ref", "HEAD"][..],
        &["rev-parse", "-q", "--verify", "HEAD"],
        &["reflog", "show", "--format=%gs", "refs/heads/o1"],
        &["reflog", "show", "-n", "1", "--format=%gs", "HEAD"],
        &["rev-parse", "-q", "--verify", "ORIG_HEAD"],
        &["status", "--porcelain"],
        &["rev-parse", "-q", "--verify", "refs/stash"],
    ]
    .iter()
    .map(|args| git_out(dir, args))
    .collect()
}

/// Runs `git <args>` in a twin and `app` here; both snapshots must match. Returns whether
/// git's merge succeeded.
fn assert_as_git(
    dir: &Path,
    repo: &Repository,
    args: &[&str],
    app: impl FnOnce(&Repository),
) -> bool {
    let (twin_dir, _twin) = common::twin(dir);
    let merged = test_support::git(twin_dir.path(), args).status.success();
    app(repo);
    assert_eq!(
        snapshot(dir),
        snapshot(twin_dir.path()),
        "after git {args:?}"
    );
    merged
}

#[test]
fn a_merge_fast_forwards_an_unborn_branch_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let merged = assert_as_git(dir.path(), &repo, &["merge", "-q", "feature"], |repo| {
        let outcome = start_merge(repo, "feature", MergeOptions::default()).unwrap();
        assert_eq!(outcome, MergeOutcome::FastForwarded);
    });
    assert!(merged);
    assert_eq!(
        git_out(
            dir.path(),
            &["reflog", "show", "--format=%gs", "refs/heads/o1"]
        )
        .1,
        "initial pull\n"
    );
    assert_eq!(common::read(dir.path(), "b"), "b\n");
}

#[test]
fn a_fast_forward_only_merge_fast_forwards_an_unborn_branch_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let options = MergeOptions {
        fast_forward: FastForward::Only,
        squash: false,
        pull: false,
    };
    let merged = assert_as_git(
        dir.path(),
        &repo,
        &["merge", "-q", "--ff-only", "feature"],
        |repo| {
            assert_eq!(
                start_merge(repo, "feature", options).unwrap(),
                MergeOutcome::FastForwarded
            );
        },
    );
    assert!(merged);
}

/// A staged file the merged branch doesn't have stays staged, as in git.
#[test]
fn a_merge_into_an_unborn_branch_keeps_a_staged_new_file_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    common::write_file(dir.path(), "x", "x\n");
    git(dir.path(), &["add", "x"]);
    let merged = assert_as_git(dir.path(), &repo, &["merge", "-q", "feature"], |repo| {
        start_merge(repo, "feature", MergeOptions::default()).unwrap();
    });
    assert!(merged);
    assert_eq!(git_out(dir.path(), &["status", "--porcelain"]).1, "A  x\n");
}

/// With `merge.autoStash` nothing is stashed (git stashes nothing on an unborn branch).
#[test]
fn a_merge_into_an_unborn_branch_with_autostash_stashes_nothing_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.autoStash", "true"]);
    common::write_file(dir.path(), "x", "x\n");
    git(dir.path(), &["add", "x"]);
    let merged = assert_as_git(dir.path(), &repo, &["merge", "-q", "feature"], |repo| {
        assert_eq!(
            start_merge(repo, "feature", MergeOptions::default()).unwrap(),
            MergeOutcome::FastForwarded
        );
    });
    assert!(merged);
    assert!(!git_out(dir.path(), &["rev-parse", "-q", "--verify", "refs/stash"]).0);
}

/// An untracked file where the merge brings a file is refused, changing nothing.
#[test]
fn a_merge_into_an_unborn_branch_refuses_an_untracked_file_in_the_way_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    common::write_file(dir.path(), "a", "mine\n");
    let merged = assert_as_git(dir.path(), &repo, &["merge", "-q", "feature"], |repo| {
        let refused = start_merge(repo, "feature", MergeOptions::default());
        assert!(refused.is_err(), "{refused:?}");
    });
    assert!(!merged);
    assert_eq!(common::read(dir.path(), "a"), "mine\n");
}

/// A staged file that differs from the merged branch's is refused, changing nothing.
#[test]
fn a_merge_into_an_unborn_branch_refuses_a_staged_file_in_the_way_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    common::write_file(dir.path(), "a", "mine\n");
    git(dir.path(), &["add", "a"]);
    let merged = assert_as_git(dir.path(), &repo, &["merge", "-q", "feature"], |repo| {
        let refused = start_merge(repo, "feature", MergeOptions::default());
        assert!(refused.is_err(), "{refused:?}");
    });
    assert!(!merged);
    assert_eq!(common::read(dir.path(), "a"), "mine\n");
}

#[test]
fn a_merge_commit_into_an_unborn_branch_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let options = MergeOptions {
        fast_forward: FastForward::Never,
        squash: false,
        pull: false,
    };
    let merged = assert_as_git(
        dir.path(),
        &repo,
        &["merge", "-q", "--no-ff", "feature"],
        |repo| {
            let refused = start_merge(repo, "feature", options);
            assert_eq!(
                refused.unwrap_err().to_string(),
                "Non-fast-forward commit does not make sense into an empty head: 'o1' has no \
             commits yet. Merge with fast-forward instead."
            );
        },
    );
    assert!(!merged);
}

#[test]
fn a_squash_merge_into_an_unborn_branch_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let options = MergeOptions {
        fast_forward: FastForward::Allow,
        squash: true,
        pull: false,
    };
    let merged = assert_as_git(
        dir.path(),
        &repo,
        &["merge", "-q", "--squash", "feature"],
        |repo| {
            let refused = start_merge(repo, "feature", options);
            assert_eq!(
                refused.unwrap_err().to_string(),
                "Squash commit into empty head not supported yet: 'o1' has no commits yet. Merge \
             without squashing instead."
            );
        },
    );
    assert!(!merged);
}

/// A merge already in progress (`MERGE_HEAD`) refuses the merge, as git refuses it ("You have
/// not concluded your merge").
#[test]
fn a_merge_into_an_unborn_branch_refuses_while_a_merge_is_in_progress_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let feature = git_out(dir.path(), &["rev-parse", "feature"]).1;
    std::fs::write(dir.path().join(".git/MERGE_HEAD"), feature).unwrap();
    let merged = assert_as_git(dir.path(), &repo, &["merge", "-q", "feature"], |repo| {
        let refused = start_merge(repo, "feature", MergeOptions::default());
        assert!(
            matches!(refused, Err(git_core::merge::MergeError::AlreadyMerging)),
            "{refused:?}"
        );
    });
    assert!(!merged);
}
