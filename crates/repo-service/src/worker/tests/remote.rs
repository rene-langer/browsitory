use super::*;
use test_support::StalledServer;

#[test]
fn remote_and_current_upstream_round_trip_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    repo.remote("origin", "https://example.com/owner/repo.git")
        .unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("topic", &head, false).unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("branch.topic.remote", "origin").unwrap();
    config
        .set_str("branch.topic.merge", "refs/heads/topic")
        .unwrap();
    // Repo-local, so a developer's global `fetch.prune` cannot leak into `prune` below.
    config.set_bool("fetch.prune", false).unwrap();
    // Makes `push_branch` independent of whether the init default branch is main or master.
    config.set_str("push.default", "upstream").unwrap();
    drop(config);

    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .set_current_upstream("origin".into(), "main".into())
        .unwrap();

    assert_eq!(
        handle.list_remotes().unwrap(),
        vec![git_core::remote::RemoteInfo {
            name: "origin".into(),
            fetch_url: "https://example.com/owner/repo.git".into(),
            push_url: None,
            prune: false,
            single_branch: false,
            web: None,
        }]
    );
    assert_eq!(
        handle.get_current_upstream().unwrap(),
        Some(git_core::remote::UpstreamInfo {
            local_branch: repo.head().unwrap().shorthand().unwrap().into(),
            remote_name: "origin".into(),
            push_remote: "origin".into(),
            remote_branch: "main".into(),
            ahead: None,
            behind: None,
            push_branch: Some("main".into()),
            tracking_name: Some("origin/main".into()),
        })
    );

    let mut affected_branches: Vec<_> = handle
        .get_remote_upstreams("origin".into())
        .unwrap()
        .into_iter()
        .map(|upstream| upstream.local_branch)
        .collect();
    affected_branches.sort();
    let mut expected_branches = vec![
        repo.head().unwrap().shorthand().unwrap().to_string(),
        "topic".to_string(),
    ];
    expected_branches.sort();
    assert_eq!(affected_branches, expected_branches);

    handle.remove_remote("origin".into(), true).unwrap();
    assert!(handle.list_remotes().unwrap().is_empty());
    assert_eq!(handle.get_current_upstream().unwrap(), None);
    assert!(handle
        .get_remote_upstreams("origin".into())
        .unwrap()
        .is_empty());
}

#[test]
fn transfer_fetch_streams_ordered_owned_events() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = worker
        .handle()
        .fetch_remote("origin".into(), None, event_tx)
        .expect("start fetch");
    let events: Vec<_> = event_rx.iter().collect();

    assert!(matches!(
        events.first(),
        Some(TransferEvent::Started {
            operation_id: id,
            operation: TransferOperation::Fetch,
        }) if id == &operation_id
    ));
    assert!(events.iter().any(|event| matches!(
        event,
        TransferEvent::Progress(progress) if progress.operation_id == operation_id
    )));
    assert!(matches!(
        events.last(),
        Some(TransferEvent::Completed {
            operation_id: id,
            operation: TransferOperation::Fetch,
            error: None,
            hook_output: None,
        }) if id == &operation_id
    ));
}

#[test]
fn transfer_fetch_failure_streams_only_a_sanitized_terminal_error() {
    let (local_dir, _repo) = init_repo();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = worker
        .handle()
        .fetch_remote("missing-remote".into(), None, event_tx)
        .expect("start fetch");
    let events: Vec<_> = event_rx.iter().collect();

    assert!(matches!(
        events.last(),
        Some(TransferEvent::Completed {
            operation_id: id,
            operation: TransferOperation::Fetch,
            error: Some(TransferErrorKind::TransferFailed),
            hook_output: None,
        }) if id == &operation_id
    ));
}

#[test]
fn cancelling_a_transfer_by_operation_id_surfaces_a_cancelled_completion_event() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();
    let (reply_tx, reply_rx) = mpsc::channel();

    // The operation is marked cancelled *before* the worker dequeues it. A fetch from a
    // local bare remote finishes in microseconds, so cancelling after `fetch_remote` returned
    // would race the transfer and make this test flaky; pre-marking is well-defined precisely
    // because `cancel_transfer` writes to the shared registry rather than sending a command,
    // and the registry is what the `git2` progress callbacks poll. The ID comes from the
    // registry, as `fetch_remote` takes it, so the registry keeps this early cancel (#219).
    let operation = handle.cancelled.allocate("fetch");
    let operation_id = operation.as_str().to_string();
    handle.cancel_transfer(&operation_id);
    handle
        .tx
        .send(Command::FetchRemote {
            remote_name: "origin".into(),
            prune: None,
            history: None,
            operation_id: operation,
            events: event_tx,
            reply: reply_tx,
        })
        .expect("queue fetch");
    let _ = reply_rx.recv();
    let events: Vec<_> = event_rx.iter().collect();

    assert!(matches!(
        events.last(),
        Some(TransferEvent::Completed {
            operation_id: id,
            operation: TransferOperation::Fetch,
            error: Some(TransferErrorKind::Cancelled),
            hook_output: None,
        }) if id == &operation_id
    ));
    // The cancelled transfer never created the tracking ref it would have on success.
    assert!(Repository::open(local_dir.path())
        .expect("open local repo")
        .find_reference("refs/remotes/origin/main")
        .is_err());
    // Completion clears the registry entry, so a long-lived worker's cancel set cannot grow
    // without bound.
    assert_eq!(handle.cancelled.len(), 0);
}

