use repo_service::wire::ErrorDto;
use tauri::State;

use super::{repo_worker, AppState};
use repo_service::wire::{StashApplyOutcomeDto, StashEntryDto, StashFilesDto, StashOptionsDto};

#[tauri::command]
pub async fn list_stashes(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<Vec<StashEntryDto>, ErrorDto> {
    let stashes = repo_worker(&state, &repo_path)?
        .read(move |w| w.list_stashes())
        .await?;
    Ok(stashes.into_iter().map(StashEntryDto::from).collect())
}

#[tauri::command]
pub async fn save_stash(
    repo_path: String,
    options: StashOptionsDto,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.save_stash(options.into()))
        .await
}

/// #1320: stashes lines of one hunk of a tracked file's unstaged diff.
// Each argument is a top-level IPC field, so they can't be grouped without changing the wire.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn stash_lines(
    repo_path: String,
    path: String,
    old_start: u32,
    new_start: u32,
    context_lines: u32,
    algorithm: repo_service::wire::DiffAlgorithmDto,
    line_indices: Vec<u32>,
    expected_lines: Vec<String>,
    message: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let hunk = repo_service::wire::hunk_options(context_lines, algorithm);
    repo_worker(&state, &repo_path)?
        .call(move |w| {
            w.stash_lines(
                path,
                old_start,
                new_start,
                hunk,
                line_indices,
                expected_lines,
                message,
            )
        })
        .await
}

#[tauri::command]
pub async fn apply_stash(
    repo_path: String,
    index: usize,
    commit_id: String,
    restore_index: bool,
    state: State<'_, AppState>,
) -> Result<StashApplyOutcomeDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .call(move |w| w.apply_stash(index, commit_id, restore_index))
        .await?
        .into())
}

#[tauri::command]
pub async fn pop_stash(
    repo_path: String,
    index: usize,
    commit_id: String,
    restore_index: bool,
    state: State<'_, AppState>,
) -> Result<StashApplyOutcomeDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .call(move |w| w.pop_stash(index, commit_id, restore_index))
        .await?
        .into())
}

/// Branch from stash (#1300): `name` at the stash's commit, switched to, the stash popped there
/// with its staged changes.
#[tauri::command]
pub async fn branch_from_stash(
    repo_path: String,
    name: String,
    index: usize,
    commit_id: String,
    state: State<'_, AppState>,
) -> Result<StashApplyOutcomeDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .call(move |w| w.branch_from_stash(name, index, commit_id))
        .await?
        .into())
}

#[tauri::command]
pub async fn get_stash_files(
    repo_path: String,
    commit_id: String,
    state: State<'_, AppState>,
) -> Result<StashFilesDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_stash_files(commit_id))
        .await?
        .into())
}

#[tauri::command]
pub async fn drop_stash(
    repo_path: String,
    index: usize,
    commit_id: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.drop_stash(index, commit_id))
        .await
}
