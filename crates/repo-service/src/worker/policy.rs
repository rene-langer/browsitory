//! Each worker command's policy, stated in one place (#485): the undo entry it records, whether
//! it holds the state lock, refuses while that lock stays busy, holds its reply until the undo
//! recorder's `finish`, is refused while a rebase or a cherry-pick/revert sequence is stored, and
//! whether it aborts a paused operation, and whether it may run while the worker waits for a
//! transfer (its lane, #734).
//!
//! [`of`] names every `Command` variant (no catch-all), so a new command doesn't compile until it
//! is given a policy, nor until `policy_tests.rs` pins that policy in a table row (#518). The
//! worker loop, `undo` and `gate` only read the result; the typed reply each of them answers or
//! holds is reached through [`reply_of`], which also names every variant.
use crate::wire::ErrorDto;
use std::sync::mpsc::Sender;

use git_core::patch::PatchApply;
use git_core::reset::ResetMode;
use git_core::undo::SnapshotScope::{self, Full, FullUncapped, RefsAndIndex};

use super::undo::{
    amend_label, count_label, fit, fold_staged_label, merge_label, quoted, reset_label,
    reword_label, several, short, start_rebase_label, with_path, DiscardPlan, HeldReplies,
    UndoPlan, DISCARD_BUSY, REPO_BUSY, UNDO_BUSY, WITHOUT_COMMITTING,
};
use super::Command;

/// How the worker treats one command; see the module docs. Built only by [`of`], from the
/// constructors below, so the pairings between the fields can't drift apart: everything recorded
/// or ending a paused operation holds its reply, and everything holding its reply holds the
/// state lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CommandPolicy {
    /// The undo entry the command records (`None`: it records nothing itself, though it may end
    /// a pending entry).
    pub undo: Option<UndoPlan>,
    /// Holds the state lock (#172) from before `settle` until its `finish`: everything recorded,
    /// everything that ends a paused operation, Undo/Redo, the gated commands that start no
    /// operation (stash save, worktree add, #174), whose gate check and change then can't
    /// interleave with the other window starting a rebase or sequence, and the other local
    /// writers (#233): conflict resolution, stash apply/pop/drop (their stash check runs under
    /// it), a new root file, worktree remove/prune, submodule init/update. Reads, transfers and
    /// configuration changes never wait.
    pub locks_state: bool,
    /// Refused with this reply while another holder keeps the state lock past its wait: every
    /// command that takes the lock (#225, #233). Run without it, it would land inside the other
    /// window's operation, in that operation's undo entry, and race its writes.
    pub busy: Option<BusyReply>,
    /// Its reply is held until the recorder has taken its "after" snapshot (when the recorder
    /// tracks the command at all): everything that can change what the recorder snapshots.
    pub holds_reply: bool,
    /// Whether a stored rebase or sequence refuses it.
    pub gate: Gate,
    /// Aborts a paused operation: its `finish` drops the pending entry instead of recording it.
    pub aborts: bool,
    /// Where the command may run (#734).
    pub lane: Lane,
}

/// Whether a command may run while the worker waits for a fetch, pull or push (#734).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lane {
    /// Only once nothing else runs: everything that writes the repository or the app's state,
    /// talks to the network, or leads to a write (the merge tool).
    Main,
    /// Also while the worker waits for a transfer's helper (`worker_loop/read.rs`): it only reads
    /// the repository (or writes outside it, to a temp file or a path the user picked).
    Read,
}

/// The reply of a command refused while the state lock stays busy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BusyReply {
    /// `UNDO_BUSY`: Undo and Redo (D7-A).
    Undo,
    /// `DISCARD_BUSY`: commands that destroy work-tree content with no other way back (M4,
    /// option C).
    Discard,
    /// `REPO_BUSY`: every other command that takes the lock (#233).
    Repository,
}

impl BusyReply {
    pub fn text(self) -> &'static str {
        match self {
            BusyReply::Undo => UNDO_BUSY,
            BusyReply::Discard => DISCARD_BUSY,
            BusyReply::Repository => REPO_BUSY,
        }
    }
}

