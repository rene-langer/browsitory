//! OpenSSH's `known_hosts` for the built-in SSH transport (#1467).

use std::path::{Path, PathBuf};

/// What the known-hosts files say about a server's host key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyVerdict {
    Known,
    Unknown,
    /// Another key is recorded for the host (or this one is revoked): `file`, line `line`.
    Changed {
        file: PathBuf,
        line: usize,
    },
}

/// The verdict of `files` on `key` (the SSH wire blob) for `host` and `port`.
pub fn verdict(_files: &[PathBuf], _host: &str, _port: u16, _key: &[u8]) -> HostKeyVerdict {
    HostKeyVerdict::Unknown
}

/// OpenSSH's `SHA256:…` fingerprint of `key`.
pub fn fingerprint(_key: &[u8]) -> String {
    String::new()
}

/// The `known_hosts` line OpenSSH writes for `key` of `host` and `port`.
pub fn line_for(_host: &str, _port: u16, _key: &[u8]) -> Option<String> {
    None
}

/// The key blob of an OpenSSH public key line (`ssh-ed25519 AAAA… comment`).
pub fn key_from_public_line(_line: &str) -> Option<Vec<u8>> {
    None
}

/// The files OpenSSH reads: the user's `known_hosts` and `known_hosts2` in `home`'s `.ssh`, then
/// the system's.
pub fn default_files(_home: Option<&Path>) -> Vec<PathBuf> {
    Vec::new()
}
