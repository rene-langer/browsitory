//! Transport-agnostic git service layer: per-repo worker threads, credential storage,
//! forge (GitHub/Bitbucket) pull-request API access, and the wire DTOs (`wire`). Shared by every
//! `RepoClient` transport: the Tauri desktop app and the VSCode extension's JSON-RPC sidecar. See
//! `docs/superpowers/specs/2026-08-30-vscode-extension-design.md`.

// Warnings go through `log` (#1491), which the hosts write to their log; stderr reaches no log
// file in the desktop app.
#![cfg_attr(not(test), deny(clippy::print_stderr))]

pub mod base64;
pub mod clone;
pub mod credentials;
pub mod diagnostics;
pub mod fonts;
pub mod lfs;
pub mod oplog;
mod progress_throttle;
pub mod pull_requests;
pub mod user_commands;
pub mod watch;
pub mod wire;
pub mod worker;

// Hide the developer's / CI runner's global and system git config from every test (#111). The
// submodule tests clone from local paths, which needs `protocol.file.allow=always`.
#[cfg(test)]
test_support::hermetic_git!(allow_file_transport);
