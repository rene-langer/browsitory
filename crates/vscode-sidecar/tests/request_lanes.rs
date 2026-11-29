//! #221: requests for a busy repository wait in its lane, not on an OS thread each, and keep the
//! order in which they arrived; reads still answer while a pull holds the repository.
//!
//! Every test makes one repository busy with something only the test ends (a `pre-commit` hook
//! waiting for a file, a remote that never answers). A request the sidecar must have read before
//! a check is followed by one that answers at once (`list_recent_repos`): stdin is read in order,
//! so once that answer arrives, every earlier line has been read and routed.
#![cfg(unix)]

// Hide the developer's / CI runner's global and system git config from every test (#111).
test_support::hermetic_git!();

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

struct Sidecar {
    /// The sidecar's own config folder, so its recent repositories stay out of every other
    /// test's.
    _config_dir: tempfile::TempDir,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    /// Responses read while looking for another line, by id.
    responses: HashMap<u64, Value>,
    /// Notifications read while looking for another line.
    notifications: Vec<Value>,
}

impl Sidecar {
    fn spawn() -> Self {
        let config_dir = tempfile::TempDir::new().expect("create config dir");
        let mut child = Command::new(env!("CARGO_BIN_EXE_vscode-sidecar"))
            .env("BROWSITORY_CONFIG_DIR", config_dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn vscode-sidecar");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
        Self {
            _config_dir: config_dir,
            child,
            stdin,
            stdout,
            responses: HashMap::new(),
            notifications: Vec::new(),
        }
    }

    fn send(&mut self, id: u64, method: &str, params: Value) {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{request}").expect("write request");
        self.stdin.flush().expect("flush request");
    }

    /// Reads one line, keeping it as a response or a notification.
    fn read_one(&mut self) {
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line).expect("read line");
        assert!(read > 0, "the sidecar closed its stdout");
        let value: Value = serde_json::from_str(&line).expect("parse line");
        match value.get("id").and_then(Value::as_u64) {
            Some(id) => {
                self.responses.insert(id, value);
            }
            None => self.notifications.push(value),
        }
    }

    fn response(&mut self, id: u64) -> Value {
        loop {
            if let Some(response) = self.responses.remove(&id) {
                return response;
            }
            self.read_one();
        }
    }

    fn call(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(id, method, params);
        self.response(id)
    }

    /// The first notification `matches` accepts, read until it arrives.
    fn notification(&mut self, matches: impl Fn(&Value) -> bool) -> Value {
        loop {
            if let Some(found) = self.notifications.iter().find(|n| matches(n)) {
                return found.clone();
            }
            self.read_one();
        }
    }

    /// Sends a request that answers at once and waits for its answer: every line sent before it
    /// has been read and routed.
    fn barrier(&mut self, id: u64) {
        let answer = self.call(id, "list_recent_repos", json!(null));
        assert!(answer.get("error").is_none(), "{answer}");
    }

