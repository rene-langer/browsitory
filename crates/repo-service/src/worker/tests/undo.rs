use super::*;

/// A sparse file over the undo snapshot limit by `extra` bytes (#1065): no 50 MB written to disk.
fn over_snapshot_limit(path: &Path, extra: u64) {
    std::fs::File::create(path)
        .unwrap()
        .set_len(git_core::undo::SNAPSHOT_FILE_LIMIT + extra)
        .unwrap();
}

fn blob_of_file_stored(repo: &Repository, path: &Path) -> bool {
    let id = git2::Oid::hash_file(git2::ObjectType::Blob, path).unwrap();
    repo.odb().unwrap().exists(id)
}

/// #1065: a switch's snapshots don't store an untracked file over the limit; the switch still
/// undoes, and the file is left as it is.
#[test]
fn a_switch_with_a_big_untracked_file_undoes_without_storing_it() {
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("other", &head, false).unwrap();
    write_file(dir.path(), "a.txt", "two\n");
    commit_all(&repo, "second");
    let dump = dir.path().join("dump.sql");
    over_snapshot_limit(&dump, 1);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.switch_branch("other".into(), no_events()).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "one\n"
    );
    assert!(!blob_of_file_stored(&repo, &dump));

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Switch to other".into()
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(
        std::fs::metadata(&dump).unwrap().len(),
        git_core::undo::SNAPSHOT_FILE_LIMIT + 1
    );
}

/// #1065: Undo of "Ignore" over a big file that changed since can't bring back what it never
/// stored: it says so (`FileNotSaved`) and changes nothing.
#[test]
fn undo_says_which_big_file_it_did_not_save() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let dump = dir.path().join("dump.sql");
    over_snapshot_limit(&dump, 1);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.ignore_path("dump.sql".into()).unwrap();
    over_snapshot_limit(&dump, 2);

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::FileNotSaved {
            label: "Ignore dump.sql".into(),
            message: "dump.sql is larger than 50 MB, so its contents weren't saved for undo, \
                      and it has changed since."
                .into()
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(),
        "dump.sql\n"
    );
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Ignore dump.sql")
    );
}

/// More untracked files than an undo snapshot stores (#1090), in `many/`.
fn over_untracked_limit(dir: &Path) {
    std::fs::create_dir(dir.join("many")).unwrap();
    for i in 0..=git_core::undo::SNAPSHOT_UNTRACKED_LIMIT {
        write_file(dir, &format!("many/{i}.txt"), &format!("small file {i}\n"));
    }
}

fn blob_stored(repo: &Repository, contents: &[u8]) -> bool {
    let id = git2::Oid::hash_object(git2::ObjectType::Blob, contents).unwrap();
    repo.odb().unwrap().exists(id)
}

/// #1090: a switch next to a folder of more untracked files than the limit stores none of them
/// in its snapshots; it still undoes, and leaves them as they are.
#[test]
fn a_switch_next_to_many_untracked_files_undoes_without_storing_them() {
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("other", &head, false).unwrap();
    write_file(dir.path(), "a.txt", "two\n");
    commit_all(&repo, "second");
    over_untracked_limit(dir.path());
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.switch_branch("other".into(), no_events()).unwrap();
    assert!(!blob_stored(&repo, b"small file 0\n"));
    assert!(!blob_stored(&repo, b"small file 10000\n"));

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Switch to other".into()
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("many/7.txt")).unwrap(),
        "small file 7\n"
    );
}

/// #1090: Undo of "Ignore" over an unsaved untracked file that changed since says so and
/// changes nothing.
#[test]
fn undo_says_which_untracked_file_it_did_not_save() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    over_untracked_limit(dir.path());
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.ignore_path("many/".into()).unwrap();
    write_file(dir.path(), "many/5.txt", "edited since then\n");

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::FileNotSaved {
            label: "Ignore many/".into(),
            message: "many/5.txt is one of more than 10,000 untracked files, so its contents \
                      weren't saved for undo, and it has changed since."
                .into()
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(),
        "many/\n"
    );
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Ignore many/")
    );
}

