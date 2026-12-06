//! Pull with rebase (#1326): the plan `git pull --rebase` replays, and `pull.rebase=merges`.

use crate::hooks::HookOptions;
use crate::rebase::{RebaseAction, RebaseError, RebasePlanEntry, RebaseStepResult};
use git2::Repository;

/// The commits `git pull --rebase` replays onto `onto`, oldest first, every one a pick.
pub fn pull_rebase_plan(
    repo: &Repository,
    onto: &str,
) -> Result<Vec<RebasePlanEntry>, RebaseError> {
    Ok(crate::rebase::commits_since(repo, onto)?
        .into_iter()
        .map(|commit| RebasePlanEntry {
            commit_id: commit.id,
            action: RebaseAction::Pick,
            combined_message: None,
        })
        .collect())
}

/// `git pull --rebase=merges`: replays the branch onto `onto` keeping its merge commits.
pub fn rebase_merges(
    _repo: &Repository,
    _onto: &str,
    _hooks: HookOptions<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    Err(RebaseError::InvalidPlan(
        "pull.rebase=merges isn't supported yet".to_string(),
    ))
}
