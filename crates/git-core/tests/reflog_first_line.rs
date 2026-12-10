//! A reflog message built from a commit's subject takes its first line only (#1414), as git
//! does (`builtin/commit.c` cuts the message at the first line break, the sequencer and `git am`
//! use the first line too), even when the first paragraph has more lines. Each case is compared
//! with git on a twin repository. `git commit --fixup`'s message (`fixup! %s`) joins the first
//! paragraph, so its reflog keeps the joined subject.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::pick::PickOutcome;
use git_core::rebase::{RebaseAction, RebasePlanEntry, RebaseStepResult};
use tempfile::TempDir;

const TWO_LINES: &str = "line one\nline two\n\nbody";

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git_command(dir)
        .env("GIT_EDITOR", "true")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn configure(path: &Path) {
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(path, &["config", key, value]);
    }
}

fn commit_file(dir: &Path, name: &str, contents: &str, message: &str) {
    std::fs::write(dir.join(name), contents).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", message]);
}

fn empty_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    configure(dir.path());
    dir
}

/// `main` (init, main f) checked out, `side` (init, a commit adding `g` whose first paragraph
/// has two lines).
fn repo() -> TempDir {
    let dir = empty_repo();
    let path = dir.path();
    commit_file(path, "f", "a\n", "init");
    git(path, &["checkout", "-q", "-b", "side"]);
    commit_file(path, "g", "b\n", TWO_LINES);
    git(path, &["checkout", "-q", "main"]);
    commit_file(path, "f", "d\n", "main f");
    dir
}

fn id(dir: &Path, revision: &str) -> String {
    git(dir, &["rev-parse", revision]).trim().to_string()
}

fn reflog(dir: &Path, reference: &str, count: usize) -> Vec<String> {
    git(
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
    .map(str::to_string)
    .collect()
}

/// The newest `count` messages of HEAD's and `main`'s reflogs, ours and git's on the twin,
/// must match; returns ours of HEAD.
fn assert_as_git(ours: &Path, theirs: &Path, count: usize) -> Vec<String> {
    for reference in ["HEAD", "refs/heads/main"] {
        assert_eq!(
            reflog(ours, reference, count),
            reflog(theirs, reference, count),
            "{reference}"
        );
    }
    reflog(ours, "HEAD", count)
}

#[test]
fn a_commit_s_reflog_message_takes_the_first_line_as_git_commit_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = empty_repo();
    let theirs = empty_repo();
    for dir in [&ours, &theirs] {
        std::fs::write(dir.path().join("a"), "a\n").unwrap();
        git(dir.path(), &["add", "a"]);
    }
    git(theirs.path(), &["commit", "-q", "-m", TWO_LINES]);
    let mut repo = Repository::open(ours.path()).unwrap();
    git_core::commit::commit(&mut repo, TWO_LINES, HookOptions::default()).unwrap();

    let messages = assert_as_git(ours.path(), theirs.path(), 1);
    assert_eq!(messages, ["commit (initial): line one"]);
}

#[test]
fn an_amend_s_reflog_message_takes_the_first_line_as_git_commit_amend_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = repo();
    let (theirs, _twin) = common::twin(ours.path());
    git(theirs.path(), &["commit", "-q", "--amend", "-m", TWO_LINES]);
    let repo = Repository::open(ours.path()).unwrap();
    git_core::commit::amend_head(&repo, TWO_LINES, None, HookOptions::default()).unwrap();

    let messages = assert_as_git(ours.path(), theirs.path(), 1);
    assert_eq!(messages, ["commit (amend): line one"]);
}

#[test]
fn a_cherry_pick_s_reflog_message_takes_the_first_line_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = repo();
    let picked = id(ours.path(), "side");
    let (theirs, _twin) = common::twin(ours.path());
    git(theirs.path(), &["cherry-pick", &picked]);
    let repo = Repository::open(ours.path()).unwrap();
    let outcome =
        git_core::pick::cherry_pick(&repo, &picked, None, HookOptions::default()).unwrap();
    assert!(
        matches!(outcome, PickOutcome::Committed { .. }),
        "{outcome:?}"
    );

    let messages = assert_as_git(ours.path(), theirs.path(), 1);
    assert_eq!(messages, ["cherry-pick: line one"]);
}

#[test]
fn a_rebase_step_s_reflog_message_takes_the_first_line_as_git_rebase_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = repo();
    git(ours.path(), &["checkout", "-q", "side"]);
    let (theirs, _twin) = common::twin(ours.path());
    git(theirs.path(), &["rebase", "-q", "main"]);
    let repo = Repository::open(ours.path()).unwrap();
    let plan = git_core::rebase::commits_since(&repo, "main")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            action: RebaseAction::Pick,
            commit_id: commit.id,
            combined_message: None,
        })
        .collect();
    let (_, result) = git_core::rebase::start_rebase(&repo, "main", plan).unwrap();
    assert_eq!(result, RebaseStepResult::Done);

    let ours_head = reflog(ours.path(), "HEAD", 2);
    assert_eq!(ours_head, reflog(theirs.path(), "HEAD", 2));
    assert_eq!(ours_head[1], "rebase (pick): line one");
}

#[test]
fn folding_into_the_latest_commit_takes_the_first_line_as_git_commit_amend_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = empty_repo();
    commit_file(ours.path(), "f", "a\n", TWO_LINES);
    std::fs::write(ours.path().join("f"), "more\n").unwrap();
    git(ours.path(), &["add", "f"]);
    let (theirs, _twin) = common::twin(ours.path());
    git(theirs.path(), &["commit", "-q", "--amend", "--no-edit"]);
    let repo = Repository::open(ours.path()).unwrap();
    let head = id(ours.path(), "HEAD");
    git_core::fold::fold_staged_into(&repo, &head, HookOptions::default()).unwrap();

    let messages = assert_as_git(ours.path(), theirs.path(), 1);
    assert_eq!(messages, ["commit (amend): line one"]);
}

/// `git commit --fixup`'s message joins the target's first paragraph, and its reflog takes that
/// message's (single) first line.
#[test]
fn folding_into_an_older_commit_keeps_git_commit_fixup_s_joined_subject() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = empty_repo();
    commit_file(ours.path(), "e", "e\n", "init");
    commit_file(ours.path(), "f", "a\n", TWO_LINES);
    commit_file(ours.path(), "h", "h\n", "add h");
    std::fs::write(ours.path().join("f"), "more\n").unwrap();
    git(ours.path(), &["add", "f"]);
    let (theirs, _twin) = common::twin(ours.path());
    git(theirs.path(), &["commit", "-q", "--fixup", "HEAD~1"]);
    let repo = Repository::open(ours.path()).unwrap();
    let target = id(ours.path(), "HEAD~1");
    git_core::fold::fold_staged_into(&repo, &target, HookOptions::default()).unwrap();

    let git_s = reflog(theirs.path(), "refs/heads/main", 1);
    assert_eq!(git_s, ["commit: fixup! line one line two"]);
    let ours = reflog(ours.path(), "refs/heads/main", 2);
    assert_eq!(ours[1], git_s[0], "{ours:?}");
}
