//! `pre-rebase` and `post-rewrite` (#1360), compared with git in a twin of the same repository:
//! `pre-rebase <upstream>` runs before a rebase changes anything and refuses it when it fails
//! (`--no-verify` skips it); `post-rewrite rebase` runs once a rebase is over, with an
//! `<old> <new>` line on its input for each rewritten commit, and `post-rewrite amend` after an
//! amend, after `post-commit`. A failing `post-rewrite` changes nothing.
//!
//! The rebased commits get new ids (another committer time), so each `<new>` id is compared as
//! the subject of its commit, or ([`normalized_log`]) by the order the new commits appear. As
//! git's sequencer, a rebase also runs `post-checkout` when it detaches at its base, and
//! `post-commit` and, for each commit it amends while squashing or rewording,
//! `post-rewrite amend` (#1368).

#![cfg(unix)]

mod common;

use std::path::Path;

use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::rebase::{RebaseAction, RebasePlanEntry, RebaseStepResult};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn commit_file(dir: &Path, name: &str, contents: &str, message: &str) {
    common::write_file(dir, name, contents);
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// The rebase's own hooks (see [`SEQUENCER`] for those of its commits and checkout).
const REBASE: [&str; 2] = ["pre-rebase", "post-rewrite"];
/// An amend's.
const AMEND: [&str; 2] = ["post-commit", "post-rewrite"];

/// Hooks `names` that append `<name> <argument count> <arguments>` (and, for `post-rewrite`,
/// their input) to `.git/hook-log`; `failing` ones then exit 1.
fn install_hooks(dir: &Path, names: &[&str], failing: &[&str]) {
    for &name in names {
        let mut body = format!("echo \"{name} $# $*\" >> .git/hook-log");
        if name == "post-rewrite" {
            body.push_str("\ncat >> .git/hook-log");
        }
        if failing.contains(&name) {
            body.push_str("\necho \"no rebasing here\"\nexit 1");
        }
        common::install_hook(&dir.join(".git/hooks"), name, &body);
    }
}

/// `main`: a, m; `topic`: t1, t2, t3 on a. HEAD on `topic`, hooks logging.
fn repo() -> (tempfile::TempDir, Repository) {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(path, &["config", key, value]);
    }
    commit_file(path, "a", "a\n", "a");
    git(path, &["switch", "-q", "-c", "topic"]);
    commit_file(path, "t1", "t1\n", "t1");
    commit_file(path, "t2", "t2\n", "t2");
    commit_file(path, "t3", "t3\n", "t3");
    git(path, &["switch", "-q", "main"]);
    commit_file(path, "m", "m\n", "m");
    git(path, &["switch", "-q", "topic"]);
    let repo = Repository::open(path).unwrap();
    (dir, repo)
}

/// The hook log, each `<old> <new>` line's new id replaced by its commit's subject; with
/// `skip_amend`, without git's `post-rewrite amend` runs (and their input).
fn log(dir: &Path, skip_amend: bool) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join(".git/hook-log")).unwrap_or_default();
    let mut lines = Vec::new();
    let mut in_amend = false;
    for line in text.lines() {
        let pair: Vec<&str> = line.split(' ').collect();
        let is_pair = pair.len() == 2 && pair.iter().all(|id| id.len() == 40);
        if !is_pair {
            in_amend = skip_amend && line == "post-rewrite 1 amend";
            if in_amend {
                continue;
            }
            lines.push(line.to_string());
            continue;
        }
        if in_amend {
            continue;
        }
        let subject = git_out(dir, &["log", "-1", "--format=%s", pair[1]]);
        lines.push(format!("{} -> {}", pair[0], subject.trim()));
    }
    lines
}

