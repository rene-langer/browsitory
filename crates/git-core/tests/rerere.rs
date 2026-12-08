//! git's rerere (#1404): a conflict resolution recorded by the git CLI is replayed by the app's
//! merge, cherry-pick, revert, rebase step and stash apply, and one resolved and committed in
//! the app is recorded so that git replays it. Each case runs the same operation with git
//! (2.56.1 here) on a twin of the repository and compares what both leave: every file under
//! `.git/rr-cache`, `MERGE_RR`, the index and the work-tree file.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::commit::{commit_with, CommitHookSet};
use git_core::hooks::HookOptions;
use git_core::merge::{abort_merge, mark_resolved, start_merge, MergeOptions, MergeOutcome};
use git_core::pick::PickOutcome;
use git_core::rebase::{RebaseAction, RebasePlanEntry, RebaseState, RebaseStepResult};
use git_core::stash::StashApplyOutcome;
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `git <args>`, which is expected to stop with conflicts.
fn git_conflicted(dir: &Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(
        !output.status.success(),
        "git {args:?} didn't stop: {output:?}"
    );
}

fn commit_file(dir: &Path, name: &str, contents: &str, message: &str) -> String {
    std::fs::write(dir.join(name), contents).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", message]);
    git(dir, &["rev-parse", "HEAD"]).trim().to_string()
}

/// The issue's repository with `rerere.enabled`: `main` (init `a`, main `c`) checked out and
/// `feat` (init, feat `b`), so merging `feat` conflicts in `f`.
fn repo() -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
        ("core.autocrlf", "false"),
        ("rerere.enabled", "true"),
    ] {
        git(path, &["config", key, value]);
    }
    commit_file(path, "f", "a\n", "init");
    git(path, &["checkout", "-q", "-b", "feat"]);
    commit_file(path, "f", "b\n", "feat");
    git(path, &["checkout", "-q", "main"]);
    commit_file(path, "f", "c\n", "main");
    let repo = Repository::open(path).unwrap();
    (dir, repo)
}

/// git records the resolution `resolved` of merging `feat`, then the merge is undone.
fn record_with_git(dir: &Path) {
    git_conflicted(dir, &["merge", "-q", "feat"]);
    std::fs::write(dir.join("f"), "resolved\n").unwrap();
    git(dir, &["add", "f"]);
    git(dir, &["commit", "-q", "-m", "merged"]);
    git(dir, &["reset", "-q", "--hard", "HEAD~1"]);
}

/// Every file under `.git/rr-cache` with its content, and `MERGE_RR` (`None` when missing).
type RerereState = (Vec<(String, Vec<u8>)>, Option<Vec<u8>>);

fn rerere_state(dir: &Path) -> RerereState {
    fn walk(root: &Path, dir: &Path, files: &mut Vec<(String, Vec<u8>)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                files.push((name.replace('\\', "/"), std::fs::read(&path).unwrap()));
            }
        }
    }
    let root = dir.join(".git/rr-cache");
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    files.sort();
    (files, std::fs::read(dir.join(".git/MERGE_RR")).ok())
}

/// The index (`git ls-files -s`), `git status --porcelain` and the content of `f`.
fn tree_state(dir: &Path) -> (String, String, String) {
    (
        git(dir, &["ls-files", "-s"]),
        git(dir, &["status", "--porcelain"]),
        read_f(dir),
    )
}

fn read_f(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("f")).unwrap()
}

fn assert_as_git(dir: &Path, twin: &Path) {
    assert_eq!(
        rerere_state(dir),
        rerere_state(twin),
        "rr-cache and MERGE_RR"
    );
    assert_eq!(tree_state(dir), tree_state(twin), "index and work tree");
}

fn merge(repo: &Repository, target: &str) -> MergeOutcome {
    start_merge(repo, target, MergeOptions::default()).unwrap()
}

fn conflicted_f() -> MergeOutcome {
    MergeOutcome::Conflicted {
        files: vec!["f".to_string()],
    }
}

/// The current branch's commits since `main` rebased onto it.
fn rebase_onto_main(repo: &Repository) -> (RebaseState, RebaseStepResult) {
    let plan: Vec<RebasePlanEntry> = git_core::rebase::commits_since(repo, "main")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            action: RebaseAction::Pick,
            commit_id: commit.id,
            combined_message: None,
        })
        .collect();
    git_core::rebase::start_rebase(repo, "main", plan).unwrap()
}

fn rev(dir: &Path, revision: &str) -> String {
    git(dir, &["rev-parse", revision]).trim().to_string()
}

