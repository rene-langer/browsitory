// Generated from the shared wire DTOs (crates/repo-service/src/wire.rs) by ts-rs.
// Do not edit. Regenerate: UPDATE_TRANSPORT_METHODS=1 cargo test -p repo-service wire_bindings_are_current

export type AppearanceSettings = { codeFont: string | null, codeFontSize: number | null, uiSize: UiSize, tabSize: number, dateFormat: DateFormat, timeFormat: TimeFormat, };

export type ArchiveFormat = "Zip" | "TarGz";

export type ArchiveOutcome = { path: string, format: ArchiveFormat, files: number, };

export type ArchiveProgress = { operationId: string, 
/**
 * Files and symlinks written so far.
 */
done: number, total: number, };

export type ArchiveRequest = { 
/**
 * Chosen by the frontend; the progress events carry it.
 */
operationId: string, commitId: string, 
/**
 * A folder of the commit, `null` for the whole tree.
 */
folder: string | null, 
/**
 * The folder every path goes in, `""` for none.
 */
prefix: string, 
/**
 * The format chosen; a picked name ending in `.zip`, `.tar.gz` or `.tgz` wins.
 */
format: ArchiveFormat, 
/**
 * The file name the save dialog offers.
 */
suggestedName: string, };

export type BatchResolution = { 
/**
 * The conflicts left as they are: symbolic links and submodules, which only git resolves.
 */
leftOut: Array<string>, };

export type BisectInfo = { 
/**
 * A branch name, or a commit id when the bisect started on a detached HEAD.
 */
startedFrom: string, 
/**
 * The session's terms: "bad" and "good" unless started with others (#1278).
 */
termBad: string, termGood: string, bad: string | null, good: Array<string>, skipped: Array<string>, 
/**
 * The first bad commit, once found.
 */
firstBad: string | null, 
/**
 * Only skipped commits are left: the first bad commit is one of these.
 */
possibleFirstBad: Array<string>, 
/**
 * git's "N revisions left to test after this (roughly M steps)", while HEAD is the commit
 * to test.
 */
progress: BisectProgress | null, 
/**
 * Started with options only a terminal continues: marks are refused, Reset works.
 */
terminalOnly: boolean, };

export type BisectMark = "Good" | "Bad" | "Skip";

export type BisectProgress = { revisionsLeft: number, steps: number, };

export type Blame = { commits: Array<BlameCommit>, lines: Array<BlameLine>, };

export type BlameCommit = { commitId: string, shortId: string, authorName: string, timestamp: number, 
/**
 * The file before this commit (#1302), for "Blame before this change": `null` where the
 * commit added the file.
 */
previous: BlamePrevious | null, 
/**
 * The commit is a shallow boundary (#1319): its parents aren't downloaded, so its lines may
 * be older than it. Absent otherwise.
 */
boundary?: boolean, };

export type BlameLine = { content: string, 
/**
 * The line's commit: its index in `BlameDto::commits`.
 */
commit: number, 
/**
 * The line's number (1-based) in its commit's version of the file (#1302).
 */
origLine: number, };

export type BlamePrevious = { commitId: string, path: string, };

export type BranchCleanup = { 
/**
 * Full ref name; `null` when there is no default branch.
 */
target: string | null, 
/**
 * Full ref names.
 */
targets: Array<string>, merged: Array<string>, gone: Array<GoneBranch>, };

export type BranchInfo = { name: string, isCurrent: boolean, upstream: string | null, ahead: number | null, behind: number | null, 
/**
 * The upstream's tracking ref is gone (`[gone]` in `git branch -vv`, #1318).
 */
upstreamGone: boolean, 
/**
 * The upstream as git names it (`%(upstream:short)`, #1412): its tracking ref's short name,
 * `main` for a local upstream; null without one or when no fetch refspec maps it.
 */
trackingName: string | null, };

export type BranchTipTime = { refName: string, time: number, };

export type ChangeStamp = { refs: string, workTree: string, };

export type ChangedFile = { path: string, oldPath: string | null, };

export type CollapsedMerge = { mergeId: string, mergePosition: number, offset: number, };

export type CommitChangeRequest = { commitId: string, path: string, oldPath: string | null, 
/**
 * `null`: the whole file.
 */
hunk: CommitHunk | null, 
/**
 * Revert the change rather than apply it.
 */
reverse: boolean, 
/**
 * Also stage the result.
 */
stage: boolean, };

export type CommitComparison = { 
/**
 * On the left revision, not on the right one.
 */
left: CompareSide, 
/**
 * On the right revision, not on the left one.
 */
right: CompareSide, };

