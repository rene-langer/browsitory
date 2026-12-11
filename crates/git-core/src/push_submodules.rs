//! `push.recurseSubmodules` (#1442), as git 2.56 follows it on Push and Push to…:
//!
//! - The setting is `no` (the default), `check`, `on-demand` or `only`; `submodule.recurse=true`
//!   means `on-demand` and `false` `no`. git reads both keys into one value as it meets them, so
//!   the later of the two in the config decides. A push into a submodule reads the submodule's
//!   own config, `only` there meaning `on-demand` (git's `only-is-on-demand`).
//! - The commits a push sends that no remote-tracking ref of its remote has are walked; each
//!   gitlink such a commit changes (against every parent, as git's combined diff: a root commit
//!   changes none) names a submodule commit to check. A submodule needs pushing when it is checked
//!   out, has those commits reachable from one of its refs, has remote-tracking refs, and none of
//!   them has all of those commits. Submodules are found by their path in the commit, which is
//!   where git finds them unless a submodule was moved since.
//! - `check` refuses the push when a submodule needs pushing. `on-demand` and `only` first check
//!   that each such submodule has a remote of the superproject remote's name and each branch the
//!   superproject pushes, then push those branches of each one to the same refs (git hands the
//!   submodules the refspecs it resolved, `refs/heads/main:refs/heads/main` for a Push of
//!   `main`, whatever the submodule's HEAD), with its own credentials and `pre-push`, never
//!   forced, and check again. A submodule that fails stops the superproject's push; `only`
//!   leaves it unpushed anyway.
//! - All of this happens where git does it: after the superproject's remote answered and its
//!   `pre-push` ran, before anything of it is sent.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use git2::{Oid, Repository};
use thiserror::Error;

use crate::remote::{CredentialProvider, RemoteError, TransferReporter};

/// `push.recurseSubmodules`, as git reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recurse {
    No,
    Check,
    OnDemand,
    Only,
}

/// A push of the local branch `local` to the ref `destination`: what a superproject push sends,
/// and hands each submodule's push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BranchPush {
    pub(crate) local: String,
    pub(crate) destination: String,
}

/// Which push a caller asks [`refusal`] about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmodulePush<'a> {
    /// Push and force push: the current branch, where Push sends it.
    CurrentBranch,
    /// Push to…: the branch `local` to the remote branch `remote`.
    Branch { local: &'a str, remote: &'a str },
}

/// A branch push's submodule step: the setting, read before connecting as git reads it, and
/// what the push sends.
#[derive(Debug, Clone)]
pub(crate) struct Recursion {
    pub(crate) mode: Recurse,
    pub(crate) branches: Vec<BranchPush>,
}

/// Why `push.recurseSubmodules` stopped a push. Nothing of the superproject was sent.
#[derive(Debug, Error)]
pub enum SubmodulePushError {
    /// git dies on a value it doesn't know.
    #[error("bad push.recurseSubmodules value '{0}': use check, on-demand, only or no")]
    BadSetting(String),
    #[error("bad boolean config value '{0}' for 'submodule.recurse'")]
    BadRecurse(String),
    /// `check`, or a submodule push that didn't bring the commits to a remote: git's own words.
    #[error(
        "The following submodule paths contain changes that can not be found on any remote: {}. \
         Push them first, or set push.recurseSubmodules to on-demand.",
        .paths.join(", ")
    )]
    Unpushed { paths: Vec<String> },
    /// The submodule has no remote of the superproject remote's name; no submodule was pushed.
    #[error("Submodule '{path}' has no remote '{remote}' to push to.")]
    NoRemote { path: String, remote: String },
    /// The submodule has no branch `branch` to push; no submodule was pushed.
    #[error("Submodule '{path}' has no branch '{branch}' to push.")]
    NoBranch { path: String, branch: String },
    /// Pushing the submodules at `paths` failed; the others were pushed.
    #[error("Unable to push submodule '{}': {source}", .paths.join("', '"))]
    Failed {
        paths: Vec<String>,
        #[source]
        source: Box<RemoteError>,
    },
}

