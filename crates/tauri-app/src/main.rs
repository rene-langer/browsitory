#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod exit;
mod identifier_migration;
mod launch;
mod single_instance;
mod spell_check;

use tauri::Manager;

use commands::{
    abort_merge, abort_rebase, abort_sequence, accept_ssh_host_key, add_remote, amend_commit,
    apply_commit_change, apply_patch, apply_stash, apply_without_commit, background_fetch,
    branch_from_stash, cancel_clone, cancel_search, cancel_transfer, checkout_commit, cherry_pick,
    cherry_pick_many, clear_current_upstream, clear_graph_branch_selection,
    clear_graph_remote_branch_selection, clear_undo_history, clone_repo, close_repo, commit,
    commits_since, continue_sequence, count_search_matches, create_branch, create_pull_request,
    create_tag, create_worktree, delete_branch, delete_remote_branch, delete_remote_tag,
    delete_tag, delete_workspace, detect_forge_repository, discard_all_unstaged, discard_file,
    discard_hunk, discard_lines, drop_stash, export_archive, fetch_all_remotes, fetch_history,
    fetch_pull_request, fetch_remote, fold_staged_into, force_push_current_branch,
    forget_forge_token, forget_https_credential, get_app_version, get_appearance_settings,
    get_blame, get_branch_compare_range, get_change_stamp, get_commit_details, get_commit_diff,
    get_commit_files, get_commit_graph, get_commit_message, get_commit_message_settings,
    get_commit_rename_diff, get_commit_signature, get_commit_stats, get_commit_template,
    get_commit_tree, get_compare_commits, get_conflict_hunks, get_current_upstream,
    get_diff_settings, get_edit_rest, get_external_tool_settings, get_fetch_settings,
    get_file_at_commit, get_file_history, get_file_sides, get_force_push_preview, get_git_tools,
    get_graph_branch_selection, get_graph_remote_branch_selection, get_head_info,
    get_keybinding_settings, get_last_seen_version, get_line_history, get_merge_message,
    get_merge_options, get_merge_preview, get_patch, get_range_diff, get_range_files, get_reflog,
    get_remote_upstreams, get_ssh_settings, get_stash_files, get_status, get_status_with_stamp,
    get_tag_signature, get_undo_state, get_update_settings, get_working_diff,
    get_working_tree_compare_diff, get_working_tree_compare_files, has_https_credential,
    ignore_path, init_repo, init_submodule, list_branches, list_font_families, list_open_repos,
    list_pull_requests, list_recent_authors, list_recent_repos, list_reflog_refs,
    list_remote_branches, list_remotes, list_stashes, list_submodules, list_tags,
    list_untracked_folder, list_workspaces, list_worktrees, locate_commit, mark_resolved,
    open_diff_tool, open_external_url, open_in_editor, open_merge_tool, open_patch_file, open_repo,
    open_terminal, persist_open_repos, pick_repo_folder, pop_stash, preview_patch, prune_worktrees,
    pull_current_upstream, pull_rebase, push_branch, push_commit, push_current_branch, push_notes,
    push_tags, rebase_commit_part, rebase_continue, redo_last, remove_remote, remove_worktree,
    rename_branch, rename_remote, reset_to_commit, resolve_add_delete_conflict, resolve_conflict,
    resolve_whole_file, restore_file_version, restore_reflog_entry, restore_stash_file,
    reveal_in_file_manager, revert_commit, revert_many, save_file_version, save_forge_token,
    save_https_credential, save_patch_file, save_stash, save_workspace, scan_repos_in_root,
    search_commits, set_appearance_settings, set_commit_message_settings, set_current_upstream,
    set_diff_settings, set_external_tool_settings, set_fetch_settings, set_graph_branch_selection,
    set_graph_remote_branch_selection, set_keybinding_settings, set_last_seen_version,
    set_merge_options, set_pull_request_branch, set_remote_auth_mode, set_ssh_settings,
    set_update_settings, ssh_prompt, stage_file, stage_hunk, stage_lines, start_merge,
    start_rebase, stash_lines, switch_branch, undo_last, unlock_ssh_key, unstage_file,
    unstage_hunk, unstage_lines, update_remote_urls, update_submodule, update_workspace, AppState,
    CloneState,
};
// Edit the staged version of a file (#1261).
use commands::{read_staged_text, write_staged_text};
// A commit's git note (#1352).
use commands::{get_note, set_note};
// Delete branch counts the commits it would leave on no branch (#996).
use commands::count_commits_only_on_branch;
// Clean up branches and sort by date (#1318, #1317).
use commands::{add_submodule, init_all_submodules, sync_submodules, update_all_submodules};
use commands::{branch_cleanup, delete_branches, list_branch_tip_times};
// Bisect from the app (#1278).
use commands::{bisect_mark, bisect_reset, bisect_start};
// Git defaults: pull strategy, stash and switch, identity (#652, #653, #689).
use commands::{
    get_pull_strategy, get_switch_conflicts, set_identity, set_pull_strategy, stash_and_switch,
};
// Several paths as one undo step (#528).
use commands::{ignore_paths, stage_paths, unstage_paths};
// Index actions: stop tracking, ignore locally, the executable mark, batch resolution (#1394,
// #1399, #1395).
use commands::{
    exclude_paths, mark_resolved_paths, resolve_whole_files, set_executable, stop_tracking,
};
// User-defined commands (#893).
use commands::{
    cancel_user_command, check_user_command, list_user_commands, run_user_command,
    set_user_commands,
};
// The repository tab names (#625).
use commands::{list_repo_aliases, set_repo_alias};
// The operation log (#888).
use commands::list_operations;
// The picker's recent repositories: remove one, and which folders are gone (#690).
use commands::{list_missing_recent_repos, remove_recent_repo};
// Pinned recent repositories (#766).
use commands::{list_pinned_repos, pin_recent_repo, unpin_recent_repo};
// Show the window again after a failed Restart to update (#1194).
use commands::recover_from_failed_update;
// The running system's version, for the updater's minimum-system check (#1513).
use commands::get_system_version;
// The log folder for a bug report (#1491) and the page zoom (#1459).
use commands::{open_logs, set_zoom};
// Open or create .gitignore and .gitattributes (#624).
use commands::{create_root_file, get_root_files};
// Open .git/info/exclude (#1418) and forget a recorded resolution (#1420).
use commands::{forget_resolution, open_info_exclude};
// Collapse merges in the commit graph (#617).
use commands::{get_graph_collapse_merges, get_merged_commits, set_graph_collapse_merges};
// Read a patch file dropped on the window (#649).
use commands::read_patch_file;
// Watch the shown repositories for changes made outside the app (#756).
use commands::{unwatch_repo, watch_repo, WatchState};
// One identity per repository: the display path of saved paths (#230).
use commands::canonical_repo_paths;