/// `MERGE_RR`'s record of `f` with variant `suffix` (`""`, `".1"`) of the conflict the
/// cache's only folder holds.
fn session_record(dir: &Path, suffix: &str) -> Vec<u8> {
    let (files, _) = rerere_state(dir);
    let id = files[0].0.split('/').next().unwrap().to_string();
    format!("{id}{suffix}\tf\0").into_bytes()
}

#[test]
fn a_merge_replays_a_resolution_git_recorded() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    record_with_git(dir.path());
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert_eq!(read_f(dir.path()), "resolved\n");
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn a_conflict_s_preimage_and_session_are_recorded_as_git_records_them() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    let (files, session) = rerere_state(dir.path());
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].0.ends_with("/preimage"), "{files:?}");
    assert_eq!(files[0].1, b"<<<<<<<\nb\n=======\nc\n>>>>>>>\n");
    assert_eq!(session, Some(session_record(dir.path(), "")));
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn a_resolution_committed_in_the_app_is_recorded_as_git_records_it_and_git_replays_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo();
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);
    std::fs::write(twin.path().join("f"), "resolved\n").unwrap();
    git(twin.path(), &["add", "f"]);
    git(twin.path(), &["commit", "-q", "-m", "merged"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());
    std::fs::write(dir.path().join("f"), "resolved\n").unwrap();
    mark_resolved(&repo, "f", false).unwrap();
    commit_with(
        &mut repo,
        "merged",
        CommitHookSet::Commit,
        HookOptions::default(),
    )
    .unwrap();

    let (files, session) = rerere_state(dir.path());
    let names: Vec<&str> = files
        .iter()
        .map(|(name, _)| name.rsplit('/').next().unwrap())
        .collect();
    assert_eq!(names, ["postimage", "preimage"]);
    assert_eq!(session, Some(Vec::new()));
    assert_eq!(rerere_state(dir.path()), rerere_state(twin.path()));

    git(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    git_conflicted(dir.path(), &["merge", "feat"]);
    assert_eq!(read_f(dir.path()), "resolved\n");
}

#[test]
fn rerere_auto_update_stages_the_replayed_file_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "rerere.autoUpdate", "true"]);
    record_with_git(dir.path());
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    // The merge still stops, as git's does, and names the conflict it met.
    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert_eq!(git(dir.path(), &["ls-files", "-u"]), "");
    assert!(dir.path().join(".git/MERGE_HEAD").exists());
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn a_cherry_pick_replays_a_resolution_git_recorded() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    record_with_git(dir.path());
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["cherry-pick", "feat"]);

    let feat = rev(dir.path(), "feat");
    let outcome = git_core::pick::cherry_pick(&repo, &feat, None, HookOptions::default()).unwrap();

    assert_eq!(
        outcome,
        PickOutcome::Conflicted {
            files: vec!["f".to_string()]
        }
    );
    assert_eq!(read_f(dir.path()), "resolved\n");
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn a_revert_replays_a_resolution_git_recorded() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let reverted = rev(dir.path(), "main");
    commit_file(dir.path(), "f", "d\n", "after main");
    git_conflicted(dir.path(), &["revert", "--no-edit", &reverted]);
    std::fs::write(dir.path().join("f"), "resolved\n").unwrap();
    git(dir.path(), &["add", "f"]);
    git(dir.path(), &["commit", "-q", "-m", "reverted"]);
    git(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["revert", "--no-edit", &reverted]);

    let outcome = git_core::pick::revert(&repo, &reverted, None, HookOptions::default()).unwrap();

    assert_eq!(
        outcome,
        PickOutcome::Conflicted {
            files: vec!["f".to_string()]
        }
    );
    assert_eq!(read_f(dir.path()), "resolved\n");
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn a_rebase_step_replays_a_resolution_git_recorded() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    record_with_git(dir.path());
    git(dir.path(), &["checkout", "-q", "feat"]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["rebase", "main"]);

    let (_, result) = rebase_onto_main(&repo);

    assert_eq!(
        result,
        RebaseStepResult::Conflicted {
            files: vec!["f".to_string()]
        }
    );
    assert_eq!(read_f(dir.path()), "resolved\n");
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn a_stash_apply_replays_a_resolution_git_recorded() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo();
    record_with_git(dir.path());
    git(dir.path(), &["checkout", "-q", "--detach", "HEAD~1"]);
    std::fs::write(dir.path().join("f"), "b\n").unwrap();
    git(dir.path(), &["stash", "-q"]);
    git(dir.path(), &["checkout", "-q", "main"]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["stash", "apply"]);

    let outcome = git_core::stash::apply_stash(&mut repo, 0, None, false).unwrap();

    assert_eq!(
        outcome,
        StashApplyOutcome::Conflicted {
            files: vec!["f".to_string()]
        }
    );
    assert_eq!(read_f(dir.path()), "resolved\n");
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn continuing_a_rebase_records_the_resolution_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "feat"]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["rebase", "main"]);
    std::fs::write(twin.path().join("f"), "resolved\n").unwrap();
    git(twin.path(), &["add", "f"]);
    let output = test_support::git_command(twin.path())
        .env("GIT_EDITOR", "true")
        .args(["rebase", "--continue"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let (mut state, result) = rebase_onto_main(&repo);
    assert!(matches!(result, RebaseStepResult::Conflicted { .. }));
    std::fs::write(dir.path().join("f"), "resolved\n").unwrap();
    mark_resolved(&repo, "f", false).unwrap();
    let result = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();
    assert_eq!(result, RebaseStepResult::Done);

    let (files, _) = rerere_state(dir.path());
    assert!(files[0].0.ends_with("/postimage"), "{files:?}");
    assert_eq!(files[0].1, b"resolved\n");
    assert_eq!(rerere_state(dir.path()), rerere_state(twin.path()));
}

#[test]
fn aborting_a_merge_forgets_the_session_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);
    git(twin.path(), &["merge", "--abort"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());
    abort_merge(&repo).unwrap();

    let (files, session) = rerere_state(dir.path());
    assert_eq!(session, None);
    assert_eq!(files.len(), 1, "the preimage stays: {files:?}");
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn aborting_a_rebase_removes_the_unresolved_preimage_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "feat"]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["rebase", "main"]);
    git(twin.path(), &["rebase", "--abort"]);

    let (state, _) = rebase_onto_main(&repo);
    git_core::rebase::abort_rebase(&repo, &state).unwrap();

    assert_eq!(rerere_state(dir.path()), (Vec::new(), None));
    assert!(dir.path().join(".git/rr-cache").is_dir());
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn without_the_setting_or_a_cache_nothing_is_recorded() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "--unset", "rerere.enabled"]);
    // What git's commits made while the setting was on.
    std::fs::remove_dir_all(dir.path().join(".git/rr-cache")).unwrap();
    let _ = std::fs::remove_file(dir.path().join(".git/MERGE_RR"));
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert!(!dir.path().join(".git/rr-cache").exists());
    assert!(!dir.path().join(".git/MERGE_RR").exists());
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn rerere_enabled_false_leaves_a_recorded_resolution_unused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    record_with_git(dir.path());
    git(dir.path(), &["config", "rerere.enabled", "false"]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert!(read_f(dir.path()).contains("<<<<<<<"));
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn an_existing_cache_turns_rerere_on_without_the_setting() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    record_with_git(dir.path());
    git(dir.path(), &["config", "--unset", "rerere.enabled"]);
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert_eq!(read_f(dir.path()), "resolved\n");
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn a_resolution_that_no_longer_applies_gets_a_second_variant_as_git_gives_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo();
    // `f` gets a first line both sides keep; the first resolution changes it too.
    let path = dir.path();
    git(path, &["checkout", "-q", "feat"]);
    commit_file(path, "f", "top\nb\n", "feat top");
    git(path, &["checkout", "-q", "main"]);
    commit_file(path, "f", "top\nc\n", "main top");
    git_conflicted(path, &["merge", "feat"]);
    std::fs::write(path.join("f"), "TOP\nresolved\n").unwrap();
    git(path, &["add", "f"]);
    git(path, &["commit", "-q", "-m", "merged"]);
    git(path, &["reset", "-q", "--hard", "HEAD~1"]);
    // The same conflict below another first line: the recorded resolution conflicts there.
    git(path, &["checkout", "-q", "-b", "feat2", "feat"]);
    commit_file(path, "f", "other\nb\n", "feat other");
    git(path, &["checkout", "-q", "-b", "main2", "main"]);
    commit_file(path, "f", "other\nc\n", "main other");
    let (twin, _) = common::twin(path);
    git_conflicted(twin.path(), &["merge", "feat2"]);

    assert_eq!(merge(&repo, "feat2"), conflicted_f());

    assert!(read_f(path).contains("<<<<<<<"));
    assert_eq!(rerere_state(path).1, Some(session_record(path, ".1")));
    assert_as_git(path, twin.path());

    // Its own resolution is recorded as the second variant's postimage.
    std::fs::write(twin.path().join("f"), "other\nresolved\n").unwrap();
    git(twin.path(), &["add", "f"]);
    git(twin.path(), &["commit", "-q", "-m", "merged 2"]);
    std::fs::write(path.join("f"), "other\nresolved\n").unwrap();
    mark_resolved(&repo, "f", false).unwrap();
    commit_with(
        &mut repo,
        "merged 2",
        CommitHookSet::Commit,
        HookOptions::default(),
    )
    .unwrap();
    let (files, _) = rerere_state(path);
    assert!(
        files.iter().any(|(name, _)| name.ends_with("/postimage.1")),
        "{files:?}"
    );
    assert_eq!(rerere_state(path), rerere_state(twin.path()));
}