#[test]
fn cancel_transfer_reaches_a_worker_that_is_not_reading_its_command_channel() {
    // The whole point of the cancel registry: while a transfer is blocked inside `git2`'s
    // network I/O the worker thread is not reading `rx`, so a `Command`-based cancel would
    // queue behind the very operation it is meant to interrupt. A dead worker is the
    // strongest form of "not reading commands" a test can create — every `tx.send` fails,
    // yet the cancel must still land.
    let (dir, _repo) = init_repo();
    let worker = Worker::spawn(dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    // Handed out, as for a transfer queued before the worker stopped reading commands.
    let operation = handle.cancelled.allocate("fetch");
    handle.crash_for_test();
    while handle.is_alive() {
        thread::sleep(Duration::from_millis(5));
    }

    handle.cancel_transfer(operation.as_str());

    assert!(handle.cancelled.is_cancelled(operation.as_str()));
}

/// A bare remote whose one commit has `files` files of distinct content, and an empty local
/// repository with it as `origin`.
fn bare_remote_with_files(files: usize) -> (TempDir, TempDir) {
    let remote_dir = TempDir::new().expect("create bare remote");
    let remote = Repository::init_bare(remote_dir.path()).expect("init bare remote");
    let mut tree = remote.treebuilder(None).expect("tree builder");
    for index in 0..files {
        let blob = remote
            .blob(format!("file {index}\n").as_bytes())
            .expect("blob");
        tree.insert(format!("f{index}.txt"), blob, 0o100644)
            .expect("tree entry");
    }
    let tree = remote
        .find_tree(tree.write().expect("write tree"))
        .expect("tree");
    let signature = git2::Signature::now("Test User", "test@example.com").expect("signature");
    remote
        .commit(
            Some("refs/heads/main"),
            &signature,
            &signature,
            "files",
            &tree,
            &[],
        )
        .expect("commit");
    remote.set_head("refs/heads/main").expect("HEAD");

    let (local_dir, local) = init_repo();
    local
        .remote("origin", remote_dir.path().to_str().expect("remote path"))
        .expect("add local remote");
    (remote_dir, local_dir)
}

/// The `Progress` events of `events` as `(phase, current, total)`.
fn progress_counts(
    events: &[TransferEvent],
) -> Vec<(git_core::remote::TransferPhase, usize, usize)> {
    events
        .iter()
        .filter_map(|event| match event {
            TransferEvent::Progress(progress) => {
                Some((progress.phase, progress.current, progress.total))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_fetch_of_many_objects_sends_a_bounded_number_of_progress_events_ending_with_the_total() {
    // libgit2 reports progress about once per object (#1496).
    let (_remote_dir, local_dir) = bare_remote_with_files(3_000);
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();

    worker
        .handle()
        .fetch_remote("origin".into(), None, event_tx)
        .expect("start fetch");
    let events: Vec<_> = event_rx.iter().collect();

    assert_eq!(completed(&events), (TransferOperation::Fetch, None));
    let progress = progress_counts(&events);
    // At most one every 100 ms within a phase: far fewer than the objects, however slow the
    // machine (a fetch taking 30 s would still send only about 300).
    assert!(
        progress.len() < 300,
        "{} progress events for 3,001 objects",
        progress.len()
    );
    let last_received = progress
        .iter()
        .rfind(|(phase, _, total)| {
            *phase == git_core::remote::TransferPhase::Receiving && *total > 0
        })
        .expect("a Receiving progress event with counts");
    assert_eq!(last_received.1, last_received.2, "{progress:?}");
}

#[test]
fn lists_remote_tracking_branches_after_a_fetch() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();
    handle
        .fetch_remote("origin".into(), None, event_tx)
        .expect("start fetch");
    let _events: Vec<_> = event_rx.iter().collect();

    let branches = handle
        .list_remote_branches("origin".into())
        .expect("list remote branches");

    assert_eq!(branches.len(), 1);
}

#[test]
fn non_fast_forward_branch_push_streams_a_safe_terminal_error_kind() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).expect("open local repo");
    write_file(local_dir.path(), "README.md", "unrelated local history\n");
    commit_all(&local, "unrelated local commit");
    drop(local);
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = worker
        .handle()
        .push_current_branch("origin".into(), false, event_tx)
        .expect("start branch push");
    let events: Vec<_> = event_rx.iter().collect();

    assert!(matches!(
        events.last(),
        Some(TransferEvent::Completed {
            operation_id: id,
            operation: TransferOperation::PushBranch,
            error: Some(TransferErrorKind::NonFastForward),
            hook_output: None,
        }) if id == &operation_id
    ));
}

#[test]
fn fetch_all_remotes_reports_each_unreachable_remote_and_completes() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let missing = TempDir::new().expect("missing dir");
    Repository::open(local_dir.path())
        .expect("open local")
        .remote(
            "broken",
            missing.path().join("nope").to_str().expect("path"),
        )
        .expect("add broken remote");
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = worker
        .handle()
        .fetch_all_remotes(None, event_tx)
        .expect("start fetch all");
    let events: Vec<_> = event_rx.iter().collect();

    assert!(operation_id.starts_with("fetch-all-"));
    assert!(matches!(
        events.first(),
        Some(TransferEvent::Started {
            operation: TransferOperation::FetchAll,
            ..
        })
    ));
    let failed: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            TransferEvent::RemoteFailed {
                operation_id: id,
                operation,
                remote_name,
                error,
            } => {
                assert_eq!(id, &operation_id);
                assert_eq!(*operation, TransferOperation::FetchAll);
                Some((remote_name.clone(), *error))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        failed,
        vec![("broken".to_string(), TransferErrorKind::TransferFailed)]
    );
    assert_eq!(completed(&events), (TransferOperation::FetchAll, None));
    let local = Repository::open(local_dir.path()).expect("reopen local");
    assert!(
        local
            .branches(Some(git2::BranchType::Remote))
            .expect("branches")
            .count()
            > 0
    );
}

#[test]
fn fetch_all_remotes_fails_when_every_remote_fails() {
    let (local_dir, repo) = init_repo();
    let missing = TempDir::new().expect("missing dir");
    repo.remote(
        "broken",
        missing.path().join("nope").to_str().expect("path"),
    )
    .expect("add broken remote");
    drop(repo);
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();

    worker
        .handle()
        .fetch_all_remotes(Some(true), event_tx)
        .expect("start fetch all");
    let events: Vec<_> = event_rx.iter().collect();

    assert_eq!(
        completed(&events),
        (
            TransferOperation::FetchAll,
            Some(TransferErrorKind::TransferFailed)
        )
    );
}

#[test]
fn fetch_all_remotes_without_remotes_completes() {
    let (local_dir, _repo) = init_repo();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();

    worker
        .handle()
        .fetch_all_remotes(None, event_tx)
        .expect("start fetch all");
    let events: Vec<_> = event_rx.iter().collect();

    assert_eq!(completed(&events), (TransferOperation::FetchAll, None));
}

#[test]
fn push_branch_publishes_with_upstream_and_delete_remote_branch_removes_it() {
    let (_source_dir, remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).expect("open local");
    write_file(local_dir.path(), "local.txt", "local\n");
    commit_all(&local, "local root");
    let head = local
        .head()
        .expect("head")
        .peel_to_commit()
        .expect("commit");
    local.branch("topic", &head, false).expect("create topic");
    drop(head);
    drop(local);
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let bare_has = |name: &str| {
        Repository::open_bare(remote_dir.path())
            .expect("open bare")
            .find_reference(&format!("refs/heads/{name}"))
            .is_ok()
    };
    assert!(bare_has("main") || bare_has("master"));

    let (event_tx, event_rx) = mpsc::channel();
    let push_id = handle
        .push_branch(
            "origin".into(),
            "topic".into(),
            "topic".into(),
            true,
            false,
            event_tx,
        )
        .expect("start push");
    let events: Vec<_> = event_rx.iter().collect();
    assert!(push_id.starts_with("push-"));
    assert_eq!(completed(&events), (TransferOperation::PushBranch, None));
    assert!(bare_has("topic"));
    let topic = handle
        .list_branches()
        .expect("list branches")
        .into_iter()
        .find(|branch| branch.name == "topic")
        .expect("topic listed");
    assert_eq!(topic.upstream.as_deref(), Some("origin/topic"));

    let (event_tx, event_rx) = mpsc::channel();
    let delete_id = handle
        .delete_remote_branch("origin".into(), "topic".into(), false, event_tx)
        .expect("start delete");
    let events: Vec<_> = event_rx.iter().collect();
    assert!(delete_id.starts_with("delete-remote-"));
    assert_eq!(
        completed(&events),
        (TransferOperation::DeleteRemoteBranch, None)
    );
    assert!(!bare_has("topic"));
    // Only that branch: the remote's default branch is untouched.
    assert!(bare_has("main") || bare_has("master"));
    assert!(handle.get_undo_state().expect("undo state").undo.is_none());
}

#[test]
fn create_tag_at_a_commit_and_delete_remote_tag_round_trip_through_the_worker() {
    let (_source_dir, remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).expect("open local");
    write_file(local_dir.path(), "older.txt", "older\n");
    commit_all(&local, "older");
    let older = local.head().expect("head").target().expect("target");
    write_file(local_dir.path(), "local.txt", "local\n");
    commit_all(&local, "newer");
    drop(local);
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();

    handle
        .create_tag("v0".into(), None, Some(older.to_string()))
        .expect("create tag at an older commit");
    let tags = handle.list_tags().expect("list tags");
    assert_eq!(
        tags[0].commit_id.as_deref(),
        Some(older.to_string().as_str())
    );
    assert_eq!(
        handle.get_undo_state().expect("undo state").undo.as_deref(),
        Some("Create tag v0")
    );

    let (event_tx, event_rx) = mpsc::channel();
    handle
        .push_tags("origin".into(), vec!["v0".into()], false, event_tx)
        .expect("start tag push");
    let _: Vec<_> = event_rx.iter().collect();
    let bare_has_tag = || {
        Repository::open_bare(remote_dir.path())
            .expect("open bare")
            .find_reference("refs/tags/v0")
            .is_ok()
    };
    assert!(bare_has_tag());

    let (event_tx, event_rx) = mpsc::channel();
    let delete_id = handle
        .delete_remote_tag("origin".into(), "v0".into(), false, event_tx)
        .expect("start delete");
    let events: Vec<_> = event_rx.iter().collect();
    assert!(delete_id.starts_with("delete-remote-"));
    assert_eq!(
        completed(&events),
        (TransferOperation::DeleteRemoteTag, None)
    );
    assert!(!bare_has_tag());
    // The local tag stays, and the remote delete records no undo step.
    assert_eq!(handle.list_tags().expect("list tags").len(), 1);
    assert_eq!(
        handle.get_undo_state().expect("undo state").undo.as_deref(),
        Some("Create tag v0")
    );
}

#[test]
fn push_and_force_push_refuse_up_front_when_push_default_needs_a_choice() {
    let (_source_dir, remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).expect("open local");
    write_file(local_dir.path(), "local.txt", "local\n");
    commit_all(&local, "local root");
    let mut config = local.config().expect("config");
    config
        .set_str("push.default", "simple")
        .expect("push.default");
    config
        .set_str("branch.feat.remote", "origin")
        .expect("remote");
    config
        .set_str("branch.feat.merge", "refs/heads/main")
        .expect("merge");
    drop(config);
    let head = local
        .head()
        .expect("head")
        .peel_to_commit()
        .expect("commit");
    local.branch("feat", &head, false).expect("create feat");
    local.set_head("refs/heads/feat").expect("checkout feat");
    drop(head);
    drop(local);
    let bare_main = || {
        Repository::open_bare(remote_dir.path())
            .expect("open bare")
            .find_reference("refs/heads/main")
            .ok()
            .and_then(|reference| reference.target())
    };
    let before = bare_main();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();

    let (event_tx, event_rx) = mpsc::channel();
    let pushed = handle.push_current_branch("origin".into(), false, event_tx);
    assert!(event_rx.iter().next().is_none());
    let (event_tx, event_rx) = mpsc::channel();
    let forced = handle.force_push_current_branch("origin".into(), false, Vec::new(), event_tx);
    assert!(event_rx.iter().next().is_none());

    for result in [pushed, forced] {
        let message = result.expect_err("must not start a transfer");
        assert!(message.message.contains("Push to…"), "{message}");
    }
    assert_eq!(bare_main(), before);
    let upstream = handle
        .get_current_upstream()
        .expect("upstream")
        .expect("set");
    assert_eq!(upstream.push_branch, None);
}

#[test]
fn tags_and_branch_push_round_trip_through_the_worker() {
    let (local_dir, repo) = init_repo();
    write_file(local_dir.path(), "README.md", "initial commit\n");
    commit_all(&repo, "initial commit");

    let remote_dir = TempDir::new().expect("create bare remote directory");
    Repository::init_bare(remote_dir.path()).expect("init bare remote");
    repo.remote("origin", remote_dir.path().to_str().expect("remote path"))
        .expect("add origin");
    drop(repo);

    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();

    handle
        .create_tag("v1.0.0".into(), Some("first release".into()), None)
        .expect("create tag");
    let tags = handle.list_tags().expect("list tags");
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name, "v1.0.0");
    assert_eq!(
        tags[0].target_id,
        handle
            .get_commit_graph(1, git_core::graph::GraphSelection::default(), None)
            .unwrap()
            .commits[0]
            .id
    );
    assert_eq!(
        tags[0].commit_id.as_deref(),
        Some(
            handle
                .get_commit_graph(1, git_core::graph::GraphSelection::default(), None)
                .unwrap()
                .commits[0]
                .id
                .as_str()
        )
    );
    assert!(tags[0].annotated);
    assert_eq!(tags[0].message.as_deref(), Some("first release\n"));
    assert_eq!(tags[0].tagger_name.as_deref(), Some("Test User"));
    assert!(tags[0].timestamp.is_some());

    let (event_tx, event_rx) = mpsc::channel();
    let operation_id = handle
        .push_current_branch("origin".into(), false, event_tx)
        .expect("start branch push");
    let events: Vec<_> = event_rx.iter().collect();

    assert!(matches!(
        events.first(),
        Some(TransferEvent::Started {
            operation_id: id,
            operation: TransferOperation::PushBranch,
        }) if id == &operation_id
    ));
    assert!(events.iter().all(|event| match event {
        TransferEvent::Started {
            operation_id: id, ..
        }
        | TransferEvent::RemoteFailed {
            operation_id: id, ..
        }
        | TransferEvent::Completed {
            operation_id: id, ..
        } => id == &operation_id,
        TransferEvent::Progress(progress) => progress.operation_id == operation_id,
    }));
    assert!(matches!(
        events.last(),
        Some(TransferEvent::Completed { error: None, .. })
    ));
    assert!(Repository::open_bare(remote_dir.path())
        .expect("open bare remote")
        .head()
        .is_ok());
}