/// The commits since `main`, `actions` by subject (`Pick` otherwise).
fn plan(repo: &Repository, actions: &[(&str, RebaseAction)]) -> Vec<RebasePlanEntry> {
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

fn id(dir: &Path, name: &str) -> String {
    git_out(dir, &["rev-parse", name]).trim().to_string()
}

/// `git rebase -i main` in `dir`, its todo edited by `sequence` (a sed script) and its messages
/// by `editor`.
fn git_interactive(dir: &Path, sequence: &str, editor: &str) {
    let output = test_support::git_command(dir)
        .args(["rebase", "-q", "-i", "main"])
        .env("GIT_SEQUENCE_EDITOR", format!("sed -i -e '{sequence}'"))
        .env("GIT_EDITOR", editor)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_rebase_runs_pre_rebase_and_post_rewrite_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &REBASE, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["rebase", "-q", "main"]);

    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = log(dir.path(), false);
    assert_eq!(ours, log(twin_dir.path(), false));
    let t1 = id(dir.path(), "topic@{1}~2");
    assert_eq!(ours[0], "pre-rebase 1 main");
    assert_eq!(ours[1], "post-rewrite 1 rebase");
    assert_eq!(ours[2], format!("{t1} -> t1"));
    assert_eq!(ours.len(), 5);
}

/// Squashed commits map to the commit they became; a dropped one isn't listed.
#[test]
fn a_rebase_that_squashes_and_drops_lists_what_git_lists() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &REBASE, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let known = known_commits(dir.path());
    git_interactive(twin_dir.path(), "2s/^pick/squash/;3s/^pick/drop/", "true");

    let actions = [("t2", RebaseAction::Squash), ("t3", RebaseAction::Drop)];
    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(
        normalized_log(dir.path(), &known),
        normalized_log(twin_dir.path(), &known)
    );
    let ours = log(dir.path(), true);
    assert_eq!(ours, log(twin_dir.path(), true));
    let old = |name: &str| id(dir.path(), &format!("topic@{{1}}{name}"));
    assert_eq!(
        ours,
        [
            "pre-rebase 1 main".to_string(),
            "post-rewrite 1 rebase".to_string(),
            format!("{} -> t1", old("~2")),
            format!("{} -> t1", old("~1")),
        ]
    );
}

#[test]
fn a_rebase_that_rewords_lists_what_git_lists() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &REBASE, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let known = known_commits(dir.path());
    git_interactive(twin_dir.path(), "1s/^pick/reword/", "sed -i -e 1s/.*/T1/");

    let actions = [(
        "t1",
        RebaseAction::Reword {
            message: "T1\n".to_string(),
        },
    )];
    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(
        normalized_log(dir.path(), &known),
        normalized_log(twin_dir.path(), &known)
    );
    let ours = log(dir.path(), true);
    assert_eq!(ours, log(twin_dir.path(), true));
    assert_eq!(ours[2], format!("{} -> T1", id(dir.path(), "topic@{1}~2")));
}

/// A rebase paused at a conflict runs `post-rewrite` once, when Continue finishes it, listing
/// every commit.
#[test]
fn a_rebase_continued_after_a_conflict_runs_post_rewrite_once_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["switch", "-q", "topic"]);
    commit_file(dir.path(), "m", "topic's m\n", "t4");
    install_hooks(dir.path(), &REBASE, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let paused = test_support::git(twin_dir.path(), &["rebase", "-q", "main"]);
    assert!(!paused.status.success(), "git should stop at the conflict");

    let (mut state, step) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap();
    assert!(
        matches!(step, RebaseStepResult::Conflicted { .. }),
        "{step:?}"
    );
    assert_eq!(log(dir.path(), false), log(twin_dir.path(), false));
    assert_eq!(log(dir.path(), false), ["pre-rebase 1 main"]);

    for path in [dir.path(), twin_dir.path()] {
        common::write_file(path, "m", "resolved\n");
        git(path, &["add", "m"]);
    }
    let output = test_support::git_command(twin_dir.path())
        .args(["rebase", "--continue"])
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let step = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = log(dir.path(), false);
    assert_eq!(ours, log(twin_dir.path(), true));
    assert_eq!(ours.len(), 6);
    assert_eq!(ours[1], "post-rewrite 1 rebase");
}

/// The commits rewritten before the pause are listed too when the paused rebase was saved and
/// loaded again in between (an app restart).
#[test]
fn post_rewrite_lists_the_steps_landed_before_a_restart() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    commit_file(dir.path(), "m", "topic's m\n", "t4");
    install_hooks(dir.path(), &REBASE, &[]);
    let (state, _) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap();
    let saved = git_core::rebase_file::encode(&state).unwrap();
    let mut state = git_core::rebase_file::decode(&saved, &repo).unwrap();
    common::write_file(dir.path(), "m", "resolved\n");
    git(dir.path(), &["add", "m"]);

    let step = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let old = |name: &str| id(dir.path(), &format!("topic@{{1}}{name}"));
    assert_eq!(
        log(dir.path(), false),
        [
            "pre-rebase 1 main".to_string(),
            "post-rewrite 1 rebase".to_string(),
            format!("{} -> t1", old("~3")),
            format!("{} -> t2", old("~2")),
            format!("{} -> t3", old("~1")),
            format!("{} -> t4", old("")),
        ]
    );
}

