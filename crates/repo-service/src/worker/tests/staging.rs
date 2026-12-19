use super::*;
const HUNK: git_core::diff::HunkOptions = git_core::diff::HunkOptions {
    context_lines: 3,
    algorithm: git_core::diff::DiffAlgorithm::Default,
};

/// Every line's content of `hunk`, as the UI displays it.
fn shown(hunk: &git_core::diff::DiffHunk) -> Vec<String> {
    hunk.lines.iter().map(|line| line.content.clone()).collect()
}

/// #1494: a whole-hunk stage, unstage or discard of a file that changed since its diff was shown
/// is refused, and the file and index stay as they are.
#[test]
fn whole_hunk_commands_refuse_a_hunk_that_changed_since_it_was_shown() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f", "a\nb\nc\nd\n");
    commit_all(&repo, "init");
    write_file(dir.path(), "f", "A\nb\nc\nd\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let diff = |staged| {
        handle
            .get_working_diff(
                "f".into(),
                staged,
                git_core::diff::DiffOptions::default(),
                None,
            )
            .unwrap()
    };
    let unstaged = diff(false);
    write_file(dir.path(), "f", "A\ntoken=SECRET\nb\nc\nd\n");
    let h = &unstaged[0];

    let staged = handle.stage_hunk("f".into(), h.old_start, h.new_start, HUNK, shown(h));
    assert!(staged.unwrap_err().message.contains("hunk not found"));
    let discarded = handle.discard_hunk("f".into(), h.old_start, h.new_start, HUNK, shown(h));
    assert!(discarded.unwrap_err().message.contains("hunk not found"));
    let on_disk = std::fs::read_to_string(dir.path().join("f")).unwrap();
    assert_eq!(on_disk, "A\ntoken=SECRET\nb\nc\nd\n");
    assert!(diff(true).is_empty(), "nothing was staged");

    write_file(dir.path(), "f", "A\nb\nc\nd\n");
    handle.stage_file("f".into()).unwrap();
    let shown_staged = diff(true);
    write_file(dir.path(), "f", "A\nB\nc\nd\n");
    handle.stage_file("f".into()).unwrap();
    let staged_now = diff(true);
    let h = &shown_staged[0];
    let unstaged = handle.unstage_hunk("f".into(), h.old_start, h.new_start, HUNK, shown(h));
    assert!(unstaged.unwrap_err().message.contains("hunk not found"));
    assert_eq!(diff(true), staged_now, "the index is unchanged");
}

#[test]
fn failed_signing_replies_err_and_records_no_undo_entry() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "base");
    repo.config()
        .unwrap()
        .set_bool("commit.gpgSign", true)
        .unwrap();
    super::set_user_config(&repo, "gpg.program", "browsitory-no-such-gpg");
    write_file(dir.path(), "b.txt", "b");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("b.txt".into()).unwrap();
    let undo_before = handle.get_undo_state().unwrap().undo;
    let result = handle.commit("signed?".into(), false, Vec::new(), mpsc::channel().0);

    assert_eq!(
        result.unwrap_err(),
        crate::wire::ErrorDto::from("Signing program 'browsitory-no-such-gpg' was not found.")
    );
    assert_eq!(handle.get_undo_state().unwrap().undo, undo_before);
}

#[test]
fn stage_hunk_then_commit_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "tracked.txt", "line one\nline two\n");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "tracked.txt", "line one changed\nline two\n");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let hunks = handle
        .get_working_diff(
            "tracked.txt".into(),
            false,
            git_core::diff::DiffOptions::default(),
            None,
        )
        .unwrap();
    assert_eq!(hunks.len(), 1);

    handle
        .stage_hunk(
            "tracked.txt".into(),
            hunks[0].old_start,
            hunks[0].new_start,
            HUNK,
            shown(&hunks[0]),
        )
        .unwrap();

    let staged = handle.get_status().unwrap();
    assert!(staged.iter().any(|e| e.path == "tracked.txt" && e.staged));
}

#[test]
fn unstage_hunk_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "tracked.txt", "line one\nline two\n");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "tracked.txt", "line one changed\nline two\n");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let hunks = handle
        .get_working_diff(
            "tracked.txt".into(),
            false,
            git_core::diff::DiffOptions::default(),
            None,
        )
        .unwrap();
    handle
        .stage_hunk(
            "tracked.txt".into(),
            hunks[0].old_start,
            hunks[0].new_start,
            HUNK,
            shown(&hunks[0]),
        )
        .unwrap();

    handle
        .unstage_hunk(
            "tracked.txt".into(),
            hunks[0].old_start,
            hunks[0].new_start,
            HUNK,
            shown(&hunks[0]),
        )
        .unwrap();

    let status = handle.get_status().unwrap();
    assert!(!status.iter().any(|e| e.path == "tracked.txt" && e.staged));
}

