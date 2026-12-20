use crate::wire::{ErrorDto, ErrorKind};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;

use git_core::blame::BlameLine;
use git_core::branch::BranchInfo;
use git_core::diff::DiffHunk;
use git_core::forge::{ForgeProvider, ForgeRepository};
use git_core::graph::{GraphCommit, GraphSelection};
use git_core::merge::{ConflictSegment, FileConflictChoice, MergeOutcome};
use git_core::rebase::{RebasePlanCommit, RebasePlanEntry, RebaseStepResult};
use git_core::reflog::ReflogEntry;
use git_core::remote::{
    PullOutcome, RemoteInfo, TagInfo, TransferErrorKind, TransferOperation, UpstreamInfo,
};
use git_core::stash::StashEntry;
use git_core::status::StatusEntry;
use git_core::submodule::SubmoduleInfo;
use git_core::worktree::WorktreeInfo;

use crate::credentials::CredentialStore;
#[cfg(not(feature = "forge-fixture-override"))]
use crate::credentials::KeyringCredentialStore;
use crate::pull_requests::{
    CreatePullRequest, ForgeApi, PullRequest, PullRequestList, ReqwestForgeApi,
};

mod atomic_file;
mod background_fetch;
mod bisect;
mod branch;
mod cancel;
mod compare;
mod fetch_all;
mod forge;
mod gate;
mod history;
mod hooks;
mod journal;
mod lifecycle;
mod maintenance;
mod merge;
mod notes;
mod patch;
mod policy;
mod rebase;
mod rebase_store;
mod reflog;
mod registry;
mod remote;
mod restricted;
mod search;
mod sequence_store;
mod stash;
mod state_file;
mod state_lock;
mod status;
mod submodule;
mod tag;
mod tools;
mod transfer_thread;
mod tree;
mod trust;
mod undo;
mod undo_store;
mod worker_loop;
mod worktree;