/// The setting for a push of `repo`; a push into a submodule (`nested`) reads `only` as
/// `on-demand`.
pub(crate) fn mode(repo: &Repository, nested: bool) -> Result<Recurse, RemoteError> {
    let config = crate::remote_url_includes::config(repo)?;
    let mut entries = Vec::new();
    let mut iter = config.entries(None)?;
    while let Some(entry) = iter.next() {
        let entry = entry?;
        let name = String::from_utf8_lossy(entry.name_bytes()).to_ascii_lowercase();
        if name == "push.recursesubmodules" || name == "submodule.recurse" {
            let value = entry
                .has_value()
                .then(|| String::from_utf8_lossy(entry.value_bytes()).into_owned());
            entries.push((name, value));
        }
    }
    // git reads `push.recurseSubmodules` as its last value wherever the key appears.
    let last_push = entries
        .iter()
        .rev()
        .find(|(name, _)| name == "push.recursesubmodules")
        .and_then(|(_, value)| value.clone());
    let mut mode = Recurse::No;
    for (name, value) in &entries {
        mode = if name == "submodule.recurse" {
            match value.as_deref().map(git2::Config::parse_bool) {
                None | Some(Ok(true)) => Recurse::OnDemand,
                Some(Ok(false)) => Recurse::No,
                Some(Err(_)) => {
                    let value = value.clone().unwrap_or_default();
                    return Err(SubmodulePushError::BadRecurse(value).into());
                }
            }
        } else {
            parse_push(last_push.as_deref())?
        };
    }
    Ok(match mode {
        Recurse::Only if nested => Recurse::OnDemand,
        mode => mode,
    })
}

/// A `push.recurseSubmodules` value. A boolean is `no` when false and refused when true or
/// missing ("there's no simple on value when pushing"), as git has it.
fn parse_push(value: Option<&str>) -> Result<Recurse, SubmodulePushError> {
    match value {
        Some("on-demand") => Ok(Recurse::OnDemand),
        Some("check") => Ok(Recurse::Check),
        Some("only") => Ok(Recurse::Only),
        Some(value) if git2::Config::parse_bool(value).is_ok_and(|on| !on) => Ok(Recurse::No),
        value => Err(SubmodulePushError::BadSetting(
            value.unwrap_or_default().to_string(),
        )),
    }
}

/// What a push of `push` to `remote_name` would refuse because of the setting, worked out from
/// the remote-tracking refs, without connecting (#1442): a bad setting, `check` finding a
/// submodule commit on no remote, or `on-demand`/`only` finding a submodule it can't push to. The
/// push itself refuses the same after `pre-push`; this lets a caller refuse before starting it.
/// What can't be read is left to the push to report.
pub fn refusal(
    repo: &Repository,
    remote_name: &str,
    push: SubmodulePush<'_>,
) -> Option<SubmodulePushError> {
    let mode = match mode(repo, false) {
        Ok(mode) => mode,
        Err(RemoteError::Submodules(error)) => return Some(error),
        Err(_) => return None,
    };
    if mode == Recurse::No {
        return None;
    }
    let branches = match push {
        SubmodulePush::CurrentBranch => {
            crate::remote::current_branch_pushes(repo, remote_name).ok()?
        }
        SubmodulePush::Branch { local, remote } => vec![BranchPush {
            local: local.to_string(),
            destination: format!("refs/heads/{remote}"),
        }],
    };
    let mut tips = Vec::new();
    for branch in &branches {
        let reference = repo
            .find_reference(&format!("refs/heads/{}", branch.local))
            .ok()?;
        tips.push(reference.peel_to_commit().ok()?.id());
    }
    let paths = unpushed(repo, remote_name, &tips).ok()?;
    if paths.is_empty() {
        return None;
    }
    match mode {
        Recurse::Check => Some(SubmodulePushError::Unpushed { paths }),
        _ => check_targets(repo, &paths, remote_name, &branches).err(),
    }
}