#[test]
fn discard_hunk_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "tracked.txt", "line one\nline two\n");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "tracked.txt", "line one changed\nline two\n");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let hunks = handle
        .get_working_diff(
            "tracked.txt".into(),
            false,
            git_core::diff::DiffOptions::default(),
            None,
        )
        .unwrap();

    handle
        .discard_hunk(
            "tracked.txt".into(),
            hunks[0].old_start,
            hunks[0].new_start,
            HUNK,
            shown(&hunks[0]),
        )
        .unwrap();

    let on_disk = std::fs::read_to_string(dir.path().join("tracked.txt")).unwrap();
    assert_eq!(on_disk.replace("\r\n", "\n"), "line one\nline two\n");
}

#[test]
fn a_staged_rename_diffs_old_against_new() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "old.txt", "one\ntwo\nthree\nfour\n");
    commit_all(&repo, "base");
    std::fs::remove_file(dir.path().join("old.txt")).unwrap();
    write_file(dir.path(), "new.txt", "one\nTWO\nthree\nfour\n");
    let mut index = repo.index().unwrap();
    index.remove_path(std::path::Path::new("old.txt")).unwrap();
    index.add_path(std::path::Path::new("new.txt")).unwrap();
    index.write().unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let opts = git_core::diff::DiffOptions::default();
    let hunks = handle
        .get_working_diff("new.txt".into(), true, opts, Some("old.txt".into()))
        .unwrap();
    let edits: Vec<_> = hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .filter(|l| l.origin != git_core::diff::DiffLineOrigin::Context)
        .map(|l| l.content.clone())
        .collect();
    assert_eq!(edits, vec!["two\n".to_string(), "TWO\n".to_string()]);

    // Without old_path a staged rename is a whole-file add, as before.
    let added = handle
        .get_working_diff("new.txt".into(), true, opts, None)
        .unwrap();
    assert_eq!(added[0].lines.len(), 4);
}

#[test]
fn line_and_file_commands_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "a\nb\nc\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "f.txt", "a\nB\nc\nd\n");
    write_file(dir.path(), "junk.log", "x\n");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let opts = git_core::diff::DiffOptions::default();
    let hunk = handle
        .get_working_diff("f.txt".into(), false, opts, None)
        .unwrap()
        .remove(0);

    let shown = |h: &git_core::diff::DiffHunk| -> Vec<String> {
        h.lines.iter().map(|l| l.content.clone()).collect()
    };
    // A hunk shown with different content (stale view) is refused, nothing changes.
    let stale = handle.stage_lines(
        "f.txt".into(),
        hunk.old_start,
        hunk.new_start,
        HUNK,
        vec![4],
        vec!["not what is on disk\n".into()],
    );
    assert!(stale.unwrap_err().message.contains("hunk not found"));
    assert!(handle
        .get_working_diff("f.txt".into(), true, opts, None)
        .unwrap()
        .is_empty());

    handle
        .stage_lines(
            "f.txt".into(),
            hunk.old_start,
            hunk.new_start,
            HUNK,
            vec![4],
            shown(&hunk),
        )
        .unwrap();
    let staged = handle
        .get_working_diff("f.txt".into(), true, opts, None)
        .unwrap()
        .remove(0);
    handle
        .unstage_lines(
            "f.txt".into(),
            staged.old_start,
            staged.new_start,
            HUNK,
            vec![staged.lines.len() as u32 - 1],
            shown(&staged),
        )
        .unwrap();
    assert!(handle
        .get_working_diff("f.txt".into(), true, opts, None)
        .unwrap()
        .is_empty());

    let hunk = handle
        .get_working_diff("f.txt".into(), false, opts, None)
        .unwrap()
        .remove(0);
    handle
        .discard_lines(
            "f.txt".into(),
            hunk.old_start,
            hunk.new_start,
            HUNK,
            vec![4],
            shown(&hunk),
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("f.txt"))
            .unwrap()
            .replace("\r\n", "\n"),
        "a\nB\nc\n"
    );

    handle.ignore_path("*.log".into()).unwrap();
    handle.discard_file("f.txt".into()).unwrap();
    write_file(dir.path(), "u.tmp", "u\n");
    write_file(dir.path(), "late.tmp", "late\n");
    handle.discard_all_unstaged(vec!["u.tmp".into()]).unwrap();
    assert!(!dir.path().join("u.tmp").exists());
    assert!(dir.path().join("late.tmp").exists(), "only listed paths");
    std::fs::remove_file(dir.path().join("late.tmp")).unwrap();
    let status = handle.get_status().unwrap();
    assert!(
        status
            .iter()
            .all(|e| e.path == ".gitignore" || e.path == "junk.log"),
        "{status:?}"
    );

    assert!(handle
        .stage_lines("f.txt".into(), 99, 99, HUNK, vec![0], vec![])
        .is_err());
    assert!(
        handle.get_status().is_ok(),
        "worker survives a failed command"
    );
}