#[test]
fn a_failing_pre_rebase_refuses_the_rebase_and_changes_nothing_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &REBASE, &["pre-rebase"]);
    let tip = id(dir.path(), "topic");
    let (twin_dir, _twin) = common::twin(dir.path());
    let refused = test_support::git(twin_dir.path(), &["rebase", "-q", "main"]);
    assert!(!refused.status.success());

    let error = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap_err();

    assert_eq!(error.to_string(), "The pre-rebase hook refused the rebase.");
    assert!(
        format!("{error:?}").contains("no rebasing here"),
        "{error:?}"
    );
    assert_eq!(log(dir.path(), false), log(twin_dir.path(), false));
    assert_eq!(log(dir.path(), false), ["pre-rebase 1 main"]);
    assert_eq!(
        git_out(dir.path(), &["symbolic-ref", "HEAD"]),
        "refs/heads/topic\n"
    );
    assert_eq!(id(dir.path(), "topic"), tip);
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    assert_eq!(git_out(dir.path(), &["status", "--porcelain"]), "");
    let orig_head =
        |dir: &Path| test_support::git(dir, &["rev-parse", "-q", "--verify", "ORIG_HEAD"]).stdout;
    assert_eq!(orig_head(dir.path()), orig_head(twin_dir.path()));
}

/// `git rebase --no-verify`: no `pre-rebase`; `post-rewrite` still runs.
#[test]
fn no_verify_skips_pre_rebase_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &REBASE, &["pre-rebase"]);
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["rebase", "-q", "--no-verify", "main"]);

    let hooks = HookOptions {
        no_verify: true,
        ..HookOptions::default()
    };
    let (_, step) =
        git_core::rebase::start_rebase_with(&repo, "main", plan(&repo, &[]), hooks).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = log(dir.path(), false);
    assert_eq!(ours, log(twin_dir.path(), false));
    assert_eq!(ours[0], "post-rewrite 1 rebase");
}

/// A commit that becomes empty on the new base is left out and not listed, as git lists it.
#[test]
fn a_rebase_lists_no_commit_that_became_empty_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "main"]);
    common::write_file(path, "n", "n\n");
    git(path, &["add", "n"]);
    commit_file(path, "a", "a2\n", "a2 and n");
    git(path, &["switch", "-q", "topic"]);
    commit_file(path, "a", "a2\n", "a2");
    install_hooks(path, &REBASE, &[]);
    let (twin_dir, _twin) = common::twin(path);
    git(twin_dir.path(), &["rebase", "-q", "main"]);

    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = log(path, false);
    assert_eq!(ours, log(twin_dir.path(), false));
    assert_eq!(ours.len(), 5, "{ours:?}");
    assert!(!ours.iter().any(|line| line.ends_with("-> a2")), "{ours:?}");
}

/// A rebase that rewrites nothing (its only commit is already upstream) runs no `post-rewrite`,
/// as git runs none.
#[test]
fn a_rebase_that_rewrites_nothing_runs_no_post_rewrite_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["switch", "-q", "-c", "copy", "main~1"]);
    commit_file(path, "m", "m\n", "m again");
    install_hooks(path, &REBASE, &[]);
    let (twin_dir, _twin) = common::twin(path);
    git(twin_dir.path(), &["rebase", "-q", "main"]);

    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(log(path, false), log(twin_dir.path(), false));
    assert_eq!(log(path, false), ["pre-rebase 1 main"]);
}

