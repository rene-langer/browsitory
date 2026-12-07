use super::{Command, ReadHandle, WorkerHandle};
use crate::wire::ErrorDto;
use git_core::branch::{BranchInfo, StashSwitchOutcome};
use std::sync::mpsc::Sender;
pub(super) fn list(
    repo: &git2::Repository,
    cache: &mut git_core::ahead_behind::AheadBehindCache,
    reply: Sender<Result<Vec<BranchInfo>, ErrorDto>>,
) {
    let _ = reply
        .send(git_core::branch::list_branches_cached(repo, cache).map_err(ErrorDto::from_error));
}
pub(super) fn create(
    repo: &git2::Repository,
    name: String,
    start_point: String,
    checkout: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = if checkout {
        git_core::branch::create_branch(repo, &name, &start_point)
    } else {
        git_core::branch::create_branch_only(repo, &name, &start_point)
    };
    let _ = reply.send(result.map_err(ErrorDto::from_error));
}
/// Makes or updates pull request `number`'s branch `pr/<number>-<source>` at `commit_id`
/// (#1348); a branch it makes tracks `upstream`.
pub(super) fn set_pull_request_branch(
    repo: &git2::Repository,
    number: u64,
    source_branch: String,
    commit_id: String,
    upstream: Option<(String, String)>,
    reset: bool,
    reply: Sender<Result<crate::pull_requests::PullRequestBranchOutcome, ErrorDto>>,
) {
    let name = git_core::branch::pull_request_branch_name(number, &source_branch);
    let upstream = upstream
        .as_ref()
        .map(|(remote, branch)| (remote.as_str(), branch.as_str()));
    let result =
        git_core::branch::set_pull_request_branch(repo, &name, &commit_id, upstream, reset)
            .map(|outcome| crate::pull_requests::PullRequestBranchOutcome { name, outcome })
            .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}