/// #527: the operating system refusing a file access reaches the transports as
/// `ErrorKind::PermissionDenied`, decided from libgit2's typed error in the worker. Skipped
/// where the permission bits don't bind (running as root).
#[cfg(unix)]
#[test]
fn an_unreadable_file_answers_permission_denied() {
    use crate::wire::ErrorKind;
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "base");
    write_file(dir.path(), "secret.txt", "secret");
    let path = dir.path().join("secret.txt");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&path).is_ok() {
        return;
    }

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let staged = handle.stage_file("secret.txt".into());
    let diff = handle.get_working_diff(
        "secret.txt".into(),
        false,
        git_core::diff::DiffOptions::default(),
        None,
    );
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

    let error = staged.unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{}", error.message);
    let error = diff.unwrap_err();
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{}", error.message);
    // Another failure keeps `Other`.
    let error = handle.stage_file("../outside.txt".into()).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Other, "{}", error.message);
}

/// #1066: a diff over the size limit answers `DiffTooLarge`; loaded anyway (no limit) its hunks
/// show, and staging one (which re-diffs with the hunk's own options, never limited) works.
#[test]
fn a_diff_over_the_size_limit_is_diff_too_large_and_stages_once_loaded_anyway() {
    let (dir, repo) = init_repo();
    let big = "line\n".repeat(2000);
    write_file(dir.path(), "big.txt", &big);
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "big.txt", &format!("changed\n{big}"));

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let limited = git_core::diff::DiffOptions {
        max_file_bytes: Some(1000),
        ..git_core::diff::DiffOptions::default()
    };
    let refused = handle
        .get_working_diff("big.txt".into(), false, limited, None)
        .unwrap_err();
    assert_eq!(refused.kind, crate::wire::ErrorKind::DiffTooLarge);

    let hunks = handle
        .get_working_diff(
            "big.txt".into(),
            false,
            git_core::diff::DiffOptions::default(),
            None,
        )
        .unwrap();
    assert_eq!(hunks.len(), 1);
    handle
        .stage_hunk(
            "big.txt".into(),
            hunks[0].old_start,
            hunks[0].new_start,
            HUNK,
            shown(&hunks[0]),
        )
        .unwrap();
    let staged = handle
        .get_working_diff(
            "big.txt".into(),
            true,
            git_core::diff::DiffOptions::default(),
            None,
        )
        .unwrap();
    assert_eq!(staged.len(), 1);
}

/// A stage refused because another program held `index.lock` doesn't take effect with the
/// next command that writes the index (#1166).
#[test]
fn a_stage_that_failed_on_a_locked_index_is_not_applied_by_the_next_stage() {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    write_file(d, "b.txt", "b\n");
    commit_all(&repo, "base");
    write_file(d, "a.txt", "a, edited\n");
    write_file(d, "b.txt", "b, edited\n");
    let worker = Worker::spawn(d.to_path_buf()).unwrap();
    let handle = worker.handle();
    let lock = repo.path().join("index.lock");
    std::fs::write(&lock, "").unwrap();

    assert!(handle.stage_file("a.txt".into()).is_err());
    std::fs::remove_file(&lock).unwrap();
    handle.stage_file("b.txt".into()).unwrap();

    let status = test_support::git(d, &["status", "--short"]);
    assert_eq!(
        String::from_utf8_lossy(&status.stdout),
        " M a.txt\nM  b.txt\n"
    );
}

/// What `git config` in a terminal changes while the repository is open: libgit2 caches
/// `core.autocrlf` and the other core settings per open repository (#904).
fn set_outside(dir: &Path, key: &str, value: &str) {
    let output = test_support::git(dir, &["config", key, value]);
    assert!(output.status.success(), "{output:?}");
}

