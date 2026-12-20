//! The built-in SSH transport with an SSH agent (#1467): the agent's key signs in when no key
//! file does, and `IdentitiesOnly yes` leaves the agent out. One test in its own binary, because
//! it sets `SSH_AUTH_SOCK` for the process. Unix only: Windows runners have no `sshd`, and
//! Windows OpenSSH's agent listens on a named pipe.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use git_core::remote::{
    fetch_remote, CredentialProvider, RemoteError, TransferErrorKind, TransferProgress,
    TransferReporter,
};
use git_core::ssh_config::with_home;
use git_core::ssh_keys::SshKeys;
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

/// A throwaway `ssh-agent` on a socket of its own, killed when dropped.
struct Agent {
    child: Child,
    socket: PathBuf,
}

impl Agent {
    fn start(dir: &Path, key: &Path) -> Self {
        let socket = dir.join("agent.sock");
        let child = Command::new("ssh-agent")
            .args(["-D", "-a"])
            .arg(&socket)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let agent = Self { child, socket };
        // The socket appears at bind() but accepts only after listen(): retry ssh-add until
        // the agent answers.
        let deadline = Instant::now() + Duration::from_secs(20);
        while !Command::new("ssh-add")
            .env("SSH_AUTH_SOCK", &agent.socket)
            .arg(key)
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
        {
            assert!(Instant::now() < deadline, "ssh-add never reached the agent");
            std::thread::sleep(Duration::from_millis(50));
        }
        agent
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn fetch(home: &Path, repo: &git2::Repository) -> Result<(), RemoteError> {
    with_home(home, || {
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

#[test]
fn the_agent_signs_in_unless_identities_only_is_set() {
    git_core::repo::configure_libgit2();
    if !test_support::require("OpenSSH's sshd", SshServer::available())
        || !test_support::require_tool("git")
        || !test_support::require_tool("ssh-agent")
        || !test_support::require_tool("ssh-add")
    {
        return;
    }
    let keys = tempfile::TempDir::new().unwrap();
    let key = keys.path().join("agent_key");
    test_support::keygen(&key, "ed25519", "");
    let public = std::fs::read_to_string(keys.path().join("agent_key.pub")).unwrap();
    // A socket path is limited to about 100 bytes: under /tmp, whatever TMPDIR is.
    let socket_dir = tempfile::TempDir::new_in("/tmp").unwrap();
    let agent = Agent::start(socket_dir.path(), &key);
    // This binary's only test: no other thread reads the environment meanwhile.
    std::env::set_var("SSH_AUTH_SOCK", &agent.socket);

    let server = SshServer::start(&[public.trim().to_string()]);
    let home = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(home.path().join(".ssh")).unwrap();
    std::fs::write(
        home.path().join(".ssh/known_hosts"),
        format!("{}\n", server.known_hosts_line()),
    )
    .unwrap();

    let (work_dir, _work) = common::init_repo();
    common::git_ok(work_dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(work_dir.path(), "f", "one\n");
    common::git_ok(work_dir.path(), &["add", "f"]);
    common::git_ok(work_dir.path(), &["commit", "-q", "-m", "one"]);
    let up = keys.path().join("up.git");
    common::git_ok(
        work_dir.path(),
        &["clone", "-q", "--bare", ".", up.to_str().unwrap()],
    );

    let (_dir, repo) = common::init_repo();
    repo.remote("origin", &server.url(&up)).unwrap();
    fetch(home.path(), &repo).unwrap();
    assert!(repo.find_reference("refs/remotes/origin/main").is_ok());

    std::fs::write(
        home.path().join(".ssh/config"),
        "Host *\n  IdentitiesOnly yes\n",
    )
    .unwrap();
    let (_dir, repo) = common::init_repo();
    repo.remote("origin", &server.url(&up)).unwrap();
    let error = fetch(home.path(), &repo).unwrap_err();
    assert_eq!(
        error.transfer_error_kind(),
        TransferErrorKind::SshAgentFailure
    );
}
