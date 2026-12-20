// Hide the developer's / CI runner's global and system git config from every test (#111).
test_support::hermetic_git!();

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

struct Sidecar {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
}

impl Sidecar {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vscode-sidecar"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn vscode-sidecar");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn call(&mut self, id: u64, method: &str, params: serde_json::Value) -> serde_json::Value {
        let request =
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{request}").expect("write request");
        self.stdin.flush().expect("flush request");
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("read response");
        serde_json::from_str(&line).expect("parse response")
    }
}

impl Sidecar {
    /// [`Sidecar::spawn`] with a `HOME` whose `.gitconfig` allows the `file` transport, for
    /// submodules cloned from local paths (git and Browsitory refuse them by default).
    fn spawn_allowing_file_transport() -> Self {
        let home = test_support::file_transport_home();
        let mut child = Command::new(env!("CARGO_BIN_EXE_vscode-sidecar"))
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn vscode-sidecar");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Sidecar {
    /// Spawns the sidecar with extra environment variables set — used to arm the
    /// `BROWSITORY_SIDECAR_TEST_DELAY_METHOD`/`BROWSITORY_SIDECAR_TEST_DELAY_MS` test-only hook
    /// (see `dispatch.rs`'s `test_delay_before_dispatch`) that lets a test deterministically
    /// simulate one slow method without a real large repository.
    fn spawn_with_envs(envs: &[(&str, &str)]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vscode-sidecar"))
            .envs(envs.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn vscode-sidecar");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    /// Writes a request without reading its response, so the caller can send a second request
    /// before the first one's response has necessarily arrived.
    fn send(&mut self, id: u64, method: &str, params: serde_json::Value) {
        let request =
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{request}").expect("write request");
        self.stdin.flush().expect("flush request");
    }

    fn read_response(&mut self) -> serde_json::Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("read response");
        serde_json::from_str(&line).expect("parse response")
    }
}

#[test]
fn unknown_method_returns_a_json_rpc_error_not_a_hang() {
    let mut sidecar = Sidecar::spawn();

    let response = sidecar.call(1, "does_not_exist", serde_json::json!({}));

    assert_eq!(
        response["error"]["message"],
        "unknown method: does_not_exist"
    );
    assert!(response.get("result").is_none());
}

#[test]
fn malformed_request_is_dropped_without_killing_the_sidecar() {
    let mut sidecar = Sidecar::spawn();

    writeln!(sidecar.stdin, "not json").expect("write malformed line");
    sidecar.stdin.flush().expect("flush malformed line");

    let response = sidecar.call(1, "does_not_exist", serde_json::json!({}));
    assert_eq!(
        response["error"]["message"],
        "unknown method: does_not_exist"
    );
}

fn write_file(dir: &std::path::Path, relative_path: &str, contents: &str) {
    std::fs::write(dir.join(relative_path), contents).expect("write file");
}

fn init_repo() -> (tempfile::TempDir, git2::Repository) {
    let dir = tempfile::TempDir::new().expect("create temp dir");
    let repo = git2::Repository::init(dir.path()).expect("init repo");
    let mut config = repo.config().expect("repo config");
    config.set_str("user.name", "Test User").unwrap();
    config.set_str("user.email", "test@example.com").unwrap();
    config.set_bool("commit.gpgSign", false).unwrap();
    // Hermetic line endings (#111): a global core.autocrlf=true (Git for Windows' default) would
    // check files out with CRLF.
    config.set_bool("core.autocrlf", false).unwrap();
    config.set_str("core.eol", "lf").unwrap();
    config.set_bool("core.safecrlf", false).unwrap();
    // Pin the hooks dir (git's default) so a global `core.hooksPath` never runs here.
    let hooks = repo.path().join("hooks");
    config
        .set_str("core.hooksPath", hooks.to_str().expect("utf-8 temp path"))
        .unwrap();
    drop(config);
    (dir, repo)
}

#[test]
fn open_status_close_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, _repo) = init_repo();
    write_file(dir.path(), "untracked.txt", "hello");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let open = sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    // #230: the path the frontend names the repository by from then on.
    assert_eq!(
        open["result"],
        serde_json::Value::String(repo_service::worker::display_path(dir.path()).unwrap())
    );

    let status = sidecar.call(2, "get_status", serde_json::json!({"repoPath": repo_path}));
    let entries = status["result"].as_array().expect("status result array");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["path"], "untracked.txt");
    assert_eq!(entries[0]["kind"], "New");

    let close = sidecar.call(3, "close_repo", serde_json::json!({"repoPath": repo_path}));
    assert_eq!(close["result"], serde_json::Value::Null);
}

#[test]
fn get_status_on_an_unopened_repo_returns_a_json_rpc_error() {
    let mut sidecar = Sidecar::spawn();

    let status = sidecar.call(
        1,
        "get_status",
        serde_json::json!({"repoPath": "/no/such/repo"}),
    );

    assert!(status["error"]["message"]
        .as_str()
        .unwrap()
        .contains("repo not open"));
    assert!(status.get("result").is_none());
}

fn commit_all(repo: &git2::Repository, message: &str) {
    let mut index = repo.index().expect("open index");
    index
        .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
        .expect("stage all");
    index.write().expect("write index");
    let tree_id = index.write_tree().expect("write tree");
    let tree = repo.find_tree(tree_id).expect("find tree");
    let signature = repo.signature().expect("signature");
    let parent = repo.head().ok().and_then(|head| head.peel_to_commit().ok());
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    repo.commit(
        Some("HEAD"),
        &signature,
        &signature,
        message,
        &tree,
        &parents,
    )
    .expect("commit");
}

#[test]
fn commit_graph_reflects_a_commit_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let graph = sidecar.call(
        2,
        "get_commit_graph",
        serde_json::json!({"repoPath": repo_path, "limit": 10, "selection": {"local": null, "remote": []}}),
    );

    let commits = graph["result"]["commits"]
        .as_array()
        .expect("commit graph result array");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0]["summary"], "initial commit");
    // Exercise camelCase-only field names (`shortId`, `parentIds`) so a stray removal of
    // `#[serde(rename_all = "camelCase")]` on `GraphCommitDto` would actually fail a test.
    assert!(commits[0]["shortId"].is_string());
    assert!(commits[0]["parentIds"].is_array());
    assert!(commits[0]["remoteBranchRefs"].is_array());
}

#[test]
fn locate_commit_finds_a_commit_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    let head = repo.head().unwrap().target().unwrap().to_string();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let found = sidecar.call(
        2,
        "locate_commit",
        serde_json::json!({"repoPath": repo_path, "revision": &head[..7], "selection": {"local": null, "remote": []}}),
    );
    let missing = sidecar.call(
        3,
        "locate_commit",
        serde_json::json!({"repoPath": repo_path, "revision": "no-such-branch", "selection": {"local": null, "remote": []}}),
    );

    assert_eq!(found["result"]["commitId"], head.as_str());
    assert_eq!(found["result"]["position"], 0);
    assert_eq!(found["result"]["remoteBranches"], serde_json::json!([]));
    assert!(missing["result"].is_null(), "{missing}");
}

#[test]
fn commit_graph_and_search_walk_the_selected_remote_branches_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    // A commit only `origin/feature` reaches.
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let sig = repo.signature().unwrap();
    let remote_only = repo
        .commit(
            None,
            &sig,
            &sig,
            "remote only",
            &head.tree().unwrap(),
            &[&head],
        )
        .unwrap();
    repo.reference("refs/remotes/origin/feature", remote_only, true, "test")
        .unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let summaries = |response: &serde_json::Value, list: &str| -> Vec<String> {
        response["result"][list]
            .as_array()
            .expect("commit list")
            .iter()
            .map(|c| c["summary"].as_str().unwrap().to_string())
            .collect()
    };
    let graph = |sidecar: &mut Sidecar, id: u64, remote: serde_json::Value| {
        sidecar.call(
            id,
            "get_commit_graph",
            serde_json::json!({"repoPath": repo_path, "limit": 10, "selection": {"local": null, "remote": remote}}),
        )
    };
    assert_eq!(
        summaries(&graph(&mut sidecar, 2, serde_json::json!([])), "commits"),
        ["initial commit"]
    );
    assert_eq!(
        summaries(
            &graph(&mut sidecar, 3, serde_json::json!(["origin/feature"])),
            "commits"
        ),
        ["remote only", "initial commit"]
    );

    let page = sidecar.call(
        4,
        "search_commits",
        serde_json::json!({"repoPath": repo_path, "query": "remote", "selection": {"local": null, "remote": ["origin/feature"]}, "cursor": null}),
    );
    assert_eq!(summaries(&page, "commits"), ["remote only"]);
}

#[test]
fn search_commits_and_cancel_search_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "alpha commit");
    write_file(dir.path(), "b.txt", "b");
    commit_all(&repo, "beta commit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let page = sidecar.call(
        2,
        "search_commits",
        serde_json::json!({"repoPath": repo_path, "query": "beta", "selection": {"local": null, "remote": []}, "cursor": null}),
    );
    let result = &page["result"];
    assert_eq!(result["commits"].as_array().unwrap().len(), 1);
    assert_eq!(result["commits"][0]["summary"], "beta commit");
    assert_eq!(result["nextCursor"], serde_json::Value::Null);
    assert_eq!(result["scanned"], 2);

    let invalid = sidecar.call(
        3,
        "search_commits",
        serde_json::json!({"repoPath": repo_path, "query": "feat: x", "selection": {"local": null, "remote": []}, "cursor": null}),
    );
    assert!(invalid["error"]["message"]
        .as_str()
        .unwrap()
        .starts_with("Invalid search: Unknown search key"));
    assert_eq!(invalid["error"]["data"]["kind"], "InvalidSearchQuery");

    let cancelled = sidecar.call(
        4,
        "cancel_search",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(cancelled["result"], serde_json::Value::Null);
}

#[test]
fn working_and_commit_diff_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "tracked.txt", "line one\nline two\n");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "tracked.txt", "line one changed\nline two\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let working = sidecar.call(
        2,
        "get_working_diff",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt", "staged": false, "opts": {"ignoreWhitespace": false, "contextLines": 3, "algorithm": "Default"}}),
    );
    let hunks = working["result"]
        .as_array()
        .expect("working diff result array");
    assert_eq!(hunks.len(), 1);
    // Exercise camelCase-only field names (`oldStart`, `newLines`) so a stray removal of
    // `#[serde(rename_all = "camelCase")]` on `DiffHunkDto` would actually fail a test. The
    // first changed line ("line one" -> "line one changed") is a removal of the old line.
    assert!(hunks[0]["oldStart"].is_number());
    assert!(hunks[0]["newLines"].is_number());
    assert_eq!(hunks[0]["lines"][0]["origin"], "Remove");

    let graph = sidecar.call(
        3,
        "get_commit_graph",
        serde_json::json!({"repoPath": repo_path, "limit": 1, "selection": {"local": null, "remote": []}}),
    );
    let head_id = graph["result"]["commits"][0]["id"]
        .as_str()
        .expect("head commit id")
        .to_string();

    let commit_diff = sidecar.call(
        4,
        "get_commit_diff",
        serde_json::json!({"repoPath": repo_path, "commitId": head_id, "path": "tracked.txt", "opts": {"ignoreWhitespace": false, "contextLines": 3, "algorithm": "Default"}}),
    );
    let commit_hunks = commit_diff["result"]
        .as_array()
        .expect("commit diff result array");
    assert_eq!(commit_hunks.len(), 1);
}

#[test]
fn compare_methods_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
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
    let repo_path = dir.path().to_str().unwrap().to_string();
    let opts =
        serde_json::json!({"ignoreWhitespace": false, "contextLines": 3, "algorithm": "Default"});
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let files = sidecar.call(
        2,
        "get_range_files",
        serde_json::json!({"repoPath": repo_path, "fromId": first, "toId": second}),
    );
    assert_eq!(
        files["result"],
        serde_json::json!([{"path": "a.txt", "oldPath": null}])
    );

    let range_diff = sidecar.call(
        3,
        "get_range_diff",
        serde_json::json!({"repoPath": repo_path, "fromId": first, "toId": second, "path": "a.txt", "oldPath": null, "opts": opts}),
    );
    assert_eq!(range_diff["result"].as_array().unwrap().len(), 1);

    let wt_files = sidecar.call(
        4,
        "get_working_tree_compare_files",
        serde_json::json!({"repoPath": repo_path, "commitId": first}),
    );
    assert_eq!(wt_files["result"][0]["path"], "a.txt");

    let wt_diff = sidecar.call(
        5,
        "get_working_tree_compare_diff",
        serde_json::json!({"repoPath": repo_path, "commitId": first, "path": "a.txt", "oldPath": null, "opts": opts}),
    );
    assert_eq!(wt_diff["result"][0]["lines"][1]["content"], "three\n");

    let range = sidecar.call(
        6,
        "get_branch_compare_range",
        serde_json::json!({"repoPath": repo_path, "refName": "refs/heads/nope"}),
    );
    assert_eq!(range["error"]["message"], "No branch named \"nope\".");
}

struct ConfigDirGuard {
    _dir: tempfile::TempDir,
}

impl ConfigDirGuard {
    fn new() -> (Self, std::path::PathBuf) {
        let dir = tempfile::TempDir::new().expect("create config dir");
        let path = dir.path().to_path_buf();
        (Self { _dir: dir }, path)
    }
}

impl Sidecar {
    fn spawn_with_config_dir(config_dir: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vscode-sidecar"))
            .env("BROWSITORY_CONFIG_DIR", config_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn vscode-sidecar");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }
}

#[test]
fn stash_lifecycle_round_trips_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "file.txt", "v2");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let saved = sidecar.call(
        2,
        "save_stash",
        serde_json::json!({
            "repoPath": repo_path,
            "options": {"message": null, "keepIndex": false, "includeUntracked": true, "paths": []}
        }),
    );
    assert_eq!(saved["result"], serde_json::Value::Null);

    let stashes = sidecar.call(
        3,
        "list_stashes",
        serde_json::json!({"repoPath": repo_path}),
    );
    let list = stashes["result"].as_array().expect("stash list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["index"], 0);
    let stash_id = list[0]["commitId"].clone();

    let stale = sidecar.call(
        40,
        "apply_stash",
        serde_json::json!({"repoPath": repo_path, "index": 0, "commitId": "0000000000000000000000000000000000000000", "restoreIndex": true}),
    );
    assert_eq!(
        stale["error"]["message"], "The stash list changed; refresh and try again.",
        "{stale}"
    );

    let applied = sidecar.call(
        4,
        "apply_stash",
        serde_json::json!({"repoPath": repo_path, "index": 0, "commitId": stash_id, "restoreIndex": true}),
    );
    assert_eq!(applied["result"], serde_json::json!({"kind": "Applied"}));
    let on_disk = std::fs::read_to_string(dir.path().join("file.txt")).unwrap();
    assert_eq!(on_disk, "v2");

    let dropped = sidecar.call(
        5,
        "drop_stash",
        serde_json::json!({"repoPath": repo_path, "index": 0, "commitId": stash_id}),
    );
    assert_eq!(dropped["result"], serde_json::Value::Null);
    let stashes_after = sidecar.call(
        6,
        "list_stashes",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(stashes_after["result"], serde_json::json!([]));
}

#[test]
fn opening_a_repo_adds_it_to_recent_repos() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, _repo) = init_repo();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let recent = sidecar.call(2, "list_recent_repos", serde_json::json!({}));

    let paths = recent["result"].as_array().expect("recent repos array");
    // #230: under the repository's display path (`/private/var/…` for macOS's `/var/…`).
    let display = repo_service::worker::display_path(dir.path()).unwrap();
    assert!(paths.iter().any(|p| p == &display), "{paths:?}");
}

/// #1128: `config.toml`'s open tabs belong to the desktop app. The VSCode extension host keeps
/// each window's tabs itself, so the sidecar neither answers nor writes them.
#[test]
fn the_sidecar_leaves_the_desktop_apps_open_tabs_alone() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let config_file = config_dir.join("config.toml");
    let desktop = vec![config::OpenRepoEntry {
        path: "/repos/desktop".into(),
        workspace_id: None,
    }];
    config::set_open_repos_at(
        &config_file,
        &desktop,
        Some(std::path::Path::new("/repos/desktop")),
    )
    .unwrap();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let persist = sidecar.call(
        1,
        "persist_open_repos",
        serde_json::json!({
            "entries": [{"path": "/repos/vscode", "workspaceId": null}],
            "activePath": "/repos/vscode",
        }),
    );
    assert_eq!(
        persist["error"]["message"],
        "unknown method: persist_open_repos"
    );
    let listed = sidecar.call(2, "list_open_repos", serde_json::json!({}));
    assert_eq!(
        listed["error"]["message"],
        "unknown method: list_open_repos"
    );

    let (entries, active) = config::list_open_repos_at(&config_file).unwrap();
    let paths: Vec<_> = entries.iter().map(|entry| entry.path.clone()).collect();
    assert_eq!(paths, vec![std::path::PathBuf::from("/repos/desktop")]);
    assert_eq!(
        active.as_deref(),
        Some(std::path::Path::new("/repos/desktop"))
    );
}

#[test]
fn user_commands_round_trip_app_wide_and_per_repository() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let empty = sidecar.call(
        1,
        "list_user_commands",
        serde_json::json!({"repoPath": "/repos/a"}),
    );
    assert_eq!(
        empty["result"],
        serde_json::json!({"global": [], "repository": []})
    );

    let set = sidecar.call(
        2,
        "set_user_commands",
        serde_json::json!({"repoPath": null, "commands": [{
            "id": "",
            "name": " Show ",
            "commandLine": "git show ${shortCommit} -- ${paths}",
            "workingDirectory": "  ",
            "targets": ["File", "Commit", "File"],
            "confirm": true,
            "showOutput": false,
            "refresh": false,
        }]}),
    );
    let stored = set["result"].as_array().expect("stored commands").clone();
    assert_eq!(stored.len(), 1, "{set}");
    let id = stored[0]["id"].as_str().unwrap().to_string();
    assert!(!id.is_empty());
    assert_eq!(
        stored[0],
        serde_json::json!({
            "id": id,
            "name": "Show",
            "commandLine": "git show ${shortCommit} -- ${paths}",
            "workingDirectory": null,
            "targets": ["Commit", "File"],
            "confirm": true,
            "showOutput": false,
            "refresh": false,
            "variables": ["shortCommit", "paths"],
            "problem": null,
        })
    );

    let here = sidecar.call(
        3,
        "set_user_commands",
        serde_json::json!({"repoPath": "/repos/a", "commands": [{
            "id": "",
            "name": "Deploy",
            "commandLine": "deploy ${branch}",
            "workingDirectory": "${repo}/ops",
            "targets": ["Branch"],
            "confirm": false,
            "showOutput": true,
            "refresh": true,
        }]}),
    );
    assert_eq!(
        here["result"][0]["workingDirectory"], "${repo}/ops",
        "{here}"
    );
    assert_eq!(
        here["result"][0]["variables"],
        serde_json::json!(["repo", "branch"])
    );

    let listed = sidecar.call(
        4,
        "list_user_commands",
        serde_json::json!({"repoPath": "/repos/a"}),
    );
    assert_eq!(listed["result"]["global"], set["result"]);
    assert_eq!(listed["result"]["repository"], here["result"]);
    let elsewhere = sidecar.call(
        5,
        "list_user_commands",
        serde_json::json!({"repoPath": null}),
    );
    assert_eq!(elsewhere["result"]["repository"], serde_json::json!([]));

    let invalid = sidecar.call(
        6,
        "set_user_commands",
        serde_json::json!({"repoPath": null, "commands": [{
            "id": "",
            "name": "Bad",
            "commandLine": "echo ${nope}",
            "workingDirectory": null,
            "targets": [],
            "confirm": false,
            "showOutput": true,
            "refresh": true,
        }]}),
    );
    let message = invalid["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("Bad: Unknown variable ${nope}"),
        "{message}"
    );
}

