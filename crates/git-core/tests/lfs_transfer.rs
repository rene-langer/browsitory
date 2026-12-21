//! Git LFS transfers over HTTP (#1470): a checkout that writes a Git LFS file whose object isn't
//! in the repository's LFS store downloads it from the remote's LFS server through the batch API,
//! as git-lfs's smudge does; a push uploads the LFS objects of the commits it sends, as git-lfs's
//! `pre-push` does. Against `test_support::LfsServer`, through a host whose HTTP client is
//! `test_support::http_request`; the twins run git-lfs itself against the same server.
//!
//! Each test sets up the user's config of its repository (`common::user_config`) with Git LFS's
//! driver, as `git lfs install` writes it, and installs the host on its own thread.
mod common;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{commit_all, init_repo, write_file};
use git2::{Oid, Repository};
use git_core::lfs::{HttpBody, HttpRequest, HttpResponse, LfsHost};
use git_core::remote::{
    CredentialProvider, RemoteAuthMode, TransferProgress, TransferReporter,
    MISSING_CREDENTIAL_ERROR,
};
use tempfile::TempDir;
use test_support::LfsServer;

/// What the host saw of each request: its URL, proxy and whether it checks certificates.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    method: String,
    url: String,
    proxy: Option<String>,
    verify: bool,
    activity_timeout: Option<Duration>,
}

#[derive(Default)]
struct TestHost {
    sent: Mutex<Vec<Sent>>,
}

impl LfsHost for TestHost {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        self.sent.lock().unwrap().push(Sent {
            method: request.method.to_string(),
            url: request.url.clone(),
            proxy: request.proxy.clone(),
            verify: request.tls.verify,
            activity_timeout: request.activity_timeout,
        });
        let body = match request.body {
            HttpBody::Empty => Vec::new(),
            HttpBody::Bytes(bytes) => bytes,
            HttpBody::File { path, .. } => std::fs::read(path).map_err(|e| e.to_string())?,
        };
        let (status, body) = test_support::http_request(
            request.method,
            &request.url,
            &request.headers,
            &body,
            request.proxy.as_deref(),
        )?;
        Ok(HttpResponse {
            status,
            body: Box::new(Cursor::new(body)),
        })
    }

    fn credentials(&self, _profile: Option<RemoteAuthMode>) -> Box<dyn CredentialProvider + '_> {
        Box::new(NothingSaved)
    }
}

/// `repo-service`'s provider for a remote without a saved token: nothing for HTTPS, so git's
/// credential helpers are asked.
struct NothingSaved;

impl CredentialProvider for NothingSaved {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str(MISSING_CREDENTIAL_ERROR))
    }
}

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

fn install_host() -> Arc<TestHost> {
    let host = Arc::new(TestHost::default());
    git_core::lfs::set_thread_host(Some(host.clone()));
    host
}

/// The pointer git-lfs stores for `content`, and its object id.
fn lfs_pointer(content: &[u8]) -> (Vec<u8>, String) {
    use sha2::{Digest, Sha256};
    let oid: String = Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
        content.len()
    );
    (pointer.into_bytes(), oid)
}

/// The user config file `common::user_config` made for `repo`.
fn user_config_path(repo: &Repository) -> PathBuf {
    repo.path().join("user.gitconfig")
}

/// A repository with `*.bin` under Git LFS and the user's config set up as `git lfs install`
/// does, `origin` at `remote_url`.
fn lfs_repo(remote_url: &str) -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    {
        let mut user = common::user_config(&repo);
        user.set_str("filter.lfs.process", "git-lfs filter-process")
            .unwrap();
        user.set_str("filter.lfs.clean", "git-lfs clean -- %f")
            .unwrap();
        user.set_str("filter.lfs.smudge", "git-lfs smudge -- %f")
            .unwrap();
        user.set_bool("filter.lfs.required", true).unwrap();
    }
    repo.remote("origin", remote_url).unwrap();
    write_file(dir.path(), ".gitattributes", "*.bin filter=lfs -text\n");
    write_file(dir.path(), "plain.txt", "plain\n");
    commit_all(&repo, "base");
    (dir, repo)
}