export type CommitDetails = { author: CommitPerson, committer: CommitPerson, branches: Array<string>, remoteBranches: Array<string>, tags: Array<string>, complete: boolean, notes: Array<CommitNote>, 
/**
 * The nearest tag before the commit, as `git describe --tags` finds it (#1323); `null` when
 * no tag is reachable or `describeComplete` is `false`.
 */
describe: Describe | null, 
/**
 * `false` when the time limit ran out before the nearest tag was found.
 */
describeComplete: boolean, };

export type CommitFiles = { files: Array<ChangedFile>, 
/**
 * Too many removed and added files for `diff.renameLimit`: only unchanged moves paired.
 */
renamesSkipped: boolean, };

export type CommitHunk = { oldStart: number, newStart: number, contextLines: number, algorithm: DiffAlgorithm, };

export type CommitLocation = { commitId: string, position: number | null, branches: Array<string>, remoteBranches: Array<string>, 
/**
 * The collapsed merge that holds the commit (#617); left out when there is none.
 */
merge?: CollapsedMerge, };

export type CommitMessageSettings = { summaryLimit: number, bodyRulers: Array<number>, showRuler: boolean, spellCheck: boolean, };

export type CommitNote = { notesRef: string, message: string, };

export type CommitOutcome = { "kind": "Committed", commitId: string, } | { "kind": "HookFailed", hook: string, output: string, };

export type CommitPerson = { name: string, email: string, timestamp: number, };

export type CommitSignature = { status: SignatureStatus, format: SignatureFormat | null, signer: string | null, key: string | null, detail: string | null, };

export type CommitStats = { filesChanged: number, insertions: number, deletions: number, 
/**
 * Empty unless `withFiles` asked for them.
 */
files: Array<FileStats>, };

export type CommitStatsEntry = { commitId: string, stats: CommitStats | null, };

export type CompareRange = { fromId: string, toId: string, };

export type CompareSide = { 
/**
 * The newest commits of the side, at most the limit asked for.
 */
commits: Array<ComparedCommit>, 
/**
 * How many commits the side has in all.
 */
total: number, };

export type ComparedCommit = { commit: GraphCommit, 
/**
 * The commit of the other side with the same change (cherry mark), or `null`.
 */
equivalent: string | null, };

export type ConfirmedAbort = { headId: string, startedAt: string, rewinds: boolean, commitsToRemove: number, pausedOnConflict: boolean, };

export type ConflictSegment = { "kind": "Clean", content: string, } | { "kind": "Conflict", ours: string, base: string, theirs: string, };

export type ConflictSide = "Ours" | "Theirs";

export type CreatePullRequest = { title: string, description: string | null, sourceBranch: string, targetBranch: string, };

export type DateFormat = "Iso" | "System";

export type Describe = { tag: string, tagCommitId: string, distance: number, 
/**
 * `<tag>-<distance>-g<abbreviated id>`, or the tag alone at distance 0.
 */
text: string, };

export type DiffAlgorithm = "Default" | "Patience" | "Minimal";

export type DiffHunk = { oldStart: number, oldLines: number, newStart: number, newLines: number, lines: Array<DiffLine>, };

export type DiffLine = { origin: DiffLineOrigin, content: string, };

export type DiffLineOrigin = "Add" | "Remove" | "Context";

export type DiffOptions = { ignoreWhitespace: boolean, contextLines: number, algorithm: DiffAlgorithm, 
/**
 * "Load diff anyway" (#1066): diff the file whatever its size. Absent is `false`: a file
 * over `git_core::diff::DIFF_SIZE_LIMIT` is then the `DiffTooLarge` error.
 */
noSizeLimit?: boolean, };

export type DiffSettings = { ignoreWhitespace: boolean, contextLines: number, syntaxHighlight: boolean, wordWrap: WordWrap, algorithm: DiffAlgorithm, showWhitespace: boolean, expandUntracked: boolean, 
/**
 * The width from which the diff view's Auto layout shows split (#1256), in pixels; clamped
 * to `AUTO_SPLIT_WIDTHS`.
 */
autoSplitWidth: number, };

export type DiffSource = { "kind": "Unstaged" } | { "kind": "Staged", oldPath: string | null, } | { "kind": "Commit", commitId: string, oldPath: string | null, } | { "kind": "Range", fromId: string, toId: string | null, oldPath: string | null, };

export type EditRest = "Commit" | "Discard";

export type EditableNote = { notesRef: string, message: string | null, };