#[test]
fn check_user_command_shows_the_split_arguments_and_the_program() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let checked = sidecar.call(
        1,
        "check_user_command",
        serde_json::json!({
            "commandLine": "browsitory-surely-missing-program \"${branch} notes\" ${commit}",
            "workingDirectory": null,
        }),
    );
    assert_eq!(
        checked["result"],
        serde_json::json!({
            "words": ["browsitory-surely-missing-program", "${branch} notes", "${commit}"],
            "program": "browsitory-surely-missing-program",
            "programPath": null,
            "variables": ["commit", "branch"],
        })
    );

    let in_repo = sidecar.call(
        2,
        "check_user_command",
        serde_json::json!({"commandLine": "${repo}/run.sh", "workingDirectory": "${path}"}),
    );
    assert_eq!(in_repo["result"]["program"], serde_json::Value::Null);
    assert_eq!(in_repo["result"]["programPath"], serde_json::Value::Null);
    assert_eq!(
        in_repo["result"]["variables"],
        serde_json::json!(["repo", "path"])
    );

    let invalid = sidecar.call(
        3,
        "check_user_command",
        serde_json::json!({"commandLine": "x --all=${paths}", "workingDirectory": null}),
    );
    assert_eq!(
        invalid["error"]["message"],
        "${paths} must be an argument of its own."
    );
}

#[cfg(unix)]
#[test]
fn check_user_command_finds_a_program_on_the_path() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    let checked = sidecar.call(
        1,
        "check_user_command",
        serde_json::json!({"commandLine": "sh -c true", "workingDirectory": null}),
    );
    let found = checked["result"]["programPath"]
        .as_str()
        .expect("sh is on PATH");
    assert!(std::path::Path::new(found).is_absolute(), "{found}");
    assert!(found.ends_with("/sh"), "{found}");
}

/// Stores `commands` (name, command line) app-wide and returns their ids.
#[cfg(unix)]
fn store_user_commands(
    sidecar: &mut Sidecar,
    repo_path: Option<&str>,
    commands: &[(&str, &str)],
) -> Vec<String> {
    let inputs: Vec<serde_json::Value> = commands
        .iter()
        .map(|(name, line)| {
            serde_json::json!({
                "id": "", "name": name, "commandLine": line, "workingDirectory": null,
                "targets": [], "confirm": false, "showOutput": true, "refresh": true,
            })
        })
        .collect();
    let stored = sidecar.call(
        900,
        "set_user_commands",
        serde_json::json!({"repoPath": repo_path, "commands": inputs}),
    );
    stored["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{stored}"))
        .iter()
        .map(|command| command["id"].as_str().unwrap().to_string())
        .collect()
}

#[cfg(unix)]
#[test]
fn run_user_command_runs_a_stored_command_with_the_selection() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a b.txt", "a\n");
    commit_all(&repo, "base");
    let head = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let global = store_user_commands(
        &mut sidecar,
        None,
        &[
            (
                "Show",
                "sh -c 'printf \"<%s>\" \"$@\"; pwd' sh ${shortCommit} ${paths}",
            ),
            ("Needs branch", "echo ${branch}"),
            ("Missing", "browsitory-surely-missing-program"),
        ],
    );
    let here = store_user_commands(
        &mut sidecar,
        Some(&repo_path),
        &[("Fail", "sh -c 'echo nope >&2; exit 3'")],
    );

    let ran = sidecar.call(
        2,
        "run_user_command",
        serde_json::json!({
            "repoPath": repo_path, "commandId": global[0], "runId": "run-1",
            "context": {"commitId": head, "branch": null, "refName": null, "paths": ["a b.txt"]},
        }),
    );
    let root = dir.path().canonicalize().unwrap();
    assert_eq!(
        ran["result"],
        serde_json::json!({
            "exitCode": 0,
            "success": true,
            "timedOut": false,
            "cancelled": false,
            "output": format!(
                "<{}><{}>{}\n",
                &head[..7],
                root.join("a b.txt").display(),
                root.display()
            ),
        }),
        "{ran}"
    );

    let failed = sidecar.call(
        3,
        "run_user_command",
        serde_json::json!({
            "repoPath": repo_path, "commandId": here[0], "runId": "run-2",
            "context": {"commitId": null, "branch": null, "refName": null, "paths": []},
        }),
    );
    assert_eq!(failed["result"]["success"], false, "{failed}");
    assert_eq!(failed["result"]["exitCode"], 3);
    assert_eq!(failed["result"]["output"], "nope\n");

    let missing_value = sidecar.call(
        4,
        "run_user_command",
        serde_json::json!({
            "repoPath": repo_path, "commandId": global[1], "runId": "run-3",
            "context": {"commitId": null, "branch": null, "refName": null, "paths": []},
        }),
    );
    assert_eq!(
        missing_value["error"]["message"],
        "This command needs ${branch}, which isn't available here."
    );

    let missing_program = sidecar.call(
        5,
        "run_user_command",
        serde_json::json!({
            "repoPath": repo_path, "commandId": global[2], "runId": "run-4",
            "context": {"commitId": null, "branch": null, "refName": null, "paths": []},
        }),
    );
    assert!(
        missing_program["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Couldn't find the program 'browsitory-surely-missing-program'."),
        "{missing_program}"
    );

    let unknown = sidecar.call(
        6,
        "run_user_command",
        serde_json::json!({
            "repoPath": repo_path, "commandId": "no-such-id", "runId": "run-5",
            "context": {"commitId": null, "branch": null, "refName": null, "paths": []},
        }),
    );
    assert_eq!(
        unknown["error"]["message"],
        "This command doesn't exist any more."
    );

    let outside = sidecar.call(
        7,
        "run_user_command",
        serde_json::json!({
            "repoPath": repo_path, "commandId": global[0], "runId": "run-6",
            "context": {"commitId": head, "branch": null, "refName": null, "paths": ["../x"]},
        }),
    );
    assert_eq!(
        outside["error"]["message"],
        "The path ../x isn't a path in the work tree."
    );

    // Each run that started is an operation log entry (#894), with the program it ran; those
    // refused before they start (a value missing, gone, a path outside) are not.
    let log = sidecar.call(
        8,
        "list_operations",
        serde_json::json!({"repoPath": repo_path, "before": null, "limit": 10}),
    );
    let entries = log["result"]["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 3, "{log}");
    assert!(entries.iter().all(|entry| entry["name"] == "Run command"));
    assert_eq!(entries[2]["target"], "Show");
    assert_eq!(entries[2]["outcome"], "Succeeded");
    // Run again (#890): the command by id, on the selection it ran on.
    assert_eq!(
        entries[2]["rerun"],
        serde_json::json!({
            "kind": "UserCommand",
            "commandId": global[0],
            "context": {"commitId": head, "branch": null, "refName": null, "paths": ["a b.txt"]},
        })
    );
    assert_eq!(entries[2]["runs"][0]["output"], ran["result"]["output"]);
    assert!(entries[2]["runs"][0]["program"]
        .as_str()
        .unwrap()
        .ends_with("sh"));
    assert_eq!(entries[1]["target"], "Fail");
    assert_eq!(entries[1]["outcome"], "Failed");
    assert_eq!(entries[1]["message"], "Exited with code 3.");
    assert_eq!(entries[1]["runs"][0]["output"], "nope\n");
    assert_eq!(entries[0]["target"], "Missing");
    assert_eq!(entries[0]["outcome"], "Failed");
    assert!(entries[0]["message"]
        .as_str()
        .unwrap()
        .starts_with("Couldn't find the program"));
}

#[cfg(unix)]
#[test]
fn cancel_user_command_stops_a_running_command() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let ids = store_user_commands(&mut sidecar, None, &[("Slow", "sleep 30")]);

    let started = Instant::now();
    sidecar.send(
        2,
        "run_user_command",
        serde_json::json!({
            "repoPath": repo_path, "commandId": ids[0], "runId": "slow-run",
            "context": {"commitId": null, "branch": null, "refName": null, "paths": []},
        }),
    );
    std::thread::sleep(Duration::from_millis(500));
    // The repository stays usable while the command runs.
    let status = sidecar.call(3, "get_status", serde_json::json!({"repoPath": repo_path}));
    assert!(status["error"].is_null(), "{status}");
    sidecar.send(
        4,
        "cancel_user_command",
        serde_json::json!({"runId": "slow-run"}),
    );
    let mut answers = [sidecar.read_response(), sidecar.read_response()];
    answers.sort_by_key(|answer| answer["id"].as_u64());
    assert_eq!(answers[0]["id"], 2);
    assert_eq!(
        answers[0]["result"],
        serde_json::json!({
            "exitCode": null, "success": false, "timedOut": false, "cancelled": true, "output": "",
        }),
        "{}",
        answers[0]
    );
    assert_eq!(answers[1]["result"], serde_json::Value::Null);
    assert!(started.elapsed() < Duration::from_secs(15));

    // Cancelling a run that already ended (or never existed) is no error.
    let late = sidecar.call(
        5,
        "cancel_user_command",
        serde_json::json!({"runId": "slow-run"}),
    );
    assert_eq!(late["result"], serde_json::Value::Null);

    // The stopped run is logged as cancelled (#894).
    let log = sidecar.call(
        6,
        "list_operations",
        serde_json::json!({"repoPath": repo_path, "before": null, "limit": 10}),
    );
    let entries = log["result"]["entries"].as_array().expect("entries");
    let run = entries
        .iter()
        .find(|entry| entry["name"] == "Run command")
        .unwrap_or_else(|| panic!("{log}"));
    assert_eq!(run["target"], "Slow");
    assert_eq!(run["outcome"], "Cancelled");
}

#[test]
fn set_and_list_repo_aliases_round_trip() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let empty = sidecar.call(1, "list_repo_aliases", serde_json::json!({}));
    assert_eq!(empty["result"], serde_json::json!([]));
    let set = sidecar.call(
        2,
        "set_repo_alias",
        serde_json::json!({"repoPath": "/repos/a", "alias": " app (review) "}),
    );
    assert_eq!(set["result"], serde_json::Value::Null, "{set}");
    let listed = sidecar.call(3, "list_repo_aliases", serde_json::json!({}));
    assert_eq!(
        listed["result"],
        serde_json::json!([{"repoPath": "/repos/a", "alias": "app (review)"}])
    );

    let cleared = sidecar.call(
        4,
        "set_repo_alias",
        serde_json::json!({"repoPath": "/repos/a", "alias": null}),
    );
    assert_eq!(cleared["result"], serde_json::Value::Null, "{cleared}");
    let after = sidecar.call(5, "list_repo_aliases", serde_json::json!({}));
    assert_eq!(after["result"], serde_json::json!([]));
}

#[test]
fn scan_repos_in_root_finds_a_nested_repo() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let root = tempfile::TempDir::new().expect("create root dir");
    let (repo_dir, _repo) = init_repo();
    std::fs::rename(repo_dir.path(), root.path().join("nested")).expect("move repo into root");
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let scanned = sidecar.call(
        1,
        "scan_repos_in_root",
        serde_json::json!({"root": root.path().to_str().unwrap()}),
    );

    let paths = scanned["result"].as_array().expect("scanned repos array");
    assert_eq!(paths.len(), 1);
}

#[test]
fn save_update_delete_workspace_round_trip() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let saved = sidecar.call(
        1,
        "save_workspace",
        serde_json::json!({"name": "Suite", "root": "/repos/suite", "members": ["/repos/suite/api"]}),
    );
    let id = saved["result"].as_str().expect("workspace id").to_string();

    let listed = sidecar.call(2, "list_workspaces", serde_json::json!({}));
    assert_eq!(listed["result"][0]["id"], id);
    assert_eq!(listed["result"][0]["rootPath"], "/repos/suite");

    let updated = sidecar.call(
        3,
        "update_workspace",
        serde_json::json!({"id": id, "name": "Suite Renamed", "members": ["/repos/suite/web"]}),
    );
    assert_eq!(updated["result"], serde_json::Value::Null);
    let listed_after_update = sidecar.call(4, "list_workspaces", serde_json::json!({}));
    assert_eq!(listed_after_update["result"][0]["name"], "Suite Renamed");

    let deleted = sidecar.call(5, "delete_workspace", serde_json::json!({"id": id}));
    assert_eq!(deleted["result"], serde_json::Value::Null);
    let listed_after_delete = sidecar.call(6, "list_workspaces", serde_json::json!({}));
    assert_eq!(listed_after_delete["result"], serde_json::json!([]));
}

#[test]
fn graph_branch_selection_round_trips() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, _repo) = init_repo();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let before = sidecar.call(
        1,
        "get_graph_branch_selection",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(before["result"], serde_json::Value::Null);

    let set = sidecar.call(
        2,
        "set_graph_branch_selection",
        serde_json::json!({"repoPath": repo_path, "local": ["main", "feature"]}),
    );
    assert_eq!(set["result"], serde_json::Value::Null);

    let after = sidecar.call(
        3,
        "get_graph_branch_selection",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after["result"], serde_json::json!(["main", "feature"]));

    // #402: clearing goes back to "nothing saved" (`null`), not to an empty list.
    let cleared = sidecar.call(
        4,
        "clear_graph_branch_selection",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(cleared["result"], serde_json::Value::Null);
    let after_clear = sidecar.call(
        5,
        "get_graph_branch_selection",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after_clear["result"], serde_json::Value::Null);
}

#[test]
fn graph_remote_branch_selection_round_trips() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, _repo) = init_repo();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let before = sidecar.call(
        1,
        "get_graph_remote_branch_selection",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(before["result"], serde_json::Value::Null);

    let set = sidecar.call(
        2,
        "set_graph_remote_branch_selection",
        serde_json::json!({"repoPath": repo_path, "remote": ["origin/main"]}),
    );
    assert_eq!(set["result"], serde_json::Value::Null);

    let after = sidecar.call(
        3,
        "get_graph_remote_branch_selection",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after["result"], serde_json::json!(["origin/main"]));

    // #402: clearing goes back to "nothing saved" (`null`), not to an empty list.
    let cleared = sidecar.call(
        4,
        "clear_graph_remote_branch_selection",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(cleared["result"], serde_json::Value::Null);
    let after_clear = sidecar.call(
        5,
        "get_graph_remote_branch_selection",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after_clear["result"], serde_json::Value::Null);
}

#[test]
fn graph_collapse_merges_round_trips() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, _repo) = init_repo();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    let params = serde_json::json!({"repoPath": repo_path});

    let before = sidecar.call(1, "get_graph_collapse_merges", params.clone());
    let set = sidecar.call(
        2,
        "set_graph_collapse_merges",
        serde_json::json!({"repoPath": repo_path, "collapse": true}),
    );
    let after = sidecar.call(3, "get_graph_collapse_merges", params);

    assert_eq!(before["result"], false, "{before}");
    assert_eq!(set["result"], serde_json::Value::Null);
    assert_eq!(after["result"], true, "{after}");
}

#[test]
fn a_collapsed_merge_expands_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello");
    commit_all(&repo, "initial commit");
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    let tree = base.tree().unwrap();
    let sig = repo.signature().unwrap();
    let side_id = repo
        .commit(None, &sig, &sig, "side work", &tree, &[&base])
        .unwrap();
    let side = repo.find_commit(side_id).unwrap();
    let merge = repo
        .commit(Some("HEAD"), &sig, &sig, "merge", &tree, &[&base, &side])
        .unwrap()
        .to_string();
    let side_id = side_id.to_string();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let collapsed = serde_json::json!({"local": null, "remote": [], "firstParent": true});

    let graph = sidecar.call(
        2,
        "get_commit_graph",
        serde_json::json!({"repoPath": repo_path, "limit": 10, "selection": collapsed}),
    );
    let merged = sidecar.call(
        3,
        "get_merged_commits",
        serde_json::json!({"repoPath": repo_path, "mergeId": merge, "limit": 10}),
    );
    let located = sidecar.call(
        4,
        "locate_commit",
        serde_json::json!({"repoPath": repo_path, "revision": side_id, "selection": collapsed}),
    );

    assert_eq!(graph["result"]["commits"][0]["mergedCount"], 1, "{graph}");
    assert!(
        graph["result"]["commits"][1].get("mergedCount").is_none(),
        "{graph}"
    );
    assert_eq!(merged["result"][0]["id"], side_id.as_str(), "{merged}");
    assert_eq!(
        located["result"]["merge"],
        serde_json::json!({"mergeId": merge, "mergePosition": 0, "offset": 0}),
        "{located}"
    );
}

#[test]
fn commit_stats_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "one\ntwo\n");
    commit_all(&repo, "initial commit");
    let head = repo.head().unwrap().target().unwrap().to_string();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let stats = sidecar.call(
        2,
        "get_commit_stats",
        serde_json::json!({"repoPath": repo_path, "commitIds": [head], "withFiles": true}),
    );

    assert_eq!(
        stats["result"],
        serde_json::json!([{
            "commitId": head,
            "stats": {
                "filesChanged": 1,
                "insertions": 2,
                "deletions": 0,
                "files": [{
                    "path": "file.txt",
                    "oldPath": null,
                    "insertions": 2,
                    "deletions": 0,
                    "binary": false
                }],
            },
        }]),
        "{stats}"
    );
}

#[test]
fn commit_details_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "one\n");
    commit_all(&repo, "initial commit");
    let head = repo.head().unwrap();
    let id = head.target().unwrap().to_string();
    let branch = head.shorthand().unwrap().to_string();
    let commit = repo.find_commit(head.target().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.note(
        &signature,
        &signature,
        None,
        commit.id(),
        "Reviewed\n",
        false,
    )
    .unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let details = sidecar.call(
        2,
        "get_commit_details",
        serde_json::json!({"repoPath": repo_path, "commitId": id}),
    );

    let person = serde_json::json!({
        "name": commit.author().name().unwrap(),
        "email": commit.author().email().unwrap(),
        "timestamp": commit.author().when().seconds(),
    });
    assert_eq!(
        details["result"],
        serde_json::json!({
            "author": person,
            "committer": person,
            "branches": [branch],
            "remoteBranches": [],
            "tags": [],
            "complete": true,
            "notes": [{"notesRef": "refs/notes/commits", "message": "Reviewed"}],
            "describe": null,
            "describeComplete": true,
        }),
        "{details}"
    );
}

