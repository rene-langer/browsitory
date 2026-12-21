//! Git LFS transfers of an SSH remote (#1470): as git-lfs does, Browsitory runs
//! `git-lfs-authenticate <path> <operation>` on the SSH server, over the built-in SSH transport
//! (#1467: key files, `known_hosts`), and sends the batch requests to the `href` it answers with
//! the headers it names. Against OpenSSH's `sshd` (`test_support::SshServer`) with a
//! `git-lfs-authenticate` script on its `PATH` that points at `test_support::LfsServer`. Unix
//! only: Windows runners have no `sshd`.
#![cfg(unix)]

mod common;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use git2::{Oid, Repository};
use git_core::lfs::{HttpBody, HttpRequest, HttpResponse, LfsHost};
use git_core::remote::{CredentialProvider, RemoteAuthMode, TransferProgress, TransferReporter};
use git_core::ssh_config::with_home;
use git_core::ssh_keys::SshKeys;
use test_support::{LfsServer, SshServer};

/// What `repo-service`'s provider does for an SSH remote: the agent, then the identity files.
#[derive(Default)]
struct BuiltinSsh {
    keys: SshKeys,
}

impl CredentialProvider for BuiltinSsh {
    fn credential(
        &mut self,
        url: &str,
        username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        self.keys.credential(
            url,
            username.unwrap_or("git"),
            &git2::Cred::ssh_key_from_agent,
        )
    }
}

struct Host;

impl LfsHost for Host {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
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
        Box::new(BuiltinSsh::default())
    }
}

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

fn available() -> bool {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(git_core::repo::configure_libgit2);
    test_support::require("OpenSSH's sshd", SshServer::available())
        && test_support::require_tool("git")
}

/// A home folder with a key pair `~/.ssh/id_ed25519` and the server in `known_hosts`.
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> (Self, String) {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join(".ssh")).unwrap();
        let key = dir.path().join(".ssh/id_ed25519");
        test_support::keygen(&key, "ed25519", "");
        let public = std::fs::read_to_string(dir.path().join(".ssh/id_ed25519.pub"))
            .unwrap()
            .trim()
            .to_string();
        (Self { dir }, public)
    }

    fn trust(&self, server: &SshServer) {
        std::fs::write(
            self.dir.path().join(".ssh/known_hosts"),
            format!("{}\n", server.known_hosts_line()),
        )
        .unwrap();
    }
}

/// A folder with a `git-lfs-authenticate` that notes its arguments in `<folder>/args` and
/// answers with `<lfs>/via-ssh` and an `Authorization` header.
fn authenticate_script(lfs: &LfsServer) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::TempDir::new().unwrap();
    let script = dir.path().join("git-lfs-authenticate");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\nprintf '%s' '{{\"href\":\"{}\",\
             \"header\":{{\"Authorization\":\"RemoteAuth secret\"}},\"expires_in\":3600}}'\n",
            dir.path().join("args").display(),
            lfs.url("via-ssh")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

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

/// A repository with `*.bin` under Git LFS in the user's config, `origin` at `url`.
fn lfs_repo(url: &str) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    {
        let mut user = common::user_config(&repo);
        user.set_str("filter.lfs.process", "git-lfs filter-process")
            .unwrap();
        user.set_bool("filter.lfs.required", true).unwrap();
    }
    repo.remote("origin", url).unwrap();
    common::write_file(dir.path(), ".gitattributes", "*.bin filter=lfs -text\n");
    common::commit_all(&repo, "base");
    (dir, repo)
}

fn head_commit(repo: &Repository) -> Oid {
    repo.head().unwrap().peel_to_commit().unwrap().id()
}

fn commit_on(repo: &Repository, branch: &str, files: &[(&str, &[u8])]) {
    let parent = repo.find_commit(head_commit(repo)).unwrap();
    let mut builder = repo.treebuilder(Some(&parent.tree().unwrap())).unwrap();
    for (path, content) in files {
        builder
            .insert(path, repo.blob(content).unwrap(), 0o100644)
            .unwrap();
    }
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(
        Some(&format!("refs/heads/{branch}")),
        &signature,
        &signature,
        "lfs",
        &tree,
        &[&parent],
    )
    .unwrap();
}

fn store_object(repo: &Repository, oid: &str, content: &[u8]) {
    let path = repo
        .path()
        .join("lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4]);
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join(oid), content).unwrap();
}

fn args(script: &Path) -> String {
    std::fs::read_to_string(script.join("args")).unwrap_or_default()
}

fn bare(root: &Path) -> PathBuf {
    let up = root.join("up.git");
    Repository::init_bare(&up).unwrap();
    up
}