/// #1065: a discard keeps a full copy of what it discards, however big, so Undo brings it back.
#[test]
fn discarding_a_big_file_can_still_be_undone() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "data.bin", "small\n");
    commit_all(&repo, "initial");
    let data = dir.path().join("data.bin");
    over_snapshot_limit(&data, 1);
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.discard_file("data.bin".into()).unwrap();
    assert_eq!(std::fs::read_to_string(&data).unwrap(), "small\n");

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Discard changes to data.bin".into()
        }
    );
    assert_eq!(
        std::fs::metadata(&data).unwrap().len(),
        git_core::undo::SNAPSHOT_FILE_LIMIT + 1
    );
}

#[test]
fn undo_and_redo_a_discard_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    write_file(dir.path(), "a.txt", "precious\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.discard_file("a.txt".into()).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: Some("Discard changes to a.txt".into()),
            redo: None
        }
    );

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Discard changes to a.txt".into()
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "precious\n"
    );
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: None,
            redo: Some("Discard changes to a.txt".into())
        }
    );

    assert_eq!(
        handle.redo().unwrap(),
        UndoOutcome::Done {
            label: "Discard changes to a.txt".into()
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "one\n"
    );
}

#[test]
fn failed_and_no_op_commands_record_nothing() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    assert!(handle.delete_branch("missing".into(), false).is_err());
    handle.stage_file("a.txt".into()).unwrap(); // already clean: no change
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: None,
            redo: None
        }
    );
    assert_eq!(handle.undo().unwrap(), UndoOutcome::Nothing);
}

#[test]
fn a_new_command_clears_redo() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    write_file(dir.path(), "a.txt", "two\n");
    write_file(dir.path(), "b.txt", "b\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("a.txt".into()).unwrap();
    handle.undo().unwrap();
    handle.stage_file("b.txt".into()).unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: Some("Stage b.txt".into()),
            redo: None
        }
    );
}

#[test]
fn external_change_refuses_undo_and_keeps_the_entry() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    write_file(dir.path(), "a.txt", "precious\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.discard_file("a.txt".into()).unwrap();
    write_file(dir.path(), "a.txt", "typed later\n");
    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::RepositoryChanged {
            label: "Discard changes to a.txt".into()
        }
    );
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some("Discard changes to a.txt".into())
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "typed later\n"
    );
}

/// Undo that would put HEAD back on a branch another worktree has checked out since is a
/// refusal outcome naming that worktree, not a failure, and keeps the entry (#291).
#[test]
fn undo_onto_a_branch_held_by_another_worktree_is_a_refusal() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let base = repo.head().unwrap().shorthand().unwrap().to_string();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .create_branch("other".into(), "HEAD".into(), true)
        .unwrap();
    let label = handle.get_undo_state().unwrap().undo.unwrap();
    let parent = TempDir::new().unwrap();
    let linked = parent.path().join("linked");
    git_core::worktree::create_worktree(&repo, "linked", &linked, &base, None).unwrap();

    let UndoOutcome::BranchHeld {
        label: refused,
        message,
    } = handle.undo().unwrap()
    else {
        panic!("expected a BranchHeld refusal");
    };

    assert_eq!(refused, label);
    assert_eq!(
        held_folder(&message, &base, "is checked out"),
        std::fs::canonicalize(&linked).unwrap()
    );
    assert_eq!(handle.get_undo_state().unwrap().undo, Some(label));
}

#[test]
fn stage_during_a_conflicted_merge_is_not_recorded_and_abort_drops_pending() {
    let (dir, _repo) = conflicting_branches();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let outcome = handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();
    assert!(matches!(outcome, MergeOutcome::Conflicted { .. }));
    // A recordable command while the merge is paused must not become its own entry.
    write_file(dir.path(), "b.txt", "unrelated\n");
    handle.stage_file("b.txt".into()).unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: None,
            redo: None
        }
    );
    assert_eq!(handle.undo().unwrap(), UndoOutcome::OperationInProgress);
    assert_eq!(handle.redo().unwrap(), UndoOutcome::OperationInProgress);
    // An untracked file written mid-merge survives the abort, so the repo afterwards differs
    // from before the merge: only an explicit drop — not a "nothing changed" check — keeps
    // the aborted merge off the stack.
    write_file(dir.path(), "notes.txt", "kept\n");
    handle.abort_merge().unwrap();
    assert!(dir.path().join("notes.txt").exists());
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: None,
            redo: None
        }
    );
    assert_eq!(handle.undo().unwrap(), UndoOutcome::Nothing);
    // And the recorder is idle again: the next command records normally.
    handle
        .create_branch("after".into(), "HEAD".into(), true)
        .unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some("Create branch after".into())
    );
}

