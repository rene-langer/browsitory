//! `submodule.recurse` (#1403), as git 2.56 follows it:
//!
//! - A switch, a checkout of a commit and a hard reset move each initialized, checked-out
//!   submodule whose recorded commit changed to the new one, detached, whatever
//!   `submodule.<name>.update` says, and its own submodules the same way (git's
//!   `--recurse-submodules` checkout). Before a switch or checkout writes anything, local changes
//!   in such a submodule that the move would overwrite refuse it, as git refuses.
//! - A pull then checks out every initialized submodule at its recorded commit, recursively
//!   (`git submodule update --recursive --checkout`), or after a rebase rebases it onto that
//!   commit (`--rebase`, #1411). A pull's merge does so once its merge commit is made, a pull's
//!   rebase once it is done; neither after a conflict. Local commits that record a submodule
//!   change refuse a pull's rebase, as git refuses it.
//! - A merge reads no `submodule.recurse`, as `git merge` doesn't.
//!
//! Unlike git's hard reset, which drops a submodule's local changes, the safe checkout keeps
//! them; that submodule is reported instead.

use std::path::Path;

use git2::{Oid, Repository, Status, StatusOptions, Tree};

use crate::submodule::{
    SubmoduleChanges, SubmoduleError, SubmoduleFailure, SubmoduleFailures, SubmodulesNotUpdated,
};
use crate::submodule_update_mode::UpdateMode;

/// `submodule.recurse`, off when unset or unreadable.
pub(crate) fn enabled(repo: &Repository) -> bool {
    crate::remote_url_includes::config(repo)
        .and_then(|config| config.get_bool("submodule.recurse"))
        .unwrap_or(false)
}

/// A submodule a checkout moves: its path in its superproject, and the commit it moves to.
struct Moved {
    path: String,
    to: Oid,
}

/// The submodules a checkout moves, worked out before it writes anything.
pub(crate) struct Recursion {
    moved: Vec<Moved>,
}

impl Recursion {
    /// For a checkout of `new` over HEAD's tree; `None` while `submodule.recurse` is off.
    pub(crate) fn plan(repo: &Repository, new: &Tree<'_>) -> Result<Option<Self>, git2::Error> {
        if !enabled(repo) {
            return Ok(None);
        }
        let old = repo.head().and_then(|head| head.peel_to_tree()).ok();
        Ok(Some(Recursion {
            moved: moved_submodules(repo, old.as_ref(), new)?,
        }))
    }

    /// Refuses when a submodule to move, or one of its own, has local changes in the way.
    pub(crate) fn refuse_local_changes(&self, repo: &Repository) -> Result<(), SubmoduleChanges> {
        refuse_in(repo, &self.moved, "")
    }

    /// After the checkout: moves the submodules, and theirs. One that fails is reported; the
    /// others are still moved.
    pub(crate) fn check_out(&self, repo: &Repository) -> Result<(), SubmodulesNotUpdated> {
        let mut failures = Vec::new();
        check_out_moved(repo, &self.moved, "", &mut failures);
        finish(failures)
    }
}

/// After a pull: every initialized submodule at its recorded commit, recursively, when
/// `submodule.recurse` is on: checked out, detached, after a merge (`git submodule update
/// --recursive --checkout`), or with `rebase` its HEAD (a branch, if on one) rebased onto it, as
/// after `git pull --rebase` (`--rebase`, #1411; Update's `rebase`: a fast-forward or nothing).
pub(crate) fn update_after_pull(
    repo: &Repository,
    rebase: bool,
) -> Result<(), SubmodulesNotUpdated> {
    if !enabled(repo) {
        return Ok(());
    }
    let mode = match rebase {
        true => UpdateMode::Rebase,
        false => UpdateMode::Checkout,
    };
    let mut failures = Vec::new();
    let paths = crate::submodule::initialized_paths(repo).map_err(SubmodulesNotUpdated)?;
    update_all(repo, paths, "", mode, &mut failures);
    finish(failures)
}

