//! Routes the sidecar's JSON-RPC methods to their handlers (`methods!` below). The handlers
//! live in one file per feature under `dispatch/`, mirroring `crates/tauri-app/src/commands/`;
//! params types shared by several features and the hook relay stay here.

use repo_service::wire::ErrorDto;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use repo_service::wire::{hook_progress_dto, SignatureInputDto, TrailerDto};
use repo_service::worker::{HookEvent, WorkerRegistry};
use serde::Deserialize;
use serde_json::Value;

mod bisect;
mod branch;
mod compare;
mod forge;
mod graph;
mod history;
mod merge;
mod notes;
mod oplog;
mod patch;
mod rebase;
mod reflog;
mod remote;
mod repos;
mod search;
mod settings;
mod stash;
mod status;
mod submodule;
mod tag;
mod tools;
mod tree;
mod undo;
mod user_commands;
mod watch;
mod worktree;

use bisect::*;
use branch::*;
use compare::*;
use forge::*;
use graph::*;
use history::*;
use merge::*;
use notes::*;
use oplog::*;
use patch::*;
use rebase::*;
use reflog::*;
use remote::*;
pub use repos::canonicalize_saved_repo_paths;
use repos::*;
use search::*;
use settings::*;
use stash::*;
use status::*;
use submodule::*;
use tag::*;
use tools::*;
use tree::*;
use undo::*;
use user_commands::*;
use watch::*;
use worktree::*;

/// Shared, thread-safe handle to the sidecar's open repositories: one worker per repository,
/// whatever path spelling a request uses (#223, see `WorkerRegistry`).
///
/// `main.rs` runs requests off the thread that reads stdin (see its doc comment), in their
/// repository's lane or on a thread of their own, so a slow operation against one repo can never
/// block another request — including one against a *different* repo — from being read and
/// dispatched. That only holds if the registry's lock is
/// never held across a blocking call: `open_repo`/`close_repo` only update it (the registry
/// spawns a worker unlocked), and every other handler calls `worker_handle` to clone out a
/// `WorkerHandle` (a cheap channel `Sender` clone) and sends its command and blocks on the reply
/// after the lock is released — the same "clone the handle, drop the guard, then block"
/// discipline `docs/ARCHITECTURE.md` describes for `tauri-app`'s `AppState`.
pub type Repos = Arc<WorkerRegistry>;

/// Test-only hook: sleeping here before dispatch runs, gated behind two env vars production
/// callers (the VSCode extension) never set, lets `tests/protocol_roundtrip.rs` deterministically
/// simulate a slow request (e.g. a large `get_blame`/`get_commit_graph`) without constructing a
/// synthetic multi-thousand-commit repository. Inert unless both env vars are set and the target
/// method matches, so it has no effect on production behavior.
fn test_delay_before_dispatch(method: &str) {
    let Ok(target_method) = std::env::var("BROWSITORY_SIDECAR_TEST_DELAY_METHOD") else {
        return;
    };
    if target_method != method {
        return;
    }
    let Ok(millis) = std::env::var("BROWSITORY_SIDECAR_TEST_DELAY_MS") else {
        return;
    };
    if let Ok(millis) = millis.parse::<u64>() {
        std::thread::sleep(std::time::Duration::from_millis(millis));
    }
}

/// Where a request waits for its repository (#221), as the desktop app's `RepoWorker` gates
/// its commands (#181, #734).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Everything that goes through the worker's main queue (`RepoWorker::call`).
    Main,
    /// What the worker also answers while it waits for a fetch, pull or push
    /// (`RepoWorker::read`).
    Read,
}

/// How `main.rs` runs one request: in its repository's lane, or at once on a thread of its own
/// (`lane: None`: no lane, or the repository isn't open, which the handler then reports).
#[derive(Default)]
pub struct Route {
    /// The repository's registry key (one per repository, whatever its spelling) and the lane.
    pub lane: Option<(String, Lane)>,
    /// `search_commits` and `count_search_matches` (#776): the generation claimed when the
    /// request arrived, on the worker it was claimed on, so a cancel or a newer search also stops
    /// it while it waits in the lane.
    claimed_search: Option<(repo_service::worker::WorkerHandle, u64)>,
}

