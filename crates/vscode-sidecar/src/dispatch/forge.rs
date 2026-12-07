use repo_service::wire::ErrorDto;
use repo_service::wire::{
    CreatePullRequestDto, ForgeProviderDto, ForgeRepositoryDto, PullRequestBranchDto,
    PullRequestCheckoutDto, PullRequestDto, PullRequestHeadDto, PullRequestListDto,
    RemoteBranchRefDto,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::{mpsc, Arc, Mutex};

use super::{spawn_progress_relay, worker_handle, RepoPathParams, Repos};

pub(super) fn detect_forge_repository(
    params: RepoPathParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let repositories: Vec<ForgeRepositoryDto> = worker_handle(repos, &params.repo_path)?
        .detect_forge_repository()?
        .into_iter()
        .map(ForgeRepositoryDto::from)
        .collect();
    serde_json::to_value(repositories).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ForgeTokenParams {
    repo_path: String,
    provider: ForgeProviderDto,
    account: String,
    token: String,
}

pub(super) fn save_forge_token(params: ForgeTokenParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.save_forge_token(
        params.provider.into(),
        params.account,
        params.token,
    )?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ForgetForgeTokenParams {
    repo_path: String,
    provider: ForgeProviderDto,
    account: String,
}

pub(super) fn forget_forge_token(
    params: ForgetForgeTokenParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?
        .forget_forge_token(params.provider.into(), params.account)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListPullRequestsParams {
    repo_path: String,
    remote_name: String,
    account: String,
}

pub(super) fn list_pull_requests(
    params: ListPullRequestsParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let list = worker_handle(repos, &params.repo_path)?
        .list_pull_requests(params.remote_name, params.account)?;
    serde_json::to_value(PullRequestListDto::from(list)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CreatePullRequestParams {
    repo_path: String,
    remote_name: String,
    account: String,
    pull_request: CreatePullRequestDto,
}

pub(super) fn create_pull_request(
    params: CreatePullRequestParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let created = worker_handle(repos, &params.repo_path)?.create_pull_request(
        params.remote_name,
        params.account,
        params.pull_request.into(),
    )?;
    serde_json::to_value(PullRequestDto::from(created)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FetchPullRequestParams {
    repo_path: String,
    remote_name: String,
    pull_request: PullRequestCheckoutDto,
}

/// Fetches a pull request's head (#1348): progress relayed as a Fetch's `transferProgress`.
pub(super) fn fetch_pull_request<W: std::io::Write + Send + 'static>(
    params: FetchPullRequestParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let (event_tx, event_rx) = mpsc::channel();
    spawn_progress_relay(event_rx, Arc::clone(out));
    let head = worker_handle(repos, &params.repo_path)?.fetch_pull_request(
        params.remote_name,
        params.pull_request.into(),
        event_tx,
    )?;
    serde_json::to_value(PullRequestHeadDto::from(head)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetPullRequestBranchParams {
    repo_path: String,
    number: u64,
    source_branch: String,
    commit_id: String,
    upstream: Option<RemoteBranchRefDto>,
    reset: bool,
}

/// Makes or updates pull request `number`'s local branch at `commit_id` (#1348).
pub(super) fn set_pull_request_branch(
    params: SetPullRequestBranchParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let upstream = params
        .upstream
        .map(|upstream| (upstream.remote_name, upstream.remote_branch));
    let branch = worker_handle(repos, &params.repo_path)?.set_pull_request_branch(
        params.number,
        params.source_branch,
        params.commit_id,
        upstream,
        params.reset,
    )?;
    serde_json::to_value(PullRequestBranchDto::from(branch)).map_err(ErrorDto::from_error)
}
