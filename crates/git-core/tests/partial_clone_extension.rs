//! #1472: older git marked a partial clone with `extensions.partialClone = <remote>`, which
//! libgit2 doesn't know and so refused to open. The app lets libgit2 accept it. One test in its
//! own binary, because the setting is process-wide.

mod common;

use git_core::repo::{configure_libgit2, head_info, open};

/// Runs `git <args>` in `dir`; panics when it fails.
fn run(dir: &std::path::Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn configure_libgit2_opens_a_partial_clone_marked_by_the_extension() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(dir.path(), &["init", "-q", "repo"]);
    let repo_dir = dir.path().join("repo");
    run(
        &repo_dir,
        &["remote", "add", "origin", "https://example.invalid/r.git"],
    );
    run(&repo_dir, &["config", "core.repositoryformatversion", "1"]);
    run(&repo_dir, &["config", "extensions.partialClone", "origin"]);
    // git reads it.
    run(&repo_dir, &["status"]);

    configure_libgit2();

    let repo = open(&repo_dir).unwrap();
    assert!(head_info(&repo).unwrap().partial_clone);
}