/// Which commands a stored rebase or cherry-pick/revert sequence refuses (#171); see
/// `gate::gate_during_operation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Gate {
    /// Runs: reads, fetch, push, staging, conflict resolution, other branches' management.
    Open,
    /// Refused: it starts another operation or moves HEAD or the index under the paused one.
    Refused,
    /// Refused when this branch is the one the stored operation protects
    /// (`GateScope::branch`): git would let it go under the operation once it isn't checked
    /// out, and a renamed branch can't be rewound to by Abort.
    Branch(String),
    /// Refused while `GateScope::refuse_stash_save`: a stash would carry the paused step's index
    /// away.
    StashSave,
}

impl CommandPolicy {
    /// No lock, no undo entry, never refused.
    fn free() -> Self {
        CommandPolicy {
            undo: None,
            locks_state: false,
            busy: None,
            holds_reply: false,
            gate: Gate::Open,
            aborts: false,
            lane: Lane::Main,
        }
    }

    /// A read: like `free`, and it may run while the worker waits for a transfer (#734).
    fn read() -> Self {
        CommandPolicy {
            lane: Lane::Read,
            ..Self::free()
        }
    }

    /// Records an undo entry (which also covers everything that starts an operation, and
    /// `Commit`/`AmendCommit`, which end a merge or pick).
    fn recorded(label: String, scope: SnapshotScope) -> Self {
        CommandPolicy {
            undo: Some(UndoPlan {
                label,
                scope,
                discard: None,
            }),
            holds_reply: true,
            ..Self::locked()
        }
    }

    /// Records a command that destroys work-tree content with no other way back, refused with
    /// its own reply while the lock stays busy (#225): a `FullUncapped` snapshot that stores `whole` (the
    /// paths it can change; `None`: every file) whatever their size or number (#1104). It changes
    /// only the work tree unless [`Self::beyond_worktree`] says otherwise (#1147).
    fn discarding(label: String, whole: Option<Vec<String>>) -> Self {
        let mut policy = Self::recorded(label, FullUncapped).refused_when_busy(BusyReply::Discard);
        if let Some(plan) = policy.undo.as_mut() {
            plan.discard = Some(DiscardPlan {
                whole,
                worktree_only: true,
            });
        }
        policy
    }

    /// A discarding command that also changes the index or HEAD: refused, not recorded as a
    /// work-tree entry, while an operation is paused or the index has conflicts (#1147).
    fn beyond_worktree(mut self) -> Self {
        if let Some(discard) = self.undo.as_mut().and_then(|plan| plan.discard.as_mut()) {
            discard.worktree_only = false;
        }
        self
    }

    /// Records nothing and ends nothing, but holds the state lock, and is refused with
    /// `REPO_BUSY` while another holder keeps it past the wait (#233). Every locking constructor
    /// starts here.
    fn locked() -> Self {
        CommandPolicy {
            locks_state: true,
            busy: Some(BusyReply::Repository),
            ..Self::free()
        }
    }

    /// Continues a paused operation, which may end it and so record its pending entry.
    fn continuing() -> Self {
        CommandPolicy {
            holds_reply: true,
            ..Self::locked()
        }
    }

    /// Aborts a paused operation, which drops its pending entry.
    fn aborting() -> Self {
        CommandPolicy {
            aborts: true,
            ..Self::continuing()
        }
    }

    fn refused_when_busy(self, busy: BusyReply) -> Self {
        debug_assert!(
            self.locks_state,
            "only a locking command can find the lock busy"
        );
        CommandPolicy {
            busy: Some(busy),
            ..self
        }
    }

    fn gated(self, gate: Gate) -> Self {
        CommandPolicy { gate, ..self }
    }
}

