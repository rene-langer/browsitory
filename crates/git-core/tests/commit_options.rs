// Commit with nothing staged (#1349): `git commit` refuses an unchanged tree, `--allow-empty`
// commits HEAD's tree, `-a` stages every change to a tracked file first.
mod common;

use std::path::Path;

use common::{commit_all, git_ok, head_id, init_repo, twin, write_file};
use git2::Repository;
use git_core::commit::{commit, commit_with_options, CommitError, CommitOptions, NothingToCommit};
use git_core::hooks::HookOptions;
use tempfile::TempDir;

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn allow_empty() -> CommitOptions {
    CommitOptions {
        allow_empty: true,
        all: false,
    }
}

fn all() -> CommitOptions {
    CommitOptions {
        allow_empty: false,
        all: true,
    }
}

/// `a.txt` and `b.txt` committed as "base".
fn base_repo() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "base");
    (dir, repo)
}

fn head_tree(repo: &Repository) -> String {
    repo.head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .tree_id()
        .to_string()
}

fn git_head_tree(dir: &Path) -> String {
    let output = test_support::git(dir, &["rev-parse", "HEAD^{tree}"]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// The index's tree, as `git write-tree` writes it.
fn index_tree(repo: &Repository) -> String {
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    index.write_tree().unwrap().to_string()
}

fn status_of(repo: &Repository, path: &str) -> git2::Status {
    repo.status_file(Path::new(path)).unwrap()
}

#[test]
fn an_unchanged_tree_is_refused_on_a_clean_working_tree_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = base_repo();
    let before = head_id(&repo);
    let (git_dir, _git_repo) = twin(dir.path());

    let error = commit(&mut repo, "nothing", HookOptions::default()).unwrap_err();

    assert!(
        matches!(error, CommitError::NothingToCommit(NothingToCommit::Clean)),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "Nothing to commit, working tree clean.");
    assert_eq!(head_id(&repo), before);
    let output = test_support::git(git_dir.path(), &["commit", "-m", "nothing"]);
    assert!(!output.status.success(), "git committed: {output:?}");
}

#[test]
fn an_unchanged_tree_with_unstaged_changes_says_nothing_was_added() {
    let (dir, mut repo) = base_repo();
    write_file(dir.path(), "a.txt", "changed\n");
    let before = head_id(&repo);

    let error = commit(&mut repo, "nothing", HookOptions::default()).unwrap_err();

    assert!(
        matches!(
            error,
            CommitError::NothingToCommit(NothingToCommit::Unstaged)
        ),
        "{error:?}"
    );
    assert_eq!(head_id(&repo), before);
}

#[test]
fn an_unchanged_tree_with_only_untracked_files_says_so() {
    let (dir, mut repo) = base_repo();
    write_file(dir.path(), "new.txt", "new\n");

    let error = commit(&mut repo, "nothing", HookOptions::default()).unwrap_err();

    assert!(
        matches!(
            error,
            CommitError::NothingToCommit(NothingToCommit::UntrackedOnly)
        ),
        "{error:?}"
    );
}

#[test]
fn an_unborn_branch_with_nothing_staged_is_refused() {
    let (_dir, mut repo) = init_repo();

    let error = commit(&mut repo, "nothing", HookOptions::default()).unwrap_err();

    assert!(
        matches!(error, CommitError::NothingToCommit(NothingToCommit::Clean)),
        "{error:?}"
    );
    assert!(repo.head().is_err(), "a commit was made");
}

#[cfg(unix)]
#[test]
fn the_refusal_comes_after_pre_commit_and_before_the_message_hooks_as_in_git() {
    let (_dir, mut repo) = base_repo();
    common::log_hooks(
        &repo,
        &[
            "pre-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
        ],
    );

    let error = commit(&mut repo, "nothing", HookOptions::default()).unwrap_err();

    assert!(
        matches!(error, CommitError::NothingToCommit(_)),
        "{error:?}"
    );
    assert_eq!(common::read_log(&repo), "pre-commit \n");
}

#[cfg(unix)]
#[test]
fn a_pre_commit_hook_that_stages_a_change_lets_the_commit_go_ahead() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = base_repo();
    write_file(dir.path(), "a.txt", "from the hook\n");
    common::install_hook(&repo.path().join("hooks"), "pre-commit", "git add a.txt");
    let before = head_id(&repo);

    commit(&mut repo, "staged by the hook", HookOptions::default()).unwrap();

    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.parent_id(0).unwrap(), before);
    let blob = head.tree().unwrap().get_path(Path::new("a.txt")).unwrap();
    assert_eq!(
        repo.find_blob(blob.id()).unwrap().content(),
        b"from the hook\n"
    );
}