impl Route {
    fn claimed_search(&self) -> Option<(&repo_service::worker::WorkerHandle, u64)> {
        self.claimed_search
            .as_ref()
            .map(|(handle, generation)| (handle, *generation))
    }
}

/// Decides how a request runs, on the thread that reads stdin: cheap (a registry lookup).
pub fn route(method: &str, params: &Value, repos: &Repos) -> Route {
    let Some(lane) = lane_of(method) else {
        return Route::default();
    };
    let Some((key, handle)) = params
        .get("repoPath")
        .and_then(Value::as_str)
        .and_then(|repo_path| repos.get(repo_path))
    else {
        return Route::default();
    };
    let claimed_search = matches!(method, "search_commits" | "count_search_matches").then(|| {
        let generation = handle.claim_search_generation();
        (handle, generation)
    });
    Route {
        lane: Some((key, lane)),
        claimed_search,
    }
}

/// Declares the sidecar's methods once: `dispatch` routes them, `lane_of` names the lane each
/// waits in (`main`, `read`, or `free` for none), and `METHODS` lists the same names for the
/// transport parity check (#306), which compares it with
/// `frontend/src/ipc/generated/sidecar-methods.json`. The arms name the request's `params`,
/// `repos`, `stdout` and `route` through the idents given first (macro hygiene).
///
/// An arm names its lane, then its handler's params type first, as in
/// `read get_status(RepoPathParams, repos)`: `call_handler!` reads the request's `params` into
/// that type before calling the handler. A handler written with no arguments, as in
/// `list_recent_repos()`, ignores the request's `params`, whatever they are.
///
/// A method's lane is its desktop command's gate: `main` for `RepoWorker::call`, `read` for
/// `RepoWorker::read`, `free` for one that never waits on the worker's queue (`signal()`, the
/// log, settings) or, like `run_user_command`, runs most of its time outside it. `inline` is a
/// `free` method `main.rs` answers before it reads the next request (`runs_inline`):
/// `set_workspace_trust`, which the requests after it must see.
macro_rules! methods {
    (|$params:ident, $repos:ident, $stdout:ident, $route:ident| {
        $($name:literal => $lane:ident $handler:ident($($args:tt)*)),* $(,)?
    }) => {
        pub fn dispatch(
            method: &str,
            $params: Value,
            $repos: &Repos,
            $stdout: &Arc<Mutex<std::io::Stdout>>,
            $route: &Route,
        ) -> Result<Value, ErrorDto> {
            test_delay_before_dispatch(method);
            match method {
                $($name => call_handler!($params, $handler($($args)*)),)*
                other => Err(format!("unknown method: {other}").into()),
            }
        }

        fn lane_of(method: &str) -> Option<Lane> {
            match method {
                $($name => lane!($lane),)*
                _ => None,
            }
        }

        /// Whether `main.rs` answers `method` on the thread that reads stdin, before it reads
        /// the next request.
        pub fn runs_inline(method: &str) -> bool {
            match method {
                $($name => inline!($lane),)*
                _ => false,
            }
        }

        #[cfg(test)]
        const METHODS: &[&str] = &[$($name),*];
    };
}

/// A `methods!` arm's lane, as `lane_of` returns it.
macro_rules! lane {
    (main) => {
        Some(Lane::Main)
    };
    (read) => {
        Some(Lane::Read)
    };
    (free) => {
        None
    };
    (inline) => {
        None
    };
}

/// Whether a `methods!` arm's lane is `inline`: cheap, and answered before the next request is
/// read, so that request sees what it changed.
macro_rules! inline {
    (inline) => {
        true
    };
    ($lane:ident) => {
        false
    };
}

