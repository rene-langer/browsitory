//! A Git LFS download that fails leaves the pointer and logs why (#1470). In its own binary,
//! because it installs the process's logger.

mod common;

use std::io::Cursor;
use std::sync::{Arc, Mutex};

use git2::Repository;
use git_core::lfs::{HttpBody, HttpRequest, HttpResponse, LfsHost};
use git_core::remote::{CredentialProvider, RemoteAuthMode, MISSING_CREDENTIAL_ERROR};
use test_support::LfsServer;

static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            WARNINGS.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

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
        Box::new(NothingSaved)
    }
}

/// Installs the capturing logger once for the whole binary.
fn capture_warnings() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        log::set_logger(&Capture).unwrap();
        log::set_max_level(log::LevelFilter::Warn);
    });
}

fn warnings() -> Vec<String> {
    WARNINGS.lock().unwrap().clone()
}

/// A repository whose `origin` is `server`, with the user's Git LFS driver and `*.bin` in LFS.
fn lfs_repo(server: &LfsServer) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    {
        let mut user = common::user_config(&repo);
        user.set_str("filter.lfs.process", "git-lfs filter-process")
            .unwrap();
        user.set_bool("filter.lfs.required", true).unwrap();
    }
    repo.remote("origin", &server.url("org/repo.git")).unwrap();
    common::write_file(dir.path(), ".gitattributes", "*.bin filter=lfs -text\n");
    common::commit_all(&repo, "base");
    (dir, repo)
}

#[test]
fn a_failed_download_logs_its_reason() {
    capture_warnings();
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server);
    let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:\
                   0000000000000000000000000000000000000000000000000000000000000001\nsize 7\n";
    commit_pointer(&repo, pointer);
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.bin")).unwrap(),
        pointer
    );
    let warnings = warnings();
    assert!(
        warnings.iter().any(
            |warning| warning.starts_with("Git LFS: the server has no a.bin")
                && warning.contains("checked out as its Git LFS pointer")
        ),
        "{warnings:?}"
    );
}

fn commit_pointer(repo: &Repository, pointer: &str) {
    commit_pointers(repo, &[("a.bin", pointer)]);
}

fn commit_pointers(repo: &Repository, files: &[(&str, &str)]) {
    let parent = repo.head().unwrap().peel_to_commit().unwrap();
    let mut builder = repo.treebuilder(Some(&parent.tree().unwrap())).unwrap();
    for (path, pointer) in files {
        builder
            .insert(path, repo.blob(pointer.as_bytes()).unwrap(), 0o100644)
            .unwrap();
    }
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(
        Some("refs/heads/other"),
        &signature,
        &signature,
        "lfs",
        &tree,
        &[&parent],
    )
    .unwrap();
}

fn pointer_to(content: &[u8]) -> (String, String) {
    let digest = <sha2::Sha256 as sha2::Digest>::digest(content);
    let oid: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    (
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
            content.len()
        ),
        oid,
    )
}

#[test]
fn a_batched_checkout_logs_only_the_files_whose_object_the_server_lacks() {
    capture_warnings();
    let server = LfsServer::start(None);
    let (dir, repo) = lfs_repo(&server);
    let (missing, _) = pointer_to(b"nowhere to be found\n");
    let (present, oid) = pointer_to(b"right here\n");
    server.put_object(&oid, b"right here\n");
    commit_pointers(&repo, &[("lacking.bin", &missing), ("found.bin", &present)]);
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));

    git_core::lfs::batch_checkouts(&|| false, || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
    });

    assert_eq!(
        std::fs::read(dir.path().join("found.bin")).unwrap(),
        b"right here\n"
    );
    let warnings = warnings();
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("'lacking.bin' is checked out as its Git LFS pointer")),
        "{warnings:?}"
    );
    assert!(
        !warnings.iter().any(|warning| warning.contains("found.bin")),
        "{warnings:?}"
    );
}

/// Answers every download with 403 and git-lfs's JSON error message; the rest goes to `Host`.
struct RefusingDownloads;

impl LfsHost for RefusingDownloads {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        if request.method == "GET" {
            return Ok(HttpResponse {
                status: 403,
                body: Box::new(Cursor::new(
                    br#"{"message":"downloads are switched off here"}"#.to_vec(),
                )),
            });
        }
        Host.send(request)
    }

    fn credentials(&self, profile: Option<RemoteAuthMode>) -> Box<dyn CredentialProvider + '_> {
        Host.credentials(profile)
    }
}

#[test]
fn a_refused_download_logs_the_server_s_message() {
    capture_warnings();
    let server = LfsServer::start(None);
    let (_dir, repo) = lfs_repo(&server);
    let (pointer, oid) = pointer_to(b"refused content\n");
    server.put_object(&oid, b"refused content\n");
    commit_pointers(&repo, &[("refused.bin", &pointer)]);
    git_core::lfs::set_thread_host(Some(Arc::new(RefusingDownloads)));

    git_core::branch::switch_branch(&repo, "other").unwrap();

    let warnings = warnings();
    assert!(
        warnings.iter().any(|warning| warning.contains("403")
            && warning.contains("downloads are switched off here")
            && warning.contains("'refused.bin'")),
        "{warnings:?}"
    );
}
