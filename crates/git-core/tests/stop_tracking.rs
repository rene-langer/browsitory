//! Stop tracking files (#1394): `git rm --cached` (`-r` for a folder), the files staying on
//! disk, optionally ignored in `.gitignore` or `.git/info/exclude` in the same call. Each result
//! is compared with git's on a twin repository.

mod common;

use std::path::Path;

use common::{commit_all, git_ok, init_repo, twin, write_file};
use git_core::index_actions::{stop_tracking, IgnoreFile};
use git_core::stage::StageError;

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn git_fails(dir: &Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(
        !output.status.success(),
        "git {args:?} succeeded: {output:?}"
    );
}

/// The index (`git ls-files -s`) and the status (`git status --porcelain -uall`).
fn state(dir: &Path) -> (String, String) {
    (
        git_out(dir, &["ls-files", "-s"]),
        git_out(dir, &["status", "--porcelain", "-uall"]),
    )
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

/// `a.txt`, `.env` and `build/out.bin`, `build/sub/x.o` committed.
fn tracked() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    write_file(d, ".env", "SECRET=1\n");
    write_file(d, "build/out.bin", "out\n");
    write_file(d, "build/sub/x.o", "x\n");
    commit_all(&repo, "base");
    (dir, repo)
}

#[test]
fn stop_tracking_a_file_matches_git_rm_cached() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    let (other, _) = twin(dir.path());

    stop_tracking(&repo, &[".env".into()], None).unwrap();
    git_ok(other.path(), &["rm", "--cached", "--quiet", "--", ".env"]);

    assert_eq!(state(dir.path()), state(other.path()));
    assert_eq!(read(dir.path(), ".env"), "SECRET=1\n");
    assert!(!dir.path().join(".gitignore").exists());
}

#[test]
fn stop_tracking_a_folder_matches_git_rm_cached_recursive() {
    if !test_support::require_tool("git") {
        return;
    }
    for folder in ["build", "build/"] {
        let (dir, repo) = tracked();
        let (other, _) = twin(dir.path());

        stop_tracking(&repo, &[folder.into()], None).unwrap();
        git_ok(
            other.path(),
            &["rm", "--cached", "-r", "--quiet", "--", "build"],
        );

        assert_eq!(state(dir.path()), state(other.path()), "{folder}");
        assert_eq!(read(dir.path(), "build/sub/x.o"), "x\n");
    }
}

#[test]
fn stop_tracking_several_paths_matches_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    let (other, _) = twin(dir.path());

    stop_tracking(&repo, &[".env".into(), "build/out.bin".into()], None).unwrap();
    git_ok(
        other.path(),
        &["rm", "--cached", "--quiet", "--", ".env", "build/out.bin"],
    );

    assert_eq!(state(dir.path()), state(other.path()));
}

#[test]
fn stop_tracking_and_ignoring_in_gitignore_leaves_the_file_ignored() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    write_file(dir.path(), ".gitignore", "*.log");
    let (other, _) = twin(dir.path());

    stop_tracking(
        &repo,
        &[".env".into()],
        Some((IgnoreFile::Shared, &["/.env".to_string()])),
    )
    .unwrap();
    git_ok(other.path(), &["rm", "--cached", "--quiet", "--", ".env"]);
    std::fs::write(other.path().join(".gitignore"), "*.log\n/.env\n").unwrap();

    assert_eq!(read(dir.path(), ".gitignore"), "*.log\n/.env\n");
    assert_eq!(state(dir.path()), state(other.path()));
    assert_eq!(
        git_out(dir.path(), &["check-ignore", "--no-index", ".env"]),
        ".env\n"
    );
}

#[test]
fn stop_tracking_and_ignoring_on_this_computer_writes_info_exclude() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    let exclude = dir.path().join(".git/info/exclude");
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    std::fs::write(
        &exclude,
        "# git ls-files --others --exclude-from=.git/info/exclude\n",
    )
    .unwrap();

    stop_tracking(
        &repo,
        &["build".into()],
        Some((IgnoreFile::Local, &["/build/".to_string()])),
    )
    .unwrap();

    assert_eq!(
        std::fs::read_to_string(&exclude).unwrap(),
        "# git ls-files --others --exclude-from=.git/info/exclude\n/build/\n"
    );
    assert!(!dir.path().join(".gitignore").exists());
    assert_eq!(
        git_out(dir.path(), &["status", "--porcelain", "-uall"]),
        "D  build/out.bin\nD  build/sub/x.o\n"
    );
}

