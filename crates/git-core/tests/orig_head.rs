//! `ORIG_HEAD` after the operations that move HEAD (#1355), compared with git in a twin of the
//! same repository: reset (every mode; from an unborn branch git deletes it), merge (also when
//! up to date, refused as not fast-forward, or squashed), pull (fast-forward, up to date, ahead)
//! and rebase (finished, paused, with autostash or `rebase.updateRefs`, and pull's rebases).
//! Each repository starts with a stale `ORIG_HEAD` at its first commit, as an earlier terminal
//! command leaves it.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::merge::{start_merge, FastForward, MergeError, MergeOptions};
use git_core::rebase::{RebaseAction, RebasePlanEntry, RebaseStepResult};
use git_core::remote::PullOutcome;
use git_core::reset::{reset_to, ResetMode};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn rev(dir: &Path, name: &str) -> String {
    let output = test_support::git(dir, &["rev-parse", name]);
    assert!(output.status.success(), "rev-parse {name}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// `ORIG_HEAD`'s commit, `None` when there is none.
fn orig_head(dir: &Path) -> Option<String> {
    let output = test_support::git(dir, &["rev-parse", "-q", "--verify", "ORIG_HEAD"]);
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap().trim().to_string())
}

fn commit_file(dir: &Path, name: &str, contents: &str) {
    common::write_file(dir, name, contents);
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", name]);
}

/// `main`: a, b, c, d (`base` and `behind` at b); `topic`: t1, t2 on b. HEAD on `branch`,
/// `ORIG_HEAD` stale at a.
fn repo(branch: &str) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    commit_file(path, "a", "a\n");
    commit_file(path, "b", "b\n");
    git(path, &["branch", "base"]);
    git(path, &["branch", "behind"]);
    commit_file(path, "c", "c\n");
    commit_file(path, "d", "d\n");
    git(path, &["switch", "-q", "-c", "topic", "base"]);
    commit_file(path, "t1", "t1\n");
    commit_file(path, "t2", "t2\n");
    git(path, &["switch", "-q", branch]);
    stale_orig_head(path);
    (dir, repo)
}

fn stale_orig_head(path: &Path) {
    let first = rev(path, "main~3");
    git(path, &["update-ref", "ORIG_HEAD", &first]);
}

/// Runs `git <args>` in a twin of `dir` (which may fail, as git refuses some of these) and `app`
/// on `repo`, then compares `ORIG_HEAD` (and HEAD's branch and tree). Returns `ORIG_HEAD`.
fn assert_orig_head_as_git(
    dir: &Path,
    repo: &Repository,
    args: &[&str],
    app: impl FnOnce(&Repository),
) -> Option<String> {
    let (twin_dir, _twin) = common::twin(dir);
    let _ = test_support::git(twin_dir.path(), args);
    app(repo);
    let ours = orig_head(dir);
    assert_eq!(
        ours,
        orig_head(twin_dir.path()),
        "ORIG_HEAD after git {args:?}"
    );
    // HEAD's branch and tree: a rebased commit's id depends on the second it was made.
    let head = |dir: &Path| {
        let branch = test_support::git(dir, &["symbolic-ref", "-q", "HEAD"]).stdout;
        let tree = test_support::git(dir, &["rev-parse", "-q", "--verify", "HEAD^{tree}"]).stdout;
        (
            String::from_utf8(branch).unwrap(),
            String::from_utf8(tree).unwrap(),
        )
    };
    assert_eq!(head(dir), head(twin_dir.path()), "HEAD after git {args:?}");
    ours
}

fn reset_case(mode: ResetMode, flag: &str) {
    let (dir, repo) = repo("main");
    let old_head = rev(dir.path(), "main");
    let base = rev(dir.path(), "base");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["reset", "-q", flag, "base"], |repo| {
        reset_to(repo, &base, mode).unwrap();
    });
    assert_eq!(orig, Some(old_head));
}

#[test]
fn a_soft_reset_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    reset_case(ResetMode::Soft, "--soft");
}

#[test]
fn a_mixed_reset_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    reset_case(ResetMode::Mixed, "--mixed");
}

#[test]
fn a_hard_reset_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    reset_case(ResetMode::Hard, "--hard");
}

/// git deletes `ORIG_HEAD` when it resets an unborn branch: there was no HEAD to remember.
#[test]
fn a_reset_of_an_unborn_branch_deletes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("main");
    git(dir.path(), &["switch", "-q", "--orphan", "fresh"]);
    let base = rev(dir.path(), "base");
    let orig = assert_orig_head_as_git(
        dir.path(),
        &repo,
        &["reset", "-q", "--hard", "base"],
        |repo| {
            reset_to(repo, &base, ResetMode::Hard).unwrap();
        },
    );
    assert_eq!(orig, None);
}

