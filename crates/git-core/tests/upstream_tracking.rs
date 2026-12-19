//! A branch's upstream tracking ref found as git finds it (#1407): through the remote's fetch
//! refspecs (`remote.c` `remote_find_tracking`), or the local branch itself for
//! `branch.<name>.remote = .`; never assumed at `refs/remotes/<remote>/<branch>`. Compared with
//! `git branch -vv`, `git for-each-ref --format=%(upstream:track)` and `git pull`.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::branch::{branch_cleanup, list_branches, BranchInfo};
use git_core::remote::{current_upstream, pull_after_fetch, PullOutcome};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn branch<'a>(branches: &'a [BranchInfo], name: &str) -> &'a BranchInfo {
    branches
        .iter()
        .find(|branch| branch.name == name)
        .unwrap_or_else(|| panic!("no branch {name}: {branches:?}"))
}

/// git's `%(upstream:track)` for `branch`: `[behind 1]`, `[ahead 1, behind 1]`, `[gone]` or "".
fn track(dir: &Path, branch: &str) -> String {
    git_out(
        dir,
        &[
            "for-each-ref",
            "--format=%(upstream:track)",
            &format!("refs/heads/{branch}"),
        ],
    )
    .trim()
    .to_string()
}

/// `up` with `main` and `feature` (one commit, `i`); `loc` with remote `origin` = `up` whose
/// fetch refspec stores its branches under `refs/remotes/mirror/`, `feature` checked out
/// tracking `origin`'s `feature`; then `up`'s `feature` moved one commit ahead (`i2`) and
/// fetched. Returns the folder holding both, and `loc`.
fn mirror_refspec() -> (tempfile::TempDir, Repository) {
    let root = tempfile::TempDir::new().unwrap();
    let up = root.path().join("up");
    let loc = root.path().join("loc");
    git(root.path(), &["init", "-q", "-b", "main", "up"]);
    git(root.path(), &["init", "-q", "-b", "main", "loc"]);
    for dir in [&up, &loc] {
        git(dir, &["config", "user.name", "Test User"]);
        git(dir, &["config", "user.email", "test@example.com"]);
        git(dir, &["config", "commit.gpgSign", "false"]);
        git(dir, &["config", "maintenance.auto", "false"]);
    }
    git(&up, &["commit", "-q", "--allow-empty", "-m", "i"]);
    git(&up, &["branch", "feature"]);
    // Absolute, so a twin copied elsewhere fetches from it too.
    git(&loc, &["remote", "add", "origin", up.to_str().unwrap()]);
    git(
        &loc,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/mirror/*",
        ],
    );
    git(&loc, &["fetch", "-q"]);
    git(
        &loc,
        &["switch", "-q", "-c", "feature", "--track", "mirror/feature"],
    );
    git(&up, &["commit", "-q", "--allow-empty", "-m", "i2"]);
    git(&up, &["branch", "-f", "feature", "main"]);
    git(&loc, &["fetch", "-q"]);
    let repo = Repository::open(&loc).unwrap();
    (root, repo)
}

/// `r` with `main` and `feature` tracking the local `main` (`git branch --track`): one commit
/// on each since they forked, `feature` checked out.
fn local_upstream() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "i"]);
    git(path, &["branch", "--track", "feature", "main"]);
    git(path, &["switch", "-q", "feature"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "f"]);
    git(path, &["switch", "-q", "main"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "m"]);
    git(path, &["switch", "-q", "feature"]);
    (dir, repo)
}

#[test]
fn a_custom_fetch_refspec_gives_the_ahead_behind_git_shows_and_no_gone() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, repo) = mirror_refspec();
    let loc = root.path().join("loc");

    let branches = list_branches(&repo).unwrap();
    let upstream = current_upstream(&repo).unwrap().unwrap();

    assert_eq!(track(&loc, "feature"), "[behind 1]", "git");
    let feature = branch(&branches, "feature");
    assert_eq!((feature.ahead, feature.behind), (Some(0), Some(1)));
    assert!(!feature.upstream_gone);
    assert_eq!((upstream.ahead, upstream.behind), (Some(0), Some(1)));
}

#[test]
fn branch_cleanup_does_not_offer_a_branch_whose_refspec_mapped_upstream_exists() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, repo) = mirror_refspec();
    let loc = root.path().join("loc");
    // Not merged anywhere, so only a gone upstream would put it in the cleanup.
    git(&loc, &["commit", "-q", "--allow-empty", "-m", "local"]);
    git(&loc, &["switch", "-q", "main"]);

    let cleanup = branch_cleanup(&repo, None).unwrap();

    assert!(cleanup.merged.is_empty(), "{cleanup:?}");
    assert!(
        cleanup.gone.iter().all(|gone| gone.name != "feature"),
        "{cleanup:?}"
    );
}

#[test]
fn pull_through_a_custom_fetch_refspec_fast_forwards_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, repo) = mirror_refspec();
    let loc = root.path().join("loc");
    let (twin_dir, twin) = common::twin(&loc);

    let outcome = pull_after_fetch(&repo, "origin", "feature").unwrap();
    git(twin_dir.path(), &["pull", "-q"]);

    assert_eq!(
        outcome,
        PullOutcome::FastForwarded {
            upstream_ref: "refs/remotes/mirror/feature".to_string()
        }
    );
    assert_eq!(common::head_id(&repo), common::head_id(&twin));
}

#[test]
fn a_local_upstream_gives_the_ahead_behind_git_shows() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = local_upstream();

    let branches = list_branches(&repo).unwrap();
    let upstream = current_upstream(&repo).unwrap().unwrap();

    assert_eq!(track(dir.path(), "feature"), "[ahead 1, behind 1]", "git");
    let feature = branch(&branches, "feature");
    assert_eq!((feature.ahead, feature.behind), (Some(1), Some(1)));
    assert!(!feature.upstream_gone);
    assert_eq!((upstream.ahead, upstream.behind), (Some(1), Some(1)));
}

#[test]
fn pull_from_a_local_upstream_reconciles_with_the_local_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = local_upstream();

    let outcome = pull_after_fetch(&repo, ".", "main").unwrap();

    assert_eq!(
        outcome,
        PullOutcome::Diverged {
            upstream_ref: "refs/heads/main".to_string()
        }
    );
}

#[test]
fn pull_from_a_local_upstream_behind_it_fast_forwards_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "i"]);
    git(path, &["branch", "--track", "feature", "main"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "m"]);
    git(path, &["switch", "-q", "feature"]);
    let (twin_dir, twin) = common::twin(path);

    let outcome = pull_after_fetch(&repo, ".", "main").unwrap();
    git(twin_dir.path(), &["pull", "-q"]);

    assert_eq!(
        outcome,
        PullOutcome::FastForwarded {
            upstream_ref: "refs/heads/main".to_string()
        }
    );
    assert_eq!(common::head_id(&repo), common::head_id(&twin));
}

/// A merge ref no fetch refspec of the remote maps has no upstream tracking ref: git shows no
/// `[gone]`; Browsitory shows no counts and offers no cleanup. Pull reads such an upstream from
/// `FETCH_HEAD`, as `git pull` does (#1413, `tests/pull_fetch_head.rs`); without a `FETCH_HEAD`
/// entry for it (nothing fetched it) it refuses, saying why in words, not with libgit2's
/// "reference not found".
#[test]
fn an_upstream_no_refspec_maps_is_not_gone_and_pull_says_why() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, repo) = mirror_refspec();
    let loc = root.path().join("loc");
    git(
        &loc,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/main:refs/remotes/mirror/main",
        ],
    );
    std::fs::remove_file(loc.join(".git").join("FETCH_HEAD")).unwrap();

    let branches = list_branches(&repo).unwrap();
    let error = pull_after_fetch(&repo, "origin", "feature").unwrap_err();

    assert_eq!(track(&loc, "feature"), "", "git");
    let feature = branch(&branches, "feature");
    assert!(!feature.upstream_gone);
    assert_eq!((feature.ahead, feature.behind), (None, None));
    assert!(
        error
            .to_string()
            .contains("isn't stored as a remote-tracking branch"),
        "{error}"
    );
}

/// git's `%(upstream:short)` for `branch`: the tracking ref's short name (#1412).
fn upstream_short(dir: &Path, branch: &str) -> String {
    git_out(
        dir,
        &[
            "for-each-ref",
            "--format=%(upstream:short)",
            &format!("refs/heads/{branch}"),
        ],
    )
    .trim()
    .to_string()
}

#[test]
fn a_local_upstream_is_named_by_the_local_branch_as_git_names_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = local_upstream();

    let branches = list_branches(&repo).unwrap();
    let upstream = current_upstream(&repo).unwrap().unwrap();

    assert_eq!(upstream_short(dir.path(), "feature"), "main", "git");
    assert_eq!(upstream.tracking_name.as_deref(), Some("main"));
    assert_eq!(
        branch(&branches, "feature").tracking_name.as_deref(),
        Some("main")
    );
    assert_eq!(branch(&branches, "main").tracking_name, None);
}

#[test]
fn an_upstream_stored_by_a_custom_refspec_is_named_by_its_tracking_ref_as_git_names_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, repo) = mirror_refspec();
    let loc = root.path().join("loc");

    let branches = list_branches(&repo).unwrap();
    let upstream = current_upstream(&repo).unwrap().unwrap();

    assert_eq!(upstream_short(&loc, "feature"), "mirror/feature", "git");
    assert_eq!(upstream.tracking_name.as_deref(), Some("mirror/feature"));
    assert_eq!(
        branch(&branches, "feature").tracking_name.as_deref(),
        Some("mirror/feature")
    );
}

#[test]
fn an_upstream_no_refspec_maps_has_no_tracking_name() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, repo) = mirror_refspec();
    let loc = root.path().join("loc");
    git(&loc, &["config", "branch.feature.merge", "refs/tags/x"]);

    let upstream = current_upstream(&repo).unwrap().unwrap();

    assert_eq!(upstream_short(&loc, "feature"), "", "git");
    assert_eq!(upstream.tracking_name, None);
}

/// `branch` as git's `%(upstream:short) %(upstream:track)` shows it.
fn shown(branch: &BranchInfo) -> String {
    let track = match (branch.upstream_gone, branch.ahead, branch.behind) {
        (true, _, _) => "[gone]".to_string(),
        (false, Some(ahead), Some(behind)) if ahead > 0 && behind > 0 => {
            format!("[ahead {ahead}, behind {behind}]")
        }
        (false, Some(ahead), Some(_)) if ahead > 0 => format!("[ahead {ahead}]"),
        (false, Some(_), Some(behind)) if behind > 0 => format!("[behind {behind}]"),
        _ => String::new(),
    };
    format!(
        "{} {track}",
        branch.tracking_name.as_deref().unwrap_or_default()
    )
    .trim()
    .to_string()
}

#[test]
fn branches_tracking_several_remotes_in_one_list_show_what_git_shows() {
    if !test_support::require_tool("git") {
        return;
    }
    // Each remote is looked up once for the whole list (#1495): branches of different remotes,
    // listed in turn, must still each get their own remote's refspecs.
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "i"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "j"]);
    git(
        path,
        &["remote", "add", "origin", "https://example.invalid/o.git"],
    );
    git(
        path,
        &["remote", "add", "mirror", "https://example.invalid/m.git"],
    );
    git(
        path,
        &[
            "config",
            "remote.mirror.fetch",
            "+refs/heads/*:refs/remotes/copy/*",
        ],
    );
    git(path, &["update-ref", "refs/remotes/origin/a", "HEAD"]);
    git(path, &["update-ref", "refs/remotes/copy/b", "HEAD~1"]);
    git(path, &["update-ref", "refs/remotes/copy/a2", "HEAD~1"]);
    for (name, start, remote, merge) in [
        ("a", "HEAD~1", "origin", "refs/heads/a"),
        ("b", "HEAD", "mirror", "refs/heads/b"),
        ("a2", "HEAD", "origin", "refs/heads/gone"),
        ("c", "HEAD~1", ".", "refs/heads/main"),
        ("t", "HEAD", "origin", "refs/tags/x"),
        ("b2", "HEAD", "mirror", "refs/heads/a2"),
    ] {
        git(path, &["branch", name, start]);
        git(path, &["config", &format!("branch.{name}.remote"), remote]);
        git(path, &["config", &format!("branch.{name}.merge"), merge]);
    }

    let branches = list_branches(&repo).unwrap();

    for name in ["a", "b", "a2", "c", "t", "b2", "main"] {
        let git_shows = git_out(
            path,
            &[
                "for-each-ref",
                "--format=%(upstream:short) %(upstream:track)",
                &format!("refs/heads/{name}"),
            ],
        );
        assert_eq!(
            shown(branch(&branches, name)),
            git_shows.trim(),
            "branch {name}"
        );
    }
}
