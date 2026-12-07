//! Adding, editing and removing a commit's git note (#1352), as `git notes add -f` and
//! `git notes remove` write them: a commit on the notes ref with git's message, author and
//! committer, and a reflog entry `notes: <message>`. The ref is `core.notesRef`
//! (`refs/notes/commits` when unset), the one the commit details show first; the
//! `notes.displayRef` refs are only read.

use git2::{Oid, Repository};
use thiserror::Error;

/// The note of a commit in the notes ref Browsitory writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditableNote {
    /// `core.notesRef`, else `refs/notes/commits`.
    pub notes_ref: String,
    /// The note's text without its final newline; `None` without a note.
    pub message: Option<String>,
}

#[derive(Debug, Error)]
pub enum NotesError {
    /// `core.notesRef` names a ref outside `refs/notes/`, which git refuses to write.
    #[error("Refusing to change notes in {0} (outside of refs/notes/). Check core.notesRef in your git config.")]
    OutsideNotes(String),
    /// Remove note on a commit without one, as `git notes remove` refuses it.
    #[error("Commit {0} has no note.")]
    NoNote(String),
    /// No name or email for the notes commit (`crate::identity`); nothing was written.
    #[error("Set your name and email for git before changing a note.")]
    MissingIdentity,
    /// The notes ref moved while the note was written (another program changed it).
    #[error("The notes changed while the note was saved. Nothing was written; try again.")]
    NotesChanged,
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
}

/// The notes ref Add/Edit/Remove note write: `core.notesRef`, else `refs/notes/commits`.
pub fn editable_notes_ref(repo: &Repository) -> String {
    repo.note_default_ref()
        .unwrap_or_else(|_| "refs/notes/commits".to_string())
}

/// The note on `commit_id` in [`editable_notes_ref`].
pub fn read_note(repo: &Repository, commit_id: &str) -> Result<EditableNote, NotesError> {
    let _ = (repo, commit_id);
    todo!()
}

/// Writes `message` as the note on `commit_id`, as `git notes add -f -m <message>` does:
/// cleaned up like git (trailing whitespace and surrounding blank lines go, a run of blank lines
/// becomes one), replacing a note there. A message that cleans up to nothing removes the note
/// (commit message "Notes removed by 'git notes add'"), and changes nothing without one.
pub fn set_note(repo: &Repository, commit_id: &str, message: &str) -> Result<(), NotesError> {
    let _ = (repo, commit_id, message, Oid::zero());
    todo!()
}

/// Removes the note on `commit_id`, as `git notes remove` does; [`NotesError::NoNote`] without
/// one.
pub fn remove_note(repo: &Repository, commit_id: &str) -> Result<(), NotesError> {
    let _ = (repo, commit_id);
    todo!()
}