    #[cfg(target_os = "linux")]
    fn thread_count(&self) -> usize {
        std::fs::read_dir(format!("/proc/{}/task", self.child.id()))
            .expect("the sidecar's thread list")
            .count()
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn init_repo() -> (tempfile::TempDir, git2::Repository) {
    let dir = tempfile::TempDir::new().expect("create temp dir");
    let repo = git2::Repository::init(dir.path()).expect("init repo");
    let mut config = repo.config().expect("repo config");
    config.set_str("user.name", "Test User").unwrap();
    config.set_str("user.email", "test@example.com").unwrap();
    config.set_bool("commit.gpgSign", false).unwrap();
    let hooks = repo.path().join("hooks");
    config
        .set_str("core.hooksPath", hooks.to_str().expect("utf-8 temp path"))
        .unwrap();
    drop(config);
    (dir, repo)
}

fn commit_all(repo: &git2::Repository, message: &str) {
    let mut index = repo.index().unwrap();
    index
        .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
        .unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    let parents = match repo.head() {
        Ok(head) => vec![head.peel_to_commit().unwrap()],
        Err(_) => Vec::new(),
    };
    let parents: Vec<&git2::Commit> = parents.iter().collect();
    repo.commit(
        Some("HEAD"),
        &signature,
        &signature,
        message,
        &tree,
        &parents,
    )
    .unwrap();
}

/// A repository with one commit, a staged `a.txt` and a `pre-commit` hook that waits until the
/// returned file exists.
fn repo_with_waiting_pre_commit() -> (tempfile::TempDir, git2::Repository, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = init_repo();
    std::fs::write(dir.path().join("base.txt"), "base\n").unwrap();
    commit_all(&repo, "base");
    std::fs::write(dir.path().join("a.txt"), "a\n").unwrap();
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("a.txt")).unwrap();
    index.write().unwrap();
    let release = repo.path().join("release");
    let hooks = repo.path().join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("pre-commit");
    std::fs::write(
        &hook,
        format!(
            "#!/bin/sh\nwhile [ ! -e '{}' ]; do sleep 0.05; done\n",
            release.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    (dir, repo, release)
}

fn path_of(dir: &tempfile::TempDir) -> String {
    dir.path().to_str().unwrap().to_string()
}

/// Opens `repo_path` and sends a commit whose hook keeps the worker busy; returns once the hook
/// has started.
fn start_waiting_commit(sidecar: &mut Sidecar, repo_path: &str, open_id: u64, commit_id: u64) {
    let opened = sidecar.call(open_id, "open_repo", json!({"path": repo_path}));
    assert!(opened.get("error").is_none(), "{opened}");
    sidecar.send(
        commit_id,
        "commit",
        json!({"repoPath": repo_path, "message": "m", "noVerify": false}),
    );
    sidecar.notification(|n| n["method"] == "hookProgress" && n["params"]["phase"] == "Started");
}

#[cfg(target_os = "linux")]
#[test]
fn requests_queued_behind_a_busy_repository_do_not_each_hold_a_thread() {
    const QUEUED: u64 = 300;
    let (dir, _repo, release) = repo_with_waiting_pre_commit();
    let repo_path = path_of(&dir);
    let mut sidecar = Sidecar::spawn();
    start_waiting_commit(&mut sidecar, &repo_path, 1, 2);
    let before = sidecar.thread_count();

    // A refresh's reads and a few changes, as the file watcher and clicks queue them up.
    for id in 0..QUEUED {
        let method = if id % 10 == 9 {
            "stage_paths"
        } else {
            "get_status"
        };
        let params = if method == "stage_paths" {
            json!({"repoPath": repo_path, "paths": ["a.txt"]})
        } else {
            json!({"repoPath": repo_path})
        };
        sidecar.send(100 + id, method, params);
    }
    sidecar.barrier(3);
    let queued = sidecar.thread_count();

    std::fs::write(&release, "").unwrap();
    let committed = sidecar.response(2);
    assert_eq!(committed["result"]["kind"], "Committed", "{committed}");
    for id in 0..QUEUED {
        let answer = sidecar.response(100 + id);
        assert!(answer.get("error").is_none(), "request {id}: {answer}");
    }
    assert!(
        queued <= before + 4,
        "{} requests queued behind the hook took {} threads (from {before} to {queued})",
        QUEUED,
        queued - before,
    );
}

#[test]
fn changes_queued_behind_a_busy_repository_keep_their_order() {
    let (dir, repo, release) = repo_with_waiting_pre_commit();
    let repo_path = path_of(&dir);
    let mut sidecar = Sidecar::spawn();
    start_waiting_commit(&mut sidecar, &repo_path, 1, 2);

    // Each change depends on the one before: in any other order one of them fails.
    let mut id = 100;
    for _ in 0..10 {
        sidecar.send(
            id,
            "create_branch",
            json!({"repoPath": repo_path, "name": "topic", "startPoint": "HEAD", "checkout": false}),
        );
        sidecar.send(
            id + 1,
            "delete_branch",
            json!({"repoPath": repo_path, "name": "topic", "force": true}),
        );
        id += 2;
    }
    sidecar.send(
        id,
        "create_branch",
        json!({"repoPath": repo_path, "name": "topic", "startPoint": "HEAD", "checkout": false}),
    );
    sidecar.barrier(3);

    std::fs::write(&release, "").unwrap();
    let committed = sidecar.response(2);
    assert_eq!(committed["result"]["kind"], "Committed", "{committed}");
    for answered in 100..=id {
        let answer = sidecar.response(answered);
        assert!(
            answer.get("error").is_none(),
            "request {answered}: {answer}"
        );
    }
    assert!(repo.find_branch("topic", git2::BranchType::Local).is_ok());
}

#[test]
fn another_repository_answers_while_one_is_busy() {
    let (busy_dir, _repo, release) = repo_with_waiting_pre_commit();
    let (idle_dir, _idle) = init_repo();
    std::fs::write(idle_dir.path().join("new.txt"), "new\n").unwrap();
    let (busy, idle) = (path_of(&busy_dir), path_of(&idle_dir));
    let mut sidecar = Sidecar::spawn();
    start_waiting_commit(&mut sidecar, &busy, 1, 2);
    for id in 0..20 {
        sidecar.send(100 + id, "get_status", json!({"repoPath": busy}));
    }

    let opened = sidecar.call(3, "open_repo", json!({"path": idle}));
    assert!(opened.get("error").is_none(), "{opened}");
    let status = sidecar.call(4, "get_status", json!({"repoPath": idle}));
    assert!(status.get("error").is_none(), "{status}");
    let staged = sidecar.call(
        5,
        "stage_paths",
        json!({"repoPath": idle, "paths": ["new.txt"]}),
    );
    assert!(staged.get("error").is_none(), "{staged}");
    assert!(!sidecar.responses.contains_key(&2));

    std::fs::write(&release, "").unwrap();
    assert_eq!(sidecar.response(2)["result"]["kind"], "Committed");
}

/// A search queued behind the repository's running command claims its generation when it
/// arrives, so a cancel sent after it stops it before it runs (as `queue_search` in the desktop
/// app, #181).
#[test]
fn a_search_queued_behind_a_busy_repository_is_cancelled_before_it_runs() {
    let (dir, _repo, release) = repo_with_waiting_pre_commit();
    let repo_path = path_of(&dir);
    let mut sidecar = Sidecar::spawn();
    start_waiting_commit(&mut sidecar, &repo_path, 1, 2);
    // Holds the read lane: the worker answers it only after the commit.
    sidecar.send(3, "get_status", json!({"repoPath": repo_path}));
    sidecar.send(
        4,
        "search_commits",
        json!({
            "repoPath": repo_path,
            "query": "base",
            "selection": {"local": null, "remote": []},
            "cursor": null,
        }),
    );
    let cancelled = sidecar.call(5, "cancel_search", json!({"repoPath": repo_path}));
    assert_eq!(cancelled["result"], Value::Null, "{cancelled}");

    std::fs::write(&release, "").unwrap();
    assert_eq!(sidecar.response(2)["result"]["kind"], "Committed");
    let search = sidecar.response(4);
    assert_eq!(search["error"]["message"], "Search cancelled.", "{search}");
}

/// A match count chunk (#776) claims the search generation when it arrives, like a search, so
/// a cancel sent while it waits in the read lane stops it before it runs.
#[test]
fn a_match_count_queued_behind_a_busy_repository_is_cancelled_before_it_runs() {
    let (dir, _repo, release) = repo_with_waiting_pre_commit();
    let repo_path = path_of(&dir);
    let mut sidecar = Sidecar::spawn();
    start_waiting_commit(&mut sidecar, &repo_path, 1, 2);
    // Holds the read lane: the worker answers it only after the commit.
    sidecar.send(3, "get_status", json!({"repoPath": repo_path}));
    sidecar.send(
        4,
        "count_search_matches",
        json!({
            "repoPath": repo_path,
            "query": "base",
            "selection": {"local": null, "remote": []},
            "cursor": null,
        }),
    );
    let cancelled = sidecar.call(5, "cancel_search", json!({"repoPath": repo_path}));
    assert_eq!(cancelled["result"], Value::Null, "{cancelled}");

    std::fs::write(&release, "").unwrap();
    assert_eq!(sidecar.response(2)["result"]["kind"], "Committed");
    let count = sidecar.response(4);
    assert_eq!(count["error"]["message"], "Search cancelled.", "{count}");
}

/// A TCP server that accepts connections and never answers, so a pull from it stays connecting
/// until it is cancelled. Stops accepting when dropped.
struct SilentServer {
    url: String,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    accepted: std::sync::mpsc::Receiver<()>,
}

impl SilentServer {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!(
            "http://127.0.0.1:{}/repo.git",
            listener.local_addr().unwrap().port()
        );
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (accepted_tx, accepted) = std::sync::mpsc::channel();
        let stopping = std::sync::Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut held = Vec::new();
            while !stopping.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        held.push(stream);
                        let _ = accepted_tx.send(());
                    }
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
                }
            }
        });
        Self {
            url,
            stop,
            accepted,
        }
    }
}