fn head_commit(repo: &Repository) -> Oid {
    repo.head().unwrap().peel_to_commit().unwrap().id()
}

/// Commits `files` onto `parent`'s tree on `branch`, without touching the work tree.
fn commit_on(repo: &Repository, branch: &str, parent: Oid, files: &[(&str, &[u8])]) -> Oid {
    let parent = repo.find_commit(parent).unwrap();
    let mut builder = repo.treebuilder(Some(&parent.tree().unwrap())).unwrap();
    for (path, content) in files {
        let blob = repo.blob(content).unwrap();
        builder.insert(path, blob, 0o100644).unwrap();
    }
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(
        Some(&format!("refs/heads/{branch}")),
        &signature,
        &signature,
        &format!("change on {branch}"),
        &tree,
        &[&parent],
    )
    .unwrap()
}

fn store_path(repo: &Repository, oid: &str) -> PathBuf {
    repo.path()
        .join("lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4])
        .join(oid)
}

fn store_object(repo: &Repository, oid: &str, content: &[u8]) {
    let path = store_path(repo, oid);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn read(dir: &Path, path: &str) -> Vec<u8> {
    std::fs::read(dir.join(path)).unwrap()
}

fn batch_paths(server: &LfsServer) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/objects/batch"))
        .map(|request| request.path)
        .collect()
}

/// A branch `other` adding `a.bin`, a pointer to `content`, whose object the server has.
fn branch_with_object_on_server(
    repo: &Repository,
    server: &LfsServer,
    content: &[u8],
) -> (Vec<u8>, String) {
    let (pointer, oid) = lfs_pointer(content);
    server.put_object(&oid, content);
    commit_on(repo, "other", head_commit(repo), &[("a.bin", &pointer)]);
    (pointer, oid)
}

// --- Downloads ---

#[test]
fn a_checkout_downloads_a_missing_object_from_the_remote_s_lfs_endpoint() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (_, oid) = branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    assert_eq!(
        std::fs::read(store_path(&repo, &oid)).unwrap(),
        b"large content\n"
    );
    assert_eq!(
        batch_paths(&server),
        ["/org/repo.git/info/lfs/objects/batch"]
    );
    let download = server
        .requests()
        .into_iter()
        .find(|request| request.method == "GET")
        .expect("a download");
    assert_eq!(download.path, format!("/objects/{oid}"));
    assert_eq!(download.header("x-lfs-action"), Some("download"));
    let status = git_core::status::status(&repo).unwrap();
    assert!(status.is_empty(), "{status:?}");
}

#[test]
fn git_lfs_downloads_from_the_same_endpoint() {
    if !test_support::require_tool("git") || !test_support::require_tool("git-lfs") {
        return;
    }
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    branch_with_object_on_server(&repo, &server, b"large content\n");

    let output = test_support::git_command(dir.path())
        .env("GIT_CONFIG_GLOBAL", user_config_path(&repo))
        .args(["switch", "other"])
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    assert_eq!(
        batch_paths(&server),
        ["/org/repo.git/info/lfs/objects/batch"]
    );
}

#[test]
fn a_remote_url_without_git_gets_it_added_to_the_endpoint() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo"));
    branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    assert_eq!(
        batch_paths(&server),
        ["/org/repo.git/info/lfs/objects/batch"]
    );
}

#[test]
fn remote_lfsurl_names_the_endpoint() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo("https://git.invalid/org/repo.git");
    repo.config()
        .unwrap()
        .set_str("remote.origin.lfsurl", &server.url("custom/lfs"))
        .unwrap();
    branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    assert_eq!(batch_paths(&server), ["/custom/lfs/objects/batch"]);
}

