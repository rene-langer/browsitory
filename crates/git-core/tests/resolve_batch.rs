//! Resolving several conflicted files at once (#1395): one side for every file, like
//! `git checkout --ours|--theirs -- <paths>` then `git add` (or `git rm` where that side deleted
//! the file), and marking several resolved, like `git add <paths>`. Compared with git on a twin.

mod common;

use std::path::Path;

use common::{git_ok, init_repo, twin, write_file};
use git_core::merge::{ConflictSide, MergeError};
use git_core::resolve_batch::{mark_resolved_paths, resolve_whole_files};

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn state(dir: &Path) -> (String, String) {
    (
        git_out(dir, &["ls-files", "-s"]),
        git_out(dir, &["status", "--porcelain", "-uall"]),
    )
}

fn read(dir: &Path, rel: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(rel)).ok()
}

/// `main` and `feature` both change `a.txt` and `b.txt`; `feature` deletes `c.txt`, which `main`
/// changes; `d.txt` merges cleanly. `main` is checked out with `feature` merged in, conflicted.
fn conflicted() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "base a\n");
    write_file(d, "b.txt", "base b\n");
    write_file(d, "c.txt", "base c\n");
    write_file(d, "d.txt", "base d\n");
    git_ok(d, &["add", "."]);
    git_ok(d, &["commit", "-q", "-m", "base"]);
    git_ok(d, &["branch", "-M", "main"]);
    git_ok(d, &["checkout", "-q", "-b", "feature"]);
    write_file(d, "a.txt", "feature a\n");
    write_file(d, "b.txt", "feature b\n");
    git_ok(d, &["rm", "-q", "c.txt"]);
    write_file(d, "d.txt", "feature d\n");
    git_ok(d, &["commit", "-q", "-am", "feature"]);
    git_ok(d, &["checkout", "-q", "main"]);
    write_file(d, "a.txt", "main a\n");
    write_file(d, "b.txt", "main b\n");
    write_file(d, "c.txt", "main c\n");
    git_ok(d, &["commit", "-q", "-am", "main"]);
    let output = test_support::git(d, &["merge", "-q", "feature"]);
    assert!(
        !output.status.success(),
        "the merge should conflict: {output:?}"
    );
    (dir, repo)
}

#[test]
fn taking_theirs_for_several_files_matches_git_checkout_theirs_and_add() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = conflicted();
    let (other, _) = twin(dir.path());

    let outcome = resolve_whole_files(
        &repo,
        &["a.txt".into(), "b.txt".into()],
        ConflictSide::Theirs,
    )
    .unwrap();
    git_ok(
        other.path(),
        &["checkout", "--theirs", "--", "a.txt", "b.txt"],
    );
    git_ok(other.path(), &["add", "--", "a.txt", "b.txt"]);

    assert!(outcome.left_out.is_empty(), "{:?}", outcome.left_out);
    assert_eq!(state(dir.path()), state(other.path()));
    assert_eq!(read(dir.path(), "a.txt").as_deref(), Some("feature a\n"));
    assert_eq!(read(dir.path(), "b.txt").as_deref(), Some("feature b\n"));
}

#[test]
fn keeping_ours_for_every_file_matches_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = conflicted();
    let (other, _) = twin(dir.path());

    resolve_whole_files(
        &repo,
        &["a.txt".into(), "b.txt".into(), "c.txt".into()],
        ConflictSide::Ours,
    )
    .unwrap();
    git_ok(
        other.path(),
        &["checkout", "--ours", "--", "a.txt", "b.txt", "c.txt"],
    );
    git_ok(other.path(), &["add", "--", "a.txt", "b.txt", "c.txt"]);

    assert_eq!(state(dir.path()), state(other.path()));
    assert_eq!(read(dir.path(), "c.txt").as_deref(), Some("main c\n"));
}

#[test]
fn taking_the_side_that_deleted_a_file_removes_it_as_git_rm_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = conflicted();
    let (other, _) = twin(dir.path());

    resolve_whole_files(
        &repo,
        &["a.txt".into(), "c.txt".into()],
        ConflictSide::Theirs,
    )
    .unwrap();
    git_ok(other.path(), &["checkout", "--theirs", "--", "a.txt"]);
    git_ok(other.path(), &["add", "--", "a.txt"]);
    git_ok(other.path(), &["rm", "-q", "--", "c.txt"]);

    assert_eq!(state(dir.path()), state(other.path()));
    assert!(!dir.path().join("c.txt").exists());
}

