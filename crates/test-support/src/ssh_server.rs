//! OpenSSH's `sshd` on loopback, run as the current user (#1467), so libgit2's built-in SSH
//! transport (libssh2) can be tested against a real SSH server: key files, host keys, a
//! `~/.ssh/config` alias. Git commands run as the user through `sshd`, so a repository is named
//! by its absolute path. Unix only; [`SshServer::available`] says whether `sshd` is installed.

use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CANDIDATES: [&str; 2] = ["/usr/sbin/sshd", "/usr/local/sbin/sshd"];

pub struct SshServer {
    /// The port it listens on, on `127.0.0.1`.
    pub port: u16,
    /// Its ed25519 host key's public half (`ssh-ed25519 AAAA… comment`).
    pub host_key_pub: String,
    /// The host key's public key file.
    pub host_key_pub_path: PathBuf,
    child: Child,
    _dir: tempfile::TempDir,
}

impl SshServer {
    /// The `sshd` this machine has, if any.
    pub fn program() -> Option<PathBuf> {
        CANDIDATES
            .iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())
    }

    /// Whether `sshd` and `ssh-keygen` are installed.
    pub fn available() -> bool {
        Self::program().is_some() && crate::program_available("ssh-keygen")
    }

    /// Starts `sshd`, letting in the public keys `authorized` (lines of `authorized_keys`).
    pub fn start(authorized: &[String]) -> Self {
        Self::start_with_path(authorized, None)
    }

    /// [`SshServer::start`], with `extra` first on the `PATH` of the commands it runs.
    pub fn start_with_path(authorized: &[String], extra: Option<&Path>) -> Self {
        let program = Self::program().expect("sshd");
        let dir = tempfile::TempDir::new().expect("sshd dir");
        let host_key = dir.path().join("host_key");
        keygen(&host_key, "ed25519", "");
        let host_key_pub_path = dir.path().join("host_key.pub");
        let host_key_pub = std::fs::read_to_string(&host_key_pub_path)
            .expect("host key")
            .trim()
            .to_string();
        let authorized_keys = dir.path().join("authorized_keys");
        std::fs::write(&authorized_keys, authorized.join("\n") + "\n").expect("authorized_keys");
        let git_dir = Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .ok()
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .and_then(|path| {
                Path::new(path.trim())
                    .parent()
                    .map(|dir| dir.display().to_string())
            })
            .unwrap_or_else(|| "/usr/bin".to_string());
        let git_dir = match extra {
            Some(extra) => format!("{}:{git_dir}", extra.display()),
            None => git_dir,
        };
        let port = free_port();
        let config = dir.path().join("sshd_config");
        std::fs::write(
            &config,
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nAuthorizedKeysFile {}\n\
                 PidFile {}\nStrictModes no\nPasswordAuthentication no\n\
                 KbdInteractiveAuthentication no\nSetEnv PATH={git_dir}:/usr/bin:/bin\n",
                host_key.display(),
                authorized_keys.display(),
                dir.path().join("sshd.pid").display(),
            ),
        )
        .expect("sshd_config");
        let log = dir.path().join("sshd.log");
        let child = Command::new(program)
            .arg("-f")
            .arg(&config)
            .args(["-D", "-E"])
            .arg(&log)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start sshd");
        let started = Instant::now();
        loop {
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            if text.contains("Server listening") {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "sshd didn't start: {text}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Self {
            port,
            host_key_pub,
            host_key_pub_path,
            child,
            _dir: dir,
        }
    }

    /// The user `sshd` lets in: the one running the tests.
    pub fn user() -> String {
        std::env::var("USER")
            .ok()
            .filter(|user| !user.is_empty())
            .or_else(|| {
                Command::new("id")
                    .arg("-un")
                    .output()
                    .ok()
                    .and_then(|output| String::from_utf8(output.stdout).ok())
                    .map(|user| user.trim().to_string())
            })
            .expect("user name")
    }

    /// `ssh://<user>@127.0.0.1:<port><path>`: the repository at the absolute `path`.
    pub fn url(&self, path: &Path) -> String {
        format!(
            "ssh://{}@127.0.0.1:{}{}",
            Self::user(),
            self.port,
            path.display()
        )
    }

    /// The `known_hosts` line OpenSSH writes for this server's host key.
    pub fn known_hosts_line(&self) -> String {
        let mut parts = self.host_key_pub.split_whitespace();
        let kind = parts.next().unwrap_or_default();
        let key = parts.next().unwrap_or_default();
        format!("[127.0.0.1]:{} {kind} {key}", self.port)
    }
}

impl Drop for SshServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `ssh-keygen -t <kind> -N <passphrase> -f <path>` (`extra` arguments before `-f`).
pub fn keygen(path: &Path, kind: &str, passphrase: &str) {
    keygen_with(path, kind, passphrase, &[]);
}

/// [`keygen`] with `extra` options (`-m PEM`, `-b 2048`).
pub fn keygen_with(path: &Path, kind: &str, passphrase: &str, extra: &[&str]) {
    let _ = std::fs::remove_file(path);
    let mut output = Command::new("ssh-keygen")
        .args(["-q", "-t", kind, "-N", passphrase, "-C", "test"])
        .args(extra)
        .arg("-f")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("ssh-keygen");
    let status = output.wait().expect("ssh-keygen");
    let mut err = String::new();
    if let Some(mut stderr) = output.stderr.take() {
        let _ = stderr.read_to_string(&mut err);
    }
    assert!(status.success(), "ssh-keygen -t {kind}: {err}");
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("bind")
        .local_addr()
        .expect("address")
        .port()
}