#[test]
fn stage_commit_and_get_commit_files_round_trip_through_the_sidecar() {
    let (dir, _repo) = init_repo();
    write_file(dir.path(), "new.txt", "hello");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let staged = sidecar.call(
        2,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "new.txt"}),
    );
    assert_eq!(staged["result"], serde_json::Value::Null);

    let committed = sidecar.call(
        3,
        "commit",
        serde_json::json!({"repoPath": repo_path, "message": "add new.txt"}),
    );
    assert_eq!(committed["result"]["kind"], "Committed");
    let commit_id = committed["result"]["commitId"]
        .as_str()
        .expect("commit id")
        .to_string();
    assert_eq!(commit_id.len(), 40);

    let files = sidecar.call(
        4,
        "get_commit_files",
        serde_json::json!({"repoPath": repo_path, "commitId": commit_id}),
    );
    assert_eq!(
        files["result"],
        serde_json::json!({
            "files": [{"path": "new.txt", "oldPath": null}],
            "renamesSkipped": false
        })
    );

    let message = sidecar.call(
        6,
        "get_commit_message",
        serde_json::json!({"repoPath": repo_path, "commitId": commit_id}),
    );
    assert_eq!(message["result"], serde_json::json!("add new.txt\n"));

    let signature = sidecar.call(
        7,
        "get_commit_signature",
        serde_json::json!({"repoPath": repo_path, "commitId": commit_id}),
    );
    assert_eq!(
        signature["result"],
        serde_json::json!({
            "status": "unsigned", "format": null, "signer": null, "key": null, "detail": null
        })
    );

    let unstaged = sidecar.call(
        5,
        "unstage_file",
        serde_json::json!({"repoPath": repo_path, "path": "new.txt"}),
    );
    assert_eq!(unstaged["result"], serde_json::Value::Null);
}

/// #527: a file the operating system won't let the worker read answers `PermissionDenied` in
/// the error's `data`. Skipped where the permission bits don't bind (running as root).
#[cfg(unix)]
#[test]
fn an_unreadable_file_answers_permission_denied_through_the_sidecar() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, _repo) = init_repo();
    write_file(dir.path(), "secret.txt", "hello");
    let path = dir.path().join("secret.txt");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&path).is_ok() {
        return;
    }
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let staged = sidecar.call(
        2,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "secret.txt"}),
    );
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

    assert_eq!(
        staged["error"]["data"]["kind"], "PermissionDenied",
        "{staged}"
    );
    assert_eq!(
        staged["error"]["data"]["message"],
        staged["error"]["message"]
    );
}

#[test]
fn stage_unstage_and_discard_hunk_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "tracked.txt", "line one\nline two\n");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "tracked.txt", "line one changed\nline two\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let diff = sidecar.call(
        2,
        "get_working_diff",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt", "staged": false, "opts": {"ignoreWhitespace": false, "contextLines": 3, "algorithm": "Default"}}),
    );
    let hunk = &diff["result"][0];
    let old_start = hunk["oldStart"].as_u64().unwrap();
    let new_start = hunk["newStart"].as_u64().unwrap();
    let shown: Vec<serde_json::Value> = hunk["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["content"].clone())
        .collect();

    // #1494: a hunk that no longer reads as shown is refused.
    let stale = sidecar.call(
        30,
        "stage_hunk",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt", "oldStart": old_start, "newStart": new_start, "contextLines": 3, "algorithm": "Default", "expectedLines": ["something else\n"]}),
    );
    assert!(
        stale["error"].to_string().contains("hunk not found"),
        "{stale}"
    );

    let staged = sidecar.call(
        3,
        "stage_hunk",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt", "oldStart": old_start, "newStart": new_start, "contextLines": 3, "algorithm": "Default", "expectedLines": shown}),
    );
    assert_eq!(staged["result"], serde_json::Value::Null);

    let status = sidecar.call(4, "get_status", serde_json::json!({"repoPath": repo_path}));
    assert!(status["result"][0]["staged"].as_bool().unwrap());

    let unstaged = sidecar.call(
        5,
        "unstage_hunk",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt", "oldStart": old_start, "newStart": new_start, "contextLines": 3, "algorithm": "Default", "expectedLines": shown}),
    );
    assert_eq!(unstaged["result"], serde_json::Value::Null);

    let discarded = sidecar.call(
        6,
        "discard_hunk",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt", "oldStart": old_start, "newStart": new_start, "contextLines": 3, "algorithm": "Default", "expectedLines": shown}),
    );
    assert_eq!(discarded["result"], serde_json::Value::Null);
    let on_disk = std::fs::read_to_string(dir.path().join("tracked.txt")).unwrap();
    assert_eq!(on_disk.replace("\r\n", "\n"), "line one\nline two\n");
}

/// #1261: "Edit staged version…" reads the staged text and saves a new one over the sidecar.
#[test]
fn read_and_write_staged_text_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "tracked.txt", "line one\n");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "tracked.txt", "work tree\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let read = sidecar.call(
        2,
        "read_staged_text",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt"}),
    );
    assert_eq!(read["result"], "line one\n");
    let written = sidecar.call(
        3,
        "write_staged_text",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt", "expected": "line one\n", "text": "line ONE\n"}),
    );
    assert_eq!(written["result"], serde_json::Value::Null);
    let again = sidecar.call(
        4,
        "read_staged_text",
        serde_json::json!({"repoPath": repo_path, "path": "tracked.txt"}),
    );
    assert_eq!(again["result"], "line ONE\n");
    let on_disk = std::fs::read_to_string(dir.path().join("tracked.txt")).unwrap();
    assert_eq!(on_disk, "work tree\n");
}

/// #1321, #1320: a working-tree hunk read as a patch, then its added line stashed.
#[test]
fn copy_a_hunk_and_stash_its_lines_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "1\n2\n3\n");
    commit_all(&repo, "initial commit");
    write_file(dir.path(), "f.txt", "1\nA\n2\n3\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let patch = sidecar.call(
        2,
        "get_patch",
        serde_json::json!({"repoPath": repo_path, "source": {
            "kind": "WorkingHunk", "path": "f.txt", "staged": false, "oldStart": 1,
            "newStart": 1, "contextLines": 3, "algorithm": "Default"
        }}),
    );
    // "diff --git a/f.txt b/f.txt\nindex 0000000..0000000 100644\n--- a/f.txt\n+++ b/f.txt\n
    // @@ -1,3 +1,4 @@\n 1\n+A\n 2\n 3\n"
    assert_eq!(
        patch["result"]["base64"],
        "ZGlmZiAtLWdpdCBhL2YudHh0IGIvZi50eHQKaW5kZXggMDAwMDAwMC4uMDAwMDAwMCAxMDA2NDQKLS0tIGEvZi50eHQK\
         KysrIGIvZi50eHQKQEAgLTEsMyArMSw0IEBACiAxCitBCiAyCiAzCg=="
    );

    let stashed = sidecar.call(
        3,
        "stash_lines",
        serde_json::json!({"repoPath": repo_path, "path": "f.txt", "oldStart": 1, "newStart": 1,
            "contextLines": 3, "algorithm": "Default", "lineIndices": [1],
            "expectedLines": ["1\n", "A\n", "2\n", "3\n"], "message": "just A"}),
    );
    assert_eq!(stashed["result"], serde_json::Value::Null, "{stashed}");
    let on_disk = std::fs::read_to_string(dir.path().join("f.txt")).unwrap();
    assert_eq!(on_disk, "1\n2\n3\n");
    let stashes = sidecar.call(
        4,
        "list_stashes",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(stashes["result"].as_array().map(Vec::len), Some(1));
}

#[test]
fn branch_lifecycle_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let created = sidecar.call(
        2,
        "create_branch",
        serde_json::json!({"repoPath": repo_path, "name": "feature", "startPoint": "HEAD"}),
    );
    assert_eq!(created["result"], serde_json::Value::Null);

    let branches = sidecar.call(
        3,
        "list_branches",
        serde_json::json!({"repoPath": repo_path}),
    );
    let list = branches["result"].as_array().expect("branch list");
    assert_eq!(list.len(), 2);
    let feature = list
        .iter()
        .find(|b| b["name"] == "feature")
        .expect("feature branch");
    assert_eq!(feature["isCurrent"], true);

    let initial_name = list
        .iter()
        .find(|b| b["name"] != "feature")
        .expect("initial branch")["name"]
        .as_str()
        .unwrap()
        .to_string();
    sidecar.call(
        4,
        "switch_branch",
        serde_json::json!({"repoPath": repo_path, "name": initial_name}),
    );

    let renamed = sidecar.call(
        5,
        "rename_branch",
        serde_json::json!({"repoPath": repo_path, "oldName": "feature", "newName": "renamed"}),
    );
    assert_eq!(renamed["result"], serde_json::Value::Null);

    let deleted = sidecar.call(
        6,
        "delete_branch",
        serde_json::json!({"repoPath": repo_path, "name": "renamed", "force": true}),
    );
    assert_eq!(deleted["result"], serde_json::Value::Null);

    let final_branches = sidecar.call(
        7,
        "list_branches",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(final_branches["result"].as_array().unwrap().len(), 1);
}

#[test]
fn worktree_lifecycle_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let linked = dir.path().join("feature-tree");
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let created = sidecar.call(
        2,
        "create_worktree",
        serde_json::json!({
            "repoPath": repo_path,
            "name": "feature-tree",
            "path": linked.to_str().unwrap(),
            "branch": "feature",
            "startPoint": "HEAD",
        }),
    );
    assert_eq!(created["result"], serde_json::Value::Null);

    let listed = sidecar.call(
        3,
        "list_worktrees",
        serde_json::json!({"repoPath": repo_path}),
    );
    let worktrees = listed["result"].as_array().expect("worktree list");
    assert!(worktrees
        .iter()
        .any(|w| w["name"] == "feature-tree" && w["isMain"] == false));

    let removed = sidecar.call(
        4,
        "remove_worktree",
        serde_json::json!({"repoPath": repo_path, "name": "feature-tree"}),
    );
    assert_eq!(removed["result"], serde_json::Value::Null);
    assert!(!linked.exists());

    let pruned = sidecar.call(
        5,
        "prune_worktrees",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(pruned["result"], serde_json::Value::Null);
}

#[test]
fn submodule_lifecycle_round_trips_through_the_sidecar() {
    let parent_dir = tempfile::TempDir::new().expect("create parent dir");
    let child_dir = tempfile::TempDir::new().expect("create child dir");
    let child = git2::Repository::init(child_dir.path()).expect("init child repo");
    {
        let mut config = child.config().unwrap();
        config.set_str("user.name", "Test User").unwrap();
        config.set_str("user.email", "test@example.com").unwrap();
    }
    write_file(child_dir.path(), "child.txt", "hello");
    commit_all(&child, "child commit");

    let parent = git2::Repository::init(parent_dir.path()).expect("init parent repo");
    {
        let mut config = parent.config().unwrap();
        config.set_str("user.name", "Test User").unwrap();
        config.set_str("user.email", "test@example.com").unwrap();
    }
    let mut submodule = parent
        .submodule(
            child_dir.path().to_str().unwrap(),
            std::path::Path::new("deps/child"),
            true,
        )
        .expect("configure submodule");
    submodule.clone(None).expect("clone submodule");
    submodule.add_to_index(true).expect("stage submodule");
    submodule.add_finalize().expect("finalize submodule");
    drop(submodule);
    commit_all(&parent, "add submodule");
    drop(parent);

    let checkout_dir = tempfile::TempDir::new().expect("create checkout dir");
    git2::Repository::clone(parent_dir.path().to_str().unwrap(), checkout_dir.path())
        .expect("clone parent");
    let repo_path = checkout_dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let before = sidecar.call(
        2,
        "list_submodules",
        serde_json::json!({"repoPath": repo_path}),
    );
    let list = before["result"].as_array().expect("submodule list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["path"], "deps/child");
    assert_eq!(list[0]["initialized"], false);

    let inited = sidecar.call(
        3,
        "init_submodule",
        serde_json::json!({"repoPath": repo_path, "path": "deps/child"}),
    );
    assert_eq!(inited["result"], serde_json::Value::Null);

    let updated = sidecar.call(
        4,
        "update_submodule",
        serde_json::json!({"repoPath": repo_path, "path": "deps/child", "recursive": false}),
    );
    assert_eq!(updated["result"], serde_json::Value::Null);

    let after = sidecar.call(
        5,
        "list_submodules",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after["result"][0]["initialized"], true);
}

/// #1258, #1262: Add submodule, then the Submodules section's Sync, Initialize all and Update
/// all, with their parameters as the webview sends them.
#[test]
fn submodule_add_and_section_actions_through_the_sidecar() {
    let (child_dir, child) = init_repo();
    write_file(child_dir.path(), "child.txt", "hello");
    commit_all(&child, "child commit");
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "base");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_allowing_file_transport();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let added = sidecar.call(
        2,
        "add_submodule",
        serde_json::json!({
            "repoPath": repo_path,
            "url": child_dir.path().to_str().unwrap(),
            "path": "deps/child",
            "branch": null,
        }),
    );
    assert!(added.get("error").is_none(), "{added}");
    assert_eq!(added["result"], false, "{added}");
    for (id, method) in [
        (3, "sync_submodules"),
        (4, "init_all_submodules"),
        (5, "update_all_submodules"),
    ] {
        let reply = sidecar.call(
            id,
            method,
            serde_json::json!({"repoPath": repo_path, "recursive": true}),
        );
        assert!(reply.get("error").is_none(), "{method}: {reply}");
        assert_eq!(
            reply["result"],
            serde_json::Value::Null,
            "{method}: {reply}"
        );
    }

    let after = sidecar.call(
        6,
        "list_submodules",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after["result"][0]["path"], "deps/child");
    assert_eq!(after["result"][0]["initialized"], true);
}

/// #1287: Add submodule takes the token typed for it; a server that never asked for it (a local
/// path here) leaves nothing to save, so the reply is `false`.
#[test]
fn submodule_add_takes_a_typed_token_through_the_sidecar() {
    let (child_dir, child) = init_repo();
    write_file(child_dir.path(), "child.txt", "hello");
    commit_all(&child, "child commit");
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "base");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_allowing_file_transport();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let added = sidecar.call(
        2,
        "add_submodule",
        serde_json::json!({
            "repoPath": repo_path,
            "url": child_dir.path().to_str().unwrap(),
            "path": "child",
            "branch": null,
            "https": {"username": "alice", "token": "tok"},
        }),
    );

    assert!(added.get("error").is_none(), "{added}");
    assert_eq!(added["result"], false, "{added}");
    assert!(dir.path().join("child/child.txt").exists());
}

#[test]
fn reflog_lists_and_restores_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "first commit");
    write_file(dir.path(), "file.txt", "v2");
    commit_all(&repo, "second commit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let refs = sidecar.call(
        2,
        "list_reflog_refs",
        serde_json::json!({"repoPath": repo_path}),
    );
    let refs_list = refs["result"].as_array().expect("reflog refs");
    assert!(refs_list.iter().any(|r| r == "HEAD"));

    let entries = sidecar.call(
        3,
        "get_reflog",
        serde_json::json!({"repoPath": repo_path, "reference": "HEAD", "limit": 10}),
    );
    let entries_list = entries["result"].as_array().expect("reflog entries");
    assert_eq!(entries_list[0]["summary"], "second commit");
    let first_commit_id = entries_list[1]["newId"].as_str().unwrap().to_string();

    let restored = sidecar.call(
        4,
        "restore_reflog_entry",
        serde_json::json!({"repoPath": repo_path, "reference": "HEAD", "newId": first_commit_id}),
    );
    assert_eq!(restored["result"], serde_json::Value::Null);
}

/// #1352, #1347: a note set, read and removed, and a remote's forge page, over the sidecar.
#[test]
fn notes_and_a_remotes_page_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    repo.remote("origin", "ssh://git@gitlab.com/group/sub/app.git")
        .unwrap();
    let id = repo.head().unwrap().target().unwrap().to_string();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let set = sidecar.call(
        2,
        "set_note",
        serde_json::json!({"repoPath": repo_path, "commitId": id, "message": "Deployed\n"}),
    );
    assert_eq!(set["result"], serde_json::Value::Null, "{set}");
    let note = sidecar.call(
        3,
        "get_note",
        serde_json::json!({"repoPath": repo_path, "commitId": id}),
    );
    assert_eq!(
        note["result"],
        serde_json::json!({"notesRef": "refs/notes/commits", "message": "Deployed"})
    );
    let removed = sidecar.call(
        4,
        "set_note",
        serde_json::json!({"repoPath": repo_path, "commitId": id, "message": null}),
    );
    assert_eq!(removed["result"], serde_json::Value::Null, "{removed}");
    let none = sidecar.call(
        5,
        "get_note",
        serde_json::json!({"repoPath": repo_path, "commitId": id}),
    );
    assert_eq!(none["result"]["message"], serde_json::Value::Null);

    let remotes = sidecar.call(
        6,
        "list_remotes",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        remotes["result"][0]["web"],
        serde_json::json!({"provider": "GitLab", "url": "https://gitlab.com/group/sub/app"})
    );
}

#[test]
fn commit_and_pick_options_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    // `side` adds side.txt on the first commit.
    let side = {
        let base = repo.head().unwrap().peel_to_commit().unwrap();
        let mut builder = repo.treebuilder(Some(&base.tree().unwrap())).unwrap();
        builder
            .insert("side.txt", repo.blob(b"side\n").unwrap(), 0o100644)
            .unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        let signature = repo.signature().unwrap();
        repo.commit(
            Some("refs/heads/side"),
            &signature,
            &signature,
            "side",
            &tree,
            &[&base],
        )
        .unwrap()
        .to_string()
    };
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let head_message = || {
        let repo = git2::Repository::open(dir.path()).unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        head.message().unwrap().to_string()
    };

    // #1349: an unchanged tree only with allowEmpty; `all` stages the tracked change.
    let refused = sidecar.call(
        2,
        "commit",
        serde_json::json!({"repoPath": repo_path, "message": "nothing"}),
    );
    assert_eq!(
        refused["error"]["message"], "Nothing to commit, working tree clean.",
        "{refused}"
    );
    let empty = sidecar.call(
        3,
        "commit",
        serde_json::json!({"repoPath": repo_path, "message": "mark", "allowEmpty": true}),
    );
    assert_eq!(empty["result"]["kind"], "Committed", "{empty}");
    write_file(dir.path(), "file.txt", "v2");
    let all = sidecar.call(
        4,
        "commit",
        serde_json::json!({"repoPath": repo_path, "message": "all", "all": true}),
    );
    assert_eq!(all["result"]["kind"], "Committed", "{all}");
    assert_eq!(head_message(), "all\n");

    // #1350: recordOrigin and a pick without committing.
    let staged = sidecar.call(
        5,
        "apply_without_commit",
        serde_json::json!({
            "repoPath": repo_path,
            "kind": "CherryPick",
            "commitIds": [side],
            "recordOrigin": true,
        }),
    );
    assert_eq!(
        staged["result"],
        serde_json::json!({"kind": "Staged"}),
        "{staged}"
    );
    let message = sidecar.call(
        6,
        "get_merge_message",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        message["result"],
        format!("side\n\n(cherry picked from commit {side})\n")
    );
    git_reset_hard(dir.path());
    let picked = sidecar.call(
        7,
        "cherry_pick",
        serde_json::json!({"repoPath": repo_path, "commitId": side, "recordOrigin": true}),
    );
    assert_eq!(picked["result"]["kind"], "Committed", "{picked}");
    assert_eq!(
        head_message(),
        format!("side\n\n(cherry picked from commit {side})\n")
    );
}

