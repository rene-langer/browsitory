//! An untrusted VSCode workspace (Restricted Mode): a command that would run one of the
//! repository's hooks is refused before it changes anything; a command no hook would run for,
//! and every read, works as in a trusted workspace. Granting trust takes effect for the next
//! command.

use super::*;
use crate::worker::WorkspaceTrust;

fn refusal(hook: &str) -> crate::wire::ErrorDto {
    crate::wire::ErrorDto::from(format!(
        "The repository's {hook} hook doesn't run in an untrusted workspace. \
         Trust this workspace to run it."
    ))
}

fn restricted_worker(dir: &Path) -> (Worker, WorkspaceTrust) {
    let trust = WorkspaceTrust::restricted();
    let worker = Worker::spawn_with_trust(dir.to_path_buf(), trust.clone()).unwrap();
    (worker, trust)
}

/// A hook that leaves `<git dir>/<name>-ran` behind when it runs.
#[cfg(unix)]
fn install_marking_hook(repo: &Repository, name: &str) -> std::path::PathBuf {
    let marker = repo.path().join(format!("{name}-ran"));
    install_hook(repo, name, &format!("touch '{}'", marker.display()));
    marker
}

/// A repository with one commit and `a.txt` changed and staged.
fn staged_change() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "first");
    write_file(dir.path(), "a.txt", "changed\n");
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("a.txt")).unwrap();
    index.write().unwrap();
    (dir, repo)
}

fn head_summary(repo: &Repository) -> String {
    let commit = repo.head().unwrap().peel_to_commit().unwrap();
    String::from_utf8_lossy(commit.summary_bytes().unwrap_or_default()).into_owned()
}

#[cfg(unix)]
#[test]
fn a_commit_that_would_run_a_pre_commit_hook_is_refused() {
    let (dir, repo) = staged_change();
    let marker = install_marking_hook(&repo, "pre-commit");
    let (worker, _trust) = restricted_worker(dir.path());

    let result = worker
        .handle()
        .commit("second".into(), false, Vec::new(), no_events());

    assert_eq!(result.unwrap_err(), refusal("pre-commit"));
    assert!(!marker.exists(), "the hook ran");
    assert_eq!(head_summary(&repo), "first");
}

#[cfg(unix)]
#[test]
fn a_post_commit_hook_alone_refuses_the_commit_too() {
    let (dir, repo) = staged_change();
    let marker = install_marking_hook(&repo, "post-commit");
    let (worker, _trust) = restricted_worker(dir.path());

    let result = worker
        .handle()
        .commit("second".into(), false, Vec::new(), no_events());

    assert_eq!(result.unwrap_err(), refusal("post-commit"));
    assert!(!marker.exists(), "the hook ran");
    assert_eq!(head_summary(&repo), "first");
}

#[test]
fn a_commit_without_hooks_works() {
    let (dir, repo) = staged_change();
    let (worker, _trust) = restricted_worker(dir.path());

    let outcome = worker
        .handle()
        .commit("second".into(), false, Vec::new(), no_events())
        .unwrap();

    assert!(
        matches!(outcome, git_core::commit::CommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    assert_eq!(head_summary(&repo), "second");
}

/// git doesn't run a hook without an execute bit, so nothing would run.
#[cfg(unix)]
#[test]
fn a_hook_without_an_execute_bit_refuses_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = staged_change();
    let marker = install_marking_hook(&repo, "pre-commit");
    let hook = git_core::hooks::hooks_dir(&repo)
        .unwrap()
        .join("pre-commit");
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o644)).unwrap();
    let (worker, _trust) = restricted_worker(dir.path());

    worker
        .handle()
        .commit("second".into(), false, Vec::new(), no_events())
        .unwrap();

    assert!(!marker.exists(), "the hook ran");
    assert_eq!(head_summary(&repo), "second");
}

