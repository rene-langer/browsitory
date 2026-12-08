//! #1394: snapshots hold `$GIT_COMMON_DIR/info/exclude`, so "Ignore on this computer only" is
//! undone and redone like any other step, and a file changed since is never overwritten.

mod common;

use common::{commit_all, init_repo, write_file};
use git_core::stage::{exclude_paths, stage_paths};
use git_core::undo::{capture, restore, SnapshotScope, UndoError};

fn exclude(repo: &git2::Repository) -> std::path::PathBuf {
    repo.path().join("info/exclude")
}

#[test]
fn undo_and_redo_bring_the_exclude_file_back() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    std::fs::write(exclude(&repo), "# mine\n").unwrap();
    let before = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    exclude_paths(&repo, &["/scratch/".into()]).unwrap();
    let after = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    assert_ne!(before, after);

    restore(&repo, &after, &before, "undo").unwrap();
    assert_eq!(std::fs::read_to_string(exclude(&repo)).unwrap(), "# mine\n");

    restore(&repo, &before, &after, "redo").unwrap();
    assert_eq!(
        std::fs::read_to_string(exclude(&repo)).unwrap(),
        "# mine\n/scratch/\n"
    );
}

#[test]
fn undo_removes_an_exclude_file_the_step_created() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let _ = std::fs::remove_dir_all(repo.path().join("info"));
    let before = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    exclude_paths(&repo, &["/scratch/".into()]).unwrap();
    let after = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();

    restore(&repo, &after, &before, "undo").unwrap();

    assert!(!exclude(&repo).exists());
}

#[test]
fn an_exclude_file_changed_since_refuses_the_undo_and_stays() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    std::fs::write(exclude(&repo), "# mine\n").unwrap();
    let before = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    exclude_paths(&repo, &["/scratch/".into()]).unwrap();
    let after = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    std::fs::write(exclude(&repo), "# edited by hand\n").unwrap();

    let error = restore(&repo, &after, &before, "undo").unwrap_err();

    assert!(matches!(error, UndoError::RepositoryChanged), "{error:?}");
    assert_eq!(
        std::fs::read_to_string(exclude(&repo)).unwrap(),
        "# edited by hand\n"
    );
}

#[test]
fn undoing_another_step_leaves_a_hand_edited_exclude_file_alone() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "a.txt", "b\n");
    let before = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    stage_paths(&repo, &["a.txt".into()]).unwrap();
    let after = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    std::fs::write(exclude(&repo), "# edited by hand\n").unwrap();

    restore(&repo, &after, &before, "undo").unwrap();

    assert_eq!(
        std::fs::read_to_string(exclude(&repo)).unwrap(),
        "# edited by hand\n"
    );
}

#[test]
fn an_undo_tried_again_after_the_file_is_already_gone_succeeds() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let _ = std::fs::remove_dir_all(repo.path().join("info"));
    let before = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    exclude_paths(&repo, &["/scratch/".into()]).unwrap();
    let after = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    std::fs::remove_file(exclude(&repo)).unwrap();

    restore(&repo, &after, &before, "undo").unwrap();

    assert!(!exclude(&repo).exists());
}

#[cfg(unix)]
#[test]
fn a_linked_exclude_file_is_recorded_as_missing() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let outside = common::outside_dir();
    let _ = std::fs::remove_file(exclude(&repo));
    std::fs::create_dir_all(repo.path().join("info")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("target.txt"), exclude(&repo)).unwrap();

    let snapshot = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();

    assert_eq!(snapshot.info_exclude, None);
}
