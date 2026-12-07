//! #1354: files whose names aren't valid UTF-8 are listed, named as git quotes them
//! (`caf\351.txt`) and marked `non_utf8_path`, instead of left out; Remove worktree counts them
//! as changes and refuses, as `git worktree remove` does. Linux only: macOS refuses such names.
#![cfg(target_os = "linux")]

mod common;

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use common::{commit_all, git_ok, init_repo, write_file};
use git2::Repository;
use git_core::change_stamp::{change_stamp, status_with_stamp};
use git_core::status::{
    status, status_refreshing_index, untracked_folder_files, StatusEntry, StatusKind,
};
use git_core::worktree::{create_worktree, remove_worktree, WorktreeError};

/// `caf\xe9.txt`: "café.txt" in Latin-1.
const LATIN1: &[u8] = b"caf\xe9.txt";

fn committed_repo() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "tracked.txt", "one\n");
    commit_all(&repo, "first");
    (dir, repo)
}

/// The file `relative` (raw bytes) under `dir`, with its parent folders.
fn write_raw(dir: &Path, relative: &[u8], contents: &str) -> PathBuf {
    let path = dir.join(OsStr::from_bytes(relative));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, contents).unwrap();
    path
}

/// `git status --porcelain <extra>` with git's default `core.quotePath`, one line per entry.
fn git_porcelain(dir: &Path, extra: &[&str]) -> Vec<String> {
    let mut args = vec!["-c", "core.quotePath=true", "status", "--porcelain"];
    args.extend_from_slice(extra);
    let output = test_support::git(dir, &args);
    assert!(output.status.success(), "{output:?}");
    let mut lines: Vec<String> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    lines.sort();
    lines
}

/// The entries marked as not UTF-8, as (path, staged, kind).
fn non_utf8(entries: &[StatusEntry]) -> Vec<(String, bool, StatusKind)> {
    entries
        .iter()
        .filter(|entry| entry.non_utf8_path)
        .map(|entry| (entry.path.clone(), entry.staged, entry.kind))
        .collect()
}