#[test]
fn the_lfsconfig_file_names_the_endpoint() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo("https://git.invalid/org/repo.git");
    write_file(
        dir.path(),
        ".lfsconfig",
        &format!("[lfs]\n\turl = {}\n", server.url("from-lfsconfig")),
    );
    commit_all(&repo, "lfsconfig");
    branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    assert_eq!(batch_paths(&server), ["/from-lfsconfig/objects/batch"]);
}

#[test]
fn a_downloaded_object_that_does_not_match_its_pointer_is_not_kept() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (pointer, oid) = branch_with_object_on_server(&repo, &server, b"large content\n");
    server.corrupt_object(&oid, b"LARGE CONTENT\n");
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), pointer);
    assert!(!store_path(&repo, &oid).exists());
}

#[test]
fn an_object_the_server_does_not_have_leaves_the_pointer() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (pointer, _) = lfs_pointer(b"nowhere\n");
    commit_on(&repo, "other", head_commit(&repo), &[("a.bin", &pointer)]);
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), pointer);
}

/// Writes a credential helper that answers `lfs-user`/`lfs-pass` and notes each operation in
/// `<dir>/helper.log`; returns its `credential.helper` value.
fn credential_helper(dir: &Path) -> String {
    let script = dir.join("helper.sh");
    let log = dir.join("helper.log");
    std::fs::write(
        &script,
        format!(
            "echo \"$1\" >> '{}'\ncat > /dev/null\nif [ \"$1\" = get ]; then\n\
             echo username=lfs-user\necho password=lfs-pass\nfi\n",
            log.to_string_lossy().replace('\\', "/")
        ),
    )
    .unwrap();
    format!("!sh '{}'", script.to_string_lossy().replace('\\', "/"))
}

#[test]
fn a_server_that_asks_for_credentials_gets_them_from_the_user_s_credential_helper() {
    let server = LfsServer::start(Some(("lfs-user", "lfs-pass")));
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let helpers = TempDir::new().unwrap();
    common::user_config(&repo)
        .set_str("credential.helper", &credential_helper(helpers.path()))
        .unwrap();
    branch_with_object_on_server(&repo, &server, b"private content\n");
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"private content\n");
    let authorized = test_support::basic_authorization("lfs-user", "lfs-pass");
    let batches: Vec<Option<String>> = server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/objects/batch"))
        .map(|request| request.header("authorization").map(str::to_string))
        .collect();
    assert_eq!(batches, [None, Some(authorized)]);
    let log = std::fs::read_to_string(helpers.path().join("helper.log")).unwrap();
    assert_eq!(log.lines().collect::<Vec<_>>(), ["get", "store"]);
}

#[test]
fn a_credential_helper_only_the_repository_s_config_names_is_not_asked() {
    let server = LfsServer::start(Some(("lfs-user", "lfs-pass")));
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let helpers = TempDir::new().unwrap();
    repo.config()
        .unwrap()
        .set_str("credential.helper", &credential_helper(helpers.path()))
        .unwrap();
    let (pointer, _) = branch_with_object_on_server(&repo, &server, b"private content\n");
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), pointer);
    assert!(!helpers.path().join("helper.log").exists());
}

#[test]
fn the_user_s_proxy_and_tls_settings_go_with_every_lfs_request() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    {
        let mut user = common::user_config(&repo);
        user.set_str("http.proxy", &server.base).unwrap();
        user.set_bool("http.sslVerify", false).unwrap();
    }
    branch_with_object_on_server(&repo, &server, b"large content\n");
    let host = install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    let sent = host.sent.lock().unwrap().clone();
    assert!(!sent.is_empty());
    for request in &sent {
        assert_eq!(
            request.proxy.as_deref(),
            Some(server.base.as_str()),
            "{request:?}"
        );
        assert!(!request.verify, "{request:?}");
    }
    assert!(server
        .requests()
        .iter()
        .all(|request| request.target.starts_with("http://")));
}

