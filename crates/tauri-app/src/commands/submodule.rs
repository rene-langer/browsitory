use repo_service::wire::ErrorDto;
use tauri::State;

use super::{repo_worker, AppState};
use repo_service::wire::SubmoduleInfoDto;

#[tauri::command]
pub async fn list_submodules(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<Vec<SubmoduleInfoDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.list_submodules())
        .await?
        .into_iter()
        .map(SubmoduleInfoDto::from)
        .collect())
}

#[tauri::command]
pub async fn init_submodule(
    repo_path: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.init_submodule(path))
        .await
}

#[tauri::command]
pub async fn update_submodule(
    repo_path: String,
    path: String,
    recursive: bool,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.update_submodule(path, recursive))
        .await
}

/// Whether the typed token couldn't be saved once the submodule was added (#1287).
#[tauri::command]
pub async fn add_submodule(
    repo_path: String,
    url: String,
    path: String,
    branch: Option<String>,
    https: Option<super::clone::HttpsInputDto>,
    state: State<'_, AppState>,
) -> Result<bool, ErrorDto> {
    let https = https.map(|input| repo_service::clone::HttpsCredentialInput {
        username: input.username,
        token: input.token,
    });
    repo_worker(&state, &repo_path)?
        .call(move |w| w.add_submodule_with_https(url, path, branch, https))
        .await
}

#[tauri::command]
pub async fn sync_submodules(
    repo_path: String,
    recursive: bool,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.sync_submodules(recursive))
        .await
}

#[tauri::command]
pub async fn init_all_submodules(
    repo_path: String,
    recursive: bool,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.init_all_submodules(recursive))
        .await
}

#[tauri::command]
pub async fn update_all_submodules(
    repo_path: String,
    recursive: bool,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.update_all_submodules(recursive))
        .await
}
