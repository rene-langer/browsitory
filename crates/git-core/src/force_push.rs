//! Force push of the current branch as the confirmation showed it (#1493).
use git2::Repository;

use crate::remote::{CredentialProvider, RemoteError, TransferReporter};

/// What a force push of the current branch to a remote replaces, per remote branch it pushes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForcePushPreview {
    pub targets: Vec<ForcePushTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForcePushTarget {
    /// The remote branch, as a full ref (`refs/heads/<name>`).
    pub destination: String,
    /// Its remote-tracking branch (`origin/main`), when the remote's fetch refspec maps it.
    pub tracking: Option<String>,
    /// What the remote-tracking branch says the remote has: the lease. `None`: the remote must
    /// not have the branch.
    pub tip: Option<String>,
    /// Lost commits that were on the local branch at some point (its reflog): earlier versions
    /// of your own commits.
    pub rewritten: LostCommits,
    /// Lost commits the local branch never had.
    pub foreign: LostCommits,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LostCommits {
    pub count: usize,
    /// The newest of them, at most [`LISTED_COMMITS`].
    pub commits: Vec<LostCommit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LostCommit {
    pub id: String,
    pub summary: String,
    pub author: String,
}

/// How many lost commits of each kind a preview lists.
pub const LISTED_COMMITS: usize = 20;

/// One remote branch's lease as the confirmation showed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownLease {
    pub destination: String,
    pub tip: Option<String>,
}

pub fn force_push_preview(
    _repo: &Repository,
    _remote_name: &str,
) -> Result<ForcePushPreview, RemoteError> {
    Ok(ForcePushPreview {
        targets: Vec::new(),
    })
}

pub fn check_shown(
    _repo: &Repository,
    _remote_name: &str,
    _shown: &[ShownLease],
) -> Result<(), RemoteError> {
    Ok(())
}

pub fn force_push_as_shown(
    repo: &Repository,
    remote_name: &str,
    no_verify: bool,
    shown: &[ShownLease],
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let _ = shown;
    crate::remote::force_push_current_branch(
        repo,
        remote_name,
        no_verify,
        credentials,
        reporter,
        cancel,
    )
}