/// The policy of `command`. Every variant is named, so a new command must be placed here.
pub(super) fn of(command: &Command) -> CommandPolicy {
    use CommandPolicy as P;
    use Gate::{Refused, StashSave};
    match command {
        Command::Ping { .. } => P::free(),
        #[cfg(test)]
        Command::PanicNow => P::free(),

        // Reads.
        Command::GetStatus { .. }
        | Command::GetChangeStamp { .. }
        | Command::GetStatusWithStamp { .. }
        | Command::ListUntrackedFolder { .. }
        | Command::GetCommitGraph { .. }
        | Command::LocateCommit { .. }
        | Command::GetMergedCommits { .. }
        | Command::GetWorkingDiff { .. }
        | Command::GetCommitDiff { .. }
        | Command::GetCommitFiles { .. }
        | Command::GetCommitStats { .. }
        | Command::GetPatch { .. }
        | Command::PreviewPatch { .. }
        | Command::GetCommitMessage { .. }
        | Command::GetCommitSignature { .. }
        | Command::GetTagSignature { .. }
        | Command::GetCommitDetails { .. }
        | Command::GetNote { .. }
        | Command::GetBlame { .. }
        | Command::GetFileHistory { .. }
        | Command::GetLineHistory { .. }
        | Command::SearchCommits { .. }
        | Command::CountSearchMatches { .. }
        | Command::GetCommitRenameDiff { .. }
        | Command::GetRangeFiles { .. }
        | Command::GetRangeDiff { .. }
        | Command::GetWorkingTreeCompareFiles { .. }
        | Command::GetWorkingTreeCompareDiff { .. }
        | Command::GetBranchCompareRange { .. }
        | Command::GetCompareCommits { .. }
        | Command::ListBranches { .. }
        | Command::ListWorktrees { .. }
        | Command::ListSubmodules { .. }
        | Command::ListReflogRefs { .. }
        | Command::GetReflog { .. }
        | Command::ListRemotes { .. }
        | Command::ListRemoteBranches { .. }
        | Command::GetCurrentUpstream { .. }
        | Command::GetRemoteUpstreams { .. }
        | Command::GetRemoteAuthMode { .. }
        | Command::ListTags { .. }
        | Command::ListStashes { .. }
        | Command::GetStashFiles { .. }
        | Command::GetMergeDefaults { .. }
        | Command::GetMergePreview { .. }
        | Command::GetForcePushPreview { .. }
        | Command::GetConflictHunks { .. }
        | Command::GetMergeMessage { .. }
        | Command::PrepareDiffTool { .. }
        | Command::GetGitTools { .. }
        | Command::GetFileSides { .. }
        | Command::ListRecentAuthors { .. }
        | Command::GetCommitTemplate { .. }
        | Command::CheckMergeTarget { .. }
        | Command::UserCommandValues { .. }
        | Command::ReadFileVersion { .. }
        | Command::ReadStagedText { .. }
        | Command::GetCommitTree { .. }
        | Command::GetFileAtCommit { .. }
        // Writes only outside the repository, to a path the user picked.
        | Command::SaveFileVersion { .. }
        | Command::CommitsSince { .. }
        | Command::GetHeadInfo { .. }
        | Command::DetectForgeRepository { .. }
        | Command::GetSwitchConflicts { .. }
        | Command::CountCommitsOnlyOnBranch { .. }
        | Command::BranchCleanup { .. }
        | Command::ListBranchTipTimes { .. }
        | Command::GetPullDefaults { .. }
        | Command::GetUndoState { .. } => P::read(),

        // Reads that stay on the main lane: the merge tool leads to a work tree write and a
        // `MarkResolved`, and listing pull requests is an HTTP request on the worker, which would
        // hold up the transfer's polling.
        Command::PrepareMergeTool { .. } | Command::ListPullRequests { .. } => P::free(),
        // A read on the main lane: the credential store is the worker loop's, not the read lane's.
        Command::HasHttpsCredential { .. } => P::free(),

        // Local changes the undo stack doesn't cover, under the state lock so they run one at a
        // time with the other window's commands and never inside one of its operations (#233):
        // worktrees and submodules, dropping a stash (its check of which stash sits at the index
        // runs under the lock), conflict resolution (the paused operation's entry covers it), and
        // an empty new file the user then edits, with nothing in it to undo (#624, #1418), and
        // forgetting a recorded resolution, which writes only rerere's cache (#1420). Add submodule
        // isn't recorded either (#1258): its clone, `.git/modules` and config lie outside the
        // snapshots, so an undo would only unstage the gitlink and leave the rest.
        Command::RemoveWorktree { .. }
        | Command::PruneWorktrees { .. }
        | Command::InitSubmodule { .. }
        | Command::UpdateSubmodule { .. }
        | Command::AddSubmodule { .. }
        | Command::SyncSubmodules { .. }
        | Command::InitAllSubmodules { .. }
        | Command::UpdateAllSubmodules { .. }
        | Command::DropStash { .. }
        | Command::ResolveConflict { .. }
        | Command::ResolveAddDeleteConflict { .. }
        | Command::MarkResolved { .. }
        | Command::ResolveWholeFile { .. }
        | Command::ResolveWholeFiles { .. }
        | Command::MarkResolvedPaths { .. }
        | Command::CreateRootFile { .. }
        | Command::InfoExcludeFile { .. }
        | Command::ForgetResolution { .. } => P::locked(),

        // Changes the undo stack doesn't cover that write no index, work tree or local ref
        // (#233): remotes and their settings, credentials, transfers and forge calls. Git's own
        // lock files keep their writes whole; one that meets the other window's lock fails as a
        // held lock (`LockHeld`). Branch, tag and reflog changes are recorded below.
        Command::SaveHttpsCredential { .. }
        | Command::ForgetHttpsCredential { .. }
        | Command::SetRemoteAuthMode { .. }
        // Git config, like the remotes' settings (#689).
        | Command::SetIdentity { .. }
        | Command::AddRemote { .. }
        | Command::RenameRemote { .. }
        | Command::UpdateRemoteUrls { .. }
        | Command::RemoveRemote { .. }
        | Command::SetCurrentUpstream { .. }
        | Command::ClearCurrentUpstream { .. }
        | Command::FetchRemote { .. }
        | Command::FetchPullRequest { .. }
        | Command::FetchAllRemotes { .. }
        | Command::ForcePushCurrentBranch { .. }
        | Command::PushCurrentBranch { .. }
        | Command::PushTags { .. }
        | Command::PushCommit { .. }
        | Command::PushNotes { .. }
        | Command::PushBranch { .. }
        | Command::DeleteRemoteBranch { .. }
        | Command::DeleteRemoteTag { .. }
        | Command::SaveForgeToken { .. }
        | Command::ForgetForgeToken { .. }
        | Command::CreatePullRequest { .. } => P::free(),

        // Staging: recorded, and allowed during a paused operation.
        Command::StageFile { path, .. } => P::recorded(with_path("Stage ", path, ""), RefsAndIndex),
        Command::UnstageFile { path, .. } => {
            P::recorded(with_path("Unstage ", path, ""), RefsAndIndex)
        }
        Command::StageHunk { path, .. } => {
            P::recorded(with_path("Stage hunk in ", path, ""), RefsAndIndex)
        }
        Command::UnstageHunk { path, .. } => {
            P::recorded(with_path("Unstage hunk in ", path, ""), RefsAndIndex)
        }
        Command::StageLines { path, .. } => {
            P::recorded(with_path("Stage lines in ", path, ""), RefsAndIndex)
        }
        Command::WriteStagedText { path, .. } => P::recorded(
            with_path("Edit staged version of ", path, ""),
            RefsAndIndex,
        ),
        Command::UnstageLines { path, .. } => {
            P::recorded(with_path("Unstage lines in ", path, ""), RefsAndIndex)
        }
        Command::IgnorePath { pattern, .. } => P::recorded(with_path("Ignore ", pattern, ""), Full),
        // Several paths in one command, one undo step (#528).
        Command::StagePaths { paths, .. } => {
            P::recorded(several("Stage ", paths, "files"), RefsAndIndex)
        }
        Command::UnstagePaths { paths, .. } => {
            P::recorded(several("Unstage ", paths, "files"), RefsAndIndex)
        }
        Command::IgnorePaths { patterns, .. } => {
            P::recorded(several("Ignore ", patterns, "patterns"), Full)
        }
        // `info/exclude` is in every snapshot, so the index's scope covers it (#1394).
        Command::ExcludePaths { patterns, .. } => {
            P::recorded(several("Ignore locally ", patterns, "patterns"), RefsAndIndex)
        }
        // Writing `.gitignore` changes the work tree (#1394).
        Command::StopTracking { paths, ignore, .. } => P::recorded(
            several("Stop tracking ", paths, "files"),
            match ignore {
                Some((git_core::index_actions::IgnoreFile::Shared, _)) => Full,
                _ => RefsAndIndex,
            },
        ),
        // With `core.fileMode` the work tree's execute bits change too (#1399).
        Command::SetExecutable {
            paths, executable, ..
        } => P::recorded(
            several(
                if *executable {
                    "Mark executable "
                } else {
                    "Mark not executable "
                },
                paths,
                "files",
            ),
            Full,
        ),

        // Discards: recorded, and refused with their own reply while the lock stays busy. They
        // and the other `busy=Discard` commands snapshot the files they name whatever their size
        // or number (`FullUncapped`, #1065, #1104): the snapshot is the only way back to what
        // they overwrite.
        Command::DiscardHunk { path, .. } => {
            P::discarding(with_path("Discard hunk in ", path, ""), Some(vec![path.clone()]))
        }
        Command::DiscardLines { path, .. } => {
            P::discarding(with_path("Discard lines in ", path, ""), Some(vec![path.clone()]))
        }
        Command::DiscardFile { path, .. } => P::discarding(
            with_path("Discard changes to ", path, ""),
            Some(vec![path.clone()]),
        ),
        Command::DiscardAllUnstaged { paths, .. } => P::discarding(
            "Discard all unstaged changes".to_string(),
            Some(paths.clone()),
        ),
        // Overwrites the work tree file, so it is a discard too (#446).
        Command::RestoreFileVersion {
            commit_id, path, ..
        } => P::discarding(
            with_path("Restore ", path, &format!(" from {}", short(commit_id))),
            Some(vec![path.clone()]),
        ),
        Command::RestoreStashFile { stash_id, path, .. } => P::discarding(
            with_path("Restore ", path, &format!(" from stash {}", short(stash_id))),
            Some(vec![path.clone()]),
        ),

        // A commit's file or hunk, or a patch file, applied to the working tree (#448): recorded,
        // and refused like a discard while the lock stays busy (it may merge into local edits).
        Command::ApplyCommitChange { change, .. } => {
            let paths = std::iter::once(&change.path).chain(&change.old_path);
            let policy = P::discarding(commit_change_label(change), Some(paths.cloned().collect()));
            if change.stage {
                policy.beyond_worktree()
            } else {
                policy
            }
        }
        // As commits (#658) it moves HEAD, so like a commit it can't run under a stored rebase or
        // sequence.
        Command::ApplyPatch { how, content, .. } => {
            let paths = git_core::patch::touched_paths(content);
            match how {
                PatchApply::WorkTree => P::discarding("Apply patch".to_string(), paths),
                PatchApply::Stage => {
                    P::discarding("Apply and stage patch".to_string(), paths).beyond_worktree()
                }
                PatchApply::Commits => P::discarding("Apply patch as commits".to_string(), paths)
                    .beyond_worktree()
                    .gated(Refused),
            }
        }

        // Commits end a merge or pick, so they can't run under a stored rebase or sequence.
        Command::Commit { message, .. } => {
            P::recorded(quoted("Commit ", message), RefsAndIndex).gated(Refused)
        }
        Command::AmendCommit {
            message,
            message_only,
            ..
        } => P::recorded(
            if *message_only {
                reword_label(message)
            } else {
                amend_label(message)
            },
            RefsAndIndex,
        )
        .gated(Refused),

        // Branches and tags. Creating a branch and switching to it rewrites the work tree when
        // the start point isn't HEAD's commit, so its entry covers the work tree, as a switch's
        // does (#1154).
        Command::CreateBranch { name, checkout, .. } => P::recorded(
            fit(format!("Create branch {name}")),
            if *checkout { Full } else { RefsAndIndex },
        )
        .gated(Refused),
        Command::SwitchBranch { name, .. } => {
            P::recorded(fit(format!("Switch to {name}")), Full).gated(Refused)
        }
        Command::SetPullRequestBranch {
            number,
            source_branch,
            ..
        } => P::recorded(
            fit(format!(
                "Branch {} for pull request #{number}",
                git_core::branch::pull_request_branch_name(*number, source_branch)
            )),
            RefsAndIndex,
        )
        .gated(Refused),
        // One step (#653): Undo goes back to the old branch with the changes in the work tree.
        // The stash entry the switch left (when not re-applied) stays in the stash list: the
        // undo stack doesn't cover stashes. A re-apply that conflicts isn't recorded at all
        // (the index then has conflicts), like a stash pop.
        Command::StashAndSwitch { name, .. } => P::recorded(
            fit(format!("Switch to {name} with local changes")),
            Full,
        )
        .gated(Refused),
        Command::DeleteBranch { name, .. } => {
            P::recorded(fit(format!("Delete branch {name}")), RefsAndIndex)
                .gated(Gate::Branch(name.clone()))
        }
        // One step (#1318): Undo brings every branch back. Refused while an operation is paused,
        // as Clean up branches is disabled then.
        Command::DeleteBranches { names, .. } => P::recorded(
            fit(match names.as_slice() {
                [name] => format!("Delete branch {name}"),
                _ => format!("Delete {} branches", names.len()),
            }),
            RefsAndIndex,
        )
        .gated(Refused),
        Command::RenameBranch {
            old_name, new_name, ..
        } => P::recorded(
            fit(format!("Rename branch {old_name} to {new_name}")),
            RefsAndIndex,
        )
        .gated(Gate::Branch(old_name.clone())),
        Command::CreateTag { name, .. } => {
            P::recorded(fit(format!("Create tag {name}")), RefsAndIndex)
        }
        Command::DeleteTag { name, .. } => {
            P::recorded(fit(format!("Delete tag {name}")), RefsAndIndex)
        }
        // A note is a commit on the notes ref (#1352): Undo moves that ref back.
        Command::SetNote {
            commit_id, message, ..
        } => {
            let removes = message.as_deref().is_none_or(|text| text.trim().is_empty());
            let label = if removes {
                format!("Remove note from {}", short(commit_id))
            } else {
                format!("Set note on {}", short(commit_id))
            };
            P::recorded(label, RefsAndIndex)
        }
        Command::CreateWorktree { branch, .. } => P::locked().gated(Gate::Branch(branch.clone())),

        // Bisect (#1278): moves HEAD like a checkout, but records nothing: its refs and
        // `BISECT_*` files lie outside the snapshots, so an undo would move HEAD under the bisect.
        Command::BisectStart { .. } | Command::BisectMark { .. } | Command::BisectReset { .. } => {
            P::locked().gated(Refused)
        }

        // Moving HEAD.
        Command::CheckoutCommit { commit_id, .. } => {
            P::recorded(format!("Check out {}", short(commit_id)), Full).gated(Refused)
        }
        Command::ResetToCommit {
            commit_id, mode, ..
        } => {
            let label = reset_label(commit_id, *mode);
            match mode {
                ResetMode::Hard => P::discarding(label, None)
                    .beyond_worktree()
                    .gated(Refused),
                // A reset that keeps the work tree gets the repository's busy reply instead.
                ResetMode::Soft | ResetMode::Mixed => P::recorded(label, Full).gated(Refused),
            }
        }
        Command::RestoreReflogEntry {
            reference, new_id, ..
        } => P::recorded(
            fit(format!("Restore {reference} to {}", short(new_id))),
            Full,
        )
        .gated(Refused),
        Command::PullCurrentUpstream { .. } => P::recorded("Pull".to_string(), Full).gated(Refused),

        // Stashes. They record nothing but take the lock, so the gate check, apply/pop's check of
        // which stash sits at the index, and the change can't interleave with the other window
        // (#174, #233).
        Command::SaveStash { .. } => P::locked().gated(StashSave),
        // Stash lines (#1320) takes lines out of the work tree like a discard, so that part is
        // recorded as one; the stash itself is kept as any other (undo doesn't touch it).
        Command::StashLines { path, .. } => P::discarding(
            with_path("Stash lines in ", path, ""),
            Some(vec![path.clone()]),
        )
        .gated(StashSave),
        Command::ApplyStash { .. } | Command::PopStash { .. } => P::locked().gated(Refused),
        // Branch from stash (#1300): the branch and the switch are recorded, as Create branch's
        // are. The pop that follows is a command of its own, unrecorded like any pop: an entry
        // covering it would on Undo put the work tree back without the stash's changes, while
        // the stash is gone. Undo after a pop that changed files finds the work tree changed and
        // refuses.
        Command::BranchFromStash { name, .. } => P::recorded(
            fit(format!("Create branch {name} from stash")),
            Full,
        )
        .gated(Refused),

        // Operations that can pause.
        Command::StartMerge {
            branch_name,
            options,
            ..
        } => P::recorded(merge_label(branch_name, options.squash), Full).gated(Refused),
        Command::AbortMerge { .. } => P::aborting(),
        Command::StartRebase { onto, edit, .. } => {
            P::recorded(start_rebase_label(onto, edit.as_ref()), Full).gated(Refused)
        }
        Command::PullRebase { upstream_ref, .. } => {
            P::recorded(start_rebase_label(upstream_ref, None), Full).gated(Refused)
        }
        Command::FoldStaged { commit_id, .. } => {
            P::recorded(fold_staged_label(commit_id), Full).gated(Refused)
        }
        Command::RebaseContinue { .. } => P::continuing(),
        // A part (#884) belongs to the paused rebase's one Undo step, like Continue.
        Command::RebaseCommitPart { .. } => P::continuing(),
        // Reads the stored rebase, which only the main lane has.
        Command::GetEditRest { .. } => P::free(),
        Command::AbortRebase { .. } => P::aborting(),
        Command::CherryPick { commit_id, .. } => {
            P::recorded(format!("Cherry-pick {}", short(commit_id)), Full).gated(Refused)
        }
        Command::RevertCommit { commit_id, .. } => {
            P::recorded(format!("Revert {}", short(commit_id)), Full).gated(Refused)
        }
        Command::CherryPickMany { commit_ids, .. } => {
            P::recorded(count_label("Cherry-pick", commit_ids.len()), Full).gated(Refused)
        }
        Command::RevertMany { commit_ids, .. } => {
            P::recorded(count_label("Revert", commit_ids.len()), Full).gated(Refused)
        }
        // Stages the change and writes the work tree (#1350): the whole work tree's entry, as a
        // pick's, so Undo puts back the files it changed.
        Command::ApplyWithoutCommit {
            kind, commit_ids, ..
        } => {
            let verb = match kind {
                git_core::pick::SequenceKind::CherryPick => "Cherry-pick",
                git_core::pick::SequenceKind::Revert => "Revert",
            };
            let what = match commit_ids.as_slice() {
                [id] => format!("{verb} {}", short(id)),
                ids => count_label(verb, ids.len()),
            };
            P::recorded(fit(format!("{what}{WITHOUT_COMMITTING}")), Full).gated(Refused)
        }
        Command::ContinueSequence { .. } => P::continuing(),
        Command::AbortSequence { .. } => P::aborting(),

        // The undo stack itself.
        Command::Undo { .. } | Command::Redo { .. } | Command::ClearUndoHistory { .. } => {
            P::locked().refused_when_busy(BusyReply::Undo)
        }
    }
}