/// "Skip hooks" (`--no-verify`) skips `pre-commit`, so with only that hook nothing would run.
#[cfg(unix)]
#[test]
fn skip_hooks_commits_past_a_pre_commit_hook() {
    let (dir, repo) = staged_change();
    let marker = install_marking_hook(&repo, "pre-commit");
    let (worker, _trust) = restricted_worker(dir.path());

    worker
        .handle()
        .commit("second".into(), true, Vec::new(), no_events())
        .unwrap();

    assert!(!marker.exists(), "the hook ran");
    assert_eq!(head_summary(&repo), "second");
}

/// A hook git config defines (`hook.<name>.command`, #1402) counts like a hooks-folder one.
#[test]
fn a_hook_from_git_config_refuses_the_commit() {
    let (dir, repo) = staged_change();
    let marker = repo.path().join("configured-ran");
    {
        let mut config = repo.config().unwrap();
        config
            .set_str(
                "hook.lint.command",
                &format!("touch '{}'", marker.display()),
            )
            .unwrap();
        config.set_str("hook.lint.event", "pre-commit").unwrap();
    }
    let (worker, _trust) = restricted_worker(dir.path());

    let result = worker
        .handle()
        .commit("second".into(), false, Vec::new(), no_events());

    assert_eq!(result.unwrap_err(), refusal("pre-commit"));
    assert!(!marker.exists(), "the hook ran");
    assert_eq!(head_summary(&repo), "first");
}

#[cfg(unix)]
#[test]
fn granting_trust_lets_the_next_commit_run_its_hook() {
    let (dir, repo) = staged_change();
    let marker = install_marking_hook(&repo, "pre-commit");
    let (worker, trust) = restricted_worker(dir.path());
    let handle = worker.handle();
    assert_eq!(
        handle
            .commit("second".into(), false, Vec::new(), no_events())
            .unwrap_err(),
        refusal("pre-commit")
    );

    trust.set_trusted(true);
    handle
        .commit("second".into(), false, Vec::new(), no_events())
        .unwrap();

    assert!(marker.exists(), "the hook didn't run");
    assert_eq!(head_summary(&repo), "second");
}

/// The registry's trust reaches the workers it spawned, as the sidecar sets it.
#[cfg(unix)]
#[test]
fn the_registry_s_trust_reaches_its_workers() {
    let (dir, repo) = staged_change();
    let marker = install_marking_hook(&repo, "pre-commit");
    let registry = WorkerRegistry::new();
    let (_, handle) = registry.open(dir.path().to_str().unwrap()).unwrap();

    registry.set_trusted(false);
    let result = handle.commit("second".into(), false, Vec::new(), no_events());

    assert_eq!(result.unwrap_err(), refusal("pre-commit"));
    assert!(!marker.exists(), "the hook ran");
}

#[cfg(unix)]
#[test]
fn reading_and_staging_work_with_hooks_installed() {
    let (dir, repo) = staged_change();
    for hook in ["pre-commit", "post-checkout", "post-merge", "pre-push"] {
        install_marking_hook(&repo, hook);
    }
    write_file(dir.path(), "b.txt", "b\n");
    let (worker, _trust) = restricted_worker(dir.path());
    let handle = worker.handle();

    handle.stage_file("b.txt".into()).unwrap();
    let status = handle.get_status().unwrap();
    let head = repo.head().unwrap().target().unwrap().to_string();
    let history = handle.get_blame(head, "a.txt".into());

    assert!(
        status.iter().any(|entry| entry.path == "b.txt"),
        "{status:?}"
    );
    assert!(history.is_ok(), "{history:?}");
}

#[cfg(unix)]
#[test]
fn a_switch_that_would_run_post_checkout_is_refused() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "first");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("other", &head, false).unwrap();
    let main = repo.head().unwrap().name().unwrap().to_string();
    let marker = install_marking_hook(&repo, "post-checkout");
    let (worker, _trust) = restricted_worker(dir.path());

    let result = worker.handle().switch_branch("other".into(), no_events());

    assert_eq!(result.unwrap_err(), refusal("post-checkout"));
    assert!(!marker.exists(), "the hook ran");
    assert_eq!(repo.head().unwrap().name().unwrap(), main);
}

