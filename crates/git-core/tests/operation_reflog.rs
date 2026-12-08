//! Reflog messages of cherry-picks, reverts, the commit concluding a cherry-pick, fold and
//! branch creation (#1406), compared with git's on a twin: `cherry-pick: <subject>`,
//! `revert: <subject>`, `commit (cherry-pick): <subject>`, `commit (amend): <subject>`,
//! `commit: fixup! <subject>` and `branch: Created from <start point>`.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::pick::{PickOutcome, SequenceOutcome};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git_command(dir)
        .env("GIT_EDITOR", "true")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `git <args>` that may stop on a conflict.
fn git_may_stop(dir: &Path, args: &[&str]) {
    test_support::git(dir, args);
}

fn commit_file(dir: &Path, name: &str, contents: &str, message: &str) {
    std::fs::write(dir.join(name), contents).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", message]);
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

/// The issue's repository: `main` (init, main f) checked out, `side` (init, add g, change f),
/// where `change f` conflicts with `main f` in `f`.
fn repo() -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    configure(path);
    commit_file(path, "f", "a\n", "init");
    git(path, &["checkout", "-q", "-b", "side"]);
    commit_file(path, "g", "b\n", "add g");
    commit_file(path, "f", "c\n", "change f");
    git(path, &["checkout", "-q", "main"]);
    commit_file(path, "f", "d\n", "main f");
    let repo = Repository::open(path).unwrap();
    (dir, repo)
}

fn id(dir: &Path, revision: &str) -> String {
    git(dir, &["rev-parse", revision]).trim().to_string()
}

/// The newest `count` reflog messages of `reference`.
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

/// The newest `count` reflog messages of `refs` must match in `ours` and `theirs`. Returns
/// those of the first of `refs`.
fn assert_reflogs_match(ours: &Path, theirs: &Path, refs: &[&str], count: usize) -> Vec<String> {
    for reference in refs {
        assert_eq!(
            reflog(ours, reference, count),
            reflog(theirs, reference, count),
            "{reference}"
        );
    }
    reflog(ours, refs[0], count)
}

fn pick(repo: &Repository, commit: &str) -> PickOutcome {
    git_core::pick::cherry_pick(repo, commit, None, HookOptions::default()).unwrap()
}

#[test]
fn a_cherry_pick_and_a_revert_write_git_s_reflog_messages() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());
    let picked = id(dir.path(), "side~1");
    git(twin_dir.path(), &["cherry-pick", &picked]);
    git(twin_dir.path(), &["revert", "--no-edit", "HEAD"]);

    assert!(matches!(
        pick(&repo, &picked),
        PickOutcome::Committed { .. }
    ));
    let head = id(dir.path(), "HEAD");
    let reverted = git_core::pick::revert(&repo, &head, None, HookOptions::default()).unwrap();
    assert!(matches!(reverted, PickOutcome::Committed { .. }));

    let messages =
        assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/main", "HEAD"], 2);
    assert_eq!(messages, ["revert: Revert \"add g\"", "cherry-pick: add g"]);
}

#[test]
fn a_commit_concluding_a_cherry_pick_says_so() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo();
    let picked = id(dir.path(), "side");
    let (twin_dir, _twin) = common::twin(dir.path());
    git_may_stop(twin_dir.path(), &["cherry-pick", &picked]);
    std::fs::write(twin_dir.path().join("f"), "resolved\n").unwrap();
    git(twin_dir.path(), &["add", "f"]);
    git(twin_dir.path(), &["commit", "-q", "--no-edit"]);

    assert!(matches!(
        pick(&repo, &picked),
        PickOutcome::Conflicted { .. }
    ));
    std::fs::write(dir.path().join("f"), "resolved\n").unwrap();
    git(dir.path(), &["add", "f"]);
    let message = git_core::merge::merge_message(&repo).unwrap();
    let message = git2::message_prettify(message, Some(b'#')).unwrap();
    git_core::commit::commit(&mut repo, &message, HookOptions::default()).unwrap();

    let messages =
        assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/main", "HEAD"], 1);
    assert_eq!(messages, ["commit (cherry-pick): change f"]);
}

