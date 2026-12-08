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

/// `main` at `a` with `up` branched there, HEAD on `main`; `setup` then builds the case.
fn repo_with(setup: impl Fn(&Path)) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    commit_file(path, "a.txt", "a\n", "a");
    git(path, &["branch", "up"]);
    setup(path);
    git(path, &["switch", "-q", "main"]);
    (dir, repo)
}

/// Runs `rebase_merges` here and `git rebase --rebase-merges up` in a twin, and compares.
fn assert_rebases_merges_as_git(dir: &Path, repo: &Repository) {
    let (twin_dir, _twin) = common::twin(dir);
    let step = rebase_merges(repo, "up", HookOptions::default()).unwrap();
    git(twin_dir.path(), &["rebase", "-q", "--rebase-merges", "up"]);
    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(graph(dir), graph(twin_dir.path()));
}

/// A branch behind its upstream moves to it, as `git rebase --rebase-merges` fast-forwards.
#[test]
fn rebase_merges_fast_forwards_a_branch_behind_its_upstream_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(|path| {
        git(path, &["switch", "-q", "up"]);
        commit_file(path, "b.txt", "b\n", "b");
    });
    let (twin_dir, twin) = common::twin(dir.path());

    let step = rebase_merges(&repo, "up", HookOptions::default()).unwrap();
    git(twin_dir.path(), &["rebase", "-q", "--rebase-merges", "up"]);

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(common::head_id(&repo), common::head_id(&twin));
    assert_eq!(repo.head().unwrap().name().ok(), Some("refs/heads/main"));
    assert_eq!(common::read(dir.path(), "b.txt"), "b\n");
}

#[test]
fn rebase_merges_on_the_upstream_itself_changes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = repo_with(|_| {});
    let before = common::head_id(&repo);

    let step = rebase_merges(&repo, "up", HookOptions::default()).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(common::head_id(&repo), before);
}

/// A local commit the upstream already has (cherry-picked) is left out, as git leaves it out,
/// even where replaying it would conflict with a later upstream change.
#[test]
fn rebase_merges_leaves_out_a_commit_the_upstream_cherry_picked_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(|path| {
        commit_file(path, "a.txt", "x\n", "c1");
        commit_file(path, "c.txt", "c\n", "c2");
        git(path, &["switch", "-q", "up"]);
        commit_file(path, "a.txt", "x\n", "c1 picked");
        commit_file(path, "a.txt", "y\n", "b2");
    });

    assert_rebases_merges_as_git(dir.path(), &repo);
    assert_eq!(subjects(&graph(dir.path())), ["c2"]);
}

/// A commit whose change the upstream made in a larger commit becomes empty and is left out;
/// a commit empty from the start is kept: both as `git rebase --rebase-merges` does.
#[test]
fn rebase_merges_drops_a_commit_that_becomes_empty_and_keeps_one_empty_from_the_start() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(|path| {
        commit_file(path, "a.txt", "x\n", "c1");
        git(path, &["commit", "-q", "--allow-empty", "-m", "empty"]);
        git(path, &["switch", "-q", "up"]);
        common::write_file(path, "a.txt", "x\n");
        commit_file(path, "b.txt", "b\n", "b");
    });

    assert_rebases_merges_as_git(dir.path(), &repo);
    assert_eq!(subjects(&graph(dir.path())), ["empty"]);
}

/// An octopus merge can't be merged again pairwise: refused, nothing changed.
#[test]
fn rebase_merges_refuses_an_octopus_merge() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(|path| {
        git(path, &["branch", "s1"]);
        git(path, &["branch", "s2"]);
        commit_file(path, "c.txt", "c\n", "c1");
        git(path, &["switch", "-q", "s1"]);
        commit_file(path, "s1.txt", "1\n", "s1");
        git(path, &["switch", "-q", "s2"]);
        commit_file(path, "s2.txt", "2\n", "s2");
        git(path, &["switch", "-q", "main"]);
        git(
            path,
            &["merge", "-q", "--no-edit", "-m", "octopus", "s1", "s2"],
        );
        git(path, &["switch", "-q", "up"]);
        commit_file(path, "b.txt", "b\n", "b");
    });
    let before = common::head_id(&repo);

    let error = rebase_merges(&repo, "up", HookOptions::default()).unwrap_err();

    assert!(error.to_string().contains("more than two"), "{error}");
    assert_eq!(common::head_id(&repo), before);
    let _ = dir;
}