export type ErrorKind = "Other" | "WorkerStopped" | "CredentialStoreFailure" | "DirtyWorktree" | "PullFailed" | "Cancelled" | "AddDeleteConflict" | "InvalidSearchQuery" | "PermissionDenied" | "LocalChanges" | "MissingIdentity" | "RestLeft" | "DiffTooLarge" | "BlameUnavailable" | "LockHeld" | "NotFastForward" | "MissingCredential" | "HookFailed" | "MissingObject";

export type ExternalToolSettings = { editor: string | null, terminal: string | null, };

export type FastForwardMode = "Allow" | "Never" | "Only";

export type FetchSettings = { autoFetchMinutes: number, };

export type FileConflictChoice = "Ours" | "Theirs" | "Delete";

export type FileContent = { "kind": "Text", size: number, text: string, } | { "kind": "Image", size: number, base64: string, mime: string, } | { "kind": "Binary", size: number, } | { "kind": "TooLarge", size: number, };

export type FileHistoryEntry = { commit: GraphCommit, path: string, oldPath: string | null, };

export type FileHistoryPage = { 
/**
 * The first `limit` entries, or fewer when the call's time budget ran out first.
 */
entries: Array<FileHistoryEntry>, 
/**
 * The file's history ended: no older entry exists.
 */
complete: boolean, };

export type FileSide = { "kind": "Missing" } | { "kind": "TooLarge", size: number, } | { "kind": "Loaded", size: number, base64: string, mime: string | null, };

export type FileSides = { old: FileSide, new: FileSide, };

export type FileStats = { path: string, 
/**
 * The path before a rename (#709); `null` otherwise.
 */
oldPath: string | null, insertions: number, deletions: number, binary: boolean, };

export type FontFamily = { name: string, monospace: boolean, };

export type ForcePushLease = { destination: string, tip: string | null, };

export type ForcePushPreview = { targets: Array<ForcePushTarget>, };

export type ForcePushTarget = { destination: string, tracking: string | null, tip: string | null, rewritten: LostCommits, foreign: LostCommits, };

export type ForgeProvider = "GitHub" | "Bitbucket";

export type ForgeRepository = { provider: ForgeProvider, host: string, owner: string, name: string, remoteName: string, };

export type GitConfigSource = "System" | "Xdg" | "Global" | "Local" | "Worktree" | "Other";

export type GitToolInfo = { name: string, command: string | null, source: GitConfigSource, viaMergeTool: boolean, problem: string | null, };

export type GitTools = { diffTool: GitToolInfo | null, mergeTool: GitToolInfo | null, };

export type GoneBranch = { name: string, upstream: string, commitsOnly: number, };

export type GraphCommit = { id: string, shortId: string, summary: string, authorName: string, authorEmail: string, 
/**
 * The commit date.
 */
timestamp: number, 
/**
 * The author date (#1255).
 */
authorTimestamp: number, parentIds: Array<string>, branchRefs: Array<string>, remoteBranchRefs: Array<string>, tags: Array<string>, 
/**
 * Only on a merge row of a first-parent graph (#617): the commits its other parents brought
 * in, which `getMergedCommits` lists. Left out everywhere else.
 */
mergedCount?: number, 
/**
 * The commit is a shallow boundary (#1319): its parents aren't downloaded. Absent
 * otherwise.
 */
shallow?: boolean, };

export type GraphOrder = "Default" | "CommitDate" | "AuthorDate";

export type GraphPage = { commits: Array<GraphCommit>, 
/**
 * `null` once the walk is done.
 */
nextCursor: string | null, 
/**
 * The cursor belonged to another walk: no commits, load the graph from the start.
 */
stale: boolean, 
/**
 * The walk and the badges' version the rows come from: a refresh passes them back as
 * `LoadedGraph` (#835).
 */
walk: string, badges: string, 
/**
 * Only for a refresh with `loaded` that could continue the loaded rows: how the refreshed
 * rows are made of `commits` and those rows. `null`: `commits` are the rows.
 */
refresh: GraphRefresh | null, };

export type GraphRefresh = { layout: Array<GraphSegment>, badges: Array<RowBadges>, };

export type GraphSegment = { "kind": "New", count: number, } | { "kind": "Kept", from: number, count: number, };

export type GraphSelection = { 
/**
 * Local branch names: `null` walks every local branch, `[]` none of them.
 */
local: Array<string> | null, 
/**
 * Remote-tracking branches as `<remote>/<branch>`; required, `[]` walks no remote branch.
 */
remote: Array<string>, 
/**
 * "Collapse merges" (#617): the graph and `locateCommit` follow first parents from every
 * selected tip; `searchCommits` ignores it. Absent is `false`.
 */
firstParent?: boolean, 
/**
 * The order of the graph, `locateCommit` and `searchCommits` (#1255). Absent is
 * `"Default"`.
 */
order?: GraphOrder, };