/// Without an `ORIG_HEAD` to delete, the reset of an unborn branch just goes ahead.
#[test]
fn a_reset_of_an_unborn_branch_without_orig_head_works_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("main");
    git(dir.path(), &["update-ref", "-d", "ORIG_HEAD"]);
    git(dir.path(), &["switch", "-q", "--orphan", "fresh"]);
    let base = rev(dir.path(), "base");
    let orig = assert_orig_head_as_git(
        dir.path(),
        &repo,
        &["reset", "-q", "--soft", "base"],
        |repo| {
            reset_to(repo, &base, ResetMode::Soft).unwrap();
        },
    );
    assert_eq!(orig, None);
    assert_eq!(rev(dir.path(), "fresh"), base);
}

#[test]
fn a_fast_forward_merge_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("behind");
    let old_head = rev(dir.path(), "behind");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["merge", "-q", "main"], |repo| {
        start_merge(repo, "main", MergeOptions::default()).unwrap();
    });
    assert_eq!(orig, Some(old_head));
}

/// git writes it before it finds there is nothing to merge.
#[test]
fn an_up_to_date_merge_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("main");
    let old_head = rev(dir.path(), "main");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["merge", "-q", "base"], |repo| {
        start_merge(repo, "base", MergeOptions::default()).unwrap();
    });
    assert_eq!(orig, Some(old_head));
}

/// git writes it before `--ff-only` refuses.
#[test]
fn a_refused_fast_forward_only_merge_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("main");
    let old_head = rev(dir.path(), "main");
    let options = MergeOptions {
        fast_forward: FastForward::Only,
        squash: false,
        pull: false,
    };
    let orig = assert_orig_head_as_git(
        dir.path(),
        &repo,
        &["merge", "-q", "--ff-only", "topic"],
        |repo| {
            let refused = start_merge(repo, "topic", options);
            assert!(
                matches!(refused, Err(MergeError::NotFastForward(_))),
                "{refused:?}"
            );
        },
    );
    assert_eq!(orig, Some(old_head));
}

/// A squash moves no HEAD, but git still writes it.
#[test]
fn a_squash_merge_that_could_fast_forward_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("behind");
    let old_head = rev(dir.path(), "behind");
    let options = MergeOptions {
        fast_forward: FastForward::Allow,
        squash: true,
        pull: false,
    };
    let orig = assert_orig_head_as_git(
        dir.path(),
        &repo,
        &["merge", "-q", "--squash", "main"],
        |repo| {
            start_merge(repo, "main", options).unwrap();
        },
    );
    assert_eq!(orig, Some(old_head));
}

/// Browsitory stages the merge (git commits it); `ORIG_HEAD` is HEAD before either way.
#[test]
fn a_merge_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("main");
    let old_head = rev(dir.path(), "main");
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["merge", "-q", "--no-edit", "topic"]);
    start_merge(&repo, "topic", MergeOptions::default()).unwrap();
    assert_eq!(orig_head(dir.path()), Some(old_head));
    assert_eq!(orig_head(dir.path()), orig_head(twin_dir.path()));
}

/// The topic's commits as a plan of picks onto `onto`.
fn picks(repo: &Repository, onto: &str) -> Vec<RebasePlanEntry> {
    git_core::rebase::commits_since(repo, onto)
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            commit_id: commit.id,
            action: RebaseAction::Pick,
            combined_message: None,
        })
        .collect()
}

#[test]
fn a_rebase_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("topic");
    let old_tip = rev(dir.path(), "topic");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["rebase", "-q", "main"], |repo| {
        let (_, step) = git_core::rebase::start_rebase(repo, "main", picks(repo, "main")).unwrap();
        assert_eq!(step, RebaseStepResult::Done);
    });
    assert_eq!(orig, Some(old_tip));
}

/// git writes it when the rebase starts, so it is there while the rebase is paused.
#[test]
fn a_paused_rebase_has_written_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("topic");
    commit_file(dir.path(), "c", "topic's c\n");
    stale_orig_head(dir.path());
    let old_tip = rev(dir.path(), "topic");
    let (twin_dir, _twin) = common::twin(dir.path());
    let refused = test_support::git(twin_dir.path(), &["rebase", "-q", "main"]);
    assert!(
        !refused.status.success(),
        "git's rebase should stop at the conflict"
    );

    let (_, step) = git_core::rebase::start_rebase(&repo, "main", picks(&repo, "main")).unwrap();

    assert!(
        matches!(step, RebaseStepResult::Conflicted { .. }),
        "{step:?}"
    );
    assert_eq!(orig_head(dir.path()), Some(old_tip));
    assert_eq!(orig_head(dir.path()), orig_head(twin_dir.path()));
}

#[test]
fn a_rebase_with_autostash_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("topic");
    git(dir.path(), &["config", "rebase.autoStash", "true"]);
    common::write_file(dir.path(), "t1", "changed\n");
    let old_tip = rev(dir.path(), "topic");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["rebase", "-q", "main"], |repo| {
        let (_, step) = git_core::rebase::start_rebase(repo, "main", picks(repo, "main")).unwrap();
        assert_eq!(step, RebaseStepResult::Done);
    });
    assert_eq!(orig, Some(old_tip));
    assert_eq!(common::read(dir.path(), "t1"), "changed\n");
}