#[test]
fn continue_of_a_cherry_pick_sequence_writes_git_s_reflog_messages() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let ids = [id(dir.path(), "side~1"), id(dir.path(), "side")];
    let (twin_dir, _twin) = common::twin(dir.path());
    git_may_stop(twin_dir.path(), &["cherry-pick", &ids[0], &ids[1]]);
    std::fs::write(twin_dir.path().join("f"), "resolved\n").unwrap();
    git(twin_dir.path(), &["add", "f"]);
    git(twin_dir.path(), &["cherry-pick", "--continue"]);

    let run = git_core::pick::cherry_pick_many(&repo, &ids, HookOptions::default());
    assert!(
        matches!(run.outcome, Ok(SequenceOutcome::Conflicted { .. })),
        "{:?}",
        run.outcome
    );
    std::fs::write(dir.path().join("f"), "resolved\n").unwrap();
    git(dir.path(), &["add", "f"]);
    let run = git_core::pick::continue_sequence(&repo, run.state.unwrap(), HookOptions::default());
    assert!(
        matches!(run.outcome, Ok(SequenceOutcome::Completed { .. })),
        "{:?}",
        run.outcome
    );

    let messages =
        assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/main", "HEAD"], 2);
    assert_eq!(
        messages,
        ["commit (cherry-pick): change f", "cherry-pick: add g"]
    );
}

#[test]
fn continue_of_a_revert_sequence_writes_git_s_reflog_messages() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let ids = [id(dir.path(), "side~1"), id(dir.path(), "side")];
    // Make `add g` and `change f` part of main, then `main f2` conflicts with reverting `change f`.
    git(
        dir.path(),
        &["merge", "-q", "-X", "theirs", "--no-edit", "side"],
    );
    commit_file(dir.path(), "f", "e\n", "main f2");
    let (twin_dir, _twin) = common::twin(dir.path());
    git_may_stop(twin_dir.path(), &["revert", "--no-edit", &ids[1], &ids[0]]);
    std::fs::write(twin_dir.path().join("f"), "resolved\n").unwrap();
    git(twin_dir.path(), &["add", "f"]);
    git(twin_dir.path(), &["revert", "--continue", "--no-edit"]);

    let run = git_core::pick::revert_many(&repo, &ids, HookOptions::default());
    assert!(
        matches!(run.outcome, Ok(SequenceOutcome::Conflicted { .. })),
        "{:?}",
        run.outcome
    );
    std::fs::write(dir.path().join("f"), "resolved\n").unwrap();
    git(dir.path(), &["add", "f"]);
    let run = git_core::pick::continue_sequence(&repo, run.state.unwrap(), HookOptions::default());
    assert!(
        matches!(run.outcome, Ok(SequenceOutcome::Completed { .. })),
        "{:?}",
        run.outcome
    );

    let messages =
        assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/main", "HEAD"], 2);
    assert_eq!(
        messages,
        ["revert: Revert \"add g\"", "commit: Revert \"change f\""]
    );
}

#[test]
fn folding_into_the_latest_commit_writes_git_commit_amend_s_reflog_message() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    std::fs::write(dir.path().join("f"), "more\n").unwrap();
    git(dir.path(), &["add", "f"]);
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["commit", "-q", "--amend", "--no-edit"]);

    let head = id(dir.path(), "HEAD");
    git_core::fold::fold_staged_into(&repo, &head, HookOptions::default()).unwrap();

    let messages =
        assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/main", "HEAD"], 1);
    assert_eq!(messages, ["commit (amend): main f"]);
}

/// The fixup commit's entry comes before the rebase's own entry in the branch's reflog.
#[test]
fn folding_into_an_older_commit_writes_git_commit_fixup_s_reflog_message() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    commit_file(dir.path(), "h", "h\n", "add h");
    std::fs::write(dir.path().join("f"), "more\n").unwrap();
    git(dir.path(), &["add", "f"]);
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["commit", "-q", "--fixup", "HEAD~1"]);

    let target = id(dir.path(), "HEAD~1");
    git_core::fold::fold_staged_into(&repo, &target, HookOptions::default()).unwrap();

    let theirs = reflog(twin_dir.path(), "refs/heads/main", 1);
    assert_eq!(theirs, ["commit: fixup! main f"]);
    let ours = reflog(dir.path(), "refs/heads/main", 2);
    assert_eq!(ours[1], theirs[0], "{ours:?}");
}

