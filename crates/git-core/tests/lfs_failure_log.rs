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

#[test]
fn a_failed_download_logs_its_reason() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    let server = LfsServer::start(None);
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
    let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:\
                   0000000000000000000000000000000000000000000000000000000000000001\nsize 7\n";
    commit_pointer(&repo, pointer);
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));

    git_core::branch::switch_branch(&repo, "other").unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.bin")).unwrap(),
        pointer
    );
    let warnings = WARNINGS.lock().unwrap().clone();
    assert!(
        warnings.iter().any(
            |warning| warning.starts_with("Git LFS: the server has no a.bin")
                && warning.contains("checked out as its Git LFS pointer")
        ),
        "{warnings:?}"
    );
}

fn commit_pointer(repo: &Repository, pointer: &str) {
    let parent = repo.head().unwrap().peel_to_commit().unwrap();
    let mut builder = repo.treebuilder(Some(&parent.tree().unwrap())).unwrap();
    builder
        .insert("a.bin", repo.blob(pointer.as_bytes()).unwrap(), 0o100644)
        .unwrap();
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
