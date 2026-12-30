// Warnings go through `log` (#1491), which the hosts write to their log; stderr reaches no log
// file in the desktop app.
#![cfg_attr(not(test), deny(clippy::print_stderr))]

pub mod ahead_behind;
pub mod archive;
mod autostash;
pub mod before_checkout;
pub mod bisect;
pub mod blame;
pub mod branch;
mod branch_tracking;
pub mod change_stamp;
pub mod clone;
pub mod commit;
pub mod commit_details;
pub mod commit_stats;
pub mod compare_commits;
mod config_section;
mod credential_helper;
pub mod diff;
mod external_filter;
mod file_folder;
mod filter_driver;
pub mod fold;
pub mod force_push;
pub mod forge;
mod git_date;
pub mod graph;
mod hardlink;
pub mod held_lock;
pub mod history;
mod hook_config;
pub mod hooks;
pub mod identity;
pub mod index_actions;
mod index_marks;
mod index_refresh;
mod kept_submodules;
pub mod launch;
pub mod lfs;
pub mod line_history;
mod line_patch;
pub mod locate;
mod mailmap;
pub mod maintenance;
pub mod merge;
mod merge_driver;
mod merge_msg;
mod message_text;
mod network;
pub mod notes;
mod orig_head;
pub mod os_error;
mod outside_cone;
mod partial_checkout;
pub mod partial_clone;
pub mod patch;
mod patch_mail;
pub mod pick;
pub mod process;
pub mod pull_rebase;
pub mod push_submodules;
mod raw_path;
mod reach;
pub mod rebase;
pub mod rebase_file;
pub mod reflog;
pub mod remote;
mod remote_cache;
mod remote_url_includes;
pub mod repo;
pub mod repo_format;
pub mod rerere;
pub mod reset;
pub mod resolve_batch;
pub mod root_file;
pub mod search;
pub mod sequence_file;
pub mod signing;
#[doc(hidden)]
pub mod sparse;
pub mod ssh_config;
mod ssh_exec;
pub mod ssh_keys;
pub mod ssh_known_hosts;
pub mod ssh_program;
pub mod stage;
mod staged_changes;
pub mod stash;
pub mod status;
pub mod submodule;
mod submodule_recurse;
mod submodule_transport;
mod submodule_update_mode;
mod tag_sort;
pub mod tools;
pub mod tree;
pub mod undo;
mod untracked;
pub mod user_command;
mod valueless_setting;
pub mod web_link;
mod wildmatch;
pub mod worktree;
pub(crate) mod worktree_guard;
pub use external_filter::{set_filter_drivers_allowed, ExternalFilter};
pub use file_folder::FileFolderConflict;
pub use valueless_setting::ValuelessSetting;
pub use worktree_guard::{
    CaseCollision, CaseConfigUnreadable, CasePair, CasePairBroughtIn, HeldDuring, HeldOpen,
    LinkedFolder,
};

// Hide the developer's / CI runner's global and system git config from every test (#111). The
// submodule tests clone from local paths, which needs `protocol.file.allow=always`.
#[cfg(test)]
test_support::hermetic_git!(allow_file_transport);