#[test]
fn pull_fetch_failure_returns_only_a_sanitized_error() {
    let (local_dir, repo) = init_repo();
    write_file(local_dir.path(), "README.md", "initial commit\n");
    commit_all(&repo, "initial commit");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let secret_path = local_dir.path().join("alice-secret").join("missing.git");
    repo.remote("origin", secret_path.to_str().unwrap())
        .unwrap();
    let mut config = repo.config().unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "origin")
        .unwrap();
    config
        .set_str(&format!("branch.{branch}.merge"), "refs/heads/main")
        .unwrap();
    drop(config);
    drop(repo);

    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, _event_rx) = mpsc::channel();

    let error = worker
        .handle()
        .pull_current_upstream(event_tx)
        .expect_err("pull should fail while fetching");

    assert_eq!(error, crate::wire::ErrorDto::pull_failed());
    assert!(!error.message.contains("alice-secret"));
}

/// #1152: only an untracked file the pull would write stops it, named in the message. The
/// repository is its own `origin`; the upstream is its `incoming` branch, which adds the file.
#[test]
fn pull_with_an_untracked_file_in_its_way_reports_dirty_worktree() {
    let (local_dir, repo) = init_repo();
    write_file(local_dir.path(), "README.md", "initial commit\n");
    commit_all(&repo, "initial commit");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let mut builder = repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
        let blob = repo.blob(b"incoming\n").unwrap();
        builder.insert("untracked.txt", blob, 0o100_644).unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        let signature = repo.signature().unwrap();
        repo.commit(
            Some("refs/heads/incoming"),
            &signature,
            &signature,
            "incoming",
            &tree,
            &[&head],
        )
        .unwrap();
    }
    repo.remote("origin", local_dir.path().to_str().unwrap())
        .unwrap();
    let mut config = repo.config().unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "origin")
        .unwrap();
    config
        .set_str(&format!("branch.{branch}.merge"), "refs/heads/incoming")
        .unwrap();
    drop(config);
    drop(repo);
    write_file(local_dir.path(), "untracked.txt", "x");

    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, _event_rx) = mpsc::channel();

    let error = worker
        .handle()
        .pull_current_upstream(event_tx)
        .expect_err("pull should refuse to overwrite the untracked file");

    assert_eq!(
        error.message,
        "the pull would overwrite your local changes to untracked.txt"
    );
    assert_eq!(error.kind, crate::wire::ErrorKind::DirtyWorktree);
    assert_eq!(
        std::fs::read_to_string(local_dir.path().join("untracked.txt")).unwrap(),
        "x"
    );
}

/// #1440: with `merge.verifySignatures` a pull that would fast-forward to an unsigned commit
/// says why, in git's words, not "pull failed".
#[test]
fn a_pull_refused_by_merge_verify_signatures_says_why() {
    let (local_dir, repo) = init_repo();
    write_file(local_dir.path(), "README.md", "initial commit\n");
    commit_all(&repo, "initial commit");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let incoming = {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let signature = repo.signature().unwrap();
        repo.commit(
            Some("refs/heads/incoming"),
            &signature,
            &signature,
            "incoming",
            &head.tree().unwrap(),
            &[&head],
        )
        .unwrap()
    };
    repo.remote("origin", local_dir.path().to_str().unwrap())
        .unwrap();
    let mut config = repo.config().unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "origin")
        .unwrap();
    config
        .set_str(&format!("branch.{branch}.merge"), "refs/heads/incoming")
        .unwrap();
    config.set_bool("merge.verifySignatures", true).unwrap();
    drop(config);
    let short = repo
        .find_object(incoming, None)
        .unwrap()
        .short_id()
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    drop(repo);

    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, _event_rx) = mpsc::channel();

    let error = worker
        .handle()
        .pull_current_upstream(event_tx)
        .expect_err("the pull should refuse the unsigned commit");

    assert_eq!(
        error.message,
        format!("Commit {short} does not have a GPG signature.")
    );
}

/// Points the current branch at the fetched `origin/<branch>` (a reflog entry), as a pull would.
fn integrate_remote_tip(local: &Repository) {
    // The branch may be unborn yet.
    let name = local
        .find_reference("HEAD")
        .expect("HEAD")
        .symbolic_target_bytes()
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .expect("HEAD names a branch");
    let branch = name.trim_start_matches("refs/heads/").to_string();
    let tip = local
        .find_reference(&format!("refs/remotes/origin/{branch}"))
        .expect("tracking ref")
        .target()
        .expect("tip");
    local
        .reference(&name, tip, true, "pull: fast-forward")
        .expect("move branch");
    local
        .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .expect("checkout");
}