/// Declares the desktop app's Tauri commands once: `invoke_handler` registers them, and
/// `COMMAND_NAMES` lists the same names for the transport parity check (#306), which compares it
/// with `frontend/src/ipc/generated/tauri-commands.json`.
macro_rules! commands {
    ($($name:ident),* $(,)?) => {
        fn invoke_handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
            tauri::generate_handler![$($name),*]
        }

        #[cfg(test)]
        const COMMAND_NAMES: &[&str] = &[$(stringify!($name)),*];
    };
}

commands![
    open_repo,
    canonical_repo_paths,
    clone_repo,
    cancel_clone,
    init_repo,
    close_repo,
    watch_repo,
    unwatch_repo,
    get_status,
    get_change_stamp,
    get_status_with_stamp,
    list_untracked_folder,
    get_commit_graph,
    locate_commit,
    get_merged_commits,
    get_graph_collapse_merges,
    set_graph_collapse_merges,
    get_graph_branch_selection,
    set_graph_branch_selection,
    clear_graph_branch_selection,
    get_graph_remote_branch_selection,
    set_graph_remote_branch_selection,
    clear_graph_remote_branch_selection,
    get_working_diff,
    get_commit_diff,
    get_commit_rename_diff,
    get_range_files,
    get_range_diff,
    get_working_tree_compare_files,
    get_working_tree_compare_diff,
    get_branch_compare_range,
    get_compare_commits,
    get_commit_files,
    get_commit_stats,
    get_file_history,
    get_line_history,
    search_commits,
    count_search_matches,
    cancel_search,
    get_commit_message,
    get_commit_signature,
    get_tag_signature,
    get_commit_details,
    stage_file,
    stage_hunk,
    unstage_file,
    stage_paths,
    unstage_paths,
    unstage_hunk,
    read_staged_text,
    write_staged_text,
    discard_hunk,
    stage_lines,
    unstage_lines,
    discard_lines,
    discard_file,
    discard_all_unstaged,
    apply_commit_change,
    get_patch,
    apply_patch,
    preview_patch,
    save_patch_file,
    open_patch_file,
    read_patch_file,
    ignore_path,
    ignore_paths,
    exclude_paths,
    stop_tracking,
    set_executable,
    get_diff_settings,
    set_diff_settings,
    commit,
    set_identity,
    pick_repo_folder,
    list_recent_repos,
    remove_recent_repo,
    list_missing_recent_repos,
    list_pinned_repos,
    pin_recent_repo,
    unpin_recent_repo,
    get_last_seen_version,
    set_last_seen_version,
    get_app_version,
    list_open_repos,
    persist_open_repos,
    list_repo_aliases,
    set_repo_alias,
    scan_repos_in_root,
    list_workspaces,
    save_workspace,
    update_workspace,
    delete_workspace,
    list_branches,
    create_branch,
    switch_branch,
    get_switch_conflicts,
    stash_and_switch,
    count_commits_only_on_branch,
    branch_cleanup,
    list_branch_tip_times,
    delete_branch,
    delete_branches,
    rename_branch,
    list_worktrees,
    create_worktree,
    remove_worktree,
    prune_worktrees,
    list_submodules,
    init_submodule,
    update_submodule,
    add_submodule,
    sync_submodules,
    init_all_submodules,
    update_all_submodules,
    list_reflog_refs,
    get_reflog,
    restore_reflog_entry,
    list_remotes,
    list_remote_branches,
    get_current_upstream,
    get_remote_upstreams,
    add_remote,
    rename_remote,
    update_remote_urls,
    remove_remote,
    save_https_credential,
    forget_https_credential,
    has_https_credential,
    set_remote_auth_mode,
    set_current_upstream,
    clear_current_upstream,
    list_tags,
    create_tag,
    delete_tag,
    get_note,
    set_note,
    fetch_history,
    fetch_remote,
    fetch_all_remotes,
    push_branch,
    delete_remote_branch,
    delete_remote_tag,
    cancel_transfer,
    push_current_branch,
    force_push_current_branch,
    get_force_push_preview,
    get_head_info,
    amend_commit,
    get_undo_state,
    undo_last,
    redo_last,
    clear_undo_history,
    list_operations,
    cherry_pick,
    revert_commit,
    cherry_pick_many,
    apply_without_commit,
    revert_many,
    continue_sequence,
    abort_sequence,
    reset_to_commit,
    checkout_commit,
    bisect_start,
    bisect_mark,
    bisect_reset,
    push_tags,
    push_commit,
    push_notes,
    pull_current_upstream,
    get_pull_strategy,
    set_pull_strategy,
    list_stashes,
    save_stash,
    stash_lines,
    apply_stash,
    pop_stash,
    branch_from_stash,
    get_stash_files,
    drop_stash,
    get_blame,
    start_merge,
    get_conflict_hunks,
    resolve_conflict,
    resolve_add_delete_conflict,
    abort_merge,
    get_merge_message,
    get_merge_options,
    get_merge_preview,
    set_merge_options,
    commits_since,
    start_rebase,
    pull_rebase,
    rebase_continue,
    rebase_commit_part,
    get_edit_rest,
    fold_staged_into,
    abort_rebase,
    detect_forge_repository,
    save_forge_token,
    forget_forge_token,
    list_pull_requests,
    fetch_pull_request,
    set_pull_request_branch,
    create_pull_request,
    open_external_url,
    open_in_editor,
    get_root_files,
    create_root_file,
    open_info_exclude,
    forget_resolution,
    reveal_in_file_manager,
    open_terminal,
    open_diff_tool,
    open_merge_tool,
    mark_resolved,
    resolve_whole_file,
    mark_resolved_paths,
    resolve_whole_files,
    get_external_tool_settings,
    set_external_tool_settings,
    list_user_commands,
    set_user_commands,
    check_user_command,
    run_user_command,
    cancel_user_command,
    get_git_tools,
    get_file_sides,
    get_commit_tree,
    get_file_at_commit,
    save_file_version,
    export_archive,
    restore_file_version,
    restore_stash_file,
    list_recent_authors,
    get_commit_template,
    get_commit_message_settings,
    set_commit_message_settings,
    get_fetch_settings,
    set_fetch_settings,
    get_ssh_settings,
    ssh_prompt,
    accept_ssh_host_key,
    unlock_ssh_key,
    set_ssh_settings,
    get_keybinding_settings,
    set_keybinding_settings,
    get_appearance_settings,
    set_appearance_settings,
    list_font_families,
    get_update_settings,
    set_update_settings,
    recover_from_failed_update,
    get_system_version,
    background_fetch,
    open_logs,
    set_zoom,
];