pub(super) fn count_commits_only_on_branch(
    repo: &git2::Repository,
    name: String,
    reply: Sender<Result<usize, ErrorDto>>,
) {
    let _ = reply
        .send(git_core::branch::commits_only_on_branch(repo, &name).map_err(ErrorDto::from_error));
}
pub(super) fn cleanup(
    repo: &git2::Repository,
    target: Option<String>,
    reply: Sender<Result<git_core::branch::BranchCleanup, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::branch::branch_cleanup(repo, target.as_deref()).map_err(ErrorDto::from_error),
    );
}
pub(super) fn tip_times(
    repo: &git2::Repository,
    reply: Sender<Result<Vec<git_core::branch::BranchTipTime>, ErrorDto>>,
) {
    let _ = reply.send(git_core::branch::branch_tip_times(repo).map_err(ErrorDto::from_error));
}
pub(super) fn delete_several(
    repo: &git2::Repository,
    names: Vec<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ =
        reply.send(git_core::branch::delete_branches(repo, &names).map_err(ErrorDto::from_error));
}
pub(super) fn switch_conflicts(
    repo: &git2::Repository,
    name: String,
    reply: Sender<Result<Vec<String>, ErrorDto>>,
) {
    let _ =
        reply.send(git_core::branch::switch_conflicts(repo, &name).map_err(ErrorDto::from_error));
}
/// Stash and switch (#653); `post-checkout` runs as for [`switch`] once the switch went through.
pub(super) fn stash_and_switch(
    repo: &mut git2::Repository,
    name: String,
    reapply: bool,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
    reply: Sender<Result<StashSwitchOutcome, ErrorDto>>,
) {
    let before = super::hooks::head_oid(repo);
    let result =
        git_core::branch::stash_and_switch(repo, &name, reapply).map_err(ErrorDto::from_error);
    if result.is_ok() {
        super::hooks::run_post_checkout(repo, before, &op, events);
    }
    op.clear();
    let _ = reply.send(result);
}
/// Switches branches; `post-checkout` then runs reported and cancellable on `op`, before the
/// reply. A cancel stops only the hook: the switch stands (#185).
pub(super) fn switch(
    repo: &git2::Repository,
    name: String,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let before = super::hooks::head_oid(repo);
    let result = git_core::branch::switch_branch(repo, &name).map_err(ErrorDto::from_error);
    if result.is_ok() {
        super::hooks::run_post_checkout(repo, before, &op, events);
    }
    op.clear();
    let _ = reply.send(result);
}
pub(super) fn delete(
    repo: &git2::Repository,
    name: String,
    force: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply
        .send(git_core::branch::delete_branch(repo, &name, force).map_err(ErrorDto::from_error));
}
pub(super) fn rename(
    repo: &git2::Repository,
    old_name: String,
    new_name: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::branch::rename_branch(repo, &old_name, &new_name).map_err(ErrorDto::from_error),
    );
}
impl WorkerHandle {
    /// Creates `name` at `start_point`; with `checkout` it switches to it too (#656).
    pub fn create_branch(
        &self,
        name: String,
        start_point: String,
        checkout: bool,
    ) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::CreateBranch {
            name,
            start_point,
            checkout,
            reply: reply_tx,
        })
    }
    /// Stashes the local changes, switches to `name` and, with `reapply`, pops them there (#653).
    /// `post-checkout` is reported as for [`Self::switch_branch`].
    pub fn stash_and_switch(
        &self,
        name: String,
        reapply: bool,
        events: Sender<super::HookEvent>,
    ) -> Result<StashSwitchOutcome, ErrorDto> {
        self.request(|reply| Command::StashAndSwitch {
            name,
            reapply,
            operation_id: self.cancelled.allocate("switch"),
            events,
            reply,
        })
    }
    /// Switches to `name`; `post-checkout` is reported on `events` (`HookSource::Checkout`)
    /// under a `switch-<n>` id that `cancel_transfer` stops (#185).
    pub fn switch_branch(
        &self,
        name: String,
        events: Sender<super::HookEvent>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::SwitchBranch {
            name,
            operation_id: self.cancelled.allocate("switch"),
            events,
            reply: reply_tx,
        })
    }
    pub fn delete_branch(&self, name: String, force: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::DeleteBranch {
            name,
            force,
            reply: reply_tx,
        })
    }
    /// Deletes the local branches `names` in one undo step (#1318).
    pub fn delete_branches(&self, names: Vec<String>) -> Result<(), ErrorDto> {
        self.request(|reply| Command::DeleteBranches { names, reply })
    }
    pub fn rename_branch(&self, old_name: String, new_name: String) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::RenameBranch {
            old_name,
            new_name,
            reply: reply_tx,
        })
    }
}

impl ReadHandle {
    pub fn list_branches(&self) -> Result<Vec<BranchInfo>, ErrorDto> {
        self.read(|reply_tx| Command::ListBranches { reply: reply_tx })
    }
    pub fn switch_conflicts(&self, name: String) -> Result<Vec<String>, ErrorDto> {
        self.read(|reply| Command::GetSwitchConflicts { name, reply })
    }
    /// How many commits of local branch `name` no other branch has (#996).
    pub fn count_commits_only_on_branch(&self, name: String) -> Result<usize, ErrorDto> {
        self.read(|reply| Command::CountCommitsOnlyOnBranch { name, reply })
    }
    /// What Clean up branches offers against `target` (#1318).
    pub fn branch_cleanup(
        &self,
        target: Option<String>,
    ) -> Result<git_core::branch::BranchCleanup, ErrorDto> {
        self.read(|reply| Command::BranchCleanup { target, reply })
    }
    /// Every branch tip's committer time (#1317).
    pub fn list_branch_tip_times(&self) -> Result<Vec<git_core::branch::BranchTipTime>, ErrorDto> {
        self.read(|reply| Command::ListBranchTipTimes { reply })
    }
}
