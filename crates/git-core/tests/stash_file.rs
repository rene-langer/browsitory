//! #1396: one file or hunk of a stash applied to the working tree, or a file restored from it, as
//! `git diff stash@{0}^1 stash@{0} -- <path> | git apply` and `git restore --source=stash@{0}`
//! do.
mod common;

use common::{commit_all, git_ok, init_repo, read, twin, write_file};
use git2::Repository;
use git_core::diff::{commit_diff, DiffOptions};
use git_core::patch::{apply_commit_change, ApplyTarget, CommitHunk};
use git_core::stage::{restore_stash_file, StageError};
use std::path::Path;
use tempfile::TempDir;

fn lines(range: std::ops::Range<u32>) -> String {
    range.map(|i| format!("line {i}\n")).collect()
}

/// `f.txt` (30 lines) committed; then stashed with `git stash push -u`: f.txt with line 5 and
/// line 25 changed (two hunks), and the untracked `u.txt`. The work tree is clean again. `None`
/// without the git CLI.
fn stashed() -> Option<(TempDir, Repository, String)> {
    if !test_support::require_tool("git") {
        return None;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", &lines(0..30));
    commit_all(&repo, "base");
    let changed = lines(0..30)
        .replace("line 5\n", "line five\n")
        .replace("line 25\n", "line twenty-five\n");
    write_file(dir.path(), "f.txt", &changed);
    write_file(dir.path(), "u.txt", "untracked\n");
    git_ok(dir.path(), &["stash", "push", "-q", "-u", "-m", "work"]);
    let id = stash_id(dir.path());
    Some((dir, repo, id))
}

fn stash_id(dir: &Path) -> String {
    let output = test_support::git(dir, &["rev-parse", "stash@{0}"]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `git status --porcelain` with untracked files listed one by one.
fn status(dir: &Path) -> String {
    git_out(dir, &["status", "--porcelain", "-uall"])
}

/// `git diff <stash>^1 <stash> -- <path> | git apply [--index]` in `dir`.
fn git_apply_stash_file(dir: &Path, path: &str, index: bool) {
    // A copied work tree's file times differ from the index's: refresh, as `git status` would.
    let _ = test_support::git(dir, &["update-index", "-q", "--refresh"]);
    let patch = git_out(dir, &["diff", "stash@{0}^1", "stash@{0}", "--", path]);
    let file = dir.join(".git").join("stash-file.patch");
    std::fs::write(&file, patch).unwrap();
    let file = file.to_str().unwrap();
    if index {
        git_ok(dir, &["apply", "--index", file]);
    } else {
        git_ok(dir, &["apply", file]);
    }
    std::fs::remove_file(file).unwrap();
}

fn hunk(repo: &Repository, id: &str, path: &str, index: usize) -> CommitHunk {
    let opts = DiffOptions {
        ignore_whitespace: false,
        context_lines: 3,
        algorithm: git_core::diff::DiffAlgorithm::Default,
        max_file_bytes: None,
    };
    let hunks = commit_diff(repo, id, path, &opts).unwrap();
    CommitHunk {
        old_start: hunks[index].old_start,
        new_start: hunks[index].new_start,
        options: common::hunk_ctx(3),
    }
}

/// A local edit to line 15 of f.txt, away from both stashed hunks.
fn edit_line_15(dir: &Path) {
    let edited = read(dir, "f.txt").replace("line 15\n", "line fifteen\n");
    write_file(dir, "f.txt", &edited);
}

#[test]
fn applying_a_stashed_file_merges_it_into_local_edits_as_git_apply_does() {
    let Some((dir, repo, id)) = stashed() else {
        return;
    };
    edit_line_15(dir.path());
    let (git_dir, _) = twin(dir.path());
    apply_commit_change(
        &repo,
        &id,
        "f.txt",
        None,
        None,
        false,
        ApplyTarget::WorkTree,
    )
    .unwrap();
    git_apply_stash_file(git_dir.path(), "f.txt", false);
    assert_eq!(read(dir.path(), "f.txt"), read(git_dir.path(), "f.txt"));
    assert_eq!(status(dir.path()), status(git_dir.path()));
    assert_eq!(stash_id(dir.path()), id, "the stash stays");
}

#[test]
fn applying_a_stashed_file_and_staging_it_matches_git_apply_index() {
    let Some((dir, repo, id)) = stashed() else {
        return;
    };
    let (git_dir, _) = twin(dir.path());
    apply_commit_change(
        &repo,
        &id,
        "f.txt",
        None,
        None,
        false,
        ApplyTarget::WorkTreeAndIndex,
    )
    .unwrap();
    git_apply_stash_file(git_dir.path(), "f.txt", true);
    assert_eq!(read(dir.path(), "f.txt"), read(git_dir.path(), "f.txt"));
    assert_eq!(status(dir.path()), status(git_dir.path()));
    assert_eq!(status(dir.path()), "M  f.txt\n");
}

#[test]
fn applying_one_stashed_hunk_changes_only_its_lines() {
    let Some((dir, repo, id)) = stashed() else {
        return;
    };
    edit_line_15(dir.path());
    let second = hunk(&repo, &id, "f.txt", 1);
    apply_commit_change(
        &repo,
        &id,
        "f.txt",
        None,
        Some(second),
        false,
        ApplyTarget::WorkTree,
    )
    .unwrap();
    let expected = lines(0..30)
        .replace("line 15\n", "line fifteen\n")
        .replace("line 25\n", "line twenty-five\n");
    assert_eq!(read(dir.path(), "f.txt"), expected);
    assert_eq!(stash_id(dir.path()), id);
}

#[test]
fn restoring_a_stashed_file_replaces_the_work_tree_file_as_git_restore_does() {
    let Some((dir, repo, id)) = stashed() else {
        return;
    };
    edit_line_15(dir.path());
    git_ok(dir.path(), &["add", "f.txt"]);
    write_file(dir.path(), "f.txt", "unstaged\n");
    let (git_dir, _) = twin(dir.path());
    restore_stash_file(&repo, &id, "f.txt", false).unwrap();
    git_ok(
        git_dir.path(),
        &["restore", "--source=stash@{0}", "--", "f.txt"],
    );
    assert_eq!(read(dir.path(), "f.txt"), read(git_dir.path(), "f.txt"));
    assert_eq!(
        read(dir.path(), "f.txt"),
        git_out(dir.path(), &["show", "stash@{0}:f.txt"])
    );
    // The index keeps the staged edit, as with git.
    assert_eq!(status(dir.path()), status(git_dir.path()));
    assert_eq!(
        git_out(dir.path(), &["diff", "--cached", "--name-only"]),
        "f.txt\n"
    );
    assert_eq!(stash_id(dir.path()), id);
}

#[test]
fn restoring_a_stashed_untracked_file_creates_it_as_git_restore_does() {
    let Some((dir, repo, id)) = stashed() else {
        return;
    };
    let (git_dir, _) = twin(dir.path());
    restore_stash_file(&repo, &id, "u.txt", true).unwrap();
    git_ok(
        git_dir.path(),
        &["restore", "--source=stash@{0}^3", "--", "u.txt"],
    );
    assert_eq!(read(dir.path(), "u.txt"), "untracked\n");
    assert_eq!(read(dir.path(), "u.txt"), read(git_dir.path(), "u.txt"));
    assert_eq!(status(dir.path()), status(git_dir.path()));
    assert_eq!(status(dir.path()), "?? u.txt\n");
    assert_eq!(stash_id(dir.path()), id);
}

#[test]
fn restoring_a_stashed_untracked_file_never_replaces_a_file_in_the_way() {
    let Some((dir, repo, id)) = stashed() else {
        return;
    };
    write_file(dir.path(), "u.txt", "mine\n");
    let err = restore_stash_file(&repo, &id, "u.txt", true).unwrap_err();
    assert!(
        matches!(err, StageError::RestoreBlockedByExisting(ref path) if path == "u.txt"),
        "{err:?}"
    );
    assert_eq!(read(dir.path(), "u.txt"), "mine\n");
}

#[test]
fn restoring_an_untracked_file_the_stash_does_not_hold_is_refused() {
    let Some((dir, repo, id)) = stashed() else {
        return;
    };
    let err = restore_stash_file(&repo, &id, "f.txt", true).unwrap_err();
    assert!(
        matches!(err, StageError::NotAFileInCommit(ref path) if path == "f.txt"),
        "{err:?}"
    );
    assert_eq!(read(dir.path(), "f.txt"), lines(0..30));
}

#[test]
fn a_stash_without_untracked_files_has_none_to_restore() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "one\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "f.txt", "two\n");
    git_ok(dir.path(), &["stash", "push", "-q"]);
    let id = stash_id(dir.path());
    let err = restore_stash_file(&repo, &id, "f.txt", true).unwrap_err();
    assert!(
        matches!(err, StageError::NotAFileInCommit(ref path) if path == "f.txt"),
        "{err:?}"
    );
    restore_stash_file(&repo, &id, "f.txt", false).unwrap();
    assert_eq!(read(dir.path(), "f.txt"), "two\n");
}
