//! A clone and a new submodule go through the proxy the environment names (#1294), as
//! `git clone` does. A file of its own: it sets `http_proxy` for the whole test process, and its
//! single test runs alone, so no other thread reads the environment while it changes.

mod common;

use git_core::clone::{clone_repo, CloneOptions};
use git_core::remote::{CredentialProvider, TransferProgress, TransferReporter};
use git_core::submodule::{add_submodule, AddSubmoduleOptions};
use test_support::AuthServer;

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
        Err(git2::Error::from_str("no credentials in this test"))
    }
}

fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("address").port()
}

#[test]
fn clone_and_submodule_add_go_through_the_environment_s_proxy_as_git_clone_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    // curl reads only the lower-case `http_proxy` for `http://` URLs; libgit2 reads it first.
    std::env::set_var("http_proxy", &proxy.base);
    let url = format!("http://127.0.0.1:{}/repo.git", closed_port());
    let expected = format!("GET {url}/info/refs?service=git-upload-pack HTTP/1.1");
    let dir = tempfile::TempDir::new().unwrap();

    let _ = clone_repo(
        &CloneOptions {
            url: url.clone(),
            dest: dir.path().join("ours"),
            branch: None,
            recurse_submodules: false,
        },
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    );
    let ours = proxy.request_lines();
    let output = test_support::git_command(dir.path())
        .args(["clone", &url, "theirs"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run git");
    assert!(!output.status.success(), "git clone reached nothing");
    let theirs = proxy.request_lines()[ours.len()..].to_vec();

    assert_eq!(ours.first(), Some(&expected), "our clone: {ours:?}");
    assert_eq!(theirs.first(), Some(&expected), "git's clone: {theirs:?}");

    let (sup_dir, sup) = common::init_repo();
    common::write_file(sup_dir.path(), "a.txt", "a\n");
    common::commit_all(&sup, "first");
    let before = proxy.request_lines().len();
    let mut credentials_for = |_: &str| {
        Box::new(NoCredentials) as git_core::remote::BoxedCredentialProvider<'static>
    };
    let _ = add_submodule(
        &sup,
        &AddSubmoduleOptions {
            url: url.clone(),
            path: "child".to_string(),
            branch: None,
        },
        &mut credentials_for,
    );
    let added = proxy.request_lines()[before..].to_vec();

    assert_eq!(added.first(), Some(&expected), "submodule add: {added:?}");
}
