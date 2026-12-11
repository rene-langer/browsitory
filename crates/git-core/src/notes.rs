//! Adding, editing and removing a commit's git note (#1352), as `git notes add -f` and
//! `git notes remove` write them: a commit on the notes ref with git's message, author and
//! committer, and a reflog entry `notes: <message>`. The ref is `core.notesRef`
//! (`refs/notes/commits` when unset), the one the commit details show first; the
//! `notes.displayRef` refs are only read. A rewrite copies notes as git's does
//! (`notes.rewriteRef`, #1439, [`copy_for_rewrite`]).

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

/// How a copied note joins a note the new commit already has (`notes.rewriteMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Combine {
    /// Both, the old one first, a blank line between them (git's default).
    Concatenate,
    /// The copied note replaces it.
    Overwrite,
    /// The note there stays.
    Ignore,
    /// Every line of both, sorted, each once, without empty lines.
    CatSortUniq,
}

impl Combine {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "concatenate" => Some(Self::Concatenate),
            "overwrite" => Some(Self::Overwrite),
            "ignore" => Some(Self::Ignore),
            "cat_sort_uniq" => Some(Self::CatSortUniq),
            _ => None,
        }
    }
}

/// Which notes refs a rewrite by `command` (`amend` or `rebase`) copies notes in, and how, as
/// git's `init_copy_notes_for_rewrite` reads them: `GIT_NOTES_REWRITE_REF` (`:`-separated) or
/// else every `notes.rewriteRef` (a glob names the refs that exist), only refs under
/// `refs/notes/`; `GIT_NOTES_REWRITE_MODE` or else `notes.rewriteMode`; nothing when
/// `notes.rewrite.<command>` is false or no ref is named.
fn rewrite_settings(repo: &Repository, command: &str) -> Option<(Vec<String>, Combine)> {
    let config = crate::remote_url_includes::config(repo)
        .ok()?
        .snapshot()
        .ok()?;
    let env_refs = std::env::var("GIT_NOTES_REWRITE_REF").ok();
    let env_mode = std::env::var("GIT_NOTES_REWRITE_MODE").ok();
    let mut combine = env_mode
        .as_deref()
        .and_then(Combine::parse)
        .unwrap_or(Combine::Concatenate);
    let mut enabled = true;
    let mut patterns: Vec<String> = env_refs
        .iter()
        .flat_map(|refs| refs.split(':'))
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    let switch = format!("notes.rewrite.{command}");
    let mut entries = config.entries(Some("notes\\.")).ok()?;
    while let Some(Ok(entry)) = entries.next() {
        let Ok(name) = entry.name() else {
            continue;
        };
        let value = entry.value().ok();
        if name == switch {
            enabled = match value {
                Some(value) => git2::Config::parse_bool(value).unwrap_or(enabled),
                None => true,
            };
        } else if name == "notes.rewritemode" && env_mode.is_none() {
            if let Some(mode) = value.and_then(Combine::parse) {
                combine = mode;
            }
        } else if name == "notes.rewriteref" && env_refs.is_none() {
            if let Some(value) = value.filter(|value| value.starts_with("refs/notes/")) {
                patterns.push(value.to_string());
            }
        }
    }
    if !enabled {
        return None;
    }
    let mut refs = std::collections::BTreeSet::new();
    for pattern in patterns {
        if !pattern.starts_with("refs/notes/") {
            continue;
        }
        if !pattern.bytes().any(crate::wildmatch::is_glob_special) {
            refs.insert(pattern);
            continue;
        }
        let flags = crate::wildmatch::Flags {
            pathname: false,
            casefold: false,
        };
        for name in repo.references().ok()?.names().flatten() {
            if crate::wildmatch::wildmatch(pattern.as_bytes(), name.as_bytes(), flags) {
                refs.insert(name.to_string());
            }
        }
    }
    (!refs.is_empty()).then(|| (refs.into_iter().collect(), combine))
}

/// Copies the notes of each rewritten commit (`old`, `new`) to its new commit, as git copies
/// them when `command` (`amend` or `rebase`) rewrites commits (#1439): in the refs and with the
/// mode [`rewrite_settings`] reads, one notes commit per ref with git's message (`Notes added
/// by 'git commit --amend'`, or `'git notes copy'` for a rebase). As in git, a failed copy
/// doesn't undo the rewrite; it is left out.
pub(crate) fn copy_for_rewrite(repo: &Repository, command: &str, rewritten: &[(Oid, Oid)]) {
    let Some((refs, combine)) = rewrite_settings(repo, command) else {
        return;
    };
    let subject = match command {
        "amend" => "Notes added by 'git commit --amend'",
        _ => "Notes added by 'git notes copy'",
    };
    for notes_ref in refs {
        let _ = copy_notes(repo, &notes_ref, rewritten, combine, subject);
    }
}