/// A commit split into parts maps to its last part; an edit that keeps nothing of the commit
/// drops it, and it isn't listed.
#[test]
fn a_split_lists_the_last_part_and_an_emptied_edit_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &REBASE, &[]);
    let t1 = id(dir.path(), "topic~2");
    let mut edit_t1 = plan(&repo, &[("t1", RebaseAction::Edit)]);
    let (mut state, step) = git_core::rebase::start_rebase(&repo, "main", edit_t1.clone()).unwrap();
    assert_eq!(step, RebaseStepResult::PausedForEdit);

    git_core::rebase::rebase_commit_part(&repo, &mut state, "the part", HookOptions::default())
        .unwrap();
    let step = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = log(dir.path(), false);
    assert_eq!(ours[1], "post-rewrite 1 rebase");
    assert_eq!(ours[2], format!("{t1} -> the part"));
    assert_eq!(ours.len(), 5, "{ours:?}");

    std::fs::remove_file(dir.path().join(".git/hook-log")).unwrap();
    git(dir.path(), &["reset", "-q", "--hard", "topic@{1}"]);
    edit_t1 = plan(&repo, &[("t1", RebaseAction::Edit)]);
    let (mut state, _) = git_core::rebase::start_rebase(&repo, "main", edit_t1).unwrap();
    git(dir.path(), &["rm", "-q", "--cached", "t1"]);
    let step = git_core::rebase::rebase_continue_with_rest(
        &repo,
        &mut state,
        None,
        Some(git_core::rebase::EditRest::Discard),
        HookOptions::default(),
    )
    .unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = log(dir.path(), false);
    assert_eq!(ours[1], "post-rewrite 1 rebase");
    assert_eq!(ours.len(), 4, "{ours:?}");
    assert!(!ours.iter().any(|line| line.starts_with(&t1)), "{ours:?}");
}

#[test]
fn a_failing_post_rewrite_is_ignored_as_git_ignores_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &REBASE, &["post-rewrite"]);

    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(
        git_out(dir.path(), &["symbolic-ref", "HEAD"]),
        "refs/heads/topic\n"
    );
    assert_eq!(log(dir.path(), false)[1], "post-rewrite 1 rebase");
}

#[test]
fn an_amend_runs_post_rewrite_after_post_commit_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &AMEND, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    git(
        twin_dir.path(),
        &["commit", "-q", "--amend", "-m", "t3 again"],
    );

    git_core::commit::amend_head(&repo, "t3 again", None, HookOptions::default()).unwrap();

    let ours = log(dir.path(), false);
    assert_eq!(ours, log(twin_dir.path(), false));
    assert_eq!(
        ours,
        [
            "post-commit 0 ".to_string(),
            "post-rewrite 1 amend".to_string(),
            format!("{} -> t3 again", id(dir.path(), "topic@{1}")),
        ]
    );
}

#[test]
fn a_reword_of_head_runs_post_rewrite_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &AMEND, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    git(
        twin_dir.path(),
        &["commit", "-q", "--amend", "--only", "-m", "T3"],
    );

    git_core::commit::reword_head(&repo, "T3", HookOptions::default()).unwrap();

    assert_eq!(log(dir.path(), false), log(twin_dir.path(), false));
}

/// Fold staged changes into the latest commit is an amend.
#[test]
fn folding_staged_changes_into_head_runs_post_rewrite_amend() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    install_hooks(dir.path(), &REBASE, &[]);
    common::write_file(dir.path(), "t3", "more\n");
    git(dir.path(), &["add", "t3"]);
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["commit", "-q", "--amend", "--no-edit"]);
    let head = id(dir.path(), "HEAD");

    git_core::fold::fold_staged_into(&repo, &head, HookOptions::default()).unwrap();

    let ours = log(dir.path(), false);
    assert_eq!(
        ours,
        ["post-rewrite 1 amend".to_string(), format!("{head} -> t3")]
    );
    assert_eq!(ours, log(twin_dir.path(), false));
}

/// `pull.rebase=merges`: `pre-rebase` gets the upstream's id, as from `git pull`, and
/// `post-rewrite` lists the merge too.
#[test]
fn a_pull_with_rebase_merges_runs_the_hooks_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir) = pulled_clone(
        |path| {
            git(path, &["switch", "-q", "-c", "side"]);
            commit_file(path, "s", "s\n", "s1");
            git(path, &["switch", "-q", "main"]);
            commit_file(path, "l", "l\n", "l1");
            git(
                path,
                &["merge", "-q", "--no-edit", "-m", "merge side", "side"],
            );
        },
        |up| commit_file(up, "u", "u\n", "u1"),
    );
    let ours = assert_rebase_merges_hooks_as_git_pull(dir.path());
    assert_eq!(
        ours[0],
        format!("pre-rebase 1 {}", id(dir.path(), "origin/main"))
    );
    assert_eq!(ours.len(), 5);
}

