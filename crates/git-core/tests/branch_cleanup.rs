//! Clean up branches (#1318): branches whose upstream is gone (`[gone]` in `git branch -vv`),
//! branches merged into the default branch (`git branch --merged`), and their batch delete.
//! Also each branch tip's committer time, for sorting the Branches section (#1317).

mod common;

use std::path::{Path, PathBuf};

use git_core::branch::{
    branch_cleanup, branch_tip_times, delete_branches, list_branches, BranchError,
};
use test_support::git;

fn run(dir: &Path, args: &[&str]) -> String {
    let mut full = vec![
        "-c",
        "user.name=Test User",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgSign=false",
        "-c",
        "init.defaultBranch=main",
    ];
    full.extend_from_slice(args);
    let output = git(dir, &full);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

/// `parent/origin` with `main` (two commits) and the branches `merged` (at the first commit),
/// `same` (at main), `kept` and `gone-merged` (at the first commit) and `gone-squashed` and
/// `ahead` (a commit of their own each), cloned to `parent/clone` with a tracking branch for
/// each. Returns the clone's path.
fn cloned() -> (tempfile::TempDir, PathBuf) {
    let parent = tempfile::TempDir::new().unwrap();
    let origin = parent.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    run(&origin, &["init", "-q"]);
    run(&origin, &["commit", "-q", "--allow-empty", "-m", "one"]);
    for branch in ["merged", "kept", "gone-merged"] {
        run(&origin, &["branch", branch]);
    }
    run(&origin, &["commit", "-q", "--allow-empty", "-m", "two"]);
    run(&origin, &["branch", "same"]);
    for branch in ["gone-squashed", "ahead"] {
        run(&origin, &["switch", "-q", "-c", branch]);
        run(&origin, &["commit", "-q", "--allow-empty", "-m", branch]);
        run(&origin, &["switch", "-q", "main"]);
    }
    run(parent.path(), &["clone", "-q", "origin", "clone"]);
    let clone = parent.path().join("clone");
    for branch in [
        "merged",
        "same",
        "kept",
        "gone-merged",
        "gone-squashed",
        "ahead",
    ] {
        run(
            &clone,
            &[
                "branch",
                "-q",
                "--track",
                branch,
                &format!("origin/{branch}"),
            ],
        );
    }
    run(&clone, &["branch", "local-only", "HEAD~1"]);
    // The squash-merged and merged branches' remote branches are deleted, then pruned.
    for branch in ["gone-merged", "gone-squashed"] {
        run(&origin, &["branch", "-q", "-D", branch]);
    }
    run(&clone, &["fetch", "-q", "--prune"]);
    (parent, clone)
}

/// `git for-each-ref`'s `[gone]` branches: what `git branch -vv` marks.
fn git_gone(dir: &Path) -> Vec<String> {
    let out = run(
        dir,
        &[
            "for-each-ref",
            "--format=%(refname:short) %(upstream:track)",
            "refs/heads",
        ],
    );
    lines(&out)
        .into_iter()
        .filter_map(|line| line.strip_suffix(" [gone]").map(str::to_string))
        .collect()
}

#[test]
fn a_branch_whose_remote_branch_was_pruned_is_marked_gone_as_git_marks_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    let repo = git2::Repository::open(&clone).unwrap();

    let branches = list_branches(&repo).unwrap();

    let gone: Vec<String> = branches
        .iter()
        .filter(|branch| branch.upstream_gone)
        .map(|branch| branch.name.clone())
        .collect();
    assert_eq!(gone, vec!["gone-merged", "gone-squashed"]);
    assert_eq!(gone, git_gone(&clone));
    let squashed = branches.iter().find(|b| b.name == "gone-squashed").unwrap();
    assert_eq!(squashed.upstream.as_deref(), Some("origin/gone-squashed"));
    let local_only = branches.iter().find(|b| b.name == "local-only").unwrap();
    assert!(!local_only.upstream_gone);
}

/// An upstream in this repository (`branch.<name>.remote = .`) is gone when that local branch
/// is.
#[test]
fn a_local_upstream_is_gone_once_its_branch_is_deleted_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    run(&clone, &["branch", "base"]);
    run(&clone, &["branch", "-q", "--track", "follows-base", "base"]);
    run(&clone, &["branch", "-q", "--track", "follows-main", "main"]);
    run(&clone, &["branch", "-q", "-D", "base"]);
    let repo = git2::Repository::open(&clone).unwrap();

    let branches = list_branches(&repo).unwrap();

    let gone = |name: &str| {
        branches
            .iter()
            .find(|b| b.name == name)
            .unwrap()
            .upstream_gone
    };
    assert!(gone("follows-base"));
    assert!(!gone("follows-main"));
    assert!(git_gone(&clone).contains(&"follows-base".to_string()));
    assert!(!git_gone(&clone).contains(&"follows-main".to_string()));
}

