//! A clone and a submodule's first clone over HTTP send the headers the user's git config sets
//! with `http.extraHeader` (#1405), as `git clone` does (it reads no repository's config). The
//! user's config is a global-level file of this test binary's own: libgit2's global search path
//! is pointed at it once, before any test here runs a transfer.

mod common;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use git_core::clone::{clone_repo, CloneOptions};
use git_core::remote::{CredentialProvider, TransferProgress, TransferReporter};
use test_support::HttpGitServer;

const REQUIRED: &str = "X-Test: yes";

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

struct NoCredentials;

impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str(
            "no credentials: the header should have been enough",
        ))
    }
}

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

/// Points libgit2's global config at a file that sets `http.extraHeader = REQUIRED`.
fn user_config_with_header() {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let dir = tempfile::TempDir::new().unwrap().keep();
        std::fs::write(
            dir.join(".gitconfig"),
            format!("[http]\n\textraHeader = {REQUIRED}\n"),
        )
        .unwrap();
        dir
    });
    // SAFETY: every test of this binary sets the same path, before its transfer starts.
    unsafe {
        git2::opts::set_search_path(git2::ConfigLevel::Global, dir).unwrap();
    }
}

/// A folder holding the bare `up.git` (`main`, one commit), served over HTTP to requests that
/// carry the header.
fn served() -> (tempfile::TempDir, HttpGitServer) {
    let root = tempfile::TempDir::new().unwrap();
    let (work_dir, _work) = common::init_repo();
    git(work_dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(work_dir.path(), "f", "one\n");
    git(work_dir.path(), &["add", "f"]);
    git(work_dir.path(), &["commit", "-q", "-m", "one"]);
    let up = root.path().join("up.git");
    git(
        work_dir.path(),
        &["clone", "-q", "--bare", ".", up.to_str().unwrap()],
    );
    let server = HttpGitServer::start(root.path(), Some(REQUIRED));
    (root, server)
}

fn clone_options(url: String, dest: PathBuf, single_branch: bool) -> CloneOptions {
    CloneOptions {
        url,
        dest,
        branch: None,
        recurse_submodules: false,
        depth: None,
        single_branch,
    }
}

#[test]
fn a_clone_sends_the_user_s_http_extra_header() {
    if !test_support::require_tool("git") {
        return;
    }
    user_config_with_header();
    let (_root, server) = served();
    let dest = tempfile::TempDir::new().unwrap();
    let path = dest.path().join("clone");

    clone_repo(
        &clone_options(server.url("up.git"), path.clone(), false),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    assert_eq!(common::read(&path, "f"), "one\n");
}

/// `--single-branch` without a branch asks the remote for its HEAD first, on a connection of
/// its own: that one sends the header too.
#[test]
fn a_single_branch_clone_sends_the_header_when_it_asks_for_the_remote_s_head() {
    if !test_support::require_tool("git") {
        return;
    }
    user_config_with_header();
    let (_root, server) = served();
    let dest = tempfile::TempDir::new().unwrap();
    let path = dest.path().join("clone");

    clone_repo(
        &clone_options(server.url("up.git"), path.clone(), true),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    assert_eq!(common::read(&path, "f"), "one\n");
}

/// A submodule cloned for the first time takes the user's headers, as `git submodule update`'s
/// clone does.
#[test]
fn a_submodule_s_first_clone_sends_the_user_s_http_extra_header() {
    if !test_support::require_tool("git") {
        return;
    }
    user_config_with_header();
    let (_root, server) = served();
    let (dir, _repo) = common::init_repo();
    let header = format!("http.extraHeader={REQUIRED}");
    git(
        dir.path(),
        &[
            "-c",
            &header,
            "submodule",
            "add",
            "-q",
            &server.url("up.git"),
            "sub",
        ],
    );
    git(dir.path(), &["commit", "-q", "-m", "add sub"]);
    let copy = tempfile::TempDir::new().unwrap();
    let copy_path = copy.path().join("copy");
    git(
        copy.path(),
        &["clone", "-q", dir.path().to_str().unwrap(), "copy"],
    );
    git(&copy_path, &["submodule", "init", "-q"]);
    let repo = git2::Repository::open(&copy_path).unwrap();

    git_core::submodule::update_submodule(&repo, "sub", false).unwrap();

    assert_eq!(common::read(&copy_path.join("sub"), "f"), "one\n");
}
