use super::{emit_hook_events, hook_event_channel, repo_worker, AppState};
use repo_service::wire::ErrorDto;
use repo_service::wire::{
    to_trailers, CommitOutcomeDto, ConfirmedAbortDto, HeadInfoDto, PickOutcomeDto, ResetModeDto,
    SequenceAbortDto, SequenceOutcomeDto, SignatureInputDto, StagedOutcomeDto, TrailerDto,
};
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn get_head_info(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<HeadInfoDto, ErrorDto> {
    Ok(HeadInfoDto::from(
        repo_worker(&state, &repo_path)?
            .read(move |w| w.get_head_info())
            .await?,
    ))
}

/// `author` replaces HEAD's author name and email (keeping its time); `trailers` (absent: none)
/// are appended before the hooks run, then with `sign_off` the committer's `Signed-off-by`
/// (#1299). `message_only` (Reword… on HEAD, #981) keeps HEAD's tree and ignores `author`,
/// `trailers` and `sign_off`.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn amend_commit(
    repo_path: String,
    message: String,
    no_verify: bool,
    author: Option<SignatureInputDto>,
    trailers: Option<Vec<TrailerDto>>,
    message_only: Option<bool>,
    sign_off: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CommitOutcomeDto, ErrorDto> {
    let (event_tx, event_rx) = std::sync::mpsc::channel();
    emit_hook_events(app, repo_path.clone(), event_rx);
    Ok(CommitOutcomeDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| {
                // Reword… on HEAD (#981): the message only, staged changes stay staged.
                if message_only.unwrap_or(false) {
                    w.reword_head(message, no_verify, event_tx)
                } else {
                    w.amend_commit_with_sign_off(
                        message,
                        no_verify,
                        author.map(Into::into),
                        to_trailers(trailers.unwrap_or_default()),
                        sign_off.unwrap_or(false),
                        event_tx,
                    )
                }
            })
            .await?,
    ))
}

/// The commit box's co-author suggestions.
#[tauri::command]
pub async fn list_recent_authors(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<Vec<SignatureInputDto>, ErrorDto> {
    Ok(repo_worker(&state, &repo_path)?
        .read(move |w| w.list_recent_authors())
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// The commit box's starting text from `commit.template` (#1276); `null` without one.
#[tauri::command]
pub async fn get_commit_template(
    repo_path: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, ErrorDto> {
    repo_worker(&state, &repo_path)?
        .read(move |w| w.get_commit_template())
        .await
}

/// A clean pick's `prepare-commit-msg`/`post-commit` are reported as `hook-progress` events
/// with `source: "Pick"` (#183). `record_origin` adds `git cherry-pick -x`'s line (#1350).
#[tauri::command]
pub async fn cherry_pick(
    repo_path: String,
    commit_id: String,
    mainline: Option<u32>,
    record_origin: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PickOutcomeDto, ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    let options = git_core::pick::PickOptions {
        record_origin: record_origin.unwrap_or(false),
    };
    Ok(PickOutcomeDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.cherry_pick_with(commit_id, mainline, options, events))
            .await?,
    ))
}

/// Cherry-picks (`kind` `CherryPick`) or reverts `commit_ids` (oldest first) without committing
/// (#1350): their combined change staged, HEAD unmoved.
#[tauri::command]
pub async fn apply_without_commit(
    repo_path: String,
    kind: git_core::pick::SequenceKind,
    commit_ids: Vec<String>,
    mainline: Option<u32>,
    record_origin: Option<bool>,
    state: State<'_, AppState>,
) -> Result<StagedOutcomeDto, ErrorDto> {
    let record_origin = record_origin.unwrap_or(false);
    Ok(StagedOutcomeDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.apply_without_commit(kind, commit_ids, mainline, record_origin))
            .await?,
    ))
}

#[tauri::command]
pub async fn revert_commit(
    repo_path: String,
    commit_id: String,
    mainline: Option<u32>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PickOutcomeDto, ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    Ok(PickOutcomeDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.revert_commit(commit_id, mainline, events))
            .await?,
    ))
}

/// `commit_ids` oldest-first; a conflict pauses the sequence until continue/abort.
/// `record_origin` as for `cherry_pick`, kept for Continue.
#[tauri::command]
pub async fn cherry_pick_many(
    repo_path: String,
    commit_ids: Vec<String>,
    record_origin: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<SequenceOutcomeDto, ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    let options = git_core::pick::PickOptions {
        record_origin: record_origin.unwrap_or(false),
    };
    Ok(SequenceOutcomeDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.cherry_pick_many_with(commit_ids, options, events))
            .await?,
    ))
}

/// `commit_ids` oldest-first; they are reverted newest-first.
#[tauri::command]
pub async fn revert_many(
    repo_path: String,
    commit_ids: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<SequenceOutcomeDto, ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    Ok(SequenceOutcomeDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.revert_many(commit_ids, events))
            .await?,
    ))
}

/// The step Continue commits runs the commit hooks (`no_verify`, absent: false), reported as
/// `hook-progress` events (#133).
#[tauri::command]
pub async fn continue_sequence(
    repo_path: String,
    no_verify: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<SequenceOutcomeDto, ErrorDto> {
    let (event_tx, event_rx) = std::sync::mpsc::channel();
    emit_hook_events(app, repo_path.clone(), event_rx);
    Ok(SequenceOutcomeDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.continue_sequence(no_verify.unwrap_or(false), event_tx))
            .await?,
    ))
}

#[tauri::command]
pub async fn abort_sequence(
    repo_path: String,
    confirmed: Option<ConfirmedAbortDto>,
    state: State<'_, AppState>,
) -> Result<SequenceAbortDto, ErrorDto> {
    let confirmed = confirmed.map(git_core::pick::ConfirmedAbort::from);
    Ok(SequenceAbortDto::from(
        repo_worker(&state, &repo_path)?
            .call(move |w| w.abort_sequence(confirmed))
            .await?,
    ))
}

#[tauri::command]
pub async fn reset_to_commit(
    repo_path: String,
    commit_id: String,
    mode: ResetModeDto,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    repo_worker(&state, &repo_path)?
        .call(move |w| w.reset_to_commit(commit_id, mode.into()))
        .await
}

/// `post-checkout` is reported as `hook-progress` events with `source: "Checkout"` (#185).
#[tauri::command]
pub async fn checkout_commit(
    repo_path: String,
    commit_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), ErrorDto> {
    let events = hook_event_channel(app, &repo_path);
    repo_worker(&state, &repo_path)?
        .call(move |w| w.checkout_commit(commit_id, events))
        .await
}
