use repo_service::wire::ErrorDto;
use repo_service::wire::{RepoAliasDto, WorkspaceDto};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

use super::{RepoPathParams, Repos};

#[derive(Deserialize)]
pub(super) struct OpenRepoParams {
    path: String,
}

pub(super) fn open_repo(params: OpenRepoParams, repos: &Repos) -> Result<Value, ErrorDto> {
    // `WorkerRegistry::open` doesn't hold its lock across `Worker::spawn`, and evicts a dead
    // worker (its thread having exited, e.g. from a panic inside a `Command` match arm) before
    // deciding whether to reuse or respawn — a plain `contains_key`/`Entry::Vacant` fast path
    // would keep handing back a dead entry forever. See AUD-2026-09-05-CONC-001. A second
    // spelling of an open repository shares its worker (#223). Answers the display path the
    // frontend names the repository by from then on (#230); what an earlier version saved under
    // the spelling moves to it first, so a pinned spelling stays pinned.
    let display = repos.open_repository_with(&params.path, |_| {})?.display;
    let _ = config::rename_repo_path(Path::new(&params.path), Path::new(&display));
    let _ = config::add_recent_repo(Path::new(&display));
    Ok(Value::String(display))
}

#[derive(Deserialize)]
pub(super) struct CanonicalRepoPathsParams {
    paths: Vec<String>,
}

/// The display path (#230) of the repository at (or above) each path; `null` for one that isn't
/// in a repository.
pub(super) fn canonical_repo_paths(params: CanonicalRepoPathsParams) -> Result<Value, ErrorDto> {
    let displays: Vec<Option<String>> = params
        .paths
        .iter()
        .map(|path| repo_service::worker::display_path(Path::new(path)).ok())
        .collect();
    serde_json::to_value(displays).map_err(ErrorDto::from_error)
}

/// Moves the repository paths saved by an earlier version to display paths, once (#230). At
/// startup, before the first request reads them.
pub fn canonicalize_saved_repo_paths() {
    let canonical = |path: &Path| {
        repo_service::worker::display_path(path)
            .ok()
            .map(PathBuf::from)
    };
    if let Err(error) = config::canonicalize_repo_paths(canonical) {
        eprintln!("vscode-sidecar: couldn't move the saved repository paths: {error}");
    }
}

pub(super) fn close_repo(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    super::stop_watching(&params.repo_path);
    // The frontend closes a tab by the repository's display path, which closes it whatever
    // spellings opened it (#230); another spelling is forgotten alone, and the worker goes only
    // when no spelling is left open.
    repos.close_repository_with(&params.repo_path, |_| {});
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct SetWorkspaceTrustParams {
    trusted: bool,
}

/// `vscode.workspace.isTrusted`, from the extension host only: in Restricted Mode a command that
/// would run one of the repository's hooks is refused (`repo_service::worker::WorkspaceTrust`),
/// and no filter driver runs (`git_core::set_filter_drivers_allowed`, #1470).
/// Runs on the thread that reads stdin (`inline`), so every later request sees it.
pub(super) fn set_workspace_trust(
    params: SetWorkspaceTrustParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    git_core::set_filter_drivers_allowed(params.trusted);
    repos.set_trusted(params.trusted);
    Ok(Value::Null)
}

pub(super) fn list_recent_repos() -> Result<Value, ErrorDto> {
    let paths = config::list_recent_repos().map_err(ErrorDto::from_error)?;
    let paths: Vec<String> = paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    serde_json::to_value(paths).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
pub(super) struct RemoveRecentRepoParams {
    path: String,
}

pub(super) fn remove_recent_repo(params: RemoveRecentRepoParams) -> Result<Value, ErrorDto> {
    config::remove_recent_repo(Path::new(&params.path)).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

/// The pinned recent repositories, in pin order (#766).
pub(super) fn list_pinned_repos() -> Result<Value, ErrorDto> {
    let paths = config::list_pinned_repos().map_err(ErrorDto::from_error)?;
    let paths: Vec<String> = paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    serde_json::to_value(paths).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
pub(super) struct PinRecentRepoParams {
    path: String,
}

pub(super) fn pin_recent_repo(params: PinRecentRepoParams) -> Result<Value, ErrorDto> {
    config::pin_recent_repo(Path::new(&params.path)).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

pub(super) fn unpin_recent_repo(params: PinRecentRepoParams) -> Result<Value, ErrorDto> {
    config::unpin_recent_repo(Path::new(&params.path)).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

pub(super) fn list_missing_recent_repos() -> Result<Value, ErrorDto> {
    let paths = config::list_missing_recent_repos().map_err(ErrorDto::from_error)?;
    let paths: Vec<String> = paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    serde_json::to_value(paths).map_err(ErrorDto::from_error)
}

pub(super) fn list_repo_aliases() -> Result<Value, ErrorDto> {
    let aliases = config::list_repo_aliases().map_err(ErrorDto::from_error)?;
    let aliases: Vec<RepoAliasDto> = aliases.into_iter().map(RepoAliasDto::from).collect();
    serde_json::to_value(aliases).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetRepoAliasParams {
    repo_path: String,
    alias: Option<String>,
}

/// `None` or a blank `alias` removes the repository's tab name (#625).
pub(super) fn set_repo_alias(params: SetRepoAliasParams) -> Result<Value, ErrorDto> {
    config::set_repo_alias(Path::new(&params.repo_path), params.alias.as_deref())
        .map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct ScanReposInRootParams {
    root: String,
}

pub(super) fn scan_repos_in_root(params: ScanReposInRootParams) -> Result<Value, ErrorDto> {
    let paths =
        config::scan_repos_in_root(Path::new(&params.root)).map_err(ErrorDto::from_error)?;
    let paths: Vec<String> = paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    serde_json::to_value(paths).map_err(ErrorDto::from_error)
}

pub(super) fn list_workspaces_handler() -> Result<Value, ErrorDto> {
    let workspaces = config::list_workspaces().map_err(ErrorDto::from_error)?;
    let workspaces: Vec<WorkspaceDto> = workspaces.into_iter().map(WorkspaceDto::from).collect();
    serde_json::to_value(workspaces).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
pub(super) struct SaveWorkspaceParams {
    name: String,
    root: String,
    members: Vec<String>,
}

pub(super) fn save_workspace(params: SaveWorkspaceParams) -> Result<Value, ErrorDto> {
    let members: Vec<PathBuf> = params.members.into_iter().map(PathBuf::from).collect();
    let id = config::save_workspace(&params.name, Path::new(&params.root), &members)
        .map_err(ErrorDto::from_error)?;
    Ok(Value::String(id))
}

#[derive(Deserialize)]
pub(super) struct UpdateWorkspaceParams {
    id: String,
    name: String,
    members: Vec<String>,
}

pub(super) fn update_workspace(params: UpdateWorkspaceParams) -> Result<Value, ErrorDto> {
    let members: Vec<PathBuf> = params.members.into_iter().map(PathBuf::from).collect();
    config::update_workspace(&params.id, &params.name, &members).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct DeleteWorkspaceParams {
    id: String,
}

pub(super) fn delete_workspace(params: DeleteWorkspaceParams) -> Result<Value, ErrorDto> {
    config::delete_workspace(&params.id).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}
