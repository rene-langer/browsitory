use super::{emit_hook_events, repo_worker, AppState};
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
    LoadedGraphDto, StatusEntryDto, TrailerDto,
};
use std::path::Path;
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn get_status(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<Vec<StatusEntryDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_status())
        .await?
        .into_iter()
        .map(StatusEntryDto::from)
        .collect())
}

/// The repository's change stamp (#650): the frontend reloads a tab when it differs from the
/// one its last refresh read.
#[tauri::command]
pub async fn get_change_stamp(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<ChangeStampDto, ErrorDto> {
    repo_worker(&state, &repo_path)?
        .read(move |w| w.get_change_stamp().map(ChangeStampDto::from))
        .await
}

/// The files of an untracked folder listed as one entry (#845); `path` is the folder (`dir/`).
#[tauri::command]
pub async fn list_untracked_folder(
    repo_path: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<Vec<StatusEntryDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.list_untracked_folder(path))
        .await?
        .into_iter()
        .map(StatusEntryDto::from)
        .collect())
}

/// A refresh's status and change stamp from one scan of the work tree (#841).
#[tauri::command]
pub async fn get_status_with_stamp(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<StatusWithStampDto, ErrorDto> {
    repo_worker(&state, &repo_path)?
        .read(move |w| w.get_status_with_stamp().map(StatusWithStampDto::from))
        .await
}

#[tauri::command]
pub async fn get_commit_graph(
    repo_path: String,
    limit: usize,
    selection: GraphSelectionDto,
    // The previous page's `nextCursor` (#685); `null` starts at the first commit.
    cursor: Option<String>,
    // Without a cursor: the rows the client has, which a refresh continues (#835).
    loaded: Option<LoadedGraphDto>,
    state: State<'_, AppState>,
) -> Result<GraphPageDto, ErrorDto> {
    let selection = git_core::graph::GraphSelection::from(selection);
    let loaded = loaded.map(git_core::graph::LoadedGraph::from);
    repo_worker(&state, &repo_path)?
        .read(move |w| {
            w.get_commit_graph_after(limit, selection, cursor, loaded)
                .map(GraphPageDto::from)
        })
        .await
}

/// Where `revision`'s commit sits in the graph of the given selection (#441).
#[tauri::command]
pub async fn locate_commit(
    repo_path: String,
    revision: String,
    selection: GraphSelectionDto,
    state: State<'_, AppState>,
) -> Result<Option<CommitLocationDto>, ErrorDto> {
    let selection = git_core::graph::GraphSelection::from(selection);
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.locate_commit(revision, selection))
        .await?
        .map(CommitLocationDto::from))
}

#[tauri::command]
pub fn get_graph_branch_selection(repo_path: String) -> Result<Option<Vec<String>>, ErrorDto> {
    config::get_graph_branch_selection(Path::new(&repo_path)).map_err(ErrorDto::from_error)
}

#[tauri::command]
pub fn set_graph_branch_selection(repo_path: String, local: Vec<String>) -> Result<(), ErrorDto> {
    config::set_graph_branch_selection(Path::new(&repo_path), &local).map_err(ErrorDto::from_error)
}

/// Forgets the saved selection, back to every local branch (#402).
#[tauri::command]
pub fn clear_graph_branch_selection(repo_path: String) -> Result<(), ErrorDto> {
    config::clear_graph_branch_selection(Path::new(&repo_path)).map_err(ErrorDto::from_error)
}

#[tauri::command]
pub fn get_graph_remote_branch_selection(
    repo_path: String,
) -> Result<Option<Vec<String>>, ErrorDto> {
    config::get_graph_remote_branch_selection(Path::new(&repo_path)).map_err(ErrorDto::from_error)
}

#[tauri::command]
pub fn set_graph_remote_branch_selection(
    repo_path: String,
    remote: Vec<String>,
) -> Result<(), ErrorDto> {
    config::set_graph_remote_branch_selection(Path::new(&repo_path), &remote)
        .map_err(ErrorDto::from_error)
}

/// Forgets the saved remote selection, back to no remote commits and every remote badge (#402).
#[tauri::command]
pub fn clear_graph_remote_branch_selection(repo_path: String) -> Result<(), ErrorDto> {
    config::clear_graph_remote_branch_selection(Path::new(&repo_path)).map_err(ErrorDto::from_error)
}

#[tauri::command]
pub async fn get_working_diff(
    repo_path: String,
    path: String,
    staged: bool,
    opts: DiffOptionsDto,
    old_path: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<DiffHunkDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_working_diff(path, staged, opts.into(), old_path))
        .await?
        .into_iter()
        .map(DiffHunkDto::from)
        .collect())
}

#[tauri::command]
pub async fn get_commit_diff(
    repo_path: String,
    commit_id: String,
    path: String,
    opts: DiffOptionsDto,
    state: State<'_, AppState>,
) -> Result<Vec<DiffHunkDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_commit_diff(commit_id, path, opts.into()))
        .await?
        .into_iter()
        .map(DiffHunkDto::from)
        .collect())
}

