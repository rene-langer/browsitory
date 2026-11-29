//! #224: waiting for an external merge tool holds no thread of Tokio's blocking pool, which the
//! repositories' calls share, however long the tool window stays open.
#![cfg(unix)]

use std::sync::mpsc;
use std::time::Duration;

use git_core::tools::{MergeToolOutcome, PreparedMergeTool, ToolError, ToolInvocation};

/// A merge tool running `script` with `sh -c` in a temp folder of its own, whose `merged` file
/// starts as "before".
fn prepared(script: &str) -> (tempfile::TempDir, PreparedMergeTool) {
    let root = tempfile::TempDir::new().unwrap();
    let temp_dir = root.path().join("browsitory-tool-test");
    std::fs::create_dir(&temp_dir).unwrap();
    let merged = root.path().join("merged");
    std::fs::write(&merged, "before").unwrap();
    let prepared = PreparedMergeTool {
        invocation: ToolInvocation {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            env: vec![("MERGED".into(), merged.clone().into_os_string())],
            cwd: root.path().to_path_buf(),
            no_window: false,
        },
        temp_dir,
        merged,
        merged_before: b"before".to_vec(),
        trust_exit_code: false,
    };
    (root, prepared)
}

/// A runtime whose only blocking thread is taken until the returned sender sends or drops.
fn runtime_without_blocking_threads() -> (tokio::runtime::Runtime, mpsc::Sender<()>) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (held_tx, held_rx) = mpsc::channel();
    runtime.spawn_blocking(move || {
        let _ = held_tx.send(());
        let _ = release_rx.recv();
    });
    held_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the blocker takes the blocking thread");
    (runtime, release_tx)
}

/// Runs the merge tool on `runtime` and returns its result, or `None` when it didn't come back.
fn run_on(
    runtime: &tokio::runtime::Runtime,
    prepared: PreparedMergeTool,
) -> Option<Result<MergeToolOutcome, ToolError>> {
    let (done_tx, done_rx) = mpsc::channel();
    runtime.spawn(async move {
        let _ = done_tx.send(super::super::tools::run_merge_tool(prepared).await);
    });
    done_rx.recv_timeout(Duration::from_secs(20)).ok()
}

#[test]
fn waiting_for_the_merge_tool_takes_no_blocking_thread() {
    let (runtime, release) = runtime_without_blocking_threads();
    let (_root, prepared) = prepared("printf done > \"$MERGED\"");
    let temp_dir = prepared.temp_dir.clone();

    let outcome = run_on(&runtime, prepared);

    drop(release);
    let outcome = outcome.expect("the merge tool's wait needed a blocking thread");
    assert_eq!(outcome.unwrap(), MergeToolOutcome::Resolved);
    assert!(!temp_dir.exists());
}

#[test]
fn a_merge_tool_that_leaves_the_file_unchanged_is_unresolved() {
    let (runtime, release) = runtime_without_blocking_threads();
    let (_root, prepared) = prepared("true");

    let outcome = run_on(&runtime, prepared);

    drop(release);
    let outcome = outcome.expect("the merge tool's wait needed a blocking thread");
    assert_eq!(outcome.unwrap(), MergeToolOutcome::Unresolved);
}

#[test]
fn a_merge_tool_the_shell_cant_run_is_an_error_with_its_output() {
    let (runtime, release) = runtime_without_blocking_threads();
    let (_root, prepared) = prepared("definitely-not-a-merge-tool-4f");
    let temp_dir = prepared.temp_dir.clone();

    let outcome = run_on(&runtime, prepared);

    drop(release);
    let error = outcome
        .expect("the merge tool's wait needed a blocking thread")
        .unwrap_err();
    match &error {
        ToolError::ToolFailed { tool, code, output } => {
            assert_eq!((*tool, *code), ("merge tool", 127));
            assert!(
                output.contains("definitely-not-a-merge-tool-4f"),
                "{output}"
            );
        }
        other => panic!("expected ToolFailed, got {other}"),
    }
    assert!(!temp_dir.exists());
}

#[test]
fn a_merge_tool_program_that_doesnt_exist_is_not_found() {
    let (runtime, release) = runtime_without_blocking_threads();
    let (_root, mut prepared) = prepared("true");
    prepared.invocation.program = "/definitely/not/a/merge-tool-4f".into();
    let temp_dir = prepared.temp_dir.clone();

    let outcome = run_on(&runtime, prepared);

    drop(release);
    let error = outcome
        .expect("the merge tool's wait needed a blocking thread")
        .unwrap_err();
    assert!(
        matches!(
            error,
            ToolError::Launch(git_core::process::LaunchError::NotFound(_))
        ),
        "{error}"
    );
    assert!(!temp_dir.exists());
}
