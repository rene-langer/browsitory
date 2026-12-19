//! Force push of the current branch as the confirmation showed it (#1493): the lease is what
//! the confirmation showed, not whatever a fetch since left in the remote-tracking branch, and
//! the remote's tip must have been on the local branch at some point (git's
//! `--force-if-includes`), so a commit someone else pushed is never overwritten unseen.
use std::collections::HashSet;

use git2::{Oid, Repository};

use crate::remote::{self, CredentialProvider, RemoteError, TransferReporter};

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

/// What force pushing the current branch to `remote_name` replaces: for each remote branch it
/// writes, the lease and the commits the remote loses, split into earlier versions of the local
/// branch's own commits and commits it never had.
pub fn force_push_preview(
    repo: &Repository,
    remote_name: &str,
) -> Result<ForcePushPreview, RemoteError> {
    let (local, destinations) = remote::force_push_destinations(repo, remote_name)?;
    let local_tip = branch_tip(repo, &local)?;
    let ever_local = ever_on_branch(repo, &local, local_tip)?;
    let mut targets = Vec::new();
    for destination in destinations {
        let (tracking, tip) = remote::tracking_tip(repo, remote_name, &destination)?;
        let (rewritten, foreign) = match tip {
            Some(tip) => lost_commits(repo, tip, local_tip, &ever_local)?,
            None => Default::default(),
        };
        targets.push(ForcePushTarget {
            tracking: tracking.as_deref().map(short_tracking),
            tip: tip.map(|tip| tip.to_string()),
            destination,
            rewritten,
            foreign,
        });
    }
    Ok(ForcePushPreview { targets })
}

/// Refuses a force push of the current branch to `remote_name` unless every remote branch it
/// writes still has the lease `shown` names (its remote-tracking branch didn't move since the
/// confirmation), and that tip was on the local branch at some point, as git's
/// `--force-if-includes` requires (#1493). Reads only local refs and reflogs.
pub fn check_shown(
    repo: &Repository,
    remote_name: &str,
    shown: &[ShownLease],
) -> Result<(), RemoteError> {
    checked_leases(repo, remote_name, shown).map(|_| ())
}

/// `remote::force_push_current_branch` with the leases the confirmation showed, after
/// [`check_shown`]: a remote that no longer has them refuses the push (`StaleLease`).
pub fn force_push_as_shown(
    repo: &Repository,
    remote_name: &str,
    no_verify: bool,
    shown: &[ShownLease],
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let (local, leases) = checked_leases(repo, remote_name, shown)?;
    remote::force_push_with_leases(
        repo,
        remote_name,
        no_verify,
        &local,
        leases,
        credentials,
        reporter,
        cancel,
    )
}

/// The current branch and each destination's lease, once [`check_shown`]'s checks pass.
fn checked_leases(
    repo: &Repository,
    remote_name: &str,
    shown: &[ShownLease],
) -> Result<(String, Vec<(String, Oid)>), RemoteError> {
    let (local, destinations) = remote::force_push_destinations(repo, remote_name)?;
    let local_tip = branch_tip(repo, &local)?;
    let mut leases = Vec::new();
    for destination in destinations {
        let (tracking, tip) = remote::tracking_tip(repo, remote_name, &destination)?;
        let label = match tracking.as_deref() {
            Some(tracking) => short_tracking(tracking),
            None => format!(
                "{remote_name}/{}",
                destination.trim_start_matches("refs/heads/")
            ),
        };
        let tip_text = tip.map(|tip| tip.to_string());
        let as_shown = shown
            .iter()
            .any(|lease| lease.destination == destination && lease.tip == tip_text);
        if !as_shown {
            return Err(RemoteError::LeaseMovedSinceShown { tracking: label });
        }
        if let Some(tip) = tip {
            if !integrated(repo, &local, tracking.as_deref(), tip, local_tip)? {
                let ever_local = ever_on_branch(repo, &local, local_tip)?;
                let (_, foreign) = lost_commits(repo, tip, local_tip, &ever_local)?;
                let mut authors: Vec<String> = Vec::new();
                for commit in &foreign.commits {
                    if !authors.contains(&commit.author) {
                        authors.push(commit.author.clone());
                    }
                }
                return Err(RemoteError::NotIntegrated {
                    tracking: label,
                    count: foreign.count,
                    authors: authors.join(", "),
                });
            }
        }
        leases.push((destination, tip.unwrap_or(Oid::ZERO_SHA1)));
    }
    Ok((local, leases))
}