#[test]
fn a_conflicted_merge_finished_by_commit_is_one_entry() {
    let (dir, repo) = conflicting_branches();
    let main_tip = repo.head().unwrap().target().unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();
    handle
        .resolve_conflict("a.txt".into(), "resolved\n".into())
        .unwrap();
    handle
        .commit("Merge feature".into(), false, Vec::new(), mpsc::channel().0)
        .unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: Some("Merge feature".into()),
            redo: None
        }
    );
    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Merge feature".into()
        }
    );
    let reopened = git2::Repository::open(dir.path()).unwrap();
    assert_eq!(reopened.head().unwrap().target().unwrap(), main_tip);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "main\n"
    );
}

#[test]
fn history_survives_a_worker_restart_and_is_capped() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    {
        let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
        let handle = worker.handle();
        for n in 0..55 {
            handle
                .create_branch(format!("b{n}"), "HEAD".into(), true)
                .unwrap();
        }
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some("Create branch b54".into())
    );
    let mut undone = 0;
    while let UndoOutcome::Done { .. } = handle.undo().unwrap() {
        undone += 1;
    }
    assert_eq!(undone, 50);
}

fn staged_paths(dir: &std::path::Path) -> Vec<String> {
    let repo = Repository::open(dir).unwrap();
    let mut paths: Vec<String> = git_core::status::status(&repo)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.staged)
        .map(|entry| entry.path)
        .collect();
    paths.sort();
    paths
}

#[test]
fn staging_several_files_is_one_undo_step() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "seed.txt", "s\n");
    commit_all(&repo, "initial");
    for name in ["a.txt", "b.txt", "c.txt"] {
        write_file(dir.path(), name, "new\n");
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .stage_paths(vec!["a.txt".into(), "b.txt".into(), "c.txt".into()])
        .unwrap();
    assert_eq!(staged_paths(dir.path()), ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: Some("Stage 3 files".into()),
            redo: None
        }
    );

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Stage 3 files".into()
        }
    );
    assert!(staged_paths(dir.path()).is_empty());
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}

#[test]
fn unstaging_several_files_is_one_undo_step() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "seed.txt", "s\n");
    commit_all(&repo, "initial");
    write_file(dir.path(), "a.txt", "new\n");
    write_file(dir.path(), "b.txt", "new\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .stage_paths(vec!["a.txt".into(), "b.txt".into()])
        .unwrap();

    handle
        .unstage_paths(vec!["a.txt".into(), "b.txt".into()])
        .unwrap();
    assert!(staged_paths(dir.path()).is_empty());
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Unstage 2 files")
    );

    handle.undo().unwrap();
    assert_eq!(staged_paths(dir.path()), ["a.txt", "b.txt"]);
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Stage 2 files")
    );
}

#[test]
fn ignoring_several_patterns_is_one_undo_step() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "seed.txt", "s\n");
    commit_all(&repo, "initial");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .ignore_paths(vec!["a.log".into(), "/out/".into()])
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(),
        "a.log\n/out/\n"
    );
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Ignore 2 patterns")
    );

    handle.undo().unwrap();
    assert!(!dir.path().join(".gitignore").exists());
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}

#[test]
fn a_multi_path_command_of_one_path_is_labelled_like_the_single_one() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "seed.txt", "s\n");
    commit_all(&repo, "initial");
    write_file(dir.path(), "a.txt", "new\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.stage_paths(vec!["a.txt".into()]).unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Stage a.txt")
    );
    handle.unstage_paths(vec!["a.txt".into()]).unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Unstage a.txt")
    );
    handle.ignore_paths(vec!["a.txt".into()]).unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Ignore a.txt")
    );
}

