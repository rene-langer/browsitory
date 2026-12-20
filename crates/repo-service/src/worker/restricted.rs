//! Restricted Mode (an untrusted VSCode workspace, see `WorkspaceTrust`): a command that would
//! run one of the repository's hooks is refused before it changes anything, so nothing a
//! downloaded repository's hooks folder, `core.hooksPath` or `hook.<name>.command` names runs
//! until the user trusts the workspace. Only a hook that would really run counts
//! (`hooks::will_run`: an executable hooks-folder hook, or an enabled configured one), and not
//! one "Skip hooks" (`--no-verify`) skips, so in a repository without hooks every command works.
//! git's automatic maintenance is skipped instead (`worker_loop::step`): it follows a command
//! that already answered, and nothing asked for it.
//!
//! [`hooks_of`] names every `Command` variant (no catch-all), so a new command doesn't compile
//! until it is placed here.

use git_core::hooks::SKIPPABLE_HOOKS;

use super::Command;
use crate::wire::ErrorDto;

/// What a commit runs: `git commit`'s hooks.
const COMMIT: &[&str] = &[
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
];
/// What the commit concluding a merge runs besides, or instead (`pre-merge-commit`).
const MERGE_COMMIT: &[&str] = &["pre-merge-commit", "post-merge"];
/// What a clean cherry-pick or revert step runs.
const PICK: &[&str] = &["prepare-commit-msg", "post-commit"];
/// What starting a rebase runs (Fold staged changes is one too).
const REBASE: &[&str] = &["pre-rebase", "post-checkout", "post-commit", "post-rewrite"];
/// What a paused rebase's next steps run.
const REBASE_STEPS: &[&str] = &["post-commit", "post-rewrite"];
/// What `git am` runs.
const AM: &[&str] = &["applypatch-msg", "pre-applypatch", "post-applypatch"];