/// "Revert hunk in a.txt from 1234567", "Apply a.txt from 1234567".
fn commit_change_label(change: &super::CommitChange) -> String {
    let verb = if change.reverse { "Revert" } else { "Apply" };
    let prefix = if change.hunk.is_some() {
        format!("{verb} hunk in ")
    } else {
        format!("{verb} ")
    };
    with_path(
        &prefix,
        &change.path,
        &format!(" from {}", short(&change.commit_id)),
    )
}

/// A command's reply channel, whatever its value type, for the policy's generic actions.
pub(super) trait Reply {
    /// Swaps the reply for a proxy and keeps the original in `held` (see [`HeldReplies`]).
    fn hold(&mut self, held: &mut HeldReplies);
    /// Replies with an error.
    fn refuse(&self, error: ErrorDto);
    /// Swaps the reply for a proxy and returns what reads the answer: what it means for the
    /// operation log, and what passes it on (`None`: nothing was answered).
    fn observe(&mut self) -> super::journal::Observed;
}

impl<T: 'static> Reply for Sender<Result<T, ErrorDto>> {
    fn hold(&mut self, held: &mut HeldReplies) {
        held.hold(self);
    }

    fn refuse(&self, error: ErrorDto) {
        let _ = self.send(Err(error));
    }

    fn observe(&mut self) -> super::journal::Observed {
        let (proxy, rx) = std::sync::mpsc::channel();
        let original = std::mem::replace(self, proxy);
        Box::new(move || {
            let value = rx.try_recv().ok()?;
            let seen = super::journal::seen(&value);
            let forward: Box<dyn FnOnce()> = Box::new(move || {
                let _ = original.send(value);
            });
            Some((seen, forward))
        })
    }
}

