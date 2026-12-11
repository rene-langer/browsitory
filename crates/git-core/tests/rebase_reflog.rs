//! A rebase writes git's reflog messages (#1330): `rebase (start): checkout <onto>`, one
//! `rebase (<action>): <subject>` per step, `rebase (finish): returning to <branch>` (and the
//! branch's `rebase (finish): <branch> onto <id>`), `rebase (abort): returning to <branch>`;
//! never `checkout: moving from …`, which `@{-1}` (`git checkout -`) reads. Each case is
//! compared with `git rebase` on a repository built the same way.

mod common;

use std::path::Path;

use git_core::rebase::{RebaseAction, RebasePlanEntry, RebaseStepResult};
use tempfile::TempDir;

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `main` (a, m) and `topic` (a, t1, t2, t3), checked out with `git switch`: from `main` to
/// `other`, `topic`, back to `main` and to `topic`, so `@{-1}` is `main`.
fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    git_ok(path, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git_ok(path, &["config", key, value]);
    }
    let commit = |name: &str| {
        std::fs::write(path.join(name), name).unwrap();
        git_ok(path, &["add", name]);
        git_ok(path, &["commit", "-q", "-m", name]);
    };
    commit("a");
    git_ok(path, &["switch", "-q", "-c", "other"]);
    git_ok(path, &["switch", "-q", "-c", "topic", "main"]);
    commit("t1");
    commit("t2");
    commit("t3");
    git_ok(path, &["switch", "-q", "main"]);
    commit("m");
    git_ok(path, &["switch", "-q", "topic"]);
    dir
}

/// The newest `count` subjects of `reference`'s reflog, `onto`'s id written `<onto>`.
fn reflog(dir: &Path, reference: &str, count: usize) -> Vec<String> {
    let onto = git_ok(dir, &["rev-parse", "main"]).trim().to_string();
    git_ok(
        dir,
        &[
            "reflog",
            "show",
            "-n",
            &count.to_string(),
            "--format=%gs",
            reference,
        ],
    )
    .lines()
    .map(|line| line.replace(&onto, "<onto>"))
    .collect()
}

fn previous_branch(dir: &Path) -> String {
    git_ok(dir, &["rev-parse", "--symbolic-full-name", "@{-1}"])
        .trim()
        .to_string()
}

/// The plan of `topic`'s commits onto `main`, `actions` by subject (`Pick` otherwise).
fn plan(repo: &git2::Repository, actions: &[(&str, RebaseAction)]) -> Vec<RebasePlanEntry> {
    git_core::rebase::commits_since(repo, "main")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            action: actions
                .iter()
                .find(|(subject, _)| *subject == commit.summary)
                .map(|(_, action)| action.clone())
                .unwrap_or(RebaseAction::Pick),
            commit_id: commit.id,
            combined_message: None,
        })
        .collect()
}

#[test]
fn a_rebase_writes_git_s_reflog_and_keeps_the_previous_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = repo();
    let repo = git2::Repository::open(ours.path()).unwrap();
    let (_, result) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap();
    assert_eq!(result, RebaseStepResult::Done);

    let theirs = self::repo();
    git_ok(theirs.path(), &["rebase", "-q", "main"]);

    let expected_head = [
        "rebase (finish): returning to refs/heads/topic",
        "rebase (pick): t3",
        "rebase (pick): t2",
        "rebase (pick): t1",
        "rebase (start): checkout main",
        "checkout: moving from main to topic",
    ];
    assert_eq!(reflog(ours.path(), "HEAD", 6), expected_head);
    assert_eq!(reflog(theirs.path(), "HEAD", 6), expected_head);
    let expected_branch = ["rebase (finish): refs/heads/topic onto <onto>"];
    assert_eq!(reflog(ours.path(), "topic", 1), expected_branch);
    assert_eq!(reflog(theirs.path(), "topic", 1), expected_branch);
    assert_eq!(previous_branch(ours.path()), "refs/heads/main");
    assert_eq!(previous_branch(theirs.path()), "refs/heads/main");
}