#[test]
fn a_failed_multi_path_stage_records_nothing() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "seed.txt", "s\n");
    commit_all(&repo, "initial");
    write_file(dir.path(), "a.txt", "new\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    assert!(handle
        .stage_paths(vec!["a.txt".into(), "../escape.txt".into()])
        .is_err());
    assert!(staged_paths(dir.path()).is_empty());
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}

/// #1104: discarding a file next to more untracked files than the limit stores none of those
/// files for Undo (only the discarded one), and still undoes.
#[test]
fn a_discard_next_to_many_untracked_files_stores_only_its_own_file() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    write_file(dir.path(), "a.txt", "precious\n");
    std::fs::create_dir(dir.path().join("u")).unwrap();
    for i in 0..=git_core::undo::SNAPSHOT_UNTRACKED_LIMIT {
        write_file(
            dir.path(),
            &format!("u/{i}.txt"),
            &format!("untracked {i}\n"),
        );
    }
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle.discard_file("a.txt".into()).unwrap();
    assert!(!blob_of_file_stored(&repo, &dir.path().join("u/0.txt")));
    assert!(blob_of_file_stored(&repo, &dir.path().join("a.txt")));

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Discard changes to a.txt".into()
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "precious\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("u/7.txt")).unwrap(),
        "untracked 7\n"
    );
}

/// `git <args>` in `dir`, which must succeed; its output.
fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The branch `feature` (at HEAD) tracking `origin/feature`, a remote-tracking branch only.
fn feature_tracking_origin() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let d = dir.path();
    git_out(
        d,
        &["remote", "add", "origin", "https://example.invalid/r.git"],
    );
    git_out(d, &["update-ref", "refs/remotes/origin/feature", "HEAD"]);
    (dir, repo)
}

fn upstream_of(dir: &Path, branch: &str) -> String {
    git_out(
        dir,
        &[
            "for-each-ref",
            "--format=%(upstream:short)",
            &format!("refs/heads/{branch}"),
        ],
    )
}

/// #1151: Undo of a rename gives the old name its upstream back and leaves nothing under the new
/// name; Redo moves it again. Through the worker, whose entries keep only what changed.
#[test]
fn undo_and_redo_of_a_rename_keep_the_branch_upstream() {
    let (dir, _repo) = feature_tracking_origin();
    let d = dir.path();
    git_out(d, &["branch", "feature"]);
    git_out(d, &["branch", "-u", "origin/feature", "feature"]);
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .rename_branch("feature".into(), "feat2".into())
        .unwrap();
    assert_eq!(upstream_of(d, "feat2"), "origin/feature\n");

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Rename branch feature to feat2".into()
        }
    );
    assert_eq!(upstream_of(d, "feature"), "origin/feature\n");
    let config = git_out(d, &["config", "--local", "--list"]);
    assert!(!config.contains("branch.feat2."), "{config}");

    assert_eq!(
        handle.redo().unwrap(),
        UndoOutcome::Done {
            label: "Rename branch feature to feat2".into()
        }
    );
    assert_eq!(upstream_of(d, "feat2"), "origin/feature\n");
    let config = git_out(d, &["config", "--local", "--list"]);
    assert!(!config.contains("branch.feature."), "{config}");
}

/// #1151: the checkout of a remote branch (create and switch, then set its upstream): after its
/// Undo and Redo the branch tracks the remote branch again.
#[test]
fn redo_of_a_remote_branch_checkout_keeps_the_upstream() {
    let (dir, _repo) = feature_tracking_origin();
    let d = dir.path();
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .create_branch("feature".into(), "origin/feature".into(), true)
        .unwrap();
    handle
        .set_current_upstream("origin".into(), "feature".into())
        .unwrap();

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Create branch feature".into()
        }
    );
    assert_eq!(
        handle.redo().unwrap(),
        UndoOutcome::Done {
            label: "Create branch feature".into()
        }
    );

    assert_eq!(upstream_of(d, "feature"), "origin/feature\n");
}

/// `conflicting_branches` plus `b.txt` ("b") committed on the current branch and then edited
/// ("work in progress"), and a merge of `feature` stopped on its conflict in `a.txt`.
fn paused_merge_with_work_in_b() -> (TempDir, Repository, Worker, super::super::WorkerHandle) {
    let (dir, repo) = conflicting_branches();
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "add b");
    write_file(dir.path(), "b.txt", "work in progress\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    assert!(matches!(
        handle
            .start_merge(
                "feature".into(),
                git_core::merge::MergeOptions::default(),
                no_events(),
            )
            .unwrap(),
        MergeOutcome::Conflicted { .. }
    ));
    (dir, repo, worker, handle)
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

