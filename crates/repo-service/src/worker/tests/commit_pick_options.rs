//! Commit all, commit with no changes (#1349), record origin and apply without committing
//! (#1350), through the worker: each one undo step.
use super::*;

use git_core::commit::{CommitOptions, CommitOutcome};
use git_core::pick::{PickOptions, SequenceKind, SequenceOutcome, StagedOutcome};

const RECORD: PickOptions = PickOptions {
    record_origin: true,
};

/// `a.txt` and `b.txt` committed as "base".
fn base() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "base");
    (dir, repo)
}

/// HEAD's commit as it is on disk now.
struct Head {
    id: git2::Oid,
    tree: git2::Oid,
    parent: Option<git2::Oid>,
    message: String,
    /// The tree's top-level names.
    paths: Vec<String>,
}

fn head_of(dir: &Path) -> Head {
    let repo = Repository::open(dir).unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let tree = head.tree().unwrap();
    Head {
        id: head.id(),
        tree: tree.id(),
        parent: head.parent_id(0).ok(),
        message: head.message().unwrap().to_string(),
        paths: tree
            .iter()
            .map(|entry| entry.name().unwrap().to_string())
            .collect(),
    }
}

fn status_of(dir: &Path, path: &str) -> git2::Status {
    Repository::open(dir)
        .unwrap()
        .status_file(Path::new(path))
        .unwrap()
}

fn commit(
    handle: &super::super::WorkerHandle,
    message: &str,
    options: CommitOptions,
) -> Result<CommitOutcome, crate::wire::ErrorDto> {
    handle.commit_with_options(
        message.into(),
        false,
        Vec::new(),
        false,
        options,
        no_events(),
    )
}

#[test]
fn commit_all_stages_the_tracked_changes_and_undoes_as_one_step() {
    let (dir, repo) = base();
    let base_id = repo.head().unwrap().target().unwrap();
    write_file(dir.path(), "a.txt", "changed\n");
    std::fs::remove_file(dir.path().join("b.txt")).unwrap();
    write_file(dir.path(), "new.txt", "new\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let outcome = commit(
        &handle,
        "Everything",
        CommitOptions {
            allow_empty: false,
            all: true,
        },
    )
    .unwrap();

    assert!(
        matches!(outcome, CommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    let head = head_of(dir.path());
    assert_eq!(head.parent.unwrap(), base_id);
    assert!(!head.paths.contains(&"b.txt".to_string()));
    assert!(!head.paths.contains(&"new.txt".to_string()));
    assert_eq!(status_of(dir.path(), "new.txt"), git2::Status::WT_NEW);
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Commit “Everything”")
    );

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Commit “Everything”".into()
        }
    );
    assert_eq!(head_of(dir.path()).id, base_id);
    // Nothing staged any more: the changes are back in the work tree only.
    assert_eq!(status_of(dir.path(), "a.txt"), git2::Status::WT_MODIFIED);
    assert_eq!(status_of(dir.path(), "b.txt"), git2::Status::WT_DELETED);
}

#[test]
fn a_commit_with_no_changes_records_heads_tree() {
    let (dir, repo) = base();
    let base_commit = repo.head().unwrap().peel_to_commit().unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    commit(
        &handle,
        "Trigger CI",
        CommitOptions {
            allow_empty: true,
            all: false,
        },
    )
    .unwrap();

    let head = head_of(dir.path());
    assert_eq!(head.parent.unwrap(), base_commit.id());
    assert_eq!(head.tree, base_commit.tree_id());
}

#[test]
fn a_commit_with_nothing_staged_is_refused_with_gits_reason() {
    let (dir, repo) = base();
    let base_id = repo.head().unwrap().target().unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let error = commit(&handle, "Nothing", CommitOptions::default()).unwrap_err();

    assert_eq!(error.message, "Nothing to commit, working tree clean.");
    assert_eq!(head_of(dir.path()).id, base_id);
}

#[test]
fn a_cherry_pick_recording_its_origin_ends_with_gits_line() {
    let (dir, _repo, ids) = side_commits_with_a_conflict();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .cherry_pick_with(ids[0].clone(), None, RECORD, no_events())
        .unwrap();

    assert_eq!(
        head_of(dir.path()).message,
        format!("f one\n\n(cherry picked from commit {})\n", ids[0])
    );
}

#[test]
fn a_cherry_pick_sequence_recording_its_origin_keeps_it_in_the_stored_sequence() {
    let (dir, repo, ids) = side_commits_with_a_conflict();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let outcome = handle
        .cherry_pick_many_with(ids.clone(), RECORD, no_events())
        .unwrap();

    assert!(
        matches!(outcome, SequenceOutcome::Conflicted { .. }),
        "{outcome:?}"
    );
    assert!(head_of(dir.path())
        .message
        .contains(&format!("(cherry picked from commit {})", ids[0])));
    let stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(sequence_file(&repo)).unwrap()).unwrap();
    assert_eq!(stored["recordOrigin"], true);
}

#[test]
fn applying_without_committing_stages_the_change_as_one_undo_step() {
    let (dir, repo, ids) = side_commits_with_a_conflict();
    let base_id = repo.head().unwrap().target().unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let outcome = handle
        .apply_without_commit(SequenceKind::CherryPick, vec![ids[0].clone()], None, true)
        .unwrap();

    assert_eq!(outcome, StagedOutcome::Staged);
    assert_eq!(head_of(dir.path()).id, base_id);
    assert_eq!(status_of(dir.path(), "b.txt"), git2::Status::INDEX_NEW);
    assert_eq!(
        handle.get_merge_message().unwrap(),
        Some(format!("f one\n\n(cherry picked from commit {})\n", ids[0]))
    );
    let label = format!("Cherry-pick {} without committing", &ids[0][..7]);
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some(label.as_str())
    );

    assert_eq!(handle.undo().unwrap(), UndoOutcome::Done { label });
    assert!(!dir.path().join("b.txt").exists());
    // The message it left for the commit box goes with it.
    assert_eq!(handle.get_merge_message().unwrap(), None);
}

#[test]
fn undoing_a_later_step_keeps_the_message_a_pick_without_committing_left() {
    let (dir, _repo, ids) = side_commits_with_a_conflict();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .apply_without_commit(SequenceKind::CherryPick, vec![ids[0].clone()], None, false)
        .unwrap();
    write_file(dir.path(), "other.txt", "other\n");
    handle.stage_file("other.txt".into()).unwrap();

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Stage other.txt".into()
        }
    );

    assert_eq!(
        handle.get_merge_message().unwrap(),
        Some("f one".to_string())
    );
}

#[test]
fn several_reverts_without_committing_are_one_step_and_leave_no_revert_in_progress() {
    let (dir, repo) = base();
    let mut ids = Vec::new();
    for (path, contents, message) in [("c.txt", "c\n", "add c"), ("d.txt", "d\n", "add d")] {
        write_file(dir.path(), path, contents);
        commit_all(&repo, message);
        ids.push(repo.head().unwrap().target().unwrap().to_string());
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let outcome = handle
        .apply_without_commit(SequenceKind::Revert, ids.clone(), None, false)
        .unwrap();

    assert_eq!(outcome, StagedOutcome::Staged);
    assert_eq!(head_of(dir.path()).id.to_string(), ids[1]);
    assert_eq!(handle.get_head_info().unwrap().operation, None);
    assert_eq!(status_of(dir.path(), "c.txt"), git2::Status::INDEX_DELETED);
    assert_eq!(status_of(dir.path(), "d.txt"), git2::Status::INDEX_DELETED);
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Revert 2 commits without committing")
    );
}