#[test]
fn the_repository_s_proxy_and_tls_settings_are_not_read() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    {
        let mut config = repo.config().unwrap();
        config.set_str("http.proxy", "http://127.0.0.1:9").unwrap();
        config.set_bool("http.sslVerify", false).unwrap();
    }
    branch_with_object_on_server(&repo, &server, b"large content\n");
    let host = install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    let sent = host.sent.lock().unwrap().clone();
    assert!(!sent.is_empty());
    for request in &sent {
        assert_eq!(request.proxy, None, "{request:?}");
        assert!(request.verify, "{request:?}");
    }
}

#[test]
fn without_the_user_s_lfs_driver_nothing_is_downloaded() {
    let server = LfsServer::start(None);
    let (dir, repo) = init_repo();
    repo.remote("origin", &server.url("org/repo.git")).unwrap();
    write_file(dir.path(), "plain.txt", "plain\n");
    commit_all(&repo, "base");
    let (pointer, _) = branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), pointer);
    assert!(server.requests().is_empty());
}

#[test]
fn every_lfs_request_waits_thirty_seconds_for_data_by_default_as_git_lfs() {
    let server = LfsServer::start(None);
    let (_dir, repo) = lfs_repo(&server.url("org/repo.git"));
    branch_with_object_on_server(&repo, &server, b"large content\n");
    let host = install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    let sent = host.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 2, "{sent:?}");
    for request in &sent {
        assert_eq!(
            request.activity_timeout,
            Some(Duration::from_secs(30)),
            "{request:?}"
        );
    }
}

#[test]
fn every_lfs_request_waits_as_long_as_the_user_s_lfs_activitytimeout_says() {
    let server = LfsServer::start(None);
    let (_dir, repo) = lfs_repo(&server.url("org/repo.git"));
    common::user_config(&repo)
        .set_i64("lfs.activitytimeout", 7)
        .unwrap();
    branch_with_object_on_server(&repo, &server, b"large content\n");
    let host = install_host();

    git_core::branch::switch_branch(&repo, "other").unwrap();

    let sent = host.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 2, "{sent:?}");
    for request in &sent {
        assert_eq!(
            request.activity_timeout,
            Some(Duration::from_secs(7)),
            "{request:?}"
        );
    }
}

/// Pointers to `count` distinct contents, their objects on `server`, committed on `other` as
/// `f<n>.bin`; the contents in order.
fn branch_with_objects_on_server(
    repo: &Repository,
    server: &LfsServer,
    count: usize,
) -> Vec<Vec<u8>> {
    let contents: Vec<Vec<u8>> = (0..count)
        .map(|index| format!("content {index}\n").into_bytes())
        .collect();
    let pointers: Vec<(String, Vec<u8>)> = contents
        .iter()
        .enumerate()
        .map(|(index, content)| {
            let (pointer, oid) = lfs_pointer(content);
            server.put_object(&oid, content);
            (format!("f{index}.bin"), pointer)
        })
        .collect();
    let files: Vec<(&str, &[u8])> = pointers
        .iter()
        .map(|(path, pointer)| (path.as_str(), pointer.as_slice()))
        .collect();
    commit_on(repo, "other", head_commit(repo), &files);
    contents
}

fn batched_switch(repo: &Repository, branch: &str) {
    git_core::lfs::batch_checkouts(&|| false, || {
        git_core::branch::switch_branch(repo, branch).unwrap();
    });
}

#[test]
fn a_batched_checkout_asks_for_all_its_missing_objects_in_one_batch_request() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let contents = branch_with_objects_on_server(&repo, &server, 3);
    install_host();

    batched_switch(&repo, "other");

    for (index, content) in contents.iter().enumerate() {
        assert_eq!(&read(dir.path(), &format!("f{index}.bin")), content);
    }
    let batches: Vec<String> = server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/objects/batch"))
        .map(|request| String::from_utf8(request.body).unwrap())
        .collect();
    assert_eq!(batches.len(), 1, "{batches:?}");
    for content in &contents {
        let (_, oid) = lfs_pointer(content);
        assert!(batches[0].contains(&oid), "{}", batches[0]);
    }
    let status = git_core::status::status(&repo).unwrap();
    assert!(status.is_empty(), "{status:?}");
}

