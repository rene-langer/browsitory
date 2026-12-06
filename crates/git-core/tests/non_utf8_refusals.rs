//! #1363: the undo snapshot and the status loops of discard, stash and stash-and-switch with
//! files whose names aren't valid UTF-8. A snapshot leaves such a file out where the command
//! can't touch it, and refuses, naming it, where the command could change it; the other loops
//! refuse instead of skipping it, so nothing is lost or left behind unseen. Linux only: macOS
//! refuses such names.
#![cfg(target_os = "linux")]

mod common;

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use common::{commit_all, init_repo, write_file};
use git2::Repository;
use git_core::stage::{discard_all_unstaged, discard_file};
use git_core::stash::{list_stashes, save_stash, StashOptions};
use git_core::undo::{capture, capture_keeping, restore, SnapshotScope};

fn raw(dir: &Path, relative: &[u8]) -> PathBuf {
    dir.join(OsStr::from_bytes(relative))
}

fn write_raw(dir: &Path, relative: &[u8], contents: &str) -> PathBuf {
    let path = raw(dir, relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, contents).unwrap();
    path
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// A committed `a.txt`, modified to "two".
fn repo_with_change() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "first");
    write_file(dir.path(), "a.txt", "two\n");
    (dir, repo)
}

fn undo_refusal(quoted: &str) -> String {
    format!(
        "'{quoted}' has a name that isn't valid UTF-8, so Browsitory can't save it for undo. \
         Rename it, or use git on the command line."
    )
}

fn stash_refusal(quoted: &str) -> String {
    format!(
        "Can't stash '{quoted}': its name isn't valid UTF-8. Nothing was stashed; rename it, or \
         use git stash on the command line."
    )
}

/// Discards `a.txt` with an undo snapshot around it, as the worker does, then undoes it.
fn discard_and_undo(repo: &Repository, workdir: &Path) {
    let whole = ["a.txt".to_string()];
    let before = capture_keeping(repo, &whole).unwrap();
    discard_file(repo, "a.txt").unwrap();
    assert_eq!(read(&workdir.join("a.txt")), "one\n");
    let after = capture_keeping(repo, &whole).unwrap();
    restore(repo, &after, &before, "undo").unwrap();
    assert_eq!(read(&workdir.join("a.txt")), "two\n");
}

#[test]
fn a_full_snapshot_leaves_such_an_untracked_file_out() {
    let (dir, repo) = repo_with_change();
    write_raw(dir.path(), b"caf\xe9.txt", "mine\n");

    assert!(capture(&repo, SnapshotScope::Full).is_ok());
}

#[test]
fn discarding_another_file_is_undone_while_such_a_file_is_there() {
    let (dir, repo) = repo_with_change();
    let latin1 = write_raw(dir.path(), b"caf\xe9.txt", "mine\n");

    discard_and_undo(&repo, dir.path());

    assert_eq!(read(&latin1), "mine\n");
}

#[test]
fn undo_works_beside_a_tracked_folder_whose_name_is_not_utf8() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    let tracked = write_raw(dir.path(), b"caf\xe9/x.txt", "committed\n");
    let mut index = repo.index().unwrap();
    index
        .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
        .unwrap();
    index.write().unwrap();
    commit_all(&repo, "first");
    write_file(dir.path(), "a.txt", "two\n");

    discard_and_undo(&repo, dir.path());

    assert_eq!(read(&tracked), "committed\n");
}

#[test]
fn an_uncapped_snapshot_refuses_such_a_file_by_name() {
    let (dir, repo) = repo_with_change();
    let latin1 = write_raw(dir.path(), b"caf\xe9.txt", "mine\n");

    let error = capture(&repo, SnapshotScope::FullUncapped).unwrap_err();

    assert_eq!(error.to_string(), undo_refusal(r"caf\351.txt"));
    assert_eq!(read(&latin1), "mine\n");
}

#[test]
fn a_snapshot_storing_a_folder_whole_refuses_such_a_file_in_it() {
    let (dir, repo) = repo_with_change();
    write_file(dir.path(), "d/plain.txt", "x\n");
    write_raw(dir.path(), b"d/caf\xe9.txt", "mine\n");

    let error = capture_keeping(&repo, &["d/".to_string()]).unwrap_err();

    assert_eq!(error.to_string(), undo_refusal(r"d/caf\351.txt"));
}

/// A tracked file replaced by a folder that holds such a file.
fn tracked_file_now_a_folder() -> (tempfile::TempDir, Repository, PathBuf) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "x", "tracked\n");
    commit_all(&repo, "first");
    std::fs::remove_file(dir.path().join("x")).unwrap();
    let inner = write_raw(dir.path(), b"x/caf\xe9", "only copy\n");
    (dir, repo, inner)
}

#[test]
fn discard_refuses_a_folder_holding_such_a_file() {
    let (_dir, repo, inner) = tracked_file_now_a_folder();

    let error = discard_file(&repo, "x").unwrap_err();

    assert_eq!(
        error.to_string(),
        r"Couldn't discard 'x': it is now a folder holding 'x/caf\351', which Undo can't bring back. Move it first."
    );
    assert_eq!(read(&inner), "only copy\n");
}

