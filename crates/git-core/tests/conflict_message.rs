//! The `MERGE_MSG` a paused cherry-pick, revert or rebase step leaves (#1384), compared with
//! git's on a twin: the message, then git's `# Conflicts:` list (not libgit2's `#Conflicts:`) in
//! the comment character `core.commentChar` sets, after a scissors line with
//! `commit.cleanup=scissors`. A revert's message is git's, also for `-m` (`reversing changes
//! made to`).

mod common;

use std::path::Path;

use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::pick::{PickOutcome, SequenceKind, SequenceOutcome, StagedOutcome};
use git_core::rebase::{RebaseAction, RebasePlanEntry, RebaseStepResult};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn commit_file(dir: &Path, name: &str, contents: &str, message: &str) -> String {
    std::fs::write(dir.join(name), contents).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", message]);
    git(dir, &["rev-parse", "HEAD"]).trim().to_string()
}

/// The issue's repository: `main` (init, main f) checked out, `side` (init, add g, change f),
/// where `change f` conflicts with `main f` in `f`.
fn repo() -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(path, &["config", key, value]);
    }
    commit_file(path, "f", "a\n", "init");
    git(path, &["checkout", "-q", "-b", "side"]);
    commit_file(path, "g", "b\n", "add g");
    commit_file(path, "f", "c\n", "change f");
    git(path, &["checkout", "-q", "main"]);
    commit_file(path, "f", "d\n", "main f");
    let repo = Repository::open(path).unwrap();
    (dir, repo)
}

fn merge_msg(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(".git/MERGE_MSG")).expect("MERGE_MSG")
}

fn id(dir: &Path, revision: &str) -> String {
    git(dir, &["rev-parse", revision]).trim().to_string()
}

/// Runs `git <args>` (which stops on a conflict) on a twin of `dir`, then `app` on `repo`; both
/// must leave the same `MERGE_MSG`. Returns it.
fn assert_message_as_git(
    dir: &Path,
    repo: &Repository,
    args: &[&str],
    app: impl FnOnce(&Repository),
) -> String {
    let (twin_dir, _twin) = common::twin(dir);
    let output = test_support::git(twin_dir.path(), args);
    assert!(
        !output.status.success(),
        "git {args:?} didn't stop: {output:?}"
    );
    app(repo);
    let ours = merge_msg(dir);
    assert_eq!(ours, merge_msg(twin_dir.path()), "after git {args:?}");
    ours
}

fn conflicted(outcome: PickOutcome) {
    assert!(
        matches!(outcome, PickOutcome::Conflicted { .. }),
        "{outcome:?}"
    );
}

#[test]
fn a_conflicted_revert_lists_the_conflicts_under_git_s_heading() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let target = id(dir.path(), "side");
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["revert", "--no-edit", &target],
        |repo| {
            conflicted(git_core::pick::revert(repo, &target, None, HookOptions::default()).unwrap())
        },
    );
    assert_eq!(
        message,
        format!("Revert \"change f\"\n\nThis reverts commit {target}.\n\n# Conflicts:\n#\tf\n")
    );
}

#[test]
fn a_conflicted_revert_of_a_merge_names_the_parent_it_keeps() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "m1", "main~1"]);
    commit_file(path, "h", "m\n", "m1");
    git(path, &["checkout", "-q", "-b", "mm", "side"]);
    git(path, &["merge", "-q", "--no-edit", "m1"]);
    git(path, &["checkout", "-q", "main"]);
    commit_file(path, "h", "n\n", "n");
    let target = id(path, "mm");
    let message = assert_message_as_git(
        path,
        &repo,
        &["revert", "-m", "1", "--no-edit", &target],
        |repo| {
            conflicted(
                git_core::pick::revert(repo, &target, Some(1), HookOptions::default()).unwrap(),
            )
        },
    );
    assert!(
        message.contains(", reversing\nchanges made to "),
        "{message}"
    );
}

#[test]
fn a_conflicted_pick_lists_the_conflicts_in_core_comment_char() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "core.commentChar", ";"]);
    let target = id(dir.path(), "side");
    let message = assert_message_as_git(dir.path(), &repo, &["cherry-pick", &target], |repo| {
        conflicted(
            git_core::pick::cherry_pick(repo, &target, None, HookOptions::default()).unwrap(),
        )
    });
    assert_eq!(message, "change f\n\n; Conflicts:\n;\tf\n");
}

#[test]
fn a_conflicted_revert_follows_a_scissors_line_with_commit_cleanup_scissors() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "commit.cleanup", "scissors"]);
    let target = id(dir.path(), "side");
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["revert", "--no-edit", &target],
        |repo| {
            conflicted(git_core::pick::revert(repo, &target, None, HookOptions::default()).unwrap())
        },
    );
    assert!(
        message.contains("\n# ------------------------ >8 ------------------------\n"),
        "{message}"
    );
}

#[test]
fn a_conflicted_step_of_a_revert_sequence_lists_the_conflicts_under_git_s_heading() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let ids = [id(dir.path(), "side~1"), id(dir.path(), "side")];
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["revert", "--no-edit", &ids[1], &ids[0]],
        |repo| {
            let run = git_core::pick::revert_many(repo, &ids, HookOptions::default());
            assert!(
                matches!(run.outcome, Ok(SequenceOutcome::Conflicted { .. })),
                "{:?}",
                run.outcome
            );
        },
    );
    assert!(message.ends_with("\n\n# Conflicts:\n#\tf\n"), "{message}");
}

#[test]
fn a_conflicted_revert_without_committing_lists_the_conflicts_in_core_comment_char() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "core.commentChar", ";"]);
    let target = id(dir.path(), "side");
    let message = assert_message_as_git(dir.path(), &repo, &["revert", "-n", &target], |repo| {
        let outcome = git_core::pick::apply_without_commit(
            repo,
            SequenceKind::Revert,
            std::slice::from_ref(&target),
            None,
            false,
        )
        .unwrap();
        assert!(
            matches!(outcome, StagedOutcome::Conflicted { .. }),
            "{outcome:?}"
        );
    });
    assert!(message.ends_with("\n\n; Conflicts:\n;\tf\n"), "{message}");
}

/// `side`'s commits rebased onto `main`.
fn rebase_side(repo: &Repository) -> RebaseStepResult {
    let plan: Vec<RebasePlanEntry> = git_core::rebase::commits_since(repo, "main")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            action: RebaseAction::Pick,
            commit_id: commit.id,
            combined_message: None,
        })
        .collect();
    let (_, result) = git_core::rebase::start_rebase(repo, "main", plan).unwrap();
    result
}

#[test]
fn a_conflicted_rebase_step_lists_the_conflicts_under_git_s_heading() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "side"]);
    let message = assert_message_as_git(dir.path(), &repo, &["rebase", "main"], |repo| {
        let result = rebase_side(repo);
        assert!(
            matches!(result, RebaseStepResult::Conflicted { .. }),
            "{result:?}"
        );
    });
    assert_eq!(message, "change f\n\n# Conflicts:\n#\tf\n");
}

#[test]
fn a_conflicted_rebase_step_lists_the_conflicts_in_core_comment_char() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "side"]);
    git(dir.path(), &["config", "core.commentChar", ";"]);
    let message = assert_message_as_git(dir.path(), &repo, &["rebase", "main"], |repo| {
        rebase_side(repo);
    });
    assert_eq!(message, "change f\n\n; Conflicts:\n;\tf\n");
}