#[tauri::command]
pub async fn get_commit_files(
    repo_path: String,
    commit_id: String,
    state: State<'_, AppState>,
) -> Result<CommitFilesDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_commit_files(commit_id))
        .await?
        .into())
}

/// Line counts of `commit_ids` (#620). The commits the worker's time budget didn't reach are
/// left out; the caller asks for them again.
#[tauri::command]
pub async fn get_commit_stats(
    repo_path: String,
    commit_ids: Vec<String>,
    with_files: bool,
    state: State<'_, AppState>,
) -> Result<Vec<CommitStatsEntryDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_commit_stats(commit_ids, with_files))
        .await?
        .into_iter()
        .map(CommitStatsEntryDto::from)
        .collect())
}

#[tauri::command]
pub async fn get_commit_message(
    repo_path: String,
    commit_id: String,
    state: State<'_, AppState>,
) -> Result<String, ErrorDto> {
    repo_worker(&state, &repo_path)?
        .read(move |w| w.get_commit_message(commit_id))
        .await
}

#[tauri::command]
pub async fn get_commit_signature(
    repo_path: String,
    commit_id: String,
    state: State<'_, AppState>,
) -> Result<CommitSignatureDto, ErrorDto> {
    Ok(CommitSignatureDto::from(
        repo_worker(&state, &repo_path)?
            .read(move |w| w.get_commit_signature(commit_id))
            .await?,
    ))
}

/// The signature status of the tag `tag_name` (#1298).
#[tauri::command]
pub async fn get_tag_signature(
    repo_path: String,
    tag_name: String,
    state: State<'_, AppState>,
) -> Result<CommitSignatureDto, ErrorDto> {
    Ok(CommitSignatureDto::from(
        repo_worker(&state, &repo_path)?
            .read(move |w| w.get_tag_signature(tag_name))
            .await?,
    ))
}

/// Author, committer and the branches and tags that contain `commit_id` (#641).
#[tauri::command]
pub async fn get_commit_details(
    repo_path: String,
    commit_id: String,
    state: State<'_, AppState>,
) -> Result<CommitDetailsDto, ErrorDto> {
    Ok(CommitDetailsDto::from(
        repo_worker(&state, &repo_path)?
            .read(move |w| w.get_commit_details(commit_id))
            .await?,
    ))
}

#[tauri::command]
pub async fn get_blame(
    repo_path: String,
    commit_id: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<BlameDto, ErrorDto> {
    Ok(BlameDto::from(
        repo_worker(&state, &repo_path)?
            .read(move |w| w.get_blame(commit_id, path))
            .await?,
    ))
}

#[tauri::command]
pub async fn get_file_history(
    repo_path: String,
    path: String,
    limit: usize,
    state: State<'_, AppState>,
) -> Result<FileHistoryPageDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_file_history(path, limit))
        .await?
        .into())
}

#[tauri::command]
pub async fn get_line_history(
    repo_path: String,
    revision: String,
    path: String,
    start_line: usize,
    end_line: usize,
    limit: usize,
    state: State<'_, AppState>,
) -> Result<LineHistoryDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_line_history(revision, path, start_line, end_line, limit))
        .await?
        .into())
}

#[tauri::command]
pub async fn get_commit_rename_diff(
    repo_path: String,
    commit_id: String,
    old_path: String,
    new_path: String,
    opts: DiffOptionsDto,
    state: State<'_, AppState>,
) -> Result<Vec<DiffHunkDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_commit_rename_diff(commit_id, old_path, new_path, opts.into()))
        .await?
        .into_iter()
        .map(DiffHunkDto::from)
        .collect())
}

#[tauri::command]
pub async fn stage_file(
    repo_path: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.stage_file(path))
        .await
}

#[tauri::command]
pub async fn unstage_file(
    repo_path: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.unstage_file(path))
        .await
}

/// Stages `paths` as one undo step, all or nothing (#528).
#[tauri::command]
pub async fn stage_paths(
    repo_path: String,
    paths: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.stage_paths(paths))
        .await
}

/// Unstages `paths` as one undo step, all or nothing (#528).
#[tauri::command]
pub async fn unstage_paths(
    repo_path: String,
    paths: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.unstage_paths(paths))
        .await
}

#[tauri::command]
// Each argument is a top-level IPC field, so they can't be grouped without changing the wire.
#[allow(clippy::too_many_arguments)]
pub async fn stage_hunk(
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    expected_lines: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let hunk = repo_service::wire::hunk_options(context_lines, algorithm);
    repo_worker(&state, &repo_path)?
        .call(move |w| w.stage_hunk(path, old_start, new_start, hunk, expected_lines))
        .await
}

#[tauri::command]
// Each argument is a top-level IPC field, so they can't be grouped without changing the wire.
#[allow(clippy::too_many_arguments)]
pub async fn unstage_hunk(
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    expected_lines: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let hunk = repo_service::wire::hunk_options(context_lines, algorithm);
    repo_worker(&state, &repo_path)?
        .call(move |w| w.unstage_hunk(path, old_start, new_start, hunk, expected_lines))
        .await
}