/// A commit the upstream cherry-picked and one that becomes empty aren't listed, as from
/// `git pull --rebase=merges`.
#[test]
fn a_pull_with_rebase_merges_lists_no_commit_it_left_out() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir) = pulled_clone(
        |path| {
            commit_file(path, "x", "x\n", "picked upstream");
            commit_file(path, "y", "y\n", "kept");
            commit_file(path, "w", "w\n", "becomes empty");
        },
        |up| {
            commit_file(up, "x", "x\n", "the pick");
            common::write_file(up, "v", "v\n");
            git(up, &["add", "v"]);
            commit_file(up, "w", "w\n", "w and v");
        },
    );
    let ours = assert_rebase_merges_hooks_as_git_pull(dir.path());
    let kept = id(dir.path(), "HEAD@{1}~1");
    assert_eq!(
        ours[1..],
        [
            "post-rewrite 1 rebase".to_string(),
            format!("{kept} -> kept"),
        ]
    );
}

/// `up` (a), cloned, with `local` run in the clone and `upstream` in `up`, then fetched; HEAD
/// on `main`, hooks logging.
fn pulled_clone(
    local: impl Fn(&Path),
    upstream: impl Fn(&Path),
) -> (tempfile::TempDir, tempfile::TempDir) {
    let (up_dir, _up) = common::init_repo();
    git(up_dir.path(), &["checkout", "-q", "-b", "main"]);
    commit_file(up_dir.path(), "a", "a\n", "a");
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path();
    git(path, &["clone", "-q", up_dir.path().to_str().unwrap(), "."]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(path, &["config", key, value]);
    }
    local(path);
    upstream(up_dir.path());
    git(path, &["fetch", "-q"]);
    install_hooks(path, &REBASE, &[]);
    (up_dir, dir)
}

/// `rebase_merges` onto `origin/main` here and `git pull --rebase=merges` in a twin; the hook
/// logs must match. Returns ours.
fn assert_rebase_merges_hooks_as_git_pull(path: &Path) -> Vec<String> {
    let repo = Repository::open(path).unwrap();
    let (twin_dir, _twin) = common::twin(path);
    git(twin_dir.path(), &["pull", "-q", "--rebase=merges"]);

    let step = git_core::pull_rebase::rebase_merges(
        &repo,
        "refs/remotes/origin/main",
        HookOptions::default(),
    )
    .unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = log(path, false);
    assert_eq!(ours, log(twin_dir.path(), false));
    ours
}

/// Every hook git's sequencer runs after a commit or a checkout, with the rebase's own (#1368).
const SEQUENCER: [&str; 4] = ["pre-rebase", "post-checkout", "post-commit", "post-rewrite"];

/// The commits `dir` has now (every ref and reflog), by id: their subjects.
fn known_commits(dir: &Path) -> std::collections::HashMap<String, String> {
    git_out(dir, &["log", "--all", "--reflog", "--format=%H %s"])
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(id, subject)| (id.to_string(), subject.to_string()))
        .collect()
}

