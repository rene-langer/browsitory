use crate::wire::ErrorDto;
use std::sync::mpsc::Sender;

use git_core::stash::{StashApplyOutcome, StashEntry, StashFiles, StashOptions};

use super::{Command, ReadHandle, WorkerHandle};

pub(super) fn list(
    repo: &mut git2::Repository,
    cache: &mut git_core::stash::StashCountCache,
    reply: Sender<Result<Vec<StashEntry>, ErrorDto>>,
) {
    let result = git_core::stash::list_stashes_cached(repo, cache).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn save(
    repo: &mut git2::Repository,
    options: StashOptions,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = git_core::stash::save_stash(repo, &options).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn save_lines(
    repo: &git2::Repository,
    request: git_core::stash::LineStash<'_>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = git_core::stash::stash_lines(repo, &request).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn apply(
    repo: &mut git2::Repository,
    index: usize,
    commit_id: &str,
    restore_index: bool,
    reply: Sender<Result<StashApplyOutcome, ErrorDto>>,
) {
    let result = git_core::stash::apply_stash(repo, index, Some(commit_id), restore_index)
        .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn pop(
    repo: &mut git2::Repository,
    index: usize,
    commit_id: &str,
    restore_index: bool,
    reply: Sender<Result<StashApplyOutcome, ErrorDto>>,
) {
    let result = git_core::stash::pop_stash(repo, index, Some(commit_id), restore_index)
        .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn branch_from(
    repo: &mut git2::Repository,
    name: &str,
    index: usize,
    commit_id: &str,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = git_core::stash::branch_from_stash_checkout(repo, index, Some(commit_id), name)
        .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn files(
    repo: &mut git2::Repository,
    commit_id: String,
    reply: Sender<Result<StashFiles, ErrorDto>>,
) {
    let result = git_core::stash::stash_files(repo, &commit_id).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn drop(
    repo: &mut git2::Repository,
    index: usize,
    commit_id: &str,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result =
        git_core::stash::drop_stash(repo, index, Some(commit_id)).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

impl WorkerHandle {
    pub fn save_stash(&self, options: StashOptions) -> Result<(), ErrorDto> {
        self.request(|reply| Command::SaveStash { options, reply })
    }

    /// #1320: stashes the lines `line_indices` of the unstaged hunk at `(old_start, new_start)`
    /// in `path` (read with `hunk`; `expected_lines` as displayed), and takes them out of the
    /// working tree; one undo step for the working tree, the stash kept as any other.
    #[allow(clippy::too_many_arguments)]
    pub fn stash_lines(
        &self,
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        line_indices: Vec<u32>,
        expected_lines: Vec<String>,
        message: Option<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::StashLines {
            path,
            old_start,
            new_start,
            hunk,
            line_indices,
            expected_lines,
            message,
            reply,
        })
    }

    /// Applies `stash@{index}`, which must still be the stash `commit_id` (else "The stash list
    /// changed"); `Conflicted` (not an error) when it applied with conflicts.
    pub fn apply_stash(
        &self,
        index: usize,
        commit_id: String,
        restore_index: bool,
    ) -> Result<StashApplyOutcome, ErrorDto> {
        self.request(|reply| Command::ApplyStash {
            index,
            commit_id,
            restore_index,
            reply,
        })
    }

    /// Applies `stash@{index}` and drops it only when it applied cleanly.
    pub fn pop_stash(
        &self,
        index: usize,
        commit_id: String,
        restore_index: bool,
    ) -> Result<StashApplyOutcome, ErrorDto> {
        self.request(|reply| Command::PopStash {
            index,
            commit_id,
            restore_index,
            reply,
        })
    }

    /// Branch from stash (#1300): creates `name` at the commit `stash@{index}` (which must still
    /// be `commit_id`) was made on, switches to it, then pops the stash there with its staged
    /// changes.
    pub fn branch_from_stash(
        &self,
        name: String,
        index: usize,
        commit_id: String,
    ) -> Result<StashApplyOutcome, ErrorDto> {
        self.request(|reply| Command::BranchFromStash {
            name,
            index,
            commit_id: commit_id.clone(),
            reply,
        })?;
        self.pop_stash(index, commit_id, true)
    }

    /// Drops `stash@{index}` if it is still the stash `commit_id`.
    pub fn drop_stash(&self, index: usize, commit_id: String) -> Result<(), ErrorDto> {
        self.request(|reply| Command::DropStash {
            index,
            commit_id,
            reply,
        })
    }
}

impl ReadHandle {
    pub fn list_stashes(&self) -> Result<Vec<StashEntry>, ErrorDto> {
        self.read(|reply| Command::ListStashes { reply })
    }

    pub fn get_stash_files(&self, commit_id: String) -> Result<StashFiles, ErrorDto> {
        self.read(|reply| Command::GetStashFiles { commit_id, reply })
    }
}
