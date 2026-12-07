//! A commit's git note (#1352): read from, and written to, the notes ref `git notes` writes.
use crate::wire::ErrorDto;
use std::sync::mpsc::Sender;

use git_core::notes::EditableNote;

use super::{Command, ReadHandle, WorkerHandle};

pub(super) fn get(
    repo: &git2::Repository,
    commit_id: String,
    reply: Sender<Result<EditableNote, ErrorDto>>,
) {
    let result = git_core::notes::read_note(repo, &commit_id).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn set(
    repo: &git2::Repository,
    commit_id: String,
    message: Option<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = match message {
        Some(message) => git_core::notes::set_note(repo, &commit_id, &message),
        None => git_core::notes::remove_note(repo, &commit_id),
    };
    let _ = reply.send(result.map_err(ErrorDto::from_error));
}

impl WorkerHandle {
    /// Writes `message` as the note on `commit_id` (`git notes add -f`; an empty one removes
    /// it), or removes the note when `None` (`git notes remove`). One undo step.
    pub fn set_note(&self, commit_id: String, message: Option<String>) -> Result<(), ErrorDto> {
        self.request(|reply| Command::SetNote {
            commit_id,
            message,
            reply,
        })
    }
}

impl ReadHandle {
    /// The note on `commit_id` in the notes ref Set note writes.
    pub fn get_note(&self, commit_id: String) -> Result<EditableNote, ErrorDto> {
        self.read(|reply| Command::GetNote { commit_id, reply })
    }
}
