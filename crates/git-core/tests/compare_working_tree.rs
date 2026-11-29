//! The working-tree compare against the git CLI (#118): a commit against the working tree as it
//! stands, whatever the index holds.
mod common;

use std::path::Path;

use common::{commit_all, git_ok, head_id, init_repo, write_file};
use git_core::diff::{
    compare_working_tree, compare_working_tree_files, ChangedFile, DiffHunk, DiffLineOrigin,
    DiffOptions,
};

fn changed(path: &str) -> ChangedFile {
    ChangedFile {
        path: path.into(),
        old_path: None,
    }
}

fn renamed(old_path: &str, path: &str) -> ChangedFile {
    ChangedFile {
        path: path.into(),
        old_path: Some(old_path.into()),
    }
}

fn sorted(mut files: Vec<ChangedFile>) -> Vec<ChangedFile> {
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

/// (origin, content without the line ending) of every added or removed line.
fn edits(hunks: &[DiffHunk]) -> Vec<(DiffLineOrigin, String)> {
    hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .filter(|l| l.origin != DiffLineOrigin::Context)
        .map(|l| (l.origin, l.content.trim_end().to_string()))
        .collect()
}

fn lines(from: u32, to: u32) -> String {
    (from..=to).map(|n| format!("line {n}\n")).collect()
}

/// What git says changed between `commit` and the working tree: `git diff --cached -M` of the
/// commit against a copy of the index with every working tree change added to it
/// (`git add -A`), so an untracked file counts as added and what is staged doesn't matter.
fn git_working_tree_files(dir: &Path, commit: &str) -> Vec<ChangedFile> {
    let index = dir.join(".git").join("twin-index");
    std::fs::copy(dir.join(".git").join("index"), &index).unwrap();
    let run = |args: &[&str]| {
        let output = test_support::git_command(dir)
            .args(args)
            .env("GIT_INDEX_FILE", &index)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    run(&["add", "-A"]);
    let out = run(&["diff", "--cached", "-M", "--name-status", "-z", commit]);
    std::fs::remove_file(&index).unwrap();
    let mut fields = out.split('\0').filter(|f| !f.is_empty());
    let mut files = Vec::new();
    while let Some(status) = fields.next() {
        let first = fields.next().expect("a path after the status");
        files.push(if status.starts_with('R') {
            renamed(first, fields.next().expect("the new path of a rename"))
        } else {
            changed(first)
        });
    }
    sorted(files)
}

/// The compare's file list, checked against git's.
fn files_like_git(dir: &Path, repo: &git2::Repository, commit: &str) -> Vec<ChangedFile> {
    let ours = sorted(compare_working_tree_files(repo, commit).unwrap());
    assert_eq!(ours, git_working_tree_files(dir, commit), "ours vs git");
    ours
}

#[test]
fn a_file_moved_without_git_add_pairs_as_a_rename() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", &lines(1, 50));
    commit_all(&repo, "base");
    let base = head_id(&repo).to_string();
    std::fs::rename(dir.path().join("a.txt"), dir.path().join("b.txt")).unwrap();

    assert_eq!(
        files_like_git(dir.path(), &repo, &base),
        vec![renamed("a.txt", "b.txt")]
    );
    let hunks = compare_working_tree(
        &repo,
        &base,
        "b.txt",
        Some("a.txt"),
        &DiffOptions::default(),
    )
    .unwrap();
    assert_eq!(edits(&hunks), vec![]);
}

#[test]
fn a_file_moved_and_edited_without_git_add_shows_only_the_edit() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", &lines(1, 50));
    commit_all(&repo, "base");
    let base = head_id(&repo).to_string();
    std::fs::remove_file(dir.path().join("a.txt")).unwrap();
    write_file(
        dir.path(),
        "moved/b.txt",
        &lines(1, 50).replace("line 7\n", "line seven\n"),
    );

    assert_eq!(
        files_like_git(dir.path(), &repo, &base),
        vec![renamed("a.txt", "moved/b.txt")]
    );
    let hunks = compare_working_tree(
        &repo,
        &base,
        "moved/b.txt",
        Some("a.txt"),
        &DiffOptions::default(),
    )
    .unwrap();
    assert_eq!(
        edits(&hunks),
        vec![
            (DiffLineOrigin::Remove, "line 7".into()),
            (DiffLineOrigin::Add, "line seven".into())
        ]
    );
}

