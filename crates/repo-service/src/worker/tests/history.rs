use super::*;

#[test]
fn get_blame_reflects_a_commit() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello\n");
    commit_all(&repo, "initial commit");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let lines = worker
        .handle()
        .get_blame("HEAD".into(), "file.txt".into())
        .unwrap();

    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].content, "hello");
}

#[test]
fn get_blame_refuses_a_binary_file_as_blame_unavailable() {
    let (dir, repo) = init_repo();
    std::fs::write(dir.path().join("data.bin"), b"\0\x01\x02\nmore\n").unwrap();
    commit_all(&repo, "add binary");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let error = worker
        .handle()
        .get_blame("HEAD".into(), "data.bin".into())
        .unwrap_err();

    assert_eq!(error.kind, crate::wire::ErrorKind::BlameUnavailable);
    assert_eq!(
        error.message,
        "This file is binary, so it has no line-by-line blame."
    );
}

#[test]
fn get_file_history_and_rename_diff_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "l1\nl2\nl3\nl4\nl5\n");
    commit_all(&repo, "add file");
    write_file(dir.path(), "other.txt", "x\n");
    commit_all(&repo, "unrelated");
    write_file(dir.path(), "file.txt", "l1\nl2\nl3\nl4\nCHANGED\n");
    commit_all(&repo, "edit file");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let history = handle
        .get_file_history("file.txt".into(), 10)
        .unwrap()
        .entries;

    let summaries: Vec<&str> = history.iter().map(|e| e.commit.summary.as_str()).collect();
    assert_eq!(summaries, vec!["edit file", "add file"]);

    // No rename in this repo: diffing the same path as both sides behaves like commit_diff.
    let hunks = handle
        .get_commit_rename_diff(
            history[0].commit.id.clone(),
            "file.txt".into(),
            "file.txt".into(),
            git_core::diff::DiffOptions::default(),
        )
        .unwrap();
    assert_eq!(hunks.len(), 1);
}

#[test]
fn get_line_history_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "l1\nl2\nl3\nl4\nl5\n");
    commit_all(&repo, "add file");
    write_file(dir.path(), "file.txt", "l1\nTWO\nl3\nl4\nl5\n");
    commit_all(&repo, "edit two");
    write_file(dir.path(), "file.txt", "l1\nTWO\nl3\nl4\nFIVE\n");
    commit_all(&repo, "edit five");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let history = handle
        .get_line_history("HEAD".into(), "file.txt".into(), 1, 3, 10)
        .unwrap();

    let summaries: Vec<&str> = history
        .entries
        .iter()
        .map(|e| e.commit.summary.as_str())
        .collect();
    assert_eq!(summaries, vec!["edit two", "add file"]);
    assert!(!history.truncated);

    let error = handle
        .get_line_history("HEAD".into(), "file.txt".into(), 4, 9, 10)
        .unwrap_err();
    assert_eq!(
        error,
        crate::wire::ErrorDto::from("Lines 4-9 aren't in the file, which has 5 lines.")
    );
}

#[test]
fn range_and_working_tree_compares_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "first");
    let first = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    write_file(dir.path(), "a.txt", "two\n");
    commit_all(&repo, "second");
    let second = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    write_file(dir.path(), "a.txt", "three\n");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let a = git_core::diff::ChangedFile {
        path: "a.txt".into(),
        old_path: None,
    };
    let opts = git_core::diff::DiffOptions::default();

    assert_eq!(
        handle
            .get_range_files(first.clone(), second.clone())
            .unwrap(),
        vec![a.clone()]
    );
    let hunks = handle
        .get_range_diff(first.clone(), second, "a.txt".into(), None, opts)
        .unwrap();
    assert!(hunks[0].lines.iter().any(|l| l.content == "two\n"));

    assert_eq!(
        handle
            .get_working_tree_compare_files(first.clone())
            .unwrap(),
        vec![a]
    );
    let hunks = handle
        .get_working_tree_compare_diff(first, "a.txt".into(), None, opts)
        .unwrap();
    assert!(hunks[0].lines.iter().any(|l| l.content == "three\n"));
}

#[test]
fn branch_compare_range_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "base");
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    // A name no `init.defaultBranch` would pick, so HEAD is never this branch.
    repo.branch("compare-worker-target", &base, false).unwrap();
    write_file(dir.path(), "a.txt", "two\n");
    commit_all(&repo, "main only");

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let range = handle
        .get_branch_compare_range("refs/heads/compare-worker-target".into())
        .unwrap();
    assert_eq!(range.from_id, base.id().to_string());
    assert_eq!(range.to_id, base.id().to_string());
    assert_eq!(
        handle
            .get_branch_compare_range("refs/heads/nope".into())
            .unwrap_err(),
        crate::wire::ErrorDto::from("No branch named \"nope\".")
    );
}

