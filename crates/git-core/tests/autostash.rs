//! `rebase.autoStash` and `merge.autoStash` (#1332): with the setting on, a rebase, a merge or a
//! pull stashes the tracked local changes first, runs, and puts them back afterwards (a
//! conflict putting them back leaves them in the stash list as "autostash"). Each case runs the
//! same operation with git in a twin of the repository and compares the work tree, the index
//! and the stash list.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::merge::{abort_merge, start_merge, MergeOptions, MergeOutcome};
use git_core::rebase::{
    abort_rebase, commits_since, start_rebase, RebaseAction, RebasePlanEntry, RebaseStepResult,
};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

/// Commits `path` alone, leaving the rest of the index and the work tree as they are.
fn commit_only(dir: &Path, path: &str, contents: &str, message: &str) {
    common::write_file(dir, path, contents);
    git(dir, &["add", path]);
    git(dir, &["commit", "-q", "-m", message, "--", path]);
}

fn commit_file(dir: &Path, path: &str, contents: &str, message: &str) {
    common::write_file(dir, path, contents);
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// `main` (checked out) and `other` share `a.txt`, `b.txt` and `c.txt`; `other` then changes
/// `c.txt` (and `a.txt` when `other_changes_a`), `main` adds `m.txt`. The work tree has an
/// unstaged change to `a.txt` and a staged one to `b.txt`; `setting` is on.
fn dirty_repo(setting: &str, other_changes_a: bool) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    common::write_file(path, "a.txt", "a\n");
    common::write_file(path, "b.txt", "b\n");
    commit_file(path, "c.txt", "c\n", "base");
    git(path, &["branch", "other"]);
    git(path, &["switch", "-q", "other"]);
    if other_changes_a {
        common::write_file(path, "a.txt", "a from other\n");
    }
    commit_file(path, "c.txt", "c from other\n", "other");
    git(path, &["switch", "-q", "main"]);
    commit_file(path, "m.txt", "m\n", "main");
    common::write_file(path, "a.txt", "a mine\n");
    common::write_file(path, "b.txt", "b mine\n");
    git(path, &["add", "b.txt"]);
    git(path, &["config", setting, "true"]);
    (dir, repo)
}

/// What git shows of the state: `status --porcelain`, the stash list's subjects, and each file.
fn state(dir: &Path) -> (String, String, Vec<(String, String)>) {
    let out = |args: &[&str]| {
        let output = test_support::git(dir, args);
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let mut files = Vec::new();
    for name in ["a.txt", "b.txt", "c.txt", "m.txt"] {
        let contents = std::fs::read_to_string(dir.join(name)).unwrap_or_default();
        files.push((name.to_string(), contents));
    }
    (
        out(&["status", "--porcelain"]),
        out(&["stash", "list", "--format=%gs"]),
        files,
    )
}

fn rebase_onto_other(repo: &Repository) -> RebaseStepResult {
    let plan = commits_since(repo, "other")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            commit_id: commit.id,
            action: RebaseAction::Pick,
            combined_message: None,
        })
        .collect();
    start_rebase(repo, "other", plan).unwrap().1
}

#[test]
fn a_rebase_with_rebase_autostash_puts_the_changes_back_as_git_rebase_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("rebase.autoStash", false);
    let (twin_dir, _twin) = common::twin(dir.path());

    let step = rebase_onto_other(&repo);
    git(twin_dir.path(), &["rebase", "-q", "other"]);

    assert_eq!(step, RebaseStepResult::Done);
    let theirs = state(twin_dir.path());
    assert_eq!(theirs.0, " M a.txt\n M b.txt\n", "git");
    assert_eq!(state(dir.path()), theirs);
}

#[test]
fn a_rebase_whose_changes_conflict_coming_back_keeps_them_in_the_stash_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("rebase.autoStash", true);
    let (twin_dir, _twin) = common::twin(dir.path());

    let step = rebase_onto_other(&repo);
    git(twin_dir.path(), &["rebase", "-q", "other"]);

    assert_eq!(step, RebaseStepResult::Done);
    let theirs = state(twin_dir.path());
    assert_eq!(theirs.1, "autostash\n", "git");
    assert_eq!(state(dir.path()), theirs);
}