/// #1147: a discard while a merge is paused is an undo step of its own, which Undo and Redo run
/// during the pause; the merge stays paused, and the steps before it still wait for it.
#[test]
fn a_discard_during_a_paused_merge_is_its_own_undo_step() {
    let (dir, repo, _worker, handle) = paused_merge_with_work_in_b();
    let d = dir.path();

    handle.discard_file("b.txt".into()).unwrap();
    assert_eq!(read(d, "b.txt"), "b\n");
    assert_eq!(
        handle.get_undo_state().unwrap().undo.as_deref(),
        Some("Discard changes to b.txt")
    );

    let done = UndoOutcome::Done {
        label: "Discard changes to b.txt".into(),
    };
    assert_eq!(handle.undo().unwrap(), done);
    assert_eq!(read(d, "b.txt"), "work in progress\n");
    assert_eq!(repo.state(), git2::RepositoryState::Merge);
    assert_eq!(porcelain(d), "UU a.txt\n M b.txt\n");
    assert_eq!(handle.undo().unwrap(), UndoOutcome::OperationInProgress);

    assert_eq!(handle.redo().unwrap(), done);
    assert_eq!(read(d, "b.txt"), "b\n");
    assert_eq!(porcelain(d), "UU a.txt\n");
}

/// #1147: aborting the merge drops the merge's own entry but not the discard's, which still
/// brings the file back.
#[test]
fn a_discard_during_a_merge_still_undoes_after_the_merge_is_aborted() {
    let (dir, _repo, _worker, handle) = paused_merge_with_work_in_b();
    handle.discard_file("b.txt".into()).unwrap();

    handle.abort_merge().unwrap();

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Discard changes to b.txt".into()
        }
    );
    assert_eq!(read(dir.path(), "b.txt"), "work in progress\n");
}

/// `a.txt` stashed ("stashed"), then changed and committed ("other"), so popping the stash
/// conflicts: the index has conflicts and no operation is in progress. `b.txt` ("b") committed.
fn conflicted_stash_pop() -> (TempDir, Repository, Worker, super::super::WorkerHandle) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "base");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    write_file(dir.path(), "a.txt", "stashed\n");
    handle
        .save_stash(git_core::stash::StashOptions::default())
        .unwrap();
    write_file(dir.path(), "a.txt", "other\n");
    commit_all(&repo, "other");
    let stash = handle.list_stashes().unwrap()[0].commit_id.clone();
    assert!(matches!(
        handle.pop_stash(0, stash, false).unwrap(),
        git_core::stash::StashApplyOutcome::Conflicted { .. }
    ));
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    (dir, repo, worker, handle)
}

/// #1147: after a conflicted stash pop the index has conflicts; a discard is still recorded, and
/// its Undo (also after a restart) brings the file back.
#[test]
fn a_discard_while_the_index_has_conflicts_is_recorded() {
    let (dir, _repo, worker, handle) = conflicted_stash_pop();
    let d = dir.path();
    write_file(d, "b.txt", "an hour of work\n");

    handle.discard_file("b.txt".into()).unwrap();
    assert_eq!(read(d, "b.txt"), "b\n");
    let (_worker, handle) = restart(worker, handle, d);

    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Discard changes to b.txt".into()
        }
    );
    assert_eq!(read(d, "b.txt"), "an hour of work\n");
    assert_eq!(porcelain(d), "UU a.txt\n M b.txt\n");
}

/// #1147: a hard reset can't be recorded while the index has conflicts (its index can't be
/// brought back), so it is refused with the reason, and changes nothing.
#[test]
fn a_hard_reset_while_the_index_has_conflicts_is_refused() {
    let (dir, repo, _worker, handle) = conflicted_stash_pop();
    let d = dir.path();
    write_file(d, "b.txt", "an hour of work\n");
    let head = repo.head().unwrap().target().unwrap().to_string();

    let result = handle.reset_to_commit(head, git_core::reset::ResetMode::Hard);

    assert_eq!(
        result,
        Err(crate::wire::ErrorDto::from(
            super::super::undo::DISCARD_CONFLICTED
        ))
    );
    assert_eq!(read(d, "b.txt"), "an hour of work\n");
    assert_eq!(porcelain(d), "UU a.txt\n M b.txt\n");
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}

