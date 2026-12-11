//! git's automatic maintenance after the commands git runs it after (#1438): git 2.56 runs
//! `git maintenance run --auto` after `commit` (an amend and a merge's commit included), `fetch`
//! (also one that brings nothing, and the fetch of a pull, whatever the pull does next), a merge
//! that fast-forwards and `am`; not after a cherry-pick, a revert, a rebase, a stash, a reset or
//! a command that failed. The worker starts it once the command answered, on a thread of its own
//! that waits for it, so it never holds up the worker or fails a command. Without git nothing
//! runs and the log says so once.

use std::sync::Once;

use crate::oplog::OperationOutcome;

use super::Command;

/// When git's maintenance follows a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum After {
    Never,
    /// When the command went through (a pull that stopped at diverged branches did fetch).
    Success,
    /// When the merge fast-forwarded: a merge commit is made by the commit that concludes it.
    FastForward,
}

pub(super) fn after(command: &Command) -> After {
    match command {
        Command::Commit { .. }
        | Command::AmendCommit { .. }
        | Command::FetchRemote { .. }
        | Command::FetchAllRemotes { .. }
        | Command::FetchPullRequest { .. }
        | Command::PullCurrentUpstream { .. }
        | Command::ApplyPatch {
            how: git_core::patch::PatchApply::Commits,
            ..
        } => After::Success,
        Command::StartMerge { .. } => After::FastForward,
        _ => After::Never,
    }
}

/// Whether maintenance follows a command `after` says this of, which ended with `outcome` (`None`
/// for a command the operation log leaves out) and, for a merge, `fast_forwarded`.
pub(super) fn due(after: After, outcome: Option<OperationOutcome>, fast_forwarded: bool) -> bool {
    match after {
        After::Never => false,
        After::Success => matches!(
            outcome,
            Some(OperationOutcome::Succeeded | OperationOutcome::Stopped)
        ),
        After::FastForward => fast_forwarded,
    }
}

/// Starts `repo`'s automatic maintenance in the background (see the module docs).
pub(super) fn start(repo: &git2::Repository) {
    #[cfg(test)]
    if !asked_for_in_tests(repo) {
        return;
    }
    let git = git_core::process::find_program("git");
    match git_core::maintenance::auto_maintenance(repo, git) {
        git_core::maintenance::AutoMaintenance::Run(spec) => {
            let _ = std::thread::Builder::new()
                .name("maintenance".to_string())
                .spawn(move || {
                    if let Ok(mut child) = git_core::process::spawn(&spec) {
                        let _ = child.wait();
                    }
                });
        }
        git_core::maintenance::AutoMaintenance::GitMissing => {
            static LOGGED: Once = Once::new();
            LOGGED.call_once(|| {
                eprintln!(
                    "browsitory: git isn't installed, so no automatic maintenance \
                     (git maintenance run --auto) repacks repositories"
                );
            });
        }
        git_core::maintenance::AutoMaintenance::Off => {}
    }
}

/// Unit tests run maintenance only in a repository that sets `maintenance.auto=true` itself, so
/// a background git never races a test's own look at the git dir.
#[cfg(test)]
fn asked_for_in_tests(repo: &git2::Repository) -> bool {
    repo.config()
        .and_then(|config| config.get_bool("maintenance.auto"))
        .unwrap_or(false)
}
