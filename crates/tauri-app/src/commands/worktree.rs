use repo_service::wire::ErrorDto;
use std::path::PathBuf;

use tauri::{AppHandle, State};

use super::{hook_event_channel, repo_worker, AppState};
use repo_service::wire::WorktreeInfoDto;

#[tauri::command]
pub async fn list_worktrees(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<Vec<WorktreeInfoDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.list_worktrees())
        .await?
        .into_iter()
        .map(WorktreeInfoDto::from)
        .collect())
}

/// The new worktree's `post-checkout` is reported as `hook-progress` events with
/// `source: "Checkout"` (#1360).
#[tauri::command]
pub async fn create_worktree(
    repo_path: String,
    name: String,
    path: String,
    branch: String,
    start_point: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    repo_worker(&state, &repo_path)?
        .call(move |w| {
            w.create_worktree_reporting(name, PathBuf::from(path), branch, start_point, events)
        })
        .await
}

#[tauri::command]
pub async fn remove_worktree(
    repo_path: String,
    name: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.remove_worktree(name))
        .await
}

#[tauri::command]
pub async fn prune_worktrees(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.prune_worktrees())
        .await
}