/// A merge whose merged side the upstream already has, all of it, merges nothing once
/// replayed: refused, nothing changed.
#[test]
fn rebase_merges_refuses_a_merge_whose_side_the_upstream_already_has() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(|path| {
        git(path, &["branch", "side"]);
        commit_file(path, "c.txt", "c\n", "c1");
        git(path, &["switch", "-q", "side"]);
        commit_file(path, "s.txt", "s\n", "s1");
        git(path, &["switch", "-q", "main"]);
        git(
            path,
            &["merge", "-q", "--no-edit", "-m", "merge side", "side"],
        );
        git(path, &["switch", "-q", "up"]);
        commit_file(path, "s.txt", "s\n", "s1 picked");
    });
    let before = common::head_id(&repo);

    let error = rebase_merges(&repo, "up", HookOptions::default()).unwrap_err();

    assert!(error.to_string().contains("merges nothing new"), "{error}");
    assert_eq!(common::head_id(&repo), before);
    let _ = dir;
}

/// `pull.rebase=merges` takes the committer by git's identity rules (#1372): with
/// `committer.email` set apart from `user.email`, the replayed commits carry it, as
/// `git rebase --rebase-merges` writes them.
#[test]
fn rebase_merges_takes_the_committer_by_git_s_identity_rules() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = local_merge();
    git(dir.path(), &["config", "committer.email", "c@example.com"]);
    let (twin_dir, twin) = common::twin(dir.path());

    rebase_merges(&repo, "up", HookOptions::default()).unwrap();
    git(twin_dir.path(), &["rebase", "-q", "--rebase-merges", "up"]);

    let committer = |repo: &Repository| {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let email = head.committer().email().unwrap().to_string();
        email
    };
    assert_eq!(committer(&twin), "c@example.com", "git");
    assert_eq!(committer(&repo), "c@example.com");
}

/// A clone `a` of a bare `up.git` whose `main` was rewritten after `a` fetched it (#1400):
/// `base`, then `A upstream` pushed from `a`, a local commit `L local` on top of it, and then,
/// from another clone, `A upstream` amended to `A rewritten` and force-pushed. `a` has fetched
/// the rewrite, so `refs/remotes/origin/main`'s reflog holds both tips. With `merge_on_top`,
/// `a`'s branch also merges a local side branch (`S side`, from `A upstream`) after `L local`.
fn force_pushed_upstream(merge_on_top: bool) -> (tempfile::TempDir, Repository) {
    let root = tempfile::TempDir::new().unwrap();
    let path = root.path();
    git(path, &["init", "-q", "--bare", "-b", "main", "up.git"]);
    git(path, &["clone", "-q", "up.git", "a"]);
    let a = path.join("a");
    let identity = |dir: &Path| {
        git(dir, &["config", "user.name", "Test User"]);
        git(dir, &["config", "user.email", "test@example.com"]);
        git(dir, &["config", "commit.gpgSign", "false"]);
        git(dir, &["config", "maintenance.auto", "false"]);
    };
    identity(&a);
    commit_file(&a, "f", "one\n", "base");
    git(&a, &["push", "-q", "origin", "main"]);
    commit_file(&a, "f", "one\ntwo\n", "A upstream");
    git(&a, &["push", "-q", "origin", "main"]);
    commit_file(&a, "l", "L\n", "L local");
    if merge_on_top {
        git(&a, &["switch", "-q", "-c", "side", "HEAD~1"]);
        commit_file(&a, "s", "S\n", "S side");
        git(&a, &["switch", "-q", "main"]);
        git(
            &a,
            &["merge", "-q", "--no-edit", "-m", "merge side", "side"],
        );
    }
    git(path, &["clone", "-q", "up.git", "b"]);
    let b = path.join("b");
    identity(&b);
    common::write_file(&b, "f", "one\ntwo\nthree\n");
    git(&b, &["commit", "-q", "--amend", "-am", "A rewritten"]);
    git(&b, &["push", "-q", "-f", "origin", "main"]);
    git(&a, &["fetch", "-q"]);
    let repo = Repository::open(&a).unwrap();
    (root, repo)
}

