use super::*;

#[test]
fn save_then_list_stash_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "file.txt", "v2");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .save_stash(git_core::stash::StashOptions::default())
        .unwrap();

    let stashes = handle.list_stashes().unwrap();
    assert_eq!(stashes.len(), 1);
}

#[test]
fn apply_then_drop_stash_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "file.txt", "v2");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .save_stash(git_core::stash::StashOptions::default())
        .unwrap();
    let id = handle.list_stashes().unwrap()[0].commit_id.clone();

    assert_eq!(
        handle.apply_stash(0, id.clone(), false).unwrap(),
        git_core::stash::StashApplyOutcome::Applied
    );
    let contents = std::fs::read_to_string(dir.path().join("file.txt")).unwrap();
    assert_eq!(contents, "v2");

    handle.drop_stash(0, id).unwrap();
    assert!(handle.list_stashes().unwrap().is_empty());
}

#[test]
fn stash_commands_refuse_a_stale_stash_id_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "file.txt", "v2");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .save_stash(git_core::stash::StashOptions::default())
        .unwrap();
    let stale = handle.list_stashes().unwrap()[0].commit_id.clone();
    write_file(dir.path(), "file.txt", "v3");
    handle
        .save_stash(git_core::stash::StashOptions::default())
        .unwrap();

    let expected = "The stash list changed; refresh and try again.".to_string();
    assert_eq!(
        handle.apply_stash(0, stale.clone(), true),
        Err(crate::wire::ErrorDto::from(expected.clone()))
    );
    assert_eq!(
        handle.pop_stash(0, stale.clone(), true),
        Err(crate::wire::ErrorDto::from(expected.clone()))
    );
    assert_eq!(
        handle.drop_stash(0, stale),
        Err(crate::wire::ErrorDto::from(expected))
    );
    assert_eq!(handle.list_stashes().unwrap().len(), 2);
}

#[test]
fn stash_options_pop_and_files_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "v1");
    write_file(dir.path(), "b.txt", "v1");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "a.txt", "mine");
    write_file(dir.path(), "b.txt", "other");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .save_stash(git_core::stash::StashOptions {
            message: Some("only a".into()),
            paths: vec!["a.txt".into()],
            ..Default::default()
        })
        .unwrap();

    let stashes = handle.list_stashes().unwrap();
    assert!(stashes[0].message.ends_with(": only a"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "other"
    );
    let files = handle
        .get_stash_files(stashes[0].commit_id.clone())
        .unwrap();
    assert_eq!(files.tracked, vec!["a.txt".to_string()]);
    assert_eq!(files.untracked_commit_id, None);
    assert_eq!(
        handle
            .pop_stash(0, stashes[0].commit_id.clone(), true)
            .unwrap(),
        git_core::stash::StashApplyOutcome::Applied
    );
    assert!(handle.list_stashes().unwrap().is_empty());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "mine"
    );
}

/// #1070: a stash never changes, so its file count is worked out once per worker, not on every
/// refresh. Seen through the object store: once listed, the stash's untracked tree can go
/// missing and the list still answers with the same counts. (The tree is over libgit2's 4 KiB
/// object cache limit, so an uncached walk would have to read it again.)
#[test]
fn list_stashes_reads_a_stash_s_untracked_tree_only_once() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "file.txt", "v2");
    for n in 0..300 {
        write_file(dir.path(), &format!("untracked-{n:04}.txt"), "new");
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .save_stash(git_core::stash::StashOptions::default())
        .unwrap();
    let first = handle.list_stashes().unwrap();
    assert_eq!(first[0].file_count, 301);

    let stash = repo
        .find_commit(git2::Oid::from_str(&first[0].commit_id).unwrap())
        .unwrap();
    let untracked_tree = stash.parent(2).unwrap().tree_id().to_string();
    let loose = repo
        .path()
        .join("objects")
        .join(&untracked_tree[..2])
        .join(&untracked_tree[2..]);
    let mut permissions = std::fs::metadata(&loose).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&loose, permissions).unwrap();
    std::fs::remove_file(&loose).unwrap();

    write_file(dir.path(), "file.txt", "v3");
    handle
        .save_stash(git_core::stash::StashOptions::default())
        .unwrap();
    let again = handle.list_stashes().unwrap();
    assert_eq!(again.len(), 2);
    assert_eq!(again[0].file_count, 1);
    assert_eq!(again[1].commit_id, first[0].commit_id);
    assert_eq!(again[1].file_count, 301);
    assert_eq!(again[1].has_staged_changes, first[0].has_staged_changes);
}

