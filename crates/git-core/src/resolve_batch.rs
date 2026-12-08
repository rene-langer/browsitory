//! Resolving several conflicted files in one call (#1395). Every path is checked before any file
//! is written, so the refusals that can be foreseen change nothing.

use git2::Repository;

use crate::merge::{ConflictSide, MarkResolvedOutcome, MergeError};

/// What [`resolve_whole_files`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchResolution {
    /// The paths left conflicted because only git can resolve them (symbolic link or submodule
    /// conflicts).
    pub left_out: Vec<String>,
}

/// [`crate::merge::resolve_whole_file`] for every one of `paths`: like
/// `git checkout --ours|--theirs -- <paths>` then `git add` (`git rm` where that side deleted
/// the file). A symbolic link or submodule conflict is left as it is and named in the result.
/// First refused, with nothing written: a path without a conflict, a file that is read-only or
/// uses an external filter driver. Not recorded for undo, like the per-file call.
pub fn resolve_whole_files(
    repo: &Repository,
    paths: &[String],
    side: ConflictSide,
) -> Result<BatchResolution, MergeError> {
    let workdir = repo.workdir().ok_or(MergeError::NoWorkdir)?;
    let mut left_out = Vec::new();
    let mut resolve = Vec::new();
    for path in paths {
        if !crate::launch::is_safe_relative(path) {
            return Err(MergeError::NoConflict(path.clone()));
        }
        let conflict = crate::merge::find_conflict(repo, path)?;
        let unsupported = [&conflict.ancestor, &conflict.our, &conflict.their]
            .into_iter()
            .flatten()
            .any(|entry| matches!(entry.mode, 0o120000 | 0o160000));
        if unsupported {
            left_out.push(path.clone());
            continue;
        }
        let chosen = match side {
            ConflictSide::Ours => conflict.our.is_some(),
            ConflictSide::Theirs => conflict.their.is_some(),
        };
        if chosen && crate::worktree_guard::is_read_only_beneath(workdir, path) {
            return Err(MergeError::ReadOnlyFile(path.clone()));
        }
        resolve.push(path);
    }
    crate::external_filter::refuse_paths::<MergeError, _>(
        repo,
        resolve.iter().map(|p| p.as_str()),
    )?;
    for path in resolve {
        crate::merge::resolve_whole_file(repo, path, side)?;
    }
    Ok(BatchResolution { left_out })
}

/// [`crate::merge::mark_resolved`] for every one of `paths`, like `git add <paths>`; returns
/// those left conflicted because they still hold conflict markers (none with `force`). A path
/// without a conflict is refused first, with nothing staged.
pub fn mark_resolved_paths(
    repo: &Repository,
    paths: &[String],
    force: bool,
) -> Result<Vec<String>, MergeError> {
    for path in paths {
        if !crate::launch::is_safe_relative(path) {
            return Err(MergeError::NoConflict(path.clone()));
        }
        crate::merge::find_conflict(repo, path)?;
    }
    let mut remaining = Vec::new();
    for path in paths {
        if crate::merge::mark_resolved(repo, path, force)? == MarkResolvedOutcome::MarkersRemain {
            remaining.push(path.clone());
        }
    }
    Ok(remaining)
}
