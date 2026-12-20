use repo_service::wire::ChangeStampDto;
use repo_service::wire::CommitDetailsDto;
use repo_service::wire::CommitFilesDto;
use repo_service::wire::CommitStatsEntryDto;
use repo_service::wire::ErrorDto;
use repo_service::wire::StatusWithStampDto;
use repo_service::wire::StopTrackingIgnoreDto;
use repo_service::wire::{
    to_trailers, BlameDto, CommitLocationDto, CommitOutcomeDto, CommitSignatureDto, DiffHunkDto,
    DiffOptionsDto, FileHistoryPageDto, GraphPageDto, GraphSelectionDto, LineHistoryDto,
    LoadedGraphDto, StatusEntryDto,
};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};

use super::{
    spawn_hook_relay, worker_handle, CommitMessageParams, GetCommitFilesParams,
    GetTagSignatureParams, RepoFilePathParams, RepoPathParams, Repos,
};

/// The repository's change stamp (#650), `{ refs, workTree }` (#685).
pub(super) fn get_change_stamp(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let stamp = worker_handle(repos, &params.repo_path)?.get_change_stamp()?;
    serde_json::to_value(ChangeStampDto::from(stamp)).map_err(ErrorDto::from_error)
}

/// A refresh's status and change stamp from one scan of the work tree (#841).
pub(super) fn get_status_with_stamp(
    params: RepoPathParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let read = worker_handle(repos, &params.repo_path)?.get_status_with_stamp()?;
    serde_json::to_value(StatusWithStampDto::from(read)).map_err(ErrorDto::from_error)
}

/// The files of an untracked folder listed as one entry (#845); `path` is the folder (`dir/`).
pub(super) fn list_untracked_folder(
    params: RepoFilePathParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let entries: Vec<StatusEntryDto> = worker_handle(repos, &params.repo_path)?
        .list_untracked_folder(params.path)?
        .into_iter()
        .map(StatusEntryDto::from)
        .collect();
    serde_json::to_value(entries).map_err(ErrorDto::from_error)
}

