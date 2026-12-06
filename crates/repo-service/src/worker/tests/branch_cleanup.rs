//! Clean up branches (#1318) and branch tip times (#1317) through the worker.
use super::*;

fn names(handle: &super::super::WorkerHandle) -> Vec<String> {
    handle
        .list_branches()
        .unwrap()
        .into_iter()
        .map(|branch| branch.name)
        .collect()
}

/// The candidates, then one delete of several branches that a single Undo brings back.
#[test]
fn cleaned_up_branches_come_back_with_one_undo() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let default = repo.head().unwrap().shorthand().unwrap().to_string();
    for name in ["done-a", "done-b"] {
        repo.branch(name, &head, false).unwrap();
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let cleanup = handle.branch_cleanup(None).unwrap();
    assert_eq!(
        cleanup.target.as_deref(),
        Some(format!("refs/heads/{default}").as_str())
    );
    assert_eq!(cleanup.merged, vec!["done-a", "done-b"]);

    handle.delete_branches(cleanup.merged.clone()).unwrap();
    assert_eq!(names(&handle), vec![default.clone()]);
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Delete 2 branches")
    );

    assert!(matches!(handle.undo().unwrap(), UndoOutcome::Done { .. }));
    assert_eq!(names(&handle), vec!["done-a", "done-b", default.as_str()]);
}

/// One branch is labelled by its name, as the single delete is.
#[test]
fn deleting_one_branch_in_a_cleanup_is_labelled_with_its_name() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("done-a", &head, false).unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.delete_branches(vec!["done-a".into()]).unwrap();

    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Delete branch done-a")
    );
}

/// The current branch is never deleted: the reply says why and nothing goes.
#[test]
fn delete_branches_through_the_worker_keeps_the_current_branch() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("done-a", &head, false).unwrap();
    repo.branch("topic", &head, false).unwrap();
    repo.set_head("refs/heads/topic").unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let error = handle
        .delete_branches(vec!["done-a".into(), "topic".into()])
        .unwrap_err();

    assert_eq!(
        error.message,
        "topic wasn't deleted: it is the current branch. Nothing was deleted."
    );
    assert_eq!(names(&handle).len(), 3);
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}

#[test]
fn branch_tip_times_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let head = repo.head().unwrap();
    let full = head.name().unwrap().to_string();
    let time = head.peel_to_commit().unwrap().committer().when().seconds();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    let times = worker.handle().list_branch_tip_times().unwrap();

    assert_eq!(times.len(), 1);
    assert_eq!(times[0].ref_name, full);
    assert_eq!(times[0].time, time);
}
