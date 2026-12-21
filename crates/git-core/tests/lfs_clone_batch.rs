//! #1529: a clone's checkout asks the Git LFS server for all the objects it lacks in one batch
//! request, as git-lfs's delayed smudge does, not one request per file.
//!
//! One test only: it points libgit2's global config search path at its own `.gitconfig` (Git
//! LFS's driver, as `git lfs install` writes it), which no other test in the same process may
//! see.

mod common;

use std::io::Cursor;
use std::sync::Arc;

use common::{commit_all, init_repo, write_file};
use git2::ConfigLevel;
use git_core::clone::{clone_repo, CloneOptions};
use git_core::lfs::{HttpBody, HttpRequest, HttpResponse, LfsHost};
use git_core::remote::{
    CredentialProvider, RemoteAuthMode, TransferProgress, TransferReporter,
    MISSING_CREDENTIAL_ERROR,
};
use test_support::LfsServer;

struct NoCredentials;

impl CredentialProvider for NoCredentials {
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
        Box::new(NoCredentials)
    }
}

fn lfs_pointer(content: &[u8]) -> (String, String) {
    use sha2::{Digest, Sha256};
    let oid: String = Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
        content.len()
    );
    (pointer, oid)
}

#[test]
fn a_clone_asks_for_the_lfs_objects_of_its_checkout_in_one_batch_request() {
    let global = test_support::paths()
        .search_dir
        .parent()
        .unwrap()
        .join("lfs-clone-batch-global");
    std::fs::create_dir_all(&global).unwrap();
    std::fs::write(
        global.join(".gitconfig"),
        "[filter \"lfs\"]\n\tprocess = git-lfs filter-process\n\trequired = true\n",
    )
    .unwrap();
    let server = LfsServer::start(None);
    let (source_dir, source) = init_repo();
    write_file(
        source_dir.path(),
        ".lfsconfig",
        &format!("[lfs]\n\turl = {}\n", server.url("lfs")),
    );
    write_file(
        source_dir.path(),
        ".gitattributes",
        "*.bin filter=lfs -text\n",
    );
    let contents = ["first\n", "second\n", "third\n"];
    for (index, content) in contents.iter().enumerate() {
        let (pointer, oid) = lfs_pointer(content.as_bytes());
        server.put_object(&oid, content.as_bytes());
        // Committed as the pointer: this process's config runs no driver yet.
        write_file(source_dir.path(), &format!("f{index}.bin"), &pointer);
    }
    commit_all(&source, "lfs files");

    // SAFETY: this binary has exactly one test, so no other thread is using libgit2 while the
    // search path changes.
    unsafe {
        git2::opts::set_search_path(ConfigLevel::Global, &global).unwrap();
    }
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));
    let parent = tempfile::TempDir::new().unwrap();
    let dest = parent.path().join("clone");
    let opts = CloneOptions {
        url: source_dir.path().to_string_lossy().into_owned(),
        dest: dest.clone(),
        branch: None,
        recurse_submodules: false,
        depth: None,
        single_branch: false,
    };

    clone_repo(&opts, &mut NoCredentials, &mut Quiet, &|| false).unwrap();

    for (index, content) in contents.iter().enumerate() {
        assert_eq!(
            std::fs::read_to_string(dest.join(format!("f{index}.bin"))).unwrap(),
            *content
        );
    }
    let batches = server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/objects/batch"))
        .count();
    assert_eq!(batches, 1);
}
