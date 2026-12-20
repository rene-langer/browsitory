use repo_service::wire::ErrorDto;
use repo_service::wire::{UndoOutcomeDto, UndoStateDto};
use serde_json::Value;

use super::{worker_handle, RepoPathParams, Repos};

pub(super) fn get_undo_state(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let result = worker_handle(repos, &params.repo_path)?.get_undo_status()?;
    serde_json::to_value(UndoStateDto::from(result)).map_err(ErrorDto::from_error)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UndoParams {
    repo_path: String,
    /// The id of the step meant (#1490); absent undoes the newest.
    #[serde(default)]
    expected: Option<String>,
}

pub(super) fn undo_last(params: UndoParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let handle = worker_handle(repos, &params.repo_path)?;
    let result = match params.expected {
        Some(expected) => handle.undo_expected(expected)?,
        None => handle.undo()?,
    };
    serde_json::to_value(UndoOutcomeDto::from(result)).map_err(ErrorDto::from_error)
}

pub(super) fn redo_last(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let result = worker_handle(repos, &params.repo_path)?.redo()?;
    serde_json::to_value(UndoOutcomeDto::from(result)).map_err(ErrorDto::from_error)
}

/// #1123
pub(super) fn clear_undo_history(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.clear_undo_history()?;
    Ok(Value::Null)
}