/// The leases a force push confirmation shows for `origin` (#1493).
fn shown_leases(handle: &crate::worker::WorkerHandle) -> Vec<git_core::force_push::ShownLease> {
    handle
        .force_push_preview("origin".into())
        .expect("preview")
        .targets
        .into_iter()
        .map(|target| git_core::force_push::ShownLease {
            destination: target.destination,
            tip: target.tip,
        })
        .collect()
}

/// #1493: a remote commit the local branch never had (fetched, not integrated) refuses the force
/// push before a transfer starts, naming it, as `git push --force-if-includes` does; so does a
/// fetch that moved the remote-tracking branch after the confirmation was shown.
#[test]
fn force_push_refuses_up_front_what_the_confirmation_did_not_show_or_was_never_integrated() {
    let (source_dir, remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).expect("open local repo");
    let fetch = |local: &Repository| {
        local
            .find_remote("origin")
            .expect("origin")
            .fetch(&["refs/heads/*:refs/remotes/origin/*"], None, None)
            .expect("fetch");
    };
    fetch(&local);
    integrate_remote_tip(&local);
    write_file(local_dir.path(), "local.txt", "mine\n");
    commit_all(&local, "mine");
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let shown = shown_leases(&handle);
    // A colleague pushes; a background fetch brings it in while the confirmation is open.
    let source = Repository::open(source_dir.path()).expect("open source");
    write_file(source_dir.path(), "theirs.txt", "theirs\n");
    commit_all(&source, "their work");
    let branch = source.head().unwrap().name().unwrap().to_string();
    source
        .find_remote("origin")
        .unwrap()
        .push(&[format!("{branch}:{branch}")], None)
        .expect("colleague pushes");
    fetch(&local);
    let bare_tip = || {
        Repository::open_bare(remote_dir.path())
            .unwrap()
            .find_reference(&branch)
            .unwrap()
            .target()
    };
    let before = bare_tip();

    let (event_tx, event_rx) = mpsc::channel();
    let moved = handle.force_push_current_branch("origin".into(), false, shown, event_tx);
    assert!(event_rx.iter().next().is_none(), "no transfer started");
    let moved = moved.expect_err("the lease moved since it was shown");
    assert!(
        moved
            .message
            .contains("changed since the force push was shown"),
        "{moved}"
    );

    let (event_tx, event_rx) = mpsc::channel();
    let shown = shown_leases(&handle);
    let foreign = handle.force_push_current_branch("origin".into(), false, shown, event_tx);
    assert!(event_rx.iter().next().is_none(), "no transfer started");
    let foreign = foreign.expect_err("their commit was never on the local branch");
    assert!(
        foreign
            .message
            .contains("has commits you never had locally (1 by Test User)"),
        "{foreign}"
    );
    assert_eq!(bare_tip(), before, "the remote is untouched");
}

#[test]
fn force_push_streams_a_completed_force_push_event() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).expect("open local repo");
    // Record the remote tip as the lease's expected value.
    local
        .find_remote("origin")
        .expect("origin")
        .fetch(&["refs/heads/*:refs/remotes/origin/*"], None, None)
        .expect("fetch remote tip");
    // The local branch had the remote's commit (git's --force-if-includes, #1493).
    integrate_remote_tip(&local);
    write_file(local_dir.path(), "README.md", "rewritten local history\n");
    commit_all(&local, "local commit");
    drop(local);
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();
    let leases = shown_leases(&worker.handle());

    let operation_id = worker
        .handle()
        .force_push_current_branch("origin".into(), false, leases, event_tx)
        .expect("start force push");
    let events: Vec<_> = event_rx.iter().collect();

    assert!(operation_id.starts_with("force-push-"));
    assert!(matches!(
        events.last(),
        Some(TransferEvent::Completed {
            operation_id: id,
            operation: TransferOperation::ForcePushBranch,
            error: None,
            hook_output: None,
        }) if id == &operation_id
    ));
}

#[test]
fn a_background_fetch_fetches_every_remote_quietly_and_records_no_undo_entry() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let undo_before = handle.get_undo_state().expect("undo state");
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = handle
        .background_fetch(None, 5, event_tx)
        .expect("start background fetch")
        .expect("an idle worker starts the background fetch");
    let events: Vec<_> = event_rx.iter().collect();

    assert!(operation_id.starts_with("background-fetch-"));
    assert!(matches!(
        events.first(),
        Some(TransferEvent::Started {
            operation: TransferOperation::BackgroundFetch,
            ..
        })
    ));
    assert_eq!(
        completed(&events),
        (TransferOperation::BackgroundFetch, None)
    );
    let local = Repository::open(local_dir.path()).expect("reopen local");
    assert!(
        local
            .branches(Some(git2::BranchType::Remote))
            .expect("branches")
            .count()
            > 0
    );
    assert_eq!(handle.get_undo_state().expect("undo state"), undo_before);
    // Done: the registry forgets it, so the next background fetch may start.
    assert_eq!(handle.cancelled.len(), 0);
}

#[test]
fn a_background_fetch_reports_a_failing_remote_as_background_fetch() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let missing = TempDir::new().expect("missing dir");
    Repository::open(local_dir.path())
        .expect("open local")
        .remote(
            "broken",
            missing.path().join("nope").to_str().expect("path"),
        )
        .expect("add broken remote");
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, event_rx) = mpsc::channel();

    worker
        .handle()
        .background_fetch(None, 5, event_tx)
        .expect("start background fetch")
        .expect("started");
    let events: Vec<_> = event_rx.iter().collect();

    assert!(events.iter().any(|event| matches!(
        event,
        TransferEvent::RemoteFailed {
            operation: TransferOperation::BackgroundFetch,
            remote_name,
            ..
        } if remote_name == "broken"
    )));
    assert_eq!(
        completed(&events),
        (TransferOperation::BackgroundFetch, None)
    );
}

#[test]
fn a_background_fetch_is_skipped_while_another_operation_is_queued_or_running() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    // A manual fetch (or a commit, a push, another background fetch…) holds an operation ID
    // from the moment it is queued until it finished.
    let manual = handle.cancelled.allocate("fetch");
    let (event_tx, event_rx) = mpsc::channel();

    assert_eq!(handle.background_fetch(None, 5, event_tx.clone()), Ok(None));
    drop(event_tx);
    assert!(
        event_rx.iter().next().is_none(),
        "a skipped fetch sends no event"
    );
    drop(manual);
    let (event_tx, _event_rx) = mpsc::channel();
    assert!(handle
        .background_fetch(None, 5, event_tx)
        .expect("start")
        .is_some());
}

