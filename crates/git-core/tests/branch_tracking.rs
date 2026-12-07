//! A new branch's upstream follows `branch.autoSetupMerge` and `branch.autoSetupRebase` as in
//! git's `setup_tracking` (#1359): Create branch is compared with `git branch <name> <start>`,
//! Create and switch with `git switch -c <name> <start>`, each in its own clone of the same
//! repository, by the `branch.<name>.*` settings they leave.

mod common;

use std::path::Path;

use common::{commit_all, init_repo, write_file};
use test_support::git;

/// A repository with `main` and `feature`, and a clone of it (`origin`) whose `main` tracks
/// `origin/main`.
fn clone_of_upstream(upstream: &Path) -> (tempfile::TempDir, git2::Repository) {
    let dir = tempfile::TempDir::new().unwrap();
    let output = git(
        dir.path(),
        &["clone", "-q", upstream.to_str().unwrap(), "clone"],
    );
    assert!(output.status.success(), "{output:?}");
    let path = dir.path().join("clone");
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("maintenance.auto", "false"),
    ] {
        let output = git(&path, &["config", key, value]);
        assert!(output.status.success(), "{output:?}");
    }
    let repo = git2::Repository::open(&path).unwrap();
    (dir, repo)
}

fn upstream() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "one\n");
    commit_all(&repo, "first");
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let main = repo.head().unwrap().shorthand().unwrap().to_string();
        if main != "main" {
            repo.branch("main", &head, true).unwrap();
            repo.set_head("refs/heads/main").unwrap();
        }
        repo.branch("feature", &head, false).unwrap();
    }
    (dir, repo)
}

/// `git config --get-regexp ^branch\.<name>\.` in `dir`, sorted.
fn branch_settings(dir: &Path, name: &str) -> Vec<String> {
    let pattern = format!("^branch\\.{}\\.", name.replace('.', "\\."));
    let output = git(dir, &["config", "--get-regexp", &pattern]);
    let mut lines: Vec<String> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    lines.sort();
    lines
}

#[derive(Clone, Copy)]
enum Create {
    /// Create branch: `git branch <name> <start>`.
    Only,
    /// Create and switch: `git switch -c <name> <start>`.
    AndSwitch,
}

/// The `branch.<name>.*` settings Browsitory and git leave after creating `name` at `start`
/// with `settings` in place.
fn both(
    settings: &[(&str, &str)],
    create: Create,
    name: &str,
    start: &str,
) -> (Vec<String>, Vec<String>) {
    let (_upstream_dir, upstream) = upstream();
    let upstream = upstream.workdir().unwrap();
    let (_ours_dir, ours) = clone_of_upstream(upstream);
    let (_theirs_dir, theirs) = clone_of_upstream(upstream);
    for repo in [&ours, &theirs] {
        for (key, value) in settings {
            let output = git(repo.workdir().unwrap(), &["config", key, value]);
            assert!(output.status.success(), "{output:?}");
        }
    }
    let start = match start {
        "<commit>" => ours.head().unwrap().target().unwrap().to_string(),
        start => start.to_string(),
    };
    match create {
        Create::Only => git_core::branch::create_branch_only(&ours, name, &start).unwrap(),
        Create::AndSwitch => git_core::branch::create_branch(&ours, name, &start).unwrap(),
    }
    let args: Vec<&str> = match create {
        Create::Only => vec!["branch", name, &start],
        Create::AndSwitch => vec!["switch", "-q", "-c", name, &start],
    };
    let output = git(theirs.workdir().unwrap(), &args);
    assert!(output.status.success(), "{output:?}");
    (
        branch_settings(ours.workdir().unwrap(), name),
        branch_settings(theirs.workdir().unwrap(), name),
    )
}

fn lines(expected: &[&str]) -> Vec<String> {
    expected.iter().map(|line| line.to_string()).collect()
}

#[test]
fn a_branch_from_a_remote_branch_tracks_it_by_default() {
    if !test_support::require_tool("git") {
        return;
    }
    let tracking = lines(&["branch.nb.merge refs/heads/main", "branch.nb.remote origin"]);
    for start in ["origin/main", "refs/remotes/origin/main"] {
        for create in [Create::Only, Create::AndSwitch] {
            let (ours, git) = both(&[], create, "nb", start);
            assert_eq!(ours, tracking, "{start}");
            assert_eq!(ours, git, "{start}");
        }
    }
}