/// One `methods!` arm. The params are read with `serde_json::from_value`, and a failure answers
/// with its `to_string()`. That text is the wire error (pinned by
/// `tests/wire/dispatch-responses.txt` and `tests/params_errors.rs`). It names the params struct
/// (`invalid type: null, expected struct RepoPathParams`), so renaming one changes the wire.
macro_rules! call_handler {
    ($params:ident, $handler:ident()) => {
        $handler()
    };
    ($params:ident, $handler:ident($params_type:ty $(, $arg:ident)*)) => {
        $handler(
            serde_json::from_value::<$params_type>($params).map_err(ErrorDto::from_error)?
            $(, $arg)*
        )
    };
}

methods!(|params, repos, stdout, route| {
    "open_repo" => free open_repo(OpenRepoParams, repos),
    "canonical_repo_paths" => free canonical_repo_paths(CanonicalRepoPathsParams),
    "close_repo" => free close_repo(RepoPathParams, repos),
    "set_workspace_trust" => inline set_workspace_trust(SetWorkspaceTrustParams, repos),
    "watch_repo" => free watch_repo(RepoPathParams, stdout),
    "unwatch_repo" => free unwatch_repo(RepoPathParams),
    "get_status" => read get_status(RepoPathParams, repos),
    "get_change_stamp" => read get_change_stamp(RepoPathParams, repos),
    "get_status_with_stamp" => read get_status_with_stamp(RepoPathParams, repos),
    "list_untracked_folder" => read list_untracked_folder(RepoFilePathParams, repos),
    "get_commit_graph" => read get_commit_graph(GetCommitGraphParams, repos),
    "locate_commit" => read locate_commit(LocateCommitParams, repos),
    "get_merged_commits" => read get_merged_commits(GetMergedCommitsParams, repos),
    "get_graph_collapse_merges" => free get_graph_collapse_merges(RepoPathParams),
    "set_graph_collapse_merges" => free set_graph_collapse_merges(SetGraphCollapseMergesParams),
    "get_working_diff" => read get_working_diff(GetWorkingDiffParams, repos),
    "get_commit_diff" => read get_commit_diff(GetCommitDiffParams, repos),
    "get_file_history" => read get_file_history(GetFileHistoryParams, repos),
    "get_line_history" => read get_line_history(GetLineHistoryParams, repos),
    "search_commits" => read search_commits(SearchCommitsParams, repos, route),
    "count_search_matches" => read count_search_matches(SearchCommitsParams, repos, route),
    "cancel_search" => free cancel_search(RepoPathParams, repos),
    "get_commit_rename_diff" => read get_commit_rename_diff(GetCommitRenameDiffParams, repos),
    "get_range_files" => read get_range_files(GetRangeFilesParams, repos),
    "get_range_diff" => read get_range_diff(GetRangeDiffParams, repos),
    "get_working_tree_compare_files" => read get_working_tree_compare_files(GetCommitFilesParams, repos),
    "get_working_tree_compare_diff" => read get_working_tree_compare_diff(
        GetWorkingTreeCompareDiffParams, repos
    ),
    "get_branch_compare_range" => read get_branch_compare_range(GetBranchCompareRangeParams, repos),
    "get_compare_commits" => read get_compare_commits(GetCompareCommitsParams, repos),
    "list_recent_repos" => free list_recent_repos(),
    "remove_recent_repo" => free remove_recent_repo(RemoveRecentRepoParams),
    "list_missing_recent_repos" => free list_missing_recent_repos(),
    "list_pinned_repos" => free list_pinned_repos(),
    "pin_recent_repo" => free pin_recent_repo(PinRecentRepoParams),
    "unpin_recent_repo" => free unpin_recent_repo(PinRecentRepoParams),
    "list_repo_aliases" => free list_repo_aliases(),
    "set_repo_alias" => free set_repo_alias(SetRepoAliasParams),
    "scan_repos_in_root" => free scan_repos_in_root(ScanReposInRootParams),
    "list_workspaces" => free list_workspaces_handler(),
    "save_workspace" => free save_workspace(SaveWorkspaceParams),
    "update_workspace" => free update_workspace(UpdateWorkspaceParams),
    "delete_workspace" => free delete_workspace(DeleteWorkspaceParams),
    "get_graph_branch_selection" => free get_graph_branch_selection(RepoPathParams),
    "set_graph_branch_selection" => free set_graph_branch_selection(SetGraphBranchSelectionParams),
    "clear_graph_branch_selection" => free clear_graph_branch_selection(RepoPathParams),
    "get_diff_settings" => free get_diff_settings(),
    "set_diff_settings" => free set_diff_settings(SetDiffSettingsParams),
    "get_external_tool_settings" => free get_external_tool_settings(),
    "set_external_tool_settings" => free set_external_tool_settings(SetExternalToolSettingsParams),
    "list_user_commands" => free list_user_commands(ListUserCommandsParams),
    "set_user_commands" => free set_user_commands(SetUserCommandsParams),
    "check_user_command" => free check_user_command(CheckUserCommandParams),
    "run_user_command" => free run_user_command(RunUserCommandParams, repos),
    "cancel_user_command" => free cancel_user_command(CancelUserCommandParams),
    "get_git_tools" => read get_git_tools(RepoPathParams, repos),
    "get_file_sides" => read get_file_sides(FileSidesParams, repos),
    "get_commit_tree" => read get_commit_tree(GetCommitTreeParams, repos),
    "get_file_at_commit" => read get_file_at_commit(CommitFileParams, repos),
    "restore_file_version" => main restore_file_version(CommitFileParams, repos),
    "restore_stash_file" => main restore_stash_file(RestoreStashFileParams, repos),
    "write_file_version" => read write_file_version(WriteFileVersionParams, repos),
    "write_archive" => free write_archive(WriteArchiveParams, repos, stdout),
    "list_recent_authors" => read list_recent_authors(RepoPathParams, repos),
    "get_commit_template" => read get_commit_template(RepoPathParams, repos),
    "get_commit_message_settings" => free get_commit_message_settings(),
    "set_commit_message_settings" => free set_commit_message_settings(SetCommitMessageSettingsParams),
    "get_fetch_settings" => free get_fetch_settings(),
    "set_fetch_settings" => free set_fetch_settings(SetFetchSettingsParams),
    "get_ssh_settings" => free get_ssh_settings(),
    "set_ssh_settings" => free set_ssh_settings(SetSshSettingsParams),
    "ssh_prompt" => free ssh_prompt(),
    "accept_ssh_host_key" => free accept_ssh_host_key(AcceptSshHostKeyParams),
    "unlock_ssh_key" => free unlock_ssh_key(UnlockSshKeyParams),
    "get_keybinding_settings" => free get_keybinding_settings(),
    "set_keybinding_settings" => free set_keybinding_settings(SetKeybindingSettingsParams),
    "get_appearance_settings" => free get_appearance_settings(),
    "set_appearance_settings" => free set_appearance_settings(SetAppearanceSettingsParams),
    "list_font_families" => free list_font_families(),
    "get_update_settings" => free get_update_settings(),
    "set_update_settings" => free set_update_settings(SetUpdateSettingsParams),
    "mark_resolved" => main mark_resolved(MarkResolvedParams, repos),
    "resolve_whole_file" => main resolve_whole_file(ResolveWholeFileParams, repos),
    "resolve_whole_files" => main resolve_whole_files(ResolveWholeFilesParams, repos),
    "mark_resolved_paths" => main mark_resolved_paths(MarkResolvedPathsParams, repos),
    "read_file_version" => read read_file_version(ReadFileVersionParams, repos),
    "repo_workdir" => free repo_workdir(RepoPathParams, repos),
    "check_merge_target" => read check_merge_target(RepoFileParams, repos),
    "get_root_files" => free get_root_files(RepoPathParams, repos),
    "create_root_file" => main create_root_file(CreateRootFileParams, repos),
    "info_exclude_file" => main info_exclude_file(RepoPathParams, repos),
    "forget_resolution" => main forget_resolution(RepoFileParams, repos),
    "get_graph_remote_branch_selection" => free get_graph_remote_branch_selection(RepoPathParams),
    "set_graph_remote_branch_selection" => free set_graph_remote_branch_selection(
        SetGraphRemoteBranchSelectionParams
    ),
    "clear_graph_remote_branch_selection" => free clear_graph_remote_branch_selection(RepoPathParams),
    "get_commit_files" => read get_commit_files(GetCommitFilesParams, repos),
    "get_commit_stats" => read get_commit_stats(GetCommitStatsParams, repos),
    "get_commit_message" => read get_commit_message(GetCommitFilesParams, repos),
    "get_commit_signature" => read get_commit_signature(GetCommitFilesParams, repos),
    "get_tag_signature" => read get_tag_signature(GetTagSignatureParams, repos),
    "get_commit_details" => read get_commit_details(GetCommitFilesParams, repos),
    "stage_file" => main stage_file(RepoFilePathParams, repos),
    "unstage_file" => main unstage_file(RepoFilePathParams, repos),
    "stage_paths" => main stage_paths(RepoPathsParams, repos),
    "unstage_paths" => main unstage_paths(RepoPathsParams, repos),
    "stage_hunk" => main stage_hunk(HunkParams, repos),
    "unstage_hunk" => main unstage_hunk(HunkParams, repos),
    "discard_hunk" => main discard_hunk(HunkParams, repos),
    "read_staged_text" => read read_staged_text(RepoFilePathParams, repos),
    "write_staged_text" => main write_staged_text(WriteStagedTextParams, repos),
    "stage_lines" => main stage_lines(LinesParams, repos),
    "unstage_lines" => main unstage_lines(LinesParams, repos),
    "discard_lines" => main discard_lines(LinesParams, repos),
    "discard_file" => main discard_file(RepoFilePathParams, repos),
    "discard_all_unstaged" => main discard_all_unstaged(DiscardAllParams, repos),
    "apply_commit_change" => main apply_commit_change(ApplyCommitChangeParams, repos),
    "get_patch" => read get_patch(GetPatchParams, repos),
    "apply_patch" => main apply_patch(ApplyPatchParams, repos, stdout),
    "preview_patch" => read preview_patch(PreviewPatchParams, repos),
    "ignore_path" => main ignore_path(IgnorePathParams, repos),
    "ignore_paths" => main ignore_paths(IgnorePathsParams, repos),
    "exclude_paths" => main exclude_paths(IgnorePathsParams, repos),
    "stop_tracking" => main stop_tracking(StopTrackingParams, repos),
    "set_executable" => main set_executable(SetExecutableParams, repos),
    "commit" => main commit(CommitMessageParams, repos, stdout),
    "set_identity" => main set_identity(SetIdentityParams, repos),
    "list_branches" => read list_branches(RepoPathParams, repos),
    "create_branch" => main create_branch(CreateBranchParams, repos),
    "switch_branch" => main switch_branch(SwitchBranchParams, repos, stdout),
    "get_switch_conflicts" => read get_switch_conflicts(SwitchBranchParams, repos),
    "count_commits_only_on_branch" => read count_commits_only_on_branch(SwitchBranchParams, repos),
    "branch_cleanup" => read branch_cleanup(BranchCleanupParams, repos),
    "list_branch_tip_times" => read list_branch_tip_times(RepoPathParams, repos),
    "stash_and_switch" => main stash_and_switch(StashAndSwitchParams, repos, stdout),
    "delete_branch" => main delete_branch(DeleteBranchParams, repos),
    "delete_branches" => main delete_branches(DeleteBranchesParams, repos),
    "rename_branch" => main rename_branch(RenameBranchParams, repos),
    "list_worktrees" => read list_worktrees(RepoPathParams, repos),
    "create_worktree" => main create_worktree(CreateWorktreeParams, repos, stdout),
    "remove_worktree" => main remove_worktree(WorktreeNameParams, repos),
    "prune_worktrees" => main prune_worktrees(RepoPathParams, repos),
    "list_submodules" => read list_submodules(RepoPathParams, repos),
    "init_submodule" => main init_submodule(RepoFilePathParams, repos),
    "update_submodule" => main update_submodule(UpdateSubmoduleParams, repos),
    "add_submodule" => main add_submodule(AddSubmoduleParams, repos),
    "sync_submodules" => main sync_submodules(AllSubmodulesParams, repos),
    "init_all_submodules" => main init_all_submodules(AllSubmodulesParams, repos),
    "update_all_submodules" => main update_all_submodules(AllSubmodulesParams, repos),
    "list_reflog_refs" => read list_reflog_refs(RepoPathParams, repos),
    "get_reflog" => read get_reflog(GetReflogParams, repos),
    "restore_reflog_entry" => main restore_reflog_entry(RestoreReflogEntryParams, repos),
    "list_remotes" => read list_remotes(RepoPathParams, repos),
    "list_remote_branches" => read list_remote_branches(RemoteNameParams, repos),
    "get_current_upstream" => read get_current_upstream(RepoPathParams, repos),
    "get_remote_upstreams" => read get_remote_upstreams(GetRemoteUpstreamsParams, repos),
    "add_remote" => main add_remote(AddRemoteParams, repos),
    "rename_remote" => main rename_remote(RenameRemoteParams, repos),
    "update_remote_urls" => main update_remote_urls(UpdateRemoteUrlsParams, repos),
    "remove_remote" => main remove_remote(RemoveRemoteParams, repos),
    "save_https_credential" => main save_https_credential(SaveHttpsCredentialParams, repos),
    "forget_https_credential" => main forget_https_credential(RemoteNameParams, repos),
    "has_https_credential" => main has_https_credential(RemoteNameParams, repos),
    "set_remote_auth_mode" => main set_remote_auth_mode(SetRemoteAuthModeParams, repos),
    "set_current_upstream" => main set_current_upstream(SetCurrentUpstreamParams, repos),
    "clear_current_upstream" => main clear_current_upstream(RepoPathParams, repos),
    "list_tags" => read list_tags(RepoPathParams, repos),
    "create_tag" => main create_tag(CreateTagParams, repos),
    "delete_tag" => main delete_tag(DeleteTagParams, repos),
    "get_note" => read get_note(GetCommitFilesParams, repos),
    "set_note" => main set_note(SetNoteParams, repos),
    "fetch_remote" => main fetch_remote(FetchRemoteParams, repos, stdout),
    "fetch_history" => main fetch_history(FetchHistoryParams, repos, stdout),
    "cancel_transfer" => free cancel_transfer(CancelTransferParams, repos),
    "push_current_branch" => main push_current_branch(PushParams, repos, stdout),
    "force_push_current_branch" => main force_push_current_branch(ForcePushParams, repos, stdout),
    "get_head_info" => read get_head_info(RepoPathParams, repos),
    "amend_commit" => main amend_commit(CommitMessageParams, repos, stdout),
    "get_undo_state" => read get_undo_state(RepoPathParams, repos),
    "undo_last" => main undo_last(undo::UndoParams, repos),
    "redo_last" => main redo_last(RepoPathParams, repos),
    "clear_undo_history" => main clear_undo_history(RepoPathParams, repos),
    "list_operations" => free list_operations(ListOperationsParams, repos, stdout),
    "cherry_pick" => main cherry_pick(PickParams, repos, stdout),
    "revert_commit" => main revert_commit(PickParams, repos, stdout),
    "cherry_pick_many" => main cherry_pick_many(CommitIdsParams, repos, stdout),
    "apply_without_commit" => main apply_without_commit(ApplyWithoutCommitParams, repos),
    "revert_many" => main revert_many(CommitIdsParams, repos, stdout),
    "continue_sequence" => main continue_sequence(ContinueSequenceParams, repos, stdout),
    "abort_sequence" => main abort_sequence(AbortSequenceParams, repos),
    "reset_to_commit" => main reset_to_commit(ResetParams, repos),
    "checkout_commit" => main checkout_commit(CommitIdParams, repos, stdout),
    "bisect_start" => main bisect_start(BisectStartParams, repos, stdout),
    "bisect_mark" => main bisect_mark(BisectMarkParams, repos, stdout),
    "bisect_reset" => main bisect_reset(RepoPathParams, repos, stdout),
    "push_tags" => main push_tags(PushTagsParams, repos, stdout),
    "push_commit" => main push_commit(PushCommitParams, repos, stdout),
    "push_notes" => main push_notes(PushNotesParams, repos, stdout),
    "fetch_all_remotes" => main fetch_all_remotes(FetchAllRemotesParams, repos, stdout),
    "background_fetch" => main background_fetch(BackgroundFetchParams, repos, stdout),
    "push_branch" => main push_branch(PushBranchParams, repos, stdout),
    "delete_remote_branch" => main delete_remote_branch(DeleteRemoteBranchParams, repos, stdout),
    "delete_remote_tag" => main delete_remote_tag(DeleteRemoteTagParams, repos, stdout),
    "pull_current_upstream" => main pull_current_upstream(RepoPathParams, repos, stdout),
    "get_pull_strategy" => read get_pull_strategy(RepoPathParams, repos),
    "set_pull_strategy" => free set_pull_strategy(SetPullStrategyParams),
    "list_stashes" => read list_stashes(RepoPathParams, repos),
    "save_stash" => main save_stash(SaveStashParams, repos),
    "stash_lines" => main stash_lines(StashLinesParams, repos),
    "apply_stash" => main apply_stash(StashApplyParams, repos),
    "pop_stash" => main pop_stash(StashApplyParams, repos),
    "branch_from_stash" => main branch_from_stash(BranchFromStashParams, repos),
    "get_stash_files" => read get_stash_files(StashFilesParams, repos),
    "drop_stash" => main drop_stash(StashIndexParams, repos),
    "get_blame" => read get_blame(GetBlameParams, repos),
    "start_merge" => main start_merge(StartMergeParams, repos, stdout),
    "get_merge_options" => read get_merge_options(RepoPathParams, repos),
    "get_merge_preview" => read get_merge_preview(MergePreviewParams, repos),
    "get_force_push_preview" => read get_force_push_preview(ForcePushPreviewParams, repos),
    "set_merge_options" => free set_merge_options(SetMergeOptionsParams),
    "get_conflict_hunks" => read get_conflict_hunks(RepoFilePathParams, repos),
    "resolve_conflict" => main resolve_conflict(ResolveConflictParams, repos),
    "abort_merge" => main abort_merge(RepoPathParams, repos),
    "get_merge_message" => read get_merge_message(RepoPathParams, repos),
    "resolve_add_delete_conflict" => main resolve_add_delete_conflict(
        ResolveAddDeleteConflictParams, repos
    ),
    "commits_since" => read commits_since(CommitsSinceParams, repos),
    "start_rebase" => main start_rebase(StartRebaseParams, repos, stdout),
    "pull_rebase" => main pull_rebase(PullRebaseParams, repos, stdout),
    "rebase_continue" => main rebase_continue(RebaseContinueParams, repos, stdout),
    "rebase_commit_part" => main rebase_commit_part(CommitPartParams, repos, stdout),
    "get_edit_rest" => main get_edit_rest(RepoPathParams, repos),
    "fold_staged_into" => main fold_staged_into(FoldStagedParams, repos, stdout),
    "abort_rebase" => main abort_rebase(RepoPathParams, repos),
    "detect_forge_repository" => read detect_forge_repository(RepoPathParams, repos),
    "save_forge_token" => main save_forge_token(ForgeTokenParams, repos),
    "forget_forge_token" => main forget_forge_token(ForgetForgeTokenParams, repos),
    "list_pull_requests" => main list_pull_requests(ListPullRequestsParams, repos),
    "create_pull_request" => main create_pull_request(CreatePullRequestParams, repos),
    "fetch_pull_request" => main fetch_pull_request(FetchPullRequestParams, repos, stdout),
    "set_pull_request_branch" => main set_pull_request_branch(SetPullRequestBranchParams, repos),
});

