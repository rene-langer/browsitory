//! Adding, editing and removing a commit's git note (#1352), as `git notes add -f` and
//! `git notes remove` write them: a commit on the notes ref with git's message, author and
//! committer, and a reflog entry `notes: <message>`. The ref is `core.notesRef`
//! (`refs/notes/commits` when unset), the one the commit details show first; the
//! `notes.displayRef` refs are only read.

use git2::{ErrorCode, FileMode, ObjectType, Oid, Repository};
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
    let notes_ref = editable_notes_ref(repo);
    let message = match repo.find_note(Some(&notes_ref), Oid::from_str(commit_id)?) {
        Ok(note) => {
            let text = crate::message_text::text(note.message_bytes());
            Some(text.strip_suffix('\n').unwrap_or(&text).to_string())
        }
        Err(error) if error.code() == ErrorCode::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    Ok(EditableNote { notes_ref, message })
}

/// Writes `message` as the note on `commit_id`, as `git notes add -f -m <message>` does:
/// cleaned up like git (trailing whitespace and surrounding blank lines go, a run of blank lines
/// becomes one), replacing a note there. A message that cleans up to nothing removes the note
/// (commit message "Notes removed by 'git notes add'"), and changes nothing without one.
pub fn set_note(repo: &Repository, commit_id: &str, message: &str) -> Result<(), NotesError> {
    let cleaned = crate::commit::stripspace(message, None);
    if cleaned.is_empty() {
        return change(
            repo,
            commit_id,
            None,
            "Notes removed by 'git notes add'",
            false,
        );
    }
    change(
        repo,
        commit_id,
        Some(cleaned.as_bytes()),
        "Notes added by 'git notes add'",
        false,
    )
}

/// Removes the note on `commit_id`, as `git notes remove` does; [`NotesError::NoNote`] without
/// one.
pub fn remove_note(repo: &Repository, commit_id: &str) -> Result<(), NotesError> {
    change(
        repo,
        commit_id,
        None,
        "Notes removed by 'git notes remove'",
        true,
    )
}

/// Puts `content` as the note on `commit_id` (removes the note when `None`) in a new commit on
/// the notes ref with git's `subject`. Without a note to remove nothing is written: an error
/// when `required`, as `git notes remove` fails, else nothing, as `git notes add` with an empty
/// message does.
fn change(
    repo: &Repository,
    commit_id: &str,
    content: Option<&[u8]>,
    subject: &str,
    required: bool,
) -> Result<(), NotesError> {
    let notes_ref = editable_notes_ref(repo);
    if !notes_ref.starts_with("refs/notes/") {
        return Err(NotesError::OutsideNotes(notes_ref));
    }
    let target = repo.find_object(Oid::from_str(commit_id)?, None)?.id();
    let current = match repo.find_reference(&notes_ref) {
        Ok(reference) => Some(reference.peel_to_commit()?),
        Err(error) if error.code() == ErrorCode::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let tree = match &current {
        Some(commit) => commit.tree()?,
        None => repo.find_tree(repo.treebuilder(None)?.write()?)?,
    };
    let hex = target.to_string();
    let (existing, new_path) = locate(repo, &tree, &hex)?;
    let mut update = git2::build::TreeUpdateBuilder::new();
    match (content, existing) {
        (Some(bytes), existing) => {
            let blob = repo.blob(bytes)?;
            update.upsert(existing.unwrap_or(new_path), blob, FileMode::Blob);
        }
        (None, Some(path)) => {
            update.remove(path);
        }
        (None, None) if required => return Err(NotesError::NoNote(hex[..7].to_string())),
        (None, None) => return Ok(()),
    }
    let new_tree = repo.find_tree(update.create_updated(repo, &tree)?)?;

    match crate::identity::check(repo) {
        Ok(()) => {}
        Err(error) if error.code() == ErrorCode::NotFound => {
            return Err(NotesError::MissingIdentity)
        }
        Err(error) => return Err(error.into()),
    }
    let author = crate::identity::author(repo)?;
    let committer = crate::identity::committer(repo)?;
    let parents: Vec<&git2::Commit<'_>> = current.iter().collect();
    let commit = repo.commit(
        None,
        &author,
        &committer,
        &format!("{subject}\n"),
        &new_tree,
        &parents,
    )?;
    let log = format!("notes: {subject}");
    let moved = match &current {
        Some(old) => repo.reference_matching(&notes_ref, commit, true, old.id(), &log),
        None => repo.reference(&notes_ref, commit, false, &log),
    };
    match moved {
        Ok(_) => Ok(()),
        Err(error) if matches!(error.code(), ErrorCode::Modified | ErrorCode::Exists) => {
            Err(NotesError::NotesChanged)
        }
        Err(error) => Err(error.into()),
    }
}

/// Where the note on the object `hex` is in a notes `tree`, and where a new one goes: git reads a
/// note at any fanout (`ab/cdef…`, `ab/cd/ef…`), so each level is searched for the rest of the
/// id, then the folder named by its next two digits. A new note goes into the deepest such
/// folder that exists, as libgit2's `git_note_create` puts it.
fn locate(
    repo: &Repository,
    tree: &git2::Tree<'_>,
    hex: &str,
) -> Result<(Option<String>, String), git2::Error> {
    let mut prefix = String::new();
    let mut level = tree.clone();
    let mut rest = hex;
    loop {
        let path = format!("{prefix}{rest}");
        if level
            .get_name(rest)
            .is_some_and(|entry| entry.kind() == Some(ObjectType::Blob))
        {
            return Ok((Some(path.clone()), path));
        }
        let folder = match level.get_name(&rest[..2]) {
            Some(entry) if rest.len() > 2 && entry.kind() == Some(ObjectType::Tree) => {
                entry.to_object(repo)?.peel_to_tree()?
            }
            _ => return Ok((None, path)),
        };
        prefix.push_str(&rest[..2]);
        prefix.push('/');
        rest = &rest[2..];
        level = folder;
    }
}