#[test]
fn allow_empty_commits_heads_tree_on_head_as_git_commit_allow_empty_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = base_repo();
    let before = head_id(&repo);
    let (git_dir, _git_repo) = twin(dir.path());

    let id = commit_with_options(&mut repo, "mark", allow_empty(), HookOptions::default()).unwrap();

    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.id().to_string(), id);
    assert_eq!(head.parent_ids().collect::<Vec<_>>(), vec![before]);
    assert_eq!(head.message().unwrap(), "mark\n");
    git_ok(git_dir.path(), &["commit", "--allow-empty", "-m", "mark"]);
    assert_eq!(head_tree(&repo), git_head_tree(git_dir.path()));
    assert_eq!(
        head_tree(&repo),
        repo.find_commit(before).unwrap().tree_id().to_string()
    );
}

#[test]
fn allow_empty_leaves_unstaged_changes_unstaged() {
    let (dir, mut repo) = base_repo();
    let base_tree = head_tree(&repo);
    write_file(dir.path(), "a.txt", "changed\n");

    commit_with_options(&mut repo, "mark", allow_empty(), HookOptions::default()).unwrap();

    assert_eq!(head_tree(&repo), base_tree);
    assert_eq!(status_of(&repo, "a.txt"), git2::Status::WT_MODIFIED);
}

#[test]
fn allow_empty_on_an_unborn_branch_makes_a_root_commit_with_the_empty_tree() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = init_repo();
    let (git_dir, _git_repo) = twin(dir.path());

    commit_with_options(&mut repo, "start", allow_empty(), HookOptions::default()).unwrap();

    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.parent_count(), 0);
    assert_eq!(head.tree_id().to_string(), EMPTY_TREE);
    git_ok(git_dir.path(), &["commit", "--allow-empty", "-m", "start"]);
    assert_eq!(git_head_tree(git_dir.path()), EMPTY_TREE);
}

#[cfg(unix)]
#[test]
fn allow_empty_runs_the_commit_hooks_as_git_commit_does() {
    let (_dir, mut repo) = base_repo();
    common::log_hooks(
        &repo,
        &[
            "pre-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
        ],
    );

    commit_with_options(&mut repo, "mark", allow_empty(), HookOptions::default()).unwrap();

    assert_eq!(
        common::read_log(&repo),
        "pre-commit \nprepare-commit-msg <msg> message\ncommit-msg <msg>\npost-commit \n"
    );
}

#[test]
fn all_stages_modifications_and_deletions_but_not_untracked_files_as_git_commit_a() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = base_repo();
    write_file(dir.path(), "a.txt", "changed\n");
    std::fs::remove_file(dir.path().join("b.txt")).unwrap();
    write_file(dir.path(), "new.txt", "new\n");
    let (git_dir, _git_repo) = twin(dir.path());

    commit_with_options(&mut repo, "all", all(), HookOptions::default()).unwrap();

    let tree = repo.head().unwrap().peel_to_tree().unwrap();
    assert!(tree.get_path(Path::new("b.txt")).is_err());
    assert!(tree.get_path(Path::new("new.txt")).is_err());
    assert_eq!(status_of(&repo, "new.txt"), git2::Status::WT_NEW);
    assert_eq!(status_of(&repo, "a.txt"), git2::Status::CURRENT);
    assert_eq!(index_tree(&repo), head_tree(&repo));
    git_ok(git_dir.path(), &["commit", "-a", "-m", "all"]);
    assert_eq!(head_tree(&repo), git_head_tree(git_dir.path()));
}

#[test]
fn all_takes_the_work_tree_version_of_a_partly_staged_file() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = base_repo();
    write_file(dir.path(), "a.txt", "staged\n");
    git_ok(dir.path(), &["add", "a.txt"]);
    write_file(dir.path(), "a.txt", "staged\nand more\n");
    let (git_dir, _git_repo) = twin(dir.path());

    commit_with_options(&mut repo, "all", all(), HookOptions::default()).unwrap();

    git_ok(git_dir.path(), &["commit", "-a", "-m", "all"]);
    assert_eq!(head_tree(&repo), git_head_tree(git_dir.path()));
    assert_eq!(status_of(&repo, "a.txt"), git2::Status::CURRENT);
}

