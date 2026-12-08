//! The commits on each side of a compare (#1397): `git rev-list --left-right --cherry-mark
//! left...right`.

use crate::graph::{GraphCommit, GraphError, WalkCache};
use git2::{Oid, Repository, Sort};
use std::collections::{HashMap, HashSet};

/// The commits of `left...right`, each side newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitComparison {
    /// On `left`, not on `right` (git's `<` commits).
    pub left: CompareSide,
    /// On `right`, not on `left` (git's `>` commits).
    pub right: CompareSide,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareSide {
    /// The newest `limit` commits of the side.
    pub commits: Vec<ComparedCommit>,
    /// How many commits the side has in all.
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparedCommit {
    pub commit: GraphCommit,
    /// With the cherry mark: the newest commit of the other side with the same patch id (git's
    /// `=` commits), whose change this one already has.
    pub equivalent: Option<String>,
}

/// [`compare_commits_cached`] with a fresh cache.
pub fn compare_commits(
    repo: &Repository,
    left: &str,
    right: &str,
    cherry_mark: bool,
    limit: usize,
) -> Result<CommitComparison, GraphError> {
    compare_commits_cached(
        repo,
        &mut WalkCache::default(),
        left,
        right,
        cherry_mark,
        limit,
    )
}

/// The commits on `left` and not on `right` and the other way round (`left` and `right` are
/// revisions: commit ids, ref names or `HEAD`), with the ref badges kept in `cache`. With
/// `cherry_mark`, a commit whose patch id a commit of the other side shares names that commit,
/// as `--cherry-mark` marks it; merge commits and commits that change nothing have none.
pub fn compare_commits_cached(
    repo: &Repository,
    cache: &mut WalkCache,
    left: &str,
    right: &str,
    cherry_mark: bool,
    limit: usize,
) -> Result<CommitComparison, GraphError> {
    let left_id = repo.revparse_single(left)?.peel_to_commit()?.id();
    let right_id = repo.revparse_single(right)?.peel_to_commit()?.id();
    let decorations = cache.decorations(repo)?;
    let left_ids = only_on(repo, left_id, right_id)?;
    let right_ids = only_on(repo, right_id, left_id)?;
    let (left_twins, right_twins) = if cherry_mark {
        twins(repo, &left_ids, &right_ids)?
    } else {
        (HashMap::new(), HashMap::new())
    };
    let side = |ids: &[Oid], twins: &HashMap<Oid, Oid>| -> Result<CompareSide, GraphError> {
        let commits = ids
            .iter()
            .take(limit)
            .map(|id| {
                Ok(ComparedCommit {
                    commit: decorations.graph_commit(&repo.find_commit(*id)?),
                    equivalent: twins.get(id).map(Oid::to_string),
                })
            })
            .collect::<Result<_, git2::Error>>()?;
        Ok(CompareSide {
            commits,
            total: ids.len(),
        })
    };
    Ok(CommitComparison {
        left: side(&left_ids, &left_twins)?,
        right: side(&right_ids, &right_twins)?,
    })
}

/// The commits reachable from `tip` and not from `other`, newest first (as the graph sorts).
fn only_on(repo: &Repository, tip: Oid, other: Oid) -> Result<Vec<Oid>, git2::Error> {
    let mut walk = repo.revwalk()?;
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
    walk.push(tip)?;
    walk.hide(other)?;
    walk.collect()
}

/// Commits with the newest commit of the other side that shares their patch id.
type Twins = HashMap<Oid, Oid>;

/// Each commit of either side whose patch id a commit of the other side shares, with the newest
/// such commit. Every commit of the smaller side gets its patch id; a commit of the larger side
/// only when it touches exactly the paths of one of those (the tree comparison is cheap, the
/// patch id reads every blob), as git does.
fn twins(
    repo: &Repository,
    left: &[Oid],
    right: &[Oid],
) -> Result<(Twins, Twins), git2::Error> {
    let left_is_smaller = left.len() <= right.len();
    let (smaller, larger) = if left_is_smaller {
        (left, right)
    } else {
        (right, left)
    };
    let mut ids: HashMap<git2::Oid, Vec<Oid>> = HashMap::new();
    let mut path_sets = HashSet::new();
    for id in smaller {
        if let Some((paths, diff)) = crate::rebase::change_of(repo, &repo.find_commit(*id)?)? {
            ids.entry(diff.patchid(None)?).or_default().push(*id);
            path_sets.insert(paths);
        }
    }
    let mut smaller_twins = HashMap::new();
    let mut larger_twins = HashMap::new();
    if ids.is_empty() {
        return Ok((smaller_twins, larger_twins));
    }
    for id in larger {
        let Some((paths, diff)) = crate::rebase::change_of(repo, &repo.find_commit(*id)?)? else {
            continue;
        };
        if !path_sets.contains(&paths) {
            continue;
        }
        let Some(matching) = ids.get(&diff.patchid(None)?) else {
            continue;
        };
        larger_twins.insert(*id, matching[0]);
        for twin in matching {
            smaller_twins.entry(*twin).or_insert(*id);
        }
    }
    Ok(if left_is_smaller {
        (smaller_twins, larger_twins)
    } else {
        (larger_twins, smaller_twins)
    })
}