#[test]
fn discard_all_refuses_a_folder_holding_such_a_file() {
    let (_dir, repo, inner) = tracked_file_now_a_folder();

    let error = discard_all_unstaged(&repo, &["x".to_string()]).unwrap_err();

    assert_eq!(
        error.to_string(),
        r"Couldn't discard 1 file: x. 'x' is now a folder holding 'x/caf\351', which Undo can't bring back."
    );
    assert_eq!(read(&inner), "only copy\n");
}

fn stash_count(repo: &mut Repository) -> usize {
    list_stashes(repo).unwrap().len()
}

#[test]
fn stash_all_with_untracked_files_refuses_such_a_file() {
    let (dir, mut repo) = repo_with_change();
    let latin1 = write_raw(dir.path(), b"caf\xe9", "mine\n");
    let options = StashOptions {
        include_untracked: true,
        ..Default::default()
    };

    let error = save_stash(&mut repo, &options).unwrap_err();

    assert_eq!(error.to_string(), stash_refusal(r"caf\351"));
    assert_eq!(read(&latin1), "mine\n");
    assert_eq!(read(&dir.path().join("a.txt")), "two\n");
    assert_eq!(stash_count(&mut repo), 0);
}

#[test]
fn stash_all_without_untracked_files_leaves_such_an_untracked_file_alone() {
    let (dir, mut repo) = repo_with_change();
    let latin1 = write_raw(dir.path(), b"caf\xe9", "mine\n");
    let options = StashOptions {
        include_untracked: false,
        ..Default::default()
    };

    save_stash(&mut repo, &options).unwrap();

    assert_eq!(read(&latin1), "mine\n");
    assert_eq!(read(&dir.path().join("a.txt")), "one\n");
    assert_eq!(stash_count(&mut repo), 1);
}

#[test]
fn stash_all_refuses_a_tracked_change_to_such_a_file() {
    let (dir, mut repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    let latin1 = write_raw(dir.path(), b"caf\xe9", "committed\n");
    let mut index = repo.index().unwrap();
    index
        .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
        .unwrap();
    index.write().unwrap();
    commit_all(&repo, "first");
    write_file(dir.path(), "a.txt", "two\n");
    std::fs::write(&latin1, "changed\n").unwrap();

    let error = save_stash(&mut repo, &StashOptions::default()).unwrap_err();

    assert_eq!(error.to_string(), stash_refusal(r"caf\351"));
    assert_eq!(read(&latin1), "changed\n");
    assert_eq!(read(&dir.path().join("a.txt")), "two\n");
    assert_eq!(stash_count(&mut repo), 0);
}

#[test]
fn stashing_a_folder_refuses_such_a_file_in_it() {
    let (dir, mut repo) = repo_with_change();
    write_file(dir.path(), "d/plain", "x\n");
    let latin1 = write_raw(dir.path(), b"d/caf\xe9", "mine\n");
    let options = StashOptions {
        include_untracked: true,
        paths: vec!["d/".to_string()],
        ..Default::default()
    };

    let error = save_stash(&mut repo, &options).unwrap_err();

    assert_eq!(error.to_string(), stash_refusal(r"d/caf\351"));
    assert_eq!(read(&latin1), "mine\n");
    assert_eq!(read(&dir.path().join("d/plain")), "x\n");
    assert_eq!(stash_count(&mut repo), 0);
}

/// `caf\xe9` committed as "v1" on `other` and "v2" on the current branch, changed locally.
fn switch_over_such_a_file() -> (tempfile::TempDir, Repository, PathBuf) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    let latin1 = write_raw(dir.path(), b"caf\xe9", "v1\n");
    let add = |repo: &Repository| {
        let mut index = repo.index().unwrap();
        index
            .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
            .unwrap();
        index.write().unwrap();
    };
    add(&repo);
    commit_all(&repo, "first");
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("other", &head, false).unwrap();
    }
    std::fs::write(&latin1, "v2\n").unwrap();
    add(&repo);
    commit_all(&repo, "second");
    std::fs::write(&latin1, "local\n").unwrap();
    (dir, repo, latin1)
}

const IN_THE_WAY: &str = r"'caf\351' has a name that isn't valid UTF-8, and its local changes are in the way of this checkout; Browsitory can't stash them. Rename it, or use git on the command line.";

#[test]
fn switch_conflicts_refuse_such_a_file_in_the_way() {
    let (_dir, repo, _latin1) = switch_over_such_a_file();

    let error = git_core::branch::switch_conflicts(&repo, "other").unwrap_err();

    assert!(error.to_string().ends_with(IN_THE_WAY), "{error}");
}

#[test]
fn stash_and_switch_refuses_such_a_file_in_the_way() {
    let (_dir, mut repo, latin1) = switch_over_such_a_file();
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();

    let error = git_core::branch::stash_and_switch(&mut repo, "other", false).unwrap_err();

    // It stashes everything, untracked files too, before it switches.
    assert!(
        error.to_string().ends_with(&stash_refusal(r"caf\351")),
        "{error}"
    );
    assert_eq!(read(&latin1), "local\n");
    assert_eq!(repo.head().unwrap().shorthand().unwrap(), branch);
    assert_eq!(stash_count(&mut repo), 0);
}
