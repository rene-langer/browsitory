//! Pull with rebase on a branch with a local merge commit (#1326), compared with git in a twin
//! of the same repository: `git rebase <upstream>` (what `git pull --rebase` runs after its
//! fetch) replays the commits of both sides and drops the merge; `git rebase --rebase-merges`
//! (`pull.rebase=merges`) keeps it.

mod common;

use std::collections::HashSet;
use std::path::Path;

use git2::{Oid, Repository};
use git_core::hooks::HookOptions;
use git_core::pull_rebase::{pull_rebase_plan, rebase_merges};
use git_core::rebase::{start_rebase, RebaseStepResult};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn commit_file(dir: &Path, path: &str, contents: &str, message: &str) {
    common::write_file(dir, path, contents);
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// `main`: `a`, then `c1`, `c2`, the merge of `side` (`s1`, `s2`, branched at `a`) and `c3`;
/// `up`, the upstream: `a`, then `b`. HEAD on `main`.
fn local_merge() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    commit_file(path, "a.txt", "a\n", "a");
    git(path, &["branch", "up"]);
    git(path, &["branch", "side"]);
    commit_file(path, "c.txt", "c1\n", "c1");
    commit_file(path, "c.txt", "c2\n", "c2");
    git(path, &["switch", "-q", "side"]);
    commit_file(path, "s.txt", "s1\n", "s1");
    commit_file(path, "s.txt", "s2\n", "s2");
    git(path, &["switch", "-q", "main"]);
    git(
        path,
        &["merge", "-q", "--no-edit", "-m", "merge side", "side"],
    );
    commit_file(path, "d.txt", "c3\n", "c3");
    git(path, &["switch", "-q", "up"]);
    commit_file(path, "b.txt", "b\n", "b");
    git(path, &["switch", "-q", "main"]);
    (dir, repo)
}

/// Each commit reachable from HEAD but not from `up`, newest first in git's topological order:
/// its subject, its tree and its parents' subjects (`up`'s tip for a parent outside).
fn graph(dir: &Path) -> Vec<(String, Oid, Vec<String>)> {
    let repo = Repository::open(dir).unwrap();
    let up = repo.revparse_single("up").unwrap().id();
    let output = test_support::git(dir, &["rev-list", "--topo-order", "HEAD", "^up"]);
    assert!(output.status.success(), "{output:?}");
    let ids: HashSet<String> = String::from_utf8(output.stdout.clone())
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|id| {
            let commit = repo.find_commit(Oid::from_str(id).unwrap()).unwrap();
            let parents = commit
                .parents()
                .map(|parent| {
                    if parent.id() == up || !ids.contains(&parent.id().to_string()) {
                        format!("<{}>", subject(&parent))
                    } else {
                        subject(&parent)
                    }
                })
                .collect();
            (subject(&commit), commit.tree_id(), parents)
        })
        .collect()
}

fn subject(commit: &git2::Commit<'_>) -> String {
    String::from_utf8_lossy(commit.summary_bytes().unwrap_or_default()).into_owned()
}

fn subjects(graph: &[(String, Oid, Vec<String>)]) -> Vec<&str> {
    graph
        .iter()
        .map(|(subject, _, _)| subject.as_str())
        .collect()
}

#[test]
fn pull_with_rebase_replays_both_sides_of_a_local_merge_as_git_rebase_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = local_merge();
    let (twin_dir, _twin) = common::twin(dir.path());

    let plan = pull_rebase_plan(&repo, "up").unwrap();
    let (_, step) = start_rebase(&repo, "up", plan).unwrap();
    git(twin_dir.path(), &["rebase", "-q", "up"]);

    assert_eq!(step, RebaseStepResult::Done);
    let ours = graph(dir.path());
    let theirs = graph(twin_dir.path());
    assert_eq!(subjects(&theirs), ["c3", "s2", "s1", "c2", "c1"], "git");
    assert_eq!(ours, theirs);
}

#[test]
fn pull_rebase_merges_keeps_the_local_merge_as_git_rebase_merges_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = local_merge();
    let (twin_dir, _twin) = common::twin(dir.path());

    let step = rebase_merges(&repo, "up", HookOptions::default()).unwrap();
    git(twin_dir.path(), &["rebase", "-q", "--rebase-merges", "up"]);

    assert_eq!(step, RebaseStepResult::Done);
    let ours = graph(dir.path());
    let theirs = graph(twin_dir.path());
    assert_eq!(
        theirs
            .iter()
            .find(|(subject, _, _)| subject == "merge side")
            .map(|(_, _, parents)| parents.clone()),
        Some(vec!["c2".to_string(), "s2".to_string()]),
        "git: {theirs:?}"
    );
    assert_eq!(ours, theirs);
    let status = test_support::git(dir.path(), &["status", "--porcelain"]);
    assert_eq!(String::from_utf8_lossy(&status.stdout), "");
    assert_eq!(
        repo.head().unwrap().name().ok(),
        Some("refs/heads/main"),
        "HEAD stays on the branch"
    );
}

/// A merge whose replay conflicts can't pause, so nothing changes; the refusal says what to do.
#[test]
fn pull_rebase_merges_refuses_a_merge_that_conflicts_and_changes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    commit_file(path, "a.txt", "a\n", "a");
    git(path, &["branch", "up"]);
    git(path, &["branch", "side"]);
    commit_file(path, "f.txt", "main\n", "c1");
    git(path, &["switch", "-q", "side"]);
    commit_file(path, "f.txt", "side\n", "s1");
    git(path, &["switch", "-q", "main"]);
    let merged = test_support::git(path, &["merge", "-q", "--no-edit", "side"]);
    assert!(!merged.status.success(), "the merge conflicts");
    commit_file(path, "f.txt", "both\n", "merge side");
    git(path, &["switch", "-q", "up"]);
    commit_file(path, "b.txt", "b\n", "b");
    git(path, &["switch", "-q", "main"]);
    let before = common::head_id(&repo);

    let error = rebase_merges(&repo, "up", HookOptions::default()).unwrap_err();

    let message = error.to_string();
    assert!(message.contains("merge side"), "{message}");
    assert!(message.contains("git pull"), "{message}");
    assert_eq!(common::head_id(&repo), before);
    assert_eq!(repo.head().unwrap().name().ok(), Some("refs/heads/main"));
    let status = test_support::git(path, &["status", "--porcelain"]);
    assert_eq!(String::from_utf8_lossy(&status.stdout), "");
}
