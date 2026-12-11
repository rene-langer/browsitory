//! `git rerere forget`, `status` and `remaining` (#1420), and the mark on a file
//! `rerere.autoUpdate` staged (#1421). Each case runs the same thing with git (2.56.1 here) on a
//! twin of the repository, or asks git about the same repository, and compares.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::commit::{commit_with, CommitHookSet};
use git_core::hooks::HookOptions;
use git_core::merge::{mark_resolved, start_merge, MergeOptions, MergeOutcome};
use git_core::rerere::{forget, ForgetError};
use git_core::status::{status_refreshing_index, StatusEntry, StatusKind};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `git <args>`, which is expected to stop with conflicts.
fn git_conflicted(dir: &Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(
        !output.status.success(),
        "git {args:?} didn't stop: {output:?}"
    );
}

/// `main` (init, then main's side) checked out and `feat` (init, then feat's side): merging
/// `feat` conflicts in every file of `files`, each `(name, init, feat, main)`.
fn repo_with(files: &[(&str, &str, &str, &str)], auto_update: bool) -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
        ("core.autocrlf", "false"),
        ("rerere.enabled", "true"),
        (
            "rerere.autoUpdate",
            if auto_update { "true" } else { "false" },
        ),
    ] {
        git(path, &["config", key, value]);
    }
    let commit = |side: usize, message: &str| {
        for (name, init, feat, main) in files {
            std::fs::write(path.join(name), [init, feat, main][side]).unwrap();
            git(path, &["add", name]);
        }
        git(path, &["commit", "-q", "-m", message]);
    };
    commit(0, "init");
    git(path, &["checkout", "-q", "-b", "feat"]);
    commit(1, "feat");
    git(path, &["checkout", "-q", "main"]);
    commit(2, "main");
    let repo = Repository::open(path).unwrap();
    (dir, repo)
}

/// The conflict in `f` alone.
fn repo(auto_update: bool) -> (TempDir, Repository) {
    repo_with(&[("f", "a\n", "b\n", "c\n")], auto_update)
}

/// git merges `feat`, resolves each of `resolved` as given and commits; then the merge is
/// undone, leaving the recorded resolutions.
fn record_with_git(dir: &Path, resolved: &[(&str, &str)]) {
    git_conflicted(dir, &["merge", "-q", "feat"]);
    for (name, content) in resolved {
        std::fs::write(dir.join(name), content).unwrap();
        git(dir, &["add", name]);
    }
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "merged"]);
    git(dir, &["reset", "-q", "--hard", "HEAD~1"]);
}

/// Every file under `.git/rr-cache` with its content, and `MERGE_RR` (`None` when missing).
type RerereState = (Vec<(String, Vec<u8>)>, Option<Vec<u8>>);

fn rerere_state(dir: &Path) -> RerereState {
    fn walk(root: &Path, dir: &Path, files: &mut Vec<(String, Vec<u8>)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                files.push((name.replace('\\', "/"), std::fs::read(&path).unwrap()));
            }
        }
    }
    let root = dir.join(".git/rr-cache");
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    files.sort();
    (files, std::fs::read(dir.join(".git/MERGE_RR")).ok())
}

/// The index (`git ls-files -s`), `git status --porcelain` and the content of `f`.
fn tree_state(dir: &Path) -> (String, String, String) {
    (
        git(dir, &["ls-files", "-s"]),
        git(dir, &["status", "--porcelain"]),
        std::fs::read_to_string(dir.join("f")).unwrap(),
    )
}

fn assert_as_git(dir: &Path, twin: &Path) {
    assert_eq!(
        rerere_state(dir),
        rerere_state(twin),
        "rr-cache and MERGE_RR"
    );
    assert_eq!(tree_state(dir), tree_state(twin), "index and work tree");
}

fn merge(repo: &Repository) -> MergeOutcome {
    start_merge(repo, "feat", MergeOptions::default()).unwrap()
}

