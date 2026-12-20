//! Identity files, passphrases and host-key confirmations for the built-in SSH transport
//! (#1467).

use std::path::{Path, PathBuf};

/// What a private key file is, as far as this build's libssh2 is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFile {
    /// The key type, as OpenSSH names it (`ssh-ed25519`, `ssh-rsa`, …), when the file says.
    pub kind: Option<String>,
    pub encrypted: bool,
    /// This build can sign in with it.
    pub usable: bool,
}

/// Reads the private key file at `path`; `None` when it is no private key.
pub fn inspect(_path: &Path) -> Option<KeyFile> {
    None
}

/// Something the user must answer before the built-in SSH can connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshPrompt {
    UnknownHostKey {
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
    },
    ChangedHostKey {
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
        known_hosts: PathBuf,
        line: usize,
    },
    Passphrase {
        key: PathBuf,
        /// The passphrase given for it was wrong.
        again: bool,
    },
}

/// The prompt the last failed connection left, if any.
pub fn latest_prompt() -> Option<SshPrompt> {
    None
}

/// The host-key prompt a failed connection to `host` and `port` left, if any.
pub fn host_key_prompt(_host: &str, _port: u16) -> Option<SshPrompt> {
    None
}

/// The passphrase prompt a failed connection left for `key`, if any.
pub fn passphrase_prompt(_key: &Path) -> Option<SshPrompt> {
    None
}

/// Trusts the unknown host key of `host` and `port` a failed connection showed with
/// `fingerprint`: appends it to the user's `known_hosts` as OpenSSH does.
pub fn accept_host_key(_host: &str, _port: u16, _fingerprint: &str) -> Result<(), String> {
    Err("not implemented".to_string())
}

/// `passphrase` for `key`, for the next connection that uses it (once).
pub fn give_passphrase(_key: &Path, _passphrase: &str) {}

/// The credentials of one SSH sign-in, in OpenSSH's order: the agent, then the identity files.
#[derive(Default)]
pub struct SshKeys {}

impl SshKeys {
    pub fn new() -> Self {
        Self {}
    }

    /// The next credential to try for `url` (the remote's, as libgit2 gives it) as `username`;
    /// `agent` makes the agent's. Fails once nothing is left to try.
    pub fn credential(
        &mut self,
        _url: &str,
        username: &str,
        agent: &dyn Fn(&str) -> Result<git2::Cred, git2::Error>,
    ) -> Result<git2::Cred, git2::Error> {
        agent(username)
    }
}
