//! A commit's file tree (#446): browse it, read a file at that commit, save it elsewhere, export it
//! as an archive (#1303), restore it to the work tree.

use super::{off_runtime, repo_worker, AppState};
use git_core::archive::ArchiveFormat;
use repo_service::wire::{
    archive_progress_dto, ArchiveOutcomeDto, ArchiveRequestDto, ErrorDto, FileContentDto,
    TreeListingDto,
};
use tauri::{Emitter, State};
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub async fn get_commit_tree(
    repo_path: String,
    commit_id: String,
    dir: String,
    filter: Option<String>,
    state: State<'_, AppState>,
) -> Result<TreeListingDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_commit_tree(commit_id, dir, filter))
        .await?
        .into())
}

#[tauri::command]
pub async fn get_file_at_commit(
    repo_path: String,
    commit_id: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<FileContentDto, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.get_file_at_commit(commit_id, path))
        .await?
        .into())
}

#[tauri::command]
pub async fn restore_file_version(
    repo_path: String,
    commit_id: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.restore_file_version(commit_id, path))
        .await
}

/// Restores `path` from the stash `stash_id` to the work tree (#1396).
#[tauri::command]
pub async fn restore_stash_file(
    repo_path: String,
    stash_id: String,
    path: String,
    untracked: bool,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.restore_stash_file(stash_id, path, untracked))
        .await
}

/// Asks where to save `path` as it is in `commit_id` (the file's name is suggested), then writes
/// it there. `None` when the user cancels the dialog; otherwise the path written.
#[tauri::command]
pub async fn save_file_version(
    app: tauri::AppHandle,
    repo_path: String,
    commit_id: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, ErrorDto> {
    let worker = repo_worker(&state, &repo_path)?;
    let name = path.rsplit('/').next().unwrap_or(&path).to_string();
    let Some(picked) = app.dialog().file().set_file_name(name).blocking_save_file() else {
        return Ok(None);
    };
    let destination = picked
        .into_path()
        .map_err(|error| ErrorDto::from(error.to_string()))?;
    let shown = destination.display().to_string();
    worker
        .read(move |w| w.save_file_version(commit_id, path, destination))
        .await?;
    Ok(Some(shown))
}

/// The Tauri event an export's progress goes out as (`ArchiveProgressDto`, #1303).
pub(crate) const ARCHIVE_PROGRESS_EVENT: &str = "archive-progress";

/// "Export as archive…" (#1303): asks where to save (offering `request.suggested_name`, the
/// chosen format's filter first), then writes the archive there off the repository's worker and
/// its gates, on a repository handle of its own, emitting `archive-progress`. `None` when the
/// user cancels the dialog. The dialog asks before replacing an existing file.
#[tauri::command]
pub async fn export_archive(
    app: tauri::AppHandle,
    repo_path: String,
    request: ArchiveRequestDto,
    state: State<'_, AppState>,
) -> Result<Option<ArchiveOutcomeDto>, ErrorDto> {
    let handle = repo_worker(&state, &repo_path)?.signal().clone();
    let name = request
        .suggested_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_string();
    let zip = ("Zip archive", &["zip"][..]);
    let tar_gz = ("Gzipped tar archive", &["tar.gz", "tgz"][..]);
    let filters = match request.format {
        ArchiveFormat::Zip => [zip, tar_gz],
        ArchiveFormat::TarGz => [tar_gz, zip],
    };
    let mut dialog = app.dialog().file().set_file_name(name);
    for (label, extensions) in filters {
        dialog = dialog.add_filter(label, extensions);
    }
    let Some(picked) = dialog.blocking_save_file() else {
        return Ok(None);
    };
    let destination = picked
        .into_path()
        .map_err(|error| ErrorDto::from(error.to_string()))?;
    let outcome = off_runtime(move || {
        let operation_id = request.operation_id.as_str();
        handle
            .export_archive(&request.request(), &destination, &mut |progress| {
                let _ = app.emit(
                    ARCHIVE_PROGRESS_EVENT,
                    archive_progress_dto(operation_id, progress),
                );
            })
            .map(|summary| ArchiveOutcomeDto::new(&destination, summary))
    })
    .await??;
    Ok(Some(outcome))
}