#[test]
fn a_file_removed_from_the_index_but_still_on_disk_is_unchanged() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "keep.txt", &lines(1, 5));
    write_file(dir.path(), "other.txt", "other\n");
    commit_all(&repo, "base");
    let base = head_id(&repo).to_string();
    git_ok(dir.path(), &["rm", "-q", "--cached", "keep.txt"]);

    assert_eq!(files_like_git(dir.path(), &repo, &base), vec![]);
    let hunks =
        compare_working_tree(&repo, &base, "keep.txt", None, &DiffOptions::default()).unwrap();
    assert_eq!(edits(&hunks), vec![]);
}

#[test]
fn a_staged_edit_undone_on_disk_is_unchanged() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", &lines(1, 5));
    commit_all(&repo, "base");
    let base = head_id(&repo).to_string();
    write_file(dir.path(), "a.txt", "staged\n");
    git_ok(dir.path(), &["add", "a.txt"]);
    write_file(dir.path(), "a.txt", &lines(1, 5));

    assert_eq!(files_like_git(dir.path(), &repo, &base), vec![]);
    let hunks = compare_working_tree(&repo, &base, "a.txt", None, &DiffOptions::default()).unwrap();
    assert_eq!(edits(&hunks), vec![]);
}

#[test]
fn a_file_staged_and_edited_again_shows_the_working_tree_content() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "base");
    let base = head_id(&repo).to_string();
    write_file(dir.path(), "a.txt", "staged\n");
    git_ok(dir.path(), &["add", "a.txt"]);
    write_file(dir.path(), "a.txt", "on disk\n");

    assert_eq!(
        files_like_git(dir.path(), &repo, &base),
        vec![changed("a.txt")]
    );
    let hunks = compare_working_tree(&repo, &base, "a.txt", None, &DiffOptions::default()).unwrap();
    assert_eq!(
        edits(&hunks),
        vec![
            (DiffLineOrigin::Remove, "one".into()),
            (DiffLineOrigin::Add, "on disk".into())
        ]
    );
}

/// An ignored file counts only while the index tracks it, as `git add -A` keeps it: one
/// untracked with `git rm --cached` is deleted, one added with `git add -f` is added, and an
/// ignored file the index never had isn't listed.
#[test]
fn ignored_files_count_only_while_tracked() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), ".gitignore", "*.ign\n");
    write_file(dir.path(), "tracked.ign", "t\n");
    write_file(dir.path(), "stop.ign", "s\n");
    git_ok(
        dir.path(),
        &["add", "-f", ".gitignore", "tracked.ign", "stop.ign"],
    );
    git_ok(dir.path(), &["commit", "-q", "-m", "base"]);
    let base = head_id(&repo).to_string();
    write_file(dir.path(), "tracked.ign", "t2\n");
    write_file(dir.path(), "forced.ign", "f\n");
    git_ok(dir.path(), &["add", "-f", "forced.ign"]);
    git_ok(dir.path(), &["rm", "-q", "--cached", "stop.ign"]);
    write_file(dir.path(), "plain.ign", "p\n");

    assert_eq!(
        files_like_git(dir.path(), &repo, &base),
        vec![
            changed("forced.ign"),
            changed("stop.ign"),
            changed("tracked.ign")
        ]
    );
    let opts = DiffOptions::default();
    assert_eq!(
        edits(&compare_working_tree(&repo, &base, "stop.ign", None, &opts).unwrap()),
        vec![(DiffLineOrigin::Remove, "s".into())]
    );
    assert_eq!(
        edits(&compare_working_tree(&repo, &base, "forced.ign", None, &opts).unwrap()),
        vec![(DiffLineOrigin::Add, "f".into())]
    );
}

/// A tracked ignored file goes through the same direct compare as any other: a staged edit
/// undone on disk is unchanged.
#[test]
fn a_tracked_ignored_file_with_a_staged_edit_undone_on_disk_is_unchanged() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), ".gitignore", "*.ign\n");
    write_file(dir.path(), "tracked.ign", "t\n");
    git_ok(dir.path(), &["add", "-f", ".gitignore", "tracked.ign"]);
    git_ok(dir.path(), &["commit", "-q", "-m", "base"]);
    let base = head_id(&repo).to_string();
    write_file(dir.path(), "tracked.ign", "staged\n");
    git_ok(dir.path(), &["add", "-f", "tracked.ign"]);
    write_file(dir.path(), "tracked.ign", "t\n");

    assert_eq!(files_like_git(dir.path(), &repo, &base), vec![]);
}