export type HeadInfo = { headId: string | null, detachedAt: string | null, headPushed: boolean, 
/**
 * With `push.autoSetupRemote`, the remote Push publishes the current branch to, setting its
 * upstream, while it has none (#1296); absent when Push asks where.
 */
autoPushRemote?: string, operation: OperationKind | null, 
/**
 * `operation`'s changes are already in HEAD; only git's state files are left (#240). The next
 * commit or amend clears them, and the commit box isn't pre-filled with the old message.
 */
operationLeftover: boolean, squashMessage: string | null, commitHooks: Array<string>, sequence: SequenceProgress | null, rebase: RebaseInfo | null, 
/**
 * A `git bisect` in progress (started in the app or a terminal), or `null`.
 */
bisect: BisectInfo | null, 
/**
 * A `git cherry-pick A B C` / `git revert A B` started in a terminal and not finished, or
 * `null` (#258).
 */
terminalSequence: TerminalSequence | null, 
/**
 * A `git rebase` or `git am` started in a terminal and not finished, or `null` (#263).
 */
terminalRebase: TerminalRebase | null, 
/**
 * The branch HEAD names while it has no commit yet (a new repository, #983); absent
 * otherwise.
 */
unbornBranch?: string, 
/**
 * The external filter drivers the repository's attributes name, which Browsitory can't
 * run (#1087); absent when there are none.
 */
externalFilters?: Array<string>, 
/**
 * The working-tree-encodings the repository's attributes name, which Browsitory can't
 * convert (#1156); absent when there are none.
 */
workingTreeEncodings?: Array<string>, 
/**
 * The repository is shallow (#1319): some history isn't downloaded. Absent otherwise.
 */
shallow?: boolean, 
/**
 * `status.showUntrackedFiles` is `no` (#1357): the status lists no untracked files. Absent
 * otherwise.
 */
untrackedFilesHidden?: boolean, 
/**
 * The repository is a partial clone (#1472): objects it hasn't downloaded can't be read.
 * Absent otherwise.
 */
partialClone?: boolean, };

export type HistoryEditKind = "Reword" | "Squash" | "Fixup" | "MoveUp" | "MoveDown" | "Drop" | "Edit" | "Split";

export type HistoryEditTarget = { kind: HistoryEditKind, commitId: string, };

export type HistoryFetch = { "kind": "Deepen", commits: number, } | { "kind": "Unshallow" } | { "kind": "AllBranches" };

export type HookProgress = { repoPath: string, operationId: string, hook: string, phase: HookProgressPhase, source: HookSource, };

export type HookProgressPhase = "Started" | "Finished";

export type HookSource = "Commit" | "Checkout" | "Merge" | "Pick" | "Patch";

export type IgnoreFile = "Shared" | "Local";

export type KeybindingSettings = { overrides: { [key in string]: Array<string> }, };

export type LineHistory = { entries: Array<LineHistoryEntry>, 
/**
 * The walk stopped at its commit cap, so older changes may be missing.
 */
truncated: boolean, 
/**
 * No older entry will come: the range's history ended, or the walk stopped at its cap.
 * Fewer than `limit` entries without it: the call's time budget ran out first (#860).
 */
complete: boolean, };

export type LineHistoryEntry = { commit: GraphCommit, path: string, oldPath: string | null, 
/**
 * The tracked lines in this commit's version of the file, 1-based and inclusive.
 */
startLine: number, endLine: number, };

export type LoadedGraph = { walk: string, badges: string, rows: number, };

export type LostCommit = { id: string, summary: string, author: string, };

export type LostCommits = { count: number, commits: Array<LostCommit>, };

export type MarkResolvedOutcome = "Resolved" | "MarkersRemain";

export type MergeOptions = { fastForward: FastForwardMode, squash: boolean, 
/**
 * The merge of "Pull → Merge", named as `git pull` names it (#1401). Absent is `false`.
 */
pull?: boolean, };

export type MergeOutcome = { "kind": "UpToDate" } | { "kind": "FastForwarded" } | { "kind": "Merged" } | { "kind": "Squashed" } | { "kind": "Conflicted", files: Array<string>, };

export type MergePreview = { upToDate: boolean, fastForward: boolean, incoming: number | null, files: Array<MergePreviewFile> | null, conflicts: Array<MergePreviewConflict> | null, refusal: string | null, };

export type MergePreviewConflict = { path: string, mergeDriver: string | null, };

export type MergePreviewFile = { path: string, insertions: number, deletions: number, binary: boolean, };

export type NotRecorded = { id: string, label: string, message: string, };

export type OpenRepoEntry = { path: string, workspaceId: string | null, };