/// `refs/remotes/origin/x` at `side`.
fn with_remote_branch(dir: &Path) {
    git(dir, &["update-ref", "refs/remotes/origin/x", "side"]);
}

#[test]
fn a_branch_created_from_a_branch_names_it_as_git_branch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["branch", "x", "side"]);
    git_core::branch::create_branch_only(&repo, "x", "side").unwrap();
    let messages = assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/x"], 1);
    assert_eq!(messages, ["branch: Created from side"]);
}

#[test]
fn a_branch_created_from_head_says_head_as_git_branch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["switch", "-q", "-c", "x", "HEAD"]);
    git_core::branch::create_branch(&repo, "x", "HEAD").unwrap();
    let messages = assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/x", "HEAD"], 1);
    assert_eq!(messages, ["branch: Created from HEAD"]);
}

#[test]
fn a_branch_created_from_a_commit_names_its_id_as_git_branch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let commit = id(dir.path(), "side~1");
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["branch", "x", &commit]);
    git_core::branch::create_branch_only(&repo, "x", &commit).unwrap();
    let messages = assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/x"], 1);
    assert_eq!(messages, [format!("branch: Created from {commit}")]);
}

/// The app names a remote-tracking branch by its full ref so that a tag of the same name can't
/// win (#1331); the message names it as it is typed for git: `origin/x`.
#[test]
fn a_branch_created_from_a_remote_tracking_branch_names_it_by_its_short_name() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    with_remote_branch(dir.path());
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["switch", "-q", "-c", "x", "origin/x"]);
    git_core::branch::create_branch(&repo, "x", "refs/remotes/origin/x").unwrap();
    let messages = assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/x", "HEAD"], 1);
    assert_eq!(messages, ["branch: Created from origin/x"]);
}

#[test]
fn a_worktree_s_new_branch_names_its_start_point_as_git_worktree_add_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());
    let places = TempDir::new().unwrap();
    let theirs = places.path().join("theirs");
    git(
        twin_dir.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "x",
            theirs.to_str().unwrap(),
            "side",
        ],
    );
    let ours = places.path().join("ours");
    git_core::worktree::create_worktree(&repo, "ours", &ours, "x", Some("side")).unwrap();
    let messages = assert_reflogs_match(dir.path(), twin_dir.path(), &["refs/heads/x"], 1);
    assert_eq!(messages, ["branch: Created from side"]);
}

/// "Pull → Merge" that fast-forwards (`pull.ff=only` asked for it) writes `git pull`'s message.
#[test]
fn a_fast_forward_of_a_pull_merge_writes_git_pull_s_reflog_message() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = TempDir::new().unwrap();
    let up = root.path().join("up");
    std::fs::create_dir(&up).unwrap();
    git(&up, &["init", "-q", "-b", "main"]);
    configure(&up);
    commit_file(&up, "a", "a\n", "init");
    let clone = root.path().join("clone");
    git(
        root.path(),
        &["clone", "-q", up.to_str().unwrap(), clone.to_str().unwrap()],
    );
    configure(&clone);
    commit_file(&up, "b", "b\n", "upstream work");
    git(&clone, &["fetch", "-q"]);
    git(&clone, &["config", "pull.ff", "only"]);
    let (twin_dir, _twin) = common::twin(&clone);
    git(twin_dir.path(), &["pull"]);

    let repo = Repository::open(&clone).unwrap();
    let options = git_core::merge::MergeOptions {
        fast_forward: git_core::merge::FastForward::Only,
        pull: true,
        ..Default::default()
    };
    let outcome = git_core::merge::start_merge(&repo, "refs/remotes/origin/main", options).unwrap();
    assert_eq!(outcome, git_core::merge::MergeOutcome::FastForwarded);
    let messages = assert_reflogs_match(&clone, twin_dir.path(), &["refs/heads/main", "HEAD"], 1);
    assert_eq!(messages, ["pull: Fast-forward"]);
}
