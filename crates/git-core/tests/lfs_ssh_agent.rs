//! `git-lfs-authenticate` over the built-in SSH transport signs in with the SSH agent's key
//! when no key file holds one (#1470). One test in its own binary, because it sets
//! `SSH_AUTH_SOCK` for the process. Unix only: Windows runners have no `sshd`, and Windows
//! OpenSSH's agent listens on a named pipe.
#![cfg(unix)]

mod common;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use git2::Repository;
use git_core::lfs::{HttpBody, HttpRequest, HttpResponse, LfsHost};
use git_core::remote::{CredentialProvider, RemoteAuthMode};
use git_core::ssh_config::with_home;
use git_core::ssh_keys::SshKeys;
use test_support::{LfsServer, SshServer};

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

struct Host;

impl LfsHost for Host {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let body = match request.body {
            HttpBody::Empty => Vec::new(),
            HttpBody::Bytes(bytes) => bytes,
            HttpBody::File { path, .. } => std::fs::read(path).map_err(|e| e.to_string())?,
        };
        let (status, body) = test_support::http_request(
            request.method,
            &request.url,
            &request.headers,
            &body,
            request.proxy.as_deref(),
        )?;
        Ok(HttpResponse {
            status,
            body: Box::new(Cursor::new(body)),
        })
    }

    fn credentials(&self, _profile: Option<RemoteAuthMode>) -> Box<dyn CredentialProvider + '_> {
        Box::new(BuiltinSsh::default())
    }
}

/// A throwaway `ssh-agent` on a socket of its own holding `key`, killed when dropped.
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

#[test]
fn the_agent_s_key_signs_in_to_ask_git_lfs_authenticate() {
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

    let lfs = LfsServer::start(None);
    let script = tempfile::TempDir::new().unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        let path = script.path().join("git-lfs-authenticate");
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\necho \"$@\" >> '{}'\nprintf '%s' '{{\"href\":\"{}\"}}'\n",
                script.path().join("args").display(),
                lfs.url("via-ssh")
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let server = SshServer::start_with_path(&[public.trim().to_string()], Some(script.path()));
    // No key file in this home: only the agent can sign in.
    let home = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(home.path().join(".ssh")).unwrap();
    std::fs::write(
        home.path().join(".ssh/known_hosts"),
        format!("{}\n", server.known_hosts_line()),
    )
    .unwrap();

    let up = keys.path().join("up.git");
    Repository::init_bare(&up).unwrap();
    let (dir, repo) = common::init_repo();
    {
        let mut user = common::user_config(&repo);
        user.set_str("filter.lfs.process", "git-lfs filter-process")
            .unwrap();
        user.set_bool("filter.lfs.required", true).unwrap();
    }
    repo.remote("origin", &server.url(&up)).unwrap();
    common::write_file(dir.path(), ".gitattributes", "*.bin filter=lfs -text\n");
    common::commit_all(&repo, "base");
    let content = b"signed in by the agent\n";
    let oid: String = {
        use sha2::{Digest, Sha256};
        Sha256::digest(content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
        content.len()
    );
    lfs.put_object(&oid, content);
    let parent = repo.head().unwrap().peel_to_commit().unwrap();
    let mut builder = repo.treebuilder(Some(&parent.tree().unwrap())).unwrap();
    builder
        .insert("a.bin", repo.blob(pointer.as_bytes()).unwrap(), 0o100644)
        .unwrap();
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(
        Some("refs/heads/other"),
        &signature,
        &signature,
        "lfs",
        &tree,
        &[&parent],
    )
    .unwrap();
    git_core::lfs::set_thread_host(Some(Arc::new(Host)));

    with_home(home.path(), || {
        git_core::branch::switch_branch(&repo, "other").unwrap();
    });

    assert_eq!(
        std::fs::read_to_string(script.path().join("args"))
            .unwrap_or_default()
            .trim(),
        format!("{} download", up.display())
    );
    assert_eq!(std::fs::read(dir.path().join("a.bin")).unwrap(), content);
}
