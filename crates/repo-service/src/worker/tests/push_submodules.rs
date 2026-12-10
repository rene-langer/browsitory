//! Push with `push.recurseSubmodules` through the worker (#1442).

use super::*;

fn git_ok(dir: &Path, args: &[&str]) {
    let mut all = vec!["-c", "protocol.file.allow=always"];
    all.extend_from_slice(args);
    let output = test_support::git(dir, &all);
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn subject(git_dir: &Path, branch: &str) -> String {
    let output = test_support::git(git_dir, &["log", "-1", "--format=%s", branch]);
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn identity(dir: &Path) {
    git_ok(dir, &["config", "user.name", "Test User"]);
    git_ok(dir, &["config", "user.email", "test@example.com"]);
    git_ok(dir, &["config", "maintenance.auto", "false"]);
}

/// `sub.git` and `super.git`, and `work`, a clone with `sub` on `main`, where `sub` has the
/// unpushed commit `sub two` and the superproject `bump sub`, recording it.
fn world() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let subsrc = root.join("subsrc");
    std::fs::create_dir(&subsrc).unwrap();
    git_ok(&subsrc, &["init", "-q", "-b", "main"]);
    identity(&subsrc);
    git_ok(&subsrc, &["commit", "-q", "--allow-empty", "-m", "sub one"]);
    git_ok(root, &["clone", "-q", "--bare", "subsrc", "sub.git"]);
    let supsrc = root.join("supsrc");
    std::fs::create_dir(&supsrc).unwrap();
    git_ok(&supsrc, &["init", "-q", "-b", "main"]);
    identity(&supsrc);
    let sub_url = root.join("sub.git");
    git_ok(
        &supsrc,
        &["submodule", "add", "-q", sub_url.to_str().unwrap(), "sub"],
    );
    git_ok(&supsrc, &["commit", "-q", "-m", "add sub"]);
    git_ok(root, &["clone", "-q", "--bare", "supsrc", "super.git"]);
    git_ok(
        root,
        &["clone", "-q", "--recurse-submodules", "super.git", "work"],
    );
    let work = root.join("work");
    identity(&work);
    identity(&work.join("sub"));
    git_ok(&work.join("sub"), &["checkout", "-q", "main"]);
    git_ok(
        &work.join("sub"),
        &["commit", "-q", "--allow-empty", "-m", "sub two"],
    );
    git_ok(&work, &["add", "sub"]);
    git_ok(&work, &["commit", "-q", "-m", "bump sub"]);
    dir
}

#[test]
fn check_refuses_the_push_before_it_starts_naming_the_submodule() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = world();
    let work = dir.path().join("work");
    git_ok(&work, &["config", "push.recurseSubmodules", "check"]);
    let worker = Worker::spawn(work).unwrap();
    let (event_tx, _event_rx) = mpsc::channel();

    let error = worker
        .handle()
        .push_current_branch("origin".into(), false, event_tx)
        .unwrap_err();

    assert!(
        error.message.contains("can not be found on any remote") && error.message.contains("sub"),
        "{error:?}"
    );
    assert_eq!(subject(&dir.path().join("sub.git"), "main"), "sub one");
    assert_eq!(subject(&dir.path().join("super.git"), "main"), "add sub");
}

#[test]
fn on_demand_pushes_the_submodule_then_the_superproject() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = world();
    let work = dir.path().join("work");
    git_ok(&work, &["config", "submodule.recurse", "true"]);
    let worker = Worker::spawn(work).unwrap();
    let (event_tx, event_rx) = mpsc::channel();

    worker
        .handle()
        .push_current_branch("origin".into(), false, event_tx)
        .unwrap();
    let events: Vec<_> = event_rx.iter().collect();

    assert!(
        matches!(
            events.last(),
            Some(TransferEvent::Completed { error: None, .. })
        ),
        "{events:?}"
    );
    assert_eq!(subject(&dir.path().join("sub.git"), "main"), "sub two");
    assert_eq!(subject(&dir.path().join("super.git"), "main"), "bump sub");
}