/// HEAD's history in git's topological order, newest first: each commit's subject, its tree,
/// and its parents' subjects.
fn history(dir: &Path) -> Vec<String> {
    let output = test_support::git(dir, &["log", "--topo-order", "--format=%H"]);
    assert!(output.status.success(), "{output:?}");
    let repo = Repository::open(dir).unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|id| {
            let commit = repo.find_commit(Oid::from_str(id).unwrap()).unwrap();
            let parents: Vec<String> = commit
                .parents()
                .map(|parent| format!("<{}>", subject(&parent)))
                .collect();
            format!(
                "{} {} {}",
                subject(&commit),
                commit.tree_id(),
                parents.join(" ")
            )
        })
        .collect()
}

/// Pull with rebase after the upstream was force-pushed replays only the commits made on top of
/// the old upstream, from its fork point, as `git pull --rebase` does (#1400).
#[test]
fn pull_rebase_replays_from_the_fork_point_after_a_force_push_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, repo) = force_pushed_upstream(false);
    let a = root.path().join("a");
    let (twin_dir, _twin) = common::twin(&a);

    let plan = pull_rebase_plan(&repo, "refs/remotes/origin/main").unwrap();
    let (_, step) = git_core::pull_rebase::start_pull_rebase(
        &repo,
        "refs/remotes/origin/main",
        HookOptions::default(),
    )
    .unwrap();
    let pulled = test_support::git(twin_dir.path(), &["pull", "-q", "--rebase"]);

    assert!(pulled.status.success(), "git: {pulled:?}");
    let subjects: Vec<String> = plan
        .iter()
        .map(|entry| {
            let id = Oid::from_str(&entry.commit_id).unwrap();
            subject(&repo.find_commit(id).unwrap())
        })
        .collect();
    assert_eq!(subjects, ["L local"]);
    assert_eq!(step, RebaseStepResult::Done);
    let theirs = history(twin_dir.path());
    assert_eq!(theirs.len(), 3, "git: {theirs:?}");
    assert!(theirs[0].starts_with("L local "), "git: {theirs:?}");
    assert_eq!(history(&a), theirs);
}

/// The same with `pull.rebase=merges`: the local merge is kept, and the old upstream commit is
/// not replayed, as `git pull --rebase=merges` does (#1400).
#[test]
fn rebase_merges_replays_from_the_fork_point_after_a_force_push_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, repo) = force_pushed_upstream(true);
    let a = root.path().join("a");
    let (twin_dir, _twin) = common::twin(&a);

    let step = rebase_merges(&repo, "refs/remotes/origin/main", HookOptions::default()).unwrap();
    let pulled = test_support::git(twin_dir.path(), &["pull", "-q", "--rebase=merges"]);

    assert!(pulled.status.success(), "git: {pulled:?}");
    assert_eq!(step, RebaseStepResult::Done);
    let theirs = history(twin_dir.path());
    assert!(
        theirs.iter().all(|line| !line.starts_with("A upstream ")),
        "git: {theirs:?}"
    );
    assert_eq!(theirs.len(), 5, "git: {theirs:?}");
    assert_eq!(history(&a), theirs);
}

/// Without a rewrite the fork point is on the upstream, and the plan is every local commit, as
/// `git pull --rebase` replays.
#[test]
fn pull_rebase_plan_without_a_rewrite_replays_every_local_commit() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(|path| {
        commit_file(path, "c.txt", "c1\n", "c1");
        commit_file(path, "c.txt", "c2\n", "c2");
        git(path, &["switch", "-q", "up"]);
        commit_file(path, "b.txt", "b\n", "b");
    });

    let plan = pull_rebase_plan(&repo, "up").unwrap();

    assert_eq!(plan.len(), 2);
    let _ = dir;
}