#[test]
fn an_interactive_rebase_names_each_step_s_action() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = repo();
    let repo = git2::Repository::open(ours.path()).unwrap();
    let actions = [
        (
            "t1",
            RebaseAction::Reword {
                message: "T1\n".to_string(),
            },
        ),
        ("t3", RebaseAction::Edit),
    ];
    let (mut state, result) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();
    assert_eq!(result, RebaseStepResult::PausedForEdit);
    let result = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();
    assert_eq!(result, RebaseStepResult::Done);

    let theirs = self::repo();
    let output = test_support::git_command(theirs.path())
        .env(
            "GIT_SEQUENCE_EDITOR",
            "sed -i.bak -e 1s/^pick/reword/ -e 3s/^pick/edit/",
        )
        .env("GIT_EDITOR", "sed -i.bak -e 1s/.*/T1/")
        .args(["rebase", "-q", "-i", "main"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    git_ok(theirs.path(), &["rebase", "--continue"]);

    let expected = [
        "rebase (finish): returning to refs/heads/topic",
        "rebase (edit): t3",
        "rebase (pick): t2",
        "rebase (reword): T1",
        "rebase (start): checkout main",
        "checkout: moving from main to topic",
    ];
    // git picks the reworded commit first, then amends its message, as Browsitory does
    // (#1368): an entry for each.
    let mut git_expected = expected.to_vec();
    git_expected.insert(4, "rebase (reword): t1");
    assert_eq!(reflog(ours.path(), "HEAD", 7), git_expected);
    assert_eq!(reflog(theirs.path(), "HEAD", 7), git_expected);
    assert_eq!(previous_branch(ours.path()), "refs/heads/main");
    assert_eq!(previous_branch(theirs.path()), "refs/heads/main");
}

/// A squash/fixup group's members amend the commit before, as git's do (#1368): the same
/// entries as git's, none of them a `checkout:` entry.
#[test]
fn a_fixup_group_ends_with_git_s_entry() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = repo();
    let repo = git2::Repository::open(ours.path()).unwrap();
    let (_, result) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[("t2", RebaseAction::Fixup)]))
            .unwrap();
    assert_eq!(result, RebaseStepResult::Done);

    let theirs = self::repo();
    let output = test_support::git_command(theirs.path())
        .env("GIT_SEQUENCE_EDITOR", "sed -i.bak -e 2s/^pick/fixup/")
        .args(["rebase", "-q", "-i", "main"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let expected_end = [
        "rebase (finish): returning to refs/heads/topic",
        "rebase (pick): t3",
        "rebase (fixup): t1",
    ];
    assert_eq!(reflog(ours.path(), "HEAD", 3), expected_end);
    assert_eq!(reflog(theirs.path(), "HEAD", 3), expected_end);
    let ours_log = reflog(ours.path(), "HEAD", 6);
    assert_eq!(ours_log, reflog(theirs.path(), "HEAD", 6));
    assert_eq!(
        ours_log[3..],
        [
            "rebase (pick): t1",
            "rebase (start): checkout main",
            "checkout: moving from main to topic",
        ]
    );
    assert_eq!(previous_branch(ours.path()), "refs/heads/main");
}

#[test]
fn an_aborted_rebase_returns_with_git_s_message() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = repo();
    let repo = git2::Repository::open(ours.path()).unwrap();
    let (state, result) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[("t2", RebaseAction::Edit)]))
            .unwrap();
    assert_eq!(result, RebaseStepResult::PausedForEdit);
    git_core::rebase::abort_rebase(&repo, &state).unwrap();

    let theirs = self::repo();
    let output = test_support::git_command(theirs.path())
        .env("GIT_SEQUENCE_EDITOR", "sed -i.bak -e 2s/^pick/edit/")
        .args(["rebase", "-q", "-i", "main"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    git_ok(theirs.path(), &["rebase", "--abort"]);

    assert_eq!(
        reflog(ours.path(), "HEAD", 3),
        [
            "rebase (abort): returning to refs/heads/topic",
            "rebase (pick): t1",
            "rebase (start): checkout main",
        ]
    );
    assert_eq!(
        reflog(theirs.path(), "HEAD", 1),
        ["rebase (abort): returning to refs/heads/topic"]
    );
    assert_eq!(previous_branch(ours.path()), "refs/heads/main");
    assert_eq!(previous_branch(theirs.path()), "refs/heads/main");
}
