use crate::wire::ErrorDto;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use git_core::worktree::WorktreeInfo;

use super::{Command, ReadHandle, WorkerHandle};

pub(super) fn list(repo: &git2::Repository, reply: Sender<Result<Vec<WorktreeInfo>, ErrorDto>>) {
    let result = git_core::worktree::list_worktrees(repo).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

/// What a worktree add needs besides its arguments: where its `post-checkout` is reported and
/// cancelled (#1360), and where it replies.
pub(super) struct AddReply {
    pub op: super::remote::TransferOp,
    pub events: Sender<super::HookEvent>,
    pub reply: Sender<Result<(), ErrorDto>>,
}

/// Worktree add up to its checkout, under the state lock when the worker holds it: the gate
/// already let it through, and the worktree's entry, HEAD and new branch are written before the
/// lock goes, so the other window then sees the branch held (#174). Replies at once when it
/// fails; otherwise the checkout follows once the lock is released (`check_out`, #198).
pub(super) fn begin(
    repo: &git2::Repository,
    name: String,
    path: PathBuf,
    branch: String,
    start_point: Option<String>,
    reply: AddReply,
) -> Option<Checkout> {
    match git_core::worktree::begin_worktree(repo, &name, &path, &branch, start_point.as_deref()) {
        Ok(begun) => Some(Checkout { begun, reply }),
        Err(error) => {
            reply.op.clear();
            let _ = reply.reply.send(Err(ErrorDto::from_error(error)));
            None
        }
    }
}

/// A begun worktree add's checkout and reply (#198).
pub(super) struct Checkout {
    begun: git_core::worktree::BegunWorktree,
    reply: AddReply,
}

/// Writes the new worktree's files without the state lock: they are outside this worktree and
/// its index, so no other window's command reads or writes them meanwhile, and a large checkout
/// no longer makes that window's locked commands wait, then refuse (#198, #233). Then runs
/// `post-checkout <zero id> <new HEAD> 1` in the new worktree, as `git worktree add` does
/// (#1360), reported and cancellable on the add's operation; its result changes nothing.
pub(super) fn check_out(repo_path: &Path, repo: &mut git2::Repository, checkout: Checkout) {
    let Checkout { begun, reply } = checkout;
    let added = begun.path().to_path_buf();
    // Its Git LFS files download together, before the reply (#1529).
    let mut result = git_core::lfs::batch_checkouts(&|| false, || begun.check_out(repo))
        .map_err(ErrorDto::from_error);
    if result.is_ok() {
        if let Ok(worktree) = git_core::repo::open(&added) {
            let zero = git2::Oid::ZERO_SHA1;
            super::hooks::run_post_checkout(&worktree, zero, &reply.op, reply.events);
        }
        result = git_core::repo::open(repo_path)
            .map(|reopened| *repo = reopened)
            .map_err(ErrorDto::from_error);
    }
    reply.op.clear();
    let _ = reply.reply.send(result);
}

pub(super) fn remove(
    repo_path: &Path,
    repo: &mut git2::Repository,
    name: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    // A bare repository has no open worktree to protect.
    let current_workdir = match repo.workdir() {
        None => Ok(None),
        Some(path) => path
            .canonicalize()
            .map(Some)
            .map_err(|_| ErrorDto::from("cannot determine the open worktree")),
    };
    let mut result = current_workdir.and_then(|current_workdir| {
        git_core::worktree::list_worktrees(repo)
            .and_then(|worktrees| {
                worktrees
                    .into_iter()
                    .find(|worktree| !worktree.is_main && worktree.name == name)
                    .ok_or(git_core::worktree::WorktreeError::Git)
            })
            .map_err(ErrorDto::from_error)
            .and_then(|worktree| {
                if current_workdir.as_ref() == Some(&worktree.path) {
                    return Err("cannot remove the currently open worktree".into());
                }
                git_core::worktree::remove_worktree_named(repo, &worktree.name, &worktree.path)
                    .map_err(ErrorDto::from_error)
            })
    });
    if result.is_ok() {
        result = git_core::repo::open(repo_path)
            .map(|reopened| *repo = reopened)
            .map_err(ErrorDto::from_error);
    }
    let _ = reply.send(result);
}

pub(super) fn prune(
    repo_path: &Path,
    repo: &mut git2::Repository,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let mut result = git_core::worktree::prune_worktrees(repo).map_err(ErrorDto::from_error);
    if result.is_ok() {
        result = git_core::repo::open(repo_path)
            .map(|reopened| *repo = reopened)
            .map_err(ErrorDto::from_error);
    }
    let _ = reply.send(result);
}

impl WorkerHandle {
    /// `create_worktree_reporting` without anyone listening to its `post-checkout`.
    pub fn create_worktree(
        &self,
        name: String,
        path: PathBuf,
        branch: String,
        start_point: Option<String>,
    ) -> Result<(), ErrorDto> {
        let events = std::sync::mpsc::channel().0;
        self.create_worktree_reporting(name, path, branch, start_point, events)
    }

    /// Adds a worktree; its `post-checkout` is reported on `events` (`HookSource::Checkout`)
    /// under a `switch-<n>` id that `cancel_transfer` stops (#1360).
    pub fn create_worktree_reporting(
        &self,
        name: String,
        path: PathBuf,
        branch: String,
        start_point: Option<String>,
        events: Sender<super::HookEvent>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::CreateWorktree {
            name,
            path,
            branch,
            start_point,
            operation_id: self.cancelled.allocate("switch"),
            events,
            reply: reply_tx,
        })
    }

    pub fn remove_worktree(&self, name: String) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::RemoveWorktree {
            name,
            reply: reply_tx,
        })
    }

    pub fn prune_worktrees(&self) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::PruneWorktrees { reply: reply_tx })
    }
}

impl ReadHandle {
    pub fn list_worktrees(&self) -> Result<Vec<WorktreeInfo>, ErrorDto> {
        self.read(|reply_tx| Command::ListWorktrees { reply: reply_tx })
    }
}
