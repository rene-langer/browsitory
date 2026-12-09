//! A commit's file tree (#446): browse it, read a file at that commit, restore it to the work
//! tree, and (for the extension host's "Save as…" and "Export as archive…") write it to a picked
//! path.

use repo_service::wire::ErrorDto;
use repo_service::wire::{
    archive_progress_dto, ArchiveOutcomeDto, ArchiveProgressDto, ArchiveRequestDto, FileContentDto,
    TreeListingDto,
};
use serde::Deserialize;
use serde_json::Value;
use std::io::Write;
use std::sync::{Arc, Mutex};

use super::{worker_handle, Repos};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GetCommitTreeParams {
    repo_path: String,
    commit_id: String,
    dir: String,
    filter: Option<String>,
}

pub(super) fn get_commit_tree(
    params: GetCommitTreeParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let listing = worker_handle(repos, &params.repo_path)?.get_commit_tree(
        params.commit_id,
        params.dir,
        params.filter,
    )?;
    serde_json::to_value(TreeListingDto::from(listing)).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CommitFileParams {
    repo_path: String,
    commit_id: String,
    path: String,
}

pub(super) fn get_file_at_commit(
    params: CommitFileParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let content = worker_handle(repos, &params.repo_path)?
        .get_file_at_commit(params.commit_id, params.path)?;
    serde_json::to_value(FileContentDto::from(content)).map_err(ErrorDto::from_error)
}

pub(super) fn restore_file_version(
    params: CommitFileParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.restore_file_version(params.commit_id, params.path)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestoreStashFileParams {
    repo_path: String,
    stash_id: String,
    path: String,
    untracked: bool,
}

pub(super) fn restore_stash_file(
    params: RestoreStashFileParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.restore_stash_file(
        params.stash_id,
        params.path,
        params.untracked,
    )?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WriteFileVersionParams {
    repo_path: String,
    commit_id: String,
    path: String,
    /// Absolute: the path the user picked in VSCode's save dialog.
    destination: String,
}

/// Internal: not on `RepoClient`. The extension host's native `save_file_version` asks where to
/// save, then calls this with the picked path; the webview may not call it.
pub(super) fn write_file_version(
    params: WriteFileVersionParams,
    repos: &Repos,
) -> Result<Value, ErrorDto> {
    let destination = std::path::PathBuf::from(params.destination);
    if !destination.is_absolute() {
        return Err("the save destination must be an absolute path".into());
    }
    worker_handle(repos, &params.repo_path)?.save_file_version(
        params.commit_id,
        params.path,
        destination,
    )?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WriteArchiveParams {
    repo_path: String,
    request: ArchiveRequestDto,
    /// Absolute: the path the user picked in VSCode's save dialog.
    destination: String,
}

/// Internal: not on `RepoClient`. The extension host's native `export_archive` (#1303) asks
/// where to save, then calls this with the picked path; the webview may not call it. Runs on a
/// repository handle of its own, never in the worker's queue; progress goes out as
/// `archiveProgress` notifications before the answer.
pub(super) fn write_archive(
    params: WriteArchiveParams,
    repos: &Repos,
    stdout: &Arc<Mutex<std::io::Stdout>>,
) -> Result<Value, ErrorDto> {
    let destination = std::path::PathBuf::from(params.destination);
    if !destination.is_absolute() {
        return Err("the save destination must be an absolute path".into());
    }
    let handle = worker_handle(repos, &params.repo_path)?;
    let operation_id = params.request.operation_id.as_str();
    let summary =
        handle.export_archive(&params.request.request(), &destination, &mut |progress| {
            write_archive_progress(stdout, &archive_progress_dto(operation_id, progress));
        })?;
    serde_json::to_value(ArchiveOutcomeDto::new(&destination, summary))
        .map_err(ErrorDto::from_error)
}

/// Writes one `archiveProgress` notification line, under `out`'s lock like every other line.
fn write_archive_progress<W: Write>(out: &Mutex<W>, progress: &ArchiveProgressDto) {
    let notification = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "archiveProgress",
        "params": progress,
    });
    let Ok(line) = serde_json::to_string(&notification) else {
        return;
    };
    let mut out = out.lock().unwrap_or_else(|error| error.into_inner());
    // A failed write means the extension host is gone; the export still finishes.
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}
