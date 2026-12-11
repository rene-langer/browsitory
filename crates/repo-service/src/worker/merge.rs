use super::{Command, ReadHandle, WorkerHandle};
use crate::wire::ErrorDto;
use git_core::merge::{
    ConflictSegment, ConflictSide, FileConflictChoice, MarkResolvedOutcome, MergeOptions,
    MergeOutcome, MergePreview,
};
use std::sync::mpsc::Sender;
/// A merge this worker started and that stopped without conflicts (`MergeOutcome::Merged`),
/// remembered so that the commit concluding it runs `git merge`'s hooks
/// (`CommitHookSet::CleanMerge`: `pre-merge-commit`, then `post-merge 0` after the commit,
/// #124). It is only trusted while the repository still shows that very merge: state `Merge`,
/// the same HEAD and the same `MERGE_HEAD` commits.
///
/// Kept in memory only (D2-A). After a restart, or for a merge started by the other window or
/// outside Browsitory, there is none, and the commit runs `git commit`'s hooks, which is what
/// git does for `git merge --no-commit` followed by `git commit`.
///
/// `pull`: the merge of "Pull → Merge" (#1411); once its commit lands, the submodules move as
/// after `git pull`'s merge commit (`submodule.recurse`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CleanMerge {
    head: git2::Oid,
    merge_heads: Vec<git2::Oid>,
    pub(super) pull: bool,
}

impl CleanMerge {
    /// The merge `repo` shows now, if any; `pull` says whether it is a pull's.
    pub(super) fn capture(repo: &mut git2::Repository, pull: bool) -> Option<Self> {
        if repo.state() != git2::RepositoryState::Merge {
            return None;
        }
        let head = repo.head().ok()?.peel_to_commit().ok()?.id();
        let mut merge_heads = Vec::new();
        repo.mergehead_foreach(|oid| {
            merge_heads.push(*oid);
            true
        })
        .ok()?;
        Some(Self {
            head,
            merge_heads,
            pull,
        })
    }

    /// `repo` still shows this merge.
    pub(super) fn matches(&self, repo: &mut git2::Repository) -> bool {
        Self::capture(repo, self.pull).as_ref() == Some(self)
    }

    /// The hook set for the commit concluding this merge. `commit_with` checks the repository
    /// against it before and after the hooks (#183).
    pub(super) fn hook_set(&self) -> git_core::commit::CommitHookSet {
        git_core::commit::CommitHookSet::CleanMerge {
            head: self.head,
            merge_heads: self.merge_heads.clone(),
        }
    }
}

/// Starts a merge and replies; returns the result too, so the loop can remember a clean merge.
/// A fast-forward's or squash's `post-merge` runs reported and cancellable on `op` (as
/// `HookSource::Merge`) before the reply; a cancel stops only the hook (#185).
pub(super) fn start(
    repo: &git2::Repository,
    branch_name: String,
    options: MergeOptions,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
    reply: Sender<Result<MergeOutcome, ErrorDto>>,
) -> Result<MergeOutcome, ErrorDto> {
    // git's merge into an unborn branch runs no hooks (#1361).
    let unborn = matches!(repo.head(), Err(error) if error.code() == git2::ErrorCode::UnbornBranch);
    let mut result =
        git_core::merge::start_merge(repo, &branch_name, options).map_err(ErrorDto::from_error);
    // git runs post-merge after a merge that completed (or a squash, with "1"); not after a
    // conflicted or no-op one. A clean non-fast-forward merge (`Merged`) is only staged here:
    // its post-merge runs after the commit that concludes it (`status::commit`).
    let squash = match result {
        Ok(MergeOutcome::FastForwarded) if !unborn => Some("0"),
        Ok(MergeOutcome::Squashed) => Some("1"),
        _ => None,
    };
    if let Some(squash) = squash {
        super::hooks::run_post_hook_on(
            repo,
            "post-merge",
            &[squash],
            &op,
            events,
            super::hooks::HookSource::Merge,
        );
    }
    // A pull's merge that is over moves the submodules, after its post-merge, as `git pull` does
    // (#1411); a clean merge waits for its commit (`status::commit_with_options`).
    let pulled = matches!(
        result,
        Ok(MergeOutcome::UpToDate | MergeOutcome::FastForwarded)
    );
    if options.pull && pulled {
        if let Err(error) = git_core::merge::update_submodules_after_pull(repo) {
            result = Err(ErrorDto::from_error(error));
        }
    }
    op.clear();
    let _ = reply.send(result.clone());
    result
}
pub(super) fn defaults(repo: &git2::Repository, reply: Sender<Result<MergeOptions, ErrorDto>>) {
    let _ = reply.send(Ok(git_core::merge::merge_defaults(repo)));
}