/// The submodule step of a push to `remote_name` sending `tips`: `Ok(true)` when the superproject
/// is pushed next, `Ok(false)` for `only` (see the module docs). `credentials` and `reporter` are
/// the superproject push's; each submodule's push uses its own remote's auth profile.
pub(crate) fn push_first(
    repo: &Repository,
    remote_name: &str,
    tips: &[Oid],
    recursion: &Recursion,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, RemoteError> {
    if recursion.mode == Recurse::No {
        return Ok(true);
    }
    let paths = unpushed(repo, remote_name, tips)?;
    if recursion.mode == Recurse::Check {
        return match paths.is_empty() {
            true => Ok(true),
            false => Err(SubmodulePushError::Unpushed { paths }.into()),
        };
    }
    if !paths.is_empty() {
        check_targets(repo, &paths, remote_name, &recursion.branches)?;
        let mut failed = Vec::new();
        let mut first_error = None;
        for path in &paths {
            let pushed = push_one(
                repo,
                path,
                remote_name,
                &recursion.branches,
                credentials,
                reporter,
                cancel,
            );
            match pushed {
                Ok(()) => {}
                Err(RemoteError::Cancelled) => return Err(RemoteError::Cancelled),
                Err(error) => {
                    failed.push(path.clone());
                    first_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = first_error {
            return Err(SubmodulePushError::Failed {
                paths: failed,
                source: Box::new(error),
            }
            .into());
        }
        let still = unpushed(repo, remote_name, tips)?;
        if !still.is_empty() {
            return Err(SubmodulePushError::Unpushed { paths: still }.into());
        }
    }
    Ok(recursion.mode == Recurse::OnDemand)
}

/// git's `submodule--helper push-check`, for every submodule before any is pushed: each has a
/// remote named `remote_name` and every branch the push sends.
fn check_targets(
    repo: &Repository,
    paths: &[String],
    remote_name: &str,
    branches: &[BranchPush],
) -> Result<(), SubmodulePushError> {
    for path in paths {
        let Some(sub) = open(repo, path) else {
            continue;
        };
        if sub.find_remote(remote_name).is_err() {
            return Err(SubmodulePushError::NoRemote {
                path: path.clone(),
                remote: remote_name.to_string(),
            });
        }
        for branch in branches {
            let name = format!("refs/heads/{}", branch.local);
            if sub.find_reference(&name).is_err() {
                return Err(SubmodulePushError::NoBranch {
                    path: path.clone(),
                    branch: branch.local.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Pushes `branches` of the submodule at `path`, as git's `push_submodule` does.
fn push_one(
    repo: &Repository,
    path: &str,
    remote_name: &str,
    branches: &[BranchPush],
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let Some(sub) = open(repo, path) else {
        return Ok(());
    };
    let profile = crate::remote::remote_auth_profile(&sub, remote_name)?;
    let previous = credentials.swap_profile(profile);
    let pushed = crate::remote::push_into_submodule(
        &sub,
        remote_name,
        branches,
        credentials,
        reporter,
        cancel,
    );
    credentials.swap_profile(previous);
    pushed
}

/// git's `find_unpushed_submodules`: the paths of the submodules the commits `tips` bring that
/// `remote_name`'s remote-tracking refs don't have record commits of that no remote has.
pub(crate) fn unpushed(
    repo: &Repository,
    remote_name: &str,
    tips: &[Oid],
) -> Result<Vec<String>, git2::Error> {
    let mut walk = repo.revwalk()?;
    let mut any = false;
    for tip in tips {
        if let Ok(commit) = repo
            .find_object(*tip, None)
            .and_then(|object| object.peel_to_commit())
        {
            walk.push(commit.id())?;
            any = true;
        }
    }
    if !any {
        return Ok(Vec::new());
    }
    for reference in repo.references_glob(&format!("refs/remotes/{remote_name}/*"))? {
        if let Ok(commit) = reference?.peel_to_commit() {
            walk.hide(commit.id())?;
        }
    }
    let mut changed: BTreeMap<String, Vec<Oid>> = BTreeMap::new();
    for id in walk {
        let commit = repo.find_commit(id?)?;
        let tree = commit.tree()?;
        let mut common: Option<BTreeMap<String, Oid>> = None;
        for parent in commit.parents() {
            let against = gitlinks_changed(repo, &parent.tree()?, &tree)?;
            common = Some(match common {
                None => against,
                Some(so_far) => so_far
                    .into_iter()
                    .filter(|(path, _)| against.contains_key(path))
                    .collect(),
            });
        }
        for (path, id) in common.unwrap_or_default() {
            changed.entry(path).or_default().push(id);
        }
    }
    Ok(changed
        .into_iter()
        .filter(|(path, commits)| needs_pushing(repo, path, commits))
        .map(|(path, _)| path)
        .collect())
}

/// The gitlinks `new` records differently from `old`, by path.
fn gitlinks_changed(
    repo: &Repository,
    old: &git2::Tree<'_>,
    new: &git2::Tree<'_>,
) -> Result<BTreeMap<String, Oid>, git2::Error> {
    let diff = repo.diff_tree_to_tree(Some(old), Some(new), None)?;
    let mut changed = BTreeMap::new();
    for delta in diff.deltas() {
        let file = delta.new_file();
        if delta.status() == git2::Delta::Deleted || file.mode() != git2::FileMode::Commit {
            continue;
        }
        if let Some(path) = file.path().and_then(Path::to_str) {
            changed.insert(path.to_string(), file.id());
        }
    }
    Ok(changed)
}

/// git's `submodule_needs_pushing`: the submodule at `path` is checked out and has `commits`,
/// each reachable from one of its refs or HEAD, and has remote-tracking refs, none of which has
/// them all. Without the commits, or without remote-tracking refs, git trusts the user.
fn needs_pushing(repo: &Repository, path: &str, commits: &[Oid]) -> bool {
    let Some(sub) = open(repo, path) else {
        return false;
    };
    if commits.iter().any(|id| sub.find_commit(*id).is_err()) {
        return false;
    }
    let mut all = ref_tips(&sub, "refs/");
    all.extend(
        sub.head()
            .and_then(|head| head.peel_to_commit())
            .map(|commit| commit.id()),
    );
    if any_beyond(&sub, commits, &all) != Some(false) {
        return false;
    }
    let remote_tips = ref_tips(&sub, "refs/remotes/");
    !remote_tips.is_empty() && any_beyond(&sub, commits, &remote_tips) == Some(true)
}

/// The commits the refs under `prefix` point at.
fn ref_tips(repo: &Repository, prefix: &str) -> Vec<Oid> {
    let Ok(references) = repo.references() else {
        return Vec::new();
    };
    references
        .flatten()
        .filter(|reference| reference.name_bytes().starts_with(prefix.as_bytes()))
        .filter_map(|reference| reference.peel_to_commit().ok())
        .map(|commit| commit.id())
        .collect()
}

/// Whether some of `commits` isn't reachable from `hidden`; `None` when it can't be told.
fn any_beyond(repo: &Repository, commits: &[Oid], hidden: &[Oid]) -> Option<bool> {
    let mut walk = repo.revwalk().ok()?;
    for id in commits {
        walk.push(*id).ok()?;
    }
    for id in hidden {
        walk.hide(*id).ok()?;
    }
    match walk.next() {
        None => Some(false),
        Some(Ok(_)) => Some(true),
        Some(Err(_)) => None,
    }
}

/// The checked-out submodule at `path` of `repo`'s work tree. A path that could leave the work
/// tree, or name a git dir, is none.
fn open(repo: &Repository, path: &str) -> Option<Repository> {
    let safe = Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(name) if name != ".git"));
    if !safe {
        return None;
    }
    Repository::open(repo.workdir()?.join(path)).ok()
}