fn status(repo: &Repository) -> Vec<StatusEntry> {
    status_refreshing_index(repo).unwrap()
}

/// The status entries of `path`, each as (staged, kind, reused_resolution).
fn marks(repo: &Repository, path: &str) -> Vec<(bool, StatusKind, bool)> {
    status(repo)
        .into_iter()
        .filter(|entry| entry.path == path)
        .map(|entry| (entry.staged, entry.kind, entry.reused_resolution))
        .collect()
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}

#[test]
fn forgetting_a_replayed_resolution_leaves_what_git_rerere_forget_leaves() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(false);
    record_with_git(dir.path(), &[("f", "wrong\n")]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);
    git(twin.path(), &["rerere", "forget", "f"]);
    assert_eq!(
        merge(&repo),
        MergeOutcome::Conflicted {
            files: vec!["f".into()]
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("f")).unwrap(),
        "wrong\n"
    );

    forget(&repo, "f").unwrap();

    assert_as_git(dir.path(), twin.path());
    // The session lists the file again: no longer marked as resolved by rerere.
    assert_eq!(marks(&repo, "f"), [(false, StatusKind::Conflicted, false)]);
}

#[test]
fn forgetting_a_resolution_auto_update_staged_uses_the_resolve_undo_stages_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(true);
    record_with_git(dir.path(), &[("f", "wrong\n")]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);
    git(twin.path(), &["rerere", "forget", "f"]);
    merge(&repo);
    assert_eq!(git(dir.path(), &["ls-files", "-u"]), "");

    forget(&repo, "f").unwrap();

    // The index stays as it was (git doesn't write it): f is still staged.
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn after_forgetting_the_next_resolution_is_recorded_and_replayed() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo(false);
    record_with_git(dir.path(), &[("f", "wrong\n")]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);
    git(twin.path(), &["rerere", "forget", "f"]);
    std::fs::write(twin.path().join("f"), "right\n").unwrap();
    git(twin.path(), &["add", "f"]);
    git(twin.path(), &["commit", "-q", "-m", "merged"]);
    merge(&repo);

    forget(&repo, "f").unwrap();
    std::fs::write(dir.path().join("f"), "right\n").unwrap();
    mark_resolved(&repo, "f", false).unwrap();
    commit_with(
        &mut repo,
        "merged",
        CommitHookSet::Commit,
        HookOptions::default(),
    )
    .unwrap();

    assert_eq!(rerere_state(dir.path()), rerere_state(twin.path()));
    git(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    merge(&repo);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("f")).unwrap(),
        "right\n"
    );
}

#[test]
fn forgetting_a_conflict_without_a_recorded_resolution_changes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(false);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);
    // git reports "no remembered resolution for 'f'" and leaves everything as it was.
    test_support::git(twin.path(), &["rerere", "forget", "f"]);
    merge(&repo);
    let before = rerere_state(dir.path());

    assert!(
        matches!(forget(&repo, "f"), Err(ForgetError::NoResolution(ref path)) if path == "f"),
        "{:?}",
        forget(&repo, "f")
    );

    assert_eq!(rerere_state(dir.path()), before);
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn forgetting_a_file_that_is_no_conflict_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(false);
    record_with_git(dir.path(), &[("f", "wrong\n")]);
    let before = rerere_state(dir.path());

    assert!(
        matches!(forget(&repo, "f"), Err(ForgetError::NotConflicted(ref path)) if path == "f"),
        "{:?}",
        forget(&repo, "f")
    );
    assert_eq!(rerere_state(dir.path()), before);
}

#[test]
fn forgetting_with_rerere_off_is_refused_and_changes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(false);
    record_with_git(dir.path(), &[("f", "wrong\n")]);
    merge(&repo);
    git(dir.path(), &["config", "rerere.enabled", "false"]);
    let before = rerere_state(dir.path());

    assert!(matches!(forget(&repo, "f"), Err(ForgetError::Off)));
    assert_eq!(rerere_state(dir.path()), before);
}

