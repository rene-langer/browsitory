//! `http.sslVerify`, `http.sslCAInfo` and `http.sslCAPath` for HTTPS remotes (#1294), set in the
//! user's config and compared with `git fetch`. The server is `openssl s_server` with a self-signed certificate made for the
//! test: it answers any request with an HTML page, so a fetch that got past the certificate
//! check fails on the page instead. Linux only: libgit2 uses OpenSSL there, and the system's TLS
//! elsewhere, where Browsitory leaves the CA settings to the system (see `network.rs`).
#![cfg(all(unix, not(target_os = "macos")))]

mod common;

use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::init_repo;
use git_core::remote::{
    fetch_remote, CredentialProvider, RemoteError, TransferProgress, TransferReporter,
};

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

/// `openssl s_server` on a free local port, with a certificate of its own for `127.0.0.1`. Its
/// subject is `name`, the test's own: OpenSSL takes a CA it already holds by that subject (one
/// another test made trusted, in the store all tests share) before it looks in a CA folder.
struct TlsServer {
    child: Child,
    port: u16,
    cert: PathBuf,
}

impl TlsServer {
    fn start(dir: &Path, name: &str) -> Self {
        let cert = dir.join("cert.pem");
        let key = dir.join("key.pem");
        let made = Command::new("openssl")
            .args([
                "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
            ])
            .arg("-subj")
            .arg(format!("/CN={name}"))
            .args(["-addext", "subjectAltName=IP:127.0.0.1"])
            .arg("-keyout")
            .arg(&key)
            .arg("-out")
            .arg(&cert)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("run openssl req");
        assert!(made.success(), "openssl req failed");
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
            listener.local_addr().expect("address").port()
        };
        let child = Command::new("openssl")
            .args(["s_server", "-quiet", "-www", "-accept", &port.to_string()])
            .arg("-cert")
            .arg(&cert)
            .arg("-key")
            .arg(&key)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("run openssl s_server");
        let started = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "openssl s_server didn't start"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        Self { child, port, cert }
    }

    fn url(&self) -> String {
        format!("https://127.0.0.1:{}/repo.git", self.port)
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn certificate_failure(error: &RemoteError) -> bool {
    match error {
        RemoteError::Git(error) | RemoteError::Unreachable(error) => {
            error.code() == git2::ErrorCode::Certificate
        }
        _ => false,
    }
}

fn fetch(repo: &git2::Repository) -> RemoteError {
    fetch_remote(
        repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .expect_err("the server serves no repository")
}

/// `git fetch origin`'s stderr in `repo`, with its user config (`common::user_config`) as the
/// global one; it never succeeds against the server.
fn git_fetch(repo: &git2::Repository) -> String {
    let mut git = test_support::git_command(repo.workdir().unwrap());
    let user = repo.path().join("user.gitconfig");
    if user.exists() {
        git.env("GIT_CONFIG_GLOBAL", user);
    }
    let output = git
        .args(["fetch", "origin"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run git");
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn git_rejects_the_certificate(stderr: &str) -> bool {
    stderr.contains("certificate")
}

/// A server signed by no CA the system knows: refused, as git refuses it, until the setting in
/// the user's config.
/// `with_git`: git's TLS library takes the setting too (curl with GnuTLS, as on Ubuntu, has no
/// CA folder).
fn refused_until(
    name: &str,
    with_git: bool,
    setting: impl FnOnce(&git2::Repository, &TlsServer, &Path),
) {
    let dir = tempfile::TempDir::new().unwrap();
    let server = TlsServer::start(dir.path(), name);
    let (_repo_dir, repo) = init_repo();
    repo.remote("origin", &server.url()).unwrap();

    let refused = fetch(&repo);
    let git_refused = git_fetch(&repo);
    assert!(certificate_failure(&refused), "ours: {refused:?}");
    assert!(
        git_rejects_the_certificate(&git_refused),
        "git's: {git_refused}"
    );

    setting(&repo, &server, dir.path());
    let past = fetch(&repo);
    assert!(!certificate_failure(&past), "ours: {past:?}");
    if with_git {
        let git_past = git_fetch(&repo);
        assert!(!git_rejects_the_certificate(&git_past), "git's: {git_past}");
    }
}

#[test]
fn ssl_verify_false_skips_the_certificate_check_as_git_does() {
    if !test_support::require_tool("git") || !test_support::require_tool("openssl") {
        return;
    }
    refused_until("browsitory-ssl-verify", true, |repo, _, _| {
        common::user_config(repo)
            .set_bool("http.sslVerify", false)
            .unwrap();
    });
}

/// With `http.sslVerify` off the transfer gets past TLS altogether: it fails only because the
/// server serves no repository, never on the certificate under any error code (with a
/// certificate callback that passes libgit2's own verdict through, libgit2 reports the refusal
/// as a generic SSL error, #1467).
#[test]
fn ssl_verify_false_gets_past_tls_whatever_libgit2_thinks_of_the_certificate() {
    if !test_support::require_tool("openssl") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let server = TlsServer::start(dir.path(), "browsitory-ssl-verify-past");
    let (_repo_dir, repo) = init_repo();
    repo.remote("origin", &server.url()).unwrap();
    common::user_config(&repo)
        .set_bool("http.sslVerify", false)
        .unwrap();

    let past = fetch(&repo);

    let error = match &past {
        RemoteError::Git(error) | RemoteError::Unreachable(error) => error,
        other => panic!("{other:?}"),
    };
    assert_ne!(error.class(), git2::ErrorClass::Ssl, "{past:?}");
    assert!(!error.message().contains("certificate"), "{past:?}");
}

#[test]
fn ssl_ca_info_trusts_its_certificates_as_git_does() {
    if !test_support::require_tool("git") || !test_support::require_tool("openssl") {
        return;
    }
    refused_until("browsitory-ssl-ca-info", true, |repo, server, _| {
        common::user_config(repo)
            .set_str("http.sslCAInfo", server.cert.to_str().unwrap())
            .unwrap();
    });
}

#[test]
fn ssl_ca_path_trusts_its_certificates_as_git_does() {
    if !test_support::require_tool("git") || !test_support::require_tool("openssl") {
        return;
    }
    refused_until("browsitory-ssl-ca-path", false, |repo, server, dir| {
        let cas = dir.join("cas");
        std::fs::create_dir(&cas).unwrap();
        std::fs::copy(&server.cert, cas.join("server.pem")).unwrap();
        let rehashed = Command::new("openssl")
            .arg("rehash")
            .arg(&cas)
            .status()
            .expect("run openssl rehash");
        assert!(rehashed.success(), "openssl rehash failed");
        common::user_config(repo)
            .set_str("http.sslCAPath", cas.to_str().unwrap())
            .unwrap();
    });
}

/// The TLS settings in the repository's own config change nothing: the server is still refused.
/// Its CAs would otherwise be trusted by the whole process, for every repository opened after
/// it. (git uses them for that repository.)
#[test]
fn the_repository_s_own_tls_settings_are_ignored() {
    if !test_support::require_tool("openssl") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let server = TlsServer::start(dir.path(), "browsitory-repository-tls");
    let cas = dir.path().join("cas");
    std::fs::create_dir(&cas).unwrap();
    std::fs::copy(&server.cert, cas.join("server.pem")).unwrap();
    let rehashed = Command::new("openssl")
        .arg("rehash")
        .arg(&cas)
        .status()
        .expect("run openssl rehash");
    assert!(rehashed.success(), "openssl rehash failed");
    let settings: [(&str, &str); 3] = [
        ("http.sslVerify", "false"),
        ("http.sslCAInfo", server.cert.to_str().unwrap()),
        ("http.sslCAPath", cas.to_str().unwrap()),
    ];
    for (key, value) in settings {
        let (_repo_dir, repo) = init_repo();
        repo.remote("origin", &server.url()).unwrap();
        repo.config().unwrap().set_str(key, value).unwrap();

        let refused = fetch(&repo);

        assert!(certificate_failure(&refused), "{key}: {refused:?}");
    }
}
