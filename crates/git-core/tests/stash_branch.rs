//! Branch from stash (#1300): `git stash branch <name> <stash>`. The branch starts at the
//! commit the stash was made on, the stash applies there with its staged changes, and it is
//! dropped. Compared with `git stash branch` run on a copy of the repository.

mod common;

use common::{commit_all, init_repo, twin, write_file};
use git_core::branch::BranchError;
use git_core::stash::{
    branch_from_stash, list_stashes, save_stash, StashApplyOutcome, StashError, StashOptions,
};

fn stage(repo: &git2::Repository, path: &str) {
    let mut index = repo.index().unwrap();
    index.add_path(std::path::Path::new(path)).unwrap();
    index.write().unwrap();
}

fn head_id(repo: &git2::Repository) -> git2::Oid {
    repo.head().unwrap().target().unwrap()
}

/// A repository whose one stash (made on `base`) holds an unstaged edit of `a.txt`, a staged
/// edit of `b.txt` and the untracked `u.txt`; HEAD has moved on to a commit adding `c.txt`.
/// Returns the base commit and the stash's id.
fn stashed_then_moved_on(
    dir: &std::path::Path,
    repo: &mut git2::Repository,
) -> (git2::Oid, String) {
    write_file(dir, "a.txt", "a\n");
    write_file(dir, "b.txt", "b\n");
    commit_all(repo, "base");
    let base = head_id(repo);
    write_file(dir, "a.txt", "a changed\n");
    write_file(dir, "b.txt", "b staged\n");
    stage(repo, "b.txt");
    write_file(dir, "u.txt", "untracked\n");
    save_stash(
        repo,
        &StashOptions {
            message: Some("wip".into()),
            ..StashOptions::default()
        },
    )
    .unwrap();
    write_file(dir, "c.txt", "c\n");
    commit_all(repo, "later");
    let stash = list_stashes(repo).unwrap()[0].commit_id.clone();
    (base, stash)
}