/// `command`'s reply; `None` only for `Ping` and the test-only `PanicNow`, which can't fail.
pub(super) fn reply_of(command: &mut Command) -> Option<&mut dyn Reply> {
    macro_rules! replies {
        ($($variant:ident),* $(,)?) => {
            match command {
                $(Command::$variant { reply, .. } => Some(reply as &mut dyn Reply),)*
                Command::Ping { .. } => None,
                #[cfg(test)]
                Command::PanicNow => None,
            }
        };
    }
    replies!(
        GetStatus,
        GetChangeStamp,
        GetStatusWithStamp,
        ListUntrackedFolder,
        GetCommitGraph,
        LocateCommit,
        GetMergedCommits,
        GetWorkingDiff,
        GetCommitDiff,
        GetCommitFiles,
        GetCommitStats,
        GetCommitMessage,
        GetCommitSignature,
        GetTagSignature,
        GetCommitDetails,
        GetNote,
        GetBlame,
        GetFileHistory,
        GetLineHistory,
        SearchCommits,
        CountSearchMatches,
        GetCommitRenameDiff,
        GetRangeFiles,
        GetRangeDiff,
        GetWorkingTreeCompareFiles,
        GetWorkingTreeCompareDiff,
        GetBranchCompareRange,
        GetCompareCommits,
        StageFile,
        UnstageFile,
        StagePaths,
        UnstagePaths,
        StageHunk,
        UnstageHunk,
        DiscardHunk,
        StageLines,
        UnstageLines,
        DiscardLines,
        DiscardFile,
        DiscardAllUnstaged,
        ApplyCommitChange,
        GetPatch,
        ApplyPatch,
        PreviewPatch,
        IgnorePath,
        IgnorePaths,
        ExcludePaths,
        StopTracking,
        SetExecutable,
        CreateRootFile,
        InfoExcludeFile,
        ForgetResolution,
        Commit,
        ListBranches,
        CreateBranch,
        GetSwitchConflicts,
        CountCommitsOnlyOnBranch,
        BranchCleanup,
        ListBranchTipTimes,
        StashAndSwitch,
        SetIdentity,
        GetPullDefaults,
        SwitchBranch,
        DeleteBranch,
        DeleteBranches,
        RenameBranch,
        ListWorktrees,
        CreateWorktree,
        RemoveWorktree,
        PruneWorktrees,
        ListSubmodules,
        InitSubmodule,
        UpdateSubmodule,
        AddSubmodule,
        SyncSubmodules,
        InitAllSubmodules,
        UpdateAllSubmodules,
        ListReflogRefs,
        GetReflog,
        RestoreReflogEntry,
        ListRemotes,
        ListRemoteBranches,
        GetCurrentUpstream,
        GetRemoteUpstreams,
        GetRemoteAuthMode,
        SaveHttpsCredential,
        ForgetHttpsCredential,
        HasHttpsCredential,
        SetRemoteAuthMode,
        AddRemote,
        RenameRemote,
        UpdateRemoteUrls,
        RemoveRemote,
        SetCurrentUpstream,
        ClearCurrentUpstream,
        ListTags,
        CreateTag,
        DeleteTag,
        SetNote,
        ListStashes,
        SaveStash,
        StashLines,
        ApplyStash,
        PopStash,
        GetStashFiles,
        BranchFromStash,
        DropStash,
        StartMerge,
        GetMergeDefaults,
        GetMergePreview,
        GetForcePushPreview,
        GetConflictHunks,
        ResolveConflict,
        AbortMerge,
        GetMergeMessage,
        ResolveAddDeleteConflict,
        MarkResolved,
        ResolveWholeFile,
        ResolveWholeFiles,
        MarkResolvedPaths,
        PrepareDiffTool,
        PrepareMergeTool,
        GetGitTools,
        GetFileSides,
        ListRecentAuthors,
        GetCommitTemplate,
        CheckMergeTarget,
        UserCommandValues,
        ReadFileVersion,
        ReadStagedText,
        WriteStagedText,
        GetCommitTree,
        GetFileAtCommit,
        SaveFileVersion,
        RestoreFileVersion,
        RestoreStashFile,
        CommitsSince,
        StartRebase,
        PullRebase,
        FoldStaged,
        RebaseContinue,
        RebaseCommitPart,
        GetEditRest,
        AbortRebase,
        FetchRemote,
        FetchPullRequest,
        SetPullRequestBranch,
        PullCurrentUpstream,
        GetHeadInfo,
        AmendCommit,
        CherryPick,
        RevertCommit,
        CherryPickMany,
        RevertMany,
        ApplyWithoutCommit,
        ContinueSequence,
        AbortSequence,
        ResetToCommit,
        BisectStart,
        BisectMark,
        BisectReset,
        CheckoutCommit,
        ForcePushCurrentBranch,
        PushCurrentBranch,
        PushTags,
        PushCommit,
        PushNotes,
        FetchAllRemotes,
        PushBranch,
        DeleteRemoteBranch,
        DeleteRemoteTag,
        DetectForgeRepository,
        SaveForgeToken,
        ForgetForgeToken,
        ListPullRequests,
        CreatePullRequest,
        GetUndoState,
        Undo,
        Redo,
        ClearUndoHistory,
    )
}
