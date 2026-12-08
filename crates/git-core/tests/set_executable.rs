//! Marking files executable or not in the index (#1399): `git update-index --chmod=(+|-)x`,
//! compared with git on a twin repository. With `core.fileMode` on (Unix) the work tree file's
//! bit follows, so the file doesn't show a mode change back.

mod common;

use std::path::Path;

use common::{commit_all, git_ok, init_repo, twin, write_file};
use git_core::index_actions::set_executable;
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

fn state(dir: &Path) -> (String, String) {
    (
        git_out(dir, &["ls-files", "-s"]),
        git_out(dir, &["status", "--porcelain", "-uall"]),
    )
}

/// `run.sh` and `tool.py` (not executable), `bin/old.sh` (executable) committed, with
/// `core.fileMode` as given.
fn scripts(filemode: bool) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    let d = dir.path();
    repo.config()
        .unwrap()
        .set_bool("core.filemode", filemode)
        .unwrap();
    write_file(d, "run.sh", "#!/bin/sh\necho run\n");
    write_file(d, "tool.py", "print(1)\n");
    write_file(d, "bin/old.sh", "#!/bin/sh\n");
    commit_all(&repo, "base");
    git_ok(d, &["update-index", "--chmod=+x", "bin/old.sh"]);
    git_ok(d, &["commit", "-q", "-m", "exec"]);
    (dir, repo)
}

#[test]
fn marking_executable_without_file_mode_matches_git_update_index() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(false);
    let (other, _) = twin(dir.path());

    set_executable(&repo, &["run.sh".into(), "tool.py".into()], true).unwrap();
    git_ok(
        other.path(),
        &["update-index", "--chmod=+x", "--", "run.sh", "tool.py"],
    );

    assert_eq!(state(dir.path()), state(other.path()));
    assert!(git_out(dir.path(), &["ls-files", "-s", "run.sh"]).starts_with("100755 "));
}

#[test]
fn marking_not_executable_without_file_mode_matches_git_update_index() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(false);
    let (other, _) = twin(dir.path());

    set_executable(&repo, &["bin/old.sh".into()], false).unwrap();
    git_ok(
        other.path(),
        &["update-index", "--chmod=-x", "--", "bin/old.sh"],
    );

    assert_eq!(state(dir.path()), state(other.path()));
    assert!(git_out(dir.path(), &["ls-files", "-s", "bin/old.sh"]).starts_with("100644 "));
}

#[test]
/// `git update-index --chmod` re-stages the work tree file before it changes the mode; the app
/// changes only the mode, keeping the staged content, which git does with `--cacheinfo`.
fn staged_content_stays_and_only_the_mode_changes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(false);
    write_file(dir.path(), "run.sh", "#!/bin/sh\necho staged\n");
    git_ok(dir.path(), &["add", "run.sh"]);
    write_file(dir.path(), "run.sh", "#!/bin/sh\necho unstaged\n");
    let (other, _) = twin(dir.path());
    let staged = git_out(dir.path(), &["rev-parse", ":run.sh"]);

    set_executable(&repo, &["run.sh".into()], true).unwrap();
    let cacheinfo = format!("100755,{},run.sh", staged.trim_end());
    git_ok(other.path(), &["update-index", "--cacheinfo", &cacheinfo]);

    assert_eq!(state(dir.path()), state(other.path()));
    assert_eq!(git_out(dir.path(), &["rev-parse", ":run.sh"]), staged);
    assert_eq!(
        git_out(dir.path(), &["status", "--porcelain"]),
        "MM run.sh\n"
    );
}

#[test]
fn marking_an_executable_file_executable_changes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(false);
    let before = state(dir.path());

    set_executable(&repo, &["bin/old.sh".into()], true).unwrap();

    assert_eq!(state(dir.path()), before);
}

