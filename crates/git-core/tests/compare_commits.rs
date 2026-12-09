//! #1397: the commits on each side of a compare, as `git rev-list --left-right --cherry-mark
//! left...right` lists them.
mod common;

use common::git_ok;
use git_core::compare_commits::{compare_commits, CommitComparison, CompareSide};
use std::path::Path;
use tempfile::TempDir;

/// `git <args>` in `dir`, authored and committed at `seconds` after the epoch.
fn git_at(dir: &Path, seconds: i64, args: &[&str]) {
    let date = format!("@{seconds} +0000");
    let output = test_support::git_command(dir)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn write(dir: &Path, path: &str, contents: &str) {
    std::fs::write(dir.join(path), contents).unwrap();
}

fn commit(dir: &Path, seconds: i64, message: &str) {
    git_ok(dir, &["add", "-A"]);
    git_at(dir, seconds, &["commit", "-q", "-m", message]);
}

fn rev(dir: &Path, revision: &str) -> String {
    let output = test_support::git(dir, &["rev-parse", revision]);
    assert!(output.status.success(), "rev-parse {revision}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// c0 on `main`; `feature` adds f1 (edits a.txt), f2 (adds c.txt) and merges `side` (s1, from
/// c0) as f3; `main` adds m1 (edits b.txt), m2 (f2 cherry-picked) and m3. `main` is checked out.
/// `None` (the test skips, or fails under CI) without the git CLI.
fn diverged() -> Option<TempDir> {
    if !test_support::require_tool("git") {
        return None;
    }
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    git_ok(path, &["init", "-q", "-b", "main"]);
    git_ok(path, &["config", "user.name", "Test User"]);
    git_ok(path, &["config", "user.email", "test@example.com"]);
    git_ok(path, &["config", "commit.gpgSign", "false"]);
    git_ok(path, &["config", "maintenance.auto", "false"]);
    write(path, "a.txt", "a\n");
    write(path, "b.txt", "b\n");
    commit(path, 1_000, "c0");
    git_ok(path, &["checkout", "-q", "-b", "side"]);
    write(path, "d.txt", "d\n");
    commit(path, 1_300, "s1");
    git_ok(path, &["checkout", "-q", "-b", "feature", "main"]);
    write(path, "a.txt", "a\nfeature\n");
    commit(path, 1_100, "f1");
    write(path, "c.txt", "c\n");
    commit(path, 1_200, "f2");
    git_at(path, 1_400, &["merge", "-q", "--no-ff", "-m", "f3", "side"]);
    git_ok(path, &["checkout", "-q", "main"]);
    write(path, "b.txt", "b\nmain\n");
    commit(path, 1_150, "m1");
    git_at(path, 1_250, &["cherry-pick", "feature~1"]);
    write(path, "e.txt", "e\n");
    commit(path, 1_350, "m3");
    Some(dir)
}

/// git's commits of one side of `left...right`, newest first: (id, has an equivalent on the
/// other side).
fn git_side(dir: &Path, side: &str, left: &str, right: &str) -> Vec<(String, bool)> {
    let range = format!("{left}...{right}");
    let output = test_support::git(
        dir,
        &["rev-list", "--cherry-mark", "--date-order", side, &range],
    );
    assert!(output.status.success(), "rev-list: {output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| (line[1..].to_string(), line.starts_with('=')))
        .collect()
}

fn listed(side: &CompareSide) -> Vec<(String, bool)> {
    side.commits
        .iter()
        .map(|c| (c.commit.id.clone(), c.equivalent.is_some()))
        .collect()
}

fn compared(dir: &Path, left: &str, right: &str, cherry_mark: bool) -> CommitComparison {
    let repo = git2::Repository::open(dir).unwrap();
    compare_commits(&repo, left, right, cherry_mark, 100).unwrap()
}

#[test]
fn lists_each_side_newest_first_with_cherry_marks_as_git_does() {
    let Some(dir) = diverged() else {
        return;
    };
    let result = compared(dir.path(), "main", "feature", true);
    let left = git_side(dir.path(), "--left-only", "main", "feature");
    let right = git_side(dir.path(), "--right-only", "main", "feature");
    assert_eq!(listed(&result.left), left);
    assert_eq!(listed(&result.right), right);
    assert_eq!(result.left.total, 3);
    assert_eq!(result.right.total, 4);
    // git marks the cherry-pick and its original, not the merge or the other commits.
    assert_eq!(left.iter().filter(|(_, marked)| *marked).count(), 1);
    assert_eq!(right.iter().filter(|(_, marked)| *marked).count(), 1);
}

#[test]
fn an_equivalent_commit_names_its_twin_on_the_other_side() {
    let Some(dir) = diverged() else {
        return;
    };
    let result = compared(dir.path(), "main", "feature", true);
    let m2 = rev(dir.path(), "main~1");
    let f2 = rev(dir.path(), "feature^1");
    let of = |side: &CompareSide, id: &str| {
        side.commits
            .iter()
            .find(|c| c.commit.id == id)
            .map(|c| c.equivalent.clone())
    };
    assert_eq!(of(&result.left, &m2), Some(Some(f2.clone())));
    assert_eq!(of(&result.right, &f2), Some(Some(m2)));
}

#[test]
fn rows_carry_the_commit_s_summary_and_author() {
    let Some(dir) = diverged() else {
        return;
    };
    let result = compared(dir.path(), "main", "feature", true);
    let newest = &result.left.commits[0].commit;
    assert_eq!(newest.id, rev(dir.path(), "main"));
    assert_eq!(newest.summary, "m3");
    assert_eq!(newest.author_name, "Test User");
    assert_eq!(newest.timestamp, 1_350);
    assert_eq!(newest.branch_refs, vec!["main".to_string()]);
}

#[test]
fn without_the_cherry_mark_no_commit_is_marked() {
    let Some(dir) = diverged() else {
        return;
    };
    let result = compared(dir.path(), "main", "feature", false);
    let unmarked = |side: Vec<(String, bool)>| -> Vec<(String, bool)> {
        side.into_iter().map(|(id, _)| (id, false)).collect()
    };
    assert_eq!(
        listed(&result.left),
        unmarked(git_side(dir.path(), "--left-only", "main", "feature"))
    );
    assert_eq!(
        listed(&result.right),
        unmarked(git_side(dir.path(), "--right-only", "main", "feature"))
    );
}

#[test]
fn a_limit_keeps_the_newest_commits_and_counts_them_all() {
    let Some(dir) = diverged() else {
        return;
    };
    let repo = git2::Repository::open(dir.path()).unwrap();
    let result = compare_commits(&repo, "main", "feature", true, 2).unwrap();
    let left = git_side(dir.path(), "--left-only", "main", "feature");
    let right = git_side(dir.path(), "--right-only", "main", "feature");
    assert_eq!(listed(&result.left), left[..2].to_vec());
    assert_eq!(listed(&result.right), right[..2].to_vec());
    assert_eq!((result.left.total, result.right.total), (3, 4));
}

#[test]
fn a_cherry_mark_counts_commits_past_the_limit() {
    let Some(dir) = diverged() else {
        return;
    };
    let repo = git2::Repository::open(dir.path()).unwrap();
    // feature's f2 is its third newest; main's m2, its twin, is listed with the limit of 2.
    let result = compare_commits(&repo, "main", "feature", true, 2).unwrap();
    let m2 = rev(dir.path(), "main~1");
    assert_eq!(result.left.commits[1].commit.id, m2);
    assert_eq!(
        result.left.commits[1].equivalent,
        Some(rev(dir.path(), "feature^1"))
    );
}

#[test]
fn heads_and_ref_names_are_revisions_too() {
    let Some(dir) = diverged() else {
        return;
    };
    let by_name = compared(dir.path(), "HEAD", "refs/heads/feature", true);
    let main = rev(dir.path(), "main");
    let feature = rev(dir.path(), "feature");
    let by_id = compared(dir.path(), &main, &feature, true);
    assert_eq!(by_name, by_id);
}

#[test]
fn swapping_the_sides_swaps_the_lists() {
    let Some(dir) = diverged() else {
        return;
    };
    let forward = compared(dir.path(), "main", "feature", true);
    let back = compared(dir.path(), "feature", "main", true);
    assert_eq!(forward.left, back.right);
    assert_eq!(forward.right, back.left);
}

#[test]
fn an_ancestor_has_no_commits_of_its_own() {
    let Some(dir) = diverged() else {
        return;
    };
    let result = compared(dir.path(), "main~3", "feature", true);
    assert_eq!(result.left.commits, Vec::new());
    assert_eq!(result.left.total, 0);
    assert_eq!(
        listed(&result.right),
        git_side(dir.path(), "--right-only", "main~3", "feature")
    );
    assert_eq!(result.right.total, 4);
}

#[test]
fn unrelated_commits_list_their_whole_histories_as_git_does() {
    let Some(dir) = diverged() else {
        return;
    };
    let path = dir.path();
    git_ok(path, &["checkout", "-q", "--orphan", "other"]);
    git_ok(path, &["rm", "-rfq", "."]);
    write(path, "c.txt", "c\n");
    commit(path, 2_000, "o1");
    write(path, "x.txt", "x\n");
    commit(path, 2_100, "o2");
    let result = compared(path, "main", "other", true);
    assert_eq!(
        listed(&result.left),
        git_side(path, "--left-only", "main", "other")
    );
    assert_eq!(
        listed(&result.right),
        git_side(path, "--right-only", "main", "other")
    );
    assert_eq!((result.left.total, result.right.total), (4, 2));
}

#[test]
fn a_child_older_than_its_parent_still_comes_first_as_git_date_order_does() {
    let Some(dir) = diverged() else {
        return;
    };
    let path = dir.path();
    // d (3000) and its child c (1000, a clock behind) merged with e (2000): by date alone d would
    // come before its child c; git keeps children before parents.
    git_ok(path, &["checkout", "-q", "-b", "skewed", "main~3"]);
    write(path, "x.txt", "d\n");
    commit(path, 3_000, "d");
    write(path, "x.txt", "c\n");
    commit(path, 1_000, "c");
    git_ok(path, &["checkout", "-q", "-b", "other", "main~3"]);
    write(path, "y.txt", "e\n");
    commit(path, 2_000, "e");
    git_ok(path, &["checkout", "-q", "skewed"]);
    git_at(path, 6_000, &["merge", "-q", "--no-ff", "-m", "m", "other"]);
    let result = compared(path, "main", "skewed", true);
    assert_eq!(
        listed(&result.right),
        git_side(path, "--right-only", "main", "skewed")
    );
    let summaries: Vec<&str> = result
        .right
        .commits
        .iter()
        .map(|c| c.commit.summary.as_str())
        .collect();
    assert_eq!(summaries, vec!["m", "e", "c", "d"]);
}

#[test]
fn an_unknown_revision_is_an_error() {
    let Some(dir) = diverged() else {
        return;
    };
    let repo = git2::Repository::open(dir.path()).unwrap();
    assert!(compare_commits(&repo, "main", "refs/heads/missing", true, 100).is_err());
}