#[test]
fn an_aborted_rebase_puts_the_autostash_back_as_git_rebase_abort_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("rebase.autoStash", false);
    // `main` and `other` both change `c.txt`: the rebase stops on that conflict.
    commit_only(dir.path(), "c.txt", "c from main\n", "main changes c");
    let (twin_dir, _twin) = common::twin(dir.path());

    let plan = commits_since(&repo, "other")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            commit_id: commit.id,
            action: RebaseAction::Pick,
            combined_message: None,
        })
        .collect();
    let (state_of_rebase, step) = start_rebase(&repo, "other", plan).unwrap();
    assert!(
        matches!(step, RebaseStepResult::Conflicted { .. }),
        "{step:?}"
    );
    abort_rebase(&repo, &state_of_rebase).unwrap();
    let stopped = test_support::git(twin_dir.path(), &["rebase", "-q", "other"]);
    assert!(!stopped.status.success(), "git's rebase stops");
    git(twin_dir.path(), &["rebase", "--abort"]);

    let theirs = state(twin_dir.path());
    assert_eq!(theirs.1, "", "git");
    assert_eq!(state(dir.path()), theirs);
}

/// #1539: a rebase whose `finish` failed (another git process held HEAD's lock) stays paused,
/// and its autostash waits for Continue, as for any paused rebase.
#[cfg(unix)]
#[test]
fn a_rebase_kept_paused_by_a_failed_finish_puts_the_autostash_back_on_continue() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("rebase.autoStash", false);
    let (twin_dir, _twin) = common::twin(dir.path());
    let hook = common::install_hook(
        &repo.path().join("hooks"),
        "post-commit",
        "touch .git/HEAD.lock",
    );
    let plan = commits_since(&repo, "other")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            commit_id: commit.id,
            action: RebaseAction::Pick,
            combined_message: None,
        })
        .collect();

    let started = start_rebase(&repo, "other", plan);

    let mut kept = match started {
        Err(git_core::rebase::RebaseError::StillPaused { state, .. }) => *state,
        other => panic!("expected StillPaused, got {other:?}"),
    };
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "a\n"
    );
    std::fs::remove_file(hook).unwrap();
    std::fs::remove_file(repo.path().join("HEAD.lock")).unwrap();
    let continued = git_core::rebase::rebase_continue(&repo, &mut kept).unwrap();
    git(twin_dir.path(), &["rebase", "-q", "other"]);

    assert_eq!(continued, RebaseStepResult::Done);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
}

#[test]
fn a_merge_with_merge_autostash_puts_the_changes_back_after_its_commit_as_git_merge_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("merge.autoStash", true);
    let (twin_dir, _twin) = common::twin(dir.path());

    let outcome = start_merge(&repo, "other", MergeOptions::default()).unwrap();
    assert_eq!(outcome, MergeOutcome::Merged);
    let mut repo = repo;
    git_core::commit::commit(&mut repo, "Merge branch 'other'", HookOptions::default()).unwrap();
    git(twin_dir.path(), &["merge", "-q", "--no-edit", "other"]);

    let theirs = state(twin_dir.path());
    assert_eq!(theirs.1, "autostash\n", "git: a.txt conflicts coming back");
    assert_eq!(state(dir.path()), theirs);
}

#[test]
fn a_fast_forward_merge_with_merge_autostash_puts_the_changes_back_as_git_merge_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("merge.autoStash", false);
    git(dir.path(), &["stash", "-q"]);
    git(dir.path(), &["switch", "-q", "-c", "ff"]);
    commit_file(dir.path(), "c.txt", "c ahead\n", "ahead");
    git(dir.path(), &["switch", "-q", "main"]);
    git(dir.path(), &["stash", "pop", "-q", "--index"]);
    common::write_file(dir.path(), "c.txt", "c mine\n");
    let (twin_dir, _twin) = common::twin(dir.path());

    let outcome = start_merge(&repo, "ff", MergeOptions::default()).unwrap();
    git(twin_dir.path(), &["merge", "-q", "--no-edit", "ff"]);

    assert_eq!(outcome, MergeOutcome::FastForwarded);
    let theirs = state(twin_dir.path());
    assert_eq!(state(dir.path()), theirs);
    assert_eq!(theirs.1, "autostash\n", "git: c.txt conflicts coming back");
}

#[test]
fn an_aborted_merge_puts_the_autostash_back_as_git_merge_abort_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("merge.autoStash", false);
    commit_only(dir.path(), "c.txt", "c from main\n", "main changes c");
    let (twin_dir, _twin) = common::twin(dir.path());

    let outcome = start_merge(&repo, "other", MergeOptions::default()).unwrap();
    assert!(
        matches!(outcome, MergeOutcome::Conflicted { .. }),
        "{outcome:?}"
    );
    abort_merge(&repo).unwrap();
    let stopped = test_support::git(twin_dir.path(), &["merge", "-q", "--no-edit", "other"]);
    assert!(!stopped.status.success(), "git's merge stops");
    git(twin_dir.path(), &["merge", "--abort"]);

    let theirs = state(twin_dir.path());
    assert_eq!(theirs.0, " M a.txt\n M b.txt\n", "git");
    assert_eq!(state(dir.path()), theirs);
}