/// How long the merge dialog's preview may spend on the incoming commits, the files and the
/// conflicts (#1346); a part it couldn't start or finish in time is left unchecked.
const MERGE_PREVIEW_BUDGET: std::time::Duration = std::time::Duration::from_secs(1);

/// What merging `branch_name` into HEAD would do (#1346), read-only.
pub(super) fn preview(
    repo: &git2::Repository,
    branch_name: String,
    reply: Sender<Result<MergePreview, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::merge::merge_preview(repo, &branch_name, MERGE_PREVIEW_BUDGET)
            .map_err(ErrorDto::from_error),
    );
}
pub(super) fn conflict_hunks(
    repo: &git2::Repository,
    path: String,
    reply: Sender<Result<Vec<ConflictSegment>, ErrorDto>>,
) {
    let _ = reply.send(git_core::merge::conflict_hunks(repo, &path).map_err(ErrorDto::from_error));
}
pub(super) fn resolve(
    repo: &git2::Repository,
    path: String,
    resolved_content: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::merge::resolve_conflict(repo, &path, &resolved_content)
            .map_err(ErrorDto::from_error),
    );
}
pub(super) fn abort(repo: &git2::Repository, reply: Sender<Result<(), ErrorDto>>) {
    let _ = reply.send(git_core::merge::abort_merge(repo).map_err(ErrorDto::from_error));
}
pub(super) fn message(repo: &git2::Repository, reply: Sender<Result<Option<String>, ErrorDto>>) {
    let _ = reply.send(Ok(git_core::merge::merge_message(repo)));
}
pub(super) fn resolve_add_delete(
    repo: &git2::Repository,
    path: String,
    choice: FileConflictChoice,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::merge::resolve_add_delete_conflict(repo, &path, choice)
            .map_err(ErrorDto::from_error),
    );
}
pub(super) fn mark_resolved(
    repo: &git2::Repository,
    path: String,
    force: bool,
    reply: Sender<Result<MarkResolvedOutcome, ErrorDto>>,
) {
    let _ = reply
        .send(git_core::merge::mark_resolved(repo, &path, force).map_err(ErrorDto::from_error));
}
pub(super) fn forget_resolution(
    repo: &git2::Repository,
    path: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(git_core::rerere::forget(repo, &path).map_err(ErrorDto::from_error));
}

pub(super) fn resolve_whole_file(
    repo: &git2::Repository,
    path: String,
    side: ConflictSide,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply
        .send(git_core::merge::resolve_whole_file(repo, &path, side).map_err(ErrorDto::from_error));
}
pub(super) fn resolve_whole_files(
    repo: &git2::Repository,
    paths: Vec<String>,
    side: ConflictSide,
    reply: Sender<Result<git_core::resolve_batch::BatchResolution, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::resolve_batch::resolve_whole_files(repo, &paths, side)
            .map_err(ErrorDto::from_error),
    );
}
pub(super) fn mark_resolved_paths(
    repo: &git2::Repository,
    paths: Vec<String>,
    force: bool,
    reply: Sender<Result<Vec<String>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::resolve_batch::mark_resolved_paths(repo, &paths, force)
            .map_err(ErrorDto::from_error),
    );
}
impl WorkerHandle {
    /// Takes one side's whole file for every one of `paths` (#1395); symbolic link and submodule
    /// conflicts are left out and named.
    pub fn resolve_whole_files(
        &self,
        paths: Vec<String>,
        side: ConflictSide,
    ) -> Result<git_core::resolve_batch::BatchResolution, ErrorDto> {
        self.request(|tx| Command::ResolveWholeFiles {
            paths,
            side,
            reply: tx,
        })
    }

