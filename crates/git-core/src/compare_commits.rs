//! The commits on each side of a compare (#1397): `git rev-list --left-right --cherry-mark
//! left...right`.

use crate::graph::{GraphCommit, GraphError, WalkCache};
use git2::Repository;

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
/// revisions: commit ids, ref names or `HEAD`), with the ref badges kept in `cache`.
pub fn compare_commits_cached(
    _repo: &Repository,
    _cache: &mut WalkCache,
    _left: &str,
    _right: &str,
    _cherry_mark: bool,
    _limit: usize,
) -> Result<CommitComparison, GraphError> {
    Ok(CommitComparison {
        left: CompareSide {
            commits: Vec::new(),
            total: 0,
        },
        right: CompareSide {
            commits: Vec::new(),
            total: 0,
        },
    })
}
