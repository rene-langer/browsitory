//! #1472: a partial clone (`git clone --filter`) opens, and `head_info` says it is one, so the
//! app can say that objects it hasn't downloaded can't be read. git marks one with
//! `remote.<name>.promisor`; the repositories come from the git CLI.

mod common;

use std::path::{Path, PathBuf};

use git_core::repo::{head_info, open};
use tempfile::TempDir;

/// Runs `git <args>` in `dir`; panics when it fails.
fn run(dir: &Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository `src` with two commits of `a.txt`, which serves filtered clones.
fn source(root: &Path) -> PathBuf {
    let src = root.join("src");
    std::fs::create_dir(&src).unwrap();
    run(&src, &["init", "-q", "-b", "main"]);
    for text in ["one\n", "two\n"] {
        std::fs::write(src.join("a.txt"), text).unwrap();
        run(&src, &["add", "a.txt"]);
        run(
            &src,
            &[
                "-c",
                "user.name=Test User",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-q",
                "-m",
                text.trim(),
            ],
        );
    }
    run(&src, &["config", "uploadpack.allowFilter", "true"]);
    src
}

fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

#[test]
fn a_blobless_clone_opens_and_is_reported_as_partial() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = TempDir::new().unwrap();
    let src = source(root.path());
    run(
        root.path(),
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            &file_url(&src),
            "clone",
        ],
    );

    let repo = open(&root.path().join("clone")).unwrap();
    assert!(head_info(&repo).unwrap().partial_clone);
}

#[test]
fn a_promisor_remote_of_any_name_makes_a_partial_clone() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = TempDir::new().unwrap();
    let src = source(root.path());
    run(
        root.path(),
        &[
            "clone",
            "-q",
            "--filter=tree:0",
            "--origin",
            "upstream",
            &file_url(&src),
            "clone",
        ],
    );

    let repo = open(&root.path().join("clone")).unwrap();
    assert!(head_info(&repo).unwrap().partial_clone);
}

#[test]
fn a_full_clone_is_not_partial() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = TempDir::new().unwrap();
    let src = source(root.path());
    run(root.path(), &["clone", "-q", &file_url(&src), "clone"]);
    let clone = root.path().join("clone");

    let repo = open(&clone).unwrap();
    assert!(!head_info(&repo).unwrap().partial_clone);

    // `promisor = false` is no promisor, as in git.
    run(&clone, &["config", "remote.origin.promisor", "false"]);
    let repo = open(&clone).unwrap();
    assert!(!head_info(&repo).unwrap().partial_clone);
}

#[test]
fn an_unborn_partial_clone_is_reported_too() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = TempDir::new().unwrap();
    run(root.path(), &["init", "-q", "repo"]);
    let repo_dir = root.path().join("repo");
    run(
        &repo_dir,
        &["remote", "add", "origin", "https://example.invalid/r.git"],
    );
    run(&repo_dir, &["config", "remote.origin.promisor", "true"]);

    let repo = open(&repo_dir).unwrap();
    assert!(head_info(&repo).unwrap().partial_clone);
}
