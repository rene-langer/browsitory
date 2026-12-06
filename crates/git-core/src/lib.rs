pub mod ahead_behind;
pub mod archive;
mod autostash;
pub mod bisect;
pub mod blame;
pub mod branch;
pub mod change_stamp;
pub mod clone;
pub mod commit;
pub mod commit_details;
pub mod commit_stats;
mod config_section;
pub mod diff;
mod external_filter;
mod file_folder;
pub mod fold;
pub mod forge;
pub mod graph;
mod hardlink;
pub mod held_lock;
pub mod history;
pub mod hooks;
mod index_marks;
mod index_refresh;
pub mod launch;
pub mod line_history;
mod line_patch;
pub mod locate;
mod mailmap;
pub mod merge;
mod merge_driver;
mod message_text;
mod network;
pub mod os_error;
mod outside_cone;
mod partial_checkout;
pub mod patch;
mod patch_mail;
pub mod pick;
pub mod process;
pub mod pull_rebase;
mod reach;
pub mod rebase;
pub mod rebase_file;
pub mod reflog;
pub mod remote;
pub mod repo;
pub mod reset;
pub mod root_file;
pub mod search;
pub mod sequence_file;
pub mod signing;
#[doc(hidden)]
pub mod sparse;
pub mod ssh_program;
pub mod stage;
pub mod stash;
pub mod status;
pub mod submodule;
pub mod tools;
pub mod tree;
pub mod undo;
mod untracked;
pub mod user_command;
mod valueless_setting;
mod wildmatch;
pub mod worktree;
pub(crate) mod worktree_guard;
pub use external_filter::ExternalFilter;
pub use file_folder::FileFolderConflict;
pub use valueless_setting::ValuelessSetting;
pub use worktree_guard::{
    CaseCollision, CaseConfigUnreadable, CasePair, CasePairBroughtIn, HeldDuring, HeldOpen,
    LinkedFolder,
};

// Hide the developer's / CI runner's global and system git config from every test (#111).
#[cfg(test)]
test_support::hermetic_git!();