/// The size at which `browsitory.log` is renamed and a new one starts, in bytes.
const LOG_FILE_SIZE: u128 = 2_000_000;

fn main() {
    // Before any repository is opened: process-wide libgit2 settings (#840).
    git_core::repo::configure_libgit2();
    // SSH remotes use the SSH program from Preferences, if any (#1264).
    config::use_ssh_program_setting();
    // Before the updater plugin, which installs ring when no provider is installed yet (#1311).
    repo_service::pull_requests::install_crypto_provider();

    // Installed before `.run()`, so it only fires once the log plugin below has a chance to
    // set up its logger: catches a worker thread panic (see worker/mod.rs's threading model
    // notes) that would otherwise just silently stop replying to that repo's commands. Logged
    // with the thread (a worker names its repository) and a backtrace, then Rust's default hook
    // prints it to stderr as before (#1491).
    repo_service::diagnostics::install_panic_hook(true);

    let mut builder = tauri::Builder::default();
    // First of all: a second launch shows the running app's window and exits before any other
    // plugin or the setup runs (#1136).
    if let Some(single_instance) = single_instance::plugin() {
        builder = builder.plugin(single_instance);
    }
    builder
        // Then: moves the 0.3.x folders to the new identifier's names before the log plugin
        // opens its file and before the webview opens its storage (#433).
        .plugin(identifier_migration::plugin())
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                        file_name: Some("browsitory".into()),
                    }),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                ])
                .level(log::LevelFilter::Info)
                // Up to 6 files of 2 MB: enough for the sessions before a bug report, where the
                // plugin's 40 KB kept little more than a few failed commands (#1491).
                .max_file_size(LOG_FILE_SIZE)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(5))
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AppState::default())
        .manage(CloneState::default())
        .manage(launch::LaunchState::default())
        .setup(|app| {
            repo_service::diagnostics::log_startup(
                "desktop app",
                &app.package_info().version.to_string(),
            );
            identifier_migration::log_report(app.handle());
            commands::canonicalize_saved_repo_paths();
            app.manage(WatchState::new(app.handle().clone()));
            // On by default, as the setting is: a settings file that can't be read keeps it.
            let spell_check = config::get_commit_message_settings()
                .map(|settings| settings.spell_check)
                .unwrap_or(true);
            spell_check::apply(app.handle(), spell_check);
            exit::wait_for_writes_at_exit(app.handle());
            // `browsitory <path>…` and "Open with Browsitory" (#1316).
            launch::send_when_subscribed(app.handle());
            if let Ok(cwd) = std::env::current_dir() {
                launch::open_paths(
                    app.handle(),
                    launch::repository_paths(std::env::args_os(), &cwd),
                );
            }
            Ok(())
        })
        .invoke_handler(invoke_handler())
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => exit::let_running_writes_finish(app),
            // Folders dropped on the Dock icon (#1316).
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => launch::open_paths(
                app,
                urls.iter()
                    .filter_map(|url| url.to_file_path().ok())
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect(),
            ),
            _ => {}
        });
}

// Hide the developer's / CI runner's global and system git config from every test (#111).
#[cfg(test)]
test_support::hermetic_git!();

#[cfg(test)]
mod tests {
    /// Regenerate with `UPDATE_TRANSPORT_METHODS=1 cargo test -p tauri-app command_list_is_current`.
    #[test]
    fn command_list_is_current() {
        let mut unique = super::COMMAND_NAMES.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            unique.len(),
            super::COMMAND_NAMES.len(),
            "a command is listed twice"
        );
        test_support::assert_generated_file(
            &test_support::repo_root().join("frontend/src/ipc/generated/tauri-commands.json"),
            &test_support::json_name_list(super::COMMAND_NAMES),
        );
    }
}