export type OpenRepoEntryInput = { path: string, workspaceId: string | null, };

export type OperationKind = "Merge" | "CherryPick" | "Revert";

export type OperationLogChange = { repo: string, entryId: number, };

export type OperationLogEntry = { id: number, name: string, target: string | null, params: Array<OperationParam>, 
/**
 * Milliseconds since the Unix epoch.
 */
startedAt: number, 
/**
 * `null` while it runs.
 */
durationMs: number | null, outcome: OperationOutcome, message: string | null, errorKind: ErrorKind | null, transferError: TransferErrorKind | null, remoteFailures: Array<RemoteFailure>, runs: Array<ProgramRun>, 
/**
 * What Run again sends; `null` when the operation can't be run again (#890).
 */
rerun: Rerun | null, };

export type OperationLogPage = { 
/**
 * The repository key: `OperationLogChange.repo` names the same one.
 */
repo: string, entries: Array<OperationLogEntry>, 
/**
 * Older entries follow; ask for them with `before` = the last entry's id.
 */
hasMore: boolean, };

export type OperationOutcome = "Running" | "Succeeded" | "Stopped" | "Failed" | "Cancelled";

export type OperationParam = { name: string, value: string, };

export type PatchApply = "WorkTree" | "Stage" | "Commits";

export type PatchApplyOutcome = { "kind": "Applied" } | { "kind": "HookFailed", hook: string, output: string, subject: string, };

export type PatchContent = { base64: string, };

export type PatchFileStatus = "Added" | "Deleted" | "Modified" | "Renamed" | "Copied";

export type PatchMail = { subject: string, body: string, authorName: string, authorEmail: string, 
/**
 * Seconds since the epoch; `null` when the mail's date couldn't be read.
 */
timestamp: number | null, };

export type PatchPreview = { 
/**
 * One per mail, in order (one for a plain diff).
 */
parts: Array<PatchPreviewPart>, 
/**
 * Why it doesn't apply to the working tree; only the first mail is checked against it.
 */
problem: string | null, };

export type PatchPreviewFile = { path: string, oldPath: string | null, status: PatchFileStatus, additions: number, deletions: number, binary: boolean, };

export type PatchPreviewPart = { 
/**
 * `null` for a plain diff.
 */
mail: PatchMail | null, files: Array<PatchPreviewFile>, };

export type PatchSource = { "kind": "Commits", commitIds: Array<string>, } | { "kind": "CommitFile", commitId: string, path: string, oldPath: string | null, } | { "kind": "Staged" } | { "kind": "Unstaged", paths: Array<string>, } | { "kind": "WorkingHunk", path: string, staged: boolean, oldStart: number, newStart: number, contextLines: number, algorithm: DiffAlgorithm, };

export type PickOutcome = { "kind": "Committed", commitId: string, } | { "kind": "Conflicted", files: Array<string>, } | { "kind": "HookFailed", hook: string, output: string, };

export type ProgramRun = { program: string, args: Array<string>, output: string, status: ProgramRunStatus, };

export type ProgramRunStatus = "Succeeded" | "Failed" | "TimedOut" | "Cancelled" | "NotStarted";

export type PullOutcome = { "kind": "UpToDate" } | { "kind": "FastForwarded", upstreamRef: string, } | { "kind": "Diverged", upstreamRef: string, } | { "kind": "NoFastForward", upstreamRef: string, };

export type PullRequest = { id: string, number: number, title: string, url: string, author: string, sourceBranch: string, targetBranch: string, state: string, 
/**
 * The repository the source branch lives in, `owner/name` (#1348); `null` when the
 * provider doesn't name it.
 */
headRepository: string | null, 
/**
 * The source branch lives in the pull request's own repository, not a fork.
 */
sameRepository: boolean, };

export type PullRequestBranch = { name: string, outcome: PullRequestBranchKind, };

export type PullRequestBranchKind = "Created" | "UpToDate" | "FastForwarded" | "Reset" | "Diverged" | "CheckedOut";

export type PullRequestCheckout = { provider: ForgeProvider, number: number, sourceBranch: string, sameRepository: boolean, headRepository: string | null, };

export type PullRequestHead = { commitId: string, 
/**
 * The local ref that names the commit now (`refs/remotes/origin/pr/12`).
 */
refName: string, upstream: RemoteBranchRef | null, };

export type PullRequestList = { pullRequests: Array<PullRequest>, truncated: boolean, };

export type PullStrategy = "Merge" | "Rebase" | "RebaseMerges" | "FastForwardOnly";

export type RebaseAbort = { restored: boolean, };

