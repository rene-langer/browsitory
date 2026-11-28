//! The path-limited stash (Stash file…, a selection, Stash all on its other routes) records a
//! file's mode in the work-tree tree from the index entry, as git's stash does (#1230): git
//! builds that tree in a temporary index read from the index's tree, and `add_to_index` keeps the
//! entry's mode when `core.filemode` or `core.symlinks` is off. A staged mode change the file
//! system can't show (`update-index --chmod=+x`, or a link staged with `--cacheinfo 120000`) is
//! kept. Each case is compared with `git stash push` on a copy.

mod common;

use std::path::Path;

use common::{git_ok, init_repo, twin, write_file};
use git_core::stash::StashOptions;

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// The stash's work-tree entry for `path`: `<mode> <blob>`.
fn stashed(dir: &Path, path: &str) -> String {
    git_out(dir, &["ls-tree", "stash@{0}", path])
        .split('\t')
        .next()
        .unwrap()
        .replace(" blob ", " ")
}

fn stash_file(path: &str) -> StashOptions {
    StashOptions {
        paths: vec![path.to_string()],
        ..StashOptions::default()
    }
}

/// `a.txt` and `f` (100644) committed, `core.filemode` off, `+x` staged for `f` with `git
/// update-index --chmod=+x`, then `f` edited.
fn exec_bit_staged() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    write_file(d, "f", "one\n");
    git_ok(d, &["add", "a.txt", "f"]);
    git_ok(d, &["commit", "-q", "-m", "one"]);
    git_ok(d, &["config", "core.filemode", "false"]);
    git_ok(d, &["update-index", "--chmod=+x", "f"]);
    write_file(d, "f", "two\n");
    assert_eq!(
        git_out(d, &["ls-files", "-s", "f"]).split(' ').next(),
        Some("100755")
    );
    drop(repo);
    let repo = git2::Repository::open(d).unwrap();
    (dir, repo)
}

#[test]
fn stash_file_records_the_staged_exec_bit_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = exec_bit_staged();
    let d = dir.path();
    let (twin_dir, _twin) = twin(d);
    git_ok(twin_dir.path(), &["stash", "push", "-q", "--", "f"]);

    git_core::stash::save_stash(&mut repo, &stash_file("f")).unwrap();

    assert!(stashed(twin_dir.path(), "f").starts_with("100755 "));
    assert_eq!(stashed(d, "f"), stashed(twin_dir.path(), "f"));
}

/// Pop with "Restore staged changes" brings back the staged `+x` and the edit, nothing more, as
/// `git stash pop --index` does.
#[test]
fn popping_that_stash_with_the_index_restores_the_exec_bit_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = exec_bit_staged();
    let d = dir.path();
    let (twin_dir, _twin) = twin(d);
    let t = twin_dir.path();
    git_ok(t, &["stash", "push", "-q", "--", "f"]);
    git_ok(t, &["stash", "pop", "-q", "--index"]);
    git_core::stash::save_stash(&mut repo, &stash_file("f")).unwrap();

    git_core::stash::pop_stash(&mut repo, 0, None, true).unwrap();

    assert_eq!(
        git_out(d, &["ls-files", "-s", "f"]),
        git_out(t, &["ls-files", "-s", "f"])
    );
    assert_eq!(
        git_out(d, &["status", "--porcelain"]),
        git_out(t, &["status", "--porcelain"])
    );
    assert_eq!(std::fs::read(d.join("f")).unwrap(), b"two\n");
}

/// `a.txt` and the regular file `f` committed, `core.symlinks` off, then a link staged at `f`
/// with `git update-index --cacheinfo 120000,…` (target `t`) and `u` written into `f`.
fn link_staged_over_a_file() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    write_file(d, "f", "one\n");
    git_ok(d, &["add", "a.txt", "f"]);
    git_ok(d, &["commit", "-q", "-m", "one"]);
    git_ok(d, &["config", "core.symlinks", "false"]);
    let target = repo.blob(b"t").unwrap().to_string();
    git_ok(
        d,
        &["update-index", "--cacheinfo", &format!("120000,{target},f")],
    );
    write_file(d, "f", "u");
    drop(repo);
    let repo = git2::Repository::open(d).unwrap();
    (dir, repo)
}

#[test]
fn stash_file_records_a_staged_link_kept_as_a_file_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = link_staged_over_a_file();
    let d = dir.path();
    let (twin_dir, _twin) = twin(d);
    git_ok(twin_dir.path(), &["stash", "push", "-q", "--", "f"]);

    git_core::stash::save_stash(&mut repo, &stash_file("f")).unwrap();

    assert!(stashed(twin_dir.path(), "f").starts_with("120000 "));
    assert_eq!(stashed(d, "f"), stashed(twin_dir.path(), "f"));
}

/// Stash all takes the path-limited route for a link kept as a file (#802) and records it the
/// same way.
#[test]
fn stash_all_records_a_staged_link_kept_as_a_file_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = link_staged_over_a_file();
    let d = dir.path();
    let (twin_dir, _twin) = twin(d);
    git_ok(twin_dir.path(), &["stash", "push", "-q"]);

    git_core::stash::save_stash(&mut repo, &StashOptions::default()).unwrap();

    assert!(stashed(twin_dir.path(), "f").starts_with("120000 "));
    assert_eq!(stashed(d, "f"), stashed(twin_dir.path(), "f"));
}
