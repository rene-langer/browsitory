//! A remote's web page on its forge (#1347), for "Open on GitHub" and "Copy link to commit":
//! derived from the remote's fetch URL (after git's `url.<base>.insteadOf`, which libgit2 applies
//! when it loads a remote) without asking the network. Pure parsing.

/// A forge whose commit, file, line and branch URL patterns are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum WebProvider {
    GitHub,
    GitLab,
    Bitbucket,
    /// Gitea and Forgejo (Codeberg), which share their URL patterns.
    Gitea,
}

/// A repository's web page: `https://<host>/<path>` without `.git`, user name or password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRepository {
    pub provider: WebProvider,
    pub url: String,
}

/// The web page of the repository at `remote_url`, when its host is a known forge.
pub fn web_repository(remote_url: &str) -> Option<WebRepository> {
    let _ = remote_url;
    todo!()
}
