//! Bisect (#1278). `post-checkout` is reported as `hook-progress` events with
//! `source: "Checkout"`, as for `checkout_commit`.

use super::{hook_event_channel, repo_worker, AppState};
use repo_service::wire::{BisectMarkDto, ErrorDto};
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn bisect_start(
    repo_path: String,
    bad: String,
    good: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    repo_worker(&state, &repo_path)?
        .call(move |w| w.bisect_start(bad, good, events))
        .await
}

#[tauri::command]
pub async fn bisect_mark(
    repo_path: String,
    mark: BisectMarkDto,
    commit_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    repo_worker(&state, &repo_path)?
        .call(move |w| w.bisect_mark(mark.into(), commit_id, events))
        .await
}

#[tauri::command]
pub async fn bisect_reset(
    repo_path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    repo_worker(&state, &repo_path)?
        .call(move |w| w.bisect_reset(events))
        .await
}