/// Drops the staged pick and its MERGE_MSG, as `git reset --hard` does.
fn git_reset_hard(dir: &std::path::Path) {
    let repo = git2::Repository::open(dir).unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.reset(head.as_object(), git2::ResetType::Hard, None)
        .unwrap();
    let _ = std::fs::remove_file(repo.path().join("MERGE_MSG"));
}

#[test]
fn remote_lifecycle_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    repo.remote("origin", "https://example.com/owner/repo.git")
        .unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let remotes = sidecar.call(
        2,
        "list_remotes",
        serde_json::json!({"repoPath": repo_path}),
    );
    let list = remotes["result"].as_array().expect("remote list");
    assert_eq!(list[0]["name"], "origin");
    assert_eq!(list[0]["fetchUrl"], "https://example.com/owner/repo.git");
    assert_eq!(list[0]["authMode"], serde_json::Value::Null);

    let renamed = sidecar.call(
        3,
        "rename_remote",
        serde_json::json!({"repoPath": repo_path, "oldName": "origin", "newName": "upstream"}),
    );
    assert_eq!(renamed["result"], serde_json::Value::Null);

    let updated = sidecar.call(
        4,
        "update_remote_urls",
        serde_json::json!({"repoPath": repo_path, "name": "upstream", "fetchUrl": "https://example.com/owner/repo2.git", "pushUrl": null}),
    );
    assert_eq!(updated["result"], serde_json::Value::Null);

    let auth_set = sidecar.call(
        5,
        "set_remote_auth_mode",
        serde_json::json!({"repoPath": repo_path, "remoteName": "upstream", "mode": "HttpsToken", "username": "alice"}),
    );
    assert_eq!(auth_set["result"], serde_json::Value::Null);

    let remotes_after = sidecar.call(
        6,
        "list_remotes",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(remotes_after["result"][0]["authMode"], "HttpsToken");
    assert_eq!(remotes_after["result"][0]["authUsername"], "alice");

    // #1031: an SSH-agent remote has no credential for Forget to delete; asking touches no store.
    let ssh = sidecar.call(
        60,
        "set_remote_auth_mode",
        serde_json::json!({"repoPath": repo_path, "remoteName": "upstream", "mode": "SshAgent", "username": null}),
    );
    assert_eq!(ssh["result"], serde_json::Value::Null);
    let has_credential = sidecar.call(
        61,
        "has_https_credential",
        serde_json::json!({"repoPath": repo_path, "remoteName": "upstream"}),
    );
    assert_eq!(has_credential["result"], false);

    let removed = sidecar.call(
        7,
        "remove_remote",
        serde_json::json!({"repoPath": repo_path, "name": "upstream", "clearUpstreams": true}),
    );
    assert_eq!(removed["result"], serde_json::Value::Null);
    let remotes_final = sidecar.call(
        8,
        "list_remotes",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(remotes_final["result"], serde_json::json!([]));
}

#[test]
fn add_remote_https_credential_and_current_upstream_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let added = sidecar.call(
        2,
        "add_remote",
        serde_json::json!({"repoPath": repo_path, "name": "origin", "fetchUrl": "https://example.com/owner/repo.git", "pushUrl": null}),
    );
    assert_eq!(added["result"], serde_json::Value::Null);

    let saved = sidecar.call(
        3,
        "save_https_credential",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin", "username": "alice", "token": "secret"}),
    );
    assert_eq!(saved["result"], serde_json::Value::Null);

    let forgotten = sidecar.call(
        4,
        "forget_https_credential",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin"}),
    );
    assert_eq!(forgotten["result"], serde_json::Value::Null);

    let no_upstream = sidecar.call(
        5,
        "get_current_upstream",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(no_upstream["result"], serde_json::Value::Null);

    let set = sidecar.call(
        6,
        "set_current_upstream",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin", "remoteBranch": "main"}),
    );
    assert_eq!(set["result"], serde_json::Value::Null);

    let upstream = sidecar.call(
        7,
        "get_current_upstream",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(upstream["result"]["remoteName"], "origin");
    assert_eq!(upstream["result"]["remoteBranch"], "main");

    let upstreams = sidecar.call(
        8,
        "get_remote_upstreams",
        serde_json::json!({"repoPath": repo_path, "name": "origin"}),
    );
    assert_eq!(upstreams["result"].as_array().unwrap().len(), 1);

    let cleared = sidecar.call(
        9,
        "clear_current_upstream",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(cleared["result"], serde_json::Value::Null);
    let after_clear = sidecar.call(
        10,
        "get_current_upstream",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after_clear["result"], serde_json::Value::Null);

    let branches = sidecar.call(
        11,
        "list_remote_branches",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin"}),
    );
    assert_eq!(branches["result"], serde_json::json!([]));
}

#[test]
fn tag_lifecycle_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let created = sidecar.call(
        2,
        "create_tag",
        serde_json::json!({"repoPath": repo_path, "name": "v1.0.0", "message": "first release"}),
    );
    assert_eq!(created["result"], serde_json::Value::Null);

    let tags = sidecar.call(3, "list_tags", serde_json::json!({"repoPath": repo_path}));
    let list = tags["result"].as_array().expect("tag list");
    assert_eq!(list[0]["name"], "v1.0.0");
    assert_eq!(list[0]["annotated"], true);
    assert_eq!(list[0]["message"], "first release\n");
    let head = repo.head().unwrap().target().unwrap().to_string();
    assert_eq!(list[0]["commitId"], head);

    let deleted = sidecar.call(
        4,
        "delete_tag",
        serde_json::json!({"repoPath": repo_path, "name": "v1.0.0"}),
    );
    assert_eq!(deleted["result"], serde_json::Value::Null);
    let tags_after = sidecar.call(5, "list_tags", serde_json::json!({"repoPath": repo_path}));
    assert_eq!(tags_after["result"], serde_json::json!([]));
}

struct RemoteFixture {
    source_dir: tempfile::TempDir,
    _remote_dir: tempfile::TempDir,
    local_dir: tempfile::TempDir,
    source: git2::Repository,
}

impl RemoteFixture {
    /// Adds a commit to the source clone and pushes it to the bare remote, so the local clone
    /// has something to fetch/fast-forward to.
    fn remote_commit(&self, message: &str) {
        write_file(self.source_dir.path(), "remote.txt", message);
        commit_all(&self.source, message);
        self.source
            .find_remote("origin")
            .expect("find source remote")
            .push(&["refs/heads/main:refs/heads/main".to_string()], None)
            .expect("push source commit");
    }

    fn local_path(&self) -> String {
        self.local_dir.path().to_str().unwrap().to_string()
    }
}

/// A source repo, a bare remote it has pushed `main` to, and a fresh clone of that remote as the
/// "local" repo the sidecar operates on. `main` is forced explicitly rather than inherited from
/// the machine's `init.defaultBranch`, so the fixture is deterministic across git installations —
/// the same approach `crates/git-core/tests/remote.rs`'s own `local_and_bare_remote` takes.
fn local_and_bare_remote() -> RemoteFixture {
    let (source_dir, source) = init_repo();
    source.set_head("refs/heads/main").expect("set source head");
    write_file(source_dir.path(), "README.md", "initial commit\n");
    commit_all(&source, "initial commit");

    let remote_dir = tempfile::TempDir::new().expect("create bare remote dir");
    let remote = git2::Repository::init_bare(remote_dir.path()).expect("init bare remote");
    source
        .remote("origin", remote_dir.path().to_str().unwrap())
        .expect("add source remote");
    source
        .find_remote("origin")
        .expect("find source remote")
        .push(&["refs/heads/main:refs/heads/main".to_string()], None)
        .expect("push source commit");
    remote.set_head("refs/heads/main").expect("set remote head");
    drop(remote);

    let local_dir = tempfile::TempDir::new().expect("create local dir");
    let local = git2::Repository::clone(remote_dir.path().to_str().unwrap(), local_dir.path())
        .expect("clone local repo");
    {
        let mut config = local.config().expect("local config");
        config.set_str("user.name", "Test User").unwrap();
        config.set_str("user.email", "test@example.com").unwrap();
    }
    drop(local);

    RemoteFixture {
        source_dir,
        _remote_dir: remote_dir,
        local_dir,
        source,
    }
}

fn is_terminal_notification(line: &serde_json::Value) -> bool {
    matches!(
        line["params"]["phase"].as_str(),
        Some("Completed") | Some("Failed")
    )
}

impl Sidecar {
    fn read_line(&mut self) -> serde_json::Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("read line");
        // A complete, self-contained JSON object per line is the whole framing contract: if a
        // notification written by the relay thread ever interleaved with a response written by
        // the dispatch loop, this parse would fail.
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("parse line {line:?}: {error}"))
    }

    /// Like `call`, but also collects every JSON-RPC *notification* (no `id`) that arrives around
    /// the response, and — when `wait_for_terminal_notification` is set — keeps reading past the
    /// response until a `transferProgress` notification with a terminal phase
    /// (`Completed`/`Failed`) shows up. `fetch`/`push` reply with the operation id before the
    /// transfer finishes, so their terminal notification can legitimately arrive either side of
    /// the response line; this helper tolerates both orderings.
    fn call_and_collect_notifications(
        &mut self,
        id: u64,
        method: &str,
        params: serde_json::Value,
        wait_for_terminal_notification: bool,
    ) -> (serde_json::Value, Vec<serde_json::Value>) {
        let request =
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{request}").expect("write request");
        self.stdin.flush().expect("flush request");

        let mut notifications = Vec::new();
        let mut response = None;
        loop {
            let line = self.read_line();
            if line.get("id").is_some() {
                response = Some(line);
            } else {
                notifications.push(line);
            }
            if response.is_some()
                && (!wait_for_terminal_notification
                    || notifications.iter().any(is_terminal_notification))
            {
                break;
            }
        }
        (response.expect("response line"), notifications)
    }
}

#[test]
fn fetch_remote_streams_transfer_progress_notifications_through_the_sidecar() {
    let fixture = local_and_bare_remote();
    fixture.remote_commit("remote change");
    let repo_path = fixture.local_path();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let (response, notifications) = sidecar.call_and_collect_notifications(
        2,
        "fetch_remote",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin"}),
        true,
    );

    let operation_id = response["result"]
        .as_str()
        .expect("operation id")
        .to_string();
    assert!(operation_id.starts_with("fetch-"));
    assert!(!notifications.is_empty());
    assert!(notifications.iter().all(|n| n["jsonrpc"] == "2.0"
        && n["method"] == "transferProgress"
        && n.get("id").is_none()
        && n["params"]["operationId"] == operation_id
        && n["params"]["operation"] == "Fetch"));
    assert!(notifications
        .iter()
        .any(|n| n["params"]["phase"] == "Starting"));
    assert!(notifications
        .iter()
        .any(|n| n["params"]["phase"] == "Completed" && n["params"]["errorKind"].is_null()));
    // Exercise camelCase-only field names so a stray removal of `#[serde(rename_all =
    // "camelCase")]` on `TransferProgressDto` would actually fail a test.
    assert!(notifications
        .iter()
        .all(|n| n["params"]["receivedBytes"].is_number()));
    // Sideband/message text is never forwarded, mirroring `crates/tauri-app/src/commands/mod.rs`'s
    // own redaction — see its `transfer_event_bridge_redacts_sideband_and_failure_messages` test.
    assert!(notifications
        .iter()
        .all(|n| n["params"]["message"].is_null()));

    // The relay for the finished operation has released stdout for good: the next request's
    // response is the very next line on the wire, with no trailing notification wedged in front
    // of it. A relay that outlived its operation would surface here.
    let status = sidecar.call(3, "get_status", serde_json::json!({"repoPath": repo_path}));
    assert_eq!(status["id"], 3);
}

/// #1264: the SSH program saved through the sidecar is what its next SSH fetch runs: the binary
/// installs the setting as the program source, read from `config.toml` as it connects.
#[cfg(unix)]
#[test]
fn a_saved_ssh_program_runs_for_the_next_ssh_fetch() {
    use std::os::unix::fs::PermissionsExt;
    if !test_support::require_tool("git") {
        return;
    }
    let (_guard, config_dir) = ConfigDirGuard::new();
    let fixture = local_and_bare_remote();
    fixture.remote_commit("remote change");
    let bare = fixture._remote_dir.path().to_path_buf();
    let local = git2::Repository::open(fixture.local_dir.path()).unwrap();
    local
        .remote_set_url("origin", &format!("ssh://example.test{}", bare.display()))
        .unwrap();
    drop(local);
    let scripts = tempfile::TempDir::new().unwrap();
    let args = scripts.path().join("args");
    let fake = scripts.path().join("fake-ssh");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\n\
             for a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}'\n\
             eval \"last=\\${{$#}}\"\n\
             eval \"set -- $last\"\n\
             service=$1\n\
             shift\n\
             exec git \"${{service#git-}}\" \"$@\"\n",
            args.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let repo_path = fixture.local_path();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);

    let refused = sidecar.call(
        1,
        "set_ssh_settings",
        serde_json::json!({"settings": {"program": "/no/such/dir/browsitory-ssh"}}),
    );
    assert_eq!(
        refused["error"]["message"],
        "Couldn't find the SSH program '/no/such/dir/browsitory-ssh'. Use an absolute path, or \
         the name of a program on PATH."
    );
    let unset = sidecar.call(2, "get_ssh_settings", serde_json::json!({}));
    assert_eq!(unset["result"], serde_json::json!({"program": null}));

    let program = fake.display().to_string();
    let saved = sidecar.call(
        3,
        "set_ssh_settings",
        serde_json::json!({"settings": {"program": program}}),
    );
    assert_eq!(saved["result"], serde_json::Value::Null, "{saved}");
    let read = sidecar.call(4, "get_ssh_settings", serde_json::json!({}));
    assert_eq!(read["result"], serde_json::json!({"program": program}));

    sidecar.call(5, "open_repo", serde_json::json!({"path": repo_path}));
    let (_, notifications) = sidecar.call_and_collect_notifications(
        6,
        "fetch_remote",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin"}),
        true,
    );
    assert!(
        notifications
            .iter()
            .any(|n| n["params"]["phase"] == "Completed" && n["params"]["errorKind"].is_null()),
        "{notifications:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&args).unwrap(),
        format!("example.test\ngit-upload-pack '{}'\n", bare.display())
    );
}

#[test]
fn push_current_branch_and_push_tags_stream_notifications_through_the_sidecar() {
    let (local_dir, repo) = init_repo();
    write_file(local_dir.path(), "README.md", "initial commit\n");
    commit_all(&repo, "initial commit");
    let head = repo
        .head()
        .unwrap()
        .peel(git2::ObjectType::Commit)
        .expect("peel head");
    repo.tag_lightweight("v1.0.0", &head, false)
        .expect("create tag");
    let remote_dir = tempfile::TempDir::new().expect("create bare remote dir");
    git2::Repository::init_bare(remote_dir.path()).expect("init bare remote");
    repo.remote("origin", remote_dir.path().to_str().unwrap())
        .expect("add origin");
    drop(head);
    drop(repo);
    let repo_path = local_dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let (push_response, push_notifications) = sidecar.call_and_collect_notifications(
        2,
        "push_current_branch",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin"}),
        true,
    );
    let push_id = push_response["result"].as_str().expect("operation id");
    assert!(push_id.starts_with("push-"));
    assert!(push_notifications
        .iter()
        .all(|n| n["method"] == "transferProgress" && n["params"]["operationId"] == push_id));
    assert!(push_notifications
        .iter()
        .any(|n| n["params"]["phase"] == "Completed" && n["params"]["operation"] == "PushBranch"));

    // A second transfer on the same sidecar process gets its own relay and its own operation id;
    // no notification from the first operation may still be arriving.
    let (tags_response, tags_notifications) = sidecar.call_and_collect_notifications(
        3,
        "push_tags",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin", "names": ["v1.0.0"]}),
        true,
    );
    let tags_id = tags_response["result"].as_str().expect("operation id");
    assert!(tags_id.starts_with("push-"));
    assert_ne!(tags_id, push_id);
    assert!(tags_notifications
        .iter()
        .all(|n| n["params"]["operationId"] == tags_id));
    assert!(tags_notifications
        .iter()
        .any(|n| n["params"]["phase"] == "Completed" && n["params"]["operation"] == "PushTags"));
}

#[test]
fn fetch_all_push_branch_and_delete_remote_branch_stream_notifications_through_the_sidecar() {
    let (local_dir, repo) = init_repo();
    write_file(local_dir.path(), "README.md", "initial commit\n");
    commit_all(&repo, "initial commit");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let remote_dir = tempfile::TempDir::new().expect("create bare remote dir");
    git2::Repository::init_bare(remote_dir.path()).expect("init bare remote");
    repo.remote("origin", remote_dir.path().to_str().unwrap())
        .expect("add origin");
    drop(repo);
    let repo_path = local_dir.path().to_str().unwrap().to_string();
    let bare_has = |name: &str| {
        git2::Repository::open_bare(remote_dir.path())
            .unwrap()
            .find_reference(&format!("refs/heads/{name}"))
            .is_ok()
    };
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let (fetch_all, notes) = sidecar.call_and_collect_notifications(
        2,
        "fetch_all_remotes",
        serde_json::json!({"repoPath": repo_path, "prune": null}),
        true,
    );
    let fetch_id = fetch_all["result"].as_str().expect("operation id");
    assert!(fetch_id.starts_with("fetch-all-"));
    let last = notes.last().expect("terminal notification");
    assert_eq!(last["params"]["operation"], "FetchAll");
    assert_eq!(last["params"]["phase"], "Completed");

    let (push, notes) = sidecar.call_and_collect_notifications(
        3,
        "push_branch",
        serde_json::json!({
            "repoPath": repo_path, "remoteName": "origin", "localBranch": branch,
            "remoteBranch": "sidecar-published", "setUpstream": false
        }),
        true,
    );
    assert!(push["result"]
        .as_str()
        .expect("operation id")
        .starts_with("push-"));
    let last = notes.last().expect("terminal notification");
    assert_eq!(last["params"]["operation"], "PushBranch");
    assert_eq!(last["params"]["phase"], "Completed");
    assert!(bare_has("sidecar-published"));

    let (delete, notes) = sidecar.call_and_collect_notifications(
        4,
        "delete_remote_branch",
        serde_json::json!({
            "repoPath": repo_path, "remoteName": "origin", "branchName": "sidecar-published"
        }),
        true,
    );
    assert!(delete["result"]
        .as_str()
        .expect("operation id")
        .starts_with("delete-remote-"));
    let last = notes.last().expect("terminal notification");
    assert_eq!(last["params"]["operation"], "DeleteRemoteBranch");
    assert_eq!(last["params"]["phase"], "Completed");
    assert!(!bare_has("sidecar-published"));
}