/// `origin/main` for `refs/remotes/origin/main`.
fn short_tracking(tracking: &str) -> String {
    tracking
        .strip_prefix("refs/remotes/")
        .unwrap_or(tracking)
        .to_string()
}

fn branch_tip(repo: &Repository, local: &str) -> Result<Oid, RemoteError> {
    Ok(repo.refname_to_id(&format!("refs/heads/{local}"))?)
}

/// git's `--force-if-includes` check (`is_reachable_in_reflog` in git's remote.c): `tip` is
/// reachable from an entry of the local branch's reflog, read newest first down to the first
/// entry older than the remote-tracking branch's last update (all of it without that reflog).
/// A `tip` the local branch already contains is integrated whatever the reflog says.
fn integrated(
    repo: &Repository,
    local: &str,
    tracking: Option<&str>,
    tip: Oid,
    local_tip: Oid,
) -> Result<bool, RemoteError> {
    if tip == local_tip || repo.graph_descendant_of(local_tip, tip)? {
        return Ok(true);
    }
    let cutoff = tracking
        .and_then(|tracking| repo.reflog(tracking).ok())
        .and_then(|reflog| {
            reflog
                .get(0)
                .map(|entry| entry.committer().when().seconds())
        })
        .unwrap_or(0);
    let reflog = repo.reflog(&format!("refs/heads/{local}"))?;
    let mut collected = Vec::new();
    for entry in reflog.iter() {
        let id = entry.id_new();
        if id == tip {
            return Ok(true);
        }
        if !id.is_zero() {
            collected.push(id);
        }
        if entry.committer().when().seconds() < cutoff {
            break;
        }
    }
    for id in collected {
        if repo.find_commit(id).is_ok() && repo.graph_descendant_of(id, tip)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The most commits a preview or a refusal walks, each way.
const WALK_LIMIT: usize = 100_000;

/// Every commit reachable from an entry of the local branch's reflog but not from its tip: the
/// commits the branch had once and lost since (earlier versions of rewritten commits).
fn ever_on_branch(
    repo: &Repository,
    local: &str,
    local_tip: Oid,
) -> Result<HashSet<Oid>, RemoteError> {
    let mut walk = repo.revwalk()?;
    let mut pushed = false;
    if let Ok(reflog) = repo.reflog(&format!("refs/heads/{local}")) {
        for entry in reflog.iter() {
            let id = entry.id_new();
            if !id.is_zero() && repo.find_commit(id).is_ok() {
                walk.push(id)?;
                pushed = true;
            }
        }
    }
    if !pushed {
        return Ok(HashSet::new());
    }
    walk.hide(local_tip)?;
    let mut ever = HashSet::new();
    for id in walk.take(WALK_LIMIT) {
        ever.insert(id?);
    }
    Ok(ever)
}

/// The commits `tip` has that `local_tip` doesn't, newest first: those in `ever_local` (the
/// local branch had them) and the others.
fn lost_commits(
    repo: &Repository,
    tip: Oid,
    local_tip: Oid,
    ever_local: &HashSet<Oid>,
) -> Result<(LostCommits, LostCommits), RemoteError> {
    let mut walk = repo.revwalk()?;
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)?;
    walk.push(tip)?;
    walk.hide(local_tip)?;
    let mut rewritten = LostCommits::default();
    let mut foreign = LostCommits::default();
    for id in walk.take(WALK_LIMIT) {
        let id = id?;
        let lost = if ever_local.contains(&id) {
            &mut rewritten
        } else {
            &mut foreign
        };
        lost.count += 1;
        if lost.commits.len() < LISTED_COMMITS {
            let commit = repo.find_commit(id)?;
            lost.commits.push(LostCommit {
                id: id.to_string(),
                summary: String::from_utf8_lossy(commit.summary_bytes().unwrap_or_default())
                    .into_owned(),
                author: String::from_utf8_lossy(commit.author().name_bytes()).into_owned(),
            });
        }
    }
    Ok((rewritten, foreign))
}
