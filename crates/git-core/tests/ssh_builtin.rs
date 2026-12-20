//! The built-in SSH transport (libssh2) without an SSH agent (#1467), against OpenSSH's `sshd`
//! (`test_support::SshServer`): identity files from `~/.ssh` and `IdentityFile`, a
//! `~/.ssh/config` alias, a passphrase given once through `ssh_keys::give_passphrase`, and an
//! unknown host key confirmed into `known_hosts` as OpenSSH writes it; a changed one refused.
//! Each test has a home folder of its own (`ssh_config::with_home`) and no agent (the test
//! environment has none). Unix only: Windows runners have no `sshd`.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};

use git_core::remote::{
    fetch_all_as, fetch_remote, BoxedCredentialProvider, CredentialProvider, RemoteError,
    TransferErrorKind, TransferOperation, TransferProgress, TransferReporter,
};
use git_core::ssh_config::with_home;
use git_core::ssh_keys::{
    accept_host_key, give_passphrase, host_key_prompt, passphrase_prompt, SshKeys, SshPrompt,
};
use git_core::ssh_known_hosts::{fingerprint, key_from_public_line};
use test_support::SshServer;

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

/// What `repo-service`'s provider does for an SSH remote: the agent, then the identity files.
#[derive(Default)]
struct BuiltinSsh {
    keys: SshKeys,
}

impl CredentialProvider for BuiltinSsh {
    fn credential(
        &mut self,
        url: &str,
        username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        self.keys.credential(
            url,
            username.unwrap_or("git"),
            &git2::Cred::ssh_key_from_agent,
        )
    }
}

/// Also registers Browsitory's SSH transport, as the hosts do at startup, before any test of
/// this file connects.
fn available() -> bool {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(git_core::repo::configure_libgit2);
    test_support::require("OpenSSH's sshd", SshServer::available())
        && test_support::require_tool("git")
}

/// A home folder with `.ssh` and a key pair `~/.ssh/<name>` of `kind` protected by `passphrase`.
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join(".ssh")).unwrap();
        Self { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn ssh(&self, name: &str) -> PathBuf {
        self.dir.path().join(".ssh").join(name)
    }

    /// Makes `~/.ssh/<name>`; returns its public key line.
    fn key(&self, name: &str, passphrase: &str) -> String {
        test_support::keygen(&self.ssh(name), "ed25519", passphrase);
        std::fs::read_to_string(self.ssh(&format!("{name}.pub")))
            .unwrap()
            .trim()
            .to_string()
    }

    fn trust(&self, server: &SshServer) {
        std::fs::write(
            self.ssh("known_hosts"),
            format!("{}\n", server.known_hosts_line()),
        )
        .unwrap();
    }

    fn known_hosts(&self) -> String {
        std::fs::read_to_string(self.ssh("known_hosts")).unwrap_or_default()
    }
}

/// A bare repository `up.git` with one commit on `main`, and a repository to fetch into.
fn repos() -> (
    tempfile::TempDir,
    PathBuf,
    tempfile::TempDir,
    git2::Repository,
) {
    let root = tempfile::TempDir::new().unwrap();
    let (work_dir, _work) = common::init_repo();
    common::git_ok(work_dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(work_dir.path(), "f", "one\n");
    common::git_ok(work_dir.path(), &["add", "f"]);
    common::git_ok(work_dir.path(), &["commit", "-q", "-m", "one"]);
    let up = root.path().join("up.git");
    common::git_ok(
        work_dir.path(),
        &["clone", "-q", "--bare", ".", up.to_str().unwrap()],
    );
    let (dir, repo) = common::init_repo();
    (root, up, dir, repo)
}

fn fetch(home: &Home, repo: &git2::Repository) -> Result<(), RemoteError> {
    with_home(home.path(), || {
        fetch_remote(
            repo,
            "origin",
            None,
            "fetch".into(),
            &mut BuiltinSsh::default(),
            &mut Quiet,
            &|| false,
        )
    })
}

fn fetched(repo: &git2::Repository) -> bool {
    repo.find_reference("refs/remotes/origin/main").is_ok()
}

#[test]
fn a_default_key_file_signs_in_without_an_agent() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "");
    let server = SshServer::start(&[key]);
    home.trust(&server);
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();

    fetch(&home, &repo).unwrap();

    assert!(fetched(&repo));
}

#[test]
fn a_key_the_server_refuses_fails_as_before() {
    if !available() {
        return;
    }
    let home = Home::new();
    home.key("id_ed25519", "");
    let other = Home::new();
    let server = SshServer::start(&[other.key("id_ed25519", "")]);
    home.trust(&server);
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();

    let error = fetch(&home, &repo).unwrap_err();

    assert_eq!(
        error.transfer_error_kind(),
        TransferErrorKind::SshAgentFailure
    );
}

