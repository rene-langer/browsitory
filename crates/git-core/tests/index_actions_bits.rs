//! The edges of stop tracking and the executable mark (#1394, #1399): a staged type change, the
//! exact work tree bits `core.fileMode` sets, and a file missing from the work tree.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{commit_all, git_ok, init_repo, twin, write_file};
use git_core::index_actions::{set_executable, stop_tracking};
use git_core::stage::StageError;

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn mode(dir: &Path, rel: &str) -> u32 {
    std::fs::metadata(dir.join(rel))
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

fn chmod(dir: &Path, rel: &str, mode: u32) {
    std::fs::set_permissions(dir.join(rel), std::fs::Permissions::from_mode(mode)).unwrap();
}

/// `run.sh` committed with `core.fileMode` as given.
fn script(filemode: bool) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    repo.config()
        .unwrap()
        .set_bool("core.filemode", filemode)
        .unwrap();
    write_file(dir.path(), "run.sh", "#!/bin/sh\n");
    commit_all(&repo, "base");
    (dir, repo)
}

#[test]
fn a_staged_type_change_unlike_the_file_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = script(true);
    let d = dir.path();
    std::fs::remove_file(d.join("run.sh")).unwrap();
    std::os::unix::fs::symlink("elsewhere", d.join("run.sh")).unwrap();
    git_ok(d, &["add", "run.sh"]);
    std::fs::remove_file(d.join("run.sh")).unwrap();
    write_file(d, "run.sh", "#!/bin/sh\necho changed\n");
    let refused = test_support::git(twin(d).0.path(), &["rm", "--cached", "--", "run.sh"]);
    assert!(!refused.status.success(), "{refused:?}");
    let before = git_out(d, &["ls-files", "-s"]);

    let error = stop_tracking(&repo, &["run.sh".into()], None).unwrap_err();

    assert!(
        matches!(&error, StageError::StagedDiffers(path) if path == "run.sh"),
        "{error:?}"
    );
    assert_eq!(git_out(d, &["ls-files", "-s"]), before);
}

#[test]
fn without_file_mode_the_work_tree_bits_stay() {
    let (dir, repo) = script(false);
    chmod(dir.path(), "run.sh", 0o644);

    set_executable(&repo, &["run.sh".into()], true).unwrap();

    assert_eq!(mode(dir.path(), "run.sh"), 0o644);
}

#[test]
fn with_file_mode_execute_bits_follow_the_read_bits() {
    for (before, after) in [(0o600, 0o700), (0o744, 0o755), (0o640, 0o750)] {
        let (dir, repo) = script(true);
        chmod(dir.path(), "run.sh", before);

        set_executable(&repo, &["run.sh".into()], true).unwrap();

        assert_eq!(mode(dir.path(), "run.sh"), after, "{before:o}");
    }
}

#[test]
fn with_file_mode_not_executable_clears_only_the_execute_bits() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = script(true);
    chmod(dir.path(), "run.sh", 0o755);
    git_ok(dir.path(), &["add", "run.sh"]);
    git_ok(dir.path(), &["commit", "-q", "-m", "exec"]);

    set_executable(&repo, &["run.sh".into()], false).unwrap();

    assert_eq!(mode(dir.path(), "run.sh"), 0o644);
    assert_eq!(
        git_out(dir.path(), &["status", "--porcelain"]),
        "M  run.sh\n"
    );
}

#[test]
fn a_file_missing_from_the_work_tree_is_marked_in_the_index_only() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = script(true);
    std::fs::remove_file(dir.path().join("run.sh")).unwrap();

    set_executable(&repo, &["run.sh".into()], true).unwrap();

    assert!(git_out(dir.path(), &["ls-files", "-s", "run.sh"]).starts_with("100755 "));
    assert!(!dir.path().join("run.sh").exists());
}