/// #1147: applying and staging a patch changes the index, which a paused merge's step can't
/// record: refused with the reason, nothing changed.
#[test]
fn applying_and_staging_a_patch_during_a_paused_merge_is_refused() {
    let (dir, _repo, _worker, handle) = paused_merge_with_work_in_b();
    let patch = b"diff --git a/c.txt b/c.txt\nnew file mode 100644\n--- /dev/null\n+++ b/c.txt\n\
@@ -0,0 +1 @@\n+c\n"
        .to_vec();

    let result = handle.apply_patch(patch, git_core::patch::PatchApply::Stage);

    assert_eq!(
        result,
        Err(crate::wire::ErrorDto::from(
            super::super::undo::DISCARD_PAUSED
        ))
    );
    assert!(!dir.path().join("c.txt").exists());
}

/// #1147: a discard whose files can't be saved for Undo (here an untracked file nobody may
/// read) isn't made; the reply names the file.
#[test]
#[cfg(unix)]
fn a_discard_whose_files_cannot_be_saved_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "one\n");
    commit_all(&repo, "initial");
    write_file(d, "a.txt", "precious\n");
    let secret = d.join("secret.txt");
    write_file(d, "secret.txt", "s\n");
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&secret).is_ok() {
        return; // root reads it anyway: no failure to provoke
    }
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();

    let error = handle.discard_file("a.txt".into()).unwrap_err();

    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        error
            .message
            .starts_with("Couldn't save the files for undo, so nothing was changed: "),
        "{error:?}"
    );
    assert!(error.message.contains("secret.txt"), "{error:?}");
    assert_eq!(read(d, "a.txt"), "precious\n");
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}

/// `git status --porcelain` in `dir` (the git CLI is the reference).
fn porcelain(dir: &Path) -> String {
    let output = test_support::git(dir, &["status", "--porcelain"]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// #1154: a branch created from another commit and switched to rewrites the work tree; Undo
/// takes the work tree back too, not only HEAD, the ref and the index.
#[test]
fn undo_of_create_and_switch_from_another_commit_restores_the_work_tree() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let base = repo.head().unwrap().shorthand().unwrap().to_string();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("other", &head, false).unwrap();
    repo.set_head("refs/heads/other").unwrap();
    write_file(dir.path(), "a.txt", "other\n");
    write_file(dir.path(), "only-other.txt", "o\n");
    commit_all(&repo, "other");
    repo.set_head(&format!("refs/heads/{base}")).unwrap();
    repo.checkout_head(Some(
        git2::build::CheckoutBuilder::new()
            .force()
            .remove_untracked(true),
    ))
    .unwrap();
    assert_eq!(porcelain(dir.path()), "");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .create_branch("feature".into(), "other".into(), true)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "other\n"
    );
    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Create branch feature".into()
        }
    );

    assert_eq!(repo.head().unwrap().shorthand().unwrap(), base);
    assert_eq!(porcelain(dir.path()), "");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "a\n"
    );
    assert!(!dir.path().join("only-other.txt").exists());
}

/// The refs that keep undo snapshots alive, of every worktree.
fn undo_refs(repo: &Repository) -> Vec<String> {
    let mut names: Vec<String> = repo
        .references_glob("refs/browsitory/undo*")
        .unwrap()
        .map(|reference| reference.unwrap().name().unwrap().to_string())
        .collect();
    names.sort();
    names
}