#[test]
fn a_diff3_conflict_gets_the_id_git_gives_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.conflictStyle", "diff3"]);
    record_with_git(dir.path());
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert_eq!(read_f(dir.path()), "resolved\n");
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn the_status_marks_a_file_a_recorded_resolution_resolved() {
    if !test_support::require_tool("git") {
        return;
    }
    let reused = |repo: &Repository| -> Vec<(String, bool)> {
        git_core::status::status_refreshing_index(repo)
            .unwrap()
            .into_iter()
            .filter(|entry| entry.kind == git_core::status::StatusKind::Conflicted)
            .map(|entry| (entry.path, entry.reused_resolution))
            .collect()
    };
    // A conflict nobody resolved before: not marked.
    let (fresh, fresh_repo) = repo();
    assert_eq!(merge(&fresh_repo, "feat"), conflicted_f());
    assert_eq!(reused(&fresh_repo), [("f".to_string(), false)]);
    // Resolved by hand since: still not marked, rerere didn't resolve it.
    std::fs::write(fresh.path().join("f"), "by hand\n").unwrap();
    assert_eq!(reused(&fresh_repo), [("f".to_string(), false)]);

    // Resolved by the app's replay, and by git's.
    let (dir, repo) = repo();
    record_with_git(dir.path());
    let (twin, twin_repo) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);
    assert_eq!(merge(&repo, "feat"), conflicted_f());
    assert_eq!(reused(&repo), [("f".to_string(), true)]);
    assert_eq!(reused(&twin_repo), [("f".to_string(), true)]);

    // Conflict markers back in the file: no longer resolved.
    std::fs::write(
        dir.path().join("f"),
        "<<<<<<< ours\nb\n=======\nc\n>>>>>>> theirs\n",
    )
    .unwrap();
    assert_eq!(reused(&repo), [("f".to_string(), false)]);
}

