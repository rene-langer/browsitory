//! #1321: patch text for "Copy diff" (a working-tree file's unstaged changes) and "Copy hunk"
//! (one hunk of a working-tree diff), checked by applying it with the git CLI.
mod common;

use std::path::Path;

use common::{commit_all, git_ok, init_repo, read, write_file};
use git2::Repository;
use git_core::diff::{working_diff, DiffOptions};
use git_core::patch::{unstaged_patch, working_hunk_patch, PatchError};

fn lines(range: std::ops::Range<u32>) -> String {
    range.map(|i| format!("line {i}\n")).collect()
}

fn names(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| p.to_string()).collect()
}

/// Writes `patch` next to the repository and runs `git apply <args> <patch>` in `dir`.
fn git_apply(dir: &Path, patch: &[u8], args: &[&str]) {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), patch).unwrap();
    let path = file.path().to_str().unwrap().to_string();
    let mut all: Vec<&str> = vec!["apply"];
    all.extend_from_slice(args);
    all.push(&path);
    git_ok(dir, &all);
}

/// What `git show :<path>` prints: the staged text.
fn staged_text(dir: &Path, path: &str) -> String {
    let output = test_support::git(dir, &["show", &format!(":{path}")]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn hunk_starts(repo: &Repository, path: &str, staged: bool, context_lines: u32) -> Vec<(u32, u32)> {
    let opts = DiffOptions {
        ignore_whitespace: false,
        context_lines,
        algorithm: git_core::diff::DiffAlgorithm::Default,
        max_file_bytes: None,
    };
    working_diff(repo, path, staged, &opts)
        .unwrap()
        .iter()
        .map(|h| (h.old_start, h.new_start))
        .collect()
}

/// `f.txt` with 30 lines committed, then lines 5 and 25 changed in the working tree (two
/// unstaged hunks).
fn two_unstaged_hunks() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", &lines(0..30));
    commit_all(&repo, "base");
    let changed = lines(0..30)
        .replace("line 5\n", "line five\n")
        .replace("line 25\n", "line twenty-five\n");
    write_file(dir.path(), "f.txt", &changed);
    (dir, repo)
}

#[test]
fn the_unstaged_patch_recreates_the_working_tree_with_git_apply() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", &lines(0..10));
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "base");
    // A staged change to a.txt, then an unstaged one on top of it.
    write_file(
        dir.path(),
        "a.txt",
        &lines(0..10).replace("line 2\n", "staged\n"),
    );
    git_ok(dir.path(), &["add", "a.txt"]);
    let worktree_a = lines(0..10)
        .replace("line 2\n", "staged\n")
        .replace("line 8\n", "unstaged\n");
    write_file(dir.path(), "a.txt", &worktree_a);
    write_file(dir.path(), "b.txt", "b\nmore\n");
    write_file(dir.path(), "c.txt", "new file\n");

    let patch = unstaged_patch(&repo, &names(&["a.txt", "b.txt", "c.txt"])).unwrap();

    // Back to the index (the staged change stays), the untracked file gone.
    git_ok(dir.path(), &["checkout", "--", "a.txt", "b.txt"]);
    std::fs::remove_file(dir.path().join("c.txt")).unwrap();
    git_apply(dir.path(), &patch, &[]);
    assert_eq!(read(dir.path(), "a.txt"), worktree_a);
    assert_eq!(read(dir.path(), "b.txt"), "b\nmore\n");
    assert_eq!(read(dir.path(), "c.txt"), "new file\n");
}

#[test]
fn the_unstaged_patch_names_only_the_paths_asked_for_and_never_a_staged_change() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", &lines(0..10));
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "base");
    write_file(
        dir.path(),
        "a.txt",
        &lines(0..10).replace("line 2\n", "staged\n"),
    );
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("a.txt")).unwrap();
    index.write().unwrap();
    write_file(
        dir.path(),
        "a.txt",
        &lines(0..10)
            .replace("line 2\n", "staged\n")
            .replace("line 8\n", "unstaged\n"),
    );
    write_file(dir.path(), "b.txt", "b\nmore\n");

    let patch = String::from_utf8(unstaged_patch(&repo, &names(&["a.txt"])).unwrap()).unwrap();

    assert!(patch.starts_with("diff --git a/a.txt b/a.txt\n"), "{patch}");
    assert!(patch.contains("+unstaged\n"), "{patch}");
    assert!(!patch.contains("-line 2\n"), "{patch}");
    assert!(!patch.contains("+staged\n"), "{patch}");
    assert!(!patch.contains("b.txt"), "{patch}");
}

#[test]
fn files_without_unstaged_changes_give_no_patch() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "a.txt", "a\nstaged\n");
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("a.txt")).unwrap();
    index.write().unwrap();

    let result = unstaged_patch(&repo, &names(&["a.txt"]));

    assert!(
        matches!(result, Err(PatchError::NothingUnstaged)),
        "{result:?}"
    );
}

