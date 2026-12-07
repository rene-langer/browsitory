//! #1357: `status.showUntrackedFiles` (porcelain config libgit2 never reads). `no` (or false)
//! lists no untracked files, as `git status` shows none; `normal` (or true, the default) lists
//! them as before, small untracked folders file by file (#845); `all` lists the files of
//! untracked folders, as `git status -uall`. Remove worktree still refuses a worktree holding
//! untracked files under `no`: nothing the user can't see is deleted.

mod common;

use std::path::{Path, PathBuf};

use common::{commit_all, init_repo, write_file};
use git2::Repository;
use git_core::change_stamp::{change_stamp, status_with_stamp};
use git_core::repo::head_info;
use git_core::status::{status, status_refreshing_index, StatusEntry, StatusKind};
use git_core::worktree::{create_worktree, remove_worktree, WorktreeError};

const KEY: &str = "status.showUntrackedFiles";

/// A committed `tracked.txt`, modified, and untracked `u1` and `d/u2`.
fn repo_with_untracked() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "tracked.txt", "one\n");
    commit_all(&repo, "first");
    write_file(dir.path(), "tracked.txt", "two\n");
    write_file(dir.path(), "u1", "x\n");
    write_file(dir.path(), "d/u2", "x\n");
    (dir, repo)
}

fn set(repo: &Repository, value: &str) {
    repo.config().unwrap().set_str(KEY, value).unwrap();
}

fn untracked(entries: &[StatusEntry]) -> Vec<String> {
    let mut paths: Vec<String> = entries
        .iter()
        .filter(|entry| !entry.staged && entry.kind == StatusKind::New)
        .map(|entry| entry.path.clone())
        .collect();
    paths.sort();
    paths
}

/// The `??` paths of `git status --porcelain <extra>`.
fn git_untracked(dir: &Path, extra: &[&str]) -> Vec<String> {
    let mut args = vec!["status", "--porcelain"];
    args.extend_from_slice(extra);
    let output = test_support::git(dir, &args);
    assert!(output.status.success(), "{output:?}");
    let mut paths: Vec<String> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("?? ").map(str::to_string))
        .collect();
    paths.sort();
    paths
}

#[test]
fn no_lists_no_untracked_files_as_git_status_shows_none() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with_untracked();
    set(&repo, "no");

    assert_eq!(git_untracked(dir.path(), &[]), Vec::<String>::new());
    let tracked = |entries: &[StatusEntry]| {
        entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(tracked(&status(&repo).unwrap()), ["tracked.txt"]);
    assert_eq!(
        tracked(&status_refreshing_index(&repo).unwrap()),
        ["tracked.txt"]
    );
    assert_eq!(
        tracked(&status_with_stamp(&repo).unwrap().status),
        ["tracked.txt"]
    );
}

#[test]
fn boolean_values_count_as_git_reads_them() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with_untracked();
    for value in ["false", "off", "0", "No", "true", "on", "1", "yes"] {
        set(&repo, value);
        let git_hides = git_untracked(dir.path(), &[]).is_empty();
        let hides = untracked(&status(&repo).unwrap()).is_empty();
        assert_eq!(hides, git_hides, "{KEY}={value}");
        assert_eq!(
            hides,
            ["false", "off", "0", "No"].contains(&value),
            "{value}"
        );
    }
}

#[test]
fn a_setting_written_without_a_value_is_true_so_normal() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with_untracked();
    let config = dir.path().join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("[status]\n\tshowUntrackedFiles\n");
    std::fs::write(&config, text).unwrap();

    assert_eq!(git_untracked(dir.path(), &[]), ["d/", "u1"]);
    assert_eq!(untracked(&status(&repo).unwrap()), ["d/u2", "u1"]);
}