export type RebaseAction = { "kind": "Pick" } | { "kind": "Reword", message: string, } | { "kind": "Edit" } | { "kind": "Squash" } | { "kind": "Fixup" } | { "kind": "Drop" };

export type RebaseDivergence = "HeadMoved" | "BranchMoved" | "BranchMissing" | "OtherOperation";

export type RebaseHealth = { "kind": "Paused" } | { "kind": "Diverged", "reason": RebaseDivergence };

export type RebaseInfo = { branch: string, onto: string, currentStep: number, totalSteps: number, health: RebaseHealth, 
/**
 * Full id of the commit an Edit step stopped at (#882); `null` at any other stop.
 */
editing: string | null, 
/**
 * Parts of the edited commit committed so far (Split a commit, #884); 0 when not editing.
 */
splitParts: number, };

export type RebasePlanCommit = { id: string, shortId: string, summary: string, authorName: string, timestamp: number, 
/**
 * A merge commit: the planner can't replay it (#982).
 */
merge: boolean, };

export type RebasePlanEntry = { commitId: string, action: RebaseAction, combinedMessage: string | null, };

export type RebaseStepResult = { "kind": "Conflicted", files: Array<string>, } | { "kind": "PausedForEdit" } | { "kind": "Advanced" } | { "kind": "Done" };

export type ReflogEntry = { reference: string, oldId: string, newId: string, committerName: string, committerEmail: string, timestamp: number, message: string, summary: string | null, };

export type RemoteAuthMode = "HttpsToken" | "SshAgent";

export type RemoteBranchRef = { remoteName: string, remoteBranch: string, };

export type RemoteFailure = { remoteName: string, error: TransferErrorKind, message: string, };

export type RemoteInfo = { name: string, fetchUrl: string, pushUrl: string | null, authMode: RemoteAuthMode | null, authUsername: string | null, 
/**
 * Effective git-config prune default for this remote (the UI's Prune toggle fallback).
 */
prune: boolean, 
/**
 * The remote fetches one branch only, as a single-branch clone sets it up (#1319); absent
 * otherwise.
 */
singleBranch?: boolean, 
/**
 * The repository's page on its forge (#1347); `null` on another host.
 */
web: RemoteWeb | null, };

export type RemoteWeb = { provider: WebProvider, 
/**
 * `https://<host>/<owner>/<name>`, without `.git` or credentials.
 */
url: string, };

export type RepoAlias = { repoPath: string, alias: string, };

export type RepoErrorPayload = { kind: ErrorKind, message: string, };

export type RepoWatch = { repoPath: string, kind: RepoWatchKind, };

export type RepoWatchKind = "Changed" | "Stopped";

export type Rerun = { "kind": "Fetch", remoteName: string, prune: boolean | null, } | { "kind": "FetchAll", prune: boolean | null, } | { "kind": "Pull" } | { "kind": "PushCurrentBranch", remoteName: string, noVerify: boolean, } | { "kind": "PushBranch", remoteName: string, localBranch: string, remoteBranch: string, setUpstream: boolean, noVerify: boolean, } | { "kind": "PushTags", remoteName: string, names: Array<string>, noVerify: boolean, } | { "kind": "PushCommit", remoteName: string, commitId: string, remoteBranch: string | null, noVerify: boolean, } | { "kind": "PushNotes", remoteName: string, noVerify: boolean, } | { "kind": "UserCommand", commandId: string, context: UserCommandContext, };

export type ResetMode = "soft" | "mixed" | "hard";

export type RowBadges = { id: string, branchRefs: Array<string>, remoteBranchRefs: Array<string>, tags: Array<string>, };

export type SearchCount = { matches: number, nextCursor: string | null, scanned: number, };

export type SearchPage = { commits: Array<GraphCommit>, nextCursor: string | null, scanned: number, };

export type SequenceAbort = { rewound: boolean, };

export type SequenceKind = "CherryPick" | "Revert";

export type SequenceOutcome = { "kind": "Completed", applied: number, skipped: Array<string>, } | { "kind": "Conflicted", files: Array<string>, progress: SequenceProgress, } | { "kind": "HookFailed", hook: string, output: string, progress: SequenceProgress, } | { "kind": "Stopped", kept: string, progress: SequenceProgress, };

export type SequenceProgress = { kind: SequenceKind, currentStep: number, totalSteps: number, currentCommit: string, };

export type SignatureFormat = "openpgp" | "ssh";

export type SignatureInput = { name: string, email: string, };

export type SignatureStatus = "unsigned" | "good" | "goodUntrusted" | "bad" | "unknownKey" | "expired" | "expiredKey" | "revokedKey" | "error";