#[test]
fn all_with_only_untracked_files_is_refused_and_stages_nothing() {
    let (dir, mut repo) = base_repo();
    write_file(dir.path(), "new.txt", "new\n");
    let before = head_id(&repo);

    let error = commit_with_options(&mut repo, "all", all(), HookOptions::default()).unwrap_err();

    assert!(
        matches!(
            error,
            CommitError::NothingToCommit(NothingToCommit::UntrackedOnly)
        ),
        "{error:?}"
    );
    assert_eq!(head_id(&repo), before);
    assert_eq!(status_of(&repo, "new.txt"), git2::Status::WT_NEW);
}

#[cfg(unix)]
#[test]
fn all_puts_the_index_back_when_a_hook_fails_as_git_commit_a_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = base_repo();
    write_file(dir.path(), "a.txt", "changed\n");
    std::fs::remove_file(dir.path().join("b.txt")).unwrap();
    common::install_hook(&repo.path().join("hooks"), "pre-commit", "exit 1");
    let before = head_id(&repo);
    let base_tree = head_tree(&repo);
    let (git_dir, git_repo) = twin(dir.path());

    let error = commit_with_options(&mut repo, "all", all(), HookOptions::default()).unwrap_err();

    assert!(
        matches!(&error, CommitError::HookFailed { hook, .. } if hook == "pre-commit"),
        "{error:?}"
    );
    assert_eq!(head_id(&repo), before);
    assert_eq!(index_tree(&repo), base_tree);
    assert_eq!(status_of(&repo, "a.txt"), git2::Status::WT_MODIFIED);
    assert_eq!(status_of(&repo, "b.txt"), git2::Status::WT_DELETED);
    let output = test_support::git(git_dir.path(), &["commit", "-a", "-m", "all"]);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(index_tree(&git_repo), base_tree);
}

#[test]
fn all_with_allow_empty_and_nothing_to_stage_commits_heads_tree() {
    let (_dir, mut repo) = base_repo();
    let base_tree = head_tree(&repo);
    let before = head_id(&repo);

    commit_with_options(
        &mut repo,
        "mark",
        CommitOptions {
            allow_empty: true,
            all: true,
        },
        HookOptions::default(),
    )
    .unwrap();

    assert_ne!(head_id(&repo), before);
    assert_eq!(head_tree(&repo), base_tree);
}

#[test]
fn all_works_before_the_repository_has_an_index_file() {
    let (dir, mut repo) = init_repo();
    assert!(!dir.path().join(".git/index").exists());

    commit_with_options(
        &mut repo,
        "start",
        CommitOptions {
            allow_empty: true,
            all: true,
        },
        HookOptions::default(),
    )
    .unwrap();

    assert_eq!(head_tree(&repo), EMPTY_TREE);
}

#[test]
fn concluding_a_merge_whose_tree_is_heads_still_commits_without_allow_empty() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _repo) = base_repo();
    git_ok(dir.path(), &["checkout", "-q", "-b", "side"]);
    write_file(dir.path(), "a.txt", "side\n");
    git_ok(dir.path(), &["commit", "-q", "-am", "side"]);
    git_ok(dir.path(), &["checkout", "-q", "-"]);
    git_ok(dir.path(), &["merge", "--no-commit", "-s", "ours", "side"]);
    let mut repo = Repository::open(dir.path()).unwrap();
    let base_tree = head_tree(&repo);

    commit(&mut repo, "Merge side", HookOptions::default()).unwrap();

    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.parent_count(), 2);
    assert_eq!(head.tree_id().to_string(), base_tree);
}

#[test]
fn concluding_a_cherry_pick_resolved_to_heads_tree_still_commits_without_allow_empty() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _repo) = base_repo();
    git_ok(dir.path(), &["checkout", "-q", "-b", "side"]);
    write_file(dir.path(), "a.txt", "side\n");
    git_ok(dir.path(), &["commit", "-q", "-am", "side"]);
    git_ok(dir.path(), &["checkout", "-q", "-"]);
    write_file(dir.path(), "a.txt", "main\n");
    git_ok(dir.path(), &["commit", "-q", "-am", "main"]);
    let output = test_support::git(dir.path(), &["cherry-pick", "side"]);
    assert!(
        !output.status.success(),
        "the pick should conflict: {output:?}"
    );
    git_ok(dir.path(), &["checkout", "--ours", "a.txt"]);
    git_ok(dir.path(), &["add", "a.txt"]);
    let mut repo = Repository::open(dir.path()).unwrap();
    let before = head_id(&repo);
    let base_tree = head_tree(&repo);

    commit(&mut repo, "side", HookOptions::default()).unwrap();

    assert_ne!(head_id(&repo), before);
    assert_eq!(head_tree(&repo), base_tree);
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
}
