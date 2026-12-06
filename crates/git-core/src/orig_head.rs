//! `ORIG_HEAD`, the commit HEAD was on before a reset, merge, pull or rebase moved it, so that
//! `git reset --hard ORIG_HEAD` undoes the operation (#1355). Written where git writes it:
//! reset, merge (also up to date, refused as not fast-forward, or squashed), a pull that
//! merges or fast-forwards, and the start of a rebase. Not for cherry-pick or revert, as in git.
//! Undo snapshots leave it out (`change_stamp`).

use git2::Repository;

/// git's reflog message for it (written only with `core.logAllRefUpdates=always`).
const MESSAGE: &str = "updating ORIG_HEAD";

/// Points `ORIG_HEAD` at HEAD's commit. On an unborn branch it is deleted instead, as
/// `git reset` deletes it there; the other callers never run on one.
pub(crate) fn record(repo: &Repository) -> Result<(), git2::Error> {
    match repo.head().and_then(|head| head.peel_to_commit()) {
        Ok(commit) => {
            repo.reference("ORIG_HEAD", commit.id(), true, MESSAGE)?;
            Ok(())
        }
        Err(error) if error.code() == git2::ErrorCode::UnbornBranch => {
            match repo.find_reference("ORIG_HEAD") {
                Ok(mut reference) => reference.delete(),
                Err(error) if error.code() == git2::ErrorCode::NotFound => Ok(()),
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}
