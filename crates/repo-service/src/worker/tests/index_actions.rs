//! Stop tracking, ignoring on this computer only, the executable mark (#1394, #1399): each one
//! undo step through the worker; resolving several conflicted files at once (#1395).

use super::*;
use git_core::index_actions::IgnoreFile;

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn undo_label(handle: &super::super::WorkerHandle) -> Option<String> {
    handle.get_undo_state().unwrap().undo
}

#[test]
fn stopping_tracking_and_ignoring_is_one_undo_step() {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    write_file(d, ".env", "SECRET=1\n");
    commit_all(&repo, "initial");
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .stop_tracking(
            vec![".env".into()],
            Some((IgnoreFile::Shared, vec!["/.env".into()])),
        )
        .unwrap();
    assert_eq!(
        git_out(d, &["status", "--porcelain"]),
        "D  .env\n?? .gitignore\n"
    );
    assert_eq!(undo_label(&handle).as_deref(), Some("Stop tracking .env"));

    handle.undo().unwrap();
    assert_eq!(git_out(d, &["status", "--porcelain"]), "");
    assert!(!d.join(".gitignore").exists());
    assert_eq!(
        std::fs::read_to_string(d.join(".env")).unwrap(),
        "SECRET=1\n"
    );

    handle.redo().unwrap();
    assert_eq!(
        git_out(d, &["status", "--porcelain"]),
        "D  .env\n?? .gitignore\n"
    );
}

#[test]
fn stopping_tracking_several_files_and_excluding_them_is_one_undo_step() {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    write_file(d, "b.txt", "b\n");
    write_file(d, "c.txt", "c\n");
    commit_all(&repo, "initial");
    let exclude = repo.path().join("info/exclude");
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    std::fs::write(&exclude, "# mine\n").unwrap();
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .stop_tracking(
            vec!["a.txt".into(), "b.txt".into()],
            Some((IgnoreFile::Local, vec!["/a.txt".into(), "/b.txt".into()])),
        )
        .unwrap();
    assert_eq!(
        git_out(d, &["status", "--porcelain"]),
        "D  a.txt\nD  b.txt\n"
    );
    assert_eq!(
        undo_label(&handle).as_deref(),
        Some("Stop tracking 2 files")
    );

    handle.undo().unwrap();
    assert_eq!(git_out(d, &["status", "--porcelain"]), "");
    assert_eq!(std::fs::read_to_string(&exclude).unwrap(), "# mine\n");
}

#[test]
fn ignoring_on_this_computer_only_is_one_undo_step() {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "seed.txt", "s\n");
    commit_all(&repo, "initial");
    write_file(d, "scratch.txt", "s\n");
    let exclude = repo.path().join("info/exclude");
    std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    std::fs::write(&exclude, "# mine\n").unwrap();
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.exclude_paths(vec!["/scratch.txt".into()]).unwrap();
    assert_eq!(git_out(d, &["status", "--porcelain"]), "");
    assert_eq!(
        undo_label(&handle).as_deref(),
        Some("Ignore locally /scratch.txt")
    );

    handle.undo().unwrap();
    assert_eq!(std::fs::read_to_string(&exclude).unwrap(), "# mine\n");
    assert_eq!(git_out(d, &["status", "--porcelain"]), "?? scratch.txt\n");
    assert!(!d.join(".gitignore").exists());
}

#[test]
fn marking_files_executable_is_one_undo_step() {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "run.sh", "#!/bin/sh\n");
    write_file(d, "build.sh", "#!/bin/sh\n");
    commit_all(&repo, "initial");
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .set_executable(vec!["run.sh".into(), "build.sh".into()], true)
        .unwrap();
    assert_eq!(
        git_out(d, &["ls-files", "-s"])
            .lines()
            .map(|line| &line[..6])
            .collect::<Vec<_>>(),
        ["100755", "100755"]
    );
    assert_eq!(
        git_out(d, &["status", "--porcelain"]),
        "M  build.sh\nM  run.sh\n"
    );
    assert_eq!(
        undo_label(&handle).as_deref(),
        Some("Mark executable 2 files")
    );

    handle.undo().unwrap();
    assert_eq!(git_out(d, &["status", "--porcelain"]), "");

    handle.redo().unwrap();
    handle.set_executable(vec!["run.sh".into()], false).unwrap();
    assert_eq!(
        undo_label(&handle).as_deref(),
        Some("Mark not executable run.sh")
    );
}

#[test]
fn a_refused_stop_tracking_records_nothing() {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    commit_all(&repo, "initial");
    write_file(d, "new.txt", "n\n");
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();

    assert!(handle.stop_tracking(vec!["new.txt".into()], None).is_err());
    assert_eq!(undo_label(&handle), None);
}

#[test]
fn resolving_several_conflicts_with_one_side_goes_through_the_worker() {
    let (dir, repo) = conflicting_branches();
    let d = dir.path();
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();
    drop(repo);

    let outcome = handle
        .resolve_whole_files(vec!["a.txt".into()], git_core::merge::ConflictSide::Theirs)
        .unwrap();

    assert!(outcome.left_out.is_empty());
    assert_eq!(
        std::fs::read_to_string(d.join("a.txt")).unwrap(),
        "feature\n"
    );
    assert_eq!(git_out(d, &["status", "--porcelain"]), "M  a.txt\n");
}

#[test]
fn marking_several_conflicts_resolved_names_those_with_markers() {
    let (dir, _repo) = conflicting_branches();
    let d = dir.path();
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();

    let remaining = handle
        .mark_resolved_paths(vec!["a.txt".into()], false)
        .unwrap();
    assert_eq!(remaining, ["a.txt"]);

    let remaining = handle
        .mark_resolved_paths(vec!["a.txt".into()], true)
        .unwrap();
    assert!(remaining.is_empty());
    assert_eq!(git_out(d, &["status", "--porcelain"]), "M  a.txt\n");
}