#[test]
fn the_default_target_is_the_remote_head_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    let repo = git2::Repository::open(&clone).unwrap();

    let cleanup = branch_cleanup(&repo, None).unwrap();

    assert_eq!(cleanup.target.as_deref(), Some("refs/remotes/origin/main"));
    assert!(cleanup
        .targets
        .contains(&"refs/remotes/origin/main".to_string()));
    assert!(cleanup.targets.contains(&"refs/heads/kept".to_string()));
}

/// The merged group is `git branch --merged <target>` without the current branch, the default
/// branch and the target; a gone branch that is merged is listed there, not in the gone group.
#[test]
fn merged_branches_are_those_git_lists_as_merged_less_the_protected_ones() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    run(&clone, &["switch", "-q", "same"]);
    let repo = git2::Repository::open(&clone).unwrap();

    let cleanup = branch_cleanup(&repo, None).unwrap();

    let git_merged = lines(&run(
        &clone,
        &[
            "branch",
            "--format=%(refname:short)",
            "--merged",
            "refs/remotes/origin/main",
        ],
    ));
    let expected: Vec<String> = git_merged
        .into_iter()
        .filter(|name| name != "same" && name != "main")
        .collect();
    assert_eq!(
        expected,
        vec!["gone-merged", "kept", "local-only", "merged"]
    );
    assert_eq!(cleanup.merged, expected);
    let gone: Vec<(&str, usize)> = cleanup
        .gone
        .iter()
        .map(|branch| (branch.name.as_str(), branch.commits_only))
        .collect();
    assert_eq!(gone, vec![("gone-squashed", 1)]);
    assert_eq!(cleanup.gone[0].upstream, "origin/gone-squashed");
}

/// A branch checked out in another worktree is never offered.
#[test]
fn a_branch_checked_out_in_another_worktree_is_not_offered() {
    if !test_support::require_tool("git") {
        return;
    }
    let (parent, clone) = cloned();
    run(&clone, &["worktree", "add", "-q", "../wt", "merged"]);
    run(
        &clone,
        &["worktree", "add", "-q", "../wt2", "gone-squashed"],
    );
    let repo = git2::Repository::open(&clone).unwrap();

    let cleanup = branch_cleanup(&repo, None).unwrap();

    assert!(!cleanup.merged.contains(&"merged".to_string()));
    assert!(cleanup.gone.is_empty(), "{:?}", cleanup.gone);
    assert!(parent.path().join("wt").is_dir());
}

#[test]
fn another_target_lists_the_branches_merged_into_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    let repo = git2::Repository::open(&clone).unwrap();

    let cleanup = branch_cleanup(&repo, Some("refs/heads/ahead")).unwrap();

    let git_merged = lines(&run(
        &clone,
        &["branch", "--format=%(refname:short)", "--merged", "ahead"],
    ));
    let expected: Vec<String> = git_merged
        .into_iter()
        .filter(|name| name != "main" && name != "ahead")
        .collect();
    assert_eq!(cleanup.target.as_deref(), Some("refs/heads/ahead"));
    assert_eq!(cleanup.merged, expected);
    assert!(!cleanup.merged.contains(&"main".to_string()));
}

/// Without a remote HEAD: `init.defaultBranch` when that branch exists, else `main`, else
/// `master`.
#[test]
fn without_a_remote_the_default_target_is_the_configured_default_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(dir.path(), &["init", "-q", "-b", "master"]);
    run(dir.path(), &["commit", "-q", "--allow-empty", "-m", "one"]);
    run(dir.path(), &["branch", "trunk"]);
    run(dir.path(), &["branch", "topic"]);
    let repo = git2::Repository::open(dir.path()).unwrap();

    let cleanup = branch_cleanup(&repo, None).unwrap();
    assert_eq!(cleanup.target.as_deref(), Some("refs/heads/master"));
    assert_eq!(cleanup.merged, vec!["topic", "trunk"]);

    run(dir.path(), &["config", "init.defaultBranch", "trunk"]);
    let repo = git2::Repository::open(dir.path()).unwrap();
    let cleanup = branch_cleanup(&repo, None).unwrap();
    assert_eq!(cleanup.target.as_deref(), Some("refs/heads/trunk"));
    // `master` is the current branch, `trunk` the default one.
    assert_eq!(cleanup.merged, vec!["topic"]);
}

