//! Push up to a commit (#1398) and Push notes (#1377) through the worker: each a transfer of its
//! own operation, logged with Run again, never an undo step. Merging a tag or a commit (#1393)
//! is labelled by its name.

use super::*;
use crate::oplog::{OperationOutcome, Rerun};

/// The local repository of `local_and_bare_remote` with two commits, the first pushed and the
/// branch tracking it. Returns the dirs, the branch and both commit ids.
fn two_commits_one_pushed() -> (TempDir, TempDir, TempDir, String, String, String) {
    let (source_dir, remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).unwrap();
    write_file(local_dir.path(), "first.txt", "first");
    commit_all(&local, "first");
    let first = local.head().unwrap().target().unwrap().to_string();
    let branch = local.head().unwrap().shorthand().unwrap().to_string();
    let spec = format!("+refs/heads/{branch}:refs/heads/{branch}");
    local
        .find_remote("origin")
        .unwrap()
        .push(&[spec], None)
        .unwrap();
    local
        .find_remote("origin")
        .unwrap()
        .fetch(&[] as &[&str], None, None)
        .unwrap();
    let mut config = local.config().unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "origin")
        .unwrap();
    config
        .set_str(
            &format!("branch.{branch}.merge"),
            &format!("refs/heads/{branch}"),
        )
        .unwrap();
    write_file(local_dir.path(), "second.txt", "second");
    commit_all(&local, "second");
    let second = local.head().unwrap().target().unwrap().to_string();
    (source_dir, remote_dir, local_dir, branch, first, second)
}

fn bare_ref(remote_dir: &TempDir, name: &str) -> Option<String> {
    Repository::open_bare(remote_dir.path())
        .unwrap()
        .refname_to_id(name)
        .ok()
        .map(|id| id.to_string())
}

fn log(handle: &super::super::WorkerHandle) -> Vec<crate::oplog::OperationEntry> {
    handle.get_status().unwrap();
    handle.operation_log(None, 100).entries
}

#[test]
fn push_commit_pushes_the_commit_as_its_own_transfer_and_logs_run_again() {
    let (_source, remote_dir, local_dir, branch, first, second) = two_commits_one_pushed();
    // Moves the remote ahead of `first` only once the worker pushes `second`.
    let worker = Worker::spawn(local_dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let undo_before = handle.get_undo_state().unwrap().undo;

    let (event_tx, event_rx) = mpsc::channel();
    let id = handle
        .push_commit("origin".into(), first.clone(), None, false, event_tx)
        .unwrap();
    let events: Vec<_> = event_rx.iter().collect();

    assert!(id.starts_with("push-"), "{id}");
    assert_eq!(completed(&events), (TransferOperation::PushCommit, None));
    assert_eq!(
        bare_ref(&remote_dir, &format!("refs/heads/{branch}")),
        Some(first.clone())
    );

    let (event_tx, event_rx) = mpsc::channel();
    handle
        .push_commit(
            "origin".into(),
            second.clone(),
            Some("review".into()),
            true,
            event_tx,
        )
        .unwrap();
    let events: Vec<_> = event_rx.iter().collect();
    assert_eq!(completed(&events), (TransferOperation::PushCommit, None));
    assert_eq!(
        bare_ref(&remote_dir, "refs/heads/review"),
        Some(second.clone())
    );
    assert_eq!(handle.get_undo_state().unwrap().undo, undo_before);

    let entries = log(&handle);
    let entry = entries
        .iter()
        .find(|entry| entry.name == "Push commit")
        .unwrap_or_else(|| panic!("no Push commit entry in {entries:#?}"));
    assert_eq!(entry.outcome, OperationOutcome::Succeeded);
    assert_eq!(
        entry.rerun,
        Some(Rerun::PushCommit {
            remote_name: "origin".into(),
            commit_id: second,
            remote_branch: Some("review".into()),
            no_verify: true,
        })
    );
}

#[test]
fn push_notes_pushes_the_notes_ref_as_its_own_transfer_and_logs_run_again() {
    let (_source, remote_dir, local_dir, _branch, _first, second) = two_commits_one_pushed();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.set_note(second, Some("deployed".into())).unwrap();
    let local = Repository::open(local_dir.path()).unwrap();
    let notes = local
        .refname_to_id("refs/notes/commits")
        .ok()
        .map(|id| id.to_string());

    let (event_tx, event_rx) = mpsc::channel();
    let id = handle.push_notes("origin".into(), false, event_tx).unwrap();
    let events: Vec<_> = event_rx.iter().collect();

    assert!(id.starts_with("push-"), "{id}");
    assert_eq!(completed(&events), (TransferOperation::PushNotes, None));
    assert_eq!(bare_ref(&remote_dir, "refs/notes/commits"), notes);
    let entries = log(&handle);
    let entry = entries
        .iter()
        .find(|entry| entry.name == "Push notes")
        .unwrap_or_else(|| panic!("no Push notes entry in {entries:#?}"));
    assert_eq!(
        entry.rerun,
        Some(Rerun::PushNotes {
            remote_name: "origin".into(),
            no_verify: false,
        })
    );
}

#[test]
fn push_notes_without_notes_completes_with_a_failure() {
    let (_source, _remote_dir, local_dir, _branch, _first, _second) = two_commits_one_pushed();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let (event_tx, event_rx) = mpsc::channel();
    handle.push_notes("origin".into(), false, event_tx).unwrap();
    let events: Vec<_> = event_rx.iter().collect();

    let (operation, error) = completed(&events);
    assert_eq!(operation, TransferOperation::PushNotes);
    assert!(error.is_some());
}

#[test]
fn merging_a_tag_or_a_commit_is_labelled_by_its_name() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "base");
    let base = repo.head().unwrap().target().unwrap();
    write_file(dir.path(), "b.txt", "b");
    commit_all(&repo, "tagged");
    let tagged = repo.head().unwrap().target().unwrap();
    repo.tag_lightweight("v1", &repo.find_object(tagged, None).unwrap(), false)
        .unwrap();
    repo.reset(
        &repo.find_object(base, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();
    drop(repo);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let options = git_core::merge::MergeOptions::default();
    handle
        .start_merge("refs/tags/v1".into(), options, no_events())
        .unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Merge v1")
    );
    handle.undo().unwrap();
    handle
        .start_merge(tagged.to_string(), options, no_events())
        .unwrap();
    let short = &tagged.to_string()[..7];
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some(format!("Merge {short}"))
    );
}
