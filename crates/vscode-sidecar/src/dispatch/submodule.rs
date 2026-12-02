use repo_service::wire::ErrorDto;
use repo_service::wire::SubmoduleInfoDto;
use serde::Deserialize;
use serde_json::Value;

use super::{worker_handle, RepoFilePathParams, RepoPathParams, Repos};

pub(super) fn list_submodules(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let submodules: Vec<SubmoduleInfoDto> = worker_handle(repos, &params.repo_path)?
        .list_submodules()?
        .into_iter()
        .map(SubmoduleInfoDto::from)
        .collect();
    serde_json::to_value(submodules).map_err(ErrorDto::from_error)
}

pub(super) fn init_submodule(params: RepoFilePathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.init_submodule(params.path)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UpdateSubmoduleParams {
    repo_path: String,
    path: String,
    recursive: bool,
}

pub(super) fn update_submodule(
    params: UpdateSubmoduleParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.update_submodule(params.path, params.recursive)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AddSubmoduleParams {
    repo_path: String,
    url: String,
    path: String,
    branch: Option<String>,
}

pub(super) fn add_submodule(params: AddSubmoduleParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.add_submodule(
        params.url,
        params.path,
        params.branch,
    )?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AllSubmodulesParams {
    repo_path: String,
    recursive: bool,
}

pub(super) fn sync_submodules(
    params: AllSubmodulesParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.sync_submodules(params.recursive)?;
    Ok(Value::Null)
}

pub(super) fn init_all_submodules(
    params: AllSubmodulesParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.init_all_submodules(params.recursive)?;
    Ok(Value::Null)
}

pub(super) fn update_all_submodules(
    params: AllSubmodulesParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.update_all_submodules(params.recursive)?;
    Ok(Value::Null)
}