pub use hooks::{HookEvent, HookSource};
pub use patch::{CommitChange, PatchSource};
pub use rebase::{HistoryEdit, HistoryEditKind};
pub use registry::{display_path, repo_key, OpenedRepository, WorkerRegistry};
pub(crate) use transfer_thread::STALLED_CANCEL_GRACE;
pub use trust::WorkspaceTrust;
pub use undo::{NotRecorded, UndoOutcome, UndoState, UndoStatus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferEvent {
    Started {
        operation_id: String,
        operation: TransferOperation,
    },
    Progress(git_core::remote::TransferProgress),
    /// One remote of a Fetch all failed; sent before the operation's `Completed`.
    RemoteFailed {
        operation_id: String,
        /// `FetchAll`, or `BackgroundFetch` for the fetch the app starts on its own.
        operation: TransferOperation,
        remote_name: String,
        error: TransferErrorKind,
    },
    Completed {
        operation_id: String,
        operation: TransferOperation,
        error: Option<TransferErrorKind>,
        /// The failed `pre-push` hook's output (`error` is `HookFailed`); `None` for every other
        /// outcome. Unlike remote sideband text this comes from the user's own script.
        hook_output: Option<String>,
    },
}

pub(crate) enum Command {
    /// Liveness probe (see `WorkerHandle::is_alive`). Carries no repository work — the dispatch
    /// (`WorkerLoop::dispatch`) only echoes back on `reply`. Used by callers that hold a repo-path -> `Worker`
    /// map (`tauri-app`'s `AppState`, `vscode-sidecar`'s repo map) to detect a worker thread that
    /// already exited, most notably after a panic inside a `Command` match arm unwound the
    /// thread and dropped its `Receiver` (see AUD-2026-09-05-CONC-001).
    Ping {
        reply: Sender<()>,
    },
    /// Test-only: panics immediately inside the dispatch loop, simulating a `git-core` call that
    /// panics inside a `Command` match arm. See `WorkerHandle::crash_for_test`.
    #[cfg(test)]
    PanicNow,
    GetStatus {
        reply: Sender<Result<Vec<StatusEntry>, ErrorDto>>,
    },
    /// `git_core::change_stamp` (#650): the frontend's check for changes made outside the app.
    GetChangeStamp {
        reply: Sender<Result<git_core::change_stamp::ChangeStamp, ErrorDto>>,
    },
    /// `git_core::change_stamp::status_with_stamp` (#841): a refresh's status and stamp from one
    /// scan of the work tree.
    /// `git_core::status::untracked_folder_files` (#845): the files of an untracked folder
    /// listed as one entry.
    ListUntrackedFolder {
        folder: String,
        reply: Sender<Result<Vec<StatusEntry>, ErrorDto>>,
    },
    GetStatusWithStamp {
        reply: Sender<Result<git_core::change_stamp::StatusWithStamp, ErrorDto>>,
    },
    /// One page of the graph (#685): `cursor` `None` starts at the first commit.
    GetCommitGraph {
        limit: usize,
        selection: GraphSelection,
        cursor: Option<String>,
        /// Without a cursor: the rows the client has, which a refresh continues (#835).
        loaded: Option<git_core::graph::LoadedGraph>,
        reply: Sender<Result<git_core::graph::GraphPage, ErrorDto>>,
    },
    LocateCommit {
        revision: String,
        selection: GraphSelection,
        reply: Sender<Result<Option<git_core::locate::CommitLocation>, ErrorDto>>,
    },
    GetMergedCommits {
        merge_id: String,
        limit: usize,
        reply: Sender<Result<Vec<GraphCommit>, ErrorDto>>,
    },
    GetWorkingDiff {
        path: String,
        staged: bool,
        opts: git_core::diff::DiffOptions,
        old_path: Option<String>,
        reply: Sender<Result<Vec<DiffHunk>, ErrorDto>>,
    },
    GetCommitDiff {
        commit_id: String,
        path: String,
        opts: git_core::diff::DiffOptions,
        reply: Sender<Result<Vec<DiffHunk>, ErrorDto>>,
    },
    GetCommitFiles {
        commit_id: String,
        reply: Sender<Result<git_core::diff::CommitFiles, ErrorDto>>,
    },
    GetCommitStats {
        commit_ids: Vec<String>,
        with_files: bool,
        reply: Sender<Result<Vec<git_core::commit_stats::CommitStatsEntry>, ErrorDto>>,
    },
    GetCommitMessage {
        commit_id: String,
        reply: Sender<Result<String, ErrorDto>>,
    },
    GetCommitSignature {
        commit_id: String,
        reply: Sender<Result<git_core::signing::CommitSignature, ErrorDto>>,
    },
    GetTagSignature {
        tag_name: String,
        reply: Sender<Result<git_core::signing::CommitSignature, ErrorDto>>,
    },
    GetCommitDetails {
        commit_id: String,
        reply: Sender<Result<git_core::commit_details::CommitDetails, ErrorDto>>,
    },
    /// #1352: the commit's note in the notes ref Set note writes.
    GetNote {
        commit_id: String,
        reply: Sender<Result<git_core::notes::EditableNote, ErrorDto>>,
    },
    GetBlame {
        commit_id: String,
        path: String,
        reply: Sender<Result<Vec<BlameLine>, ErrorDto>>,
    },
    /// The commits that changed `path` from HEAD, at most `limit`, continuing the worker's walk
    /// for the same HEAD and path within a time budget (#860).
    GetFileHistory {
        path: String,
        limit: usize,
        reply: Sender<Result<git_core::history::FileHistoryPage, ErrorDto>>,
    },
    /// The commits that changed lines `start_line..=end_line` of `path` as it is in `revision`
    /// (a commit id or "HEAD"), at most `limit` (#447), continuing like `GetFileHistory`.
    GetLineHistory {
        revision: String,
        path: String,
        start_line: usize,
        end_line: usize,
        limit: usize,
        reply: Sender<Result<git_core::line_history::LineHistory, ErrorDto>>,
    },
    /// One page of a commit search. `generation` is the `SearchGeneration` value claimed when
    /// the command was queued; once a newer search or `cancel_search` bumps the counter, this
    /// one stops and replies `Search cancelled.`.
    SearchCommits {
        query: String,
        selection: GraphSelection,
        cursor: Option<String>,
        generation: u64,
        reply: Sender<Result<git_core::search::SearchPage, ErrorDto>>,
    },
    /// One chunk of a search's match count (#776), under a search generation like
    /// `SearchCommits`: a newer search page, count or `cancel_search` stops it.
    CountSearchMatches {
        query: String,
        selection: GraphSelection,
        cursor: Option<String>,
        generation: u64,
        reply: Sender<Result<git_core::search::SearchCount, ErrorDto>>,
    },
    GetCommitRenameDiff {
        commit_id: String,
        old_path: String,
        new_path: String,
        opts: git_core::diff::DiffOptions,
        reply: Sender<Result<Vec<DiffHunk>, ErrorDto>>,
    },
    GetRangeFiles {
        from_id: String,
        to_id: String,
        reply: Sender<Result<Vec<git_core::diff::ChangedFile>, ErrorDto>>,
    },
    GetRangeDiff {
        from_id: String,
        to_id: String,
        path: String,
        old_path: Option<String>,
        opts: git_core::diff::DiffOptions,
        reply: Sender<Result<Vec<DiffHunk>, ErrorDto>>,
    },
    GetWorkingTreeCompareFiles {
        commit_id: String,
        reply: Sender<Result<Vec<git_core::diff::ChangedFile>, ErrorDto>>,
    },
    GetWorkingTreeCompareDiff {
        commit_id: String,
        path: String,
        old_path: Option<String>,
        opts: git_core::diff::DiffOptions,
        reply: Sender<Result<Vec<DiffHunk>, ErrorDto>>,
    },
    GetBranchCompareRange {
        ref_name: String,
        reply: Sender<Result<git_core::diff::CompareRange, ErrorDto>>,
    },
    GetCompareCommits {
        left: String,
        right: String,
        cherry_mark: bool,
        limit: usize,
        reply: Sender<Result<git_core::compare_commits::CommitComparison, ErrorDto>>,
    },
    StageFile {
        path: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    UnstageFile {
        path: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #528: several files staged as one undo step, all or nothing.
    StagePaths {
        paths: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #528: several files unstaged as one undo step, all or nothing.
    UnstagePaths {
        paths: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    StageHunk {
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        /// The hunk's lines as displayed: refused when it no longer reads like that (#1494).
        expected_lines: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    UnstageHunk {
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        /// The hunk's lines as displayed: refused when it no longer reads like that (#1494).
        expected_lines: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #1261: the staged text of `path`, for "Edit staged version…".
    ReadStagedText {
        path: String,
        reply: Sender<Result<String, ErrorDto>>,
    },
    /// #1261: saves `text` as `path`'s staged version when it is still `expected`.
    WriteStagedText {
        path: String,
        expected: String,
        text: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    DiscardHunk {
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        /// The hunk's lines as displayed: refused when it no longer reads like that (#1494).
        expected_lines: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    StageLines {
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        line_indices: Vec<u32>,
        expected_lines: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    UnstageLines {
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        line_indices: Vec<u32>,
        expected_lines: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    DiscardLines {
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        line_indices: Vec<u32>,
        expected_lines: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    DiscardFile {
        path: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    DiscardAllUnstaged {
        paths: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #448: a commit's file or hunk reverted or applied in the working tree.
    ApplyCommitChange {
        change: CommitChange,
        reply: Sender<Result<(), ErrorDto>>,
    },
    GetPatch {
        source: PatchSource,
        reply: Sender<Result<Vec<u8>, ErrorDto>>,
    },
    /// #658: a patch file applied to the working tree, also staged, or as commits. As commits it
    /// runs `git am`'s hooks (#747), reported on `events` (`HookSource::Patch`) under
    /// `operation_id`, which `cancel_transfer` stops.
    ApplyPatch {
        content: Vec<u8>,
        how: git_core::patch::PatchApply,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::patch::PatchApplyOutcome, ErrorDto>>,
    },
    /// #658: what a patch file holds and whether it applies; changes nothing.
    PreviewPatch {
        content: Vec<u8>,
        reply: Sender<Result<git_core::patch::PatchPreview, ErrorDto>>,
    },
    IgnorePath {
        pattern: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #528: several patterns added to `.gitignore` in one write and one undo step.
    IgnorePaths {
        patterns: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #1394: patterns added to `$GIT_COMMON_DIR/info/exclude` (this computer only) in one write.
    ExcludePaths {
        patterns: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #1394: `git rm --cached -r` of `paths`, then their patterns ignored, in one undo step.
    StopTracking {
        paths: Vec<String>,
        ignore: Option<(git_core::index_actions::IgnoreFile, Vec<String>)>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #1399: the index entries of `paths` marked executable or not, in one undo step.
    SetExecutable {
        paths: Vec<String>,
        executable: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// Creates a missing `.gitignore` or `.gitattributes` at the work tree root, empty (#624).
    CreateRootFile {
        name: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// The common dir's `info/exclude`, created empty when missing, for the editor (#1418).
    InfoExcludeFile {
        reply: Sender<Result<PathBuf, ErrorDto>>,
    },
    /// `git rerere forget <path>` (#1420).
    ForgetResolution {
        path: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    Commit {
        message: String,
        no_verify: bool,
        /// Appended to `message` before the hooks run (`Co-authored-by` from the commit box).
        trailers: Vec<git_core::commit::Trailer>,
        /// Sign off (#1299): the committer's `Signed-off-by` after the trailers, as `git commit -s`.
        sign_off: bool,
        /// Commit all tracked changes (`-a`) or with no changes (`--allow-empty`, #1349).
        options: git_core::commit::CommitOptions,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::commit::CommitOutcome, ErrorDto>>,
    },
    ListBranches {
        reply: Sender<Result<Vec<BranchInfo>, ErrorDto>>,
    },
    /// `checkout`: switch to the new branch too (`git switch -c`), else only create it (#656).
    CreateBranch {
        name: String,
        start_point: String,
        checkout: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// The files whose local changes keep a switch to `name` from running (#653).
    GetSwitchConflicts {
        name: String,
        reply: Sender<Result<Vec<String>, ErrorDto>>,
    },
    /// How many commits of local branch `name` no other branch has: what deleting it would leave
    /// on no branch (#996).
    CountCommitsOnlyOnBranch {
        name: String,
        reply: Sender<Result<usize, ErrorDto>>,
    },
    /// What Clean up branches offers against `target` (a full ref name; `None`: the default
    /// branch) (#1318).
    BranchCleanup {
        target: Option<String>,
        reply: Sender<Result<git_core::branch::BranchCleanup, ErrorDto>>,
    },
    /// Every local and remote-tracking branch tip's committer time (#1317).
    ListBranchTipTimes {
        reply: Sender<Result<Vec<git_core::branch::BranchTipTime>, ErrorDto>>,
    },
    /// Stashes the local changes, switches to `name` and, with `reapply`, pops them there (#653).
    /// `operation_id` and `events` as for `SwitchBranch`.
    StashAndSwitch {
        name: String,
        reapply: bool,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::branch::StashSwitchOutcome, ErrorDto>>,
    },
    /// Sets `user.name`/`user.email` in the repository's config, or with `global` the user's
    /// global git config (#689).
    SetIdentity {
        name: String,
        email: String,
        global: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// The pull strategy the current branch's git config sets, if any (#652).
    GetPullDefaults {
        reply: Sender<Result<Option<git_core::remote::PullStrategy>, ErrorDto>>,
    },
    /// `operation_id` (`switch-<n>`) is what `cancel_transfer` stops; `events` reports
    /// `post-checkout` (#185).
    SwitchBranch {
        name: String,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    DeleteBranch {
        name: String,
        force: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// Deletes several local branches in one undo step (#1318).
    DeleteBranches {
        names: Vec<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    RenameBranch {
        old_name: String,
        new_name: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ListWorktrees {
        reply: Sender<Result<Vec<WorktreeInfo>, ErrorDto>>,
    },
    CreateWorktree {
        name: String,
        path: PathBuf,
        branch: String,
        start_point: Option<String>,
        /// The new worktree's `post-checkout` is reported on `events` (`HookSource::Checkout`)
        /// under this id, which `cancel_transfer` stops (#1360).
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    RemoveWorktree {
        name: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    PruneWorktrees {
        reply: Sender<Result<(), ErrorDto>>,
    },
    ListSubmodules {
        reply: Sender<Result<Vec<SubmoduleInfo>, ErrorDto>>,
    },
    InitSubmodule {
        path: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    UpdateSubmodule {
        path: String,
        recursive: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    AddSubmodule {
        url: String,
        path: String,
        branch: Option<String>,
        https: Option<crate::clone::HttpsCredentialInput>,
        reply: Sender<Result<bool, ErrorDto>>,
    },
    SyncSubmodules {
        recursive: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    InitAllSubmodules {
        recursive: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    UpdateAllSubmodules {
        recursive: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ListReflogRefs {
        reply: Sender<Result<Vec<String>, ErrorDto>>,
    },
    GetReflog {
        reference: String,
        /// The newest entries to read (#1161).
        limit: usize,
        reply: Sender<Result<Vec<ReflogEntry>, ErrorDto>>,
    },
    RestoreReflogEntry {
        reference: String,
        new_id: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ListRemotes {
        reply: Sender<Result<Vec<RemoteInfo>, ErrorDto>>,
    },
    ListRemoteBranches {
        remote_name: String,
        reply: Sender<Result<Vec<String>, ErrorDto>>,
    },
    GetCurrentUpstream {
        reply: Sender<Result<Option<UpstreamInfo>, ErrorDto>>,
    },
    GetRemoteUpstreams {
        name: String,
        reply: Sender<Result<Vec<UpstreamInfo>, ErrorDto>>,
    },
    GetRemoteAuthMode {
        name: String,
        reply: Sender<Result<Option<git_core::remote::RemoteAuthMode>, ErrorDto>>,
    },
    SaveHttpsCredential {
        remote_name: String,
        username: String,
        token: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ForgetHttpsCredential {
        remote_name: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    HasHttpsCredential {
        remote_name: String,
        reply: Sender<Result<Option<bool>, ErrorDto>>,
    },
    SetRemoteAuthMode {
        remote_name: String,
        mode: git_core::remote::RemoteAuthMode,
        reply: Sender<Result<(), ErrorDto>>,
    },
    AddRemote {
        name: String,
        fetch_url: String,
        push_url: Option<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    RenameRemote {
        old_name: String,
        new_name: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    UpdateRemoteUrls {
        name: String,
        fetch_url: String,
        push_url: Option<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    RemoveRemote {
        name: String,
        clear_upstreams: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    SetCurrentUpstream {
        remote_name: String,
        remote_branch: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ClearCurrentUpstream {
        reply: Sender<Result<(), ErrorDto>>,
    },
    ListTags {
        reply: Sender<Result<Vec<TagInfo>, ErrorDto>>,
    },
    CreateTag {
        name: String,
        message: Option<String>,
        target: Option<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    DeleteTag {
        name: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #1352: writes (`Some`, empty removes) or removes (`None`) a commit's note.
    SetNote {
        commit_id: String,
        message: Option<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ListStashes {
        reply: Sender<Result<Vec<StashEntry>, ErrorDto>>,
    },
    SaveStash {
        options: git_core::stash::StashOptions,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #1320: lines of one hunk of a tracked file's unstaged diff stashed (`git stash push -p`).
    StashLines {
        path: String,
        old_start: u32,
        new_start: u32,
        hunk: git_core::diff::HunkOptions,
        line_indices: Vec<u32>,
        expected_lines: Vec<String>,
        message: Option<String>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ApplyStash {
        index: usize,
        commit_id: String,
        restore_index: bool,
        reply: Sender<Result<git_core::stash::StashApplyOutcome, ErrorDto>>,
    },
    PopStash {
        index: usize,
        commit_id: String,
        restore_index: bool,
        reply: Sender<Result<git_core::stash::StashApplyOutcome, ErrorDto>>,
    },
    GetStashFiles {
        commit_id: String,
        reply: Sender<Result<git_core::stash::StashFiles, ErrorDto>>,
    },
    /// Branch from stash (#1300), its recorded first part: creates `name` at `stash@{index}`'s
    /// commit and switches to it. `WorkerHandle::branch_from_stash` pops the stash after it.
    BranchFromStash {
        name: String,
        index: usize,
        commit_id: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    DropStash {
        index: usize,
        commit_id: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// `operation_id` (`merge-<n>`) and `events`: a fast-forward's or squash's `post-merge`
    /// (#185).
    StartMerge {
        branch_name: String,
        options: git_core::merge::MergeOptions,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<MergeOutcome, ErrorDto>>,
    },
    GetMergeDefaults {
        reply: Sender<Result<git_core::merge::MergeOptions, ErrorDto>>,
    },
    GetMergePreview {
        branch_name: String,
        reply: Sender<Result<git_core::merge::MergePreview, ErrorDto>>,
    },
    /// What force pushing the current branch to `remote_name` would replace (#1493).
    GetForcePushPreview {
        remote_name: String,
        reply: Sender<Result<git_core::force_push::ForcePushPreview, ErrorDto>>,
    },
    #[allow(dead_code)]
    GetConflictHunks {
        path: String,
        reply: Sender<Result<Vec<ConflictSegment>, ErrorDto>>,
    },
    #[allow(dead_code)]
    ResolveConflict {
        path: String,
        resolved_content: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    #[allow(dead_code)]
    AbortMerge {
        reply: Sender<Result<(), ErrorDto>>,
    },
    #[allow(dead_code)]
    GetMergeMessage {
        reply: Sender<Result<Option<String>, ErrorDto>>,
    },
    ResolveAddDeleteConflict {
        path: String,
        choice: FileConflictChoice,
        reply: Sender<Result<(), ErrorDto>>,
    },
    MarkResolved {
        path: String,
        force: bool,
        reply: Sender<Result<git_core::merge::MarkResolvedOutcome, ErrorDto>>,
    },
    ResolveWholeFile {
        path: String,
        side: git_core::merge::ConflictSide,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// #1395: one side's whole file for several conflicted paths.
    ResolveWholeFiles {
        paths: Vec<String>,
        side: git_core::merge::ConflictSide,
        reply: Sender<Result<git_core::resolve_batch::BatchResolution, ErrorDto>>,
    },
    /// #1395: several conflicted paths staged as they are; answers those left with markers.
    MarkResolvedPaths {
        paths: Vec<String>,
        force: bool,
        reply: Sender<Result<Vec<String>, ErrorDto>>,
    },
    PrepareDiffTool {
        path: String,
        source: git_core::tools::DiffSource,
        reply: Sender<Result<git_core::tools::PreparedDiffTool, ErrorDto>>,
    },
    PrepareMergeTool {
        path: String,
        reply: Sender<Result<git_core::tools::PreparedMergeTool, ErrorDto>>,
    },
    GetGitTools {
        reply: Sender<Result<git_core::tools::GitTools, ErrorDto>>,
    },
    /// Both sides of `path` in `source`, for the image preview (`MAX_PREVIEW_BYTES` each).
    GetFileSides {
        path: String,
        source: git_core::tools::DiffSource,
        reply: Sender<Result<git_core::diff::FileSides, ErrorDto>>,
    },
    ListRecentAuthors {
        reply: Sender<Result<Vec<git_core::commit::SignatureInput>, ErrorDto>>,
    },
    /// The commit box's starting text from `commit.template` (#1276).
    GetCommitTemplate {
        reply: Sender<Result<Option<String>, ErrorDto>>,
    },
    CheckMergeTarget {
        path: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// The variables' values for a user command run on `context` (#894).
    UserCommandValues {
        context: git_core::user_command::Context,
        reply: Sender<Result<git_core::user_command::Values, ErrorDto>>,
    },
    ReadFileVersion {
        path: String,
        version: git_core::tools::FileVersion,
        reply: Sender<Result<Option<Vec<u8>>, ErrorDto>>,
    },
    /// One folder of a commit's tree, or a filter's matches (#446).
    GetCommitTree {
        commit_id: String,
        dir: String,
        filter: Option<String>,
        reply: Sender<Result<git_core::tree::TreeListing, ErrorDto>>,
    },
    GetFileAtCommit {
        commit_id: String,
        path: String,
        reply: Sender<Result<git_core::tree::FileContent, ErrorDto>>,
    },
    SaveFileVersion {
        commit_id: String,
        path: String,
        destination: std::path::PathBuf,
        reply: Sender<Result<(), ErrorDto>>,
    },
    RestoreFileVersion {
        commit_id: String,
        path: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    RestoreStashFile {
        stash_id: String,
        path: String,
        untracked: bool,
        reply: Sender<Result<(), ErrorDto>>,
    },
    #[allow(dead_code)]
    CommitsSince {
        onto: String,
        reply: Sender<Result<Vec<RebasePlanCommit>, ErrorDto>>,
    },
    #[allow(dead_code)]
    StartRebase {
        onto: String,
        plan: Vec<RebasePlanEntry>,
        /// The one-click history edit this rebase runs, for its undo label (#473).
        edit: Option<HistoryEdit>,
        /// Skips `pre-rebase`, as `git rebase --no-verify` (#1360).
        no_verify: bool,
        /// A step's signing program is reported on `events` (`HookSource::Pick`) under this
        /// id, which `cancel_transfer` stops (#151).
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<RebaseStepResult, ErrorDto>>,
    },
    /// "Pull with rebase" (#1326): rebases the branch onto `upstream_ref` as `git pull --rebase`
    /// does, or keeping its merges (`pull.rebase=merges`) with `keep_merges`.
    PullRebase {
        upstream_ref: String,
        keep_merges: bool,
        /// As for `StartRebase`.
        no_verify: bool,
        /// As for `StartRebase`.
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<RebaseStepResult, ErrorDto>>,
    },
    #[allow(dead_code)]
    RebaseContinue {
        /// Replaces the message of the step Continue lands (#882).
        message: Option<String>,
        /// What happens to an edit stop's rest (#884); `None` refuses while there is one.
        rest: Option<git_core::rebase::EditRest>,
        /// As for `StartRebase`.
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<RebaseStepResult, ErrorDto>>,
    },
    /// Split a commit (#884): commit what is staged at the edit stop as a part.
    RebaseCommitPart {
        message: String,
        /// As for `StartRebase`.
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    /// The paused edit stop's rest (#884).
    GetEditRest {
        reply: Sender<Result<Vec<String>, ErrorDto>>,
    },
    /// Fold staged changes into `commit_id` (#883).
    FoldStaged {
        commit_id: String,
        /// As for `StartRebase`.
        no_verify: bool,
        /// As for `StartRebase`.
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<RebaseStepResult, ErrorDto>>,
    },
    #[allow(dead_code)]
    AbortRebase {
        reply: Sender<Result<git_core::rebase::RebaseAbort, ErrorDto>>,
    },
    FetchRemote {
        remote_name: String,
        prune: Option<bool>,
        /// Fetch more history, full history or every branch (#1319); `None` for a plain fetch.
        history: Option<git_core::remote::HistoryFetch>,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    PullCurrentUpstream {
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<PullOutcome, ErrorDto>>,
    },
    /// Fetches a pull request's head commit (#1348), reported as a Fetch.
    FetchPullRequest {
        remote_name: String,
        checkout: crate::pull_requests::PullRequestCheckout,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<git_core::remote::PullRequestHead, ErrorDto>>,
    },
    /// Makes or updates pull request `number`'s local branch at `commit_id` (#1348).
    SetPullRequestBranch {
        number: u64,
        source_branch: String,
        commit_id: String,
        upstream: Option<(String, String)>,
        reset: bool,
        reply: Sender<Result<crate::pull_requests::PullRequestBranchOutcome, ErrorDto>>,
    },
    GetHeadInfo {
        reply: Sender<Result<git_core::repo::HeadInfo, ErrorDto>>,
    },
    AmendCommit {
        message: String,
        no_verify: bool,
        /// Replaces the author's name and email (the author time is kept).
        author: Option<git_core::commit::SignatureInput>,
        trailers: Vec<git_core::commit::Trailer>,
        /// Sign off (#1299), as for `Commit`; not with `message_only`.
        sign_off: bool,
        /// Reword… on HEAD (#981): HEAD's tree stays, only the message changes.
        message_only: bool,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::commit::CommitOutcome, ErrorDto>>,
    },
    /// The pick commands' `operation_id` (`pick-<n>`) and `events`: each clean step's
    /// `prepare-commit-msg`, signing and `post-commit` (#183).
    CherryPick {
        commit_id: String,
        mainline: Option<u32>,
        /// Record the origin (`git cherry-pick -x`, #1350).
        options: git_core::pick::PickOptions,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::pick::PickOutcome, ErrorDto>>,
    },
    RevertCommit {
        commit_id: String,
        mainline: Option<u32>,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::pick::PickOutcome, ErrorDto>>,
    },
    CherryPickMany {
        commit_ids: Vec<String>,
        /// As for `CherryPick`; the stored sequence keeps it for Continue.
        options: git_core::pick::PickOptions,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::pick::SequenceOutcome, ErrorDto>>,
    },
    /// Cherry-pick or revert without committing (`-n`, #1350): `commit_ids` oldest first, their
    /// combined change staged, HEAD unmoved, no sequence stored. No hook runs.
    ApplyWithoutCommit {
        kind: git_core::pick::SequenceKind,
        commit_ids: Vec<String>,
        mainline: Option<u32>,
        record_origin: bool,
        reply: Sender<Result<git_core::pick::StagedOutcome, ErrorDto>>,
    },
    RevertMany {
        commit_ids: Vec<String>,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::pick::SequenceOutcome, ErrorDto>>,
    },
    /// Commits the resolved step through the commit hooks (#133): `no_verify` skips the
    /// skippable ones, `operation_id` (`continue-<n>`) is what `cancel_transfer` stops, and
    /// `events` reports each hook.
    ContinueSequence {
        no_verify: bool,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<git_core::pick::SequenceOutcome, ErrorDto>>,
    },
    AbortSequence {
        /// For a terminal sequence: what the user confirmed (#281 review); a stored sequence
        /// ignores it.
        confirmed: Option<git_core::pick::ConfirmedAbort>,
        reply: Sender<Result<git_core::pick::SequenceAbort, ErrorDto>>,
    },
    ResetToCommit {
        commit_id: String,
        mode: git_core::reset::ResetMode,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// Bisect (#1278); `operation_id` (`bisect-<n>`) and `events`: `post-checkout` when HEAD
    /// moved.
    BisectStart {
        bad: String,
        good: Option<String>,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    BisectMark {
        mark: git_core::bisect::BisectMark,
        commit_id: String,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    BisectReset {
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    /// `operation_id` (`checkout-<n>`) and `events`: `post-checkout` (#185).
    CheckoutCommit {
        commit_id: String,
        operation_id: cancel::OperationId,
        events: Sender<HookEvent>,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ForcePushCurrentBranch {
        remote_name: String,
        no_verify: bool,
        /// The leases the confirmation showed (#1493): refused when a remote-tracking branch
        /// moved since.
        leases: Vec<git_core::force_push::ShownLease>,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    PushCurrentBranch {
        remote_name: String,
        no_verify: bool,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    PushTags {
        remote_name: String,
        names: Vec<String>,
        no_verify: bool,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    /// Push up to a commit (#1398).
    PushCommit {
        remote_name: String,
        commit_id: String,
        remote_branch: Option<String>,
        no_verify: bool,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    /// Push notes (#1377).
    PushNotes {
        remote_name: String,
        no_verify: bool,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    FetchAllRemotes {
        prune: Option<bool>,
        /// `None` for the user's Fetch all; `Some` for the "Fetch automatically" tick (see
        /// `WorkerHandle::background_fetch`), whose `prune` is the command's.
        background: Option<background_fetch::BackgroundFetchOptions>,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    PushBranch {
        remote_name: String,
        local_branch: String,
        remote_branch: String,
        set_upstream: bool,
        no_verify: bool,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    DeleteRemoteBranch {
        remote_name: String,
        branch_name: String,
        no_verify: bool,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    DeleteRemoteTag {
        remote_name: String,
        tag_name: String,
        no_verify: bool,
        operation_id: cancel::OperationId,
        events: Sender<TransferEvent>,
        reply: Sender<Result<String, ErrorDto>>,
    },
    DetectForgeRepository {
        reply: Sender<Result<Vec<ForgeRepository>, ErrorDto>>,
    },
    SaveForgeToken {
        provider: ForgeProvider,
        account: String,
        token: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ForgetForgeToken {
        provider: ForgeProvider,
        account: String,
        reply: Sender<Result<(), ErrorDto>>,
    },
    ListPullRequests {
        remote_name: String,
        account: String,
        reply: Sender<Result<PullRequestList, ErrorDto>>,
    },
    CreatePullRequest {
        remote_name: String,
        account: String,
        create: CreatePullRequest,
        reply: Sender<Result<PullRequest, ErrorDto>>,
    },
    GetUndoState {
        reply: Sender<Result<UndoStatus, ErrorDto>>,
    },
    Undo {
        /// The id of the step meant (#1490); `None` undoes the newest, whichever it is.
        expected: Option<String>,
        reply: Sender<Result<UndoOutcome, ErrorDto>>,
    },
    Redo {
        reply: Sender<Result<UndoOutcome, ErrorDto>>,
    },
    /// Forgets the undo history and removes its refs (#1123).
    ClearUndoHistory {
        reply: Sender<Result<(), ErrorDto>>,
    },
}

pub use cancel::CancelRegistry;

/// The generation of the newest commit search. A running search whose generation is no longer
/// current stops, so a newer search (or `cancel_search`) supersedes any older one, queued or
/// running. A side channel for the same reason as `CancelRegistry`: a cancel sent as a
/// `Command` would queue behind the very search it is meant to stop.
pub type SearchGeneration = Arc<AtomicU64>;

pub struct Worker {
    tx: Sender<Command>,
    cancelled: CancelRegistry,
    search_generation: SearchGeneration,
    workdir: Option<PathBuf>,
    git_dir: PathBuf,
    journal: Arc<crate::oplog::Journal>,
    /// Shared with the worker thread — see `lifecycle`.
    lifecycle: Arc<lifecycle::Lifecycle>,
}

/// Cheap, cloneable handle to a `Worker`'s command channel.
///
/// Callers clone this out of shared state and drop the lock *before* blocking on a
/// reply, so a slow (or wedged) repository operation can't serialize unrelated commands.
#[derive(Clone)]
pub struct WorkerHandle {
    /// The read lane's requests, and the channel every request goes through.
    reads: ReadHandle,
    /// Shared with the worker thread — see `CancelRegistry`.
    cancelled: CancelRegistry,
    /// Shared with the worker thread — see `SearchGeneration`.
    search_generation: SearchGeneration,
    /// The work tree root, captured at spawn (`None` for a bare repository).
    workdir: Option<PathBuf>,
    /// The repository's git folder, captured at spawn: what reads that open a repository of
    /// their own, off the worker (the archive export, #1303), open.
    git_dir: PathBuf,
    /// The repository's operation log (#887), shared with the worker thread.
    journal: Arc<crate::oplog::Journal>,
}

/// The part of a `WorkerHandle` that can only send the read lane's commands (#734): the ones the
/// worker also runs while it waits for a fetch, pull or push (`worker_loop/read.rs`). The
/// desktop app sends these through a gate of their own, so they don't queue behind a pull that
/// holds the main one. A `WorkerHandle` dereferences to it, so every read is also a method of the
/// full handle.
#[derive(Clone)]
pub struct ReadHandle {
    tx: Sender<Command>,
    /// The repository's git folder, to tell whether a missing object is one a partial clone
    /// hasn't downloaded (#1472).
    git_dir: Arc<PathBuf>,
}

impl std::ops::Deref for WorkerHandle {
    type Target = ReadHandle;

    fn deref(&self) -> &ReadHandle {
        &self.reads
    }
}

/// Finds the `ForgeRepository` for a named remote. Returns a secret-free, static error (never
/// the raw remote URL or any detection detail) when the remote isn't a supported, unambiguous
/// forge repository — callers must check this before ever touching `PullRequestService`, so an
/// unsupported/ambiguous remote never causes an HTTP request.
impl Worker {
    /// Production entry point: constructs the real OS-keychain credential store. Behind the
    /// `forge-fixture-override` feature (E2E builds only — see `Cargo.toml`'s doc comment on
    /// that feature and `credentials.rs`'s `InMemoryCredentialStore`), an in-memory store is
    /// used instead so the E2E binary never touches a real OS keychain/D-Bus secrets service.
    /// Without the feature this function is exactly the line below — same as before that
    /// feature existed — so a release build's behavior is unchanged.
    pub fn spawn(path: PathBuf) -> Result<Self, String> {
        Self::spawn_with_trust(path, WorkspaceTrust::default())
    }

    /// `spawn` for a workspace whose trust `trust` follows (see `WorkspaceTrust`).
    #[cfg(not(feature = "forge-fixture-override"))]
    pub fn spawn_with_trust(path: PathBuf, trust: WorkspaceTrust) -> Result<Self, String> {
        Self::spawn_paused(
            path,
            KeyringCredentialStore,
            ReqwestForgeApi::new(),
            None,
            trust,
        )
    }

    #[cfg(feature = "forge-fixture-override")]
    pub fn spawn_with_trust(path: PathBuf, trust: WorkspaceTrust) -> Result<Self, String> {
        Self::spawn_paused(
            path,
            crate::credentials::InMemoryCredentialStore::default(),
            ReqwestForgeApi::new(),
            None,
            trust,
        )
    }

    /// Constructs the worker's credential store and forge HTTP transport by dependency
    /// injection, so tests can supply in-memory/fake implementations at both external seams
    /// (the OS keychain and the forge HTTP transport) instead of a real keychain or a live
    /// GitHub/Bitbucket account.
    #[cfg(test)]
    fn spawn_with<S, A>(path: PathBuf, credential_store: S, forge_api: A) -> Result<Self, String>
    where
        S: CredentialStore + Send + Sync + 'static,
        A: ForgeApi + Send + Sync + 'static,
    {
        Self::spawn_paused(
            path,
            credential_store,
            forge_api,
            None,
            WorkspaceTrust::default(),
        )
    }

    /// Test-only: a worker that stops after an armed command, before its undo `finish`, until
    /// the test lets it go (see `PauseControl`), to make cross-worker races deterministic.
    #[cfg(test)]
    pub(crate) fn spawn_with_pause_before_finish(path: PathBuf) -> (Self, PauseControl) {
        Self::spawn_with_pause(path, PausePoint::BeforeFinish)
    }

    /// Test-only: a worker that stops when an armed command first finds the state lock busy,
    /// before its wait starts, until the test lets it go (see `PauseControl`, #274). The test
    /// knows the worker is waiting, and the wait can't run out while the test works.
    #[cfg(test)]
    pub(crate) fn spawn_with_pause_on_lock_wait(path: PathBuf) -> (Self, PauseControl) {
        Self::spawn_with_pause(path, PausePoint::LockWait)
    }

    /// Test-only: a worker that stops once an armed command has released the state lock, before
    /// the work it does without it (a new worktree's checkout, #198), until the test lets it go.
    #[cfg(test)]
    pub(crate) fn spawn_with_pause_unlocked(path: PathBuf) -> (Self, PauseControl) {
        Self::spawn_with_pause(path, PausePoint::Unlocked)
    }

    #[cfg(test)]
    fn spawn_with_pause(path: PathBuf, point: PausePoint) -> (Self, PauseControl) {
        let (hook, control) = PauseHook::new(point);
        // The credential store `spawn` uses; these tests never touch it.
        #[cfg(not(feature = "forge-fixture-override"))]
        let store = KeyringCredentialStore;
        #[cfg(feature = "forge-fixture-override")]
        let store = crate::credentials::InMemoryCredentialStore::default();
        let worker = Self::spawn_paused(
            path,
            store,
            ReqwestForgeApi::new(),
            Some(hook),
            WorkspaceTrust::default(),
        )
        .unwrap();
        (worker, control)
    }

    fn spawn_paused<S, A>(
        path: PathBuf,
        credential_store: S,
        forge_api: A,
        pause: Option<PauseHook>,
        trust: WorkspaceTrust,
    ) -> Result<Self, String>
    where
        S: CredentialStore + Send + Sync + 'static,
        A: ForgeApi + Send + Sync + 'static,
    {
        let repo_path = path;
        let repo = git_core::repo::open(&repo_path).map_err(|error| error.to_string())?;
        #[cfg(test)]
        tests::add_user_config(&repo);
        let workdir = repo.workdir().map(std::path::Path::to_path_buf);
        let git_dir = repo.path().to_path_buf();
        let key = registry::key_of(&repo);
        let journal = crate::oplog::journal(&key);
        let worker_journal = Arc::clone(&journal);
        let (tx, rx) = mpsc::channel::<Command>();
        let cancelled = CancelRegistry::default();
        let search_generation: SearchGeneration = Arc::new(AtomicU64::new(0));
        let worker_search_generation = Arc::clone(&search_generation);
        let lifecycle = Arc::new(lifecycle::Lifecycle::default());
        let worker_lifecycle = Arc::clone(&lifecycle);

        // Named after its repository, so a panic's log entry says whose worker died (#1491).
        thread::Builder::new()
            .name(crate::diagnostics::worker_thread_name(&key))
            .spawn(move || {
                worker_loop::WorkerLoop::new(
                    repo_path,
                    repo,
                    rx,
                    worker_search_generation,
                    credential_store,
                    forge_api,
                    pause,
                    worker_journal,
                    worker_lifecycle,
                    trust,
                )
                .run();
            })
            .map_err(|error| format!("Couldn't start the repository's worker: {error}"))?;

        Ok(Worker {
            tx,
            cancelled,
            search_generation,
            workdir,
            git_dir,
            journal,
            lifecycle,
        })
    }

    /// Stops the worker when the app exits (#965, see `lifecycle`): it finishes the command it
    /// is running and starts no other; a command sent later is answered `WorkerStopped`. Waits
    /// up to `grace` for the running command and returns whether it finished (or none ran).
    pub fn stop(&self, grace: std::time::Duration) -> bool {
        self.lifecycle.request_stop();
        self.lifecycle.wait_idle(std::time::Instant::now() + grace)
    }

    /// A cloneable handle to this worker, cheap enough to take out of a mutex guard.
    pub fn handle(&self) -> WorkerHandle {
        WorkerHandle {
            reads: ReadHandle {
                tx: self.tx.clone(),
                git_dir: Arc::new(self.git_dir.clone()),
            },
            cancelled: self.cancelled.clone(),
            search_generation: Arc::clone(&self.search_generation),
            workdir: self.workdir.clone(),
            git_dir: self.git_dir.clone(),
            journal: Arc::clone(&self.journal),
        }
    }
}

/// Where a test-only `PauseHook` stops the worker.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PausePoint {
    /// Between a command and its undo `finish` (`Worker::spawn_with_pause_before_finish`).
    BeforeFinish,
    /// When a command first finds the state lock busy, before its wait starts
    /// (`Worker::spawn_with_pause_on_lock_wait`, #274).
    LockWait,
    /// After a command released the state lock, before the work it does without it
    /// (`Worker::spawn_with_pause_unlocked`, #198).
    Unlocked,
}

/// Test-only pause of the worker at one `PausePoint`. Uninhabited outside tests, so the loop's
/// checks compile away.
#[cfg(not(test))]
enum PauseHook {}

#[cfg(not(test))]
impl PauseHook {
    fn pause_here(&self, _point: PausePoint) {
        match *self {}
    }

    fn record_lock_wait(&self, _wait: std::time::Duration) {
        match *self {}
    }
}

#[cfg(test)]
struct PauseHook {
    point: PausePoint,
    armed: Arc<std::sync::atomic::AtomicBool>,
    reached: Sender<()>,
    go: std::sync::Mutex<mpsc::Receiver<()>>,
    lock_waits: Arc<std::sync::Mutex<Vec<std::time::Duration>>>,
}

#[cfg(test)]
impl PauseHook {
    fn new(point: PausePoint) -> (Self, PauseControl) {
        let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (reached_tx, reached_rx) = mpsc::channel();
        let (go_tx, go_rx) = mpsc::channel();
        let lock_waits = Arc::default();
        (
            Self {
                point,
                armed: Arc::clone(&armed),
                reached: reached_tx,
                go: std::sync::Mutex::new(go_rx),
                lock_waits: Arc::clone(&lock_waits),
            },
            PauseControl {
                armed,
                reached: reached_rx,
                go: go_tx,
                lock_waits,
            },
        )
    }

    fn pause_here(&self, point: PausePoint) {
        if point == self.point && self.armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            let _ = self.reached.send(());
            let _ = self.go.lock().unwrap().recv();
        }
    }

    /// Notes how long a locked command was to wait for the state lock (#736).
    fn record_lock_wait(&self, wait: std::time::Duration) {
        self.lock_waits.lock().unwrap().push(wait);
    }
}

/// Drives a `PauseHook` from a test: `arm` before sending the command to pause, then
/// `wait_reached` (the worker stopped at the hook's `PausePoint`) and `go`. `lock_waits` lists
/// how long each locked command was to wait for the state lock, armed or not.
#[cfg(test)]
pub(crate) struct PauseControl {
    armed: Arc<std::sync::atomic::AtomicBool>,
    reached: mpsc::Receiver<()>,
    go: Sender<()>,
    lock_waits: Arc<std::sync::Mutex<Vec<std::time::Duration>>>,
}

#[cfg(test)]
impl PauseControl {
    pub fn arm(&self) {
        self.armed.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn wait_reached(&self) {
        self.reached
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the paused command never reached its pause point");
    }

    pub fn go(&self) {
        self.go.send(()).unwrap();
    }

    /// The wait each locked command chose so far, in order (#736).
    pub fn lock_waits(&self) -> Vec<std::time::Duration> {
        self.lock_waits.lock().unwrap().clone()
    }
}

impl ReadHandle {
    /// Sends the command `build` makes around a fresh reply channel and waits for its reply.
    /// Every request goes through here, so a stopped worker always answers the same
    /// `ErrorKind::WorkerStopped` errors (#527).
    fn send<T>(
        &self,
        build: impl FnOnce(Sender<Result<T, ErrorDto>>) -> Command,
    ) -> Result<T, ErrorDto> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(build(reply))
            .map_err(|_| ErrorDto::worker_stopped())?;
        rx.recv()
            .map_err(|_| ErrorDto::worker_stopped_before_replying())?
            .map_err(|error| self.explained(error))
    }

    /// `error`, except that an object missing from a partial clone says that the clone hasn't
    /// downloaded it and how to get it (#1472). Asked only on such an error, so a clone that
    /// became partial or full since the worker started counts as it is now.
    fn explained(&self, error: ErrorDto) -> ErrorDto {
        if error.kind == ErrorKind::MissingObject
            && git2::Repository::open(self.git_dir.as_path())
                .is_ok_and(|repo| git_core::partial_clone::is_partial_clone(&repo))
        {
            ErrorDto::new(
                ErrorKind::MissingObject,
                git_core::partial_clone::missing_object_message(&error.message),
            )
        } else {
            error
        }
    }

    /// A read lane request: `send` for the methods of `ReadHandle`, whose commands must all be
    /// `Lane::Read` (checked in debug builds, so the worker tests check every method they reach).
    pub(crate) fn read<T>(
        &self,
        build: impl FnOnce(Sender<Result<T, ErrorDto>>) -> Command,
    ) -> Result<T, ErrorDto> {
        self.send(|reply| {
            let command = build(reply);
            debug_assert!(
                policy::of(&command).lane == policy::Lane::Read,
                "a ReadHandle method sends a main-lane command"
            );
            command
        })
    }
}

impl WorkerHandle {
    /// A request of any lane (see `ReadHandle::send`).
    pub(crate) fn request<T>(
        &self,
        build: impl FnOnce(Sender<Result<T, ErrorDto>>) -> Command,
    ) -> Result<T, ErrorDto> {
        self.reads.send(build)
    }

    /// The read lane's requests alone, for a caller that sends them through a gate of their own.
    pub fn reads(&self) -> ReadHandle {
        self.reads.clone()
    }

    /// True if the worker thread behind this handle is still running.
    ///
    /// `std::sync::mpsc::Sender::send` only ever fails once the paired `Receiver` has been
    /// dropped, which is exactly what happens when a panic inside a `Command` match arm unwinds
    /// the dispatch loop's thread — the `Receiver` it owns (`WorkerLoop::run`'s queue) drops as the
    /// stack unwinds. Sending a `Ping` and checking the `send` result (not waiting for the
    /// reply) detects that disconnection immediately, without blocking on a worker that is alive
    /// but simply busy with a slow command ahead of this one in the queue.
    pub fn is_alive(&self) -> bool {
        let (reply, _reply_rx) = mpsc::channel();
        self.reads.tx.send(Command::Ping { reply }).is_ok()
    }

    /// Asks the in-flight transfer identified by `operation_id` to stop.
    ///
    /// Writes straight into the shared `CancelRegistry` — **never** through `self.tx`. A
    /// `Command` would be queued behind the blocking transfer itself and only be read once that
    /// transfer had already finished, which is exactly what this must not do. The `git2`
    /// progress callbacks poll this set from inside the blocked call and abort the transfer.
    ///
    /// A cancel for an ID this worker has not handed out, or whose command it is done with (a
    /// late click after the operation finished), is dropped (#219). The registry also keeps a
    /// cancel for a command that is still queued, defensively: the UI only learns an ID once
    /// the operation has started.
    pub fn cancel_transfer(&self, operation_id: &str) {
        self.cancelled.cancel(operation_id);
    }

    /// Up to `limit` entries of this repository's operation log older than entry `before` (all
    /// when `None`), newest first (#887). Read straight from the log, never through the worker's
    /// queue, so an open log shows a long operation while it runs.
    pub fn operation_log(&self, before: Option<u64>, limit: usize) -> crate::oplog::OperationPage {
        self.journal.page(before, limit)
    }

    /// Test-only: crashes the worker thread from inside its dispatch loop, the same failure mode
    /// a panicking `git-core` call inside a `Command` match arm would trigger. See
    /// `Command::PanicNow`.
    #[cfg(test)]
    pub(crate) fn crash_for_test(&self) {
        let _ = self.reads.tx.send(Command::PanicNow);
    }
}

#[cfg(test)]
mod tests;

/// #172: the worker holds the state lock across commands that can end an operation.
#[cfg(test)]
mod state_lock_tests;

#[cfg(test)]
mod policy_tests;
