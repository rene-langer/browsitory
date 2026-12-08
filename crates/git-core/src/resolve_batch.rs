//! Resolving several conflicted files in one call (#1395).

use git2::Repository;

use crate::merge::{ConflictSide, MergeError};

/// What [`resolve_whole_files`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchResolution {
    /// The paths left conflicted because only git can resolve them (symbolic link or submodule
    /// conflicts).
    pub left_out: Vec<String>,
}

/// [`crate::merge::resolve_whole_file`] for every one of `paths`.
pub fn resolve_whole_files(
    repo: &Repository,
    paths: &[String],
    side: ConflictSide,
) -> Result<BatchResolution, MergeError> {
    let _ = (repo, paths, side);
    unimplemented!()
}

/// [`crate::merge::mark_resolved`] for every one of `paths`; returns those left conflicted
/// because they still hold conflict markers (none with `force`).
pub fn mark_resolved_paths(
    repo: &Repository,
    paths: &[String],
    force: bool,
) -> Result<Vec<String>, MergeError> {
    let _ = (repo, paths, force);
    unimplemented!()
}