#[test]
fn pull_current_upstream_streams_notifications_and_returns_an_outcome() {
    let fixture = local_and_bare_remote();
    fixture.remote_commit("remote change");
    let repo_path = fixture.local_path();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let upstream = sidecar.call(
        2,
        "set_current_upstream",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin", "remoteBranch": "main"}),
    );
    assert_eq!(upstream["result"], serde_json::Value::Null);

    // `pull_current_upstream` blocks until the whole pull finishes, so every notification up to
    // (but not necessarily including) the terminal one precedes the response line.
    let (response, notifications) = sidecar.call_and_collect_notifications(
        3,
        "pull_current_upstream",
        serde_json::json!({"repoPath": repo_path}),
        false,
    );

    assert_eq!(response["result"]["kind"], "FastForwarded");
    assert!(response["result"]["upstreamRef"]
        .as_str()
        .expect("upstream ref")
        .starts_with("refs/remotes/origin/"));
    assert!(notifications
        .iter()
        .any(|n| n["params"]["phase"] == "Starting" && n["params"]["operation"] == "Pull"));
}

/// #496: a refused request names its kind in the JSON-RPC error's `data`, next to the message.
#[test]
fn a_dirty_pull_answers_the_dirty_worktree_kind() {
    let fixture = local_and_bare_remote();
    fixture.remote_commit("remote change");
    let repo_path = fixture.local_path();
    // In the way of the file the pull writes (#1152).
    write_file(std::path::Path::new(&repo_path), "remote.txt", "x");
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    sidecar.call(
        2,
        "set_current_upstream",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin", "remoteBranch": "main"}),
    );

    let (response, _notifications) = sidecar.call_and_collect_notifications(
        3,
        "pull_current_upstream",
        serde_json::json!({"repoPath": repo_path}),
        false,
    );

    assert_eq!(
        response["error"],
        serde_json::json!({
            "code": -32000,
            "message": "the pull would overwrite your local changes to remote.txt",
            "data": {
                "kind": "DirtyWorktree",
                "message": "the pull would overwrite your local changes to remote.txt"
            },
        })
    );
}

#[test]
fn transfer_progress_notifications_carry_no_id_and_are_rejected_as_requests() {
    // Guards the wire distinction the TypeScript client relies on: a notification has a `method`
    // and no `id`, so it can never be mistaken for a response to a pending request.
    let fixture = local_and_bare_remote();
    let repo_path = fixture.local_path();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let (_response, notifications) = sidecar.call_and_collect_notifications(
        2,
        "fetch_remote",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin"}),
        true,
    );

    assert!(notifications.iter().all(|n| n.get("id").is_none()));
    assert!(notifications.iter().all(|n| n.get("result").is_none()));
    assert!(notifications.iter().all(|n| n.get("error").is_none()));
}

#[test]
fn cancel_transfer_round_trips_through_the_sidecar_without_its_own_notifications() {
    // `cancel_transfer` writes into the worker's shared cancel registry and returns immediately;
    // the cancellation itself surfaces on the relay the cancelled operation already owns, so
    // this call must answer with a plain `null` result and emit nothing of its own. An unknown
    // operation id is a deliberate no-op so the extension can fire this without first racing the
    // transfer to check whether it is still running.
    let fixture = local_and_bare_remote();
    let repo_path = fixture.local_path();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let response = sidecar.call(
        2,
        "cancel_transfer",
        serde_json::json!({"repoPath": repo_path, "operationId": "fetch-1"}),
    );

    assert_eq!(response["id"], 2);
    assert!(response["result"].is_null());
    assert!(response.get("error").is_none());
    // The very next response is the next line on the wire — no notification wedged in front.
    let status = sidecar.call(3, "get_status", serde_json::json!({"repoPath": repo_path}));
    assert_eq!(status["id"], 3);
}

#[test]
fn cancel_transfer_on_an_unopened_repo_returns_an_error() {
    let mut sidecar = Sidecar::spawn();

    let response = sidecar.call(
        1,
        "cancel_transfer",
        serde_json::json!({"repoPath": "/no/such/repo", "operationId": "fetch-1"}),
    );

    assert!(response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("repo not open"));
}

#[test]
fn fetch_remote_on_an_unopened_repo_returns_an_error_without_emitting_notifications() {
    let mut sidecar = Sidecar::spawn();

    let response = sidecar.call(
        1,
        "fetch_remote",
        serde_json::json!({"repoPath": "/no/such/repo", "remoteName": "origin"}),
    );

    assert!(response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("repo not open"));
    // The relay spawned for the failed call must have shut down when its sender was dropped, so
    // the next response is the very next line.
    let next = sidecar.call(2, "does_not_exist", serde_json::json!({}));
    assert_eq!(next["id"], 2);
}

#[test]
fn get_blame_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "hello\n");
    commit_all(&repo, "initial commit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let blame = sidecar.call(
        2,
        "get_blame",
        serde_json::json!({"repoPath": repo_path, "commitId": "HEAD", "path": "file.txt"}),
    );
    let lines = blame["result"]["lines"].as_array().expect("blame lines");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["content"], "hello");
    assert_eq!(lines[0]["commit"], 0);
    let commits = blame["result"]["commits"]
        .as_array()
        .expect("blame commits");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0]["authorName"], "Test User");
}

/// #840: the sidecar turns off libgit2's per-read object hash check at startup, as git does on
/// ordinary reads, so a blob whose content doesn't hash to its id is read, not refused.
#[test]
fn the_sidecar_reads_objects_without_rehashing_them() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "real\n");
    commit_all(&repo, "initial commit");
    let real_id = repo.blob(b"real\n").unwrap();
    let stand_in_id = repo.blob(b"stand-in\n").unwrap();
    let loose = |id: git2::Oid| {
        let hex = id.to_string();
        repo.path().join("objects").join(&hex[..2]).join(&hex[2..])
    };
    let mut permissions = std::fs::metadata(loose(real_id)).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(loose(real_id), permissions).unwrap();
    std::fs::copy(loose(stand_in_id), loose(real_id)).unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let blame = sidecar.call(
        2,
        "get_blame",
        serde_json::json!({"repoPath": repo_path, "commitId": "HEAD", "path": "file.txt"}),
    );
    let lines = blame["result"]["lines"].as_array().expect("blame lines");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["content"], "stand-in");
}

#[test]
fn merge_conflict_lifecycle_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "base\n");
    commit_all(&repo, "base commit");
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("feature", &base, false).unwrap();
    drop(base);

    write_file(dir.path(), "file.txt", "main change\n");
    commit_all(&repo, "main change");

    let feature_ref = repo
        .find_branch("feature", git2::BranchType::Local)
        .unwrap();
    repo.set_head(feature_ref.get().name().unwrap()).unwrap();
    drop(feature_ref);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    write_file(dir.path(), "file.txt", "feature change\n");
    commit_all(&repo, "feature change");

    let main_branch = repo
        .branches(Some(git2::BranchType::Local))
        .unwrap()
        .find_map(|b| {
            let (branch, _) = b.unwrap();
            let name = branch.name().unwrap().unwrap().to_string();
            (name != "feature").then_some(name)
        })
        .unwrap();
    repo.set_head(&format!("refs/heads/{main_branch}")).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    drop(repo);

    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let merged = sidecar.call(
        2,
        "start_merge",
        serde_json::json!({
            "repoPath": repo_path,
            "branchName": "feature",
            "options": {"fastForward": "Allow", "squash": false}
        }),
    );
    assert_eq!(merged["result"]["kind"], "Conflicted");
    let conflicted_files = merged["result"]["files"].as_array().unwrap();
    assert!(conflicted_files.iter().any(|f| f == "file.txt"));

    let hunks = sidecar.call(
        3,
        "get_conflict_hunks",
        serde_json::json!({"repoPath": repo_path, "path": "file.txt"}),
    );
    assert!(hunks["result"]
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["kind"] == "Conflict"));

    let message = sidecar.call(
        4,
        "get_merge_message",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert!(message["result"].as_str().unwrap().contains("feature"));

    let resolved = sidecar.call(
        5,
        "resolve_conflict",
        serde_json::json!({"repoPath": repo_path, "path": "file.txt", "resolvedContent": "resolved\n"}),
    );
    assert_eq!(resolved["result"], serde_json::Value::Null);

    let aborted = sidecar.call(6, "abort_merge", serde_json::json!({"repoPath": repo_path}));
    assert_eq!(aborted["result"], serde_json::Value::Null);
}

/// A `git bisect` started in a terminal reaches the extension as `bisect.startedFrom` (#250).
#[test]
fn get_head_info_reports_a_terminal_bisect() {
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/topic").unwrap();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "first commit");
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let before = sidecar.call(
        2,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(before["result"]["bisect"], serde_json::Value::Null);

    let output = test_support::git_command(dir.path())
        .args(["bisect", "start"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let during = sidecar.call(
        3,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        during["result"]["bisect"],
        serde_json::json!({
            "startedFrom": "topic",
            "termBad": "bad",
            "termGood": "good",
            "bad": null,
            "good": [],
            "skipped": [],
            "firstBad": null,
            "possibleFirstBad": [],
            "progress": null,
            "terminalOnly": false
        })
    );
    assert_eq!(during["result"]["operation"], serde_json::Value::Null);
}

/// A `git rebase` started in a terminal reaches the extension as `terminalRebase`, and Abort
/// merge refuses it, naming it (#263).
#[test]
fn a_terminal_rebase_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    write_file(dir.path(), "file.txt", "base");
    commit_all(&repo, "base");
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("topic", &base, false).unwrap();
    drop(base);
    write_file(dir.path(), "file.txt", "main");
    commit_all(&repo, "main");
    let main = repo.head().unwrap().target().unwrap();
    drop(repo);
    let git = |args: &[&str]| {
        let output = test_support::git_command(dir.path())
            .args(args)
            .output()
            .unwrap();
        output.status.success()
    };
    assert!(git(&["checkout", "-q", "topic"]));
    write_file(dir.path(), "file.txt", "topic");
    assert!(git(&["commit", "-qam", "topic"]));
    assert!(
        !git(&["rebase", "main"]),
        "the rebase must stop on a conflict"
    );
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let info = sidecar.call(
        2,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        info["result"]["terminalRebase"],
        serde_json::json!({
            "kind": "Rebase",
            "branch": "topic",
            "onto": main.to_string(),
            "currentStep": 1,
            "totalSteps": 1
        })
    );
    assert_eq!(info["result"]["operation"], serde_json::Value::Null);
    let refused = sidecar.call(3, "abort_merge", serde_json::json!({"repoPath": repo_path}));
    assert_eq!(
        refused["error"]["message"],
        "A rebase started in a terminal isn't finished. Continue it there with git rebase \
         --continue, or abort it with git rebase --abort."
    );
    assert!(dir.path().join(".git").join("rebase-merge").is_dir());
}

/// A `git cherry-pick A B` started in a terminal and stopped between steps reaches the extension
/// as `terminalSequence`, and `abort_sequence` aborts it like `git cherry-pick --abort` (#258,
/// #253).
#[test]
fn a_terminal_sequence_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "first commit");
    let started = repo.head().unwrap().target().unwrap();
    write_file(dir.path(), "step.txt", "step");
    commit_all(&repo, "step");
    let step = repo.head().unwrap().target().unwrap();
    let sequencer = repo.path().join("sequencer");
    std::fs::create_dir(&sequencer).unwrap();
    std::fs::write(sequencer.join("todo"), format!("pick {step} next\n")).unwrap();
    std::fs::write(sequencer.join("head"), format!("{started}\n")).unwrap();
    std::fs::write(sequencer.join("abort-safety"), format!("{step}\n")).unwrap();
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let info = sidecar.call(
        2,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        info["result"]["terminalSequence"],
        serde_json::json!({
            "kind": "CherryPick",
            "pausedOnConflict": false,
            "startedAt": started.to_string(),
            "startedAtSummary": "first commit",
            "rewinds": true,
            "commitsToRemove": 1
        })
    );

    // Without what the user confirmed, nothing is aborted (#281 review).
    let refused = sidecar.call(
        3,
        "abort_sequence",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        refused["error"]["message"],
        "The cherry-pick in the terminal changed since you looked. Check it again, then abort."
    );
    let aborted = sidecar.call(
        5,
        "abort_sequence",
        serde_json::json!({
            "repoPath": repo_path,
            "confirmed": {
                "headId": step.to_string(),
                "startedAt": started.to_string(),
                "rewinds": true,
                "commitsToRemove": 1,
                "pausedOnConflict": false
            }
        }),
    );
    assert_eq!(aborted["result"], serde_json::json!({ "rewound": true }));
    let after = sidecar.call(
        4,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after["result"]["terminalSequence"], serde_json::Value::Null);
    assert_eq!(after["result"]["headId"], started.to_string());
}

#[test]
fn rebase_lifecycle_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "first commit");
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("feature", &base, false).unwrap();
    drop(base);
    let feature_ref = repo
        .find_branch("feature", git2::BranchType::Local)
        .unwrap();
    repo.set_head(feature_ref.get().name().unwrap()).unwrap();
    drop(feature_ref);
    write_file(dir.path(), "other.txt", "v1");
    commit_all(&repo, "second commit");
    let second = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    drop(repo);

    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let since = sidecar.call(
        2,
        "commits_since",
        serde_json::json!({"repoPath": repo_path, "onto": "HEAD~1"}),
    );
    let commits = since["result"].as_array().expect("commits since");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0]["id"], second);

    let started = sidecar.call(
        3,
        "start_rebase",
        serde_json::json!({
            "repoPath": repo_path,
            "onto": "HEAD~1",
            "plan": [{"commitId": second, "action": {"kind": "Pick"}, "combinedMessage": null}],
        }),
    );
    assert_eq!(started["result"]["kind"], "Done");

    let head = sidecar.call(
        4,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(head["result"]["rebase"], serde_json::Value::Null);
}

#[test]
fn detect_forge_repository_and_forge_token_lifecycle_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    repo.remote("origin", "https://github.com/acme/widget.git")
        .unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let detected = sidecar.call(
        2,
        "detect_forge_repository",
        serde_json::json!({"repoPath": repo_path}),
    );
    let repos = detected["result"].as_array().expect("forge repositories");
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0]["provider"], "GitHub");
    assert_eq!(repos[0]["owner"], "acme");
    assert_eq!(repos[0]["name"], "widget");

    let saved = sidecar.call(
        3,
        "save_forge_token",
        serde_json::json!({"repoPath": repo_path, "provider": "GitHub", "account": "alice", "token": "secret"}),
    );
    assert_eq!(saved["result"], serde_json::Value::Null);

    let forgotten = sidecar.call(
        4,
        "forget_forge_token",
        serde_json::json!({"repoPath": repo_path, "provider": "GitHub", "account": "alice"}),
    );
    assert_eq!(forgotten["result"], serde_json::Value::Null);
}

#[test]
fn list_pull_requests_on_a_non_forge_remote_fails_before_any_http_call() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    repo.remote("origin", "https://example.com/not-a-forge/repo.git")
        .unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let listed = sidecar.call(
        2,
        "list_pull_requests",
        serde_json::json!({"repoPath": repo_path, "remoteName": "origin", "account": "alice"}),
    );

    assert!(listed.get("result").is_none());
    assert!(listed["error"]["message"].as_str().is_some());
}

/// AUD-2026-09-05-VSCE-003 regression test: two repos are open in the same sidecar process. A
/// slow request against repo A must not delay a concurrent, unrelated fast request against
/// repo B — the whole point of dispatching each request on its own thread (see `main.rs`'s module
/// doc comment) rather than the old single-threaded `for line in stdin.lock().lines()` loop that
/// only returned to read the next line once the previous request's `dispatch` call had returned.
///
/// The "slow" request is a `get_commit_graph` call against repo A with the
/// `BROWSITORY_SIDECAR_TEST_DELAY_METHOD`/`BROWSITORY_SIDECAR_TEST_DELAY_MS` test-only hook armed
/// (see `dispatch.rs`'s `test_delay_before_dispatch`), rather than a large synthetic history:
/// deterministic and fast to set up, where a real large repo's timing would be far less reliable
/// across machines/CI.
#[test]
fn a_slow_request_on_one_repo_does_not_delay_a_fast_request_on_another() {
    const SLOW_DELAY_MS: u64 = 500;
    const SLOW_DELAY: &str = "500";

    let (dir_a, _repo_a) = init_repo();
    let (dir_b, _repo_b) = init_repo();
    let repo_path_a = dir_a.path().to_str().unwrap().to_string();
    let repo_path_b = dir_b.path().to_str().unwrap().to_string();

    let mut sidecar = Sidecar::spawn_with_envs(&[
        ("BROWSITORY_SIDECAR_TEST_DELAY_METHOD", "get_commit_graph"),
        ("BROWSITORY_SIDECAR_TEST_DELAY_MS", SLOW_DELAY),
    ]);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path_a}));
    sidecar.call(2, "open_repo", serde_json::json!({"path": repo_path_b}));

    let start = Instant::now();
    // Slow request against repo A — sent but not waited on, so the fast request below can be
    // sent immediately after it while it's still (artificially) in flight.
    sidecar.send(
        3,
        "get_commit_graph",
        serde_json::json!({"repoPath": repo_path_a, "limit": 10, "selection": {"local": null, "remote": []}}),
    );
    // Fast request against the unrelated repo B, sent right behind it on the same stdin pipe.
    sidecar.send(
        4,
        "get_status",
        serde_json::json!({"repoPath": repo_path_b}),
    );

    // Whichever response arrives first on stdout should be the fast one, and it should arrive
    // in well under the slow request's artificial delay — proving it was never queued behind it.
    let first = sidecar.read_response();
    let elapsed = start.elapsed();
    assert_eq!(
        first["id"], 4,
        "fast get_status response should arrive before the slow get_commit_graph response, got {first:?}"
    );
    assert_eq!(first["result"], serde_json::json!([]));
    assert!(
        elapsed < Duration::from_millis(SLOW_DELAY_MS / 2),
        "fast response took {elapsed:?}, which means it was delayed by the slow request"
    );

    let second = sidecar.read_response();
    assert_eq!(second["id"], 3);
    assert!(start.elapsed() >= Duration::from_millis(SLOW_DELAY_MS));
}