/// `git status --porcelain`, the branch HEAD names, HEAD's commit and the number of stashes.
fn state(dir: &std::path::Path) -> (String, String, String, usize) {
    let run = |args: &[&str]| {
        let output = test_support::git_command(dir).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    (
        run(&["status", "--porcelain", "--untracked-files=all"]),
        run(&["symbolic-ref", "--short", "HEAD"]),
        run(&["rev-parse", "HEAD"]),
        run(&["stash", "list"]).lines().count(),
    )
}

#[test]
fn the_branch_starts_where_the_stash_was_made_with_its_changes_staged_as_they_were() {
    let (dir, mut repo) = init_repo();
    let (base, stash) = stashed_then_moved_on(dir.path(), &mut repo);
    let (git_dir, _git_repo) = twin(dir.path());

    let outcome = branch_from_stash(&mut repo, 0, Some(&stash), "topic").unwrap();

    assert_eq!(outcome, StashApplyOutcome::Applied);
    assert_eq!(repo.head().unwrap().shorthand().ok(), Some("topic"));
    assert_eq!(head_id(&repo), base);
    let status = |path: &str| repo.status_file(std::path::Path::new(path)).unwrap();
    assert_eq!(status("a.txt"), git2::Status::WT_MODIFIED);
    assert_eq!(status("b.txt"), git2::Status::INDEX_MODIFIED);
    assert_eq!(status("u.txt"), git2::Status::WT_NEW);
    assert!(!dir.path().join("c.txt").exists());
    assert!(list_stashes(&mut repo).unwrap().is_empty());

    if test_support::require_tool("git") {
        let output = test_support::git_command(git_dir.path())
            .args(["stash", "branch", "topic", "stash@{0}"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(state(dir.path()), state(git_dir.path()));
    }
}

#[test]
fn an_older_stash_is_the_one_used_and_dropped() {
    let (dir, mut repo) = init_repo();
    let (base, older) = stashed_then_moved_on(dir.path(), &mut repo);
    write_file(dir.path(), "c.txt", "c newer\n");
    save_stash(&mut repo, &StashOptions::default()).unwrap();
    let newer = list_stashes(&mut repo).unwrap()[0].commit_id.clone();

    branch_from_stash(&mut repo, 1, Some(&older), "topic").unwrap();

    assert_eq!(head_id(&repo), base);
    let left: Vec<String> = list_stashes(&mut repo)
        .unwrap()
        .into_iter()
        .map(|entry| entry.commit_id)
        .collect();
    assert_eq!(left, [newer]);
}

#[test]
fn staged_changes_are_refused_and_nothing_changes() {
    let (dir, mut repo) = init_repo();
    let (_, stash) = stashed_then_moved_on(dir.path(), &mut repo);
    let before = head_id(&repo);
    write_file(dir.path(), "c.txt", "c staged\n");
    stage(&repo, "c.txt");

    let result = branch_from_stash(&mut repo, 0, Some(&stash), "topic");

    assert!(
        matches!(result, Err(BranchError::Stash(StashError::StagedChanges))),
        "{result:?}"
    );
    assert!(repo.find_branch("topic", git2::BranchType::Local).is_err());
    assert_eq!(head_id(&repo), before);
    assert_eq!(list_stashes(&mut repo).unwrap().len(), 1);
}

#[test]
fn local_changes_the_switch_would_overwrite_are_refused_and_nothing_changes() {
    let (dir, mut repo) = init_repo();
    let (_, stash) = stashed_then_moved_on(dir.path(), &mut repo);
    let before = head_id(&repo);
    // `c.txt` isn't in the stash's commit: the switch would delete it.
    write_file(dir.path(), "c.txt", "c edited\n");

    let result = branch_from_stash(&mut repo, 0, Some(&stash), "topic");

    assert!(
        matches!(result, Err(BranchError::LocalChanges(ref name)) if name == "topic"),
        "{result:?}"
    );
    assert!(repo.find_branch("topic", git2::BranchType::Local).is_err());
    assert_eq!(head_id(&repo), before);
    assert_eq!(list_stashes(&mut repo).unwrap().len(), 1);
}

/// git switches first and then fails to apply, leaving the new branch checked out; Browsitory
/// refuses before it creates anything.
#[test]
fn a_local_change_to_a_file_the_stash_changes_is_refused_and_nothing_changes() {
    let (dir, mut repo) = init_repo();
    let (_, stash) = stashed_then_moved_on(dir.path(), &mut repo);
    let before = head_id(&repo);
    write_file(dir.path(), "a.txt", "a edited here\n");

    let result = branch_from_stash(&mut repo, 0, Some(&stash), "topic");

    assert!(
        matches!(result, Err(BranchError::Stash(StashError::WouldOverwrite))),
        "{result:?}"
    );
    assert!(repo.find_branch("topic", git2::BranchType::Local).is_err());
    assert_eq!(head_id(&repo), before);
    assert_eq!(list_stashes(&mut repo).unwrap().len(), 1);
}

#[test]
fn an_untracked_file_where_the_stash_has_one_is_refused_and_nothing_changes() {
    let (dir, mut repo) = init_repo();
    let (_, stash) = stashed_then_moved_on(dir.path(), &mut repo);
    let before = head_id(&repo);
    write_file(dir.path(), "u.txt", "another untracked\n");

    let result = branch_from_stash(&mut repo, 0, Some(&stash), "topic");

    assert!(
        matches!(result, Err(BranchError::Stash(StashError::WouldOverwrite))),
        "{result:?}"
    );
    assert!(repo.find_branch("topic", git2::BranchType::Local).is_err());
    assert_eq!(head_id(&repo), before);
}

#[test]
fn an_existing_branch_name_is_refused_and_nothing_changes() {
    let (dir, mut repo) = init_repo();
    let (_, stash) = stashed_then_moved_on(dir.path(), &mut repo);
    let before = head_id(&repo);
    {
        let head = repo.find_commit(before).unwrap();
        repo.branch("topic", &head, false).unwrap();
    }

    assert!(branch_from_stash(&mut repo, 0, Some(&stash), "topic").is_err());

    assert_eq!(head_id(&repo), before);
    assert_ne!(repo.head().unwrap().shorthand().ok(), Some("topic"));
    assert_eq!(list_stashes(&mut repo).unwrap().len(), 1);
}

#[test]
fn a_stash_list_that_changed_is_refused() {
    let (dir, mut repo) = init_repo();
    stashed_then_moved_on(dir.path(), &mut repo);

    let result = branch_from_stash(&mut repo, 0, Some(&"0".repeat(40)), "topic");

    assert!(
        matches!(
            result,
            Err(BranchError::Stash(StashError::StashListChanged))
        ),
        "{result:?}"
    );
    assert!(repo.find_branch("topic", git2::BranchType::Local).is_err());
}