/// A repository with one stash of `file.txt` = "v2", made on `base`; HEAD has moved on since.
fn stashed_on_base(dir: &std::path::Path, repo: &Repository) -> git2::Oid {
    write_file(dir, "file.txt", "v1");
    commit_all(repo, "base");
    let base = repo.head().unwrap().target().unwrap();
    write_file(dir, "file.txt", "v2");
    git_core::stash::save_stash(
        &mut Repository::open(dir).unwrap(),
        &git_core::stash::StashOptions::default(),
    )
    .unwrap();
    write_file(dir, "other.txt", "o");
    commit_all(repo, "later");
    base
}

/// #1300: the branch starts at the stash's commit, the stash is applied there and dropped, and
/// Undo has a step for the branch and the switch.
#[test]
fn branch_from_stash_switches_to_a_new_branch_at_the_stash_and_pops_it() {
    let (dir, repo) = init_repo();
    let base = stashed_on_base(dir.path(), &repo);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let id = handle.list_stashes().unwrap()[0].commit_id.clone();

    assert_eq!(
        handle.branch_from_stash("topic".into(), 0, id).unwrap(),
        git_core::stash::StashApplyOutcome::Applied
    );

    let head = repo.head().unwrap();
    assert_eq!(head.shorthand().ok(), Some("topic"));
    assert_eq!(head.target(), Some(base));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("file.txt")).unwrap(),
        "v2"
    );
    assert!(handle.list_stashes().unwrap().is_empty());
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Create branch topic from stash")
    );
}

/// The undo stack doesn't cover stashes: an Undo that put the work tree back as it was before
/// would lose the dropped stash's changes. They must survive whatever Undo answers.
#[test]
fn undo_after_branch_from_stash_never_loses_the_stashed_changes() {
    let (dir, repo) = init_repo();
    stashed_on_base(dir.path(), &repo);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let id = handle.list_stashes().unwrap()[0].commit_id.clone();
    handle.branch_from_stash("topic".into(), 0, id).unwrap();

    let _ = handle.undo();

    let in_work_tree = std::fs::read_to_string(dir.path().join("file.txt")).unwrap() == "v2";
    let in_a_stash = !handle.list_stashes().unwrap().is_empty();
    assert!(in_work_tree || in_a_stash);
}

#[test]
fn branch_from_stash_refuses_staged_changes_through_the_worker() {
    let (dir, repo) = init_repo();
    stashed_on_base(dir.path(), &repo);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let id = handle.list_stashes().unwrap()[0].commit_id.clone();
    write_file(dir.path(), "other.txt", "staged");
    handle.stage_file("other.txt".into()).unwrap();

    assert_eq!(
        handle.branch_from_stash("topic".into(), 0, id).unwrap_err(),
        crate::wire::ErrorDto::from(
            git_core::stash::StashError::StagedChanges
                .to_string()
                .as_str()
        )
    );
    assert!(repo.find_branch("topic", git2::BranchType::Local).is_err());
    assert_eq!(handle.list_stashes().unwrap().len(), 1);
}

