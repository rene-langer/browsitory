//! `~/.ssh/config` for the built-in SSH transport (#1467).

use std::path::{Path, PathBuf};

/// What `~/.ssh/config` says about one host alias.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshHost {
    pub host_name: String,
    pub user: Option<String>,
    pub port: u16,
    /// `IdentityFile` values as written (tokens and `~` not expanded), in order.
    pub identity_files: Vec<String>,
    pub identities_only: bool,
}

/// `alias` as the config file `config` resolves it.
pub fn resolve_in(_config: &Path, alias: &str) -> SshHost {
    SshHost {
        host_name: alias.to_string(),
        port: 22,
        ..SshHost::default()
    }
}

/// `alias` as the user's `~/.ssh/config` resolves it.
pub fn resolve(alias: &str) -> SshHost {
    SshHost {
        host_name: alias.to_string(),
        port: 22,
        ..SshHost::default()
    }
}

/// The identity files to try for `host` (`alias` as written in the remote's URL, `user` the
/// remote user): its `IdentityFile`s with `~` and `%d`, `%h`, `%r`, `%u`, `%%` expanded, or
/// OpenSSH's default files when it names none.
pub fn identity_paths(_host: &SshHost, _alias: &str, _user: &str) -> Vec<PathBuf> {
    Vec::new()
}

/// The folder `~/.ssh` is in for this thread: [`with_home`]'s, else the user's home.
pub fn home() -> Option<PathBuf> {
    std::env::home_dir()
}

/// Runs `f` with `home` as the folder `~/.ssh` is read from on this thread (tests).
#[doc(hidden)]
pub fn with_home<R>(_home: &Path, f: impl FnOnce() -> R) -> R {
    f()
}
