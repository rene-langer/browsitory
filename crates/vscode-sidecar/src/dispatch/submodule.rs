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

// No `Debug` derive on the two: they carry the HTTPS token.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AddSubmoduleParams {
    repo_path: String,
    url: String,
    path: String,
    branch: Option<String>,
    https: Option<HttpsParams>,
}

#[derive(Deserialize)]
pub(super) struct HttpsParams {
    username: String,
    token: String,
}

/// Whether the typed token couldn't be saved once the submodule was added (#1287).
pub(super) fn add_submodule(params: AddSubmoduleParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let https = params
        .https
        .map(|input| repo_service::clone::HttpsCredentialInput {
            username: input.username,
            token: input.token,
        });
    let save_failed = worker_handle(repos, &params.repo_path)?.add_submodule_with_https(
        params.url,
        params.path,
        params.branch,
        https,
    )?;
    Ok(Value::Bool(save_failed))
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
