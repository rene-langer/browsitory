use repo_service::wire::{EditableNoteDto, ErrorDto};
use serde::Deserialize;
use serde_json::Value;

use super::{worker_handle, GetCommitFilesParams, Repos};

/// The note on `commit_id` in the notes ref Set note writes (#1352).
pub(super) fn get_note(params: GetCommitFilesParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let note = worker_handle(repos, &params.repo_path)?.get_note(params.commit_id)?;
    serde_json::to_value(EditableNoteDto::from(note)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetNoteParams {
    repo_path: String,
    commit_id: String,
    /// `null` removes the note; an empty text removes it too.
    message: Option<String>,
}

/// Writes or removes the note on `commit_id` (#1352).
pub(super) fn set_note(params: SetNoteParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.set_note(params.commit_id, params.message)?;
    Ok(Value::Null)
}