#[test]
fn forgetting_while_another_rerere_runs_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(false);
    record_with_git(dir.path(), &[("f", "wrong\n")]);
    merge(&repo);
    let lock = dir.path().join(".git/MERGE_RR.lock");
    std::fs::write(&lock, "").unwrap();
    let before = rerere_state(dir.path());

    assert!(matches!(forget(&repo, "f"), Err(ForgetError::Busy)));
    assert_eq!(rerere_state(dir.path()), before);
    assert!(lock.exists());
}

/// `f` replayed from a recorded resolution, `g` a new conflict, `h` a new conflict resolved by
/// hand and staged.
#[test]
fn the_status_marks_what_git_rerere_status_and_remaining_list() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(
        &[
            ("f", "a\n", "b\n", "c\n"),
            ("g", "a\n", "b\n", "c\nx\n"),
            ("h", "a\n", "b\n", "c\ny\n"),
        ],
        false,
    );
    record_with_git(
        dir.path(),
        &[("f", "resolved\n"), ("g", "other\n"), ("h", "other\n")],
    );
    // Only f's resolution is kept: g and h conflict afresh.
    let cache = dir.path().join(".git/rr-cache");
    for folder in std::fs::read_dir(&cache).unwrap() {
        let folder = folder.unwrap().path();
        if std::fs::read(folder.join("postimage")).unwrap() != b"resolved\n" {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
    assert_eq!(
        merge(&repo),
        MergeOutcome::Conflicted {
            files: vec!["f".into(), "g".into(), "h".into()]
        }
    );
    std::fs::write(dir.path().join("h"), "by hand\n").unwrap();
    mark_resolved(&repo, "h", false).unwrap();

    let entries = status(&repo);
    let mut recording: Vec<String> = entries
        .iter()
        .filter(|entry| entry.recording_resolution)
        .map(|entry| entry.path.clone())
        .collect();
    recording.dedup();
    let remaining: Vec<String> = entries
        .iter()
        .filter(|entry| entry.kind == StatusKind::Conflicted && !entry.reused_resolution)
        .map(|entry| entry.path.clone())
        .collect();
    assert_eq!(recording, lines(&git(dir.path(), &["rerere", "status"])));
    assert_eq!(remaining, lines(&git(dir.path(), &["rerere", "remaining"])));

    // Edited again after staging: only h's staged entry carries the mark, not its unstaged one.
    std::fs::write(dir.path().join("h"), "by hand, edited\n").unwrap();
    let h: Vec<(bool, bool)> = status(&repo)
        .into_iter()
        .filter(|entry| entry.path == "h")
        .map(|entry| (entry.staged, entry.recording_resolution))
        .collect();
    assert_eq!(h, [(true, true), (false, false)]);
}

#[test]
fn the_status_marks_a_file_auto_update_staged_as_git_does_and_by_git_too() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(true);
    record_with_git(dir.path(), &[("f", "resolved\n")]);
    let (twin, twin_repo) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    merge(&repo);

    assert_eq!(marks(&repo, "f"), [(true, StatusKind::Modified, true)]);
    assert_eq!(marks(&twin_repo, "f"), [(true, StatusKind::Modified, true)]);
    // Staged again with other content: no longer what the resolution gave.
    std::fs::write(dir.path().join("f"), "edited\n").unwrap();
    git(dir.path(), &["add", "f"]);
    assert_eq!(marks(&repo, "f"), [(true, StatusKind::Modified, false)]);
}

#[test]
fn a_conflict_staged_by_hand_is_not_marked_as_resolved_by_rerere() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(false);
    record_with_git(dir.path(), &[("f", "resolved\n")]);
    merge(&repo);
    std::fs::write(dir.path().join("f"), "by hand\n").unwrap();
    mark_resolved(&repo, "f", false).unwrap();

    assert_eq!(marks(&repo, "f"), [(true, StatusKind::Modified, false)]);
}
