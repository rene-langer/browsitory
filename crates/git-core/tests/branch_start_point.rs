//! A remote branch's short name `<remote>/<branch>` is resolved in git's DWIM order, so a tag or
//! local branch of that name wins; the frontend passes the full ref name (#1331).

mod common;

use common::{commit_all, init_repo, write_file};
use test_support::git;

/// A repository whose `refs/remotes/origin/feature` is at the second commit and whose
/// `ref_name` (a tag or local branch spelled `origin/feature`) is at the first.
fn ambiguous_remote_branch(
    ref_name: &str,
) -> (tempfile::TempDir, git2::Repository, git2::Oid, git2::Oid) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "one");
    commit_all(&repo, "first");
    let first = repo.head().unwrap().target().unwrap();
    write_file(dir.path(), "file.txt", "two");
    commit_all(&repo, "second");
    let second = repo.head().unwrap().target().unwrap();
    repo.reference("refs/remotes/origin/feature", second, false, "test")
        .unwrap();
    repo.reference(ref_name, first, false, "test").unwrap();
    (dir, repo, first, second)
}

fn tip(repo: &git2::Repository, branch: &str) -> git2::Oid {
    repo.find_branch(branch, git2::BranchType::Local)
        .unwrap()
        .get()
        .target()
        .unwrap()
}

fn rev_parse(dir: &std::path::Path, rev: &str) -> (String, String) {
    let output = git(dir, &["rev-parse", rev]);
    assert!(output.status.success(), "{output:?}");
    (
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn the_full_remote_ref_name_wins_over_a_tag_of_the_short_name_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    for ref_name in ["refs/tags/origin/feature", "refs/heads/origin/feature"] {
        let (dir, repo, first, second) = ambiguous_remote_branch(ref_name);

        git_core::branch::create_branch_only(&repo, "full", "refs/remotes/origin/feature").unwrap();
        git_core::branch::create_branch_only(&repo, "short", "origin/feature").unwrap();

        assert_eq!(tip(&repo, "full"), second, "{ref_name}");
        assert_eq!(tip(&repo, "short"), first, "{ref_name}");
        let (full, _) = rev_parse(dir.path(), "refs/remotes/origin/feature");
        assert_eq!(full, second.to_string(), "{ref_name}");
        let (short, warning) = rev_parse(dir.path(), "origin/feature");
        assert_eq!(short, first.to_string(), "{ref_name}");
        assert!(warning.contains("ambiguous"), "{ref_name}: {warning}");
    }
}