/// #1123: Clear undo history forgets every Undo and Redo step and removes the refs that keep
/// their snapshots (a mirror push would copy them, untracked and discarded file contents
/// included). Nothing else changes, and the next command is recorded again.
#[test]
fn clear_undo_history_forgets_every_step_and_removes_its_refs() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let tagged = test_support::git(dir.path(), &["tag", "-a", "-m", "annotated", "v1"]);
    assert!(tagged.status.success(), "{tagged:?}");
    write_file(dir.path(), "a.txt", "secret\n");
    write_file(dir.path(), "notes.env", "API_KEY=1\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.discard_file("a.txt".into()).unwrap();
    handle.delete_tag("v1".into()).unwrap();
    handle.undo().unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: Some("Discard changes to a.txt".into()),
            redo: Some("Delete tag v1".into())
        }
    );
    assert_eq!(
        undo_refs(&repo),
        [
            "refs/browsitory/undo-keep/main/0",
            "refs/browsitory/undo/main"
        ]
    );

    handle.clear_undo_history().unwrap();

    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: None,
            redo: None
        }
    );
    assert_eq!(undo_refs(&repo), Vec::<String>::new());
    assert_eq!(handle.undo().unwrap(), UndoOutcome::Nothing);
    assert_eq!(handle.redo().unwrap(), UndoOutcome::Nothing);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "one\n"
    );
    assert!(dir.path().join("notes.env").exists());
    assert!(repo.find_reference("refs/tags/v1").is_ok());
    drop(worker);
    let reopened = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = reopened.handle();
    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: None,
            redo: None
        }
    );
    handle
        .create_branch("after".into(), "HEAD".into(), false)
        .unwrap();
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some("Create branch after".into())
    );
}

/// #1123: a paused operation's entry goes too: the merge finished after the clear leaves
/// nothing to undo.
#[test]
fn clear_undo_history_during_a_paused_merge_leaves_nothing_to_undo_when_it_ends() {
    let (dir, repo) = conflicting_branches();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .start_merge(
            "feature".into(),
            git_core::merge::MergeOptions::default(),
            no_events(),
        )
        .unwrap();
    assert_eq!(undo_refs(&repo), ["refs/browsitory/undo/main"]);

    handle.clear_undo_history().unwrap();
    assert_eq!(undo_refs(&repo), Vec::<String>::new());
    handle
        .resolve_conflict("a.txt".into(), "resolved\n".into())
        .unwrap();
    handle
        .commit("Merge feature".into(), false, Vec::new(), mpsc::channel().0)
        .unwrap();

    assert_eq!(
        handle.get_undo_state().unwrap(),
        UndoState {
            undo: None,
            redo: None
        }
    );
    assert_eq!(undo_refs(&repo), Vec::<String>::new());
}

/// #1123: the history cleared is the open worktree's, as Undo and Redo show it; a linked
/// worktree keeps its own.
#[test]
fn clear_undo_history_leaves_another_worktrees_history() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let base = repo.head().unwrap().shorthand().unwrap().to_string();
    let parent = TempDir::new().unwrap();
    let linked = parent.path().join("linked");
    git_core::worktree::create_worktree(&repo, "linked", &linked, "linked", Some(&base)).unwrap();
    let main = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let other = Worker::spawn(linked.clone()).unwrap();
    main.handle()
        .create_branch("in-main".into(), "HEAD".into(), false)
        .unwrap();
    other
        .handle()
        .create_branch("in-linked".into(), "HEAD".into(), false)
        .unwrap();
    assert_eq!(
        undo_refs(&repo),
        [
            "refs/browsitory/undo/main",
            "refs/browsitory/undo/wt/linked"
        ]
    );

    main.handle().clear_undo_history().unwrap();

    assert_eq!(undo_refs(&repo), ["refs/browsitory/undo/wt/linked"]);
    assert_eq!(main.handle().get_undo_state().unwrap().undo, None);
    assert_eq!(
        other.handle().get_undo_state().unwrap().undo,
        Some("Create branch in-linked".into())
    );
}

/// #1123: while another window keeps the undo history busy, Clear says so and changes nothing.
#[test]
fn clear_undo_history_refuses_while_another_window_keeps_the_history_busy() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .create_branch("b".into(), "HEAD".into(), false)
        .unwrap();
    let held = match super::super::state_lock::StateLock::open(&repo).try_acquire() {
        super::super::state_lock::Acquire::Held(guard) => guard,
        _ => panic!("the lock is free"),
    };

    let error = handle.clear_undo_history().unwrap_err();

    assert_eq!(error.message, super::super::undo::UNDO_BUSY);
    drop(held);
    assert_eq!(undo_refs(&repo), ["refs/browsitory/undo/main"]);
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some("Create branch b".into())
    );
}