/// `git pull --rebase`'s refusal with `submodule.recurse` (#1411): a commit of HEAD's that
/// neither `upstream` nor `fork_point` has records a submodule commit (git's
/// `submodule_touches_in_range`: a gitlink a commit adds or changes; for a merge, one that
/// differs from every parent).
pub(crate) fn refuse_local_submodule_commits(
    repo: &Repository,
    upstream: Oid,
    fork_point: Option<Oid>,
) -> Result<(), crate::submodule::SubmoduleCommitsToRebase> {
    if !enabled(repo) {
        return Ok(());
    }
    // Unreadable history refuses nothing: the rebase then reports what it can't read.
    match local_commits_touch_submodules(repo, upstream, fork_point) {
        Ok(true) => Err(crate::submodule::SubmoduleCommitsToRebase),
        _ => Ok(()),
    }
}

fn local_commits_touch_submodules(
    repo: &Repository,
    upstream: Oid,
    fork_point: Option<Oid>,
) -> Result<bool, git2::Error> {
    let mut walk = repo.revwalk()?;
    walk.push_head()?;
    walk.hide(upstream)?;
    if let Some(fork_point) = fork_point {
        walk.hide(fork_point)?;
    }
    for id in walk {
        let commit = repo.find_commit(id?)?;
        let tree = commit.tree()?;
        let mut touched: Option<Vec<Vec<u8>>> = None;
        let parents: Vec<Option<Tree<'_>>> = match commit.parent_count() {
            0 => vec![None],
            _ => commit
                .parents()
                .map(|parent| parent.tree().map(Some))
                .collect::<Result<_, _>>()?,
        };
        for parent in &parents {
            let diff = repo.diff_tree_to_tree(parent.as_ref(), Some(&tree), None)?;
            let paths: Vec<Vec<u8>> = diff
                .deltas()
                .filter(|delta| delta.new_file().mode() == git2::FileMode::Commit)
                .filter_map(|delta| delta.new_file().path_bytes().map(<[u8]>::to_vec))
                .collect();
            touched = Some(match touched {
                None => paths,
                Some(before) => before
                    .into_iter()
                    .filter(|path| paths.contains(path))
                    .collect(),
            });
        }
        if touched.is_some_and(|paths| !paths.is_empty()) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn finish(failures: Vec<SubmoduleFailure>) -> Result<(), SubmodulesNotUpdated> {
    match failures.is_empty() {
        true => Ok(()),
        false => Err(SubmodulesNotUpdated(SubmoduleError::Failures(
            SubmoduleFailures { failures },
        ))),
    }
}

fn join(prefix: &str, path: &str) -> String {
    match prefix {
        "" => path.to_string(),
        prefix => format!("{prefix}/{path}"),
    }
}

/// The checked-out submodule at `path` of `repo`.
fn open(repo: &Repository, path: &str) -> Result<Repository, git2::Error> {
    let workdir = repo
        .workdir()
        .ok_or_else(|| git2::Error::from_str("the repository has no work tree"))?;
    Repository::open(workdir.join(path))
}

/// The gitlinks of `new` whose commit `old` doesn't record, of submodules initialized and
/// checked out. When the submodules can't be listed, every changed gitlink counts: moving it then
/// reports why.
fn moved_submodules(
    repo: &Repository,
    old: Option<&Tree<'_>>,
    new: &Tree<'_>,
) -> Result<Vec<Moved>, git2::Error> {
    let initialized = crate::submodule::initialized_paths(repo).ok();
    let diff = repo.diff_tree_to_tree(old, Some(new), None)?;
    let mut moved = Vec::new();
    for delta in diff.deltas() {
        let file = delta.new_file();
        if file.mode() != git2::FileMode::Commit {
            continue;
        }
        let Some(path) = file.path().and_then(Path::to_str) else {
            continue;
        };
        if initialized
            .as_ref()
            .is_some_and(|paths| !paths.iter().any(|listed| listed == path))
            || open(repo, path).is_err()
        {
            continue;
        }
        moved.push(Moved {
            path: path.to_string(),
            to: file.id(),
        });
    }
    Ok(moved)
}

fn refuse_in(repo: &Repository, moved: &[Moved], prefix: &str) -> Result<(), SubmoduleChanges> {
    for submodule in moved {
        let path = join(prefix, &submodule.path);
        let Ok(sub) = open(repo, &submodule.path) else {
            continue;
        };
        let head = sub.head().and_then(|head| head.peel_to_tree()).ok();
        // Not fetched yet: only staged changes can be told apart; the checkout fetches it.
        let target = sub
            .find_commit(submodule.to)
            .and_then(|commit| commit.tree());
        if in_the_way(&sub, head.as_ref(), target.as_ref().ok()) {
            return Err(SubmoduleChanges { path });
        }
        if let Ok(target) = &target {
            let nested = moved_submodules(&sub, head.as_ref(), target).unwrap_or_default();
            refuse_in(&sub, &nested, &path)?;
        }
    }
    Ok(())
}

const STAGED: Status = Status::INDEX_NEW
    .union(Status::INDEX_MODIFIED)
    .union(Status::INDEX_DELETED)
    .union(Status::INDEX_RENAMED)
    .union(Status::INDEX_TYPECHANGE);

const CHANGED: Status = Status::WT_NEW
    .union(Status::WT_MODIFIED)
    .union(Status::WT_DELETED)
    .union(Status::WT_RENAMED)
    .union(Status::WT_TYPECHANGE);

/// git's refusal of a submodule move: a staged change, or a changed or untracked file where
/// `head` and `target` differ (with no `target`, any changed file).
fn in_the_way(sub: &Repository, head: Option<&Tree<'_>>, target: Option<&Tree<'_>>) -> bool {
    let mut options = StatusOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .exclude_submodules(true);
    let Ok(statuses) = sub.statuses(Some(&mut options)) else {
        return false;
    };
    statuses.iter().any(|entry| {
        let status = entry.status();
        if status.intersects(STAGED) {
            return true;
        }
        if !status.intersects(CHANGED) {
            return false;
        }
        let Ok(path) = entry.path() else {
            return true;
        };
        match target {
            Some(target) => entry_at(head, path) != entry_at(Some(target), path),
            None => !status.contains(Status::WT_NEW),
        }
    })
}

fn entry_at(tree: Option<&Tree<'_>>, path: &str) -> Option<(Oid, i32)> {
    let entry = tree?.get_path(Path::new(path)).ok()?;
    Some((entry.id(), entry.filemode()))
}

fn check_out_moved(
    repo: &Repository,
    moved: &[Moved],
    prefix: &str,
    failures: &mut Vec<SubmoduleFailure>,
) {
    for submodule in moved {
        let path = join(prefix, &submodule.path);
        let before = open(repo, &submodule.path)
            .ok()
            .and_then(|sub| Some(sub.head().ok()?.peel_to_tree().ok()?.id()));
        let result = crate::submodule::check_out_recorded(repo, &submodule.path).and_then(|()| {
            let sub = open(repo, &submodule.path)?;
            let old = before.and_then(|id| sub.find_tree(id).ok());
            let new = sub.head()?.peel_to_tree()?;
            let nested = moved_submodules(&sub, old.as_ref(), &new)?;
            drop(old);
            drop(new);
            Ok((sub, nested))
        });
        match result {
            Ok((sub, nested)) => check_out_moved(&sub, &nested, &path, failures),
            Err(error) => failures.push(SubmoduleFailure { path, error }),
        }
    }
}

fn update_all(
    repo: &Repository,
    paths: Vec<String>,
    prefix: &str,
    mode: UpdateMode,
    failures: &mut Vec<SubmoduleFailure>,
) {
    for submodule in paths {
        let path = join(prefix, &submodule);
        let result = crate::submodule::update_recorded(repo, &submodule, mode).and_then(|()| {
            let sub = open(repo, &submodule)?;
            let nested = crate::submodule::initialized_paths(&sub)?;
            Ok((sub, nested))
        });
        match result {
            Ok((sub, nested)) => update_all(&sub, nested, &path, mode, failures),
            Err(error) => failures.push(SubmoduleFailure { path, error }),
        }
    }
}