/// #1320: a hunk's lines stashed through the worker; Undo puts the lines back in the working
/// tree and keeps the stash.
#[test]
fn stash_lines_round_trips_and_undo_keeps_the_stash() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "1\n2\n3\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "f.txt", "1\nA\nB\n2\n3\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let opts = git_core::diff::DiffOptions::default();
    let hunk = handle
        .get_working_diff("f.txt".into(), false, opts, None)
        .unwrap()
        .remove(0);
    let shown: Vec<String> = hunk.lines.iter().map(|l| l.content.clone()).collect();
    let a = shown.iter().position(|l| l == "A\n").unwrap() as u32;
    let options = git_core::diff::HunkOptions {
        context_lines: opts.context_lines,
        algorithm: opts.algorithm,
    };

    handle
        .stash_lines(
            "f.txt".into(),
            hunk.old_start,
            hunk.new_start,
            options,
            vec![a],
            shown,
            Some("just A".into()),
        )
        .unwrap();

    let read = || std::fs::read_to_string(dir.path().join("f.txt")).unwrap();
    assert_eq!(read(), "1\nB\n2\n3\n");
    let stashes = handle.list_stashes().unwrap();
    assert_eq!(stashes.len(), 1);
    assert!(stashes[0].message.ends_with("just A"), "{stashes:?}");
    let label = "Stash lines in f.txt".to_string();
    assert_eq!(handle.get_undo_state().unwrap().undo, Some(label.clone()));

    assert_eq!(handle.undo().unwrap(), UndoOutcome::Done { label });
    assert_eq!(read(), "1\nA\nB\n2\n3\n");
    assert_eq!(handle.list_stashes().unwrap().len(), 1);
}

/// #1320: a refused line stash records nothing.
#[test]
fn a_refused_line_stash_records_nothing() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "1\n2\n3\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "f.txt", "1\nA\n2\n3\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let options = git_core::diff::HunkOptions {
        context_lines: 3,
        algorithm: git_core::diff::DiffAlgorithm::Default,
    };

    let error = handle
        .stash_lines("f.txt".into(), 99, 99, options, vec![1], vec![], None)
        .unwrap_err();

    assert_eq!(
        error,
        crate::wire::ErrorDto::from(
            "The diff changed since it was shown, so nothing was stashed. Select the lines again."
        )
    );
    assert!(handle.list_stashes().unwrap().is_empty());
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}

/// #1396: `file.txt` committed as "v1", then stashed as "v2" with the untracked `new.txt`.
fn stashed_with_untracked() -> (TempDir, Worker, String) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "file.txt", "v2");
    write_file(dir.path(), "new.txt", "new");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    worker
        .handle()
        .save_stash(git_core::stash::StashOptions {
            include_untracked: true,
            ..Default::default()
        })
        .unwrap();
    let id = worker.handle().list_stashes().unwrap()[0].commit_id.clone();
    (dir, worker, id)
}

#[test]
fn restoring_a_stash_file_is_one_undo_step() {
    let (dir, worker, id) = stashed_with_untracked();
    let handle = worker.handle();
    write_file(dir.path(), "file.txt", "unsaved work");

    handle
        .restore_stash_file(id.clone(), "file.txt".into(), false)
        .unwrap();
    let read = || std::fs::read_to_string(dir.path().join("file.txt")).unwrap();
    assert_eq!(read(), "v2");
    assert_eq!(handle.list_stashes().unwrap().len(), 1, "the stash stays");
    let label = format!("Restore file.txt from stash {}", &id[..7]);
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: Some(label.clone()),
            redo: None
        }
    );

    assert_eq!(handle.undo().unwrap(), UndoOutcome::Done { label });
    assert_eq!(read(), "unsaved work");
}

#[test]
fn restoring_a_stashed_untracked_file_creates_it_and_undo_removes_it() {
    let (dir, worker, id) = stashed_with_untracked();
    let handle = worker.handle();
    let new = dir.path().join("new.txt");
    assert!(!new.exists());

    handle
        .restore_stash_file(id.clone(), "new.txt".into(), true)
        .unwrap();
    assert_eq!(std::fs::read_to_string(&new).unwrap(), "new");

    let label = format!("Restore new.txt from stash {}", &id[..7]);
    assert_eq!(handle.undo().unwrap(), UndoOutcome::Done { label });
    assert!(!new.exists());
}

#[test]
fn restoring_a_stashed_untracked_file_over_a_file_is_refused_unrecorded() {
    let (dir, worker, id) = stashed_with_untracked();
    let handle = worker.handle();
    write_file(dir.path(), "new.txt", "mine");

    let err = handle
        .restore_stash_file(id, "new.txt".into(), true)
        .unwrap_err();
    assert!(err.message.contains("already exists"), "{}", err.message);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("new.txt")).unwrap(),
        "mine"
    );
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}