#[test]
fn a_rerere_running_elsewhere_is_left_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    record_with_git(dir.path());
    let lock = dir.path().join(".git/MERGE_RR.lock");
    std::fs::write(&lock, "").unwrap();
    let before = rerere_state(dir.path());

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert!(read_f(dir.path()).contains("<<<<<<<"));
    assert_eq!(rerere_state(dir.path()), before);
    assert!(lock.exists());
}

#[test]
fn a_conflict_recorded_but_never_resolved_doesn_t_mark_the_file() {
    if !test_support::require_tool("git") {
        return;
    }
    // The cache holds only this conflict's preimage, and the session no longer lists it.
    let (dir, repo) = repo();
    assert_eq!(merge(&repo, "feat"), conflicted_f());
    std::fs::remove_file(dir.path().join(".git/MERGE_RR")).unwrap();
    std::fs::write(dir.path().join("f"), "by hand\n").unwrap();

    let entries = git_core::status::status_refreshing_index(&repo).unwrap();
    let f = entries.iter().find(|entry| entry.path == "f").unwrap();
    assert!(!f.reused_resolution, "{f:?}");
}

#[test]
fn rerere_enabled_creates_the_cache_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    // What git's commits made while the setting was on.
    std::fs::remove_dir_all(dir.path().join(".git/rr-cache")).unwrap();
    let _ = std::fs::remove_file(dir.path().join(".git/MERGE_RR"));
    let (twin, _) = common::twin(dir.path());
    git_conflicted(twin.path(), &["merge", "feat"]);

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert_eq!(rerere_state(dir.path()).0.len(), 1);
    assert_as_git(dir.path(), twin.path());
}

#[test]
fn an_unreadable_rerere_enabled_leaves_the_cache_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    record_with_git(dir.path());
    git(dir.path(), &["config", "rerere.enabled", "maybe"]);
    let before = rerere_state(dir.path());

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert!(read_f(dir.path()).contains("<<<<<<<"));
    assert_eq!(rerere_state(dir.path()), before);
}

#[test]
fn a_corrupt_merge_rr_is_left_as_it_is_and_unlocked() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    record_with_git(dir.path());
    std::fs::write(dir.path().join(".git/MERGE_RR"), "not a record").unwrap();
    let before = rerere_state(dir.path());

    assert_eq!(merge(&repo, "feat"), conflicted_f());

    assert!(read_f(dir.path()).contains("<<<<<<<"));
    assert_eq!(rerere_state(dir.path()), before);
    assert!(!dir.path().join(".git/MERGE_RR.lock").exists());
}