/// #1123: a history written by a newer version is never overwritten, cleared or not.
#[test]
fn clear_undo_history_refuses_a_history_written_by_a_newer_version() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial");
    let file = repo.path().join("browsitory").join("undo.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"version":999,"undo":[],"redo":[]}"#).unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    let error = worker.handle().clear_undo_history().unwrap_err();

    assert!(error.message.contains("newer version"), "{error:?}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        r#"{"version":999,"undo":[],"redo":[]}"#
    );
}

/// #1152: a pull with local changes it doesn't touch fast-forwards; Undo takes the pull back
/// and keeps them.
#[test]
fn undo_of_a_pull_with_local_changes_keeps_them() {
    let (upstream_dir, upstream) = init_repo();
    write_file(upstream_dir.path(), "a.txt", "a\n");
    commit_all(&upstream, "first");
    let first = upstream.head().unwrap().target().unwrap();
    let local_dir = TempDir::new().unwrap();
    let local =
        Repository::clone(upstream_dir.path().to_str().unwrap(), local_dir.path()).expect("clone");
    {
        let mut config = local.config().unwrap();
        config.set_str("user.name", "Test User").unwrap();
        config.set_str("user.email", "test@example.com").unwrap();
    }
    write_file(upstream_dir.path(), "b.txt", "b\n");
    commit_all(&upstream, "second");
    write_file(local_dir.path(), "a.txt", "a, edited\n");
    write_file(local_dir.path(), "notes.txt", "notes\n");
    let worker = Worker::spawn(local_dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let (events, _received) = mpsc::channel();

    let outcome = handle.pull_current_upstream(events).unwrap();

    assert!(
        matches!(outcome, git_core::remote::PullOutcome::FastForwarded { .. }),
        "{outcome:?}"
    );
    assert_eq!(read(local_dir.path(), "b.txt"), "b\n");
    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Pull".into()
        }
    );
    assert_eq!(local.head().unwrap().target(), Some(first));
    assert!(!local_dir.path().join("b.txt").exists());
    assert_eq!(read(local_dir.path(), "a.txt"), "a, edited\n");
    assert_eq!(read(local_dir.path(), "notes.txt"), "notes\n");
}

/// #1490: a command whose state can't be saved for undo (here an untracked file nobody may
/// read) isn't run: run unrecorded, the next Undo would take back the step before it.
#[test]
#[cfg(unix)]
fn a_command_whose_state_cannot_be_saved_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "one\n");
    commit_all(&repo, "initial");
    let secret = d.join("secret.txt");
    write_file(d, "secret.txt", "s\n");
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&secret).is_ok() {
        return; // root reads it anyway: no failure to provoke
    }
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();

    let error = handle.ignore_path("*.log".into()).unwrap_err();

    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        error
            .message
            .starts_with("Couldn't save the state for undo, so nothing was changed: "),
        "{error:?}"
    );
    assert!(error.message.contains("secret.txt"), "{error:?}");
    assert!(!d.join(".gitignore").exists());
    assert_eq!(handle.get_undo_state().unwrap().undo, None);
}

/// #1490: the undo state names the newest step by id, and an Undo meant for an older one
/// restores nothing and says which step is the newest.
#[test]
fn an_undo_meant_for_an_older_step_restores_nothing() {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "one\n");
    commit_all(&repo, "initial");
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.ignore_path("*.log".into()).unwrap();
    let first = handle.get_undo_status().unwrap().undo_id.expect("an id");
    handle.ignore_path("*.tmp".into()).unwrap();
    let newest = handle.get_undo_status().unwrap();
    let second = newest.undo_id.expect("an id");
    assert_ne!(first, second);

    assert_eq!(
        handle.undo_expected(first),
        Ok(UndoOutcome::Superseded {
            label: "Ignore *.tmp".into()
        })
    );
    assert_eq!(read(d, ".gitignore"), "*.log\n*.tmp\n");
    assert_eq!(
        handle.undo_expected(second),
        Ok(UndoOutcome::Done {
            label: "Ignore *.tmp".into()
        })
    );
    assert_eq!(read(d, ".gitignore"), "*.log\n");
}