    /// Stages every one of `paths` (#1395); without `force`, those still holding conflict
    /// markers are left conflicted and answered.
    pub fn mark_resolved_paths(
        &self,
        paths: Vec<String>,
        force: bool,
    ) -> Result<Vec<String>, ErrorDto> {
        self.request(|tx| Command::MarkResolvedPaths {
            paths,
            force,
            reply: tx,
        })
    }

    /// Resolves a conflicted file by taking one side's whole file (`git checkout --ours/--theirs`
    /// + `git add`).
    pub fn resolve_whole_file(&self, path: String, side: ConflictSide) -> Result<(), ErrorDto> {
        self.request(|tx| Command::ResolveWholeFile {
            path,
            side,
            reply: tx,
        })
    }

    /// `git rerere forget <path>` (#1420): the recorded resolution of `path`'s conflict is
    /// dropped and the next one is recorded.
    pub fn forget_resolution(&self, path: String) -> Result<(), ErrorDto> {
        self.request(|tx| Command::ForgetResolution { path, reply: tx })
    }

    /// Stages a conflicted file; without `force`, reports leftover conflict markers instead.
    pub fn mark_resolved(
        &self,
        path: String,
        force: bool,
    ) -> Result<MarkResolvedOutcome, ErrorDto> {
        self.request(|tx| Command::MarkResolved {
            path,
            force,
            reply: tx,
        })
    }

    /// Merges `branch_name` (a local branch name or a full ref) with `options`. The
    /// `post-merge` of a fast-forward or squash is reported on `events` (`HookSource::Merge`)
    /// under a `merge-<n>` id that `cancel_transfer` stops (#185).
    pub fn start_merge(
        &self,
        branch_name: String,
        options: MergeOptions,
        events: Sender<super::HookEvent>,
    ) -> Result<MergeOutcome, ErrorDto> {
        self.request(|tx| Command::StartMerge {
            branch_name,
            options,
            operation_id: self.cancelled.allocate("merge"),
            events,
            reply: tx,
        })
    }
    #[allow(dead_code)]
    pub fn resolve_conflict(&self, path: String, resolved_content: String) -> Result<(), ErrorDto> {
        self.request(|tx| Command::ResolveConflict {
            path,
            resolved_content,
            reply: tx,
        })
    }
    #[allow(dead_code)]
    pub fn abort_merge(&self) -> Result<(), ErrorDto> {
        self.request(|tx| Command::AbortMerge { reply: tx })
    }
    pub fn resolve_add_delete_conflict(
        &self,
        path: String,
        choice: FileConflictChoice,
    ) -> Result<(), ErrorDto> {
        self.request(|tx| Command::ResolveAddDeleteConflict {
            path,
            choice,
            reply: tx,
        })
    }
}

impl ReadHandle {
    /// The merge dialog's default options, from `merge.ff`.
    pub fn merge_defaults(&self) -> Result<MergeOptions, ErrorDto> {
        self.read(|tx| Command::GetMergeDefaults { reply: tx })
    }
    /// What merging `branch_name` into HEAD would do (#1346).
    pub fn merge_preview(&self, branch_name: String) -> Result<MergePreview, ErrorDto> {
        self.read(|tx| Command::GetMergePreview {
            branch_name,
            reply: tx,
        })
    }
    #[allow(dead_code)]
    pub fn get_conflict_hunks(&self, path: String) -> Result<Vec<ConflictSegment>, ErrorDto> {
        self.read(|tx| Command::GetConflictHunks { path, reply: tx })
    }
    #[allow(dead_code)]
    pub fn get_merge_message(&self) -> Result<Option<String>, ErrorDto> {
        self.read(|tx| Command::GetMergeMessage { reply: tx })
    }
}