/// The hook log with each commit id replaced: one of `known` by `<subject>`, a commit the
/// operation made by `new<n>`, numbered in the order they first appear. git's commits and
/// Browsitory's have other ids (another committer time), so this compares which commit each
/// hook got, intermediate ones included.
fn normalized_log(dir: &Path, known: &std::collections::HashMap<String, String>) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join(".git/hook-log")).unwrap_or_default();
    let mut made: Vec<String> = Vec::new();
    text.lines()
        .map(|line| {
            line.split(' ')
                .map(|word| {
                    let is_id = word.len() == 40 && word.bytes().all(|b| b.is_ascii_hexdigit());
                    if !is_id {
                        return word.to_string();
                    }
                    if let Some(subject) = known.get(word) {
                        return format!("<{subject}>");
                    }
                    let n = match made.iter().position(|id| id == word) {
                        Some(n) => n,
                        None => {
                            made.push(word.to_string());
                            made.len() - 1
                        }
                    };
                    format!("new{}", n + 1)
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// [`repo`] with the sequencer's hooks, its twin, and the commits both have.
fn sequencer_twins() -> (
    tempfile::TempDir,
    Repository,
    tempfile::TempDir,
    std::collections::HashMap<String, String>,
) {
    let (dir, repo) = repo();
    install_hooks(dir.path(), &SEQUENCER, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let known = known_commits(dir.path());
    (dir, repo, twin_dir, known)
}

#[test]
fn a_rebase_runs_post_checkout_and_post_commit_as_git_s_sequencer_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, twin_dir, known) = sequencer_twins();
    git(twin_dir.path(), &["rebase", "-q", "main"]);

    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = normalized_log(dir.path(), &known);
    assert_eq!(ours, normalized_log(twin_dir.path(), &known));
    assert_eq!(
        ours,
        [
            "pre-rebase 1 main",
            "post-checkout 3 <t3> <m> 1",
            "post-commit 0 ",
            "post-commit 0 ",
            "post-commit 0 ",
            "post-rewrite 1 rebase",
            "<t1> new1",
            "<t2> new2",
            "<t3> new3",
        ]
    );
}

/// git's squash and fixup amend the commit before, each amend a `post-commit` and a
/// `post-rewrite amend <before> <after>`.
#[test]
fn a_rebase_that_squashes_runs_post_rewrite_amend_per_step_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, twin_dir, known) = sequencer_twins();
    git_interactive(twin_dir.path(), "2s/^pick/squash/;3s/^pick/fixup/", "true");

    let actions = [("t2", RebaseAction::Squash), ("t3", RebaseAction::Fixup)];
    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = normalized_log(dir.path(), &known);
    assert_eq!(ours, normalized_log(twin_dir.path(), &known));
    assert_eq!(
        ours,
        [
            "pre-rebase 1 main",
            "post-checkout 3 <t3> <m> 1",
            "post-commit 0 ",
            "post-commit 0 ",
            "post-rewrite 1 amend",
            "new1 new2",
            "post-commit 0 ",
            "post-rewrite 1 amend",
            "new2 new3",
            "post-rewrite 1 rebase",
            "<t1> new3",
            "<t2> new3",
            "<t3> new3",
        ]
    );
}

/// A dropped commit between the leader and its fixup changes nothing.
#[test]
fn a_fixup_past_a_dropped_commit_runs_the_hooks_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, twin_dir, known) = sequencer_twins();
    git_interactive(twin_dir.path(), "2s/^pick/drop/;3s/^pick/fixup/", "true");

    let actions = [("t2", RebaseAction::Drop), ("t3", RebaseAction::Fixup)];
    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(
        normalized_log(dir.path(), &known),
        normalized_log(twin_dir.path(), &known)
    );
}

/// git picks a reworded commit, then amends it with the new message.
#[test]
fn a_rebase_that_rewords_runs_the_hooks_of_git_s_pick_and_amend() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, twin_dir, known) = sequencer_twins();
    git_interactive(twin_dir.path(), "2s/^pick/reword/", "sed -i -e 1s/.*/T2/");

    let actions = [(
        "t2",
        RebaseAction::Reword {
            message: "T2\n".to_string(),
        },
    )];
    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = normalized_log(dir.path(), &known);
    assert_eq!(ours, normalized_log(twin_dir.path(), &known));
    assert_eq!(
        ours[3..8],
        [
            "post-commit 0 ",
            "post-commit 0 ",
            "post-rewrite 1 amend",
            "new1 new2",
            "post-commit 0 ",
        ]
    );
}

#[test]
fn a_reworded_leader_squashed_runs_the_hooks_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, twin_dir, known) = sequencer_twins();
    git_interactive(
        twin_dir.path(),
        "1s/^pick/reword/;2s/^pick/squash/",
        "sed -i -e 1s/.*/T1/",
    );

    let actions = [
        (
            "t1",
            RebaseAction::Reword {
                message: "T1\n".to_string(),
            },
        ),
        ("t2", RebaseAction::Squash),
    ];
    let (_, step) = git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(
        normalized_log(dir.path(), &known),
        normalized_log(twin_dir.path(), &known)
    );
}