#[test]
fn a_branch_from_a_local_branch_or_a_commit_tracks_nothing_by_default() {
    if !test_support::require_tool("git") {
        return;
    }
    for start in ["main", "HEAD", "<commit>"] {
        let (ours, git) = both(&[], Create::Only, "nb", start);
        assert_eq!(ours, Vec::<String>::new(), "{start}");
        assert_eq!(ours, git, "{start}");
    }
}

#[test]
fn auto_setup_merge_false_tracks_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    for create in [Create::Only, Create::AndSwitch] {
        let (ours, git) = both(
            &[("branch.autoSetupMerge", "false")],
            create,
            "nb",
            "refs/remotes/origin/feature",
        );
        assert_eq!(ours, Vec::<String>::new());
        assert_eq!(ours, git);
    }
}

#[test]
fn auto_setup_merge_always_tracks_a_local_branch_too() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, git) = both(
        &[("branch.autoSetupMerge", "always")],
        Create::Only,
        "nb",
        "main",
    );
    assert_eq!(
        ours,
        lines(&["branch.nb.merge refs/heads/main", "branch.nb.remote ."])
    );
    assert_eq!(ours, git);
    // HEAD is the current branch; a commit is no branch to track.
    for start in ["HEAD", "<commit>", "origin/feature"] {
        let (ours, git) = both(
            &[("branch.autoSetupMerge", "always")],
            Create::Only,
            "nb",
            start,
        );
        assert_eq!(ours, git, "{start}");
    }
}

#[test]
fn auto_setup_merge_inherit_copies_the_start_branch_s_upstream() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, git) = both(
        &[("branch.autoSetupMerge", "inherit")],
        Create::Only,
        "nb",
        "main",
    );
    assert_eq!(
        ours,
        lines(&["branch.nb.merge refs/heads/main", "branch.nb.remote origin"])
    );
    assert_eq!(ours, git);
    // A remote branch has no upstream to inherit.
    let (ours, git) = both(
        &[("branch.autoSetupMerge", "inherit")],
        Create::Only,
        "nb",
        "origin/feature",
    );
    assert_eq!(ours, Vec::<String>::new());
    assert_eq!(ours, git);
}

#[test]
fn auto_setup_merge_simple_tracks_only_a_remote_branch_of_the_same_name() {
    if !test_support::require_tool("git") {
        return;
    }
    let simple = [("branch.autoSetupMerge", "simple")];
    let (ours, git) = both(&simple, Create::AndSwitch, "feature", "origin/feature");
    assert_eq!(
        ours,
        lines(&[
            "branch.feature.merge refs/heads/feature",
            "branch.feature.remote origin"
        ])
    );
    assert_eq!(ours, git);
    let (ours, git) = both(&simple, Create::AndSwitch, "other", "origin/feature");
    assert_eq!(ours, Vec::<String>::new());
    assert_eq!(ours, git);
}

#[test]
fn auto_setup_rebase_writes_the_rebase_setting() {
    if !test_support::require_tool("git") {
        return;
    }
    for (rebase, merge, start, expect_rebase) in [
        ("always", "true", "origin/main", true),
        ("remote", "true", "origin/main", true),
        ("local", "true", "origin/main", false),
        ("never", "true", "origin/main", false),
        ("always", "always", "main", true),
        ("local", "always", "main", true),
        ("remote", "always", "main", false),
        // No upstream, no rebase setting.
        ("always", "false", "origin/main", false),
    ] {
        let settings = [
            ("branch.autoSetupRebase", rebase),
            ("branch.autoSetupMerge", merge),
        ];
        let (ours, git) = both(&settings, Create::Only, "nb", start);
        assert_eq!(
            ours.contains(&"branch.nb.rebase true".to_string()),
            expect_rebase,
            "autoSetupRebase={rebase} autoSetupMerge={merge} {start}: {ours:?}"
        );
        assert_eq!(
            ours, git,
            "autoSetupRebase={rebase} autoSetupMerge={merge} {start}"
        );
    }
}