#[cfg(unix)]
#[test]
fn with_file_mode_the_work_tree_bit_follows_so_only_the_staged_change_shows() {
    use std::os::unix::fs::PermissionsExt;
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(true);
    let (other, _) = twin(dir.path());

    set_executable(&repo, &["run.sh".into()], true).unwrap();
    set_executable(&repo, &["bin/old.sh".into()], false).unwrap();
    git_ok(
        other.path(),
        &["update-index", "--chmod=+x", "--", "run.sh"],
    );
    git_ok(
        other.path(),
        &["update-index", "--chmod=-x", "--", "bin/old.sh"],
    );
    let chmod = |rel: &str, mode: u32| {
        std::fs::set_permissions(
            other.path().join(rel),
            std::fs::Permissions::from_mode(mode),
        )
        .unwrap()
    };
    let mode = |dir: &Path, rel: &str| {
        std::fs::metadata(dir.join(rel))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    chmod("run.sh", mode(other.path(), "run.sh") | 0o111);
    chmod("bin/old.sh", mode(other.path(), "bin/old.sh") & !0o111);

    assert_eq!(state(dir.path()), state(other.path()));
    assert_eq!(
        git_out(dir.path(), &["status", "--porcelain"]),
        "M  bin/old.sh\nM  run.sh\n"
    );
    assert_eq!(mode(dir.path(), "run.sh") & 0o100, 0o100);
    assert_eq!(mode(dir.path(), "bin/old.sh") & 0o111, 0);
}

#[test]
fn an_untracked_file_is_refused_as_git_refuses_it_and_nothing_changes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(false);
    write_file(dir.path(), "new.sh", "#!/bin/sh\n");
    let before = state(dir.path());
    git_fails(
        &twin(dir.path()).0.path().to_path_buf(),
        &["update-index", "--chmod=+x", "--", "new.sh"],
    );

    let error = set_executable(&repo, &["run.sh".into(), "new.sh".into()], true).unwrap_err();

    assert!(
        matches!(&error, StageError::NotTracked(path) if path == "new.sh"),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), before);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(true);
    std::os::unix::fs::symlink("run.sh", dir.path().join("link")).unwrap();
    git_ok(dir.path(), &["add", "link"]);
    git_fails(dir.path(), &["update-index", "--chmod=+x", "--", "link"]);
    let before = state(dir.path());

    let error = set_executable(&repo, &["link".into()], true).unwrap_err();

    assert!(
        matches!(&error, StageError::NotAFileStaged(path) if path == "link"),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), before);
}

#[test]
fn a_conflicted_file_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(false);
    let d = dir.path();
    git_ok(d, &["checkout", "-q", "-b", "other"]);
    write_file(d, "run.sh", "theirs\n");
    git_ok(d, &["commit", "-q", "-am", "theirs"]);
    git_ok(d, &["checkout", "-q", "-"]);
    write_file(d, "run.sh", "ours\n");
    git_ok(d, &["commit", "-q", "-am", "ours"]);
    git_fails(d, &["merge", "-q", "other"]);
    let before = state(d);

    let error = set_executable(&repo, &["run.sh".into()], true).unwrap_err();

    assert!(
        matches!(&error, StageError::StagedConflicted(path) if path == "run.sh"),
        "{error:?}"
    );
    assert_eq!(state(d), before);
}

#[test]
fn a_path_outside_the_repository_is_refused() {
    let (_dir, repo) = scripts(false);

    let error = set_executable(&repo, &["../run.sh".into()], true).unwrap_err();

    assert!(matches!(error, StageError::InvalidPath), "{error:?}");
}

#[test]
fn status_reports_the_index_mode_of_tracked_files() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = scripts(false);
    let d = dir.path();
    write_file(d, "run.sh", "#!/bin/sh\necho changed\n");
    write_file(d, "tool.py", "print(2)\n");
    git_ok(d, &["add", "tool.py"]);
    git_ok(d, &["rm", "-q", "bin/old.sh"]);
    write_file(d, "new.sh", "n\n");

    let entries = git_core::status::status(&repo).unwrap();
    let modes: Vec<(&str, bool, Option<bool>)> = entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.staged, entry.index_executable))
        .collect();

    assert_eq!(
        modes,
        [
            ("bin/old.sh", true, None),
            ("new.sh", false, None),
            ("run.sh", false, Some(false)),
            ("tool.py", true, Some(false)),
        ]
    );
    // The mode alone: `--chmod` would stage the edited file too.
    let staged = git_out(d, &["rev-parse", ":run.sh"]);
    let cacheinfo = format!("100755,{},run.sh", staged.trim_end());
    git_ok(d, &["update-index", "--cacheinfo", &cacheinfo]);
    let entries = git_core::status::status(&repo).unwrap();
    let run: Vec<Option<bool>> = entries
        .iter()
        .filter(|entry| entry.path == "run.sh")
        .map(|entry| entry.index_executable)
        .collect();
    assert_eq!(run, [Some(true), Some(true)]);
}