/// The step Continue commits runs `post-commit` too; a fixup that stopped at a conflict is
/// amended, as git's `rebase --continue` amends it.
#[test]
fn continuing_after_a_conflict_runs_the_hooks_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for (sequence, actions) in [
        ("", vec![]),
        (
            "4s/^pick/fixup/;5s/^pick/fixup/",
            vec![("t4", RebaseAction::Fixup), ("t5", RebaseAction::Fixup)],
        ),
    ] {
        let (dir, repo) = repo();
        commit_file(dir.path(), "m", "topic's m\n", "t4");
        commit_file(dir.path(), "t5", "t5\n", "t5");
        install_hooks(dir.path(), &SEQUENCER, &[]);
        let (twin_dir, _twin) = common::twin(dir.path());
        let known = known_commits(dir.path());
        let output = test_support::git_command(twin_dir.path())
            .args(["rebase", "-q", "-i", "main"])
            .env("GIT_SEQUENCE_EDITOR", format!("sed -i -e '{sequence}'"))
            .env("GIT_EDITOR", "true")
            .output()
            .unwrap();
        assert!(!output.status.success(), "git should stop at the conflict");

        let (mut state, step) =
            git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();
        assert!(
            matches!(step, RebaseStepResult::Conflicted { .. }),
            "{step:?}"
        );
        for path in [dir.path(), twin_dir.path()] {
            common::write_file(path, "m", "resolved\n");
            git(path, &["add", "m"]);
        }
        let output = test_support::git_command(twin_dir.path())
            .args(["rebase", "--continue"])
            .env("GIT_EDITOR", "true")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let step = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();

        assert_eq!(step, RebaseStepResult::Done);
        assert_eq!(
            normalized_log(dir.path(), &known),
            normalized_log(twin_dir.path(), &known),
            "{sequence}"
        );
    }
}

/// A branch behind the base: git fast-forwards it, running `post-checkout` only.
#[test]
fn a_rebase_that_fast_forwards_runs_post_checkout_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["switch", "-q", "-c", "behind", "main~1"]);
    install_hooks(dir.path(), &SEQUENCER, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let known = known_commits(dir.path());
    git(twin_dir.path(), &["rebase", "-q", "main"]);

    let (_, step) = git_core::rebase::start_rebase(&repo, "main", Vec::new()).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = normalized_log(dir.path(), &known);
    assert_eq!(ours, normalized_log(twin_dir.path(), &known));
    assert_eq!(ours, ["pre-rebase 1 main", "post-checkout 3 <a> <m> 1"]);
}

/// `--no-verify` skips `pre-rebase` only.
#[test]
fn no_verify_keeps_post_checkout_and_post_commit_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, twin_dir, known) = sequencer_twins();
    git(twin_dir.path(), &["rebase", "-q", "--no-verify", "main"]);

    let hooks = HookOptions {
        no_verify: true,
        ..HookOptions::default()
    };
    let (_, step) =
        git_core::rebase::start_rebase_with(&repo, "main", plan(&repo, &[]), hooks).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = normalized_log(dir.path(), &known);
    assert_eq!(ours, normalized_log(twin_dir.path(), &known));
    assert_eq!(ours[0], "post-checkout 3 <t3> <m> 1");
}

/// An edit stop holds the step's changes staged, uncommitted (#882, #884): its commit, and its
/// `post-commit`, come with Continue, and a changed step is one commit, not git's pick and
/// amend. Owner decision (#1368): git runs `post-commit` at the stop and, for a changed step,
/// `post-commit` and `post-rewrite amend` at Continue.
#[test]
fn an_edit_stop_commits_its_step_once_at_continue() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, _twin_dir, known) = sequencer_twins();
    let actions = [("t2", RebaseAction::Edit)];
    let (mut state, step) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();
    assert_eq!(step, RebaseStepResult::PausedForEdit);
    assert_eq!(
        normalized_log(dir.path(), &known),
        [
            "pre-rebase 1 main",
            "post-checkout 3 <t3> <m> 1",
            "post-commit 0 "
        ]
    );
    common::write_file(dir.path(), "t2", "more\n");
    git(dir.path(), &["add", "t2"]);

    let step = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(
        normalized_log(dir.path(), &known)[3..],
        [
            "post-commit 0 ",
            "post-commit 0 ",
            "post-rewrite 1 rebase",
            "<t1> new1",
            "<t2> new2",
            "<t3> new3",
        ]
    );
}