#[cfg(unix)]
#[test]
fn a_fast_forward_merge_that_would_run_post_merge_is_refused() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "first");
    let main = repo.head().unwrap().name().unwrap().to_string();
    let first = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("feature", &first, false).unwrap();
    repo.set_head("refs/heads/feature").unwrap();
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "feature work");
    repo.set_head(&main).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let marker = install_marking_hook(&repo, "post-merge");
    let (worker, _trust) = restricted_worker(dir.path());

    let result = worker.handle().start_merge(
        "feature".into(),
        git_core::merge::MergeOptions::default(),
        no_events(),
    );

    assert_eq!(result.unwrap_err(), refusal("post-merge"));
    assert!(!marker.exists(), "the hook ran");
    assert_eq!(head_summary(&repo), "first");
}

#[cfg(unix)]
#[test]
fn a_push_that_would_run_pre_push_is_refused() {
    let (_source_dir, remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).unwrap();
    write_file(local_dir.path(), "new.txt", "new");
    commit_all(&local, "to push");
    let branch = local.head().unwrap().shorthand().unwrap().to_string();
    let marker = install_marking_hook(&local, "pre-push");
    drop(local);
    let (worker, _trust) = restricted_worker(local_dir.path());
    let (event_tx, _event_rx) = mpsc::channel();

    let result = worker.handle().push_branch(
        "origin".into(),
        branch,
        "topic".into(),
        false,
        false,
        event_tx,
    );

    assert_eq!(result.unwrap_err(), refusal("pre-push"));
    assert!(!marker.exists(), "the hook ran");
    let remote = Repository::open_bare(remote_dir.path()).unwrap();
    assert!(remote.find_reference("refs/heads/topic").is_err());
}

/// A concluding merge commit runs `pre-merge-commit` (and `post-merge`), as `git commit` does
/// while `MERGE_HEAD` exists.
#[cfg(unix)]
#[test]
fn a_merge_commit_that_would_run_pre_merge_commit_is_refused() {
    let (dir, repo) = staged_change();
    let side = {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let signature = git2::Signature::now("Side", "side@example.com").unwrap();
        let tree = head.tree().unwrap();
        repo.commit(None, &signature, &signature, "side", &tree, &[&head])
            .unwrap()
    };
    std::fs::write(repo.path().join("MERGE_HEAD"), format!("{side}\n")).unwrap();
    std::fs::write(repo.path().join("MERGE_MSG"), "Merge side\n").unwrap();
    assert_eq!(repo.state(), git2::RepositoryState::Merge);
    let marker = install_marking_hook(&repo, "pre-merge-commit");
    let (worker, _trust) = restricted_worker(dir.path());

    let result = worker
        .handle()
        .commit("Merge side".into(), false, Vec::new(), no_events());

    assert_eq!(result.unwrap_err(), refusal("pre-merge-commit"));
    assert!(!marker.exists(), "the hook ran");
    assert_eq!(head_summary(&repo), "first");
}

/// Outside a merge `git commit` runs no `pre-merge-commit`, so that hook refuses nothing.
#[cfg(unix)]
#[test]
fn a_pre_merge_commit_hook_refuses_no_ordinary_commit() {
    let (dir, repo) = staged_change();
    install_marking_hook(&repo, "pre-merge-commit");
    let (worker, _trust) = restricted_worker(dir.path());

    let outcome = worker
        .handle()
        .commit("second".into(), false, Vec::new(), no_events())
        .unwrap();

    assert!(
        matches!(outcome, git_core::commit::CommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    assert_eq!(head_summary(&repo), "second");
}
