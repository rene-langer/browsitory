//! git's autostash (#1332): with `rebase.autoStash` (a rebase, and a pull that rebases) or
//! `merge.autoStash` (a merge, and a pull that merges or fast-forwards) on, the tracked local
//! changes are stashed before the operation and put back once it is over, as git's
//! `create_autostash` and `apply_autostash` do.
//!
//! The stash is a stash commit outside the stash list (`git stash create`), its id kept in a
//! file while the operation is paused: `MERGE_AUTOSTASH` for a merge, git's own name, so
//! `git commit` or `git merge --abort` in a terminal puts it back too; `browsitory/
//! rebase-autostash` for Browsitory's rebase. Putting it back stores it in the stash list as
//! "autostash" and pops it, without its staged state (`git stash apply` without `--index`): a
//! conflict, or a refusal, leaves it in the list, as git does.

use std::path::{Path, PathBuf};

use git2::{Oid, Repository};

use crate::stash::{StashApplyOutcome, StashError, StashOptions};

/// The autostash's message in the stash list.
const MESSAGE: &str = "autostash";

/// The setting that turns autostash on for an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Setting {
    Rebase,
    Merge,
}

/// Whether `setting` is on in `repo`'s git config.
pub(crate) fn enabled(repo: &Repository, setting: Setting) -> bool {
    let key = match setting {
        Setting::Rebase => "rebase.autoStash",
        Setting::Merge => "merge.autoStash",
    };
    crate::remote_url_includes::config(repo)
        .and_then(|config| config.get_bool(key))
        .unwrap_or(false)
}

/// Whether an operation `setting` governs stashes first: `setting` is on, nothing is paused (a
/// merge, pick, revert or rebase, also one started in a terminal), HEAD is on a branch, and
/// tracked files have local changes. The operation's own refusals then can't meet a stash.
pub(crate) fn wanted(repo: &Repository, setting: Setting) -> bool {
    enabled(repo, setting)
        && crate::repo::no_operation(repo)
        && crate::pick::check_no_terminal_sequence(repo).is_ok()
        && !repo.head_detached().unwrap_or(true)
        && crate::rebase::local_changes(repo).is_ok_and(|paths| !paths.is_empty())
}

/// Where a merge keeps its autostash while it is paused.
pub(crate) fn merge_file(repo: &Repository) -> PathBuf {
    repo.path().join("MERGE_AUTOSTASH")
}

/// Where Browsitory's rebase keeps its autostash while it is paused.
pub(crate) fn rebase_file(repo: &Repository) -> PathBuf {
    repo.path().join("browsitory").join("rebase-autostash")
}

/// A handle of its own on `repo`: stashing needs a mutable one.
fn reopen(repo: &Repository) -> Result<Repository, git2::Error> {
    match repo.workdir() {
        Some(workdir) => Repository::open(workdir).or_else(|_| Repository::open(repo.path())),
        None => Repository::open(repo.path()),
    }
}

/// `git stash create autostash` and `git reset --hard`: the tracked changes, staged or not, go
/// into a stash commit outside the stash list and the work tree is reset to HEAD; untracked
/// files stay. Writes the commit's id to `file`. `None` (nothing written) when there is nothing
/// to stash.
pub(crate) fn create(repo: &Repository, file: &Path) -> Result<Option<Oid>, StashError> {
    let mut own = reopen(repo)?;
    let options = StashOptions {
        message: Some(MESSAGE.to_string()),
        keep_index: false,
        include_untracked: false,
        paths: Vec::new(),
        leave_out: Vec::new(),
    };
    match crate::stash::save_stash(&mut own, &options) {
        Err(StashError::NothingToStash) => return Ok(None),
        other => other?,
    }
    let id = own.refname_to_id("refs/stash")?;
    own.stash_drop(0)?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    if let Err(error) = std::fs::write(file, format!("{id}\n")) {
        // Without the file nothing would put the changes back: back into the list with them.
        let _ = store(&own, id);
        return Err(error.into());
    }
    Ok(Some(id))
}

/// What putting an autostash back did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Applied {
    /// No autostash was waiting.
    Nothing,
    /// The changes are back and the stash is gone.
    Clean,
    /// The changes didn't fit (`files` conflict, or the apply refused): they stay in the stash
    /// list as "autostash".
    Kept,
}

/// Puts back the autostash `file` names, if any, and removes the file.
pub(crate) fn apply(repo: &Repository, file: &Path) -> Result<Applied, StashError> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Applied::Nothing),
        Err(error) => return Err(error.into()),
    };
    let id = Oid::from_str(text.trim())?;
    let mut own = reopen(repo)?;
    store(&own, id)?;
    std::fs::remove_file(file)?;
    Ok(
        match crate::stash::pop_stash(&mut own, 0, Some(&id.to_string()), false) {
            Ok(StashApplyOutcome::Applied) => Applied::Clean,
            Ok(StashApplyOutcome::Conflicted { .. }) | Err(_) => Applied::Kept,
        },
    )
}

/// Moves the autostash `file` names, if any, into the stash list without applying it (git's
/// `save_autostash`), and removes the file.
pub(crate) fn keep(repo: &Repository, file: &Path) -> Result<(), StashError> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    store(repo, Oid::from_str(text.trim())?)?;
    std::fs::remove_file(file)?;
    Ok(())
}

/// `git stash store -m autostash <id>`.
fn store(repo: &Repository, id: Oid) -> Result<(), git2::Error> {
    // Without an existing log libgit2 would not write a reflog for `refs/stash`, which is the
    // stash list.
    repo.reference_ensure_log("refs/stash")?;
    repo.reference("refs/stash", id, true, MESSAGE)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file that can't be read (here a folder) is an error, not "no autostash": the changes
    /// it names must not be forgotten.
    #[test]
    fn an_unreadable_autostash_file_is_an_error() {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let file = dir.path().join("folder");
        std::fs::create_dir(&file).unwrap();

        assert!(apply(&repo, &file).is_err());
        assert!(keep(&repo, &file).is_err());
        let missing = dir.path().join("missing");
        assert_eq!(apply(&repo, &missing).unwrap(), Applied::Nothing);
        keep(&repo, &missing).unwrap();
    }
}