pub(super) fn get_status(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let entries: Vec<StatusEntryDto> = worker_handle(repos, &params.repo_path)?
        .get_status()?
        .into_iter()
        .map(StatusEntryDto::from)
        .collect();
    serde_json::to_value(entries).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetCommitGraphParams {
    repo_path: String,
    limit: usize,
    /// `selection.remote` is required, so a caller that doesn't know about remote branches
    /// fails loudly instead of silently dropping them from the graph (#385).
    selection: GraphSelectionDto,
    /// The previous page's `nextCursor` (#685); absent or `null` starts at the first commit.
    #[serde(default)]
    cursor: Option<String>,
    /// Without a cursor: the rows the client has, which a refresh continues (#835); absent or
    /// `null` reads them all again.
    #[serde(default)]
    loaded: Option<LoadedGraphDto>,
}

pub(super) fn get_commit_graph(
    params: GetCommitGraphParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let page = worker_handle(repos, &params.repo_path)?.get_commit_graph_after(
        params.limit,
        params.selection.into(),
        params.cursor,
        params.loaded.map(Into::into),
    )?;
    serde_json::to_value(GraphPageDto::from(page)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LocateCommitParams {
    repo_path: String,
    revision: String,
    selection: GraphSelectionDto,
}

/// Where `revision`'s commit sits in the graph of the given selection (#441).
pub(super) fn locate_commit(params: LocateCommitParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let location = worker_handle(repos, &params.repo_path)?
        .locate_commit(params.revision, params.selection.into())?
        .map(CommitLocationDto::from);
    serde_json::to_value(location).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetWorkingDiffParams {
    repo_path: String,
    path: String,
    staged: bool,
    opts: DiffOptionsDto,
    /// A staged rename's old path (optional, default `null`).
    #[serde(default)]
    old_path: Option<String>,
}

pub(super) fn get_working_diff(
    params: GetWorkingDiffParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let hunks: Vec<DiffHunkDto> = worker_handle(repos, &params.repo_path)?
        .get_working_diff(
            params.path,
            params.staged,
            params.opts.into(),
            params.old_path,
        )?
        .into_iter()
        .map(DiffHunkDto::from)
        .collect();
    serde_json::to_value(hunks).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetCommitDiffParams {
    repo_path: String,
    commit_id: String,
    path: String,
    opts: DiffOptionsDto,
}

pub(super) fn get_commit_diff(
    params: GetCommitDiffParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let hunks: Vec<DiffHunkDto> = worker_handle(repos, &params.repo_path)?
        .get_commit_diff(params.commit_id, params.path, params.opts.into())?
        .into_iter()
        .map(DiffHunkDto::from)
        .collect();
    serde_json::to_value(hunks).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetFileHistoryParams {
    repo_path: String,
    path: String,
    limit: usize,
}

pub(super) fn get_file_history(
    params: GetFileHistoryParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let page: FileHistoryPageDto = worker_handle(repos, &params.repo_path)?
        .get_file_history(params.path, params.limit)?
        .into();
    serde_json::to_value(page).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetLineHistoryParams {
    repo_path: String,
    revision: String,
    path: String,
    start_line: usize,
    end_line: usize,
    limit: usize,
}

pub(super) fn get_line_history(
    params: GetLineHistoryParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let history: LineHistoryDto = worker_handle(repos, &params.repo_path)?
        .get_line_history(
            params.revision,
            params.path,
            params.start_line,
            params.end_line,
            params.limit,
        )?
        .into();
    serde_json::to_value(history).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetCommitRenameDiffParams {
    repo_path: String,
    commit_id: String,
    old_path: String,
    new_path: String,
    opts: DiffOptionsDto,
}

pub(super) fn get_commit_rename_diff(
    params: GetCommitRenameDiffParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let hunks: Vec<DiffHunkDto> = worker_handle(repos, &params.repo_path)?
        .get_commit_rename_diff(
            params.commit_id,
            params.old_path,
            params.new_path,
            params.opts.into(),
        )?
        .into_iter()
        .map(DiffHunkDto::from)
        .collect();
    serde_json::to_value(hunks).map_err(ErrorDto::from_error)
}

pub(super) fn get_graph_branch_selection(params: RepoPathParams) -> Result<Value, ErrorDto> {
    let selection = config::get_graph_branch_selection(Path::new(&params.repo_path))
        .map_err(ErrorDto::from_error)?;
    serde_json::to_value(selection).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetGraphBranchSelectionParams {
    repo_path: String,
    local: Vec<String>,
}

pub(super) fn set_graph_branch_selection(
    params: SetGraphBranchSelectionParams,
) -> Result<Value, ErrorDto> {
    config::set_graph_branch_selection(Path::new(&params.repo_path), &params.local)
        .map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

/// Forgets the saved selection, back to every local branch (#402).
pub(super) fn clear_graph_branch_selection(params: RepoPathParams) -> Result<Value, ErrorDto> {
    config::clear_graph_branch_selection(Path::new(&params.repo_path))
        .map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

pub(super) fn get_graph_remote_branch_selection(params: RepoPathParams) -> Result<Value, ErrorDto> {
    let selection = config::get_graph_remote_branch_selection(Path::new(&params.repo_path))
        .map_err(ErrorDto::from_error)?;
    serde_json::to_value(selection).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetGraphRemoteBranchSelectionParams {
    repo_path: String,
    remote: Vec<String>,
}

pub(super) fn set_graph_remote_branch_selection(
    params: SetGraphRemoteBranchSelectionParams,
) -> Result<Value, ErrorDto> {
    config::set_graph_remote_branch_selection(Path::new(&params.repo_path), &params.remote)
        .map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

/// Forgets the saved remote selection, back to no remote commits and every remote badge (#402).
pub(super) fn clear_graph_remote_branch_selection(
    params: RepoPathParams,
) -> Result<Value, ErrorDto> {
    config::clear_graph_remote_branch_selection(Path::new(&params.repo_path))
        .map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

pub(super) fn get_commit_files(
    params: GetCommitFilesParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let files = worker_handle(repos, &params.repo_path)?.get_commit_files(params.commit_id)?;
    serde_json::to_value(CommitFilesDto::from(files)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetCommitStatsParams {
    repo_path: String,
    commit_ids: Vec<String>,
    with_files: bool,
}

/// Line counts of `commit_ids` (#620). The commits the worker's time budget didn't reach are
/// left out; the caller asks for them again.
pub(super) fn get_commit_stats(
    params: GetCommitStatsParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let entries: Vec<CommitStatsEntryDto> = worker_handle(repos, &params.repo_path)?
        .get_commit_stats(params.commit_ids, params.with_files)?
        .into_iter()
        .map(CommitStatsEntryDto::from)
        .collect();
    serde_json::to_value(entries).map_err(ErrorDto::from_error)
}

pub(super) fn get_commit_message(
    params: GetCommitFilesParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let message = worker_handle(repos, &params.repo_path)?.get_commit_message(params.commit_id)?;
    serde_json::to_value(message).map_err(ErrorDto::from_error)
}

pub(super) fn get_commit_signature(
    params: GetCommitFilesParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let signature =
        worker_handle(repos, &params.repo_path)?.get_commit_signature(params.commit_id)?;
    serde_json::to_value(CommitSignatureDto::from(signature)).map_err(ErrorDto::from_error)
}

/// The signature status of the tag `tag_name` (#1298).
pub(super) fn get_tag_signature(
    params: GetTagSignatureParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let signature = worker_handle(repos, &params.repo_path)?.get_tag_signature(params.tag_name)?;
    serde_json::to_value(CommitSignatureDto::from(signature)).map_err(ErrorDto::from_error)
}

/// Author, committer and the branches and tags that contain `commit_id` (#641).
pub(super) fn get_commit_details(
    params: GetCommitFilesParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let details = worker_handle(repos, &params.repo_path)?.get_commit_details(params.commit_id)?;
    serde_json::to_value(CommitDetailsDto::from(details)).map_err(ErrorDto::from_error)
}

pub(super) fn stage_file(params: RepoFilePathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.stage_file(params.path)?;
    Ok(Value::Null)
}

pub(super) fn unstage_file(params: RepoFilePathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.unstage_file(params.path)?;
    Ok(Value::Null)
}

/// #1261: the staged text of `path`, for "Edit staged version…".
pub(super) fn read_staged_text(
    params: RepoFilePathParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let text = worker_handle(repos, &params.repo_path)?.read_staged_text(params.path)?;
    Ok(Value::String(text))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WriteStagedTextParams {
    repo_path: String,
    path: String,
    expected: String,
    text: String,
}

pub(super) fn write_staged_text(
    params: WriteStagedTextParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.write_staged_text(
        params.path,
        params.expected,
        params.text,
    )?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HunkParams {
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    /// Every line's `content` of the hunk as the webview displayed it (stale-view guard, #1494).
    expected_lines: Vec<String>,
}

pub(super) fn stage_hunk(params: HunkParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.stage_hunk(
        params.path,
        params.old_start,
        params.new_start,
        repo_service::wire::hunk_options(params.context_lines, params.algorithm),
        params.expected_lines,
    )?;
    Ok(Value::Null)
}

pub(super) fn unstage_hunk(params: HunkParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.unstage_hunk(
        params.path,
        params.old_start,
        params.new_start,
        repo_service::wire::hunk_options(params.context_lines, params.algorithm),
        params.expected_lines,
    )?;
    Ok(Value::Null)
}

pub(super) fn discard_hunk(params: HunkParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.discard_hunk(
        params.path,
        params.old_start,
        params.new_start,
        repo_service::wire::hunk_options(params.context_lines, params.algorithm),
        params.expected_lines,
    )?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LinesParams {
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    line_indices: Vec<u32>,
    /// Every line's `content` of the hunk as the webview displayed it (stale-view guard).
    expected_lines: Vec<String>,
}

pub(super) fn stage_lines(params: LinesParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.stage_lines(
        params.path,
        params.old_start,
        params.new_start,
        repo_service::wire::hunk_options(params.context_lines, params.algorithm),
        params.line_indices,
        params.expected_lines,
    )?;
    Ok(Value::Null)
}

pub(super) fn unstage_lines(params: LinesParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.unstage_lines(
        params.path,
        params.old_start,
        params.new_start,
        repo_service::wire::hunk_options(params.context_lines, params.algorithm),
        params.line_indices,
        params.expected_lines,
    )?;
    Ok(Value::Null)
}

pub(super) fn discard_lines(params: LinesParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.discard_lines(
        params.path,
        params.old_start,
        params.new_start,
        repo_service::wire::hunk_options(params.context_lines, params.algorithm),
        params.line_indices,
        params.expected_lines,
    )?;
    Ok(Value::Null)
}

pub(super) fn discard_file(params: RepoFilePathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.discard_file(params.path)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RepoPathsParams {
    repo_path: String,
    paths: Vec<String>,
}

/// Stages `paths` as one undo step, all or nothing (#528).
pub(super) fn stage_paths(params: RepoPathsParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.stage_paths(params.paths)?;
    Ok(Value::Null)
}

/// Unstages `paths` as one undo step, all or nothing (#528).
pub(super) fn unstage_paths(params: RepoPathsParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.unstage_paths(params.paths)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DiscardAllParams {
    repo_path: String,
    /// Exactly the paths the confirm dialog listed.
    paths: Vec<String>,
}

pub(super) fn discard_all_unstaged(
    params: DiscardAllParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.discard_all_unstaged(params.paths)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct IgnorePathParams {
    repo_path: String,
    pattern: String,
}

pub(super) fn ignore_path(params: IgnorePathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.ignore_path(params.pattern)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct IgnorePathsParams {
    repo_path: String,
    patterns: Vec<String>,
}

/// Adds `patterns` to `.gitignore` in one write and one undo step (#528).
pub(super) fn exclude_paths(params: IgnorePathsParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.exclude_paths(params.patterns)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StopTrackingParams {
    repo_path: String,
    paths: Vec<String>,
    ignore: Option<StopTrackingIgnoreDto>,
}

pub(super) fn stop_tracking(params: StopTrackingParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?
        .stop_tracking(params.paths, params.ignore.map(Into::into))?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetExecutableParams {
    repo_path: String,
    paths: Vec<String>,
    executable: bool,
}

pub(super) fn set_executable(
    params: SetExecutableParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.set_executable(params.paths, params.executable)?;
    Ok(Value::Null)
}

pub(super) fn ignore_paths(params: IgnorePathsParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.ignore_paths(params.patterns)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetIdentityParams {
    repo_path: String,
    name: String,
    email: String,
    global: bool,
}

/// Sets the git identity commits are made with (#689).
pub(super) fn set_identity(params: SetIdentityParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.set_identity(
        params.name,
        params.email,
        params.global,
    )?;
    Ok(Value::Null)
}

pub(super) fn commit(
    params: CommitMessageParams,
    repos: &Repos,
    stdout: &Arc<Mutex<std::io::Stdout>>,
) -> Result<Value, ErrorDto> {
    let (event_tx, event_rx) = mpsc::channel();
    spawn_hook_relay(params.repo_path.clone(), event_rx, Arc::clone(stdout));
    let options = git_core::commit::CommitOptions {
        all: params.all,
        allow_empty: params.allow_empty,
    };
    let outcome = worker_handle(repos, &params.repo_path)?.commit_with_options(
        params.message,
        params.no_verify,
        to_trailers(params.trailers),
        params.sign_off,
        options,
        event_tx,
    )?;
    serde_json::to_value(CommitOutcomeDto::from(outcome)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetBlameParams {
    repo_path: String,
    commit_id: String,
    path: String,
}

pub(super) fn get_blame(params: GetBlameParams, repos: &Repos) -> Result<Value, ErrorDto> {
    let blame = BlameDto::from(
        worker_handle(repos, &params.repo_path)?.get_blame(params.commit_id, params.path)?,
    );
    serde_json::to_value(blame).map_err(ErrorDto::from_error)
}