#[test]
fn normal_and_the_default_list_small_untracked_folders_file_by_file() {
    let (_dir, repo) = repo_with_untracked();
    assert_eq!(untracked(&status(&repo).unwrap()), ["d/u2", "u1"]);
    set(&repo, "normal");
    assert_eq!(untracked(&status(&repo).unwrap()), ["d/u2", "u1"]);
}

#[test]
fn all_lists_the_files_git_status_uall_lists() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with_untracked();
    write_file(dir.path(), "d/deeper/u3", "x\n");
    set(&repo, "all");

    let git = git_untracked(dir.path(), &[]);
    assert_eq!(git, ["d/deeper/u3", "d/u2", "u1"]);
    assert_eq!(untracked(&status(&repo).unwrap()), git);
}

/// git refuses such a value; Browsitory lists untracked files rather than hide them.
#[test]
fn an_unknown_value_lists_untracked_files() {
    let (_dir, repo) = repo_with_untracked();
    set(&repo, "nonsense");
    assert_eq!(untracked(&status(&repo).unwrap()), ["d/u2", "u1"]);
}

#[test]
fn the_common_config_counts_in_a_linked_worktree() {
    let (dir, repo) = repo_with_untracked();
    let linked = linked_worktree(dir.path(), &repo);
    write_file(&linked, "u", "x\n");
    let linked_repo = Repository::open(&linked).unwrap();
    assert_eq!(untracked(&status(&linked_repo).unwrap()), ["u"]);

    // The common config, as `git config` in either worktree writes it.
    set(&repo, "no");
    let linked_repo = Repository::open(&linked).unwrap();
    assert_eq!(
        untracked(&status(&linked_repo).unwrap()),
        Vec::<String>::new()
    );
}

#[test]
fn under_no_a_new_untracked_file_leaves_the_stamp_as_it_was() {
    let (dir, repo) = repo_with_untracked();
    set(&repo, "no");
    let before = change_stamp(&repo).unwrap().work_tree;
    assert_eq!(status_with_stamp(&repo).unwrap().stamp.work_tree, before);

    write_file(dir.path(), "u9", "x\n");
    write_file(dir.path(), "u1", "longer\n");

    assert_eq!(change_stamp(&repo).unwrap().work_tree, before);
}

#[test]
fn the_head_info_says_when_untracked_files_are_hidden() {
    let (_dir, repo) = repo_with_untracked();
    assert!(!head_info(&repo).unwrap().untracked_files_hidden);
    set(&repo, "normal");
    assert!(!head_info(&repo).unwrap().untracked_files_hidden);
    set(&repo, "off");
    assert!(head_info(&repo).unwrap().untracked_files_hidden);
}

/// A new repository (its HEAD has no commit yet): a dotfiles repository just made with
/// `git init ~`.
#[test]
fn the_head_info_of_a_new_repository_says_so_too() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "u1", "x\n");
    assert!(!head_info(&repo).unwrap().untracked_files_hidden);
    set(&repo, "no");
    assert!(head_info(&repo).unwrap().untracked_files_hidden);
}

/// A linked worktree `wt` on a new branch, next to the main one.
fn linked_worktree(dir: &Path, repo: &Repository) -> PathBuf {
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("wtb", &head, false).unwrap();
    let linked = dir.join("wt");
    create_worktree(repo, "wt", &linked, "wtb", None).unwrap();
    linked.canonicalize().unwrap()
}

/// `git worktree remove` checks with `git status`, which follows the setting and so deletes
/// the untracked file; Browsitory checks for untracked files whatever the setting says.
#[test]
fn remove_worktree_refuses_untracked_files_hidden_by_no() {
    let (dir, repo) = repo_with_untracked();
    let linked = linked_worktree(dir.path(), &repo);
    write_file(&linked, "only-copy.txt", "x\n");
    set(&repo, "no");

    let result = remove_worktree(&repo, &linked);

    assert!(matches!(result, Err(WorktreeError::Dirty)), "{result:?}");
    assert!(linked.join("only-copy.txt").is_file());
}