/// A server that accepts connections and never answers: a host a fetch can't get anything from,
/// without the network (#462). Dropping it closes what it accepted, so a fetch still waiting on
/// it ends.
pub(super) struct SilentServer {
    url: String,
    pub(super) accepted: mpsc::Receiver<()>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl SilentServer {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let url = format!(
            "http://127.0.0.1:{}/repo.git",
            listener.local_addr().expect("address").port()
        );
        let (accepted_tx, accepted) = mpsc::channel();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let mut held = Vec::new();
            while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        held.push(stream);
                        let _ = accepted_tx.send(());
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            url,
            accepted,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for SilentServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(super) fn background_options(
    connect_limit: Duration,
) -> super::super::background_fetch::BackgroundFetchOptions {
    super::super::background_fetch::BackgroundFetchOptions {
        prune: None,
        interval: Duration::from_secs(5 * 60),
        connect_limit,
    }
}

fn remote_failures(events: &[TransferEvent]) -> Vec<(String, TransferErrorKind)> {
    events
        .iter()
        .filter_map(|event| match event {
            TransferEvent::RemoteFailed {
                remote_name, error, ..
            } => Some((remote_name.clone(), *error)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_cancel_stops_waiting_for_a_background_fetch_that_is_still_connecting() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let server = SilentServer::start();
    Repository::open(local_dir.path())
        .expect("open local")
        .remote("silent", &server.url)
        .expect("add silent remote");
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = handle
        .background_fetch_with(background_options(Duration::from_secs(600)), event_tx)
        .expect("start background fetch")
        .expect("an idle worker starts the background fetch");
    server
        .accepted
        .recv_timeout(Duration::from_secs(30))
        .expect("the background fetch connects to the silent server");
    // Well within the connect limit, the worker keeps waiting for it.
    thread::sleep(Duration::from_millis(300));
    let early: Vec<_> = event_rx.try_iter().collect();
    assert!(
        !early
            .iter()
            .any(|event| matches!(event, TransferEvent::Completed { .. })),
        "{early:?}"
    );
    assert!(
        early.iter().any(|event| matches!(
            event,
            TransferEvent::Progress(progress) if progress.operation_id == operation_id
        )),
        "the other remote's progress is passed on: {early:?}"
    );
    // The user starts an action: the app cancels the background fetch, then sends the action.
    let started = std::time::Instant::now();
    handle.cancel_transfer(&operation_id);
    handle.get_status().expect("status");

    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the action waited {:?} for a fetch that was still connecting",
        started.elapsed()
    );
    let events: Vec<_> = event_rx.iter().collect();
    assert_eq!(
        completed(&events),
        (
            TransferOperation::BackgroundFetch,
            Some(TransferErrorKind::Cancelled)
        )
    );
    assert_eq!(handle.cancelled.len(), 0);
    let local = Repository::open(local_dir.path()).expect("reopen local");
    assert!(local
        .references_glob("refs/remotes/silent/*")
        .expect("references")
        .next()
        .is_none());
}

#[test]
fn a_remote_that_never_answers_is_given_up_after_the_connect_limit_and_skipped_next_time() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let server = SilentServer::start();
    Repository::open(local_dir.path())
        .expect("open local")
        .remote("silent", &server.url)
        .expect("add silent remote");
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let options = background_options(Duration::from_millis(300));

    let (event_tx, event_rx) = mpsc::channel();
    handle
        .background_fetch_with(options, event_tx)
        .expect("start")
        .expect("started");
    let events: Vec<_> = event_rx.iter().collect();

    // The other remote is fetched; the silent one fails quietly, and the tick counts as a fetch.
    assert_eq!(
        remote_failures(&events),
        [("silent".to_string(), TransferErrorKind::TransferFailed)]
    );
    assert_eq!(
        completed(&events),
        (TransferOperation::BackgroundFetch, None)
    );
    server
        .accepted
        .recv_timeout(Duration::from_secs(5))
        .expect("the first tick tried the silent remote");

    // The next tick skips it (backing off, and its first connect is still waiting) instead of
    // waiting for it again.
    let (event_tx, event_rx) = mpsc::channel();
    let started = std::time::Instant::now();
    handle
        .background_fetch_with(options, event_tx)
        .expect("start")
        .expect("started");
    let events: Vec<_> = event_rx.iter().collect();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        remote_failures(&events),
        [("silent".to_string(), TransferErrorKind::TransferFailed)]
    );
    assert!(server.accepted.try_recv().is_err(), "no second connect");
}

/// A `CredentialStore` fake whose tokens the test can still read after the worker took it.
#[derive(Clone, Default)]
pub(super) struct SharedCredentialStore(pub(super) Arc<Mutex<HashMap<CredentialKey, String>>>);

impl CredentialStore for SharedCredentialStore {
    fn get(&self, key: &CredentialKey) -> Result<Option<String>, CredentialStoreError> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }

    fn set(&self, key: &CredentialKey, token: &str) -> Result<(), CredentialStoreError> {
        self.0.lock().unwrap().insert(key.clone(), token.to_owned());
        Ok(())
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), CredentialStoreError> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

/// Each remote-management command replies, and an HTTPS token is saved for the remote it
/// names (#527: the mutation run found these replies untested).
#[test]
fn remote_management_round_trips_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "base");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let store = SharedCredentialStore::default();
    let worker = Worker::spawn_with(
        dir.path().to_path_buf(),
        store.clone(),
        super::forge::FakeForgeApi::queue(vec![]),
    )
    .unwrap();
    let handle = worker.handle();
    let first = "https://first.example.com/repo.git";
    let second = "https://second.example.com/repo.git";

    handle
        .add_remote("origin".into(), first.into(), None)
        .unwrap();
    handle
        .add_remote("other".into(), second.into(), None)
        .unwrap();
    handle
        .rename_remote("other".into(), "second".into())
        .unwrap();
    let remotes = handle.list_remotes().unwrap();
    let names: Vec<_> = remotes.iter().map(|remote| remote.name.as_str()).collect();
    assert_eq!(names, ["origin", "second"]);
    handle
        .update_remote_urls("second".into(), second.into(), Some(first.into()))
        .unwrap();
    let pushes: Vec<_> = handle
        .list_remotes()
        .unwrap()
        .into_iter()
        .map(|remote| remote.push_url)
        .collect();
    assert_eq!(pushes, [None, Some(first.to_string())]);
    assert_eq!(handle.get_remote_auth_mode("second".into()).unwrap(), None);

    handle
        .save_https_credential("second".into(), "rene".into(), "token".into())
        .unwrap();
    let key = CredentialKey::for_https(second, "rene").unwrap();
    assert_eq!(
        store.0.lock().unwrap().keys().cloned().collect::<Vec<_>>(),
        [key]
    );
    let https = git_core::remote::RemoteAuthMode::HttpsToken {
        username: "rene".into(),
    };
    handle
        .set_remote_auth_mode("second".into(), https.clone())
        .unwrap();
    assert_eq!(
        handle.get_remote_auth_mode("second".into()).unwrap(),
        Some(https)
    );
    handle.forget_https_credential("second".into()).unwrap();
    assert!(store.0.lock().unwrap().is_empty());

    {
        let mut config = repo.config().unwrap();
        config
            .set_str(&format!("branch.{branch}.remote"), "origin")
            .unwrap();
        config
            .set_str(
                &format!("branch.{branch}.merge"),
                &format!("refs/heads/{branch}"),
            )
            .unwrap();
    }
    assert!(handle.get_current_upstream().unwrap().is_some());
    handle.clear_current_upstream().unwrap();
    assert_eq!(handle.get_current_upstream().unwrap(), None);
}

/// A remote whose URL holds a user name (#1081) is listed, and its HTTPS token is saved and
/// forgotten under the URL without it.
#[test]
fn a_remote_with_user_info_is_listed_and_its_token_saved_and_forgotten() {
    let (dir, repo) = init_repo();
    repo.remote("origin", "https://alice@git.example.test/ws/r.git")
        .unwrap();
    repo.remote("other", "https://example.test/other.git")
        .unwrap();
    let store = SharedCredentialStore::default();
    let worker = Worker::spawn_with(
        dir.path().to_path_buf(),
        store.clone(),
        super::forge::FakeForgeApi::queue(vec![]),
    )
    .unwrap();
    let handle = worker.handle();

    let urls: Vec<_> = handle
        .list_remotes()
        .unwrap()
        .into_iter()
        .map(|remote| (remote.name, remote.fetch_url))
        .collect();
    assert_eq!(
        urls,
        [
            (
                "origin".to_string(),
                "https://***@git.example.test/ws/r.git".to_string()
            ),
            (
                "other".to_string(),
                "https://example.test/other.git".to_string()
            ),
        ]
    );

    handle
        .set_remote_auth_mode(
            "origin".into(),
            git_core::remote::RemoteAuthMode::HttpsToken {
                username: "rene".into(),
            },
        )
        .unwrap();
    handle
        .save_https_credential("origin".into(), "rene".into(), "token".into())
        .unwrap();
    let key = CredentialKey::for_https("https://git.example.test/ws/r.git", "rene").unwrap();
    assert_eq!(
        store.0.lock().unwrap().keys().cloned().collect::<Vec<_>>(),
        [key]
    );
    handle.forget_https_credential("origin".into()).unwrap();
    assert!(store.0.lock().unwrap().is_empty());
}