#[test]
fn a_batched_checkout_asks_for_at_most_a_hundred_objects_per_batch_request_as_git_lfs() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let contents = branch_with_objects_on_server(&repo, &server, 101);
    install_host();

    batched_switch(&repo, "other");

    assert_eq!(read(dir.path(), "f0.bin"), contents[0]);
    assert_eq!(read(dir.path(), "f100.bin"), contents[100]);
    assert_eq!(batch_paths(&server).len(), 2);
}

#[test]
fn a_batched_checkout_writes_the_files_it_got_when_the_server_lacks_another() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (missing, _) = lfs_pointer(b"nowhere\n");
    let (present, oid) = lfs_pointer(b"somewhere\n");
    server.put_object(&oid, b"somewhere\n");
    commit_on(
        &repo,
        "other",
        head_commit(&repo),
        &[("a.bin", &missing), ("b.bin", &present)],
    );
    install_host();

    batched_switch(&repo, "other");

    assert_eq!(read(dir.path(), "a.bin"), missing);
    assert_eq!(read(dir.path(), "b.bin"), b"somewhere\n");
    assert_eq!(batch_paths(&server).len(), 1);
}

#[test]
fn a_batched_checkout_leaves_a_file_changed_after_it_wrote_the_pointer() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    git_core::lfs::batch_checkouts(&|| false, || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
        std::fs::write(dir.path().join("a.bin"), b"edited meanwhile\n").unwrap();
    });

    assert_eq!(read(dir.path(), "a.bin"), b"edited meanwhile\n");
}

#[test]
fn checkouts_within_a_batch_inside_a_batch_share_its_request() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let contents = branch_with_objects_on_server(&repo, &server, 2);
    install_host();

    git_core::lfs::batch_checkouts(&|| false, || batched_switch(&repo, "other"));

    assert_eq!(read(dir.path(), "f1.bin"), contents[1]);
    assert_eq!(batch_paths(&server).len(), 1);
}

#[test]
fn a_cancelled_batch_downloads_nothing_and_leaves_the_pointers() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (pointer, _) = branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    git_core::lfs::batch_checkouts(&|| true, || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
    });

    assert_eq!(read(dir.path(), "a.bin"), pointer);
    assert!(server.requests().is_empty());
}

#[test]
fn a_batched_checkout_asks_once_for_an_object_two_files_share() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (pointer, oid) = lfs_pointer(b"shared content\n");
    server.put_object(&oid, b"shared content\n");
    commit_on(
        &repo,
        "other",
        head_commit(&repo),
        &[("a.bin", &pointer), ("b.bin", &pointer)],
    );
    install_host();

    batched_switch(&repo, "other");

    assert_eq!(read(dir.path(), "a.bin"), b"shared content\n");
    assert_eq!(read(dir.path(), "b.bin"), b"shared content\n");
    let batches: Vec<String> = server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/objects/batch"))
        .map(|request| String::from_utf8(request.body).unwrap())
        .collect();
    assert_eq!(batches.len(), 1, "{batches:?}");
    assert_eq!(batches[0].matches(&oid).count(), 1, "{}", batches[0]);
}

#[test]
fn a_batched_checkout_records_the_written_files_size_and_time_in_the_index() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let contents = branch_with_objects_on_server(&repo, &server, 2);
    install_host();

    batched_switch(&repo, "other");

    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    for (index_of, content) in contents.iter().enumerate() {
        let path = format!("f{index_of}.bin");
        let entry = index.get_path(Path::new(&path), 0).unwrap();
        let meta = std::fs::metadata(dir.path().join(&path)).unwrap();
        let mtime = meta
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        assert_eq!(entry.file_size as usize, content.len(), "{path}");
        assert_eq!(entry.mtime.seconds() as u64, mtime.as_secs(), "{path}");
        assert_eq!(entry.mtime.nanoseconds(), mtime.subsec_nanos(), "{path}");
    }
}