#[test]
fn an_alias_in_the_ssh_config_names_the_host_port_user_and_key() {
    if !available() {
        return;
    }
    let home = Home::new();
    home.key("id_ed25519", "");
    let custom = Home::new();
    let key = custom.key("work_key", "");
    let server = SshServer::start(&[key]);
    home.trust(&server);
    std::fs::write(
        home.ssh("config"),
        format!(
            "Host work-alias\n  HostName 127.0.0.1\n  Port {}\n  User {}\n  IdentityFile {}\n  \
             IdentitiesOnly yes\n",
            server.port,
            SshServer::user(),
            custom.ssh("work_key").display()
        ),
    )
    .unwrap();
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &format!("work-alias:{}", up.display()))
        .unwrap();

    fetch(&home, &repo).unwrap();

    assert!(fetched(&repo));
    assert_eq!(
        repo.find_remote("origin").unwrap().url().unwrap(),
        format!("work-alias:{}", up.display()),
        "the remote's URL stays as written"
    );
}

/// The config's `Port` applies to the host the URL names itself, with the URL's own user.
#[test]
fn a_config_port_for_the_url_s_own_host_applies() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "");
    let server = SshServer::start(&[key]);
    home.trust(&server);
    std::fs::write(
        home.ssh("config"),
        format!("Host 127.0.0.1\n  Port {}\n", server.port),
    )
    .unwrap();
    let (_root, up, _dir, repo) = repos();
    let url = format!("ssh://{}@127.0.0.1{}", SshServer::user(), up.display());
    repo.remote("origin", &url).unwrap();

    fetch(&home, &repo).unwrap();

    assert!(fetched(&repo));
}

/// The config's `User` applies to the host the URL names itself, and the path reaches the
/// server as written: libgit2 sends an `ssh://` path on without decoding it.
#[test]
fn a_config_user_for_the_url_s_own_host_applies_with_any_path() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "");
    let server = SshServer::start(&[key]);
    home.trust(&server);
    std::fs::write(
        home.ssh("config"),
        format!("Host 127.0.0.1\n  User {}\n", SshServer::user()),
    )
    .unwrap();
    let (root, up, _dir, repo) = repos();
    let odd = root.path().join("up dir %41.git");
    std::fs::rename(&up, &odd).unwrap();
    let url = format!("ssh://127.0.0.1:{}{}", server.port, odd.display());
    repo.remote("origin", &url).unwrap();

    fetch(&home, &repo).unwrap();

    assert!(fetched(&repo));
}

#[test]
fn an_unknown_host_key_is_shown_and_once_accepted_written_as_openssh_writes_it() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "");
    let server = SshServer::start(&[key]);
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();
    let expected = fingerprint(&key_from_public_line(&server.host_key_pub).unwrap());

    let error = fetch(&home, &repo).unwrap_err();

    assert_eq!(error.transfer_error_kind(), TransferErrorKind::SshHostKey);
    assert_eq!(
        host_key_prompt("127.0.0.1", server.port),
        Some(SshPrompt::UnknownHostKey {
            host: "127.0.0.1".into(),
            port: server.port,
            key_type: "ssh-ed25519".into(),
            fingerprint: expected.clone(),
        })
    );
    assert_eq!(home.known_hosts(), "");

    with_home(home.path(), || {
        accept_host_key("127.0.0.1", server.port, &expected)
    })
    .unwrap();

    assert_eq!(
        home.known_hosts(),
        format!("{}\n", server.known_hosts_line())
    );
    assert_eq!(host_key_prompt("127.0.0.1", server.port), None);
    fetch(&home, &repo).unwrap();
    assert!(fetched(&repo));
}

#[test]
fn only_the_fingerprint_shown_can_be_accepted() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "");
    let server = SshServer::start(&[key]);
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();
    fetch(&home, &repo).unwrap_err();

    let accepted = with_home(home.path(), || {
        accept_host_key("127.0.0.1", server.port, "SHA256:not-the-one-shown")
    });

    assert!(accepted.is_err());
    assert_eq!(home.known_hosts(), "");
}

#[test]
fn a_changed_host_key_is_refused_and_can_t_be_accepted() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "");
    let server = SshServer::start(&[key]);
    let impostor = Home::new();
    let old = impostor.key("old_host_key", "");
    let old_line = format!(
        "[127.0.0.1]:{} {}\n",
        server.port,
        old.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
    );
    std::fs::write(home.ssh("known_hosts"), &old_line).unwrap();
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();
    let shown = fingerprint(&key_from_public_line(&server.host_key_pub).unwrap());

    let error = fetch(&home, &repo).unwrap_err();

    assert_eq!(error.transfer_error_kind(), TransferErrorKind::SshHostKey);
    let (RemoteError::Git(git_error) | RemoteError::Unreachable(git_error)) = &error else {
        panic!("{error:?}");
    };
    assert!(
        git_error.message().contains("this could be an attack"),
        "{error:?}"
    );
    assert_eq!(
        host_key_prompt("127.0.0.1", server.port),
        Some(SshPrompt::ChangedHostKey {
            host: "127.0.0.1".into(),
            port: server.port,
            key_type: "ssh-ed25519".into(),
            fingerprint: shown.clone(),
            known_hosts: home.ssh("known_hosts"),
            line: 1,
        })
    );
    assert!(with_home(home.path(), || accept_host_key(
        "127.0.0.1",
        server.port,
        &shown
    ))
    .is_err());
    assert_eq!(home.known_hosts(), old_line);
    assert!(!fetched(&repo));
}

