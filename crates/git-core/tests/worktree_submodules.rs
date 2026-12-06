//! Removing a linked worktree that holds submodules (#1327). A linked worktree keeps its
//! submodules' repositories in its private git folder (`.git/worktrees/<name>/modules`), so
//! removing the worktree would delete them with their local branches and stashes; git refuses.

mod common;

use std::path::{Path, PathBuf};

use git_core::worktree::{remove_worktree, remove_worktree_named, WorktreeError};
use test_support::git;

const GIT_REFUSAL: &str = "working trees containing submodules cannot be moved or removed";

fn run(dir: &Path, args: &[&str]) {
    let mut full = vec![
        "-c",
        "user.name=Test User",
        "-c",
        "user.email=test@example.com",
        "-c",
        "protocol.file.allow=always",
    ];
    full.extend_from_slice(args);
    let output = git(dir, &full);
    assert!(output.status.success(), "{args:?}: {output:?}");
}

/// `parent/main` with a submodule `sub` (from `parent/sub`), and linked worktrees
/// `parent/<name>` for each of `worktrees`, none with its submodule initialized yet.
fn superproject(worktrees: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let parent = tempfile::TempDir::new().unwrap();
    let sub = parent.path().join("sub");
    let main = parent.path().join("main");
    std::fs::create_dir(&sub).unwrap();
    std::fs::create_dir(&main).unwrap();
    run(&sub, &["init", "-q"]);
    run(&sub, &["commit", "-q", "--allow-empty", "-m", "sub"]);
    run(&main, &["init", "-q"]);
    run(&main, &["commit", "-q", "--allow-empty", "-m", "main"]);
    run(&main, &["submodule", "add", "-q", "../sub", "sub"]);
    run(&main, &["commit", "-q", "-m", "add sub"]);
    for name in worktrees {
        run(&main, &["worktree", "add", "-q", &format!("../{name}")]);
    }
    (parent, main)
}

fn init_submodule_in(worktree: &Path) {
    run(worktree, &["submodule", "update", "-q", "--init"]);
}

fn modules_of(main: &Path, name: &str) -> PathBuf {
    main.join(".git")
        .join("worktrees")
        .join(name)
        .join("modules")
}

fn git_remove(main: &Path, args: &[&str]) -> std::process::Output {
    let mut full = vec!["worktree", "remove"];
    full.extend_from_slice(args);
    git(main, &full)
}

#[test]
fn a_worktree_with_an_initialized_submodule_is_kept_as_git_keeps_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, main) = superproject(&["w2", "twin"]);
    for name in ["w2", "twin"] {
        init_submodule_in(&parent.path().join(name));
    }
    let w2 = parent.path().join("w2");
    assert!(modules_of(&main, "w2").join("sub").is_dir());
    let repo = git2::Repository::open(&main).unwrap();

    let result = remove_worktree(&repo, &w2);

    match result {
        Err(WorktreeError::HasSubmodules { names }) => assert_eq!(names, vec!["sub".to_string()]),
        other => panic!("expected HasSubmodules, got {other:?}"),
    }
    assert!(w2.join("sub").join(".git").exists());
    assert!(modules_of(&main, "w2").join("sub").join("HEAD").is_file());
    assert!(main.join(".git").join("worktrees").join("w2").is_dir());

    // git refuses the same removal.
    let output = git_remove(&main, &["../twin"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(GIT_REFUSAL),
        "{output:?}"
    );
    assert!(modules_of(&main, "twin").join("sub").is_dir());
}

#[test]
fn removal_by_name_keeps_a_worktree_with_an_initialized_submodule() {
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, main) = superproject(&["w2"]);
    let w2 = parent.path().join("w2");
    init_submodule_in(&w2);
    let repo = git2::Repository::open(&main).unwrap();

    let result = remove_worktree_named(&repo, "w2", &w2);

    assert!(
        matches!(&result, Err(WorktreeError::HasSubmodules { names }) if names == &["sub"]),
        "{result:?}"
    );
    assert!(modules_of(&main, "w2").join("sub").join("HEAD").is_file());
}

/// `git submodule deinit` empties the submodule's folder but keeps its repository in
/// `modules`; git still refuses.
#[test]
fn a_worktree_whose_submodule_was_deinitialized_is_kept_as_git_keeps_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, main) = superproject(&["w2", "twin"]);
    for name in ["w2", "twin"] {
        let worktree = parent.path().join(name);
        init_submodule_in(&worktree);
        run(&worktree, &["submodule", "deinit", "-q", "sub"]);
    }
    let w2 = parent.path().join("w2");
    assert!(!w2.join("sub").join(".git").exists());
    let repo = git2::Repository::open(&main).unwrap();

    let result = remove_worktree(&repo, &w2);

    assert!(
        matches!(&result, Err(WorktreeError::HasSubmodules { names }) if names == &["sub"]),
        "{result:?}"
    );
    assert!(modules_of(&main, "w2").join("sub").join("HEAD").is_file());
    assert!(w2.is_dir());

    let output = git_remove(&main, &["../twin"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(GIT_REFUSAL),
        "{output:?}"
    );
}