#[test]
fn a_batched_checkout_leaves_an_index_entry_staged_after_it_wrote_the_pointer() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (pointer, _) = branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();
    // Another blob as long as the pointer, staged while the file still holds the pointer.
    let mut other = pointer.clone();
    *other.last_mut().unwrap() = b' ';
    let other_id = repo.blob(&other).unwrap();

    git_core::lfs::batch_checkouts(&|| false, || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
        let mut index = repo.index().unwrap();
        index.read(true).unwrap();
        let mut entry = index.get_path(Path::new("a.bin"), 0).unwrap();
        entry.id = other_id;
        index.add(&entry).unwrap();
        index.write().unwrap();
    });

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    let entry = index.get_path(Path::new("a.bin"), 0).unwrap();
    assert_eq!(entry.id, other_id);
    assert_eq!(entry.file_size as usize, pointer.len());
}

#[cfg(unix)]
#[test]
fn a_batched_checkout_leaves_a_symlink_put_in_place_of_the_pointer() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (pointer, _) = branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    git_core::lfs::batch_checkouts(&|| false, || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
        std::fs::write(dir.path().join("elsewhere"), &pointer).unwrap();
        std::fs::remove_file(dir.path().join("a.bin")).unwrap();
        std::os::unix::fs::symlink("elsewhere", dir.path().join("a.bin")).unwrap();
    });

    let meta = std::fs::symlink_metadata(dir.path().join("a.bin")).unwrap();
    assert!(meta.file_type().is_symlink());
    assert_eq!(read(dir.path(), "elsewhere"), pointer);
}

#[test]
fn a_batched_checkout_downloads_an_object_the_store_holds_cut_short() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (_, oid) = branch_with_object_on_server(&repo, &server, b"large content\n");
    store_object(&repo, &oid, b"large");
    install_host();

    batched_switch(&repo, "other");

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
}

#[test]
fn a_batched_checkout_never_writes_a_stored_copy_that_does_not_match_its_pointer() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    let (pointer, oid) = branch_with_object_on_server(&repo, &server, b"large content\n");
    store_object(&repo, &oid, b"other content\n");
    install_host();

    batched_switch(&repo, "other");

    assert_eq!(read(dir.path(), "a.bin"), pointer);
}

#[test]
fn a_checkout_after_a_batch_that_panicked_downloads_at_once() {
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server.url("org/repo.git"));
    branch_with_object_on_server(&repo, &server, b"large content\n");
    install_host();

    let outcome = std::panic::catch_unwind(|| {
        git_core::lfs::batch_checkouts(&|| false, || panic!("the batched work failed"))
    });
    assert!(outcome.is_err());
    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(read(dir.path(), "a.bin"), b"large content\n");
}

// --- Uploads ---

/// `repo` with a bare remote `origin` whose LFS endpoint (`remote.origin.lfsurl`) is `server`,
/// and a commit on the current branch adding `a.bin` for `content`, its object in the store.
fn repo_to_push(server: &LfsServer, content: &[u8]) -> (TempDir, TempDir, Repository, String) {
    let remote = TempDir::new().unwrap();
    Repository::init_bare(remote.path()).unwrap();
    let (dir, repo) = lfs_repo(&remote.path().to_string_lossy());
    repo.config()
        .unwrap()
        .set_str("remote.origin.lfsurl", &server.url("lfs"))
        .unwrap();
    let (pointer, oid) = lfs_pointer(content);
    store_object(&repo, &oid, content);
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    commit_on(&repo, &branch, head_commit(&repo), &[("a.bin", &pointer)]);
    (dir, remote, repo, oid)
}

fn push(repo: &Repository) -> Result<(), git_core::remote::RemoteError> {
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    git_core::remote::push_branch(
        repo,
        "origin",
        &branch,
        &branch,
        false,
        true,
        &mut NothingSaved,
        &mut Quiet,
        &|| false,
    )
}