#[test]
fn history_rewrite_commands_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "first commit");
    let first = repo.head().unwrap().peel_to_commit().unwrap();
    let first_id = first.id().to_string();
    let main_ref = repo.head().unwrap().name().unwrap().to_string();
    repo.branch("side", &first, false).unwrap();
    drop(first);
    let side_ref = repo
        .find_branch("side", git2::BranchType::Local)
        .unwrap()
        .get()
        .name()
        .unwrap()
        .to_string();
    repo.set_head(&side_ref).unwrap();
    write_file(dir.path(), "side.txt", "side");
    commit_all(&repo, "side commit");
    let side_id = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    repo.set_head(&main_ref).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    write_file(dir.path(), "main.txt", "main");
    commit_all(&repo, "second commit");
    drop(repo);

    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let info = sidecar.call(
        2,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(info["result"]["headId"].as_str().unwrap().len(), 40);
    assert_eq!(info["result"]["operation"], serde_json::Value::Null);
    assert_eq!(info["result"]["detachedAt"], serde_json::Value::Null);

    let picked = sidecar.call(
        3,
        "cherry_pick",
        serde_json::json!({"repoPath": repo_path, "commitId": side_id}),
    );
    assert_eq!(picked["result"]["kind"], "Committed");
    assert!(picked["result"]["commitId"].is_string());

    let checked_out = sidecar.call(
        4,
        "checkout_commit",
        serde_json::json!({"repoPath": repo_path, "commitId": first_id}),
    );
    assert_eq!(checked_out["result"], serde_json::Value::Null);
    let detached = sidecar.call(
        5,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert!(detached["result"]["detachedAt"].is_string());

    let reset = sidecar.call(
        6,
        "reset_to_commit",
        serde_json::json!({"repoPath": repo_path, "commitId": first_id, "mode": "hard"}),
    );
    assert_eq!(reset["result"], serde_json::Value::Null);
}

#[test]
fn line_staging_discard_and_ignore_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "a\nb\nc\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "f.txt", "a\nB\nc\nd\n");
    write_file(dir.path(), "junk.log", "x\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let diff = sidecar.call(
        2,
        "get_working_diff",
        serde_json::json!({
            "repoPath": repo_path, "path": "f.txt", "staged": false,
            "opts": {"ignoreWhitespace": false, "contextLines": 3, "algorithm": "Default"}
        }),
    );
    let hunk = &diff["result"][0];
    let shown: Vec<serde_json::Value> = hunk["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["content"].clone())
        .collect();
    let stale = sidecar.call(
        30,
        "stage_lines",
        serde_json::json!({
            "repoPath": repo_path, "path": "f.txt",
            "oldStart": hunk["oldStart"], "newStart": hunk["newStart"],
            "contextLines": 3, "algorithm": "Default", "lineIndices": [4], "expectedLines": ["something else\n"]
        }),
    );
    assert!(
        stale["error"].to_string().contains("hunk not found"),
        "{stale}"
    );
    let staged = sidecar.call(
        3,
        "stage_lines",
        serde_json::json!({
            "repoPath": repo_path, "path": "f.txt",
            "oldStart": hunk["oldStart"], "newStart": hunk["newStart"],
            "contextLines": 3, "algorithm": "Default", "lineIndices": [4], "expectedLines": shown
        }),
    );
    assert!(staged.get("error").is_none(), "{staged}");
    assert_eq!(staged["result"], serde_json::Value::Null, "{staged}");
    let staged_diff = sidecar.call(
        31,
        "get_working_diff",
        serde_json::json!({
            "repoPath": repo_path, "path": "f.txt", "staged": true,
            "opts": {"ignoreWhitespace": false, "contextLines": 3, "algorithm": "Default"}
        }),
    );
    assert_eq!(
        staged_diff["result"].as_array().map(Vec::len),
        Some(1),
        "{staged_diff}"
    );

    let ignored = sidecar.call(
        4,
        "ignore_path",
        serde_json::json!({"repoPath": repo_path, "pattern": "*.log"}),
    );
    assert_eq!(ignored["result"], serde_json::Value::Null);
    assert!(std::fs::read_to_string(dir.path().join(".gitignore"))
        .unwrap()
        .contains("*.log"));

    let discarded = sidecar.call(
        5,
        "discard_file",
        serde_json::json!({"repoPath": repo_path, "path": "f.txt"}),
    );
    assert_eq!(discarded["result"], serde_json::Value::Null);
    write_file(dir.path(), "u.tmp", "u\n");
    write_file(dir.path(), "late.tmp", "late\n");
    let all = sidecar.call(
        6,
        "discard_all_unstaged",
        serde_json::json!({"repoPath": repo_path, "paths": ["u.tmp"]}),
    );
    assert!(all.get("error").is_none(), "{all}");
    assert!(!dir.path().join("u.tmp").exists());
    assert!(
        dir.path().join("late.tmp").exists(),
        "only the listed paths"
    );
}

#[test]
fn diff_settings_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    let set = sidecar.call(
        1,
        "set_diff_settings",
        serde_json::json!({
            "settings": {"ignoreWhitespace": true, "contextLines": 6, "algorithm": "Default", "syntaxHighlight": false, "wordWrap": "Off", "showWhitespace": true, "expandUntracked": false, "autoSplitWidth": 5000}
        }),
    );
    assert_eq!(set["result"], serde_json::Value::Null, "{set}");
    let got = sidecar.call(2, "get_diff_settings", serde_json::json!({}));
    assert_eq!(
        got["result"],
        serde_json::json!({"ignoreWhitespace": true, "contextLines": 6, "algorithm": "Default", "syntaxHighlight": false, "wordWrap": "Off", "showWhitespace": true, "expandUntracked": false, "autoSplitWidth": 4000})
    );
}

#[test]
fn appearance_settings_round_trip_through_the_sidecar_clamped() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    let unset = sidecar.call(1, "get_appearance_settings", serde_json::json!({}));
    assert_eq!(
        unset["result"],
        serde_json::json!({"codeFont": null, "codeFontSize": null, "uiSize": "Normal", "tabSize": 4, "dateFormat": "Iso", "timeFormat": "System"})
    );
    let set = sidecar.call(
        2,
        "set_appearance_settings",
        serde_json::json!({
            "settings": {"codeFont": " Example Mono ", "codeFontSize": 99, "uiSize": "Large", "tabSize": 2, "dateFormat": "System", "timeFormat": "H24"}
        }),
    );
    assert_eq!(set["result"], serde_json::Value::Null, "{set}");
    let got = sidecar.call(3, "get_appearance_settings", serde_json::json!({}));
    assert_eq!(
        got["result"],
        serde_json::json!({"codeFont": "Example Mono", "codeFontSize": 24, "uiSize": "Large", "tabSize": 2, "dateFormat": "System", "timeFormat": "H24"})
    );
}

#[test]
fn installed_font_families_come_through_the_sidecar() {
    // #858: the VSCode webview can't list fonts, so the sidecar does, as the desktop app's
    // backend does: `{name, monospace}` per family, sorted by name.
    let (_guard, config_dir) = ConfigDirGuard::new();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    let reply = sidecar.call(1, "list_font_families", serde_json::json!({}));
    let families = reply["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{reply}"));
    for family in families {
        let object = family.as_object().unwrap();
        assert_eq!(object.len(), 2, "{family}");
        assert!(object["name"].is_string(), "{family}");
        assert!(object["monospace"].is_boolean(), "{family}");
    }
    let names: Vec<String> = families
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_lowercase())
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    if cfg!(any(target_os = "macos", windows)) {
        assert!(!families.is_empty());
    }
}

#[test]
fn file_history_and_rename_diff_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "old.txt", "l1\nl2\nl3\nl4\nl5\n");
    commit_all(&repo, "add");
    std::fs::remove_file(dir.path().join("old.txt")).unwrap();
    write_file(dir.path(), "new.txt", "l1\nl2\nl3\nl4\nCHANGED\n");
    {
        let mut index = repo.index().unwrap();
        index.remove_path(std::path::Path::new("old.txt")).unwrap();
        index.write().unwrap();
    }
    commit_all(&repo, "rename and edit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let history = sidecar.call(
        2,
        "get_file_history",
        serde_json::json!({"repoPath": repo_path, "path": "new.txt", "limit": 10}),
    );
    assert_eq!(history["result"]["complete"], true);
    let entries = history["result"]["entries"]
        .as_array()
        .expect("history result entries");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["commit"]["summary"], "rename and edit");
    assert_eq!(entries[0]["oldPath"], "old.txt");
    assert_eq!(entries[1]["path"], "old.txt");
    assert!(entries[1]["oldPath"].is_null());

    let diff = sidecar.call(
        3,
        "get_commit_rename_diff",
        serde_json::json!({
            "repoPath": repo_path,
            "commitId": entries[0]["commit"]["id"],
            "oldPath": "old.txt",
            "newPath": "new.txt",
            "opts": {"ignoreWhitespace": false, "contextLines": 3, "algorithm": "Default"},
        }),
    );
    let hunks = diff["result"].as_array().expect("rename diff result array");
    assert_eq!(hunks.len(), 1);
}

#[test]
fn line_history_round_trips_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "l1\nl2\nl3\n");
    commit_all(&repo, "add");
    write_file(dir.path(), "a.txt", "l1\nTWO\nl3\n");
    commit_all(&repo, "edit");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let history = sidecar.call(
        2,
        "get_line_history",
        serde_json::json!({
            "repoPath": repo_path, "revision": "HEAD", "path": "a.txt",
            "startLine": 2, "endLine": 2, "limit": 10,
        }),
    );
    let entries = history["result"]["entries"]
        .as_array()
        .expect("line history entries");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["commit"]["summary"], "edit");
    assert_eq!(entries[0]["startLine"], 2);
    assert_eq!(entries[0]["endLine"], 2);
    assert!(entries[0]["oldPath"].is_null());
    assert_eq!(history["result"]["truncated"], false);
}

/// `feature` adds feature.txt; the checked-out main branch adds main.txt.
fn diverged_feature_repo() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    // Hermetic default for `get_merge_options` (issue #111): a global `merge.ff` must not leak.
    repo.config().unwrap().set_str("merge.ff", "true").unwrap();
    write_file(dir.path(), "base.txt", "v1\n");
    commit_all(&repo, "base commit");
    let main_ref = repo.head().unwrap().name().unwrap().to_string();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("feature", &head, false).unwrap();
    drop(head);
    repo.set_head("refs/heads/feature").unwrap();
    write_file(dir.path(), "feature.txt", "new\n");
    commit_all(&repo, "feature commit");
    repo.set_head(&main_ref).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    write_file(dir.path(), "main.txt", "new\n");
    commit_all(&repo, "main commit");
    (dir, repo)
}

#[test]
fn merge_options_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = diverged_feature_repo();
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let defaults = sidecar.call(
        2,
        "get_merge_options",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        defaults["result"],
        serde_json::json!({"fastForward": "Allow", "squash": false})
    );
    let set = sidecar.call(
        3,
        "set_merge_options",
        serde_json::json!({"repoPath": repo_path, "options": {"fastForward": "Never", "squash": false}}),
    );
    assert_eq!(set["result"], serde_json::Value::Null);
    let remembered = sidecar.call(
        4,
        "get_merge_options",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        remembered["result"],
        serde_json::json!({"fastForward": "Never", "squash": false})
    );

    let squashed = sidecar.call(
        5,
        "start_merge",
        serde_json::json!({
            "repoPath": repo_path,
            "branchName": "feature",
            "options": {"fastForward": "Allow", "squash": true}
        }),
    );
    assert_eq!(squashed["result"], serde_json::json!({"kind": "Squashed"}));
    let head = sidecar.call(
        6,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert!(head["result"]["squashMessage"]
        .as_str()
        .unwrap()
        .starts_with("Squashed commit of the following:"));
}

#[test]
fn stash_options_files_and_pop_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "v1");
    write_file(dir.path(), "b.txt", "v1");
    commit_all(&repo, "initial commit");
    drop(repo);
    write_file(dir.path(), "a.txt", "mine");
    write_file(dir.path(), "b.txt", "other");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let saved = sidecar.call(
        2,
        "save_stash",
        serde_json::json!({
            "repoPath": repo_path,
            "options": {"message": "only a", "keepIndex": false, "includeUntracked": true, "paths": ["a.txt"]}
        }),
    );
    assert_eq!(saved["result"], serde_json::Value::Null, "{saved}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "other"
    );

    let stashes = sidecar.call(
        3,
        "list_stashes",
        serde_json::json!({"repoPath": repo_path}),
    );
    let entry = &stashes["result"][0];
    assert!(entry["message"].as_str().unwrap().ends_with(": only a"));
    let files = sidecar.call(
        4,
        "get_stash_files",
        serde_json::json!({"repoPath": repo_path, "commitId": entry["commitId"]}),
    );
    assert_eq!(
        files["result"],
        serde_json::json!({"tracked": ["a.txt"], "untracked": [], "untrackedCommitId": null})
    );

    let popped = sidecar.call(
        5,
        "pop_stash",
        serde_json::json!({"repoPath": repo_path, "index": 0, "commitId": entry["commitId"], "restoreIndex": true}),
    );
    assert_eq!(popped["result"], serde_json::json!({"kind": "Applied"}));
    let after = sidecar.call(
        6,
        "list_stashes",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(after["result"], serde_json::json!([]));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "mine"
    );
}

#[cfg(unix)]
#[test]
fn a_failing_pre_commit_streams_hook_progress_and_returns_hook_failed() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = init_repo();
    write_file(dir.path(), "new.txt", "hello");
    let hooks = repo.path().join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(
        hooks.join("pre-commit"),
        "#!/bin/sh\necho blocked\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(
        hooks.join("pre-commit"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    sidecar.call(
        2,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "new.txt"}),
    );

    let (response, mut notifications) = sidecar.call_and_collect_notifications(
        3,
        "commit",
        serde_json::json!({"repoPath": repo_path, "message": "m", "noVerify": false}),
        false,
    );

    assert_eq!(
        response["result"],
        serde_json::json!({"kind": "HookFailed", "hook": "pre-commit", "output": "blocked\n"})
    );
    // The relay thread may write after the response line; both events are already queued.
    let is_finished =
        |n: &serde_json::Value| n["method"] == "hookProgress" && n["params"]["phase"] == "Finished";
    while !notifications.iter().any(is_finished) {
        notifications.push(sidecar.read_line());
    }
    let phases: Vec<&serde_json::Value> = notifications
        .iter()
        .filter(|n| n["method"] == "hookProgress")
        .map(|n| &n["params"]["phase"])
        .collect();
    assert_eq!(phases, ["Started", "Finished"]);
    let started = &notifications[0]["params"];
    assert_eq!(started["hook"], "pre-commit");
    assert_eq!(started["repoPath"], repo_path.as_str());
    assert!(started["operationId"]
        .as_str()
        .unwrap()
        .starts_with("commit-"));
}

impl Sidecar {
    /// Spawns with `home` as `HOME`/`USERPROFILE`/`XDG_CONFIG_HOME`, so libgit2's global git
    /// config is `home/.gitconfig` and never the developer's own.
    fn spawn_with_home(config_dir: &std::path::Path, home: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vscode-sidecar"))
            .env("BROWSITORY_CONFIG_DIR", config_dir)
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn vscode-sidecar");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }
}

#[test]
fn external_tool_settings_and_git_tools_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let home = tempfile::TempDir::new().unwrap();
    std::fs::write(home.path().join(".gitconfig"), "[diff]\n\ttool = meld\n").unwrap();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    repo.config()
        .unwrap()
        .set_str("merge.tool", "kdiff3")
        .unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_home(&config_dir, home.path());
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let set = sidecar.call(
        2,
        "set_external_tool_settings",
        serde_json::json!({"settings": {"editor": "code", "terminal": null}}),
    );
    assert_eq!(set["result"], serde_json::Value::Null);
    let invalid = sidecar.call(
        30,
        "set_external_tool_settings",
        serde_json::json!({"settings": {"editor": "code \"{file}", "terminal": null}}),
    );
    assert_eq!(
        invalid["error"]["message"],
        "Editor command: The command has an unclosed quote."
    );
    let got = sidecar.call(3, "get_external_tool_settings", serde_json::json!({}));
    assert_eq!(
        got["result"],
        serde_json::json!({"editor": "code", "terminal": null})
    );

    let tools = sidecar.call(
        4,
        "get_git_tools",
        serde_json::json!({"repoPath": repo_path}),
    );
    let diff = &tools["result"]["diffTool"];
    assert_eq!(diff["name"], "meld");
    assert_eq!(diff["source"], "Global");
    assert_eq!(diff["command"], "meld $LOCAL $REMOTE");
    assert_eq!(diff["viaMergeTool"], false);
    // The repository's own merge.tool is reported, but ignored.
    let merge = &tools["result"]["mergeTool"];
    assert_eq!(merge["name"], "kdiff3");
    assert_eq!(merge["source"], "Local");
    assert_eq!(merge["command"], serde_json::Value::Null);
    assert!(merge["problem"]
        .as_str()
        .unwrap()
        .contains("only in this repository's git config"));
}

#[test]
fn read_file_version_and_repo_workdir_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    write_file(dir.path(), "a.txt", "hello\n");
    write_file(dir.path(), "sub/b.txt", "b\n");
    commit_all(&repo, "base");
    let repo_path = dir.path().join("sub").to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let head = sidecar.call(
        2,
        "read_file_version",
        serde_json::json!({"repoPath": repo_path, "path": "a.txt", "version": {"kind": "Head"}}),
    );
    assert_eq!(head["result"], serde_json::json!({"text": "hello\n"}));
    let missing = sidecar.call(
        3,
        "read_file_version",
        serde_json::json!({"repoPath": repo_path, "path": "nope.txt", "version": {"kind": "Index"}}),
    );
    assert_eq!(missing["result"], serde_json::json!({"text": null}));
    let bad_stage = sidecar.call(
        4,
        "read_file_version",
        serde_json::json!({"repoPath": repo_path, "path": "a.txt", "version": {"kind": "Stage", "stage": 0}}),
    );
    assert_eq!(bad_stage["error"]["message"], "stage must be 1, 2 or 3");
    let escape = sidecar.call(
        5,
        "read_file_version",
        serde_json::json!({"repoPath": repo_path, "path": "../a.txt", "version": {"kind": "Head"}}),
    );
    assert_eq!(escape["error"]["message"], "Invalid path.");
    let workdir = sidecar.call(
        6,
        "repo_workdir",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        std::path::Path::new(workdir["result"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        dir.path().canonicalize().unwrap()
    );
}

#[test]
fn root_files_are_listed_and_created_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, _repo) = init_repo();
    write_file(dir.path(), ".gitattributes", "* text=auto\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let files = sidecar.call(
        2,
        "get_root_files",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(files["result"], serde_json::json!([".gitattributes"]));
    let created = sidecar.call(
        3,
        "create_root_file",
        serde_json::json!({"repoPath": repo_path, "name": ".gitignore"}),
    );
    assert_eq!(created["result"], serde_json::Value::Null, "{created}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(),
        ""
    );
    let refused = sidecar.call(
        4,
        "create_root_file",
        serde_json::json!({"repoPath": repo_path, "name": "sub/.gitignore"}),
    );
    assert_eq!(
        refused["error"]["message"],
        "Only .gitignore and .gitattributes can be created."
    );
    let files = sidecar.call(
        5,
        "get_root_files",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        files["result"],
        serde_json::json!([".gitignore", ".gitattributes"])
    );
}