/// The hooks `command` may run in `repo`, in the order it would run them, "Skip hooks"
/// (`no_verify`) left out.
pub(super) fn hooks_of(command: &Command, repo: &git2::Repository) -> Vec<&'static str> {
    let (hooks, no_verify): (Vec<&'static str>, bool) = match command {
        Command::Commit { no_verify, .. } => {
            let mut hooks = COMMIT.to_vec();
            if repo.state() == git2::RepositoryState::Merge {
                hooks.extend(MERGE_COMMIT);
            }
            (hooks, *no_verify)
        }
        Command::AmendCommit { no_verify, .. } => {
            let mut hooks = COMMIT.to_vec();
            hooks.push("post-rewrite");
            (hooks, *no_verify)
        }
        Command::ContinueSequence { no_verify, .. } => (COMMIT.to_vec(), *no_verify),
        Command::CherryPick { .. }
        | Command::RevertCommit { .. }
        | Command::CherryPickMany { .. }
        | Command::RevertMany { .. } => (PICK.to_vec(), false),
        Command::StartRebase { no_verify, .. }
        | Command::PullRebase { no_verify, .. }
        | Command::FoldStaged { no_verify, .. } => (REBASE.to_vec(), *no_verify),
        Command::RebaseContinue { .. } | Command::RebaseCommitPart { .. } => {
            (REBASE_STEPS.to_vec(), false)
        }
        Command::ApplyPatch { how, .. } => match how {
            git_core::patch::PatchApply::Commits => (AM.to_vec(), false),
            git_core::patch::PatchApply::WorkTree | git_core::patch::PatchApply::Stage => {
                (Vec::new(), false)
            }
        },
        Command::SwitchBranch { .. }
        | Command::StashAndSwitch { .. }
        | Command::CheckoutCommit { .. }
        | Command::BisectStart { .. }
        | Command::BisectMark { .. }
        | Command::BisectReset { .. }
        | Command::CreateWorktree { .. } => (vec!["post-checkout"], false),
        // Both switch to the new branch but run no `post-checkout` yet, unlike `git switch -c`
        // and `git stash branch` (#1515): they gain it here once they run it.
        Command::CreateBranch { .. } | Command::BranchFromStash { .. } => (Vec::new(), false),
        Command::StartMerge { .. } | Command::PullCurrentUpstream { .. } => {
            (vec!["post-merge"], false)
        }
        Command::PushCurrentBranch { no_verify, .. }
        | Command::ForcePushCurrentBranch { no_verify, .. }
        | Command::PushTags { no_verify, .. }
        | Command::PushCommit { no_verify, .. }
        | Command::PushNotes { no_verify, .. }
        | Command::PushBranch { no_verify, .. }
        | Command::DeleteRemoteBranch { no_verify, .. }
        | Command::DeleteRemoteTag { no_verify, .. } => (vec!["pre-push"], *no_verify),

        Command::Ping { .. } => (Vec::new(), false),
        #[cfg(test)]
        Command::PanicNow => (Vec::new(), false),
        // Run no hook: reads, staging, branches and tags without a checkout, stashes, resets,
        // fetches, aborts, undo, and the rest.
        Command::GetStatus { .. }
        | Command::GetChangeStamp { .. }
        | Command::ListUntrackedFolder { .. }
        | Command::GetStatusWithStamp { .. }
        | Command::GetCommitGraph { .. }
        | Command::LocateCommit { .. }
        | Command::GetMergedCommits { .. }
        | Command::GetWorkingDiff { .. }
        | Command::GetCommitDiff { .. }
        | Command::GetCommitFiles { .. }
        | Command::GetCommitStats { .. }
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
        | Command::StageFile { .. }
        | Command::UnstageFile { .. }
        | Command::StagePaths { .. }
        | Command::UnstagePaths { .. }
        | Command::StageHunk { .. }
        | Command::UnstageHunk { .. }
        | Command::ReadStagedText { .. }
        | Command::WriteStagedText { .. }
        | Command::DiscardHunk { .. }
        | Command::StageLines { .. }
        | Command::UnstageLines { .. }
        | Command::DiscardLines { .. }
        | Command::DiscardFile { .. }
        | Command::DiscardAllUnstaged { .. }
        | Command::ApplyCommitChange { .. }
        | Command::GetPatch { .. }
        | Command::PreviewPatch { .. }
        | Command::IgnorePath { .. }
        | Command::IgnorePaths { .. }
        | Command::ExcludePaths { .. }
        | Command::StopTracking { .. }
        | Command::SetExecutable { .. }
        | Command::CreateRootFile { .. }
        | Command::InfoExcludeFile { .. }
        | Command::ForgetResolution { .. }
        | Command::ListBranches { .. }
        | Command::GetSwitchConflicts { .. }
        | Command::CountCommitsOnlyOnBranch { .. }
        | Command::BranchCleanup { .. }
        | Command::ListBranchTipTimes { .. }
        | Command::SetIdentity { .. }
        | Command::GetPullDefaults { .. }
        | Command::DeleteBranch { .. }
        | Command::DeleteBranches { .. }
        | Command::RenameBranch { .. }
        | Command::ListWorktrees { .. }
        | Command::RemoveWorktree { .. }
        | Command::PruneWorktrees { .. }
        | Command::ListSubmodules { .. }
        | Command::InitSubmodule { .. }
        | Command::UpdateSubmodule { .. }
        | Command::AddSubmodule { .. }
        | Command::SyncSubmodules { .. }
        | Command::InitAllSubmodules { .. }
        | Command::UpdateAllSubmodules { .. }
        | Command::ListReflogRefs { .. }
        | Command::GetReflog { .. }
        | Command::RestoreReflogEntry { .. }
        | Command::ListRemotes { .. }
        | Command::ListRemoteBranches { .. }
        | Command::GetCurrentUpstream { .. }
        | Command::GetRemoteUpstreams { .. }
        | Command::GetRemoteAuthMode { .. }
        | Command::SaveHttpsCredential { .. }
        | Command::ForgetHttpsCredential { .. }
        | Command::HasHttpsCredential { .. }
        | Command::SetRemoteAuthMode { .. }
        | Command::AddRemote { .. }
        | Command::RenameRemote { .. }
        | Command::UpdateRemoteUrls { .. }
        | Command::RemoveRemote { .. }
        | Command::SetCurrentUpstream { .. }
        | Command::ClearCurrentUpstream { .. }
        | Command::ListTags { .. }
        | Command::CreateTag { .. }
        | Command::DeleteTag { .. }
        | Command::SetNote { .. }
        | Command::ListStashes { .. }
        | Command::SaveStash { .. }
        | Command::StashLines { .. }
        | Command::ApplyStash { .. }
        | Command::PopStash { .. }
        | Command::GetStashFiles { .. }
        | Command::DropStash { .. }
        | Command::GetMergeDefaults { .. }
        | Command::GetMergePreview { .. }
        | Command::GetForcePushPreview { .. }
        | Command::GetConflictHunks { .. }
        | Command::ResolveConflict { .. }
        | Command::AbortMerge { .. }
        | Command::GetMergeMessage { .. }
        | Command::ResolveAddDeleteConflict { .. }
        | Command::MarkResolved { .. }
        | Command::ResolveWholeFile { .. }
        | Command::ResolveWholeFiles { .. }
        | Command::MarkResolvedPaths { .. }
        | Command::PrepareDiffTool { .. }
        | Command::PrepareMergeTool { .. }
        | Command::GetGitTools { .. }
        | Command::GetFileSides { .. }
        | Command::ListRecentAuthors { .. }
        | Command::GetCommitTemplate { .. }
        | Command::CheckMergeTarget { .. }
        | Command::UserCommandValues { .. }
        | Command::ReadFileVersion { .. }
        | Command::GetCommitTree { .. }
        | Command::GetFileAtCommit { .. }
        | Command::SaveFileVersion { .. }
        | Command::RestoreFileVersion { .. }
        | Command::RestoreStashFile { .. }
        | Command::CommitsSince { .. }
        | Command::GetEditRest { .. }
        | Command::AbortRebase { .. }
        | Command::FetchRemote { .. }
        | Command::FetchPullRequest { .. }
        | Command::SetPullRequestBranch { .. }
        | Command::GetHeadInfo { .. }
        | Command::ApplyWithoutCommit { .. }
        | Command::AbortSequence { .. }
        | Command::ResetToCommit { .. }
        | Command::FetchAllRemotes { .. }
        | Command::DetectForgeRepository { .. }
        | Command::SaveForgeToken { .. }
        | Command::ForgetForgeToken { .. }
        | Command::ListPullRequests { .. }
        | Command::CreatePullRequest { .. }
        | Command::GetUndoState { .. }
        | Command::Undo { .. }
        | Command::Redo { .. }
        | Command::ClearUndoHistory { .. } => (Vec::new(), false),
    };
    hooks
        .into_iter()
        .filter(|hook| !(no_verify && SKIPPABLE_HOOKS.contains(hook)))
        .collect()
}

/// Why `command` is refused in Restricted Mode: the first of its hooks that would run.
pub(super) fn refusal(command: &Command, repo: &git2::Repository) -> Option<ErrorDto> {
    let hook = hooks_of(command, repo)
        .into_iter()
        .find(|hook| git_core::hooks::will_run(repo, hook).unwrap_or(true))?;
    Some(ErrorDto::from(format!(
        "The repository's {hook} hook doesn't run in an untrusted workspace. \
         Trust this workspace to run it."
    )))
}