/// `git pull --rebase`: `post-checkout <tip> <upstream> 1`, `post-commit` per commit.
#[test]
fn a_pull_s_rebase_runs_post_checkout_and_post_commit_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir) = pulled_clone(
        |path| {
            commit_file(path, "l1", "l\n", "l1");
            commit_file(path, "l2", "l\n", "l2");
        },
        |up| commit_file(up, "u", "u\n", "u1"),
    );
    install_hooks(dir.path(), &SEQUENCER, &[]);
    let repo = Repository::open(dir.path()).unwrap();
    let (twin_dir, _twin) = common::twin(dir.path());
    let known = known_commits(dir.path());
    git(twin_dir.path(), &["pull", "-q", "--rebase"]);

    let (_, step) = git_core::pull_rebase::start_pull_rebase(
        &repo,
        "refs/remotes/origin/main",
        HookOptions::default(),
    )
    .unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = normalized_log(dir.path(), &known);
    assert_eq!(ours, normalized_log(twin_dir.path(), &known));
    assert_eq!(ours[1], "post-checkout 3 <l2> <u1> 1");
}

/// `git pull --rebase=merges`: `post-commit` for the merge it makes again too.
#[test]
fn a_pull_with_rebase_merges_runs_post_checkout_and_post_commit_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir) = pulled_clone(
        |path| {
            git(path, &["switch", "-q", "-c", "side"]);
            commit_file(path, "s", "s\n", "s1");
            git(path, &["switch", "-q", "main"]);
            commit_file(path, "l", "l\n", "l1");
            git(
                path,
                &["merge", "-q", "--no-edit", "-m", "merge side", "side"],
            );
        },
        |up| commit_file(up, "u", "u\n", "u1"),
    );
    install_hooks(dir.path(), &SEQUENCER, &[]);
    let repo = Repository::open(dir.path()).unwrap();
    let (twin_dir, _twin) = common::twin(dir.path());
    let known = known_commits(dir.path());
    git(twin_dir.path(), &["pull", "-q", "--rebase=merges"]);

    let step = git_core::pull_rebase::rebase_merges(
        &repo,
        "refs/remotes/origin/main",
        HookOptions::default(),
    )
    .unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    let ours = normalized_log(dir.path(), &known);
    assert_eq!(ours, normalized_log(twin_dir.path(), &known));
    assert_eq!(ours[1], "post-checkout 3 <merge side> <u1> 1");
    assert_eq!(
        ours.iter().filter(|line| *line == "post-commit 0 ").count(),
        3
    );
}

/// A reword that stopped at a conflict lands with its new message once continued, in one
/// commit, as git's `rebase --continue` commits it.
#[test]
fn a_reword_continued_after_a_conflict_runs_the_hooks_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    commit_file(dir.path(), "m", "topic's m\n", "t4");
    install_hooks(dir.path(), &SEQUENCER, &[]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let known = known_commits(dir.path());
    let output = test_support::git_command(twin_dir.path())
        .args(["rebase", "-q", "-i", "main"])
        .env("GIT_SEQUENCE_EDITOR", "sed -i -e '4s/^pick/reword/'")
        .env("GIT_EDITOR", "sed -i -e 1s/.*/T4/")
        .output()
        .unwrap();
    assert!(!output.status.success(), "git should stop at the conflict");

    let actions = [(
        "t4",
        RebaseAction::Reword {
            message: "T4\n".to_string(),
        },
    )];
    let (mut state, step) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &actions)).unwrap();
    assert!(
        matches!(step, RebaseStepResult::Conflicted { .. }),
        "{step:?}"
    );
    for path in [dir.path(), twin_dir.path()] {
        common::write_file(path, "m", "resolved\n");
        git(path, &["add", "m"]);
    }
    let output = test_support::git_command(twin_dir.path())
        .args(["rebase", "--continue"])
        .env("GIT_EDITOR", "sed -i -e 1s/.*/T4/")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let step = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(
        normalized_log(dir.path(), &known),
        normalized_log(twin_dir.path(), &known)
    );
    for path in [dir.path(), twin_dir.path()] {
        assert_eq!(git_out(path, &["log", "-1", "--format=%s"]), "T4\n");
    }
}
