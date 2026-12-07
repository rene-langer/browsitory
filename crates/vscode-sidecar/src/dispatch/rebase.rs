use repo_service::wire::ErrorDto;
use repo_service::wire::{
    EditRestDto, HistoryEditTargetDto, RebaseAbortDto, RebasePlanCommitDto, RebasePlanEntryDto,
    RebaseStepResultDto,
};
use serde::Deserialize;
use serde_json::Value;

use std::sync::{Arc, Mutex};

use super::{hook_relay, worker_handle, RepoPathParams, Repos};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CommitsSinceParams {
    repo_path: String,
    onto: String,
}

pub(super) fn commits_since(params: CommitsSinceParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let commits: Vec<RebasePlanCommitDto> = worker_handle(repos, &params.repo_path)?
        .commits_since(params.onto)?
        .into_iter()
        .map(RebasePlanCommitDto::from)
        .collect();
    serde_json::to_value(commits).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StartRebaseParams {
    repo_path: String,
    onto: String,
    plan: Vec<RebasePlanEntryDto>,
    #[serde(default)]
    edit: Option<HistoryEditTargetDto>,
    /// Skips `pre-rebase` (#1360).
    #[serde(default)]
    no_verify: bool,
}

/// A step's signing program is relayed as `hookProgress` (`hook: "signing"`, `source: "Pick"`),
/// so the hook strip can cancel it (#151).
pub(super) fn start_rebase<W: std::io::Write + Send + 'static>(
    params: StartRebaseParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let events = hook_relay(&params.repo_path, out);
    let result = worker_handle(repos, &params.repo_path)?.start_rebase_reporting(
        params.onto,
        params.plan.into_iter().map(Into::into).collect(),
        params.edit.map(Into::into),
        params.no_verify,
        events,
    )?;
    serde_json::to_value(RebaseStepResultDto::from(result)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PullRebaseParams {
    repo_path: String,
    upstream_ref: String,
    keep_merges: bool,
    /// Skips `pre-rebase` (#1360).
    #[serde(default)]
    no_verify: bool,
}

/// "Pull with rebase" (#1326); the signing program as for `start_rebase`.
pub(super) fn pull_rebase<W: std::io::Write + Send + 'static>(
    params: PullRebaseParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let events = hook_relay(&params.repo_path, out);
    let result = worker_handle(repos, &params.repo_path)?.pull_rebase_reporting(
        params.upstream_ref,
        params.keep_merges,
        params.no_verify,
        events,
    )?;
    serde_json::to_value(RebaseStepResultDto::from(result)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RebaseContinueParams {
    repo_path: String,
    /// Replaces the message of the step Continue lands (#882).
    #[serde(default)]
    message: Option<String>,
    /// What an edit stop's changes not staged become (#884).
    #[serde(default)]
    rest: Option<EditRestDto>,
}

/// The signing program as for `start_rebase`.
pub(super) fn rebase_continue<W: std::io::Write + Send + 'static>(
    params: RebaseContinueParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let events = hook_relay(&params.repo_path, out);
    let result = worker_handle(repos, &params.repo_path)?.rebase_continue_with_rest_reporting(
        params.message,
        params.rest.map(Into::into),
        events,
    )?;
    serde_json::to_value(RebaseStepResultDto::from(result)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CommitPartParams {
    repo_path: String,
    message: String,
}

/// Split a commit (#884): commits what is staged at the edit stop as a part; the part's id.
pub(super) fn rebase_commit_part<W: std::io::Write + Send + 'static>(
    params: CommitPartParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let events = hook_relay(&params.repo_path, out);
    let part = worker_handle(repos, &params.repo_path)?
        .rebase_commit_part_reporting(params.message, events)?;
    Ok(Value::String(part))
}

/// The edit stop's changes not staged (#884), sorted by path.
pub(super) fn get_edit_rest(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let rest = worker_handle(repos, &params.repo_path)?.get_edit_rest()?;
    serde_json::to_value(rest).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FoldStagedParams {
    repo_path: String,
    commit_id: String,
    /// Skips `pre-rebase` (#1360).
    #[serde(default)]
    no_verify: bool,
}

/// Folds the staged changes into `commitId` (#883); the signing program as for `start_rebase`.
pub(super) fn fold_staged_into<W: std::io::Write + Send + 'static>(
    params: FoldStagedParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let events = hook_relay(&params.repo_path, out);
    let result = worker_handle(repos, &params.repo_path)?.fold_staged_reporting(
        params.commit_id,
        params.no_verify,
        events,
    )?;
    serde_json::to_value(RebaseStepResultDto::from(result)).map_err(ErrorDto::from_error)
}

pub(super) fn abort_rebase(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let abort = worker_handle(repos, &params.repo_path)?.abort_rebase()?;
    serde_json::to_value(RebaseAbortDto::from(abort)).map_err(ErrorDto::from_error)
}