#[test]
fn history_commands_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base commit");
    let main_branch = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();
    let base = repo.head().unwrap().target().unwrap().to_string();
    git_core::branch::create_branch(&repo, "side", "HEAD").unwrap();
    git_core::branch::switch_branch(&repo, "side").unwrap();
    write_file(dir.path(), "side.txt", "side\n");
    commit_all(&repo, "side commit");
    let side = repo.head().unwrap().target().unwrap().to_string();
    git_core::branch::switch_branch(&repo, &main_branch).unwrap();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    assert_eq!(handle.get_head_info().unwrap().head_id, Some(base.clone()));

    let outcome = handle.cherry_pick(side.clone(), None, no_events()).unwrap();
    assert!(matches!(
        outcome,
        git_core::pick::PickOutcome::Committed { .. }
    ));

    handle
        .amend_commit(
            "side, amended".into(),
            false,
            None,
            Vec::new(),
            mpsc::channel().0,
        )
        .unwrap();
    let picked = handle.get_head_info().unwrap().head_id.unwrap();

    let reverted = handle.revert_commit(picked, None, no_events()).unwrap();
    assert!(matches!(
        reverted,
        git_core::pick::PickOutcome::Committed { .. }
    ));

    handle
        .reset_to_commit(base.clone(), git_core::reset::ResetMode::Hard)
        .unwrap();
    assert_eq!(handle.get_head_info().unwrap().head_id, Some(base.clone()));

    handle.checkout_commit(side, no_events()).unwrap();
    assert!(handle.get_head_info().unwrap().detached_at.is_some());

    assert!(handle
        .cherry_pick("not-a-sha".into(), None, no_events())
        .is_err());
    assert!(
        handle.get_head_info().is_ok(),
        "worker survives a failed command"
    );
}

/// main: c1 … c6, each changing a.txt.
fn six_commits() -> (TempDir, Repository, Vec<String>) {
    let (dir, repo) = init_repo();
    let mut ids = Vec::new();
    for i in 1..=6 {
        write_file(dir.path(), "a.txt", &format!("{i}\n"));
        commit_all(&repo, &format!("c{i}"));
        ids.push(repo.head().unwrap().target().unwrap().to_string());
    }
    (dir, repo, ids)
}

/// #1278: start with main's tip bad and c1 good, answer every commit to test (bad from c4 on),
/// then reset back to main.
#[test]
fn bisects_through_the_worker() {
    let (dir, _repo, ids) = six_commits();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    handle
        .bisect_start(ids[5].clone(), Some(ids[0].clone()), no_events())
        .unwrap();
    let bisect = handle.get_head_info().unwrap().bisect.unwrap();
    assert_eq!(bisect.bad.as_ref(), Some(&ids[5]));
    assert_eq!(bisect.good, [ids[0].clone()]);
    assert!(bisect.progress.is_some());

    let mut tested = 0;
    while handle
        .get_head_info()
        .unwrap()
        .bisect
        .unwrap()
        .first_bad
        .is_none()
    {
        let head = handle.get_head_info().unwrap().head_id.unwrap();
        let position = ids.iter().position(|id| *id == head).unwrap();
        let mark = if position >= 3 {
            git_core::bisect::BisectMark::Bad
        } else {
            git_core::bisect::BisectMark::Good
        };
        handle.bisect_mark(mark, head, no_events()).unwrap();
        tested += 1;
        assert!(tested < 6, "no first bad commit");
    }
    let bisect = handle.get_head_info().unwrap().bisect.unwrap();
    assert_eq!(bisect.first_bad.as_ref(), Some(&ids[3]));

    handle.bisect_reset(no_events()).unwrap();
    let info = handle.get_head_info().unwrap();
    assert_eq!(info.bisect, None);
    assert_eq!(info.detached_at, None);
    assert_eq!(info.head_id.as_ref(), Some(&ids[5]));
}

/// #1278: a refused mark answers with the backend's reason and changes nothing.
#[test]
fn a_refused_bisect_mark_says_why() {
    let (dir, _repo, ids) = six_commits();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    let error = handle
        .bisect_mark(
            git_core::bisect::BisectMark::Good,
            ids[0].clone(),
            no_events(),
        )
        .unwrap_err();

    assert_eq!(error.message, "No bisect is running.");
    assert_eq!(handle.get_head_info().unwrap().bisect, None);
}

/// #1278: bisect records no undo entry, so Undo after a start reaches the entry before it (a
/// stage) instead of moving HEAD back under the bisect.
#[test]
fn undo_after_a_bisect_start_leaves_the_bisect() {
    let (dir, _repo, ids) = six_commits();
    write_file(dir.path(), "b.txt", "b\n");
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle.stage_file("b.txt".into()).unwrap();

    handle
        .bisect_start(ids[5].clone(), Some(ids[0].clone()), no_events())
        .unwrap();
    let head = handle.get_head_info().unwrap().head_id;
    let _ = handle.undo();

    let info = handle.get_head_info().unwrap();
    assert_eq!(info.head_id, head);
    assert!(info.bisect.is_some());
}

#[test]
fn compare_commits_lists_each_side_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "base");
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    let sig = repo.signature().unwrap();
    let tree = base.tree().unwrap();
    let topic = repo
        .commit(None, &sig, &sig, "topic work", &tree, &[&base])
        .unwrap();
    write_file(dir.path(), "a.txt", "two\n");
    commit_all(&repo, "main work");
    let main = repo.head().unwrap().peel_to_commit().unwrap().id();

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let result = worker
        .handle()
        .get_compare_commits("HEAD".into(), topic.to_string(), true, 100)
        .unwrap();

    let ids = |side: &git_core::compare_commits::CompareSide| -> Vec<String> {
        side.commits.iter().map(|c| c.commit.id.clone()).collect()
    };
    assert_eq!(ids(&result.left), vec![main.to_string()]);
    assert_eq!(ids(&result.right), vec![topic.to_string()]);
    assert_eq!(result.right.commits[0].commit.summary, "topic work");
}