#[test]
fn a_path_without_a_conflict_changes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = conflicted();
    let before = state(dir.path());

    let error = resolve_whole_files(
        &repo,
        &["a.txt".into(), "d.txt".into()],
        ConflictSide::Theirs,
    )
    .unwrap_err();

    assert!(
        matches!(&error, MergeError::NoConflict(path) if path == "d.txt"),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), before);
    assert!(read(dir.path(), "a.txt").unwrap().contains("<<<<<<<"));
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_conflict_is_left_out_and_named_and_the_rest_resolved() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "base a\n");
    std::os::unix::fs::symlink("base", d.join("link")).unwrap();
    git_ok(d, &["add", "."]);
    git_ok(d, &["commit", "-q", "-m", "base"]);
    git_ok(d, &["branch", "-M", "main"]);
    git_ok(d, &["checkout", "-q", "-b", "feature"]);
    write_file(d, "a.txt", "feature a\n");
    std::fs::remove_file(d.join("link")).unwrap();
    std::os::unix::fs::symlink("feature", d.join("link")).unwrap();
    git_ok(d, &["commit", "-q", "-am", "feature"]);
    git_ok(d, &["checkout", "-q", "main"]);
    write_file(d, "a.txt", "main a\n");
    std::fs::remove_file(d.join("link")).unwrap();
    std::os::unix::fs::symlink("main", d.join("link")).unwrap();
    git_ok(d, &["commit", "-q", "-am", "main"]);
    assert!(!test_support::git(d, &["merge", "-q", "feature"])
        .status
        .success());

    let outcome = resolve_whole_files(
        &repo,
        &["a.txt".into(), "link".into()],
        ConflictSide::Theirs,
    )
    .unwrap();

    assert_eq!(outcome.left_out, ["link"]);
    assert_eq!(
        git_out(d, &["status", "--porcelain", "-uall"]),
        "M  a.txt\nUU link\n"
    );
}

#[test]
fn marking_several_resolved_matches_git_add() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = conflicted();
    write_file(dir.path(), "a.txt", "merged a\n");
    write_file(dir.path(), "b.txt", "merged b\n");
    let (other, _) = twin(dir.path());

    let remaining = mark_resolved_paths(&repo, &["a.txt".into(), "b.txt".into()], false).unwrap();
    git_ok(other.path(), &["add", "--", "a.txt", "b.txt"]);

    assert!(remaining.is_empty(), "{remaining:?}");
    assert_eq!(state(dir.path()), state(other.path()));
}

#[test]
fn files_still_holding_markers_are_named_and_left_conflicted() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = conflicted();
    write_file(dir.path(), "b.txt", "merged b\n");
    let (other, _) = twin(dir.path());

    let remaining = mark_resolved_paths(&repo, &["a.txt".into(), "b.txt".into()], false).unwrap();
    git_ok(other.path(), &["add", "--", "b.txt"]);

    assert_eq!(remaining, ["a.txt"]);
    assert_eq!(state(dir.path()), state(other.path()));
}

#[test]
fn forcing_stages_files_with_markers_too_as_git_add_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = conflicted();
    let (other, _) = twin(dir.path());

    let remaining = mark_resolved_paths(&repo, &["a.txt".into(), "b.txt".into()], true).unwrap();
    git_ok(other.path(), &["add", "--", "a.txt", "b.txt"]);

    assert!(remaining.is_empty(), "{remaining:?}");
    assert_eq!(state(dir.path()), state(other.path()));
}

#[test]
fn marking_a_path_without_a_conflict_changes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = conflicted();
    write_file(dir.path(), "a.txt", "merged a\n");
    let before = state(dir.path());

    let error = mark_resolved_paths(&repo, &["a.txt".into(), "d.txt".into()], false).unwrap_err();

    assert!(
        matches!(&error, MergeError::NoConflict(path) if path == "d.txt"),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), before);
}