#[test]
fn the_unstaged_patch_holds_a_binary_file_git_can_apply() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    std::fs::write(dir.path().join("bin.dat"), [0u8, 1, 2, 3, 0, 255]).unwrap();
    commit_all(&repo, "base");
    let changed = [0u8, 9, 8, 7, 0, 254, 253];
    std::fs::write(dir.path().join("bin.dat"), changed).unwrap();

    let patch = unstaged_patch(&repo, &names(&["bin.dat"])).unwrap();

    assert!(
        String::from_utf8_lossy(&patch).contains("GIT binary patch"),
        "{}",
        String::from_utf8_lossy(&patch)
    );
    git_ok(dir.path(), &["checkout", "--", "bin.dat"]);
    git_apply(dir.path(), &patch, &[]);
    assert_eq!(std::fs::read(dir.path().join("bin.dat")).unwrap(), changed);
}

#[test]
fn a_hunk_patch_holds_that_hunk_only_and_git_stages_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = two_unstaged_hunks();
    let starts = hunk_starts(&repo, "f.txt", false, 3);
    assert_eq!(starts.len(), 2);
    let (old_start, new_start) = starts[1];

    let patch = working_hunk_patch(
        &repo,
        "f.txt",
        false,
        old_start,
        new_start,
        common::hunk_ctx(3),
    )
    .unwrap();

    let text = String::from_utf8(patch.clone()).unwrap();
    assert_eq!(text.matches("\n@@ ").count(), 1, "{text}");
    git_apply(dir.path(), &patch, &["--cached"]);
    assert_eq!(
        staged_text(dir.path(), "f.txt"),
        lines(0..30).replace("line 25\n", "line twenty-five\n")
    );
}

#[test]
fn a_hunk_shown_with_more_context_is_copied_with_three_lines_of_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = two_unstaged_hunks();
    // With 10 lines of context the two changes share one hunk; only lines 2..=8 and 22..=28
    // are within three lines of a change.
    let starts = hunk_starts(&repo, "f.txt", false, 10);
    assert_eq!(starts.len(), 1);
    let (old_start, new_start) = starts[0];

    let patch = working_hunk_patch(
        &repo,
        "f.txt",
        false,
        old_start,
        new_start,
        common::hunk_ctx(10),
    )
    .unwrap();

    let text = String::from_utf8(patch.clone()).unwrap();
    assert!(text.contains("\n line 2\n"), "{text}");
    assert!(!text.contains("\n line 1\n"), "{text}");
    assert!(text.contains("\n line 28\n"), "{text}");
    assert!(!text.contains("\n line 29\n"), "{text}");
    git_apply(dir.path(), &patch, &["--cached"]);
    assert_eq!(staged_text(dir.path(), "f.txt"), read(dir.path(), "f.txt"));
}

#[test]
fn a_staged_hunk_patch_is_the_staged_change() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = two_unstaged_hunks();
    git_ok(dir.path(), &["add", "f.txt"]);
    let starts = hunk_starts(&repo, "f.txt", true, 3);
    let (old_start, new_start) = starts[0];

    let patch = working_hunk_patch(
        &repo,
        "f.txt",
        true,
        old_start,
        new_start,
        common::hunk_ctx(3),
    )
    .unwrap();

    // Taken back out of the index, only the first change is gone.
    git_apply(dir.path(), &patch, &["--cached", "-R"]);
    assert_eq!(
        staged_text(dir.path(), "f.txt"),
        lines(0..30).replace("line 25\n", "line twenty-five\n")
    );
}

#[test]
fn an_untracked_file_hunk_patch_creates_the_file() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "new.txt", "one\ntwo\n");
    let starts = hunk_starts(&repo, "new.txt", false, 3);
    let (old_start, new_start) = starts[0];

    let patch = working_hunk_patch(
        &repo,
        "new.txt",
        false,
        old_start,
        new_start,
        common::hunk_ctx(3),
    )
    .unwrap();

    let text = String::from_utf8(patch.clone()).unwrap();
    assert!(text.contains("new file mode 100644\n"), "{text}");
    std::fs::remove_file(dir.path().join("new.txt")).unwrap();
    git_apply(dir.path(), &patch, &[]);
    assert_eq!(read(dir.path(), "new.txt"), "one\ntwo\n");
}

#[test]
fn a_hunk_that_is_no_longer_there_is_not_found() {
    let (_dir, repo) = two_unstaged_hunks();

    let result = working_hunk_patch(&repo, "f.txt", false, 99, 99, common::hunk_ctx(3));

    assert!(
        matches!(result, Err(PatchError::HunkNotFound)),
        "{result:?}"
    );
}
