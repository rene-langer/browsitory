//! `revert.reference` (#1441): a revert's message names the reverted commit as
//! `git show -s --pretty=reference` does, under git's title line, as
//! `git -c revert.reference=true revert --no-edit` writes it. Each test runs the same revert on
//! a twin with the git CLI and compares the messages.

mod common;

use std::path::Path;

use git_core::hooks::HookOptions;
use git_core::pick::{apply_without_commit, revert, revert_many, PickOutcome, SequenceKind};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `f` changed by `one` and then by `two`, whose subject runs over two lines and whose author
/// date is late on 1 January in UTC-5 (2 January in UTC); `revert.reference` on.
fn repo() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    git(dir.path(), &["config", "revert.reference", "true"]);
    common::write_file(dir.path(), "f", "one\n");
    git(dir.path(), &["add", "f"]);
    git(dir.path(), &["commit", "-q", "-m", "one"]);
    common::write_file(dir.path(), "f", "two\n");
    let output = test_support::git_command(dir.path())
        .env("GIT_AUTHOR_DATE", "2026-01-01T23:30:00 -0500")
        .args(["commit", "-q", "-am", "two\nruns on\n\nbody"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    (dir, repo)
}

fn head(dir: &Path) -> String {
    stdout(dir, &["rev-parse", "HEAD"]).trim().to_string()
}

fn message(dir: &Path) -> String {
    stdout(dir, &["log", "-1", "--format=%B"])
}

#[test]
fn a_revert_names_the_commit_by_reference_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());
    let reverted = head(dir.path());

    let outcome = revert(&repo, &reverted, None, HookOptions::default()).unwrap();
    git(twin_dir.path(), &["revert", "--no-edit", "HEAD"]);

    assert!(matches!(outcome, PickOutcome::Committed { .. }));
    let short = &reverted[..7];
    assert_eq!(
        message(dir.path()),
        format!(
            "# *** SAY WHY WE ARE REVERTING ON THE TITLE LINE ***\n\nThis reverts commit {short} \
             (two runs on, 2026-01-01).\n\n"
        )
    );
    assert_eq!(message(dir.path()), message(twin_dir.path()));
}

#[test]
fn the_reference_takes_its_length_from_core_abbrev_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "core.abbrev", "12"]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let reverted = head(dir.path());

    revert(&repo, &reverted, None, HookOptions::default()).unwrap();
    git(twin_dir.path(), &["revert", "--no-edit", "HEAD"]);

    assert!(message(dir.path()).contains(&format!("commit {} (", &reverted[..12])));
    assert_eq!(message(dir.path()), message(twin_dir.path()));
}

/// The title line stays git's also for a revert of a revert, which otherwise says `Reapply`.
#[test]
fn a_revert_of_a_revert_keeps_the_title_line_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    common::write_file(dir.path(), "f", "three\n");
    git(dir.path(), &["commit", "-q", "-am", "Revert \"two\""]);
    let (twin_dir, _twin) = common::twin(dir.path());

    revert(&repo, &head(dir.path()), None, HookOptions::default()).unwrap();
    git(twin_dir.path(), &["revert", "--no-edit", "HEAD"]);

    assert!(message(dir.path()).starts_with("# *** SAY WHY"));
    assert_eq!(message(dir.path()), message(twin_dir.path()));
}

/// A merge reverted against its first parent names that parent by reference too.
#[test]
fn a_mainline_revert_names_the_parent_by_reference_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "-b", "side", "HEAD~1"]);
    common::write_file(dir.path(), "g", "side\n");
    git(dir.path(), &["add", "g"]);
    git(dir.path(), &["commit", "-q", "-m", "side"]);
    git(dir.path(), &["checkout", "-q", "-"]);
    git(dir.path(), &["merge", "-q", "--no-edit", "side"]);
    let (twin_dir, _twin) = common::twin(dir.path());

    revert(&repo, &head(dir.path()), Some(1), HookOptions::default()).unwrap();
    git(twin_dir.path(), &["revert", "--no-edit", "-m", "1", "HEAD"]);

    assert!(message(dir.path()).contains("reversing\nchanges made to "));
    assert_eq!(message(dir.path()), message(twin_dir.path()));
}

/// Several commits reverted at once: each revert's message by reference.
#[test]
fn reverting_several_commits_names_each_by_reference_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());
    let ids: Vec<String> = stdout(dir.path(), &["rev-list", "--reverse", "HEAD"])
        .lines()
        .map(str::to_string)
        .collect();

    revert_many(&repo, &ids[1..], HookOptions::default())
        .outcome
        .unwrap();
    git(twin_dir.path(), &["revert", "--no-edit", "HEAD"]);

    assert!(message(dir.path()).starts_with("# *** SAY WHY"));
    assert_eq!(message(dir.path()), message(twin_dir.path()));
}

/// Revert without committing leaves the message for the commit box in `MERGE_MSG`, as
/// `git revert -n` does.
#[test]
fn revert_without_committing_leaves_the_reference_message_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());
    let reverted = head(dir.path());

    apply_without_commit(&repo, SequenceKind::Revert, &[reverted], None, false).unwrap();
    git(twin_dir.path(), &["revert", "-n", "HEAD"]);

    let merge_msg = |dir: &Path| std::fs::read_to_string(dir.join(".git/MERGE_MSG")).unwrap();
    assert!(merge_msg(dir.path()).starts_with("# *** SAY WHY"));
    assert_eq!(merge_msg(dir.path()), merge_msg(twin_dir.path()));
}

/// A revert that stops at a conflict leaves the same message in `MERGE_MSG`.
#[test]
fn a_conflicted_revert_leaves_the_reference_message_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    common::write_file(dir.path(), "f", "three\n");
    git(dir.path(), &["commit", "-q", "-am", "three"]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let reverted = stdout(dir.path(), &["rev-parse", "HEAD~1"])
        .trim()
        .to_string();

    let outcome = revert(&repo, &reverted, None, HookOptions::default()).unwrap();
    let twin = test_support::git(twin_dir.path(), &["revert", "--no-edit", "HEAD~1"]);

    assert!(matches!(outcome, PickOutcome::Conflicted { .. }));
    assert!(!twin.status.success());
    let merge_msg = |dir: &Path| std::fs::read_to_string(dir.join(".git/MERGE_MSG")).unwrap();
    assert!(merge_msg(dir.path()).starts_with("# *** SAY WHY"));
    assert_eq!(merge_msg(dir.path()), merge_msg(twin_dir.path()));
}

/// Without the setting the message is git's usual one.
#[test]
fn without_the_setting_the_message_is_the_usual_one() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "revert.reference", "false"]);
    let reverted = head(dir.path());

    revert(&repo, &reverted, None, HookOptions::default()).unwrap();

    assert_eq!(
        message(dir.path()),
        format!("Revert \"two runs on\"\n\nThis reverts commit {reverted}.\n\n")
    );
}