/// #1031: the worker says whether the credential Forget would delete is saved: the HTTPS
/// profile's username, under the fetch URL without its user information.
#[test]
fn the_worker_says_whether_the_credential_forget_would_delete_is_saved() {
    let (dir, repo) = init_repo();
    // Hosts no other test uses: the process-wide credential session is shared between tests.
    repo.remote("origin", "https://alice@has-credential.example.test/r.git")
        .unwrap();
    repo.remote("ssh", "https://has-credential-ssh.example.test/r.git")
        .unwrap();
    let store = SharedCredentialStore::default();
    let worker = Worker::spawn_with(
        dir.path().to_path_buf(),
        store.clone(),
        super::forge::FakeForgeApi::queue(vec![]),
    )
    .unwrap();
    let handle = worker.handle();

    // No authentication profile: Forget deletes nothing, so nothing is saved for it.
    assert_eq!(
        handle.has_https_credential("origin".into()).unwrap(),
        Some(false)
    );

    handle
        .set_remote_auth_mode(
            "origin".into(),
            git_core::remote::RemoteAuthMode::HttpsToken {
                username: "rene".into(),
            },
        )
        .unwrap();
    handle
        .save_https_credential("origin".into(), "rene".into(), "token".into())
        .unwrap();
    assert_eq!(
        handle.has_https_credential("origin".into()).unwrap(),
        Some(true)
    );

    // A token saved for an SSH-agent remote is not Forget's to delete.
    store.0.lock().unwrap().insert(
        CredentialKey::for_https("https://has-credential-ssh.example.test/r.git", "rene").unwrap(),
        "token".into(),
    );
    handle
        .set_remote_auth_mode("ssh".into(), git_core::remote::RemoteAuthMode::SshAgent)
        .unwrap();
    assert_eq!(
        handle.has_https_credential("ssh".into()).unwrap(),
        Some(false)
    );

    handle.forget_https_credential("origin".into()).unwrap();
    assert_eq!(
        handle.has_https_credential("origin".into()).unwrap(),
        Some(false)
    );
    // The token is never part of the answer, and the store keeps what it had.
    assert_eq!(store.0.lock().unwrap().len(), 1);
}

/// Receives events until the operation's `Completed`, without waiting for the channel to close.
fn until_completed(event_rx: &mpsc::Receiver<TransferEvent>) {
    loop {
        let event = event_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("the operation completes");
        if matches!(event, TransferEvent::Completed { .. }) {
            return;
        }
    }
}

#[test]
fn a_background_fetch_starts_as_soon_as_the_previous_transfer_reported_completed() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let options = background_options(Duration::from_secs(30));

    // The app starts the next tick as soon as it sees `Completed` (a tick overdue while the
    // user's own fetch ran, #567): the finished operation must not still count as running.
    let (event_tx, event_rx) = mpsc::channel();
    handle
        .fetch_all_remotes(None, event_tx)
        .expect("start fetch all");
    until_completed(&event_rx);
    for _ in 0..3 {
        let (event_tx, event_rx) = mpsc::channel();
        handle
            .background_fetch_with(options, event_tx)
            .expect("start")
            .expect("the previous transfer completed, so the tick starts");
        until_completed(&event_rx);
    }
}

/// #547: a transfer the user started that is still connecting (a server that accepts and never
/// answers) holds the worker only until Cancel: waits for the connect, checks the worker keeps
/// waiting meanwhile, cancels `operation_id`, and checks that a status read answers at once.
/// Returns every event of the operation.
fn cancel_while_connecting(
    handle: &super::super::WorkerHandle,
    server: &SilentServer,
    operation_id: &str,
    event_rx: &mpsc::Receiver<TransferEvent>,
) -> Vec<TransferEvent> {
    server
        .accepted
        .recv_timeout(Duration::from_secs(30))
        .expect("the transfer connects to the silent server");
    thread::sleep(Duration::from_millis(300));
    let mut events: Vec<_> = event_rx.try_iter().collect();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, TransferEvent::Completed { .. })),
        "{events:?}"
    );

    let started = std::time::Instant::now();
    handle.cancel_transfer(operation_id);
    handle.get_status().expect("status");

    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the worker waited {:?} for a transfer that was still connecting",
        started.elapsed()
    );
    events.extend(event_rx.iter());
    assert_eq!(handle.cancelled.len(), 0);
    events
}

/// A local repository with one commit on its current branch, `origin` (fetched) as its upstream
/// and a `silent` remote that accepts and never answers. Returns the branch name too.
pub(super) fn repo_with_a_silent_remote() -> (TempDir, TempDir, TempDir, SilentServer, String) {
    let server = SilentServer::start();
    let (source_dir, remote_dir, local_dir, branch) =
        repo_with_an_upstream_and("silent", &server.url);
    (source_dir, remote_dir, local_dir, server, branch)
}

/// A local repository with one commit on its current branch, `origin` (fetched) as its upstream,
/// and a remote `name` at `url`. Returns the branch name too.
fn repo_with_an_upstream_and(name: &str, url: &str) -> (TempDir, TempDir, TempDir, String) {
    let (source_dir, remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).expect("open local");
    local
        .find_remote("origin")
        .expect("origin")
        .fetch(&[] as &[&str], None, None)
        .expect("fetch origin");
    let fetched = local
        .references_glob("refs/remotes/origin/*")
        .expect("references")
        .flatten()
        .find_map(|reference| reference.target())
        .expect("a fetched branch");
    let commit = local.find_commit(fetched).expect("commit");
    let head = local.find_reference("HEAD").expect("HEAD");
    let branch = String::from_utf8_lossy(head.symbolic_target_bytes().expect("unborn branch"))
        .trim_start_matches("refs/heads/")
        .to_string();
    drop(head);
    local.branch(&branch, &commit, true).expect("branch");
    local
        .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .expect("checkout");
    {
        let mut config = local.config().expect("config");
        config
            .set_str(&format!("branch.{branch}.remote"), "origin")
            .expect("upstream remote");
        config
            .set_str(
                &format!("branch.{branch}.merge"),
                &format!("refs/heads/{branch}"),
            )
            .expect("upstream branch");
    }
    local.remote(name, url).expect("add remote");
    (source_dir, remote_dir, local_dir, branch)
}

fn silent_refs(local_dir: &TempDir) -> usize {
    Repository::open(local_dir.path())
        .expect("reopen local")
        .references_glob("refs/remotes/silent/*")
        .expect("references")
        .count()
}

#[test]
fn a_cancel_stops_a_fetch_that_is_still_connecting() {
    let (_source_dir, _remote_dir, local_dir, server, _branch) = repo_with_a_silent_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = handle
        .fetch_remote("silent".into(), None, event_tx)
        .expect("start fetch");
    let events = cancel_while_connecting(&handle, &server, &operation_id, &event_rx);

    assert_eq!(
        completed(&events),
        (TransferOperation::Fetch, Some(TransferErrorKind::Cancelled))
    );
    assert_eq!(silent_refs(&local_dir), 0);
}

#[test]
fn a_cancel_stops_a_fetch_all_whose_remote_is_still_connecting() {
    let (_source_dir, _remote_dir, local_dir, server, _branch) = repo_with_a_silent_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = handle
        .fetch_all_remotes(None, event_tx)
        .expect("start fetch all");
    let events = cancel_while_connecting(&handle, &server, &operation_id, &event_rx);

    assert_eq!(
        completed(&events),
        (
            TransferOperation::FetchAll,
            Some(TransferErrorKind::Cancelled)
        )
    );
    assert!(remote_failures(&events).is_empty(), "{events:?}");
    assert_eq!(silent_refs(&local_dir), 0);
}

#[test]
fn a_cancel_stops_a_pull_whose_fetch_is_still_connecting() {
    let (_source_dir, _remote_dir, local_dir, server, branch) = repo_with_a_silent_remote();
    Repository::open(local_dir.path())
        .expect("open local")
        .config()
        .expect("config")
        .set_str(&format!("branch.{branch}.remote"), "silent")
        .expect("upstream on the silent remote");
    let head_before = Repository::open(local_dir.path())
        .expect("open local")
        .head()
        .expect("head")
        .target();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();

    let pulling = {
        let handle = handle.clone();
        thread::spawn(move || handle.pull_current_upstream(event_tx))
    };
    let operation_id = match event_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the pull starts")
    {
        TransferEvent::Started { operation_id, .. } => operation_id,
        other => panic!("expected Started first, got {other:?}"),
    };
    let events = cancel_while_connecting(&handle, &server, &operation_id, &event_rx);

    assert_eq!(
        completed(&events),
        (TransferOperation::Pull, Some(TransferErrorKind::Cancelled))
    );
    let error = pulling
        .join()
        .expect("pull thread")
        .expect_err("a cancelled pull fails");
    assert_eq!(error.kind, crate::wire::ErrorKind::Cancelled);
    assert_eq!(silent_refs(&local_dir), 0);
    let local = Repository::open(local_dir.path()).expect("reopen local");
    assert_eq!(local.head().expect("head").target(), head_before);
}

