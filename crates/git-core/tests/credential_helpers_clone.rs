//! A clone and a submodule's fetch sign in through the user's credential helper (#1464), as
//! `git clone` does. The user's config is a global-level file of this test binary's own:
//! libgit2's global search path is pointed at it once, before any test here runs a transfer.
//! Its helper notes each call (the operation and the request's host, which tells the tests'
//! servers apart) and answers `get` with `alice:s3cret`, which the server requires.

mod common;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use git_core::clone::{clone_repo, CloneOptions};
use git_core::remote::{
    CredentialProvider, TransferProgress, TransferReporter, MISSING_CREDENTIAL_ERROR,
};
use test_support::HttpGitServer;

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

struct NoSavedCredential;

impl CredentialProvider for NoSavedCredential {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str(MISSING_CREDENTIAL_ERROR))
    }
}

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

/// The folder of the user's config and the helper; the helper's notes are its `log`.
fn user_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::TempDir::new().unwrap().keep();
        std::fs::write(
            dir.join("helper.sh"),
            r#"#!/bin/sh
for arg in "$@"; do op=$arg; done
host=
while IFS= read -r line; do
  case "$line" in host=*) host=$line ;; esac
done
echo "$op $host" >> "$(dirname "$0")/log"
if [ "$op" = get ]; then printf 'username=alice\npassword=s3cret\n'; fi
"#,
        )
        .unwrap();
        let script = dir.join("helper.sh").to_string_lossy().replace('\\', "/");
        std::fs::write(
            dir.join(".gitconfig"),
            format!("[credential]\n\thelper = \"!sh '{script}'\"\n"),
        )
        .unwrap();
        dir
    })
}

/// Points libgit2's global config at the user's config with the helper.
fn user_config_with_helper() {
    let dir = user_dir();
    // SAFETY: every test of this binary sets the same path, before its transfer starts.
    unsafe {
        git2::opts::set_search_path(git2::ConfigLevel::Global, dir).unwrap();
    }
}

/// The helper's notes about `server`'s host.
fn notes_for(server: &HttpGitServer) -> Vec<String> {
    let host = format!("host={}", server.base.trim_start_matches("http://"));
    std::fs::read_to_string(user_dir().join("log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.ends_with(&host))
        .map(|line| line.split(' ').next().unwrap_or_default().to_string())
        .collect()
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |acc, (i, byte)| {
            acc | (u32::from(*byte) << (16 - 8 * i))
        });
        for i in 0..4 {
            if i <= chunk.len() {
                text.push(TABLE[((value >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// A folder holding the bare `up.git` (`main`, one commit), served over HTTP to requests that
/// carry `alice:s3cret`.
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
    let required = format!("Authorization: Basic {}", base64(b"alice:s3cret"));
    let server = HttpGitServer::start(root.path(), Some(&required));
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
fn a_clone_signs_in_with_the_user_s_credential_helper() {
    if !test_support::require_tool("git") {
        return;
    }
    user_config_with_helper();
    let (_root, server) = served();
    let dest = tempfile::TempDir::new().unwrap();
    let path = dest.path().join("clone");

    clone_repo(
        &clone_options(server.url("up.git"), path.clone(), false),
        &mut NoSavedCredential,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    assert_eq!(common::read(&path, "f"), "one\n");
    assert_eq!(notes_for(&server), ["get", "store"]);
}

/// `--single-branch` without a branch connects twice (the remote's HEAD first): the credential
/// the server took on the first connection serves the second, without asking the helper again
/// or taking the second request for a refusal.
#[test]
fn a_single_branch_clone_asks_the_helper_once() {
    if !test_support::require_tool("git") {
        return;
    }
    user_config_with_helper();
    let (_root, server) = served();
    let dest = tempfile::TempDir::new().unwrap();
    let path = dest.path().join("clone");

    clone_repo(
        &clone_options(server.url("up.git"), path.clone(), true),
        &mut NoSavedCredential,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    assert_eq!(common::read(&path, "f"), "one\n");
    assert_eq!(notes_for(&server), ["get", "store"]);
}

#[test]
fn a_submodule_s_first_clone_signs_in_with_the_helper() {
    if !test_support::require_tool("git") {
        return;
    }
    user_config_with_helper();
    let (_root, server) = served();
    let (dir, _repo) = common::init_repo();
    let helper = format!(
        "credential.helper=!sh '{}'",
        user_dir()
            .join("helper.sh")
            .to_string_lossy()
            .replace('\\', "/")
    );
    git(
        dir.path(),
        &[
            "-c",
            &helper,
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
    let before = notes_for(&server).len();

    git_core::submodule::update_submodule_with_credentials(
        &repo,
        "sub",
        false,
        &mut NoSavedCredential,
    )
    .unwrap();

    assert_eq!(common::read(&copy_path.join("sub"), "f"), "one\n");
    assert_eq!(notes_for(&server)[before..], ["get", "store"]);
}