#[test]
fn a_push_uploads_the_lfs_objects_of_the_commits_it_sends() {
    let server = LfsServer::start(None);
    let (_dir, _remote, repo, oid) = repo_to_push(&server, b"pushed content\n");
    install_host();

    push(&repo).unwrap();

    assert_eq!(
        server.object(&oid).as_deref(),
        Some(&b"pushed content\n"[..])
    );
    let requests = server.requests();
    let upload = requests
        .iter()
        .find(|request| request.method == "PUT")
        .expect("an upload");
    assert_eq!(upload.path, format!("/objects/{oid}"));
    assert_eq!(upload.header("x-lfs-action"), Some("upload"));
    assert!(requests.iter().any(
        |request| request.path == "/verify" && request.header("x-lfs-action") == Some("verify")
    ));
    assert_eq!(batch_paths(&server), ["/lfs/objects/batch"]);
}

#[test]
fn git_lfs_uploads_the_same_object() {
    if !test_support::require_tool("git") || !test_support::require_tool("git-lfs") {
        return;
    }
    let server = LfsServer::start(None);
    let (dir, _remote, repo, oid) = repo_to_push(&server, b"pushed content\n");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();

    let output = test_support::git_command(dir.path())
        .env("GIT_CONFIG_GLOBAL", user_config_path(&repo))
        .args(["lfs", "push", "origin", &branch])
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        server.object(&oid).as_deref(),
        Some(&b"pushed content\n"[..])
    );
    assert_eq!(batch_paths(&server), ["/lfs/objects/batch"]);
}

#[test]
fn an_object_the_server_has_is_not_uploaded_again() {
    let server = LfsServer::start(None);
    let (_dir, _remote, repo, oid) = repo_to_push(&server, b"pushed content\n");
    server.put_object(&oid, b"pushed content\n");
    install_host();

    push(&repo).unwrap();

    assert!(server
        .requests()
        .iter()
        .all(|request| request.method != "PUT"));
    assert_eq!(batch_paths(&server), ["/lfs/objects/batch"]);
}

#[test]
fn a_push_whose_lfs_object_is_missing_locally_is_refused_before_anything_is_sent() {
    let server = LfsServer::start(None);
    let (_dir, remote, repo, oid) = repo_to_push(&server, b"pushed content\n");
    std::fs::remove_file(store_path(&repo, &oid)).unwrap();
    install_host();

    let error = push(&repo).unwrap_err().to_string();

    assert!(error.contains("a.bin"), "{error}");
    let bare = Repository::open_bare(remote.path()).unwrap();
    assert!(bare.references().unwrap().next().is_none());
    assert!(server
        .requests()
        .iter()
        .all(|request| request.method != "PUT"));
}

#[test]
fn objects_the_remote_already_has_are_not_offered_again() {
    let server = LfsServer::start(None);
    let (_dir, _remote, repo, oid) = repo_to_push(&server, b"pushed content\n");
    install_host();
    push(&repo).unwrap();
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let (pointer, second) = lfs_pointer(b"second\n");
    store_object(&repo, &second, b"second\n");
    commit_on(&repo, &branch, head_commit(&repo), &[("b.bin", &pointer)]);
    let before = server.requests().len();

    push(&repo).unwrap();

    let offered: Vec<String> = server.requests()[before..]
        .iter()
        .filter(|request| request.path.ends_with("/objects/batch"))
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect();
    assert_eq!(offered.len(), 1);
    assert!(offered[0].contains(&second), "{}", offered[0]);
    assert!(!offered[0].contains(&oid), "{}", offered[0]);
}

#[test]
fn without_the_user_s_lfs_driver_a_push_uploads_nothing() {
    let server = LfsServer::start(None);
    let (_dir, _remote, repo, _) = repo_to_push(&server, b"pushed content\n");
    {
        let mut user = common::user_config(&repo);
        user.remove("filter.lfs.process").unwrap();
        user.remove("filter.lfs.clean").unwrap();
        user.remove("filter.lfs.smudge").unwrap();
    }
    install_host();

    push(&repo).unwrap();

    assert!(server.requests().is_empty());
}