/// Locks `repos` only long enough to clone out a `WorkerHandle` (a cheap channel `Sender`
/// clone), then drops the guard before returning. `repo_path` is a spelling `open_repo` was
/// called with; any open spelling of a repository reaches its one worker. Callers always send their command and block
/// on its reply *after* this function has returned, i.e. with the map lock already released —
/// that's what lets one repo's slow operation run without blocking access to any other repo's
/// entry in this map.
fn worker_handle(
    repos: &Repos,
    repo_path: &str,
) -> Result<repo_service::worker::WorkerHandle, String> {
    repos
        .get(repo_path)
        .map(|(_, handle)| handle)
        .ok_or_else(|| format!("repo not open: {repo_path}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoPathParams {
    repo_path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetCommitFilesParams {
    repo_path: String,
    commit_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetTagSignatureParams {
    repo_path: String,
    tag_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoFilePathParams {
    repo_path: String,
    path: String,
}

/// `commit` / `amend_commit` params; `noVerify` (skip `pre-commit` and `commit-msg`) defaults
/// to `false`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitMessageParams {
    repo_path: String,
    message: String,
    #[serde(default)]
    no_verify: bool,
    /// Appended before the hooks run; absent means none.
    #[serde(default)]
    trailers: Vec<TrailerDto>,
    /// `amend_commit` only: replaces HEAD's author name and email.
    #[serde(default)]
    author: Option<SignatureInputDto>,
    /// `amend_commit` only: Reword… on HEAD (#981), the message only.
    #[serde(default)]
    message_only: bool,
    /// The committer's `Signed-off-by` after the trailers (#1299); not with `message_only`.
    #[serde(default)]
    sign_off: bool,
    /// `commit` only: stage every tracked change first, as `git commit -a` (#1349).
    #[serde(default)]
    all: bool,
    /// `commit` only: commit HEAD's tree unchanged, as `git commit --allow-empty` (#1349).
    #[serde(default)]
    allow_empty: bool,
}

/// A hook event channel relayed as `hookProgress` notifications for `repo_path`.
fn hook_relay<W: std::io::Write + Send + 'static>(
    repo_path: &str,
    out: &Arc<Mutex<W>>,
) -> mpsc::Sender<HookEvent> {
    let (event_tx, event_rx) = mpsc::channel();
    spawn_hook_relay(repo_path.to_string(), event_rx, Arc::clone(out));
    event_tx
}

/// Writes each hook event as a `hookProgress` notification; same framing and shutdown as
/// `spawn_progress_relay`.
fn spawn_hook_relay<W: std::io::Write + Send + 'static>(
    repo_path: String,
    event_rx: mpsc::Receiver<HookEvent>,
    out: Arc<Mutex<W>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for event in event_rx {
            let notification = serde_json::json!({
                "jsonrpc": "2.0",
                "method": "hookProgress",
                "params": hook_progress_dto(&repo_path, event),
            });
            let Ok(line) = serde_json::to_string(&notification) else {
                continue;
            };
            let mut out = out.lock().unwrap_or_else(|error| error.into_inner());
            if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                return;
            }
        }
    })
}

#[cfg(test)]
mod wire_snapshots;

#[cfg(test)]
mod tests;