#[test]
fn a_cancel_stops_a_push_that_is_still_connecting() {
    let (_source_dir, _remote_dir, local_dir, server, branch) = repo_with_a_silent_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = handle
        .push_branch(
            "silent".into(),
            branch.clone(),
            branch.clone(),
            true,
            false,
            event_tx,
        )
        .expect("start push");
    let events = cancel_while_connecting(&handle, &server, &operation_id, &event_rx);

    assert_eq!(
        completed(&events),
        (
            TransferOperation::PushBranch,
            Some(TransferErrorKind::Cancelled)
        )
    );
    assert_eq!(silent_refs(&local_dir), 0);
    // The push would have made `silent` the upstream (`set_upstream`); it wrote nothing.
    let config = Repository::open(local_dir.path())
        .expect("reopen local")
        .config()
        .expect("config")
        .snapshot()
        .expect("snapshot");
    assert_eq!(
        config
            .get_str(&format!("branch.{branch}.remote"))
            .expect("upstream remote"),
        "origin"
    );
}

/// #1064: a transfer that connected and then stalled (its server went silent) holds the worker
/// only until Cancel: waits until it stalled, checks the worker keeps waiting meanwhile, cancels
/// `operation_id`, and checks that a write sent then (staging `new.txt`, which waits for any
/// transfer) answers within a few seconds. Returns every event of the operation.
fn cancel_while_stalled(
    handle: &super::super::WorkerHandle,
    server: &StalledServer,
    operation_id: &str,
    event_rx: &mpsc::Receiver<TransferEvent>,
) -> Vec<TransferEvent> {
    server
        .stalled
        .recv_timeout(Duration::from_secs(30))
        .expect("the transfer connects and then waits for the server");
    thread::sleep(Duration::from_millis(300));
    let mut events: Vec<_> = event_rx.try_iter().collect();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, TransferEvent::Completed { .. })),
        "{events:?}"
    );

    let started = std::time::Instant::now();
    handle.cancel_transfer(operation_id);
    let (staged_tx, staged) = mpsc::channel();
    {
        let handle = handle.clone();
        thread::spawn(move || {
            let _ = staged_tx.send(handle.stage_file("new.txt".into()));
        });
    }
    staged
        .recv_timeout(Duration::from_secs(15))
        .unwrap_or_else(|_| {
            panic!(
                "the worker still waited {:?} after Cancel for a transfer that stalled",
                started.elapsed()
            )
        })
        .expect("stage");
    loop {
        let event = event_rx
            .recv_timeout(Duration::from_secs(15))
            .expect("the operation completes");
        let done = matches!(event, TransferEvent::Completed { .. });
        events.push(event);
        if done {
            break;
        }
    }
    assert_eq!(handle.cancelled.len(), 0);
    events
}

/// `repo_with_an_upstream_and` with a `stalled` remote that answers the connect and then never
/// again, and an untracked `new.txt`.
fn repo_with_a_stalled_remote() -> (TempDir, TempDir, TempDir, StalledServer, String) {
    let server = StalledServer::start();
    let (source_dir, remote_dir, local_dir, branch) =
        repo_with_an_upstream_and("stalled", &server.url);
    std::fs::write(local_dir.path().join("new.txt"), "new\n").expect("write file");
    (source_dir, remote_dir, local_dir, server, branch)
}

/// What a fetch from the stalled remote would write: its tracking refs and `FETCH_HEAD`.
fn stalled_writes(local_dir: &TempDir) -> (usize, bool) {
    let local = Repository::open(local_dir.path()).expect("reopen local");
    let refs = local
        .references_glob("refs/remotes/stalled/*")
        .expect("references")
        .count();
    let fetch_head = std::fs::read_to_string(local.path().join("FETCH_HEAD"))
        .is_ok_and(|contents| contents.contains(test_support::STALLED_BRANCH_TIP));
    (refs, fetch_head)
}

#[test]
fn a_cancel_stops_a_fetch_that_stalled_after_connecting() {
    let (_source_dir, _remote_dir, local_dir, server, _branch) = repo_with_a_stalled_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = handle
        .fetch_remote("stalled".into(), None, event_tx)
        .expect("start fetch");
    let events = cancel_while_stalled(&handle, &server, &operation_id, &event_rx);

    assert_eq!(
        completed(&events),
        (TransferOperation::Fetch, Some(TransferErrorKind::Cancelled))
    );
    assert_eq!(stalled_writes(&local_dir), (0, false));
}

#[test]
fn a_cancel_stops_a_fetch_all_whose_remote_stalled_after_connecting() {
    let (_source_dir, _remote_dir, local_dir, server, _branch) = repo_with_a_stalled_remote();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();

    let operation_id = handle
        .fetch_all_remotes(None, event_tx)
        .expect("start fetch all");
    let events = cancel_while_stalled(&handle, &server, &operation_id, &event_rx);

    assert_eq!(
        completed(&events),
        (
            TransferOperation::FetchAll,
            Some(TransferErrorKind::Cancelled)
        )
    );
    assert!(remote_failures(&events).is_empty(), "{events:?}");
    assert_eq!(stalled_writes(&local_dir), (0, false));
}

#[test]
fn a_cancel_stops_a_pull_whose_fetch_stalled_after_connecting() {
    let (_source_dir, _remote_dir, local_dir, server, branch) = repo_with_a_stalled_remote();
    Repository::open(local_dir.path())
        .expect("open local")
        .config()
        .expect("config")
        .set_str(&format!("branch.{branch}.remote"), "stalled")
        .expect("upstream on the stalled remote");
    let head_before = Repository::open(local_dir.path())
        .expect("open local")
        .head()
        .expect("head")
        .target();
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();
    let (event_tx, event_rx) = mpsc::channel();

    let pulling = {
        let handle = handle.clone();
        thread::spawn(move || handle.pull_current_upstream(event_tx))
    };
    let operation_id = match event_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the pull starts")
    {
        TransferEvent::Started { operation_id, .. } => operation_id,
        other => panic!("expected Started first, got {other:?}"),
    };
    let events = cancel_while_stalled(&handle, &server, &operation_id, &event_rx);

    assert_eq!(
        completed(&events),
        (TransferOperation::Pull, Some(TransferErrorKind::Cancelled))
    );
    let error = pulling
        .join()
        .expect("pull thread")
        .expect_err("a cancelled pull fails");
    assert_eq!(error.kind, crate::wire::ErrorKind::Cancelled);
    assert_eq!(stalled_writes(&local_dir), (0, false));
    let local = Repository::open(local_dir.path()).expect("reopen local");
    assert_eq!(local.head().expect("head").target(), head_before);
}

/// `remote.origin.push` has an entry, and none pushes the current branch (#1325): Push and
/// force push refuse before a transfer starts, naming the setting.
#[test]
fn push_and_force_push_refuse_up_front_when_no_push_refspec_pushes_the_branch() {
    let (_source_dir, remote_dir, local_dir) = local_and_bare_remote();
    let local = Repository::open(local_dir.path()).expect("open local");
    write_file(local_dir.path(), "local.txt", "local\n");
    commit_all(&local, "local root");
    local
        .config()
        .expect("config")
        .set_str(
            "remote.origin.push",
            "refs/heads/elsewhere:refs/heads/elsewhere",
        )
        .expect("push refspec");
    drop(local);
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();

    let (event_tx, event_rx) = mpsc::channel();
    let pushed = handle.push_current_branch("origin".into(), false, event_tx);
    assert!(event_rx.iter().next().is_none());
    let (event_tx, event_rx) = mpsc::channel();
    let forced = handle.force_push_current_branch("origin".into(), false, Vec::new(), event_tx);
    assert!(event_rx.iter().next().is_none());

    for result in [pushed, forced] {
        let message = result.expect_err("must not start a transfer");
        assert!(message.message.contains("remote.origin.push"), "{message}");
    }
    let bare = Repository::open_bare(remote_dir.path()).expect("open bare");
    assert_eq!(bare.references().expect("refs").count(), 1);
}