/// [`copy_for_rewrite`] in one notes ref: git's `copy_note` for each pair in order, then one
/// commit when any note was copied or combined (also when that changed nothing, as git's).
fn copy_notes(
    repo: &Repository,
    notes_ref: &str,
    rewritten: &[(Oid, Oid)],
    combine: Combine,
    subject: &str,
) -> Result<(), NotesError> {
    let current = match repo.find_reference(notes_ref) {
        Ok(reference) => Some(reference.peel_to_commit()?),
        Err(error) if error.code() == ErrorCode::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let tree = match &current {
        Some(commit) => commit.tree()?,
        None => repo.find_tree(repo.treebuilder(None)?.write()?)?,
    };
    // The notes as the copies so far left them: the note blob, `None` once removed.
    let mut changed: Vec<(Oid, Option<Oid>)> = Vec::new();
    let note_of =
        |changed: &[(Oid, Option<Oid>)], object: Oid| -> Result<Option<Oid>, NotesError> {
            if let Some((_, note)) = changed.iter().rev().find(|(id, _)| *id == object) {
                return Ok(*note);
            }
            let (path, _) = locate(repo, &tree, &object.to_string())?;
            match path {
                Some(path) => Ok(Some(tree.get_path(std::path::Path::new(&path))?.id())),
                None => Ok(None),
            }
        };
    let mut dirty = false;
    for (old, new) in rewritten {
        let copied = note_of(&changed, *old)?;
        let existing = note_of(&changed, *new)?;
        let note = match (copied, existing) {
            (None, None) => continue,
            (Some(copied), None) => Some(copied),
            // git skips combining a note with itself.
            (Some(copied), Some(existing)) if copied == existing => Some(existing),
            (copied, Some(existing)) => combined(repo, combine, existing, copied)?,
        };
        dirty = true;
        changed.push((*new, note));
    }
    if !dirty {
        return Ok(());
    }
    let mut update = git2::build::TreeUpdateBuilder::new();
    let mut written = std::collections::BTreeSet::new();
    for (object, note) in changed.iter().rev() {
        if !written.insert(*object) {
            continue;
        }
        let (existing, new_path) = locate(repo, &tree, &object.to_string())?;
        match note {
            Some(blob) => {
                update.upsert(existing.unwrap_or(new_path), *blob, FileMode::Blob);
            }
            None => {
                if let Some(path) = existing {
                    update.remove(path);
                }
            }
        }
    }
    let new_tree = repo.find_tree(update.create_updated(repo, &tree)?)?;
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
    match &current {
        Some(old) => repo.reference_matching(notes_ref, commit, true, old.id(), &log)?,
        None => repo.reference(notes_ref, commit, false, &log)?,
    };
    Ok(())
}

/// git's `combine_notes_*`: the note `existing` joined with the `copied` one (`None`: the old
/// commit had none), `None` when no note is left.
fn combined(
    repo: &Repository,
    combine: Combine,
    existing: Oid,
    copied: Option<Oid>,
) -> Result<Option<Oid>, git2::Error> {
    let content =
        |id: Oid| -> Result<Vec<u8>, git2::Error> { Ok(repo.find_blob(id)?.content().to_vec()) };
    match combine {
        Combine::Overwrite => Ok(copied),
        Combine::Ignore => Ok(Some(existing)),
        Combine::Concatenate => {
            let Some(copied) = copied else {
                return Ok(Some(existing));
            };
            let new = content(copied)?;
            let mut cur = content(existing)?;
            if new.is_empty() {
                return Ok(Some(existing));
            }
            if cur.is_empty() {
                return Ok(Some(copied));
            }
            if cur.last() == Some(&b'\n') {
                cur.pop();
            }
            cur.extend_from_slice(b"\n\n");
            cur.extend_from_slice(&new);
            Ok(Some(repo.blob(&cur)?))
        }
        Combine::CatSortUniq => {
            let mut lines: Vec<Vec<u8>> = Vec::new();
            for id in std::iter::once(existing).chain(copied) {
                lines.extend(
                    content(id)?
                        .split(|byte| *byte == b'\n')
                        .map(<[u8]>::to_vec),
                );
            }
            lines.retain(|line| !line.is_empty());
            lines.sort();
            lines.dedup();
            let joined: Vec<u8> = lines
                .into_iter()
                .flat_map(|mut line| {
                    line.push(b'\n');
                    line
                })
                .collect();
            Ok(Some(repo.blob(&joined)?))
        }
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