#[test]
fn a_checkout_asks_git_lfs_authenticate_over_ssh_for_the_endpoint() {
    if !available() {
        return;
    }
    let lfs = LfsServer::start(None);
    let script = authenticate_script(&lfs);
    let (home, key) = Home::new();
    let server = SshServer::start_with_path(&[key], Some(script.path()));
    home.trust(&server);
    let root = tempfile::TempDir::new().unwrap();
    let up = bare(root.path());
    let (dir, repo) = lfs_repo(&server.url(&up));
    let (pointer, oid) = lfs_pointer(b"over ssh\n");
    lfs.put_object(&oid, b"over ssh\n");
    commit_on(&repo, "other", &[("a.bin", &pointer)]);
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));

    with_home(home.dir.path(), || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
    });

    assert_eq!(
        std::fs::read(dir.path().join("a.bin")).unwrap(),
        b"over ssh\n"
    );
    assert_eq!(
        args(script.path()).trim(),
        format!("{} download", up.display())
    );
    let batch = lfs
        .requests()
        .into_iter()
        .find(|request| request.path.ends_with("/objects/batch"))
        .expect("a batch request");
    assert_eq!(batch.path, "/via-ssh/objects/batch");
    assert_eq!(batch.header("authorization"), Some("RemoteAuth secret"));
}

#[test]
fn an_answer_of_the_output_limit_s_size_is_read_whole() {
    use std::os::unix::fs::PermissionsExt;
    if !available() {
        return;
    }
    let lfs = LfsServer::start(None);
    let script = tempfile::TempDir::new().unwrap();
    // 1 MiB exactly, the most `ssh_exec` reads: an unknown field pads the answer.
    let head = format!("{{\"href\":\"{}\",\"pad\":\"", lfs.url("via-ssh"));
    let tail = "\"}";
    let pad = (1 << 20) - head.len() - tail.len();
    std::fs::write(
        script.path().join("git-lfs-authenticate"),
        format!("#!/bin/sh\nprintf '%s' '{head}'\nhead -c {pad} /dev/zero | tr '\\0' a\nprintf '%s' '{tail}'\n"),
    )
    .unwrap();
    std::fs::set_permissions(
        script.path().join("git-lfs-authenticate"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let (home, key) = Home::new();
    let server = SshServer::start_with_path(&[key], Some(script.path()));
    home.trust(&server);
    let root = tempfile::TempDir::new().unwrap();
    let up = bare(root.path());
    let (dir, repo) = lfs_repo(&server.url(&up));
    let (pointer, oid) = lfs_pointer(b"a long answer\n");
    lfs.put_object(&oid, b"a long answer\n");
    commit_on(&repo, "other", &[("a.bin", &pointer)]);
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));

    with_home(home.dir.path(), || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
    });

    assert_eq!(
        std::fs::read(dir.path().join("a.bin")).unwrap(),
        b"a long answer\n"
    );
    assert!(lfs
        .requests()
        .iter()
        .any(|request| request.path == "/via-ssh/objects/batch"));
}

#[test]
fn a_server_whose_host_key_is_unknown_runs_nothing() {
    if !available() {
        return;
    }
    let lfs = LfsServer::start(None);
    let script = authenticate_script(&lfs);
    let (home, key) = Home::new();
    let server = SshServer::start_with_path(&[key], Some(script.path()));
    let root = tempfile::TempDir::new().unwrap();
    let up = bare(root.path());
    let (dir, repo) = lfs_repo(&server.url(&up));
    let (pointer, oid) = lfs_pointer(b"unknown host\n");
    lfs.put_object(&oid, b"unknown host\n");
    commit_on(&repo, "other", &[("a.bin", &pointer)]);
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));

    with_home(home.dir.path(), || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
    });

    assert_eq!(args(script.path()), "");
    assert!(!lfs
        .requests()
        .iter()
        .any(|request| request.path.starts_with("/via-ssh")));
    assert_eq!(std::fs::read(dir.path().join("a.bin")).unwrap(), pointer);
}

#[test]
fn a_push_asks_git_lfs_authenticate_for_the_upload_endpoint() {
    if !available() {
        return;
    }
    let lfs = LfsServer::start(None);
    let script = authenticate_script(&lfs);
    let (home, key) = Home::new();
    let server = SshServer::start_with_path(&[key], Some(script.path()));
    home.trust(&server);
    let root = tempfile::TempDir::new().unwrap();
    let up = bare(root.path());
    let (_dir, repo) = lfs_repo(&server.url(&up));
    let (pointer, oid) = lfs_pointer(b"pushed over ssh\n");
    store_object(&repo, &oid, b"pushed over ssh\n");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    commit_on(&repo, &branch, &[("a.bin", &pointer)]);
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));

    with_home(home.dir.path(), || {
        git_core::remote::push_branch(
            &repo,
            "origin",
            &branch,
            &branch,
            false,
            true,
            &mut BuiltinSsh::default(),
            &mut Quiet,
            &|| false,
        )
    })
    .unwrap();

    assert_eq!(lfs.object(&oid).as_deref(), Some(&b"pushed over ssh\n"[..]));
    assert_eq!(
        args(script.path()).trim(),
        format!("{} upload", up.display())
    );
}