impl Drop for SilentServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// #734 in the sidecar: a pull holds the repository's main lane until it ends; a read waits in
/// the read lane instead and answers while the pull is still connecting.
#[test]
fn a_read_answers_while_a_pull_holds_the_repository() {
    let (dir, repo) = init_repo();
    std::fs::write(dir.path().join("base.txt"), "base\n").unwrap();
    commit_all(&repo, "base");
    let server = SilentServer::start();
    repo.remote("silent", &server.url).unwrap();
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let mut config = repo.config().unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "silent")
        .unwrap();
    config
        .set_str(
            &format!("branch.{branch}.merge"),
            &format!("refs/heads/{branch}"),
        )
        .unwrap();
    let repo_path = path_of(&dir);
    let mut sidecar = Sidecar::spawn();
    let opened = sidecar.call(1, "open_repo", json!({"path": repo_path}));
    assert!(opened.get("error").is_none(), "{opened}");

    sidecar.send(2, "pull_current_upstream", json!({"repoPath": repo_path}));
    let started = sidecar
        .notification(|n| n["method"] == "transferProgress" && n["params"]["phase"] == "Starting");
    let operation_id = started["params"]["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    server
        .accepted
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the pull connects to the silent server");

    let status = sidecar.call(3, "get_status", json!({"repoPath": repo_path}));
    assert!(status.get("error").is_none(), "{status}");
    assert!(!sidecar.responses.contains_key(&2), "the pull ended early");

    let cancel = sidecar.call(
        4,
        "cancel_transfer",
        json!({"repoPath": repo_path, "operationId": operation_id}),
    );
    assert!(cancel.get("error").is_none(), "{cancel}");
    assert!(sidecar.response(2).get("error").is_some());
}
