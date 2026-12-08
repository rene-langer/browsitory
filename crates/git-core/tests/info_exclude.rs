//! Ignoring on this computer only (#1394): patterns appended to `$GIT_COMMON_DIR/info/exclude`,
//! the file `git rev-parse --git-path info/exclude` names, never to `.gitignore`.

mod common;

use std::path::{Path, PathBuf};

use common::{commit_all, git_ok, init_repo, write_file};
use git_core::stage::{exclude_paths, StageError};

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The exclude file git reads for the work tree at `dir`.
fn git_exclude_path(dir: &Path) -> PathBuf {
    let path = git_out(
        dir,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "info/exclude",
        ],
    );
    PathBuf::from(path.trim_end())
}

#[test]
fn appends_each_new_pattern_once_after_the_existing_lines() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let exclude = git_exclude_path(dir.path());
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    std::fs::write(&exclude, "# local\n*.tmp").unwrap();
    write_file(dir.path(), "scratch.txt", "s\n");
    write_file(dir.path(), "keep.txt", "k\n");

    exclude_paths(
        &repo,
        &["/scratch.txt".into(), "*.tmp".into(), "/scratch.txt".into()],
    )
    .unwrap();

    assert_eq!(
        std::fs::read_to_string(&exclude).unwrap(),
        "# local\n*.tmp\n/scratch.txt\n"
    );
    assert!(!dir.path().join(".gitignore").exists());
    assert_eq!(
        git_out(dir.path(), &["status", "--porcelain", "-uall"]),
        "?? keep.txt\n"
    );
    let entries = git_core::status::status(&repo).unwrap();
    let paths: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(paths, ["keep.txt"]);
}

#[test]
fn creates_the_info_folder_and_file_when_missing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let info = repo.path().join("info");
    let _ = std::fs::remove_dir_all(&info);
    write_file(dir.path(), "notes.md", "n\n");

    exclude_paths(&repo, &["/notes.md".into()]).unwrap();

    assert_eq!(
        std::fs::read_to_string(info.join("exclude")).unwrap(),
        "/notes.md\n"
    );
    assert_eq!(git_out(dir.path(), &["status", "--porcelain", "-uall"]), "");
}

#[test]
fn a_linked_worktree_writes_the_common_exclude_file_git_reads() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let parent = tempfile::TempDir::new().unwrap();
    let linked = parent.path().join("linked");
    git_ok(
        dir.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            linked.to_str().unwrap(),
        ],
    );
    let linked_repo = git2::Repository::open(&linked).unwrap();
    write_file(&linked, "local.out", "o\n");

    exclude_paths(&linked_repo, &["/local.out".into()]).unwrap();

    let exclude = git_exclude_path(&linked);
    assert_eq!(exclude, git_exclude_path(dir.path()));
    assert!(std::fs::read_to_string(&exclude)
        .unwrap()
        .ends_with("/local.out\n"));
    assert_eq!(git_out(&linked, &["status", "--porcelain", "-uall"]), "");
}

#[test]
fn an_invalid_pattern_writes_nothing() {
    let (_dir, repo) = init_repo();
    let exclude = repo.path().join("info/exclude");
    let before = std::fs::read(&exclude).ok();

    let error = exclude_paths(&repo, &["/ok.txt".into(), " lead".into()]).unwrap_err();

    assert!(matches!(error, StageError::InvalidPattern), "{error:?}");
    assert_eq!(std::fs::read(&exclude).ok(), before);
}

#[test]
fn nothing_to_exclude_creates_no_file() {
    let (_dir, repo) = init_repo();
    let info = repo.path().join("info");
    let _ = std::fs::remove_dir_all(&info);

    exclude_paths(&repo, &[]).unwrap();

    assert!(!info.exists());
}

#[cfg(unix)]
#[test]
fn a_linked_exclude_file_is_refused_and_its_target_left_alone() {
    let (_dir, repo) = init_repo();
    let outside = common::outside_dir();
    let exclude = repo.path().join("info/exclude");
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&exclude);
    std::os::unix::fs::symlink(outside.path().join("target.txt"), &exclude).unwrap();

    let error = exclude_paths(&repo, &["/x".into()]).unwrap_err();

    assert!(matches!(error, StageError::InvalidPath), "{error:?}");
    common::assert_outside_untouched(outside.path());
}
