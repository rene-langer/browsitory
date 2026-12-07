use super::{emit_transfer_events, repo_worker, AppState};
use repo_service::wire::ErrorDto;
use repo_service::wire::{
    CreatePullRequestDto, ForgeProviderDto, ForgeRepositoryDto, PullRequestBranchDto,
    PullRequestCheckoutDto, PullRequestDto, PullRequestHeadDto, PullRequestListDto,
    RemoteBranchRefDto,
};
use std::sync::mpsc;
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn detect_forge_repository(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<Vec<ForgeRepositoryDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.detect_forge_repository())
        .await?
        .into_iter()
        .map(ForgeRepositoryDto::from)
        .collect())
}

#[tauri::command]
pub async fn save_forge_token(
    repo_path: String,
    provider: ForgeProviderDto,
    account: String,
    token: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.save_forge_token(provider.into(), account, token))
        .await
}

#[tauri::command]
pub async fn forget_forge_token(
    repo_path: String,
    provider: ForgeProviderDto,
    account: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.forget_forge_token(provider.into(), account))
        .await
}

#[tauri::command]
pub async fn list_pull_requests(
    repo_path: String,
    remote_name: String,
    account: String,
    state: State<'_, AppState>,
) -> Result<PullRequestListDto, ErrorDto> {
    Ok(PullRequestListDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.list_pull_requests(remote_name, account))
            .await?,
    ))
}

#[tauri::command]
pub async fn create_pull_request(
    repo_path: String,
    remote_name: String,
    account: String,
    pull_request: CreatePullRequestDto,
    state: State<'_, AppState>,
) -> Result<PullRequestDto, ErrorDto> {
    Ok(PullRequestDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.create_pull_request(remote_name, account, pull_request.into()))
            .await?,
    ))
}

/// Fetches a pull request's head (#1348): progress as a Fetch's `transfer-progress` events.
#[tauri::command]
pub async fn fetch_pull_request(
    repo_path: String,
    remote_name: String,
    pull_request: PullRequestCheckoutDto,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PullRequestHeadDto, ErrorDto> {
    let (event_tx, event_rx) = mpsc::channel();
    emit_transfer_events(app, event_rx);
    Ok(repo_worker(&state, &repo_path)?
        .call(move |w| w.fetch_pull_request(remote_name, pull_request.into(), event_tx))
        .await?
        .into())
}

/// Makes or updates pull request `number`'s local branch at `commit_id` (#1348).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_pull_request_branch(
    repo_path: String,
    number: u64,
    source_branch: String,
    commit_id: String,
    upstream: Option<RemoteBranchRefDto>,
    reset: bool,
    state: State<'_, AppState>,
) -> Result<PullRequestBranchDto, ErrorDto> {
    let upstream = upstream.map(|upstream| (upstream.remote_name, upstream.remote_branch));
    Ok(repo_worker(&state, &repo_path)?
        .call(move |w| w.set_pull_request_branch(number, source_branch, commit_id, upstream, reset))
        .await?
        .into())
}
