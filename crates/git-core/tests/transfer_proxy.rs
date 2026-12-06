//! Fetch and push go through the proxy git would use (#1294): `remote.<name>.proxy`, then
//! `http.proxy`. The proxy is `test_support::AuthServer`, which notes each request line; the
//! remote's host never resolves, so a transfer that skipped the proxy never reaches anything.
//! The environment's proxy variables are `transfer_proxy_env.rs`'s.
//!
//! The remotes are `https://`: libgit2 1.9 tunnels those through the proxy (`CONNECT`), but
//! sends a plain `http://` remote's requests straight to the remote's host, in the proxy's
//! request form (`httpclient.c`'s `http_client_connect` connects to the proxy only for
//! `https`).

mod common;

use common::init_repo;
use git_core::remote::{
    fetch_remote, push_current_branch, CredentialProvider, TransferProgress, TransferReporter,
};
use test_support::AuthServer;

/// The remotes' host: a name that never resolves, so only a proxy reaches it. Not a loopback
/// address, which WinHTTP (libgit2's HTTP on Windows) never sends through a proxy.
const REMOTE_HOST: &str = "browsitory-test.invalid:8443";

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
fn the_remote_s_own_proxy_wins_over_http_proxy() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let other = AuthServer::start();
    let (dir, repo) = init_repo();
    let url = format!("https://{REMOTE_HOST}/repo.git");
    repo.remote("origin", &url).unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("http.proxy", &other.base).unwrap();
    config.set_str("remote.origin.proxy", &proxy.base).unwrap();

    fetch(&repo);
    let ours = proxy.request_lines();
    git_fails(dir.path(), &["fetch", "origin"]);
    let theirs = proxy.request_lines()[ours.len()..].to_vec();

    assert!(!ours.is_empty(), "our fetch skipped remote.origin.proxy");
    assert!(
        !theirs.is_empty(),
        "git's fetch skipped remote.origin.proxy"
    );
    assert_eq!(other.request_lines(), Vec::<String>::new());
}

#[test]
fn a_fetch_tunnels_through_http_proxy_as_git_fetch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let (dir, repo) = init_repo();
    repo.remote("origin", &format!("https://{REMOTE_HOST}/repo.git"))
        .unwrap();
    repo.config()
        .unwrap()
        .set_str("http.proxy", &proxy.base)
        .unwrap();
    let expected = format!("CONNECT {REMOTE_HOST} HTTP/1.1");

    fetch(&repo);
    let ours = proxy.request_lines();
    git_fails(dir.path(), &["fetch", "origin"]);
    let theirs = proxy.request_lines()[ours.len()..].to_vec();

    assert_eq!(ours.first(), Some(&expected), "ours: {ours:?}");
    assert_eq!(theirs.first(), Some(&expected), "git's: {theirs:?}");
}

#[test]
fn a_push_tunnels_through_http_proxy_as_git_push_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let (dir, repo) = init_repo();
    common::write_file(dir.path(), "a.txt", "a\n");
    common::commit_all(&repo, "first");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    repo.remote("origin", &format!("https://{REMOTE_HOST}/repo.git"))
        .unwrap();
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
    let expected = format!("CONNECT {REMOTE_HOST} HTTP/1.1");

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

/// libgit2 1.9 sends a plain `http://` remote's requests straight to the remote's host, proxy
/// or not (#1312). With a proxy set the transfer is refused before it connects, so nothing goes
/// around the proxy; `git fetch` goes through it. (WinHTTP, libgit2's HTTP on Windows, uses the
/// proxy for `http://` too, and never for a loopback address.)
#[cfg(not(windows))]
#[test]
fn a_plain_http_fetch_with_a_proxy_is_refused_where_git_fetch_uses_the_proxy() {
    if !test_support::require_tool("git") {
        return;
    }
    let proxy = AuthServer::start();
    let remote = AuthServer::start();
    let (dir, repo) = init_repo();
    repo.remote("origin", &remote.url("repo.git")).unwrap();
    repo.config()
        .unwrap()
        .set_str("http.proxy", &proxy.base)
        .unwrap();

    let error = fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap_err();

    assert!(error.to_string().contains("proxy"), "{error}");
    assert_eq!(
        error.transfer_error_kind(),
        git_core::remote::TransferErrorKind::ProxyUnsupported
    );
    assert_eq!(
        remote.request_lines(),
        Vec::<String>::new(),
        "went around the proxy"
    );
    assert_eq!(proxy.request_lines(), Vec::<String>::new());
    git_fails(dir.path(), &["fetch", "origin"]);
    assert!(
        !proxy.request_lines().is_empty(),
        "git fetch skipped the proxy"
    );
}

#[cfg(not(windows))]
#[test]
fn a_plain_http_push_with_a_proxy_is_refused() {
    let proxy = AuthServer::start();
    let remote = AuthServer::start();
    let (dir, repo) = init_repo();
    common::write_file(dir.path(), "a.txt", "a\n");
    common::commit_all(&repo, "first");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    repo.remote("origin", &remote.url("repo.git")).unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("remote.origin.proxy", &proxy.base).unwrap();
    config
        .set_str(&format!("branch.{branch}.remote"), "origin")
        .unwrap();
    config
        .set_str(
            &format!("branch.{branch}.merge"),
            &format!("refs/heads/{branch}"),
        )
        .unwrap();

    let error = push_current_branch(
        &repo,
        "origin",
        true,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap_err();

    assert!(error.to_string().contains("proxy"), "{error}");
    assert_eq!(
        remote.request_lines(),
        Vec::<String>::new(),
        "went around the proxy"
    );
}

/// An empty `remote.<name>.proxy` turns the proxy off for that remote, as in git: the plain
/// `http://` remote is reached directly.
#[test]
fn a_plain_http_remote_whose_proxy_is_turned_off_is_reached_directly() {
    let proxy = AuthServer::start();
    let remote = AuthServer::start();
    let (_dir, repo) = init_repo();
    repo.remote("origin", &remote.url("repo.git")).unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("http.proxy", &proxy.base).unwrap();
    config.set_str("remote.origin.proxy", "").unwrap();

    let error = fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap_err();

    assert!(!error.to_string().contains("proxy"), "{error}");
    assert!(
        !remote.request_lines().is_empty(),
        "the remote was never asked"
    );
    assert_eq!(proxy.request_lines(), Vec::<String>::new());
}