#[test]
fn delete_branches_deletes_every_branch_named() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    let repo = git2::Repository::open(&clone).unwrap();

    delete_branches(&repo, &["merged".to_string(), "gone-squashed".to_string()]).unwrap();

    let names = lines(&run(&clone, &["branch", "--format=%(refname:short)"]));
    assert!(!names.contains(&"merged".to_string()));
    assert!(!names.contains(&"gone-squashed".to_string()));
    assert!(names.contains(&"kept".to_string()));
    // As `git branch -D`: the branch's settings go too.
    let config = git(&clone, &["config", "--get", "branch.merged.remote"]);
    assert!(!config.status.success(), "{config:?}");
}

/// The current branch, a branch checked out in another worktree and the default branch stop the
/// whole batch: nothing is deleted.
#[test]
fn delete_branches_refuses_a_protected_branch_and_deletes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    run(&clone, &["switch", "-q", "kept"]);
    run(&clone, &["worktree", "add", "-q", "../wt", "ahead"]);
    let repo = git2::Repository::open(&clone).unwrap();

    for protected in ["kept", "ahead", "main"] {
        let names = vec!["merged".to_string(), protected.to_string()];

        let result = delete_branches(&repo, &names);

        match result {
            Err(BranchError::Protected { name, .. }) => assert_eq!(name, protected),
            other => panic!("{protected}: expected Protected, got {other:?}"),
        }
        let left = lines(&run(&clone, &["branch", "--format=%(refname:short)"]));
        assert!(left.contains(&"merged".to_string()), "{protected}");
        assert!(left.contains(&protected.to_string()), "{protected}");
    }
}

#[test]
fn the_protected_branch_messages_say_why() {
    let cases = [
        (
            BranchError::Protected {
                name: "main".to_string(),
                reason: git_core::branch::Protection::Default,
            },
            "main wasn't deleted: it is the default branch. Nothing was deleted.",
        ),
        (
            BranchError::Protected {
                name: "topic".to_string(),
                reason: git_core::branch::Protection::Current,
            },
            "topic wasn't deleted: it is the current branch. Nothing was deleted.",
        ),
        (
            BranchError::Protected {
                name: "topic".to_string(),
                reason: git_core::branch::Protection::Elsewhere,
            },
            "topic wasn't deleted: another worktree uses it. Nothing was deleted.",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn tip_times_are_the_committer_dates_git_reports() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    let repo = git2::Repository::open(&clone).unwrap();

    let mut times: Vec<String> = branch_tip_times(&repo)
        .unwrap()
        .into_iter()
        .map(|tip| format!("{} {}", tip.ref_name, tip.time))
        .collect();
    times.sort();

    let mut expected = lines(&run(
        &clone,
        &[
            "for-each-ref",
            "--format=%(refname) %(committerdate:unix)",
            "refs/heads",
            "refs/remotes",
        ],
    ));
    // `refs/remotes/origin/HEAD` is a link to a branch listed on its own.
    expected.retain(|line| !line.starts_with("refs/remotes/origin/HEAD "));
    expected.sort();
    assert!(expected.len() > 10, "{expected:?}");
    assert_eq!(times, expected);
}

/// With several remotes, `origin`'s HEAD branch is the default one, whatever order the remotes
/// are configured in.
#[test]
fn origin_head_is_the_default_target_among_several_remotes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_parent, clone) = cloned();
    // Configured before `origin`, so the config order alone would pick it.
    let config = clone.join(".git").join("config");
    let text = std::fs::read_to_string(&config).unwrap();
    let origin_url = lines(&run(&clone, &["remote", "get-url", "origin"])).remove(0);
    std::fs::write(
        &config,
        format!("[remote \"aaa\"]\n\turl = {origin_url}\n\tfetch = +refs/heads/*:refs/remotes/aaa/*\n{text}"),
    )
    .unwrap();
    run(&clone, &["fetch", "-q", "aaa"]);
    run(&clone, &["remote", "set-head", "aaa", "ahead"]);
    assert_eq!(lines(&run(&clone, &["remote"])), vec!["aaa", "origin"]);
    let repo = git2::Repository::open(&clone).unwrap();

    let cleanup = branch_cleanup(&repo, None).unwrap();

    assert_eq!(cleanup.target.as_deref(), Some("refs/remotes/origin/main"));
    assert!(cleanup
        .targets
        .contains(&"refs/remotes/aaa/ahead".to_string()));
}