#[test]
fn an_untracked_file_whose_name_is_not_utf8_is_listed_as_git_quotes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    write_raw(dir.path(), LATIN1, "x\n");

    assert_eq!(git_porcelain(dir.path(), &[]), [r#"?? "caf\351.txt""#]);
    let expected = vec![(r"caf\351.txt".to_string(), false, StatusKind::New)];
    assert_eq!(non_utf8(&status(&repo).unwrap()), expected);
    assert_eq!(non_utf8(&status_refreshing_index(&repo).unwrap()), expected);
    assert_eq!(
        non_utf8(&status_with_stamp(&repo).unwrap().status),
        expected
    );
}

#[test]
fn such_a_file_in_a_small_untracked_folder_is_listed_with_its_neighbours() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    write_raw(dir.path(), b"d/caf\xe9.txt", "x\n");
    write_file(dir.path(), "d/plain.txt", "x\n");

    assert_eq!(
        git_porcelain(dir.path(), &["-uall"]),
        [r#"?? "d/caf\351.txt""#, "?? d/plain.txt"]
    );
    let entries = status(&repo).unwrap();
    assert_eq!(
        non_utf8(&entries),
        [(r"d/caf\351.txt".to_string(), false, StatusKind::New)]
    );
    let plain = entries.iter().find(|entry| entry.path == "d/plain.txt");
    assert!(
        plain.is_some_and(|entry| !entry.non_utf8_path),
        "{entries:?}"
    );
}

#[test]
fn such_a_file_in_a_folder_whose_name_is_not_utf8_is_listed() {
    let (dir, repo) = committed_repo();
    write_raw(dir.path(), b"d/sub\xff/file.txt", "x\n");

    assert_eq!(
        non_utf8(&status(&repo).unwrap()),
        [(r"d/sub\377/file.txt".to_string(), false, StatusKind::New)]
    );
}

#[test]
fn an_untracked_folder_whose_name_is_not_utf8_is_listed_as_one_entry() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    write_raw(dir.path(), b"caf\xe9/file.txt", "x\n");

    assert_eq!(git_porcelain(dir.path(), &[]), [r#"?? "caf\351/""#]);
    assert_eq!(
        non_utf8(&status(&repo).unwrap()),
        [(r"caf\351/".to_string(), false, StatusKind::New)]
    );
}

#[test]
fn the_files_of_an_untracked_folder_include_names_that_are_not_utf8() {
    let (dir, repo) = committed_repo();
    write_raw(dir.path(), b"d/caf\xe9.txt", "x\n");

    let files = untracked_folder_files(&repo, "d/").unwrap();

    assert_eq!(
        non_utf8(&files),
        [(r"d/caf\351.txt".to_string(), false, StatusKind::New)]
    );
}

#[test]
fn quotes_backslashes_quotes_and_control_characters_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    write_raw(dir.path(), b"a\\b\"c\td\x01\xe9", "x\n");

    assert_eq!(
        git_porcelain(dir.path(), &[]),
        [r#"?? "a\\b\"c\td\001\351""#]
    );
    assert_eq!(
        non_utf8(&status(&repo).unwrap()),
        [(r#"a\\b\"c\td\001\351"#.to_string(), false, StatusKind::New)]
    );
}

/// Unstaging a rename needs its old path too, so a rename from such a name is marked.
#[test]
fn a_staged_rename_from_such_a_name_is_marked() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    let file = write_raw(dir.path(), LATIN1, "same content\n");
    git_ok(dir.path(), &["add", "-A"]);
    git_ok(dir.path(), &["commit", "-qm", "latin1"]);
    std::fs::rename(&file, dir.path().join("cafe.txt")).unwrap();
    git_ok(dir.path(), &["add", "-A"]);

    assert_eq!(
        git_porcelain(dir.path(), &[]),
        [r#"R  "caf\351.txt" -> cafe.txt"#]
    );
    let entries = status(&repo).unwrap();
    let renamed: Vec<_> = entries
        .iter()
        .map(|entry| {
            (
                entry.path.as_str(),
                entry.old_path.as_deref(),
                entry.kind,
                entry.non_utf8_path,
            )
        })
        .collect();
    assert_eq!(
        renamed,
        [("cafe.txt", Some(r"caf\351.txt"), StatusKind::Renamed, true)]
    );
}

#[test]
fn a_staged_rename_between_utf8_names_is_not_marked() {
    let (dir, repo) = committed_repo();
    std::fs::rename(dir.path().join("tracked.txt"), dir.path().join("moved.txt")).unwrap();
    let mut index = repo.index().unwrap();
    index.remove_path(Path::new("tracked.txt")).unwrap();
    index.add_path(Path::new("moved.txt")).unwrap();
    index.write().unwrap();

    let entries = status(&repo).unwrap();

    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].kind, StatusKind::Renamed);
    assert_eq!(entries[0].old_path.as_deref(), Some("tracked.txt"));
    assert!(!entries[0].non_utf8_path, "{entries:?}");
}

#[test]
fn a_conflicted_file_with_such_a_name_is_marked() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    let file = write_raw(dir.path(), LATIN1, "base\n");
    git_ok(dir.path(), &["add", "-A"]);
    git_ok(dir.path(), &["commit", "-qm", "base"]);
    git_ok(dir.path(), &["checkout", "-qb", "side"]);
    std::fs::write(&file, "side\n").unwrap();
    git_ok(dir.path(), &["commit", "-qam", "side"]);
    git_ok(dir.path(), &["checkout", "-q", "-"]);
    std::fs::write(&file, "main\n").unwrap();
    git_ok(dir.path(), &["commit", "-qam", "main"]);
    let merge = test_support::git(dir.path(), &["merge", "side"]);
    assert!(!merge.status.success(), "{merge:?}");

    assert_eq!(git_porcelain(dir.path(), &[]), [r#"UU "caf\351.txt""#]);
    assert_eq!(
        non_utf8(&status(&repo).unwrap()),
        [(r"caf\351.txt".to_string(), false, StatusKind::Conflicted)]
    );
}

/// `git add -N` with such a name: an unstaged new file, as with any other name (#1173).
#[test]
fn an_intent_to_add_file_with_such_a_name_is_an_unstaged_new_file() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    write_raw(dir.path(), LATIN1, "x\n");
    git_ok(dir.path(), &["add", "-N", "."]);

    assert_eq!(git_porcelain(dir.path(), &[]), [r#" A "caf\351.txt""#]);
    let entries = status(&repo).unwrap();
    assert_eq!(
        non_utf8(&entries),
        [(r"caf\351.txt".to_string(), false, StatusKind::New)]
    );
    assert!(entries[0].intent_to_add, "{entries:?}");
}

#[test]
fn a_tracked_file_whose_name_is_not_utf8_is_listed_modified_and_staged() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    let file = write_raw(dir.path(), LATIN1, "one\n");
    git_ok(dir.path(), &["add", "-A"]);
    git_ok(dir.path(), &["commit", "-qm", "latin1"]);
    std::fs::write(&file, "two\n").unwrap();

    assert_eq!(git_porcelain(dir.path(), &[]), [r#" M "caf\351.txt""#]);
    assert_eq!(
        non_utf8(&status_refreshing_index(&repo).unwrap()),
        [(r"caf\351.txt".to_string(), false, StatusKind::Modified)]
    );

    git_ok(dir.path(), &["add", "-A"]);
    assert_eq!(git_porcelain(dir.path(), &[]), [r#"M  "caf\351.txt""#]);
    assert_eq!(
        non_utf8(&status_refreshing_index(&repo).unwrap()),
        [(r"caf\351.txt".to_string(), true, StatusKind::Modified)]
    );
}

#[test]
fn editing_such_an_untracked_file_changes_the_stamp() {
    let (dir, repo) = committed_repo();
    let file = write_raw(dir.path(), LATIN1, "x\n");
    let before = change_stamp(&repo).unwrap().work_tree;

    std::fs::write(&file, "longer\n").unwrap();

    assert_ne!(change_stamp(&repo).unwrap().work_tree, before);
}

#[test]
fn adding_such_a_file_to_a_small_untracked_folder_changes_the_stamp() {
    let (dir, repo) = committed_repo();
    write_file(dir.path(), "d/plain.txt", "x\n");
    let before = change_stamp(&repo).unwrap().work_tree;
    let with_scan = status_with_stamp(&repo).unwrap().stamp.work_tree;
    assert_eq!(with_scan, before);

    write_raw(dir.path(), b"d/caf\xe9.txt", "x\n");

    assert_ne!(change_stamp(&repo).unwrap().work_tree, before);
    assert_ne!(status_with_stamp(&repo).unwrap().stamp.work_tree, before);
}

/// A linked worktree `wt` on a new branch, next to the main one.
fn linked_worktree(dir: &Path, repo: &Repository) -> PathBuf {
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("wtb", &head, false).unwrap();
    let linked = dir.join("wt");
    create_worktree(repo, "wt", &linked, "wtb", None).unwrap();
    linked.canonicalize().unwrap()
}

#[test]
fn git_refuses_to_remove_a_worktree_holding_such_a_file() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed_repo();
    let linked = linked_worktree(dir.path(), &repo);
    let file = write_raw(&linked, LATIN1, "only copy\n");

    let output = test_support::git(dir.path(), &["worktree", "remove", "wt"]);

    assert!(!output.status.success(), "{output:?}");
    assert!(file.is_file());
}

#[test]
fn remove_worktree_refuses_while_it_holds_such_an_untracked_file() {
    let (dir, repo) = committed_repo();
    let linked = linked_worktree(dir.path(), &repo);
    let file = write_raw(&linked, LATIN1, "only copy\n");

    let result = remove_worktree(&repo, &linked);

    assert!(matches!(result, Err(WorktreeError::Dirty)), "{result:?}");
    assert!(file.is_file());
}

#[test]
fn remove_worktree_refuses_while_an_untracked_folder_holds_only_such_a_file() {
    let (dir, repo) = committed_repo();
    let linked = linked_worktree(dir.path(), &repo);
    let file = write_raw(&linked, b"d/caf\xe9.txt", "only copy\n");

    let result = remove_worktree(&repo, &linked);

    assert!(matches!(result, Err(WorktreeError::Dirty)), "{result:?}");
    assert!(file.is_file());
}
