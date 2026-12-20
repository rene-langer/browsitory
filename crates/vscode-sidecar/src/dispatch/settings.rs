use repo_service::wire::ErrorDto;
use repo_service::wire::{
    AppearanceSettingsDto, CommitMessageSettingsDto, DiffSettingsDto, FetchSettingsDto,
    FontFamilyDto, KeybindingSettingsDto, SshPromptDto, SshSettingsDto, UpdateSettingsDto,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub(super) struct SetDiffSettingsParams {
    settings: DiffSettingsDto,
}

pub(super) fn get_diff_settings() -> Result<Value, ErrorDto> {
    let settings = config::get_diff_settings().map_err(ErrorDto::from_error)?;
    serde_json::to_value(DiffSettingsDto::from(settings)).map_err(ErrorDto::from_error)
}

pub(super) fn set_diff_settings(params: SetDiffSettingsParams) -> Result<Value, ErrorDto> {
    config::set_diff_settings(&params.settings.into()).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct SetCommitMessageSettingsParams {
    settings: CommitMessageSettingsDto,
}

pub(super) fn get_commit_message_settings() -> Result<Value, ErrorDto> {
    let settings = config::get_commit_message_settings().map_err(ErrorDto::from_error)?;
    serde_json::to_value(CommitMessageSettingsDto::from(settings)).map_err(ErrorDto::from_error)
}

pub(super) fn set_commit_message_settings(
    params: SetCommitMessageSettingsParams,
) -> Result<Value, ErrorDto> {
    config::set_commit_message_settings(&params.settings.into()).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct SetFetchSettingsParams {
    settings: FetchSettingsDto,
}

pub(super) fn get_fetch_settings() -> Result<Value, ErrorDto> {
    let settings = config::get_fetch_settings().map_err(ErrorDto::from_error)?;
    serde_json::to_value(FetchSettingsDto::from(settings)).map_err(ErrorDto::from_error)
}

pub(super) fn set_fetch_settings(params: SetFetchSettingsParams) -> Result<Value, ErrorDto> {
    config::set_fetch_settings(&params.settings.into()).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct SetSshSettingsParams {
    settings: SshSettingsDto,
}

pub(super) fn get_ssh_settings() -> Result<Value, ErrorDto> {
    let settings = config::get_ssh_settings().map_err(ErrorDto::from_error)?;
    serde_json::to_value(SshSettingsDto::from(settings)).map_err(ErrorDto::from_error)
}

/// Saves the SSH program (#1264) only when it names a program that exists.
pub(super) fn set_ssh_settings(params: SetSshSettingsParams) -> Result<Value, ErrorDto> {
    git_core::ssh_program::check_ssh_program(params.settings.program.as_deref())?;
    config::set_ssh_settings(&params.settings.into()).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

/// What the built-in SSH transport's last failed connection needs answered (#1467).
pub(super) fn ssh_prompt() -> Result<Value, ErrorDto> {
    let prompt = git_core::ssh_keys::latest_prompt().map(SshPromptDto::from);
    serde_json::to_value(prompt).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AcceptSshHostKeyParams {
    host: String,
    port: u16,
    fingerprint: String,
}

/// Adds the unknown host key shown with `fingerprint` to `~/.ssh/known_hosts`.
pub(super) fn accept_ssh_host_key(params: AcceptSshHostKeyParams) -> Result<Value, ErrorDto> {
    git_core::ssh_keys::accept_host_key(&params.host, params.port, &params.fingerprint)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct UnlockSshKeyParams {
    key: String,
    passphrase: String,
}

/// The passphrase of the key file `key`, for its next connection only: never stored.
pub(super) fn unlock_ssh_key(params: UnlockSshKeyParams) -> Result<Value, ErrorDto> {
    git_core::ssh_keys::give_passphrase(std::path::Path::new(&params.key), &params.passphrase);
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct SetKeybindingSettingsParams {
    settings: KeybindingSettingsDto,
}

/// The `[keybindings]` table (#898). The webview in VS Code never asks: VS Code's own
/// keybindings apply there (#900). Answered like the desktop app, so the transports stay alike.
pub(super) fn get_keybinding_settings() -> Result<Value, ErrorDto> {
    let settings = config::get_keybinding_settings().map_err(ErrorDto::from_error)?;
    serde_json::to_value(KeybindingSettingsDto::from(settings)).map_err(ErrorDto::from_error)
}

pub(super) fn set_keybinding_settings(
    params: SetKeybindingSettingsParams,
) -> Result<Value, ErrorDto> {
    config::set_keybinding_settings(&params.settings.into()).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct SetAppearanceSettingsParams {
    settings: AppearanceSettingsDto,
}

pub(super) fn get_appearance_settings() -> Result<Value, ErrorDto> {
    let settings = config::get_appearance_settings().map_err(ErrorDto::from_error)?;
    serde_json::to_value(AppearanceSettingsDto::from(settings)).map_err(ErrorDto::from_error)
}

pub(super) fn set_appearance_settings(
    params: SetAppearanceSettingsParams,
) -> Result<Value, ErrorDto> {
    config::set_appearance_settings(&params.settings.into()).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}

/// The installed font families for the code font suggestions (#858).
pub(super) fn list_font_families() -> Result<Value, ErrorDto> {
    let families: Vec<FontFamilyDto> = repo_service::fonts::installed_font_families()
        .into_iter()
        .map(FontFamilyDto::from)
        .collect();
    serde_json::to_value(families).map_err(ErrorDto::from_error)
}

#[derive(Deserialize)]
pub(super) struct SetUpdateSettingsParams {
    settings: UpdateSettingsDto,
}

pub(super) fn get_update_settings() -> Result<Value, ErrorDto> {
    let settings = config::get_update_settings().map_err(ErrorDto::from_error)?;
    serde_json::to_value(UpdateSettingsDto::from(settings)).map_err(ErrorDto::from_error)
}

pub(super) fn set_update_settings(params: SetUpdateSettingsParams) -> Result<Value, ErrorDto> {
    config::set_update_settings(&params.settings.into()).map_err(ErrorDto::from_error)?;
    Ok(Value::Null)
}