export type SshPrompt = { "kind": "UnknownHostKey", host: string, port: number, keyType: string, fingerprint: string, } | { "kind": "ChangedHostKey", host: string, port: number, keyType: string, fingerprint: string, knownHosts: string, line: number, } | { "kind": "Passphrase", key: string, again: boolean, };

export type SshSettings = { program: string | null, };

export type StagedOutcome = { "kind": "Staged" } | { "kind": "Conflicted", files: Array<string>, conflictedCommit: string, notApplied: Array<string>, };

export type StashApplyOutcome = { "kind": "Applied" } | { "kind": "Conflicted", files: Array<string>, };

export type StashEntry = { index: number, message: string, commitId: string, 
/**
 * The commit it was made on (#1254); `null` for a stash commit without parents.
 */
baseId: string | null, branch: string | null, timestamp: number, fileCount: number, hasStagedChanges: boolean, };

export type StashFiles = { tracked: Array<string>, untracked: Array<string>, untrackedCommitId: string | null, };

export type StashOptions = { message: string | null, keepIndex: boolean, includeUntracked: boolean, paths: Array<string>, 
/**
 * The files the stash leaves alone (#1107); absent: none.
 */
leaveOut?: Array<string>, };

export type StashSwitchOutcome = { "kind": "Stashed" } | { "kind": "Reapplied" } | { "kind": "Conflicted", files: Array<string>, } | { "kind": "NotReapplied", reason: string, };

export type StatusEntry = { path: string, 
/**
 * A staged rename's old path; always present (`null` otherwise).
 */
oldPath: string | null, staged: boolean, kind: StatusKind, 
/**
 * Only on an untracked folder listed as one entry (#845): `true`.
 */
untrackedFolder?: boolean, 
/**
 * The external filter driver Browsitory can't run, on an unstaged file under it whose
 * change it can't compare (#1087); absent otherwise.
 */
externalFilter?: string, 
/**
 * The working-tree-encoding Browsitory can't convert, on an unstaged file that uses it
 * (#1156); absent otherwise.
 */
workingTreeEncoding?: string, 
/**
 * Only on the unstaged entry of an intent-to-add file (`git add -N`, #1173): `true`.
 */
intentToAdd?: boolean, 
/**
 * The custom merge driver Browsitory doesn't run, on a conflicted file whose `merge`
 * attribute names one (#1165); absent otherwise.
 */
mergeDriver?: string, 
/**
 * Only on a conflicted file whose work-tree file git's rerere resolved with a resolution
 * recorded earlier (#1404), or a staged file whose content one gave (#1421): `true`.
 */
reusedResolution?: boolean, 
/**
 * Only on the conflicted or staged entry of a file git's rerere records the resolution of
 * at the next commit (`git rerere status`, #1420): `true`.
 */
recordingResolution?: boolean, 
/**
 * Only on an entry whose path isn't valid UTF-8 (#1354): `true`. `path` then only names it
 * (git's quoting of the bytes); no command can act on it.
 */
nonUtf8Path?: boolean, 
/**
 * Whether a tracked file's index entry is executable (100755) or not (100644) (#1399);
 * absent for an untracked file, one deleted from the index, a conflict, a symbolic link or
 * a submodule.
 */
indexExecutable?: boolean, };

export type StatusKind = "New" | "Modified" | "Deleted" | "Renamed" | "TypeChange" | "Conflicted";

export type StatusWithStamp = { status: Array<StatusEntry>, stamp: ChangeStamp, };

export type StopTrackingIgnore = { file: IgnoreFile, patterns: Array<string>, };

export type SubmoduleInfo = { path: string, url: string | null, gitlinkId: string | null, initialized: boolean, headId: string | null, 
/**
 * Absolute path of the checked-out submodule, the folder its tab opens; `null` when it
 * isn't checked out (#445).
 */
workdir: string | null, };

export type TagInfo = { name: string, targetId: string, commitId: string | null, annotated: boolean, message: string | null, taggerName: string | null, timestamp: number | null, creatorTimestamp: number | null, versionRank: number, };

export type TerminalRebase = { kind: TerminalRebaseKind, branch: string, onto: string, currentStep: number, totalSteps: number, };

export type TerminalRebaseKind = "Rebase" | "Am";

export type TerminalSequence = { kind: SequenceKind, pausedOnConflict: boolean, startedAt: string, startedAtSummary: string, rewinds: boolean, commitsToRemove: number, };

export type TimeFormat = "System" | "H12" | "H24";

export type Trailer = { key: string, value: string, };