#[test]
fn an_encrypted_key_asks_for_its_passphrase_which_serves_one_connection() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "secret phrase");
    let server = SshServer::start(&[key]);
    home.trust(&server);
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();
    let path = home.ssh("id_ed25519");

    let error = fetch(&home, &repo).unwrap_err();

    assert_eq!(
        error.transfer_error_kind(),
        TransferErrorKind::SshKeyPassphrase
    );
    assert_eq!(
        passphrase_prompt(&path),
        Some(SshPrompt::Passphrase {
            key: path.clone(),
            again: false
        })
    );

    give_passphrase(&path, "secret phrase");
    fetch(&home, &repo).unwrap();
    assert!(fetched(&repo));

    let again = fetch(&home, &repo).unwrap_err();
    assert_eq!(
        again.transfer_error_kind(),
        TransferErrorKind::SshKeyPassphrase
    );
}

#[test]
fn a_wrong_passphrase_asks_again() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "secret phrase");
    let server = SshServer::start(&[key]);
    home.trust(&server);
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();
    let path = home.ssh("id_ed25519");

    give_passphrase(&path, "wrong");
    let error = fetch(&home, &repo).unwrap_err();

    assert_eq!(
        error.transfer_error_kind(),
        TransferErrorKind::SshKeyPassphrase
    );
    assert_eq!(
        passphrase_prompt(&path),
        Some(SshPrompt::Passphrase {
            key: path.clone(),
            again: true
        })
    );
}

#[test]
fn a_url_the_transport_can_t_read_fails_with_the_reason() {
    if !available() {
        return;
    }
    let home = Home::new();
    let (_root, _up, _dir, repo) = repos();
    repo.remote("origin", "git@[127.0.0.1:x").unwrap();

    let error = fetch(&home, &repo).unwrap_err();

    let RemoteError::Git(error) = error else {
        panic!("{error:?}");
    };
    assert_eq!(error.message(), "The SSH remote's URL has an unclosed '['.");
}

/// Without the `.pub` file libssh2 reads the public key from the private one, and a wrong
/// passphrase then fails the connection outright (not as a refused key): it asks again too.
#[test]
fn a_wrong_passphrase_for_a_key_without_its_pub_file_asks_again() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "secret phrase");
    std::fs::remove_file(home.ssh("id_ed25519.pub")).unwrap();
    let server = SshServer::start(&[key]);
    home.trust(&server);
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();
    let path = home.ssh("id_ed25519");

    give_passphrase(&path, "wrong");
    let error = fetch(&home, &repo).unwrap_err();

    assert_eq!(
        error.transfer_error_kind(),
        TransferErrorKind::SshKeyPassphrase
    );
    assert_eq!(
        passphrase_prompt(&path),
        Some(SshPrompt::Passphrase {
            key: path.clone(),
            again: true
        })
    );
}

fn background_fetch(home: &Home, repo: &git2::Repository) -> Vec<(String, TransferErrorKind)> {
    with_home(home.path(), || {
        fetch_all_as(
            TransferOperation::BackgroundFetch,
            repo,
            None,
            "background".into(),
            &mut |_name: &str| -> Result<BoxedCredentialProvider<'static>, RemoteError> {
                Ok(Box::new(BuiltinSsh::default()))
            },
            &mut Quiet,
            &|| false,
        )
        .unwrap()
        .failed
    })
}

#[test]
fn a_background_fetch_leaves_no_prompt_behind() {
    if !available() {
        return;
    }
    let home = Home::new();
    let key = home.key("id_ed25519", "secret phrase");
    let server = SshServer::start(&[key]);
    let (_root, up, _dir, repo) = repos();
    repo.remote("origin", &server.url(&up)).unwrap();

    let unknown_host = background_fetch(&home, &repo);
    home.trust(&server);
    let locked_key = background_fetch(&home, &repo);

    assert_eq!(
        unknown_host,
        [("origin".to_string(), TransferErrorKind::SshHostKey)]
    );
    assert_eq!(host_key_prompt("127.0.0.1", server.port), None);
    assert_eq!(locked_key.len(), 1);
    assert_eq!(passphrase_prompt(&home.ssh("id_ed25519")), None);
}