/// The staged content of `path`, as git reads it.
fn staged(dir: &Path, path: &str) -> Vec<u8> {
    let output = test_support::git(dir, &["cat-file", "blob", &format!(":{path}")]);
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

#[test]
fn staging_follows_core_autocrlf_set_outside_the_app_while_the_repository_is_open() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    write_file(dir.path(), "a.txt", "one\r\n");
    handle.stage_file("a.txt".into()).unwrap();
    assert_eq!(staged(dir.path(), "a.txt"), b"one\r\n");

    set_outside(dir.path(), "core.autocrlf", "true");
    write_file(dir.path(), "b.txt", "two\r\n");
    handle.stage_file("b.txt".into()).unwrap();
    write_file(dir.path(), "c.txt", "three\r\n");
    let added = test_support::git(dir.path(), &["add", "c.txt"]);
    assert!(added.status.success(), "{added:?}");

    assert_eq!(staged(dir.path(), "c.txt"), b"three\n");
    assert_eq!(staged(dir.path(), "b.txt"), b"two\n");
}

#[test]
fn staging_follows_core_autocrlf_unset_outside_the_app_while_the_repository_is_open() {
    let (dir, repo) = init_repo();
    repo.config()
        .unwrap()
        .set_bool("core.autocrlf", true)
        .unwrap();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    write_file(dir.path(), "a.txt", "one\r\n");
    handle.stage_file("a.txt".into()).unwrap();
    assert_eq!(staged(dir.path(), "a.txt"), b"one\n");

    set_outside(dir.path(), "core.autocrlf", "false");
    write_file(dir.path(), "b.txt", "two\r\n");
    handle.stage_file("b.txt".into()).unwrap();

    assert_eq!(staged(dir.path(), "b.txt"), b"two\r\n");
}

/// #1033: a write that another Git program's `index.lock` stops reaches the transports as
/// `ErrorKind::LockHeld`, decided from libgit2's error code in the worker; once the lock is gone
/// the same request works.
#[test]
fn staging_while_another_program_holds_the_index_lock_answers_lock_held() {
    use crate::wire::ErrorKind;
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "base");
    write_file(dir.path(), "a.txt", "a, edited");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let lock = repo.path().join("index.lock");
    std::fs::write(&lock, "").unwrap();

    let error = handle.stage_file("a.txt".into()).unwrap_err();

    assert_eq!(error.kind, ErrorKind::LockHeld, "{}", error.message);
    std::fs::remove_file(&lock).unwrap();
    handle.stage_file("a.txt".into()).unwrap();
}

/// #1033: a branch whose ref another Git program holds locked can't be created: `LockHeld`.
#[test]
fn creating_a_branch_whose_ref_is_locked_answers_lock_held() {
    use crate::wire::ErrorKind;
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "base");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    std::fs::write(repo.path().join("refs/heads/feature.lock"), "").unwrap();

    let error = handle
        .create_branch("feature".into(), "HEAD".into(), false)
        .unwrap_err();

    assert_eq!(error.kind, ErrorKind::LockHeld, "{}", error.message);
}

fn staged_text(repo: &Repository, path: &str) -> String {
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    let id = index.get_path(Path::new(path), 0).unwrap().id;
    String::from_utf8(repo.find_blob(id).unwrap().content().to_vec()).unwrap()
}

/// #1261: "Edit staged version…" reads and saves the index blob through the worker, leaves the
/// work tree alone, and is one undo step that brings the previous staged version back.
#[test]
fn edit_staged_text_round_trips_and_undoes_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "a.txt", "one\ntwo\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("a.txt".into()).unwrap();
    write_file(dir.path(), "a.txt", "one\ntwo\nthree\n");

    let text = handle.read_staged_text("a.txt".into()).unwrap();
    assert_eq!(text, "one\ntwo\n");
    handle
        .write_staged_text("a.txt".into(), text, "ONE\ntwo\n".into())
        .unwrap();

    assert_eq!(staged_text(&repo, "a.txt"), "ONE\ntwo\n");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert_eq!(
        handle.undo().unwrap(),
        UndoOutcome::Done {
            label: "Edit staged version of a.txt".into()
        }
    );
    assert_eq!(staged_text(&repo, "a.txt"), "one\ntwo\n");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}

/// #1261: a refused save (the staged version changed since it was read) replies with the
/// reason and records no undo step.
#[test]
fn a_refused_staged_edit_replies_err_and_records_no_undo_step() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "initial commit");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let undo_before = handle.get_undo_state().unwrap().undo;

    let result = handle.write_staged_text("a.txt".into(), "other\n".into(), "new\n".into());

    assert_eq!(
        result.unwrap_err(),
        crate::wire::ErrorDto::from(
            "The staged version of 'a.txt' changed since it was opened; nothing was saved. Open it again."
        )
    );
    assert_eq!(handle.get_undo_state().unwrap().undo, undo_before);
    assert_eq!(staged_text(&repo, "a.txt"), "one\n");
    assert_eq!(
        handle.read_staged_text("missing.txt".into()).unwrap_err(),
        crate::wire::ErrorDto::from("'missing.txt' has no staged version to edit.")
    );
}
