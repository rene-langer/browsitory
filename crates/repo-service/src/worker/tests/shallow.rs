//! Fetch more history, full history and every branch through the worker (#1319).

use super::*;
use crate::oplog::OperationOutcome;
use test_support::GitServer;

/// Runs `git <args>` in `dir`; panics when it fails.
fn run(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// A `git://` server whose `src` has `c0`..`c4` on `main` and `side` on `c2`, and a
/// `git clone --depth 1 --single-branch` of it.
fn shallow_clone() -> (TempDir, GitServer, TempDir) {
    let root = TempDir::new().unwrap();
    let src = root.path().join("src");
    std::fs::create_dir(&src).unwrap();
    run(&src, &["init", "-q", "-b", "main"]);
    for n in 0..5 {
        std::fs::write(src.join("a.txt"), format!("{n}\n")).unwrap();
        run(&src, &["add", "a.txt"]);
        run(
            &src,
            &[
                "-c",
                "user.name=Test User",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-q",
                "-m",
                &format!("c{n}"),
            ],
        );
        if n == 2 {
            run(&src, &["branch", "side"]);
        }
    }
    let server = GitServer::start(root.path());
    let work = TempDir::new().unwrap();
    run(
        work.path(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            &server.url("src/.git"),
            "clone",
        ],
    );
    (root, server, work)
}

fn all_of_main() -> git_core::graph::GraphSelection {
    git_core::graph::GraphSelection {
        local: None,
        remote: vec!["origin/main".to_string()],
        first_parent: false,
        order: Default::default(),
    }
}

fn wait(event_rx: mpsc::Receiver<TransferEvent>) -> Vec<TransferEvent> {
    event_rx.iter().collect()
}

/// After Fetch more history the graph the worker answers shows the commits below the old
/// boundary, with the old boundary's parent and only the new boundary marked: the worker's
/// repository doesn't keep the commits it parsed before (libgit2 caches them with the parents
/// they had then).
#[test]
fn fetch_more_history_shows_the_older_commits_in_the_graph() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_root, _server, work) = shallow_clone();
    let worker = Worker::spawn(work.path().join("clone")).unwrap();
    let handle = worker.handle();
    let before = handle.get_commit_graph(100, all_of_main(), None).unwrap();
    assert_eq!(before.commits.len(), 1);
    assert!(before.commits[0].shallow);
    assert!(handle.get_head_info().unwrap().shallow);

    let (event_tx, event_rx) = mpsc::channel();
    let operation_id = handle
        .fetch_history(
            "origin".into(),
            git_core::remote::HistoryFetch::Deepen(2),
            event_tx,
        )
        .unwrap();
    let events = wait(event_rx);
    assert!(matches!(
        events.last(),
        Some(TransferEvent::Completed {
            operation_id: id,
            operation: TransferOperation::Fetch,
            error: None,
            ..
        }) if id == &operation_id
    ));

    let after = handle.get_commit_graph(100, all_of_main(), None).unwrap();
    let summaries: Vec<&str> = after
        .commits
        .iter()
        .map(|row| row.summary.as_str())
        .collect();
    assert_eq!(summaries, ["c4", "c3", "c2"]);
    assert_eq!(after.commits[0].parent_ids, [after.commits[1].id.clone()]);
    let marked: Vec<bool> = after.commits.iter().map(|row| row.shallow).collect();
    assert_eq!(marked, [false, false, true]);

    let entries = handle.operation_log(None, 100).entries;
    let entry = entries
        .iter()
        .find(|entry| entry.name == "Fetch more history")
        .unwrap_or_else(|| panic!("no Fetch more history entry in {entries:#?}"));
    assert_eq!(entry.target.as_deref(), Some("origin"));
    assert_eq!(entry.outcome, OperationOutcome::Succeeded);
    assert_eq!(entry.rerun, None);
}

#[test]
fn fetch_full_history_leaves_a_complete_repository() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_root, _server, work) = shallow_clone();
    let worker = Worker::spawn(work.path().join("clone")).unwrap();
    let handle = worker.handle();
    handle.get_commit_graph(100, all_of_main(), None).unwrap();

    let (event_tx, event_rx) = mpsc::channel();
    handle
        .fetch_history(
            "origin".into(),
            git_core::remote::HistoryFetch::Unshallow,
            event_tx,
        )
        .unwrap();
    wait(event_rx);

    assert!(!handle.get_head_info().unwrap().shallow);
    let after = handle.get_commit_graph(100, all_of_main(), None).unwrap();
    assert_eq!(after.commits.len(), 5);
    assert!(after.commits.iter().all(|row| !row.shallow));
}

#[test]
fn fetch_all_branches_brings_the_remote_s_other_branches() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_root, _server, work) = shallow_clone();
    let worker = Worker::spawn(work.path().join("clone")).unwrap();
    let handle = worker.handle();
    assert!(handle.list_remotes().unwrap()[0].single_branch);

    let (event_tx, event_rx) = mpsc::channel();
    handle
        .fetch_history(
            "origin".into(),
            git_core::remote::HistoryFetch::AllBranches,
            event_tx,
        )
        .unwrap();
    wait(event_rx);

    assert!(!handle.list_remotes().unwrap()[0].single_branch);
    let branches = run(
        &work.path().join("clone"),
        &["for-each-ref", "--format=%(refname)", "refs/remotes/origin"],
    );
    assert!(branches
        .lines()
        .any(|line| line == "refs/remotes/origin/side"));
}