#[test]
fn a_file_with_unstaged_edits_stops_being_tracked_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    write_file(dir.path(), ".env", "SECRET=2\n");
    let (other, _) = twin(dir.path());

    stop_tracking(&repo, &[".env".into()], None).unwrap();
    git_ok(other.path(), &["rm", "--cached", "--quiet", "--", ".env"]);

    assert_eq!(state(dir.path()), state(other.path()));
    assert_eq!(read(dir.path(), ".env"), "SECRET=2\n");
}

#[test]
fn a_deleted_file_stops_being_tracked_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    std::fs::remove_file(dir.path().join(".env")).unwrap();
    let (other, _) = twin(dir.path());

    stop_tracking(&repo, &[".env".into()], None).unwrap();
    git_ok(other.path(), &["rm", "--cached", "--quiet", "--", ".env"]);

    assert_eq!(state(dir.path()), state(other.path()));
}

#[test]
fn staged_content_unlike_both_the_file_and_head_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    write_file(dir.path(), ".env", "SECRET=2\n");
    git_ok(dir.path(), &["add", ".env"]);
    write_file(dir.path(), ".env", "SECRET=3\n");
    let before = state(dir.path());
    git_fails(
        &twin(dir.path()).0.path().to_path_buf(),
        &["rm", "--cached", "--", ".env"],
    );

    let error = stop_tracking(&repo, &[".env".into()], None).unwrap_err();

    assert!(
        matches!(&error, StageError::StagedDiffers(path) if path == ".env"),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), before);
}

#[test]
fn an_untracked_path_is_refused_and_nothing_changes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    write_file(dir.path(), "new.txt", "n\n");
    let before = state(dir.path());
    git_fails(
        &twin(dir.path()).0.path().to_path_buf(),
        &["rm", "--cached", "--", "new.txt"],
    );

    let error = stop_tracking(
        &repo,
        &[".env".into(), "new.txt".into()],
        Some((IgnoreFile::Shared, &["/.env".to_string()])),
    )
    .unwrap_err();

    assert!(
        matches!(&error, StageError::NotTracked(path) if path == "new.txt"),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), before);
    assert!(!dir.path().join(".gitignore").exists());
}

#[test]
fn a_path_outside_the_repository_is_refused() {
    let (_dir, repo) = tracked();

    let error = stop_tracking(&repo, &["../a.txt".into()], None).unwrap_err();

    assert!(matches!(error, StageError::InvalidPath), "{error:?}");
}

#[test]
fn an_invalid_ignore_pattern_changes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    let before = state(dir.path());

    let error = stop_tracking(
        &repo,
        &[".env".into()],
        Some((IgnoreFile::Shared, &["a\nb".to_string()])),
    )
    .unwrap_err();

    assert!(matches!(error, StageError::InvalidPattern), "{error:?}");
    assert_eq!(state(dir.path()), before);
}

#[test]
fn a_conflicted_file_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    let d = dir.path();
    git_ok(d, &["checkout", "-q", "-b", "other"]);
    write_file(d, "a.txt", "theirs\n");
    git_ok(d, &["commit", "-q", "-am", "theirs"]);
    git_ok(d, &["checkout", "-q", "-"]);
    write_file(d, "a.txt", "ours\n");
    git_ok(d, &["commit", "-q", "-am", "ours"]);
    git_fails(d, &["merge", "-q", "other"]);
    let before = state(d);

    let error = stop_tracking(&repo, &["a.txt".into()], None).unwrap_err();

    assert!(
        matches!(&error, StageError::StagedConflicted(path) if path == "a.txt"),
        "{error:?}"
    );
    assert_eq!(state(d), before);
}

#[test]
fn a_file_outside_the_sparse_checkout_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tracked();
    git_ok(
        dir.path(),
        &["sparse-checkout", "set", "--no-cone", "/*", "!/build/"],
    );
    assert!(!dir.path().join("build/out.bin").exists());
    let before = state(dir.path());
    git_fails(
        &twin(dir.path()).0.path().to_path_buf(),
        &["rm", "--cached", "--", "build/out.bin"],
    );

    let error = stop_tracking(&repo, &["build/out.bin".into()], None).unwrap_err();

    assert!(
        matches!(&error, StageError::OutsideCheckout(path) if path == "build/out.bin"),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), before);
}