export type TransferErrorKind = "NonFastForward" | "RejectedRemoteRef" | "StaleLease" | "MissingCredential" | "CredentialStoreFailure" | "SshAgentFailure" | "TransferFailed" | "Cancelled" | "HookFailed" | "LockHeld" | "ProxyUnsupported" | "SshHostKey" | "SshKeyPassphrase";

export type TransferOperation = "Fetch" | "FetchAll" | "Pull" | "PushBranch" | "ForcePushBranch" | "PushTags" | "PushCommit" | "PushNotes" | "DeleteRemoteBranch" | "DeleteRemoteTag" | "Clone" | "BackgroundFetch";

export type TransferProgress = { operationId: string, operation: TransferOperation, phase: TransferProgressPhase, errorKind: TransferErrorKind | null, current: number, total: number, receivedBytes: number, message: string | null, 
/**
 * Only on `RemoteFailed`: the remote that failed during a Fetch all.
 */
remoteName?: string, 
/**
 * Local `pre-push` hook output on a `HookFailed` completion, `null` otherwise. Unlike
 * `message` this comes from the user's own script, not the remote.
 */
hookOutput: string | null, };

export type TransferProgressPhase = "Starting" | "Receiving" | "Updating" | "RunningHook" | "RemoteFailed" | "Completed" | "Failed";

export type TreeEntry = { path: string, name: string, kind: TreeEntryKind, size: number | null, };

export type TreeEntryKind = "Folder" | "File" | "Executable" | "Symlink" | "Submodule";

export type TreeListing = { entries: Array<TreeEntry>, truncated: boolean, };

export type UiSize = "Small" | "Normal" | "Large";

export type UndoOutcome = { "kind": "Done", label: string, } | { "kind": "Nothing" } | { "kind": "RepositoryChanged", label: string, } | { "kind": "BranchHeld", label: string, message: string, } | { "kind": "FileNotSaved", label: string, message: string, } | { "kind": "OperationInProgress" } | { "kind": "Superseded", label: string, };

export type UndoState = { undo: string | null, redo: string | null, 
/**
 * The id of the step Undo would take back (#1490), to pass to `undo_last` as `expected`;
 * absent with an empty stack, or for a step saved before ids existed.
 */
undoId?: string, 
/**
 * The latest command that ran but couldn't be recorded for undo (#1490).
 */
notRecorded?: NotRecorded, };

export type UpdateSettings = { checkAutomatically: boolean, };

export type UpstreamInfo = { localBranch: string, remoteName: string, remoteBranch: string, ahead: number | null, behind: number | null, 
/**
 * The remote Push sends the branch to: `branch.<name>.pushRemote`, else
 * `remote.pushDefault`, else `remoteName` (#1295).
 */
pushRemote: string, 
/**
 * Where Push lands on `pushRemote` under `push.default`; null = ask with the Push to…
 * dialog.
 */
pushBranch: string | null, 
/**
 * The upstream as git names it (`%(upstream:short)`, #1412): its tracking ref's short name,
 * `main` for a local upstream (`remoteName` `.`); null when no fetch refspec maps it.
 */
trackingName: string | null, };

export type UserCommand = { id: string, name: string, commandLine: string, workingDirectory: string | null, targets: Array<UserCommandTarget>, confirm: boolean, showOutput: boolean, refresh: boolean, variables: Array<UserCommandVariable>, problem: string | null, };

export type UserCommandCheck = { words: Array<string>, 
/**
 * The program as written, when it names one without a variable.
 */
program: string | null, 
/**
 * Where `program` is on `PATH`; `None` when it isn't (or has a variable).
 */
programPath: string | null, variables: Array<UserCommandVariable>, };

export type UserCommandContext = { commitId: string | null, branch: string | null, refName: string | null, paths: Array<string>, };

export type UserCommandInput = { id: string, name: string, commandLine: string, workingDirectory: string | null, targets: Array<UserCommandTarget>, confirm: boolean, showOutput: boolean, refresh: boolean, };

export type UserCommandRun = { exitCode: number | null, success: boolean, timedOut: boolean, cancelled: boolean, output: string, };

export type UserCommandTarget = "Commit" | "Branch" | "Tag" | "File" | "Repository";

export type UserCommandVariable = "repo" | "commit" | "shortCommit" | "branch" | "ref" | "path" | "paths";

export type UserCommands = { global: Array<UserCommand>, repository: Array<UserCommand>, };

export type WebProvider = "GitHub" | "GitLab" | "Bitbucket" | "Gitea";

export type WordWrap = "Auto" | "On" | "Off";

export type Workspace = { id: string, name: string, rootPath: string, memberPaths: Array<string>, };

export type WorktreeInfo = { name: string, path: string, head: string | null, isMain: boolean, isLocked: boolean, isPrunable: boolean, };