/// `git rev-parse <rev>` in `dir`.
fn rev(dir: &Path, rev: &str) -> String {
    let output = test_support::git(dir, &["rev-parse", rev]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// Replaces `up`'s reflog with `entries` (old id, new id), oldest first, and points `up` at the
/// last new id.
fn write_up_reflog(dir: &Path, entries: &[(&str, &str)]) {
    let mut text = String::new();
    for (old, new) in entries {
        text.push_str(&format!(
            "{old} {new} Test User <test@example.com> 1700000000 +0000\tupdate\n"
        ));
    }
    let log = dir
        .join(".git")
        .join("logs")
        .join("refs")
        .join("heads")
        .join("up");
    std::fs::write(log, text).unwrap();
    let last = entries.last().unwrap().1;
    std::fs::write(
        dir.join(".git").join("refs").join("heads").join("up"),
        format!("{last}\n"),
    )
    .unwrap();
}

/// The subjects of a plan's commits, oldest first.
fn plan_subjects(repo: &Repository, onto: &str) -> Vec<String> {
    pull_rebase_plan(repo, onto)
        .unwrap()
        .iter()
        .map(|entry| {
            subject(
                &repo
                    .find_commit(Oid::from_str(&entry.commit_id).unwrap())
                    .unwrap(),
            )
        })
        .collect()
}

/// What `git merge-base --fork-point up HEAD` prints, `None` when it finds none.
fn git_fork_point(dir: &Path) -> Option<String> {
    let output = test_support::git(dir, &["merge-base", "--fork-point", "up", "HEAD"]);
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap().trim().to_string())
}

/// `main`: `a`, `A old`, `L local`; `up` rewritten to `A new` on `a`. `up`'s reflog is cut to
/// one entry, from `A old` to `A new`: the fork point is that entry's old id, as git finds it.
#[test]
fn the_first_reflog_entry_s_old_id_is_a_fork_point_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(|path| {
        commit_file(path, "f", "old\n", "A old");
        commit_file(path, "l", "l\n", "L local");
        git(path, &["switch", "-q", "up"]);
        commit_file(path, "f", "new\n", "A new");
    });
    let old = rev(dir.path(), "main~1");
    let new = rev(dir.path(), "up");
    write_up_reflog(dir.path(), &[(&old, &new)]);

    assert_eq!(git_fork_point(dir.path()), Some(old), "git");
    assert_eq!(plan_subjects(&repo, "up"), ["L local"]);
}

/// The only best common ancestor of HEAD and `up`'s reflog commits is not one of them: no fork
/// point, as git finds none, and every commit `up` lacks is replayed.
#[test]
fn a_best_common_ancestor_outside_the_reflog_is_no_fork_point_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    // `main`: `a`, `X`, `L local`; `side`: `X`, `S`; `up`: `a`, `O`. `up`'s reflog names `S`,
    // then `O`; X, the best common ancestor of HEAD and `S`, is in neither.
    let (dir, repo) = repo_with(|path| {
        commit_file(path, "x", "x\n", "X");
        git(path, &["branch", "side"]);
        commit_file(path, "l", "l\n", "L local");
        git(path, &["switch", "-q", "side"]);
        commit_file(path, "s", "s\n", "S");
        git(path, &["switch", "-q", "up"]);
        commit_file(path, "o", "o\n", "O");
    });
    let zero = "0".repeat(40);
    let side = rev(dir.path(), "side");
    let onto = rev(dir.path(), "up");
    write_up_reflog(dir.path(), &[(&zero, &side), (&side, &onto)]);

    assert_eq!(git_fork_point(dir.path()), None, "git");
    assert_eq!(plan_subjects(&repo, "up"), ["X", "L local"]);
}

/// A reflog commit that shares no history with HEAD (an unrelated tip the upstream once had)
/// counts for nothing; the plan is still made.
#[test]
fn an_unrelated_reflog_commit_is_skipped() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(|path| {
        commit_file(path, "l", "l\n", "L local");
        git(path, &["switch", "-q", "--orphan", "unrelated"]);
        commit_file(path, "u", "u\n", "U");
        git(path, &["switch", "-q", "up"]);
        commit_file(path, "o", "o\n", "O");
    });
    let zero = "0".repeat(40);
    let unrelated = rev(dir.path(), "unrelated");
    let onto = rev(dir.path(), "up");
    write_up_reflog(dir.path(), &[(&zero, &unrelated), (&unrelated, &onto)]);

    assert_eq!(plan_subjects(&repo, "up"), ["L local"]);
}