/// #1418: the extension host asks for `.git/info/exclude`'s path (created when missing), then
/// opens it in VSCode. #1420: forgetting a recorded resolution goes through the sidecar.
#[test]
fn info_exclude_and_forget_resolution_go_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, _repo) = init_repo();
    let _ = std::fs::remove_dir_all(dir.path().join(".git/info"));
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let exclude = sidecar.call(
        2,
        "info_exclude_file",
        serde_json::json!({"repoPath": repo_path}),
    );
    let path = exclude["result"]
        .as_str()
        .unwrap_or_else(|| panic!("{exclude}"));
    assert_eq!(
        std::path::Path::new(path).canonicalize().unwrap(),
        dir.path().join(".git/info/exclude").canonicalize().unwrap()
    );
    assert_eq!(std::fs::read(path).unwrap(), b"");

    write_file(dir.path(), "a.txt", "a\n");
    let refused = sidecar.call(
        3,
        "forget_resolution",
        serde_json::json!({"repoPath": repo_path, "path": "a.txt"}),
    );
    assert_eq!(
        refused["error"]["message"], "rerere is off in this repository.",
        "{refused}"
    );
}

#[test]
fn mark_resolved_round_trips_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    commit_all(&repo, "base");
    let main = git_core::branch::list_branches(&repo).unwrap()[0]
        .name
        .clone();
    git_core::branch::create_branch(&repo, "feature", "HEAD").unwrap();
    write_file(dir.path(), "a.txt", "theirs\n");
    commit_all(&repo, "feature");
    git_core::branch::switch_branch(&repo, &main).unwrap();
    write_file(dir.path(), "a.txt", "ours\n");
    commit_all(&repo, "main");
    git_core::merge::start_merge(&repo, "feature", git_core::merge::MergeOptions::default())
        .unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let check = sidecar.call(
        20,
        "check_merge_target",
        serde_json::json!({"repoPath": repo_path, "path": "a.txt"}),
    );
    assert_eq!(check["result"], serde_json::Value::Null);
    let no_conflict = sidecar.call(
        21,
        "check_merge_target",
        serde_json::json!({"repoPath": repo_path, "path": "missing.txt"}),
    );
    assert_eq!(
        no_conflict["error"]["message"],
        "no conflict found for path 'missing.txt'"
    );
    let blocked = sidecar.call(
        2,
        "mark_resolved",
        serde_json::json!({"repoPath": repo_path, "path": "a.txt", "force": false}),
    );
    assert_eq!(blocked["result"], "MarkersRemain");
    write_file(dir.path(), "a.txt", "merged\n");
    let outcome = sidecar.call(
        3,
        "mark_resolved",
        serde_json::json!({"repoPath": repo_path, "path": "a.txt", "force": false}),
    );
    assert_eq!(outcome["result"], "Resolved");
}

#[test]
fn cherry_pick_many_conflicts_then_continue_and_whole_file_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    commit_all(&repo, "base");
    let base = repo.head().unwrap().shorthand().unwrap().to_string();
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("feature", &head, false).unwrap();
    }
    repo.set_head("refs/heads/feature").unwrap();
    write_file(dir.path(), "a.txt", "feature\n");
    commit_all(&repo, "feature edit");
    let feature_tip = repo.head().unwrap().target().unwrap().to_string();
    repo.set_head(&format!("refs/heads/{base}")).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    write_file(dir.path(), "a.txt", "main\n");
    commit_all(&repo, "main edit");

    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({ "path": repo_path }));

    let started = sidecar.call(
        2,
        "cherry_pick_many",
        serde_json::json!({ "repoPath": repo_path, "commitIds": [feature_tip] }),
    );
    assert_eq!(started["result"]["kind"], "Conflicted");
    assert_eq!(started["result"]["progress"]["totalSteps"], 1);
    let head = sidecar.call(
        3,
        "get_head_info",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(head["result"]["sequence"]["currentStep"], 1);
    assert_eq!(head["result"]["sequence"]["kind"], "CherryPick");

    let refused = sidecar.call(
        4,
        "cherry_pick",
        serde_json::json!({ "repoPath": repo_path, "commitId": feature_tip, "mainline": null }),
    );
    assert_eq!(
        refused["error"]["message"],
        "Finish or abort the current merge/cherry-pick/revert/rebase first."
    );
    sidecar.call(
        5,
        "resolve_whole_file",
        serde_json::json!({ "repoPath": repo_path, "path": "a.txt", "side": "Theirs" }),
    );
    let done = sidecar.call(
        6,
        "continue_sequence",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(
        done["result"],
        serde_json::json!({ "kind": "Completed", "applied": 1, "skipped": [] })
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "feature\n"
    );
    let aborted = sidecar.call(
        7,
        "abort_sequence",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(
        aborted["error"]["message"],
        "No cherry-pick or revert is in progress."
    );
    let reverted = sidecar.call(
        8,
        "revert_many",
        serde_json::json!({ "repoPath": repo_path, "commitIds": [feature_tip] }),
    );
    assert_eq!(reverted["result"]["kind"], "Completed");
    let head = sidecar.call(
        9,
        "get_head_info",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(head["result"]["sequence"], serde_json::Value::Null);
}

#[test]
fn a_merge_commit_is_picked_with_a_mainline_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    commit_all(&repo, "base");
    let merge_id = {
        let base = repo.head().unwrap().peel_to_commit().unwrap();
        let sig = repo.signature().unwrap();
        let mut builder = repo.treebuilder(Some(&base.tree().unwrap())).unwrap();
        builder
            .insert("f.txt", repo.blob(b"f\n").unwrap(), 0o100644)
            .unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        let side = repo
            .commit(None, &sig, &sig, "side", &tree, &[&base])
            .unwrap();
        let side = repo.find_commit(side).unwrap();
        repo.commit(None, &sig, &sig, "merge side", &tree, &[&base, &side])
            .unwrap()
            .to_string()
    };
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({ "path": repo_path }));
    let refused = sidecar.call(
        2,
        "cherry_pick",
        serde_json::json!({ "repoPath": repo_path, "commitId": merge_id }),
    );
    assert_eq!(
        refused["error"]["message"],
        "This is a merge commit. Choose which parent to apply it against."
    );
    let picked = sidecar.call(
        3,
        "cherry_pick",
        serde_json::json!({ "repoPath": repo_path, "commitId": merge_id, "mainline": 1 }),
    );
    assert_eq!(picked["result"]["kind"], "Committed");
    assert!(dir.path().join("f.txt").exists());
}

#[test]
fn file_sides_trailers_and_commit_message_settings_round_trip_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "img.png", "foo");
    commit_all(&repo, "first");
    write_file(dir.path(), "img.png", "foobar");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let sides = sidecar.call(
        2,
        "get_file_sides",
        serde_json::json!({"repoPath": repo_path, "path": "img.png", "source": {"kind": "Unstaged"}}),
    );
    assert_eq!(
        sides["result"],
        serde_json::json!({
            "old": {"kind": "Loaded", "size": 3, "base64": "Zm9v", "mime": null},
            "new": {"kind": "Loaded", "size": 6, "base64": "Zm9vYmFy", "mime": null},
        })
    );
    let head = repo.head().unwrap().target().unwrap().to_string();
    let commit_sides = sidecar.call(
        3,
        "get_file_sides",
        serde_json::json!({
            "repoPath": repo_path,
            "path": "img.png",
            "source": {"kind": "Range", "fromId": head, "toId": null, "oldPath": null},
        }),
    );
    assert_eq!(commit_sides["result"]["new"]["base64"], "Zm9vYmFy");

    sidecar.call(
        4,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "img.png"}),
    );
    let committed = sidecar.call(
        5,
        "commit",
        serde_json::json!({
            "repoPath": repo_path,
            "message": "Grow",
            "trailers": [{"key": "Co-authored-by", "value": "Ada <ada@x.org>"}],
        }),
    );
    let commit_id = committed["result"]["commitId"]
        .as_str()
        .unwrap()
        .to_string();
    let message = sidecar.call(
        6,
        "get_commit_message",
        serde_json::json!({"repoPath": repo_path, "commitId": commit_id}),
    );
    assert_eq!(
        message["result"],
        serde_json::json!("Grow\n\nCo-authored-by: Ada <ada@x.org>\n")
    );

    let amended = sidecar.call(
        7,
        "amend_commit",
        serde_json::json!({
            "repoPath": repo_path,
            "message": "Grow",
            "author": {"name": "Bob", "email": "bob@x.org"},
            "trailers": [],
        }),
    );
    assert_eq!(amended["result"]["kind"], "Committed");
    let authors = sidecar.call(
        8,
        "list_recent_authors",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(
        authors["result"],
        serde_json::json!([{"name": "Bob", "email": "bob@x.org"}])
    );

    let settings = sidecar.call(9, "get_commit_message_settings", serde_json::json!({}));
    assert_eq!(
        settings["result"],
        serde_json::json!({"summaryLimit": 50, "bodyRulers": [72], "showRuler": true, "spellCheck": true})
    );
    sidecar.call(
        10,
        "set_commit_message_settings",
        serde_json::json!({"settings": {"summaryLimit": 5, "bodyRulers": [80], "showRuler": false, "spellCheck": true}}),
    );
    let settings = sidecar.call(11, "get_commit_message_settings", serde_json::json!({}));
    assert_eq!(
        settings["result"],
        serde_json::json!({"summaryLimit": 10, "bodyRulers": [80], "showRuler": false, "spellCheck": true})
    );
}

#[test]
fn amend_commit_message_only_rewords_head_and_keeps_the_staged_change_out() {
    // Reword… on HEAD (#981): `messageOnly` replaces the message only; what is staged stays
    // staged and out of HEAD.
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "first");
    write_file(dir.path(), "a.txt", "two\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    sidecar.call(
        2,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "a.txt"}),
    );

    let reworded = sidecar.call(
        3,
        "amend_commit",
        serde_json::json!({
            "repoPath": repo_path,
            "message": "Reworded",
            "noVerify": false,
            "author": null,
            "trailers": [],
            "messageOnly": true,
        }),
    );
    assert_eq!(reworded["result"]["kind"], "Committed");

    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.summary().unwrap(), Some("Reworded"));
    assert_eq!(head.parent_count(), 0);
    let blob = head
        .tree()
        .unwrap()
        .get_path(std::path::Path::new("a.txt"))
        .unwrap()
        .to_object(&repo)
        .unwrap()
        .peel_to_blob()
        .unwrap();
    assert_eq!(blob.content(), b"one\n");
    let status = sidecar.call(4, "get_status", serde_json::json!({"repoPath": repo_path}));
    assert_eq!(
        status["result"],
        serde_json::json!([{"path": "a.txt", "oldPath": null, "staged": true, "kind": "Modified", "indexExecutable": false}])
    );
}

#[test]
fn a_staged_rename_round_trips_its_old_path() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "old.txt", "one\ntwo\nthree\nfour\n");
    commit_all(&repo, "initial commit");
    std::fs::remove_file(dir.path().join("old.txt")).unwrap();
    write_file(dir.path(), "new.txt", "one\nTWO\nthree\nfour\n");
    let mut index = repo.index().unwrap();
    index.remove_path(std::path::Path::new("old.txt")).unwrap();
    index.add_path(std::path::Path::new("new.txt")).unwrap();
    index.write().unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let status = sidecar.call(2, "get_status", serde_json::json!({"repoPath": repo_path}));
    assert_eq!(
        status["result"],
        serde_json::json!([{"path": "new.txt", "oldPath": "old.txt", "staged": true, "kind": "Renamed", "indexExecutable": false}])
    );

    let diff = sidecar.call(
        3,
        "get_working_diff",
        serde_json::json!({"repoPath": repo_path, "path": "new.txt", "staged": true, "oldPath": "old.txt", "opts": {"ignoreWhitespace": false, "contextLines": 3, "algorithm": "Default"}}),
    );
    let hunks = diff["result"]
        .as_array()
        .expect("working diff result array");
    assert_eq!(hunks.len(), 1);
    let edits: Vec<_> = hunks[0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|line| line["origin"] != "Context")
        .map(|line| line["content"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(edits, vec!["two\n".to_string(), "TWO\n".to_string()]);
}

/// `base` → `a` (a.txt) → `b` (b.txt) on the checked-out branch; returns `(onto, a, b)`.
fn base_a_b(dir: &std::path::Path, repo: &git2::Repository) -> (String, String, String) {
    write_file(dir, "base.txt", "base\n");
    commit_all(repo, "base");
    let onto = repo.head().unwrap().target().unwrap().to_string();
    write_file(dir, "a.txt", "a\n");
    commit_all(repo, "a");
    let a = repo.head().unwrap().target().unwrap().to_string();
    write_file(dir, "b.txt", "b\n");
    commit_all(repo, "b");
    let b = repo.head().unwrap().target().unwrap().to_string();
    (onto, a, b)
}

#[test]
fn a_paused_rebase_survives_a_sidecar_restart() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    let (onto, a, b) = base_a_b(dir.path(), &repo);
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    {
        let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
        sidecar.call(1, "open_repo", serde_json::json!({ "path": repo_path }));
        let started = sidecar.call(
            2,
            "start_rebase",
            serde_json::json!({
                "repoPath": repo_path,
                "onto": onto,
                "plan": [
                    {"commitId": a, "action": {"kind": "Edit"}, "combinedMessage": null},
                    {"commitId": b, "action": {"kind": "Pick"}, "combinedMessage": null},
                ],
            }),
        );
        assert_eq!(started["result"]["kind"], "PausedForEdit");
    } // kill + wait: the VSCode window reloads

    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({ "path": repo_path }));
    let head = sidecar.call(
        2,
        "get_head_info",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(
        head["result"]["rebase"],
        serde_json::json!({
            "branch": branch,
            "onto": onto,
            "currentStep": 1,
            "totalSteps": 2,
            "health": { "kind": "Paused" },
            "editing": a,
            "splitParts": 0,
        })
    );
    let done = sidecar.call(
        3,
        "rebase_continue",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(done["result"]["kind"], "Done");
    let head = sidecar.call(
        4,
        "get_head_info",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(head["result"]["rebase"], serde_json::Value::Null);
}

#[test]
fn a_sequence_finished_after_a_sidecar_restart_is_one_undo_entry() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    commit_all(&repo, "base");
    let base = repo.head().unwrap().shorthand().unwrap().to_string();
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("feature", &head, false).unwrap();
    }
    repo.set_head("refs/heads/feature").unwrap();
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "feature add");
    let first = repo.head().unwrap().target().unwrap().to_string();
    write_file(dir.path(), "a.txt", "feature\n");
    commit_all(&repo, "feature edit");
    let second = repo.head().unwrap().target().unwrap().to_string();
    repo.set_head(&format!("refs/heads/{base}")).unwrap();
    repo.checkout_head(Some(
        git2::build::CheckoutBuilder::new()
            .force()
            .remove_untracked(true),
    ))
    .unwrap();
    write_file(dir.path(), "a.txt", "main\n");
    commit_all(&repo, "main edit");
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    {
        let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
        sidecar.call(1, "open_repo", serde_json::json!({ "path": repo_path }));
        let started = sidecar.call(
            2,
            "cherry_pick_many",
            serde_json::json!({ "repoPath": repo_path, "commitIds": [first, second] }),
        );
        assert_eq!(started["result"]["kind"], "Conflicted");
    }

    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({ "path": repo_path }));
    sidecar.call(
        2,
        "resolve_whole_file",
        serde_json::json!({ "repoPath": repo_path, "path": "a.txt", "side": "Theirs" }),
    );
    let done = sidecar.call(
        3,
        "continue_sequence",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(done["result"]["kind"], "Completed");
    let undo = sidecar.call(
        4,
        "get_undo_state",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(undo["result"]["undo"], "Cherry-pick 2 commits");
}

/// #473: `start_rebase`'s optional `edit` names a one-click history edit's undo entry.
#[test]
fn start_rebase_with_an_edit_records_its_undo_label() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    let (onto, a, b) = base_a_b(dir.path(), &repo);
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({ "path": repo_path }));
    let started = sidecar.call(
        2,
        "start_rebase",
        serde_json::json!({
            "repoPath": repo_path,
            "onto": onto,
            "plan": [
                {"commitId": a, "action": {"kind": "Drop"}, "combinedMessage": null},
                {"commitId": b, "action": {"kind": "Pick"}, "combinedMessage": null},
            ],
            "edit": {"kind": "Drop", "commitId": a},
        }),
    );
    assert_eq!(started["result"]["kind"], "Done");
    let undo = sidecar.call(
        3,
        "get_undo_state",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(undo["result"]["undo"], format!("Drop {}", &a[..7]));
}

#[test]
fn abort_rebase_reports_whether_head_went_back_to_the_branch() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    let (onto, a, _) = base_a_b(dir.path(), &repo);
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({ "path": repo_path }));
    let started = sidecar.call(
        2,
        "start_rebase",
        serde_json::json!({
            "repoPath": repo_path,
            "onto": onto,
            "plan": [{"commitId": a, "action": {"kind": "Edit"}, "combinedMessage": null}],
        }),
    );
    assert_eq!(started["result"]["kind"], "PausedForEdit");
    let aborted = sidecar.call(
        3,
        "abort_rebase",
        serde_json::json!({ "repoPath": repo_path }),
    );
    assert_eq!(aborted["result"], serde_json::json!({ "restored": true }));
}