/// #1261: the staged text of `path`, for "Edit staged version…".
#[tauri::command]
pub async fn read_staged_text(
    repo_path: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<String, ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.read_staged_text(path))
        .await
}

/// #1261: saves `text` as `path`'s staged version when it is still `expected`.
#[tauri::command]
pub async fn write_staged_text(
    repo_path: String,
    path: String,
    expected: String,
    text: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.write_staged_text(path, expected, text))
        .await
}

#[tauri::command]
// Each argument is a top-level IPC field, so they can't be grouped without changing the wire.
#[allow(clippy::too_many_arguments)]
pub async fn discard_hunk(
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    expected_lines: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let hunk = repo_service::wire::hunk_options(context_lines, algorithm);
    repo_worker(&state, &repo_path)?
        .call(move |w| w.discard_hunk(path, old_start, new_start, hunk, expected_lines))
        .await
}

// Each argument is a top-level IPC field, so they can't be grouped without changing the wire.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn stage_lines(
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    line_indices: Vec<u32>,
    expected_lines: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let hunk = repo_service::wire::hunk_options(context_lines, algorithm);
    repo_worker(&state, &repo_path)?
        .call(move |w| {
            w.stage_lines(
                path,
                old_start,
                new_start,
                hunk,
                line_indices,
                expected_lines,
            )
        })
        .await
}

// Each argument is a top-level IPC field, so they can't be grouped without changing the wire.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn unstage_lines(
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    line_indices: Vec<u32>,
    expected_lines: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let hunk = repo_service::wire::hunk_options(context_lines, algorithm);
    repo_worker(&state, &repo_path)?
        .call(move |w| {
            w.unstage_lines(
                path,
                old_start,
                new_start,
                hunk,
                line_indices,
                expected_lines,
            )
        })
        .await
}

// Each argument is a top-level IPC field, so they can't be grouped without changing the wire.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn discard_lines(
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    line_indices: Vec<u32>,
    expected_lines: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let hunk = repo_service::wire::hunk_options(context_lines, algorithm);
    repo_worker(&state, &repo_path)?
        .call(move |w| {
            w.discard_lines(
                path,
                old_start,
                new_start,
                hunk,
                line_indices,
                expected_lines,
            )
        })
        .await
}

#[tauri::command]
pub async fn discard_file(
    repo_path: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.discard_file(path))
        .await
}

#[tauri::command]
pub async fn discard_all_unstaged(
    repo_path: String,
    paths: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.discard_all_unstaged(paths))
        .await
}

#[tauri::command]
pub async fn ignore_path(
    repo_path: String,
    pattern: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.ignore_path(pattern))
        .await
}

/// Adds `patterns` to `.git/info/exclude` (this computer only) in one write and one undo step
/// (#1394).
#[tauri::command]
pub async fn exclude_paths(
    repo_path: String,
    patterns: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.exclude_paths(patterns))
        .await
}

/// Removes `paths` from the index, keeping the files, and ignores them as `ignore` says: one undo
/// step (#1394).
#[tauri::command]
pub async fn stop_tracking(
    repo_path: String,
    paths: Vec<String>,
    ignore: Option<StopTrackingIgnoreDto>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.stop_tracking(paths, ignore.map(Into::into)))
        .await
}

/// Marks the index entries of `paths` executable or not: one undo step (#1399).
#[tauri::command]
pub async fn set_executable(
    repo_path: String,
    paths: Vec<String>,
    executable: bool,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.set_executable(paths, executable))
        .await
}

/// Adds `patterns` to `.gitignore` in one write and one undo step (#528).
#[tauri::command]
pub async fn ignore_paths(
    repo_path: String,
    patterns: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.ignore_paths(patterns))
        .await
}

/// Sets the git identity commits are made with (#689): in the repository's config, or with
/// `global` in the user's global git config.
#[tauri::command]
pub async fn set_identity(
    repo_path: String,
    name: String,
    email: String,
    global: bool,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.set_identity(name, email, global))
        .await
}

/// `trailers` (absent: none) and, with `sign_off`, the committer's `Signed-off-by` (#1299) are
/// appended before the hooks run. `all` stages every tracked change first (`git commit -a`),
/// `allow_empty` commits HEAD's tree unchanged (`--allow-empty`, #1349); absent: false.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn commit(
    repo_path: String,
    message: String,
    no_verify: bool,
    trailers: Option<Vec<TrailerDto>>,
    sign_off: Option<bool>,
    all: Option<bool>,
    allow_empty: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CommitOutcomeDto, ErrorDto> {
    let (event_tx, event_rx) = std::sync::mpsc::channel();
    emit_hook_events(app, repo_path.clone(), event_rx);
    let options = git_core::commit::CommitOptions {
        all: all.unwrap_or(false),
        allow_empty: allow_empty.unwrap_or(false),
    };
    Ok(CommitOutcomeDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| {
                w.commit_with_options(
                    message,
                    no_verify,
                    to_trailers(trailers.unwrap_or_default()),
                    sign_off.unwrap_or(false),
                    options,
                    event_tx,
                )
            })
            .await?,
    ))
}
