//! Index changes that keep the work tree's files: stop tracking (`git rm --cached`, #1394) and
//! the executable mark (`git update-index --chmod`, #1399).

use std::collections::HashMap;
use std::path::Path;

use crate::stage::{checked_relative, with_index_kept_on_error, StageError};

const MODE_FILE: u32 = 0o100644;
const MODE_EXEC: u32 = 0o100755;

/// Where "Also ignore it" writes its patterns (#1394).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoreFile {
    /// The work tree root's `.gitignore`, shared with everyone.
    Shared,
    /// `$GIT_COMMON_DIR/info/exclude`: this computer only.
    Local,
}

/// Removes `paths` (files, or folders with everything tracked below them) from the index and
/// keeps them on disk, like `git rm --cached -r`, then appends `ignore`'s patterns to its file
/// ([`crate::stage::ignore_paths`], [`crate::stage::exclude_paths`]). All or nothing: every path
/// and pattern is checked first, and the index is put back when writing the ignore file fails.
///
/// Refused as git refuses them: a path with no index entry, an entry whose staged content
/// differs from both the file and HEAD (it would be lost; an intent-to-add entry has none), an
/// entry outside the sparse checkout (no file stays on disk). A conflicted path is refused too:
/// the undo snapshot can't hold its stages.
pub fn stop_tracking(
    repo: &git2::Repository,
    paths: &[String],
    ignore: Option<(IgnoreFile, &[String])>,
) -> Result<(), StageError> {
    for path in paths {
        checked_relative(path)?;
    }
    if let Some((_, patterns)) = ignore {
        crate::stage::check_patterns(patterns)?;
    }
    with_index_kept_on_error(repo, || {
        let mut index = repo.index()?;
        index.read(false)?;
        let changes = staged_and_local_changes(repo)?;
        let mut removed: Vec<Vec<u8>> = Vec::new();
        for path in paths {
            let path = path.trim_end_matches('/');
            let below = format!("{path}/");
            let mut matched = false;
            for entry in index.iter() {
                let name = entry.path.as_slice();
                if name != path.as_bytes() && !name.starts_with(below.as_bytes()) {
                    continue;
                }
                matched = true;
                let shown = String::from_utf8_lossy(name).into_owned();
                if (entry.flags >> 12) & 0x3 != 0 {
                    return Err(StageError::StagedConflicted(shown));
                }
                if entry.flags_extended & crate::index_marks::SKIP_WORKTREE != 0 {
                    return Err(StageError::OutsideCheckout(shown));
                }
                let intent_to_add = entry.flags_extended & crate::index_marks::INTENT_TO_ADD != 0;
                if !intent_to_add && changes.get(name).copied().unwrap_or(false) {
                    return Err(StageError::StagedDiffers(shown));
                }
                removed.push(entry.path);
            }
            if !matched {
                return Err(StageError::NotTracked(path.to_string()));
            }
        }
        for name in &removed {
            index.remove_path(&crate::raw_path::to_path(name))?;
        }
        index.write()?;
        match ignore {
            Some((IgnoreFile::Shared, patterns)) => crate::stage::ignore_paths(repo, patterns),
            Some((IgnoreFile::Local, patterns)) => crate::stage::exclude_paths(repo, patterns),
            None => Ok(()),
        }
    })
}

/// By index path: whether the entry has both staged changes (it differs from HEAD) and local
/// ones (the file differs from it), which `git rm --cached` refuses to drop.
fn staged_and_local_changes(repo: &git2::Repository) -> Result<HashMap<Vec<u8>, bool>, StageError> {
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(false)
        .include_ignored(false)
        .renames_head_to_index(false)
        .renames_index_to_workdir(false);
    let staged = git2::Status::INDEX_NEW
        | git2::Status::INDEX_MODIFIED
        | git2::Status::INDEX_TYPECHANGE
        | git2::Status::INDEX_RENAMED;
    let local = git2::Status::WT_MODIFIED | git2::Status::WT_TYPECHANGE;
    let statuses = repo.statuses(Some(&mut options))?;
    Ok(statuses
        .iter()
        .map(|entry| {
            let flags = entry.status();
            (
                entry.path_bytes().to_vec(),
                flags.intersects(staged) && flags.intersects(local),
            )
        })
        .collect())
}

/// Sets the index entries of `paths` to 100755 (`executable`) or 100644, keeping their staged
/// content, like `git update-index --cacheinfo` with the entry's blob (`git update-index
/// --chmod` would also stage the file as it is on disk first). With `core.fileMode` on (Unix),
/// the work tree file's executable bits follow, so it doesn't show the mode change back as an
/// unstaged one. All or nothing for the index: every path is checked first.
///
/// Refused: a path with no index entry, a conflicted one, and a symbolic link or submodule
/// (git: "cannot chmod +x").
pub fn set_executable(
    repo: &git2::Repository,
    paths: &[String],
    executable: bool,
) -> Result<(), StageError> {
    for path in paths {
        checked_relative(path)?;
    }
    let mode = if executable { MODE_EXEC } else { MODE_FILE };
    let follow_worktree = cfg!(unix)
        && crate::undo::worktree_config(repo)
            .map_err(|e| StageError::Index(git2::Error::from_str(&e.to_string())))?
            .filemode();
    with_index_kept_on_error(repo, || {
        let mut index = repo.index()?;
        index.read(false)?;
        for path in paths {
            let at = Path::new(path);
            if (1..=3).any(|stage| index.get_path(at, stage).is_some()) {
                return Err(StageError::StagedConflicted(path.clone()));
            }
            let mut entry = index
                .get_path(at, 0)
                .ok_or_else(|| StageError::NotTracked(path.clone()))?;
            if entry.mode != MODE_FILE && entry.mode != MODE_EXEC {
                return Err(StageError::NotAFileStaged(path.clone()));
            }
            if entry.mode != mode {
                entry.mode = mode;
                index.add(&entry)?;
            }
        }
        index.write()?;
        if follow_worktree {
            let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
            for path in paths {
                set_worktree_bit(workdir, path, executable)?;
            }
        }
        Ok(())
    })
}

/// Gives the work tree file `path` execute bits where it has read bits (`executable`), or none,
/// as git checks a file out. A missing file, a link or a folder is left alone.
#[cfg(unix)]
fn set_worktree_bit(workdir: &Path, path: &str, executable: bool) -> Result<(), StageError> {
    use std::os::unix::fs::PermissionsExt;
    crate::stage::ensure_no_symlinked_parent(workdir, Path::new(path))?;
    let full = workdir.join(path);
    let meta = match std::fs::symlink_metadata(&full) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if !meta.file_type().is_file() {
        return Ok(());
    }
    let current = meta.permissions().mode();
    let next = if executable {
        current | ((current & 0o444) >> 2)
    } else {
        current & !0o111
    };
    if next != current {
        std::fs::set_permissions(&full, std::fs::Permissions::from_mode(next))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_worktree_bit(_workdir: &Path, _path: &str, _executable: bool) -> Result<(), StageError> {
    Ok(())
}
