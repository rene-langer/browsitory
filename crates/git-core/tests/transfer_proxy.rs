//! Fetch and push go through the proxy git would use (#1294): `remote.<name>.proxy`, then
//! `http.proxy`. The proxy is `test_support::AuthServer`, which notes each request line; the
//! remote's own port is closed, so a transfer that skipped the proxy never reaches anything.
//! The environment's proxy variables are `transfer_proxy_env.rs`'s.

mod common;

use common::init_repo;
use git_core::remote::{
    fetch_remote, push_current_branch, CredentialProvider, TransferProgress, TransferReporter,
};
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

/// A local port nothing listens on.
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("address").port()
}

fn fetch(repo: &git2::Repository) {
    let _ = fetch_remote(
        repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    );
}

/// `git <args>` in `dir`, which fails at the proxy: no terminal prompt for the 401.
fn git_fails(dir: &std::path::Path, args: &[&str]) {
    let output = test_support::git_command(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run git");
    assert!(!output.status.success(), "git {args:?} reached nothing");
}

#[test]
fn a_fetch_goes_through_http_proxy_as_git_fetch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let (dir, repo) = init_repo();
    let url = format!("http://127.0.0.1:{}/repo.git", closed_port());
    repo.remote("origin", &url).unwrap();
    repo.config()
        .unwrap()
        .set_str("http.proxy", &proxy.base)
        .unwrap();
    let expected = format!("GET {url}/info/refs?service=git-upload-pack HTTP/1.1");

    fetch(&repo);
    let ours = proxy.request_lines();
    git_fails(dir.path(), &["fetch", "origin"]);
    let theirs = proxy.request_lines()[ours.len()..].to_vec();

    assert_eq!(ours.first(), Some(&expected), "ours: {ours:?}");
    assert_eq!(theirs.first(), Some(&expected), "git's: {theirs:?}");
}

#[test]
fn the_remote_s_own_proxy_wins_over_http_proxy() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let other = AuthServer::start();
    let (dir, repo) = init_repo();
    let url = format!("http://127.0.0.1:{}/repo.git", closed_port());
    repo.remote("origin", &url).unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("http.proxy", &other.base).unwrap();
    config.set_str("remote.origin.proxy", &proxy.base).unwrap();

    fetch(&repo);
    let ours = proxy.request_lines();
    git_fails(dir.path(), &["fetch", "origin"]);
    let theirs = proxy.request_lines()[ours.len()..].to_vec();

    assert!(!ours.is_empty(), "our fetch skipped remote.origin.proxy");
    assert!(!theirs.is_empty(), "git's fetch skipped remote.origin.proxy");
    assert_eq!(other.request_lines(), Vec::<String>::new());
}

#[test]
fn an_https_fetch_tunnels_through_the_proxy_as_git_fetch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let (dir, repo) = init_repo();
    let port = closed_port();
    repo.remote("origin", &format!("https://127.0.0.1:{port}/repo.git"))
        .unwrap();
    repo.config()
        .unwrap()
        .set_str("http.proxy", &proxy.base)
        .unwrap();
    let expected = format!("CONNECT 127.0.0.1:{port} HTTP/1.1");

    fetch(&repo);
    let ours = proxy.request_lines();
    git_fails(dir.path(), &["fetch", "origin"]);
    let theirs = proxy.request_lines()[ours.len()..].to_vec();

    assert_eq!(ours.first(), Some(&expected), "ours: {ours:?}");
    assert_eq!(theirs.first(), Some(&expected), "git's: {theirs:?}");
}

#[test]
fn a_push_goes_through_http_proxy_as_git_push_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let (dir, repo) = init_repo();
    common::write_file(dir.path(), "a.txt", "a\n");
    common::commit_all(&repo, "first");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let url = format!("http://127.0.0.1:{}/repo.git", closed_port());
    repo.remote("origin", &url).unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("http.proxy", &proxy.base).unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "origin")
        .unwrap();
    config
        .set_str(
            &format!("branch.{branch}.merge"),
            &format!("refs/heads/{branch}"),
        )
        .unwrap();
    let expected = format!("GET {url}/info/refs?service=git-receive-pack HTTP/1.1");

    let _ = push_current_branch(
        &repo,
        "origin",
        true,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    );
    let ours = proxy.request_lines();
    git_fails(dir.path(), &["push", "origin"]);
    let theirs = proxy.request_lines()[ours.len()..].to_vec();

    assert_eq!(ours.first(), Some(&expected), "ours: {ours:?}");
    assert_eq!(theirs.first(), Some(&expected), "git's: {theirs:?}");
}
