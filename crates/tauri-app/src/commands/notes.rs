use repo_service::wire::{EditableNoteDto, ErrorDto};
use tauri::State;

use super::{repo_worker, AppState};

/// The note on `commit_id` in the notes ref Set note writes (#1352).
#[tauri::command]
pub async fn get_note(
    repo_path: String,
    commit_id: String,
    state: State<'_, AppState>,
) -> Result<EditableNoteDto, ErrorDto> {
    Ok(EditableNoteDto::from(
        repo_worker(&state, &repo_path)?
            .read(move |w| w.get_note(commit_id))
            .await?,
    ))
}

/// Writes `message` as the note on `commit_id` (empty removes it), or removes the note when
/// `None` (#1352).
#[tauri::command]
pub async fn set_note(
    repo_path: String,
    commit_id: String,
    message: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.set_note(commit_id, message))
        .await
}
