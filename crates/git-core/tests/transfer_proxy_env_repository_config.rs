//! The environment's proxy applies to a fetch whose repository's own config names another one:
//! Browsitory reads the proxy from the user's config and the environment only. A file of its
//! own: it sets `https_proxy` for the whole test process, and its single test runs alone, so no
//! other thread reads the environment while it changes.

mod common;

use git_core::remote::{fetch_remote, CredentialProvider, TransferProgress, TransferReporter};
use test_support::AuthServer;

/// The remote's host: a name that never resolves, so only a proxy reaches it. Not a loopback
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

#[test]
fn the_environment_s_proxy_wins_over_one_only_the_repository_s_config_names() {
    let proxy = AuthServer::start();
    let repository_proxy = AuthServer::start();
    std::env::set_var("https_proxy", &proxy.base);
    let (_dir, repo) = common::init_repo();
    repo.remote("origin", &format!("https://{REMOTE_HOST}/repo.git"))
        .unwrap();
    repo.config()
        .unwrap()
        .set_str("http.proxy", &repository_proxy.base)
        .unwrap();

    let _ = fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    );

    let expected = format!("CONNECT {REMOTE_HOST} HTTP/1.1");
    let lines = proxy.request_lines();
    assert_eq!(lines.first(), Some(&expected), "{lines:?}");
    assert_eq!(repository_proxy.request_lines(), Vec::<String>::new());
}