/// A gitlink whose submodule was never initialized in the worktree holds no repository there:
/// the worktree is removed, as git removes it.
#[test]
fn a_worktree_with_an_uninitialized_submodule_is_removed_as_git_removes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, main) = superproject(&["w2", "twin"]);
    let w2 = parent.path().join("w2");
    let repo = git2::Repository::open(&main).unwrap();

    remove_worktree(&repo, &w2).unwrap();

    assert!(!w2.exists());
    assert!(!main.join(".git").join("worktrees").join("w2").exists());

    let output = git_remove(&main, &["../twin"]);
    assert!(output.status.success(), "{output:?}");
    assert!(!parent.path().join("twin").exists());
}

/// `git worktree remove` of a worktree whose folder is gone deletes its entry, submodule
/// repositories included. Browsitory keeps them: they may hold the only copy of local branches
/// and stashes.
#[test]
fn a_missing_worktree_whose_entry_holds_submodule_repositories_is_kept() {
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, main) = superproject(&["w2", "twin"]);
    for name in ["w2", "twin"] {
        let worktree = parent.path().join(name);
        init_submodule_in(&worktree);
        std::fs::remove_dir_all(&worktree).unwrap();
    }
    let w2 = parent.path().join("w2");
    let repo = git2::Repository::open(&main).unwrap();

    let result = remove_worktree_named(&repo, "w2", &w2);

    assert!(
        matches!(&result, Err(WorktreeError::HasSubmodules { names }) if names == &["sub"]),
        "{result:?}"
    );
    assert!(modules_of(&main, "w2").join("sub").join("HEAD").is_file());

    // git deletes them here.
    let output = git_remove(&main, &["../twin"]);
    assert!(output.status.success(), "{output:?}");
    assert!(!modules_of(&main, "twin").exists());
}

/// `--force` removes the submodules' repositories with the worktree; Browsitory has no forced
/// removal, so this pins what git does for the message's advice.
#[test]
fn git_removes_a_worktree_with_submodules_when_forced() {
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, main) = superproject(&["twin"]);
    init_submodule_in(&parent.path().join("twin"));

    let output = git_remove(&main, &["--force", "../twin"]);

    assert!(output.status.success(), "{output:?}");
    assert!(!parent.path().join("twin").exists());
    assert!(!main.join(".git").join("worktrees").join("twin").exists());
}

#[test]
fn the_message_names_the_submodules_and_what_removing_would_delete() {
    let error = WorktreeError::HasSubmodules {
        names: vec!["libs/a".to_string(), "b".to_string()],
    };
    assert_eq!(
        error.to_string(),
        "This worktree has submodules (libs/a, b) whose repositories are stored with it: \
         removing it would delete them, with any local branches, stashes and unpushed commits \
         in them. git refuses too. If you no longer need them, remove the worktree with \
         `git worktree remove --force`."
    );
}

/// A submodule cloned by hand keeps its repository in its own `.git` folder inside the work
/// tree, not in `modules`; git refuses for any gitlink whose folder holds a `.git`.
#[test]
fn a_worktree_with_a_submodule_repository_in_its_folder_is_kept_as_git_keeps_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, main) = superproject(&["w2", "twin"]);
    for name in ["w2", "twin"] {
        let worktree = parent.path().join(name);
        run(&worktree, &["clone", "-q", "../sub", "sub"]);
        assert!(worktree.join("sub").join(".git").is_dir());
    }
    let w2 = parent.path().join("w2");
    assert!(!modules_of(&main, "w2").exists());
    let repo = git2::Repository::open(&main).unwrap();

    let result = remove_worktree(&repo, &w2);

    assert!(
        matches!(&result, Err(WorktreeError::HasSubmodules { names }) if names == &["sub"]),
        "{result:?}"
    );
    assert!(w2.join("sub").join(".git").join("HEAD").is_file());

    let output = git_remove(&main, &["../twin"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(GIT_REFUSAL),
        "{output:?}"
    );
}

/// A `modules` folder that can't be read may hold repositories: the entry is kept, not pruned.
#[cfg(unix)]
#[test]
fn an_unreadable_modules_folder_keeps_the_worktree_entry() {
    use std::os::unix::fs::PermissionsExt;
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, main) = superproject(&["w2"]);
    let w2 = parent.path().join("w2");
    init_submodule_in(&w2);
    std::fs::remove_dir_all(&w2).unwrap();
    let modules = modules_of(&main, "w2");
    std::fs::set_permissions(&modules, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&modules).is_ok() {
        // Running as root: permissions don't stop the read.
        std::fs::set_permissions(&modules, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let repo = git2::Repository::open(&main).unwrap();

    let result = remove_worktree_named(&repo, "w2", &w2);

    std::fs::set_permissions(&modules, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(result, Err(WorktreeError::Git)), "{result:?}");
    let entry = main.join(".git").join("worktrees").join("w2");
    assert!(entry.join("gitdir").is_file());
    assert!(modules.join("sub").join("HEAD").is_file());
}