#[test]
fn a_rebase_that_updates_stacked_branches_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo("topic");
    git(dir.path(), &["config", "rebase.updateRefs", "true"]);
    git(dir.path(), &["branch", "stacked", "topic~1"]);
    let old_tip = rev(dir.path(), "topic");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["rebase", "-q", "main"], |repo| {
        let (_, step) = git_core::rebase::start_rebase(repo, "main", picks(repo, "main")).unwrap();
        assert_eq!(step, RebaseStepResult::Done);
    });
    assert_eq!(orig, Some(old_tip));
}

/// `up` (the upstream: a, then `upstream` commits) cloned as `clone`, which then gets `local`
/// commits and fetches the upstream's. HEAD on `main`, tracking `origin/main`; stale
/// `ORIG_HEAD`. Returns (upstream dir, clone dir, clone).
fn clone_with(
    upstream: &[&str],
    local: &[&str],
) -> (tempfile::TempDir, tempfile::TempDir, Repository) {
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
    for name in upstream {
        commit_file(up_dir.path(), name, &format!("{name}\n"));
    }
    for name in local {
        commit_file(clone_dir.path(), name, &format!("{name}\n"));
    }
    git(clone_dir.path(), &["fetch", "-q"]);
    let first = rev(clone_dir.path(), &format!("HEAD~{}", local.len()));
    git(clone_dir.path(), &["update-ref", "ORIG_HEAD", &first]);
    let repo = Repository::open(clone_dir.path()).unwrap();
    (up_dir, clone_dir, repo)
}

fn pull(repo: &Repository) -> PullOutcome {
    git_core::remote::pull_after_fetch(repo, "origin", "main").unwrap()
}

#[test]
fn a_fast_forward_pull_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = clone_with(&["u1"], &[]);
    let old_head = rev(dir.path(), "main");
    git(
        dir.path(),
        &["update-ref", "ORIG_HEAD", &rev(dir.path(), "origin/main")],
    );
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["pull", "-q", "--ff-only"], |repo| {
        assert!(matches!(pull(repo), PullOutcome::FastForwarded { .. }));
    });
    assert_eq!(orig, Some(old_head));
}

/// git's pull merges, which writes it even with nothing to merge.
#[test]
fn an_up_to_date_pull_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = clone_with(&[], &[]);
    // git's reset leaves `ORIG_HEAD` at the commit it dropped.
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "stale"],
    );
    git(dir.path(), &["reset", "-q", "--hard", "origin/main"]);
    let head = rev(dir.path(), "main");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["pull", "-q"], |repo| {
        assert_eq!(pull(repo), PullOutcome::UpToDate);
    });
    assert_eq!(orig, Some(head));
}

/// A branch ahead of its upstream: git's pull merges ("Already up to date"), writing it.
#[test]
fn a_pull_of_a_branch_ahead_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = clone_with(&[], &["l1"]);
    let head = rev(dir.path(), "main");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["pull", "-q", "--no-rebase"], |repo| {
        assert_eq!(pull(repo), PullOutcome::UpToDate);
    });
    assert_eq!(orig, Some(head));
}

/// With `pull.rebase` a branch ahead of its upstream is up to date for `git rebase`, which then
/// writes nothing: the stale `ORIG_HEAD` stays.
#[test]
fn a_rebasing_pull_of_a_branch_ahead_leaves_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = clone_with(&[], &["l1"]);
    git(dir.path(), &["config", "pull.rebase", "true"]);
    let stale = orig_head(dir.path());
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["pull", "-q"], |repo| {
        assert_eq!(pull(repo), PullOutcome::UpToDate);
    });
    assert_eq!(orig, stale);
}

#[test]
fn a_pull_with_rebase_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = clone_with(&["u1"], &["l1"]);
    let old_tip = rev(dir.path(), "main");
    let orig = assert_orig_head_as_git(dir.path(), &repo, &["pull", "-q", "--rebase"], |repo| {
        let upstream = "refs/remotes/origin/main";
        let plan = git_core::pull_rebase::pull_rebase_plan(repo, upstream).unwrap();
        let (_, step) = git_core::rebase::start_rebase(repo, upstream, plan).unwrap();
        assert_eq!(step, RebaseStepResult::Done);
    });
    assert_eq!(orig, Some(old_tip));
}

#[test]
fn a_pull_with_rebase_merges_writes_orig_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = clone_with(&["u1"], &["l1"]);
    let old_tip = rev(dir.path(), "main");
    let orig = assert_orig_head_as_git(
        dir.path(),
        &repo,
        &["pull", "-q", "--rebase=merges"],
        |repo| {
            let step = git_core::pull_rebase::rebase_merges(
                repo,
                "refs/remotes/origin/main",
                HookOptions::default(),
            )
            .unwrap();
            assert_eq!(step, RebaseStepResult::Done);
        },
    );
    assert_eq!(orig, Some(old_tip));
}