/// #172: the Tauri app and the VSCode extension share one repository's undo history. A merge
/// started in one sidecar process and finished in another is one entry, seen by both.
#[test]
fn a_merge_finished_in_a_second_sidecar_is_one_undo_entry() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "base\n");
    commit_all(&repo, "base");
    let base = repo.head().unwrap().shorthand().unwrap().to_string();
    {
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("side", &head, false).unwrap();
    }
    repo.set_head("refs/heads/side").unwrap();
    write_file(dir.path(), "a.txt", "side\n");
    commit_all(&repo, "side edit");
    repo.set_head(&format!("refs/heads/{base}")).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    write_file(dir.path(), "a.txt", "main\n");
    commit_all(&repo, "main edit");
    let main_tip = repo.head().unwrap().target().unwrap();
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    let path = serde_json::json!({ "repoPath": repo_path });

    let mut first = Sidecar::spawn_with_config_dir(&config_dir);
    let mut second = Sidecar::spawn_with_config_dir(&config_dir);
    first.call(1, "open_repo", serde_json::json!({ "path": repo_path }));
    second.call(1, "open_repo", serde_json::json!({ "path": repo_path }));

    let started = first.call(
        2,
        "start_merge",
        serde_json::json!({
            "repoPath": repo_path,
            "branchName": "side",
            "options": {"fastForward": "Allow", "squash": false}
        }),
    );
    assert_eq!(started["result"]["kind"], "Conflicted", "{started}");

    let resolved = second.call(
        2,
        "resolve_whole_file",
        serde_json::json!({ "repoPath": repo_path, "path": "a.txt", "side": "Ours" }),
    );
    assert!(resolved.get("error").is_none(), "{resolved}");
    let committed = second.call(
        3,
        "commit",
        serde_json::json!({ "repoPath": repo_path, "message": "Merge side" }),
    );
    assert!(committed.get("error").is_none(), "{committed}");

    for (sidecar, id) in [(&mut first, 10), (&mut second, 10)] {
        let state = sidecar.call(id, "get_undo_state", path.clone());
        assert_eq!(state["result"]["undo"], "Merge side", "{state}");
    }
    let undone = first.call(11, "undo_last", path.clone());
    assert_eq!(
        undone["result"],
        serde_json::json!({"kind": "Done", "label": "Merge side"})
    );
    let repo = git2::Repository::open(dir.path()).unwrap();
    assert_eq!(repo.head().unwrap().target().unwrap(), main_tip);
}

/// `get_change_stamp` answers both parts (#685): editing a file changes `workTree` only.
#[test]
fn get_change_stamp_reports_its_two_parts() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "first commit");
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let params = serde_json::json!({"repoPath": repo_path});

    let clean = sidecar.call(2, "get_change_stamp", params.clone());
    assert!(clean["result"]["refs"].is_string(), "{clean}");
    assert!(clean["result"]["workTree"].is_string(), "{clean}");

    write_file(dir.path(), "file.txt", "v2, longer");
    let edited = sidecar.call(3, "get_change_stamp", params);
    assert_eq!(edited["result"]["refs"], clean["result"]["refs"]);
    assert_ne!(edited["result"]["workTree"], clean["result"]["workTree"]);
}

/// `get_status_with_stamp` (#841) answers what `get_status` and `get_change_stamp` do.
#[test]
fn get_status_with_stamp_answers_the_status_and_the_stamp() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "first commit");
    drop(repo);
    write_file(dir.path(), "file.txt", "v2, longer");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let params = serde_json::json!({"repoPath": repo_path});

    let read = sidecar.call(2, "get_status_with_stamp", params.clone());
    let status = sidecar.call(3, "get_status", params.clone());
    let stamp = sidecar.call(4, "get_change_stamp", params);

    assert_eq!(read["result"]["status"][0]["path"], "file.txt", "{read}");
    assert!(read["result"]["stamp"]["refs"].is_string(), "{read}");
    assert_eq!(read["result"]["status"], status["result"], "{read}");
    assert_eq!(read["result"]["stamp"], stamp["result"], "{read}");
}

/// `get_commit_graph` pages (#685): `nextCursor` resumes, an absent cursor starts at the top, and a
/// cursor of another walk answers `stale`.
#[test]
fn get_commit_graph_pages_with_a_cursor() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "first commit");
    write_file(dir.path(), "file.txt", "v2");
    commit_all(&repo, "second commit");
    drop(repo);
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let selection = serde_json::json!({"local": null, "remote": []});

    let first = sidecar.call(
        2,
        "get_commit_graph",
        serde_json::json!({"repoPath": repo_path, "limit": 1, "selection": selection}),
    );
    assert_eq!(first["result"]["commits"][0]["summary"], "second commit");
    assert_eq!(first["result"]["stale"], false);
    let cursor = first["result"]["nextCursor"].clone();
    assert!(cursor.is_string(), "{first}");

    let second = sidecar.call(
        3,
        "get_commit_graph",
        serde_json::json!({"repoPath": repo_path, "limit": 1, "selection": selection, "cursor": cursor}),
    );
    assert_eq!(second["result"]["commits"][0]["summary"], "first commit");
    assert_eq!(second["result"]["nextCursor"], serde_json::Value::Null);

    let collapsed = serde_json::json!({"local": null, "remote": [], "firstParent": true});
    let stale = sidecar.call(
        4,
        "get_commit_graph",
        serde_json::json!({"repoPath": repo_path, "limit": 1, "selection": collapsed, "cursor": cursor}),
    );
    assert_eq!(stale["result"]["stale"], true, "{stale}");
    assert_eq!(stale["result"]["commits"], serde_json::json!([]));
}

#[test]
fn multi_path_staging_and_ignore_round_trip_through_the_sidecar() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "seed.txt", "s\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "a.txt", "a\n");
    write_file(dir.path(), "b.txt", "b\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let staged = sidecar.call(
        2,
        "stage_paths",
        serde_json::json!({"repoPath": repo_path, "paths": ["a.txt", "b.txt"]}),
    );
    assert_eq!(staged["result"], serde_json::Value::Null, "{staged}");
    let undo = sidecar.call(
        3,
        "get_undo_state",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(undo["result"]["undo"], "Stage 2 files", "{undo}");

    let unstaged = sidecar.call(
        4,
        "unstage_paths",
        serde_json::json!({"repoPath": repo_path, "paths": ["a.txt", "b.txt"]}),
    );
    assert_eq!(unstaged["result"], serde_json::Value::Null, "{unstaged}");

    let ignored = sidecar.call(
        5,
        "ignore_paths",
        serde_json::json!({"repoPath": repo_path, "patterns": ["a.txt", "b.txt"]}),
    );
    assert_eq!(ignored["result"], serde_json::Value::Null, "{ignored}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(),
        "a.txt\nb.txt\n"
    );
}

/// #888: `list_operations` answers the repository's operation log, newest first, and from then
/// on every entry added or ended is an `operationLog` notification naming the page's `repo`.
#[test]
fn the_operation_log_lists_and_notifies_through_the_sidecar() {
    let (dir, _repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    write_file(dir.path(), "b.txt", "b");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    // Before any listing, a change sends no notification: the next line is the response.
    let staged = sidecar.call(
        2,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "a.txt"}),
    );
    assert_eq!(staged["id"], 2, "{staged}");

    let listed = sidecar.call(
        3,
        "list_operations",
        serde_json::json!({"repoPath": repo_path, "before": null, "limit": 10}),
    );
    let page = &listed["result"];
    let repo = page["repo"].as_str().expect("repo key").to_string();
    assert_eq!(page["hasMore"], false, "{page}");
    let entries = page["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 1, "{page}");
    assert_eq!(entries[0]["name"], "Stage");
    assert_eq!(entries[0]["target"], "a.txt");
    assert_eq!(entries[0]["outcome"], "Succeeded");
    assert!(entries[0]["startedAt"].is_number());
    assert!(entries[0]["durationMs"].is_number());
    assert_eq!(entries[0]["rerun"], serde_json::Value::Null);
    let first_id = entries[0]["id"].as_u64().expect("id");

    let (response, mut notifications) = sidecar.call_and_collect_notifications(
        4,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "b.txt"}),
        false,
    );
    assert_eq!(response["result"], serde_json::Value::Null, "{response}");
    // The entry's start and its end: two notifications, either side of the response.
    while notifications.len() < 2 {
        notifications.push(sidecar.read_line());
    }
    for notification in &notifications {
        assert_eq!(notification["method"], "operationLog", "{notification}");
        assert!(notification.get("id").is_none());
        assert_eq!(notification["params"]["repo"], repo.as_str());
    }
    let new_id = notifications[0]["params"]["entryId"]
        .as_u64()
        .expect("entry id");
    assert_eq!(notifications[1]["params"]["entryId"], new_id);
    assert!(new_id > first_id);

    // Older than the newest entry: the first one alone.
    let older = sidecar.call(
        5,
        "list_operations",
        serde_json::json!({"repoPath": repo_path, "before": new_id, "limit": 10}),
    );
    let older_entries = older["result"]["entries"].as_array().expect("entries");
    assert_eq!(older_entries.len(), 1, "{older}");
    assert_eq!(older_entries[0]["id"], first_id);
}

#[test]
fn list_operations_on_an_unopened_repo_returns_an_error() {
    let mut sidecar = Sidecar::spawn();
    let response = sidecar.call(
        1,
        "list_operations",
        serde_json::json!({"repoPath": "/not/open", "before": null, "limit": 10}),
    );
    assert!(response["error"].is_object(), "{response}");
}

// #1255 and #1254 across the wire: the selection's `order`, each row's `authorTimestamp`, and
// each stash's `baseId`.
#[test]
fn graph_order_author_dates_and_stash_bases_round_trip_through_the_sidecar() {
    let (dir, mut repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1");
    commit_all(&repo, "initial commit");
    let base_id = {
        let base = repo.head().unwrap().peel_to_commit().unwrap();
        let tree = base.tree().unwrap();
        let at = |seconds: i64| {
            git2::Signature::new(
                "Test User",
                "test@example.com",
                &git2::Time::new(seconds, 0),
            )
            .unwrap()
        };
        // Authored first, committed last: first by commit date, last by author date.
        let early = repo
            .commit(
                None,
                &at(1_000),
                &at(3_000),
                "early author",
                &tree,
                &[&base],
            )
            .unwrap();
        let late = repo
            .commit(None, &at(2_000), &at(2_000), "late author", &tree, &[&base])
            .unwrap();
        repo.reference("refs/heads/early", early, true, "test")
            .unwrap();
        repo.reference("refs/heads/late", late, true, "test")
            .unwrap();
        base.id().to_string()
    };
    write_file(dir.path(), "file.txt", "v2");
    git_core::stash::save_stash(&mut repo, &git_core::stash::StashOptions::default()).unwrap();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let graph = |sidecar: &mut Sidecar, id: u64, order: &str| {
        let selection =
            serde_json::json!({"local": ["early", "late"], "remote": [], "order": order});
        let reply = sidecar.call(
            id,
            "get_commit_graph",
            serde_json::json!({"repoPath": repo_path, "limit": 10, "selection": selection}),
        );
        let summaries: Vec<String> = reply["result"]["commits"]
            .as_array()
            .unwrap_or_else(|| panic!("{reply}"))
            .iter()
            .map(|commit| commit["summary"].as_str().unwrap().to_string())
            .collect();
        (reply, summaries)
    };

    let (by_commit, commit_order) = graph(&mut sidecar, 2, "CommitDate");
    let (_, author_order) = graph(&mut sidecar, 3, "AuthorDate");
    let stashes = sidecar.call(
        4,
        "list_stashes",
        serde_json::json!({"repoPath": repo_path}),
    );

    assert_eq!(
        commit_order[..2],
        ["early author", "late author"],
        "{by_commit}"
    );
    assert_eq!(author_order[..2], ["late author", "early author"]);
    let early_row = &by_commit["result"]["commits"][0];
    assert_eq!(early_row["timestamp"], 3_000, "{early_row}");
    assert_eq!(early_row["authorTimestamp"], 1_000, "{early_row}");
    assert_eq!(
        stashes["result"][0]["baseId"],
        base_id.as_str(),
        "{stashes}"
    );
}

/// The extension host's half of "Export as archive…" (#1303): after its save dialog it sends
/// `write_archive` with the picked path; progress arrives as `archiveProgress` notifications
/// before the answer.
#[test]
fn write_archive_writes_the_export_and_reports_progress_through_the_sidecar() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    write_file(dir.path(), "b.txt", "b\n");
    commit_all(&repo, "initial");
    let commit_id = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    let repo_path = dir.path().to_str().unwrap().to_string();
    let out = tempfile::TempDir::new().unwrap();
    let destination = out.path().join("export.zip");
    let mut sidecar = Sidecar::spawn_with_config_dir(&config_dir);
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));
    let request = serde_json::json!({
        "operationId": "export-1",
        "commitId": commit_id,
        "folder": null,
        "prefix": "project/",
        "format": "TarGz",
        "suggestedName": "repo-abc1234.tar.gz",
    });

    let (response, notifications) = sidecar.call_and_collect_notifications(
        2,
        "write_archive",
        serde_json::json!({
            "repoPath": repo_path,
            "request": request,
            "destination": destination.to_str().unwrap(),
        }),
        false,
    );
    assert_eq!(
        response["result"],
        serde_json::json!({
            "path": destination.to_str().unwrap(),
            "format": "Zip",
            "files": 2,
        }),
        "{response}"
    );
    assert!(!notifications.is_empty());
    assert!(notifications
        .iter()
        .all(|line| line["method"] == "archiveProgress"));
    assert_eq!(
        notifications.last().unwrap()["params"],
        serde_json::json!({"operationId": "export-1", "done": 2, "total": 2})
    );
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&destination).unwrap()).unwrap();
    let names: Vec<String> = (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().unwrap().to_string())
        .collect();
    assert_eq!(names, ["project/", "project/a.txt", "project/b.txt"]);

    let relative = sidecar.call(
        3,
        "write_archive",
        serde_json::json!({
            "repoPath": repo_path,
            "request": request,
            "destination": "export.zip",
        }),
    );
    assert_eq!(
        relative["error"]["message"],
        "the save destination must be an absolute path"
    );
}

/// #1278: bisect start, mark and reset with their parameters as the webview sends them, and the
/// bisect in `get_head_info`.
#[test]
fn bisect_round_trips_through_the_sidecar() {
    let (dir, repo) = init_repo();
    let mut ids = Vec::new();
    for i in 1..=4 {
        write_file(dir.path(), "a.txt", &format!("{i}"));
        commit_all(&repo, &format!("c{i}"));
        ids.push(repo.head().unwrap().target().unwrap().to_string());
    }
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    let started = sidecar.call(
        2,
        "bisect_start",
        serde_json::json!({"repoPath": repo_path, "bad": ids[3], "good": null}),
    );
    assert!(started.get("error").is_none(), "{started}");
    assert_eq!(started["result"], serde_json::Value::Null, "{started}");
    let marked = sidecar.call(
        3,
        "bisect_mark",
        serde_json::json!({"repoPath": repo_path, "mark": "Good", "commitId": ids[0]}),
    );
    assert!(marked.get("error").is_none(), "{marked}");
    assert_eq!(marked["result"], serde_json::Value::Null, "{marked}");
    let head = sidecar.call(
        4,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    let bisect = &head["result"]["bisect"];
    assert_eq!(bisect["bad"], ids[3], "{head}");
    assert_eq!(bisect["good"], serde_json::json!([ids[0]]), "{head}");
    assert_eq!(bisect["termGood"], "good", "{head}");
    assert!(bisect["progress"]["revisionsLeft"].is_number(), "{head}");

    let reset = sidecar.call(
        5,
        "bisect_reset",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert!(reset.get("error").is_none(), "{reset}");
    assert_eq!(reset["result"], serde_json::Value::Null, "{reset}");
    let head = sidecar.call(
        6,
        "get_head_info",
        serde_json::json!({"repoPath": repo_path}),
    );
    assert_eq!(head["result"]["bisect"], serde_json::Value::Null, "{head}");
    assert_eq!(head["result"]["headId"], ids[3], "{head}");
}

#[cfg(unix)]
impl Sidecar {
    /// The response to request `id`, skipping notifications (`hookProgress`) and other answers.
    fn response_to(&mut self, id: u64) -> serde_json::Value {
        loop {
            let message = self.read_response();
            if message["id"] == id {
                return message;
            }
        }
    }
}

/// VSCode's Restricted Mode: `set_workspace_trust` (sent by the extension host before the
/// webview's requests) reaches the open repository's worker before the next request runs, so a
/// commit sent right after it is refused when a hook would run; trust granted later lets it run.
#[cfg(unix)]
#[test]
fn an_untrusted_workspace_refuses_a_commit_a_hook_would_run_for() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "first");
    let marker = repo.path().join("pre-commit-ran");
    let hook = repo.path().join("hooks").join("pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    write_file(dir.path(), "a.txt", "changed\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn();
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    sidecar.send(
        2,
        "set_workspace_trust",
        serde_json::json!({"trusted": false}),
    );
    sidecar.send(
        3,
        "commit",
        serde_json::json!({"repoPath": repo_path, "message": "second", "all": true}),
    );
    let told = sidecar.response_to(2);
    let refused = sidecar.response_to(3);

    assert!(told.get("error").is_none(), "{told}");
    assert_eq!(told["result"], serde_json::Value::Null, "{told}");
    assert_eq!(
        refused["error"]["message"],
        "The repository's pre-commit hook doesn't run in an untrusted workspace. \
         Trust this workspace to run it.",
        "{refused}"
    );
    assert!(!marker.exists(), "the hook ran");

    sidecar.send(
        4,
        "set_workspace_trust",
        serde_json::json!({"trusted": true}),
    );
    sidecar.send(
        5,
        "commit",
        serde_json::json!({"repoPath": repo_path, "message": "second", "all": true}),
    );
    let committed = sidecar.response_to(5);

    assert_eq!(committed["result"]["kind"], "Committed", "{committed}");
    assert!(marker.exists(), "the hook didn't run");
}

/// Restricted Mode (#1470): a filter driver runs a configured command, as a hook does, so none
/// runs in an untrusted workspace, not even one from the user's own config; the file is refused
/// as under a driver Browsitory doesn't run. Trust granted later lets it run.
#[test]
fn an_untrusted_workspace_runs_no_filter_driver() {
    let (_guard, config_dir) = ConfigDirGuard::new();
    let home = tempfile::TempDir::new().unwrap();
    std::fs::write(
        home.path().join(".gitconfig"),
        "[filter \"rot\"]\n\tclean = tr A-Za-z N-ZA-Mn-za-m\n\tsmudge = tr A-Za-z N-ZA-Mn-za-m\n",
    )
    .unwrap();
    let (dir, repo) = init_repo();
    write_file(dir.path(), ".gitattributes", "*.rot filter=rot\n");
    commit_all(&repo, "first");
    write_file(dir.path(), "a.rot", "Hello\n");
    let repo_path = dir.path().to_str().unwrap().to_string();
    let mut sidecar = Sidecar::spawn_with_home(&config_dir, home.path());
    sidecar.call(1, "open_repo", serde_json::json!({"path": repo_path}));

    sidecar.send(
        2,
        "set_workspace_trust",
        serde_json::json!({"trusted": false}),
    );
    sidecar.send(
        3,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "a.rot"}),
    );
    let refused = sidecar.response_to(3);

    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("'a.rot'") && message.contains("'rot'"),
        "{refused}"
    );

    sidecar.send(
        4,
        "set_workspace_trust",
        serde_json::json!({"trusted": true}),
    );
    sidecar.send(
        5,
        "stage_file",
        serde_json::json!({"repoPath": repo_path, "path": "a.rot"}),
    );
    let staged = sidecar.response_to(5);

    assert_eq!(staged["result"], serde_json::Value::Null, "{staged}");
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    let entry = index.get_path(std::path::Path::new("a.rot"), 0).unwrap();
    assert_eq!(repo.find_blob(entry.id).unwrap().content(), b"Uryyb\n");
}