#[test]
fn without_autostash_a_rebase_still_refuses_local_changes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("rebase.autoStash", false);
    git(dir.path(), &["config", "rebase.autoStash", "false"]);
    let plan = commits_since(&repo, "other")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            commit_id: commit.id,
            action: RebaseAction::Pick,
            combined_message: None,
        })
        .collect();

    let error = start_rebase(&repo, "other", plan).unwrap_err();

    assert!(
        matches!(error, git_core::rebase::RebaseError::LocalChanges { .. }),
        "{error}"
    );
    assert_eq!(state(dir.path()).1, "");
}

#[test]
fn a_pull_that_rebases_keeping_merges_honours_rebase_autostash() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("rebase.autoStash", false);
    let (twin_dir, _twin) = common::twin(dir.path());

    let step =
        git_core::pull_rebase::rebase_merges(&repo, "other", HookOptions::default()).unwrap();
    git(
        twin_dir.path(),
        &["rebase", "-q", "--rebase-merges", "other"],
    );

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
}

#[test]
fn a_fast_forward_pull_honours_merge_autostash_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("merge.autoStash", false);
    git(dir.path(), &["stash", "-q"]);
    git(dir.path(), &["switch", "-q", "-c", "ff"]);
    commit_file(dir.path(), "a.txt", "a ahead\n", "ahead");
    git(dir.path(), &["switch", "-q", "main"]);
    git(
        dir.path(),
        &["update-ref", "refs/remotes/origin/main", "ff"],
    );
    git(dir.path(), &["stash", "pop", "-q", "--index"]);
    let (twin_dir, _twin) = common::twin(dir.path());

    let outcome = git_core::remote::pull_after_fetch(&repo, "origin", "main").unwrap();
    git(
        twin_dir.path(),
        &["merge", "-q", "--ff-only", "origin/main"],
    );

    assert!(
        matches!(outcome, git_core::remote::PullOutcome::FastForwarded { .. }),
        "{outcome:?}"
    );
    let theirs = state(twin_dir.path());
    assert_eq!(theirs.1, "autostash\n", "git: a.txt conflicts coming back");
    assert_eq!(state(dir.path()), theirs);
}

/// HEAD moved away during the pause: Abort can't go back to the branch, so the autostash goes
/// into the stash list instead of waiting in a file nothing reads any more.
#[test]
fn an_abort_that_cannot_return_to_the_branch_keeps_the_autostash_in_the_list() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("rebase.autoStash", false);
    commit_only(dir.path(), "c.txt", "c from main\n", "main changes c");
    let plan = commits_since(&repo, "other")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            commit_id: commit.id,
            action: RebaseAction::Pick,
            combined_message: None,
        })
        .collect();
    let (paused, step) = start_rebase(&repo, "other", plan).unwrap();
    assert!(
        matches!(step, RebaseStepResult::Conflicted { .. }),
        "{step:?}"
    );
    git(dir.path(), &["reset", "-q", "--hard"]);
    git(dir.path(), &["switch", "-q", "--detach", "other"]);

    let abort = abort_rebase(&repo, &paused).unwrap();

    assert!(!abort.restored);
    assert_eq!(state(dir.path()).1, "autostash\n");
}

/// A pull git config rebases fast-forwards with `rebase.autoStash`, as `git pull` runs its
/// `git merge --ff-only` with `--autostash` then.
#[test]
fn a_fast_forward_pull_that_rebases_honours_rebase_autostash() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = dirty_repo("rebase.autoStash", false);
    git(dir.path(), &["config", "pull.rebase", "true"]);
    git(dir.path(), &["stash", "-q"]);
    git(dir.path(), &["switch", "-q", "-c", "ff"]);
    commit_file(dir.path(), "a.txt", "a ahead\n", "ahead");
    git(dir.path(), &["switch", "-q", "main"]);
    git(
        dir.path(),
        &["update-ref", "refs/remotes/origin/main", "ff"],
    );
    git(dir.path(), &["stash", "pop", "-q", "--index"]);
    let (twin_dir, _twin) = common::twin(dir.path());

    let outcome = git_core::remote::pull_after_fetch(&repo, "origin", "main").unwrap();
    git(
        twin_dir.path(),
        &["merge", "-q", "--ff-only", "--autostash", "origin/main"],
    );

    assert!(
        matches!(outcome, git_core::remote::PullOutcome::FastForwarded { .. }),
        "{outcome:?}"
    );
    assert_eq!(state(dir.path()), state(twin_dir.path()));
}