#[test]
fn a_remote_branch_no_fetch_refspec_maps_is_not_tracked() {
    if !test_support::require_tool("git") {
        return;
    }
    // `refs/remotes/stray/x` belongs to no configured remote.
    let (_upstream_dir, upstream) = upstream();
    let (_dir, repo) = clone_of_upstream(upstream.workdir().unwrap());
    let head = repo.head().unwrap().target().unwrap();
    repo.reference("refs/remotes/stray/x", head, false, "test")
        .unwrap();
    git_core::branch::create_branch_only(&repo, "nb", "refs/remotes/stray/x").unwrap();
    let output = git(
        repo.workdir().unwrap(),
        &["branch", "nbg", "refs/remotes/stray/x"],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        branch_settings(repo.workdir().unwrap(), "nb"),
        Vec::<String>::new()
    );
    assert_eq!(
        branch_settings(repo.workdir().unwrap(), "nbg"),
        Vec::<String>::new()
    );
}

#[test]
fn a_remote_branch_only_a_push_refspec_maps_is_not_tracked_even_with_always() {
    if !test_support::require_tool("git") {
        return;
    }
    // `pusher` maps `refs/remotes/pusher/*` in a push refspec only; `stray` in none.
    let (_upstream_dir, upstream) = upstream();
    let (_dir, repo) = clone_of_upstream(upstream.workdir().unwrap());
    let dir = repo.workdir().unwrap().to_path_buf();
    for (key, value) in [
        ("remote.pusher.url", "https://example.com/pusher.git"),
        ("remote.pusher.push", "refs/heads/*:refs/remotes/pusher/*"),
        ("branch.autoSetupMerge", "always"),
    ] {
        let output = git(&dir, &["config", key, value]);
        assert!(output.status.success(), "{output:?}");
    }
    let head = repo.head().unwrap().target().unwrap();
    for (start, ours, theirs) in [
        ("refs/remotes/pusher/x", "nb1", "nbg1"),
        ("refs/remotes/stray/x", "nb2", "nbg2"),
    ] {
        repo.reference(start, head, false, "test").unwrap();
        git_core::branch::create_branch_only(&repo, ours, start).unwrap();
        let output = git(&dir, &["branch", theirs, start]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(branch_settings(&dir, ours), Vec::<String>::new(), "{start}");
        assert_eq!(
            branch_settings(&dir, theirs),
            Vec::<String>::new(),
            "{start}"
        );
    }
}

#[test]
fn inherit_copies_every_merge_of_the_start_branch_unless_it_would_rebase() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_upstream_dir, upstream) = upstream();
    let (_dir, repo) = clone_of_upstream(upstream.workdir().unwrap());
    let dir = repo.workdir().unwrap().to_path_buf();
    for args in [
        vec!["config", "--add", "branch.main.merge", "refs/heads/feature"],
        vec!["config", "branch.autoSetupMerge", "inherit"],
    ] {
        let output = git(&dir, &args);
        assert!(output.status.success(), "{output:?}");
    }
    git_core::branch::create_branch_only(&repo, "nb", "main").unwrap();
    let output = git(&dir, &["branch", "nbg", "main"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        branch_settings(&dir, "nb"),
        lines(&[
            "branch.nb.merge refs/heads/feature",
            "branch.nb.merge refs/heads/main",
            "branch.nb.remote origin",
        ])
    );
    let without_name = |name: &str| {
        branch_settings(&dir, name)
            .iter()
            .map(|line| line.replacen(&format!("branch.{name}."), "", 1))
            .collect::<Vec<_>>()
    };
    assert_eq!(without_name("nb"), without_name("nbg"));

    // Rebasing onto several branches: git refuses and writes nothing.
    let output = git(&dir, &["config", "branch.autoSetupRebase", "always"]);
    assert!(output.status.success(), "{output:?}");
    git_core::branch::create_branch_only(&repo, "nr", "main").unwrap();
    let output = git(&dir, &["branch", "nrg", "main"]);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(branch_settings(&dir, "nr"), Vec::<String>::new());
    assert_eq!(branch_settings(&dir, "nrg"), Vec::<String>::new());
}