/// Fetch all and the background fetch leave out a remote with `remote.<name>.skipFetchAll`, as
/// `git fetch --all` does (#1408): an unreachable one is not even tried, so it never fails.
#[test]
fn fetch_all_and_the_background_fetch_leave_out_a_remote_with_skip_fetch_all() {
    let (_source_dir, _remote_dir, local_dir) = local_and_bare_remote();
    let missing = TempDir::new().expect("missing dir");
    let local = Repository::open(local_dir.path()).expect("open local");
    local
        .remote(
            "skipped",
            missing.path().join("nope").to_str().expect("path"),
        )
        .expect("add skipped remote");
    local
        .config()
        .expect("config")
        .set_bool("remote.skipped.skipFetchAll", true)
        .expect("set skipFetchAll");
    drop(local);
    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let handle = worker.handle();

    let (event_tx, event_rx) = mpsc::channel();
    handle
        .fetch_all_remotes(None, event_tx)
        .expect("start fetch all");
    let fetch_all: Vec<_> = event_rx.iter().collect();
    let (event_tx, event_rx) = mpsc::channel();
    handle
        .background_fetch(None, 5, event_tx)
        .expect("start background fetch")
        .expect("started");
    let background: Vec<_> = event_rx.iter().collect();

    for events in [&fetch_all, &background] {
        let failed: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                TransferEvent::RemoteFailed { remote_name, .. } => Some(remote_name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(failed, Vec::<String>::new(), "{events:?}");
    }
    assert_eq!(completed(&fetch_all), (TransferOperation::FetchAll, None));
    assert_eq!(
        completed(&background),
        (TransferOperation::BackgroundFetch, None)
    );
}

/// Pull on a branch whose upstream is a local branch (`branch.<name>.remote = .`, #1407) fetches
/// nothing and fast-forwards to that branch, as `git pull` does; libgit2 has no remote `.`.
#[test]
fn pull_from_a_local_upstream_fast_forwards_without_a_fetch() {
    let (local_dir, repo) = init_repo();
    write_file(local_dir.path(), "README.md", "initial commit\n");
    commit_all(&repo, "initial commit");
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("feature", &head, false).unwrap();
    }
    write_file(local_dir.path(), "README.md", "second\n");
    commit_all(&repo, "second");
    let tip = common_head(&repo);
    let mut config = repo.config().unwrap();
    config.set_str("branch.feature.remote", ".").unwrap();
    let main = repo.head().unwrap().name().unwrap().to_string();
    config.set_str("branch.feature.merge", &main).unwrap();
    drop(config);
    repo.set_head("refs/heads/feature").unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    drop(repo);

    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, _event_rx) = mpsc::channel();

    let outcome = worker
        .handle()
        .pull_current_upstream(event_tx)
        .expect("pull from the local upstream");

    assert_eq!(
        outcome,
        git_core::remote::PullOutcome::FastForwarded { upstream_ref: main }
    );
    let repo = Repository::open(local_dir.path()).unwrap();
    assert_eq!(common_head(&repo), tip);
}

fn common_head(repo: &Repository) -> git2::Oid {
    repo.head().unwrap().peel_to_commit().unwrap().id()
}

/// The repository as its own `origin` fetching only `refs/heads/<checked-out branch>`; the
/// checked-out branch tracks `origin`'s `incoming`, one commit ahead (`diverged`: and the branch
/// one commit of its own), which no fetch refspec maps (#1413). Returns `incoming`'s commit.
fn untracked_upstream(diverged: bool) -> (TempDir, git2::Oid) {
    let (local_dir, repo) = init_repo();
    write_file(local_dir.path(), "README.md", "initial commit\n");
    commit_all(&repo, "initial commit");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let incoming = {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let mut builder = repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
        let blob = repo.blob(b"incoming\n").unwrap();
        builder.insert("incoming.txt", blob, 0o100_644).unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        let signature = repo.signature().unwrap();
        repo.commit(
            Some("refs/heads/incoming"),
            &signature,
            &signature,
            "incoming",
            &tree,
            &[&head],
        )
        .unwrap()
    };
    if diverged {
        write_file(local_dir.path(), "mine.txt", "mine\n");
        commit_all(&repo, "mine");
    }
    repo.remote_with_fetch(
        "origin",
        local_dir.path().to_str().unwrap(),
        &format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"),
    )
    .unwrap();
    let mut config = repo.config().unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "origin")
        .unwrap();
    config
        .set_str(&format!("branch.{branch}.merge"), "refs/heads/incoming")
        .unwrap();
    drop(config);
    (local_dir, incoming)
}

/// The commit `FETCH_HEAD` marks for merge, and the one `FETCH_HEAD` names as a revision (its
/// first line, as git reads it).
fn fetch_head(repo: &Repository) -> (Option<git2::Oid>, git2::Oid) {
    let mut for_merge = None;
    repo.fetchhead_foreach(|_, _, id, is_merge| {
        if is_merge {
            for_merge = Some(*id);
        }
        true
    })
    .unwrap();
    let first = repo.revparse_single("FETCH_HEAD").unwrap().id();
    (for_merge, first)
}

/// #1413: as `git pull` does, Pull fetches an upstream no fetch refspec maps into `FETCH_HEAD`
/// and fast-forwards to it.
#[test]
fn pull_of_an_upstream_no_refspec_maps_fast_forwards_to_fetch_head() {
    let (local_dir, incoming) = untracked_upstream(false);

    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, _event_rx) = mpsc::channel();
    let outcome = worker
        .handle()
        .pull_current_upstream(event_tx)
        .expect("pull the upstream through FETCH_HEAD");

    assert_eq!(
        outcome,
        git_core::remote::PullOutcome::FastForwarded {
            upstream_ref: "FETCH_HEAD".into()
        }
    );
    let repo = Repository::open(local_dir.path()).unwrap();
    assert_eq!(common_head(&repo), incoming);
    assert_eq!(fetch_head(&repo), (Some(incoming), incoming));
    assert!(repo.find_reference("refs/remotes/origin/incoming").is_err());
}

/// #1413: the pull's fetch also fetches what the remote's refspecs map, pruning with
/// `fetch.prune`, as `git pull`'s fetch does.
#[test]
fn pull_of_an_upstream_no_refspec_maps_fetches_and_prunes_the_remote_s_own_refs() {
    let (local_dir, _incoming) = untracked_upstream(false);
    let repo = Repository::open(local_dir.path()).unwrap();
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let head = common_head(&repo);
    // A refspec for a branch the remote no longer has: its tracking ref is stale.
    repo.remote_add_fetch("origin", "+refs/heads/gone:refs/remotes/origin/gone")
        .unwrap();
    repo.reference("refs/remotes/origin/gone", head, false, "test")
        .unwrap();
    repo.config()
        .unwrap()
        .set_bool("fetch.prune", true)
        .unwrap();
    drop(repo);

    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, _event_rx) = mpsc::channel();
    worker
        .handle()
        .pull_current_upstream(event_tx)
        .expect("pull the upstream through FETCH_HEAD");

    let repo = Repository::open(local_dir.path()).unwrap();
    let tracking = repo
        .find_reference(&format!("refs/remotes/origin/{branch}"))
        .expect("the remote's own refspec fetched");
    assert_eq!(tracking.target(), Some(head));
    assert!(repo.find_reference("refs/remotes/origin/gone").is_err());
}

/// #1413: a diverged branch is offered the merge or rebase of `FETCH_HEAD`.
#[test]
fn pull_of_a_diverged_upstream_no_refspec_maps_offers_fetch_head() {
    let (local_dir, incoming) = untracked_upstream(true);

    let worker = Worker::spawn(local_dir.path().to_path_buf()).expect("spawn worker");
    let (event_tx, _event_rx) = mpsc::channel();
    let outcome = worker
        .handle()
        .pull_current_upstream(event_tx)
        .expect("pull the upstream through FETCH_HEAD");

    assert_eq!(
        outcome,
        git_core::remote::PullOutcome::Diverged {
            upstream_ref: "FETCH_HEAD".into()
        }
    );
    let repo = Repository::open(local_dir.path()).unwrap();
    assert_eq!(fetch_head(&repo), (Some(incoming), incoming));
}
