import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type {
  BranchInfo,
  ChangeStamp,
  ForgeRepository,
  GraphCommit,
  GraphSelection,
  HeadInfo,
  HookSource,
  MergeOutcome,
  PullOutcome,
  StashSwitchOutcome,
  PullRequestList,
  ReflogEntry,
  RemoteInfo,
  RepoClient,
  StashApplyOutcome,
  StashEntry,
  StatusEntry,
  SubmoduleInfo,
  TagInfo,
  TransferProgress,
  UndoState,
  UpstreamInfo,
  WorktreeInfo,
} from "../ipc/RepoClient";
import { type SavedGraphSelection, toGraphSelection } from "./graphSelection";
import {
  failureError,
  InFlightCount,
  useMutationRunner,
  withoutStaleErrorHint,
  withoutStaleErrorSource,
} from "./useMutationRunner";
import { errorAfterOwnSuccess, forgettingStaleOwnErrors, useOwnError } from "./ownError";
import { failedOperation } from "../lib/operationErrors";
import { readFetchPrune } from "../lib/fetchPrune";
import { MERGE_PAGE_SIZE, type MergeExpansion, withExpandedMerges } from "../lib/mergeExpansion";
import { applyGraphRefresh } from "../lib/graphRefresh";
import { readGraphOrder, subscribeGraphOrder } from "../lib/graphPreferences";
import {
  initialNavigationHistory,
  moveToEntry,
  navigationTarget,
  recordVisit,
  type NavigationHistory,
} from "../lib/navigationHistory";
import type { HookFailure, HookRetry } from "../lib/hookFailure";
import { shortRefName } from "../lib/shortRefName";
import type { FastForwardMode } from "../ipc/RepoClient";

/** Why a sync's merge or rebase of a diverged pull pushed nothing: it failed (#1392). */
const SYNC_PULL_FAILED = "Sync stopped: the pull didn't finish, so nothing was pushed.";
import type { TransferSubject } from "../lib/transferCopy";
import type { PresetAction } from "../lib/rebaseSelection";
import { type BranchActions, useBranchActions } from "./useBranchActions";
import { type DialogActions, useDialogActions } from "./useDialogActions";
import { type ForgeActions, useForgeActions } from "./useForgeActions";
import { type HistoryActions, useHistoryActions } from "./useHistoryActions";
import { type HookActions, useHookActions } from "./useHookActions";
import { type MergeRebaseActions, useMergeRebaseActions } from "./useMergeRebaseActions";
import { type PatchActions, usePatchActions } from "./usePatchActions";
import { type ReflogActions, type ReflogLoaded, readReflogPage, REFLOG_PAGE_SIZE, useReflogActions } from "./useReflogActions";

export { REFLOG_PAGE_SIZE };
import { type RemoteTransferActions, useRemoteTransferActions } from "./useRemoteTransferActions";
import { type StagingActions, useStagingActions } from "./useStagingActions";
import { type StashActions, useStashActions } from "./useStashActions";
import { type SubmoduleActions, useSubmoduleActions } from "./useSubmoduleActions";
import { type UndoActions, useUndoActions } from "./useUndoActions";
import { type WorktreeActions, useWorktreeActions } from "./useWorktreeActions";
import { type WorkspaceDialog, withoutDialog } from "./workspaceDialog";

// History is loaded a page at a time (#685): `loadMoreHistory` appends the next page from the
// last one's cursor; a refresh that reads the history again reads as many rows as are loaded.
export const GRAPH_PAGE_SIZE = 300;

export type SelectedRow = "uncommitted" | { commitId: string };

export type { RemoteDialog, WorkspaceDialog } from "./workspaceDialog";

/** Whether two selections name the same row. */
export function rowsEqual(a: SelectedRow, b: SelectedRow): boolean {
  if (a === "uncommitted" || b === "uncommitted") {
    return a === b;
  }
  return a.commitId === b.commitId;
}

/** `AppState.errorSource`: the error it marks, and what showed or set it. */
export interface ErrorSource {
  error: string;
  source: "dialog" | "read";
}

export interface AppState {
  repoPath: string;
  selectedRow: SelectedRow;
  // The rows this tab visited, for Back and Forward (#618); `selectRow` records them.
  navigation: NavigationHistory;
  status: StatusEntry[];
  // The graph's rows as the list shows them: `graphRows` with each expanded merge's commits
  // spliced in below it (#617, `withExpandedMerges`).
  commits: GraphCommit[];
  // The commits `getCommitGraph` returned, without expanded merges.
  graphRows: GraphCommit[];
  // "Collapse merges" (#617), saved per repository: the graph follows first parents from every
  // selected branch, and merge rows expand on demand.
  collapseMerges: boolean;
  // The expanded merges by merge id, with the commits each loaded (#617).
  expandedMerges: Record<string, MergeExpansion>;
  // How many rows the graph asked for (whole pages), and whether older history exists beyond
  // what is shown: the last page's cursor is not `null` (#685).
  graphLimit: number;
  hasMoreHistory: boolean;
  // True while the next page of history loads (#685).
  loadingMoreHistory: boolean;
  // The persisted branch selection. `local` `null` means "no filter saved" — every local branch
  // is walked (see `graph_log` in `git-core`); non-null is the subset CommitGraph currently
  // shows. `remote` holds `<remote>/<branch>` names; `null` means "no remote selection saved": no
  // remote branch is walked and CommitGraph shows every remote-branch badge on the commits it
  // has. Non-null: these remote branches' commits join the walk (#385) and only their badges
  // show. Together, exactly one branch in total makes the graph first-parent only. The client
  // takes the same pair as a `GraphSelection`, with a saved `null` remote sent as `[]`.
  graphSelection: SavedGraphSelection;
  branches: BranchInfo[];
  worktrees: WorktreeInfo[];
  submodules: SubmoduleInfo[];
  reflogRefs: string[];
  selectedReflogReference: string | null;
  /** The newest entries of the selected reference's reflog (#1161). */
  reflog: ReflogEntry[];
  /** Older entries follow the ones read (`loadMoreReflog` reads them). */
  reflogHasMore: boolean;
  remotes: RemoteInfo[];
  tags: TagInfo[];
  upstream: UpstreamInfo | null;
  remoteUpstreams: Record<string, UpstreamInfo[]>;
  forgeRepositories: ForgeRepository[];
  // Keyed by `remoteName` (see `PullRequestPanel.tsx`'s `ForgeRepositorySection`, one per
  // remote) rather than a single flat list shared by every remote — otherwise, listing/creating
  // against one remote clobbers or hides another remote's already-listed rows. A remote absent
  // from this record simply hasn't been listed yet (or its listing failed — see
  // `listPullRequests` below, which removes the key on failure rather than leaving stale rows).
  pullRequests: Record<string, PullRequestList>;
  // The one open modal dialog (#493): see `workspaceDialog.ts`, and `docs/ARCHITECTURE.md`'s "Who
  // owns a dialog's open state" for which dialogs live here.
  dialog: WorkspaceDialog | null;
  // The sidebar's inline New branch form, open with that start point. Not a `dialog`: an inline
  // form, open alongside the Add remote form or a dialog. Here so the palette can open it.
  createBranchDraft: { startPoint: string } | null;
  // Mirrors createBranchDraft: lets both BranchTree's own "+" button and the command palette's
  // "Add remote" entry open the same inline add-remote form.
  addRemoteDraftOpen: boolean;
  stashes: StashEntry[];
  // MERGE_MSG while a merge, cherry-pick, revert or rebase is paused: its message.
  mergeMessage: string | null;
  // MERGE_MSG while none is (a cherry-pick or revert without committing left it, #1350): it only
  // pre-fills the commit box, and nothing is in progress.
  preparedMessage: string | null;
  headInfo: HeadInfo;
  // Set when a branch push fails NonFastForward; shows the "Force push (with lease)" button.
  forcePushOffer: { remoteName: string } | null;
  // The Prune choice for every fetch in this repo (localStorage, see `lib/fetchPrune.ts`);
  // `null` = never set, so git config decides per remote.
  fetchPrune: boolean | null;
  // CommitBox amend toggle.
  amendMode: boolean;
  // CommitBox "Skip hooks" (`--no-verify`) for the next commit/amend; reset after one lands.
  skipHooks: boolean;
  // The hook running right now (from `subscribeHookProgress`), for its status line and Cancel
  // button: a `Commit` source's in the commit box and sequence panel, the others in the "Hook
  // status" strip (#185). Pushes and pulls show theirs through `transfer` instead.
  hookRun: { operationId: string; hook: string; source: HookSource } | null;
  // The last failed gate hook: its output, and the request to retry without hooks.
  hookFailure: HookFailure | null;
  // One-shot request for CommitBox to clear its message, carrying the committed text (a commit
  // retried from the hook dialog landed; CommitBox did not submit it, so it cannot know).
  // CommitBox clears only if the box still holds exactly that text.
  clearCommitMessage: string | null;
  rebaseProgress: { currentStep: number; totalSteps: number } | null;
  rebaseOnto: string | null;
  // Per-commit actions to default to in the rebase planner, set only when it was opened via a
  // CommitGraph multi-select action (as opposed to "Rebase current branch onto here…").
  rebasePreset: ReadonlyMap<string, PresetAction> | null;
  // The last one-click history edit that finished, for its toast (#442).
  historyEditOutcome: { message: string } | null;
  // The last finished revert/apply of a commit's file or hunk, saved patch or applied patch file,
  // for its toast (#448).
  /** `undoable`: the action changed the working tree (an undo step), so its toast offers Undo. */
  patchOutcome: { message: string; undoable: boolean } | null;
  /**
   * A pull that fetched but must go on as a merge or rebase: a diverged one (#652), or with
   * `noFastForward` one git config wants as a merge commit where it could fast-forward (#740).
   */
  pendingPull: { upstreamRef: string; noFastForward?: true } | null;
  pullOutcome: PullOutcome | null;
  /** A Sync that stopped after (or during) its pull without pushing, for its toast (#1392). */
  syncNotice: { message: string } | null;
  // A switch that local changes refused, with the files in the way, for the Stash and switch
  // dialog (#653).
  switchConflict: { branchName: string; files: string[] } | null;
  // Continue at an edit stop refused for changes not staged, with those files, for the rest
  // dialog: commit them, discard them, or cancel (#884).
  editRest: string[] | null;
  // The commit Split commit… stopped at in this session, so the stop reads "Splitting" before
  // its first part (#884).
  splitting: string | null;
  // The commit Edit commit… stopped at in this session, so the stop's controls and toasts are
  // named after the edit (#994).
  editing: string | null;
  // An edit stop's message box (#882): the commit's own message, one of the user's, or blank.
  // Only the kind is state: the strip's Continue says why a blank one can't go on (#995), and
  // Abort asks before a typed one is lost (#979).
  editMessage: "unchanged" | "changed" | "blank";
  // The last Stash and switch, for its toast (#653).
  stashSwitchOutcome: { branchName: string; outcome: StashSwitchOutcome } | null;
  // A commit or amend refused for lack of a git identity: the identity dialog shows (#689).
  identityRequired: "commit" | "amend" | null;
  // The last "Merge into current branch" result, for its toast.
  mergeOutcome: { branchName: string; outcome: MergeOutcome } | null;
  // The last stash Apply/Pop result, for its toast.
  stashOutcome: { action: "apply" | "pop"; outcome: StashApplyOutcome } | null;
  transfer: TransferProgress | null;
  // What the fetch, pull or push this tab started works on, from the request until it ends: the
  // toolbar's running title and Cancel (#659), and the busy reason disabled controls show.
  transferSubject: TransferSubject | null;
  // The last transfer that completed, for its toast (#661). A new object each time.
  transferOutcome: { subject: TransferSubject } | null;
  error: string | null;
  // A plain-language next step for `error`, from its kind (`failureError`, #573); shown under it in
  // the banner. Dropped whenever `error` changes without a new one (`withoutStaleErrorHint`).
  errorHint: string | null;
  // Where `error` comes from when the banner treats it differently (`withoutStaleErrorSource`
  // drops it once `error` changes): a dialog that shows the failure itself, so no banner repeats
  // it (#996); a read, which has no operation log entry, so the banner offers Copy details
  // rather than Details (#984).
  errorSource?: ErrorSource | null;
  // True while any `runMutation` call is in flight (from just before its `mutate()` call
  // through the trailing `refresh()`), until the last of overlapping ones has ended (#411), and
  // while a transfer this tab started runs. Lets callers (e.g. `HistoryList`'s Apply/Drop
  // buttons) disable themselves so a rapid double-click can't fire the same index-based mutation twice
  // before the first one's refresh lands — see the stash Drop race this was added for.
  pending: boolean;
  // Advances once per refresh that runs, whether it succeeded or not (calls made while one waits
  // share it, #222). `DiffPane` folds it into
  // every open working-tree diff's staleness signal, so anything that refreshes — a mutation's
  // trailing refresh, the palette's Refresh, a stash apply, a pull — refetches the diffs on
  // screen, even when the new `status` looks identical (hunk-level edits don't change it).
  refreshGeneration: number;
  // Advances once per refresh that read the history again (the change stamp's `refs` part, the
  // graph selection or the limit changed, or the Refresh command, #685) or failed (#1118). What
  // only the history changes keys on it instead of `refreshGeneration`: an open commit search,
  // file history, remote branch list and branch compare don't start again for every saved file.
  historyGeneration: number;
  // False until this tab's first `refresh()` has answered (or failed): the graph and the sidebar
  // show placeholder rows meanwhile instead of looking empty (#660).
  loaded: boolean;
  undoState: UndoState;
}

/** The members `useAppState` defines itself; the rest come from its action slices. */
export interface AppStateOwnMembers {
  state: AppState;
  // Replays the failed request with `noVerify: true`. Resolves `true` when a commit/amend landed
  // (pushes: once started; their outcome arrives as transfer progress).
  retryWithoutHooks(retry: HookRetry): Promise<boolean>;
  // Appends the next page of history from the last page's cursor (#685).
  loadMoreHistory(): Promise<void>;
  // Loads whole pages until the graph has at least `count` commits, so a "Go to" target's row
  // (`CommitLocation.position + 1`) is loaded (#441).
  loadHistoryThrough(count: number): Promise<void>;
  // Turns "Collapse merges" on or off for this repository and reloads the graph (#617).
  setCollapseMerges(collapse: boolean): Promise<void>;
  // Shows the commits merge `mergeId` brought in below its row, at least `atLeast` of them (whole
  // pages); again on an expanded merge, loads up to that many (#617).
  expandMerge(mergeId: string, atLeast?: number): Promise<void>;
  // Hides an expanded merge's commits again.
  collapseMerge(mergeId: string): void;
  // Reads the repository again (#685): the history, branches, tags and upstreams only when the
  // change stamp's `refs` part, the graph selection or the limit changed since they were read, or
  // with `full` (the Refresh command). Calls made while a refresh runs share one that follows it
  // (#222).
  refresh(options?: { full?: boolean }): Promise<void>;
  refreshUndoState(): Promise<void>;
  // Refreshes when the repository's change stamp differs from the one the last refresh read
  // (#650): a change made outside the app. Does nothing while a refresh runs or before the first
  // one, or when `wanted()` turns false while the stamp is read (an action started meanwhile).
  checkForChanges(wanted?: () => boolean): Promise<void>;
  // Clears `state.error` without waiting for the next successful action of the same kind — the
  // global banner's dismiss control (issue #30/UX-002). See `RepoWorkspace.tsx`.
  dismissError(): void;
  // Back (`-1`) or Forward (`1`) through `state.navigation` (#618): selects the nearest entry that
  // way whose row `isAvailable`, skipping the others, and returns it; `null` at the end. A
  // selection made without `selectRow` (one an action set) counts as the current entry.
  stepNavigation(direction: -1 | 1, isAvailable: (row: SelectedRow) => boolean): SelectedRow | null;
}

// The members are documented on the slice interfaces, the one place each is declared.
export interface UseAppStateResult
  extends AppStateOwnMembers,
    DialogActions,
    StagingActions,
    PatchActions,
    BranchActions,
    WorktreeActions,
    SubmoduleActions,
    ReflogActions,
    RemoteTransferActions,
    StashActions,
    MergeRebaseActions,
    HistoryActions,
    HookActions,
    UndoActions,
    ForgeActions {}

// `useAppState` spreads the slices into one object, where a later slice would silently replace
// an earlier one's member of the same name (and `extends` accepts two identical declarations).
// `UseAppStateParts` lists the same interfaces as `extends` above; `NoClash` fails to compile,
// naming the member, when two parts share a member or a part is missing from the list.
type UseAppStateParts = [
  AppStateOwnMembers,
  DialogActions,
  StagingActions,
  PatchActions,
  BranchActions,
  WorktreeActions,
  SubmoduleActions,
  ReflogActions,
  RemoteTransferActions,
  StashActions,
  MergeRebaseActions,
  HistoryActions,
  HookActions,
  UndoActions,
  ForgeActions,
];
type MembersOf<T extends unknown[]> = T extends [infer Head, ...infer Rest] ? keyof Head | MembersOf<Rest> : never;
type SharedMembers<T extends unknown[]> = T extends [infer Head, ...infer Rest]
  ? (keyof Head & MembersOf<Rest>) | SharedMembers<Rest>
  : never;
type NoClash<T extends never> = T;
export type UseAppStatePartsCheck = NoClash<
  SharedMembers<UseAppStateParts> | Exclude<keyof UseAppStateResult, MembersOf<UseAppStateParts>>
>;

/**
 * MERGE_MSG is a paused operation's message while a merge, cherry-pick, revert or rebase is
 * paused (here or in a terminal); otherwise only a message prepared for the next commit, as a
 * cherry-pick or revert without committing leaves it (#1350).
 */
function splitMergeMessage(
  message: string | null,
  headInfo: HeadInfo,
): Pick<AppState, "mergeMessage" | "preparedMessage"> {
  const paused =
    headInfo.operation !== null ||
    headInfo.rebase !== null ||
    headInfo.sequence !== null ||
    headInfo.terminalRebase !== null;
  return paused ? { mergeMessage: message, preparedMessage: null } : { mergeMessage: null, preparedMessage: message };
}

export function useAppState(client: RepoClient, repoPath: string): UseAppStateResult {
  const [state, setRawState] = useState<AppState>({
    repoPath,
    selectedRow: "uncommitted",
    navigation: initialNavigationHistory("uncommitted"),
    status: [],
    commits: [],
    graphRows: [],
    collapseMerges: false,
    expandedMerges: {},
    graphLimit: GRAPH_PAGE_SIZE,
    hasMoreHistory: false,
    loadingMoreHistory: false,
    graphSelection: { local: null, remote: null },
    worktrees: [],
    submodules: [],
    reflogRefs: [],
    selectedReflogReference: null,
    reflog: [],
    reflogHasMore: false,
    branches: [],
    remotes: [],
    tags: [],
    upstream: null,
    remoteUpstreams: {},
    forgeRepositories: [],
    pullRequests: {},
    dialog: null,
    createBranchDraft: null,
    addRemoteDraftOpen: false,
    stashes: [],
    mergeMessage: null,
    preparedMessage: null,
    headInfo: { headId: null, detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
    forcePushOffer: null,
    fetchPrune: readFetchPrune(repoPath),
    amendMode: false,
    skipHooks: false,
    hookRun: null,
    hookFailure: null,
    clearCommitMessage: null,
    rebaseProgress: null,
    rebaseOnto: null,
    rebasePreset: null,
    historyEditOutcome: null,
    patchOutcome: null,
    pendingPull: null,
    pullOutcome: null,
    syncNotice: null,
    switchConflict: null,
    editRest: null,
    splitting: null,
    editing: null,
    editMessage: "unchanged",
    stashSwitchOutcome: null,
    identityRequired: null,
    mergeOutcome: null,
    stashOutcome: null,
    transfer: null,
    transferSubject: null,
    transferOutcome: null,
    error: null,
    errorHint: null,
    errorSource: null,
    pending: false,
    refreshGeneration: 0,
    historyGeneration: 0,
    loaded: false,
    undoState: { undo: null, redo: null },
  });

  const graphLimit = useRef(GRAPH_PAGE_SIZE);
  // The expanded merges and the limit each loads with (#617); `refresh()` reloads them.
  const mergeLimits = useRef(new Map<string, number>());
  const selectedReflogReference = useRef<string | null>(null);
  const reflogRequestGeneration = useRef(0);
  // How many entries of the selected reflog are shown, and what the reflog on screen was read
  // for (#1161): a refresh that keeps its history keeps that reflog too.
  const reflogLimit = useRef(REFLOG_PAGE_SIZE);
  const reflogLoaded = useRef<ReflogLoaded | null>(null);
  const reflogError = useOwnError();

  // The message the last failed `refresh()` set, so a later successful one clears that error and
  // only that one: a refresh never clears another action's error (#177).
  const refreshError = useOwnError();
  const forgeError = useOwnError();
  // The mutations started and not yet ended (#411, `useMutationRunner`).
  const [mutationsInFlight] = useState(() => new InFlightCount());
  // Every update goes through this, so a read's remembered error never outlives it on screen,
  // and a transfer that ends never clears `pending` while a mutation still runs (#411).
  const setState = useMemo(() => {
    const set = forgettingStaleOwnErrors(setRawState, [refreshError, reflogError, forgeError]);
    return (updater: (prev: AppState) => AppState) =>
      set((prev) => {
        const next = withoutStaleErrorSource(prev, withoutStaleErrorHint(prev, updater(prev)));
        return !next.pending && mutationsInFlight.active() ? { ...next, pending: true } : next;
      });
  }, [refreshError, reflogError, forgeError, mutationsInFlight]);
  // Replies don't arrive in the order their requests were sent: the VSCode sidecar answers each
  // request on its own thread, Tauri runs commands concurrently. So a read sent before a
  // mutation landed can answer after a later read that already shows it, and its stale result
  // would then stay on screen until the next refresh: a commit's own Undo button never appearing
  // (#342). Each `refresh()` (when it sends its reads) and each `refreshUndoState()` takes a
  // ticket; a result is applied only when no read sent after it has been applied already.
  const readOrder = useRef({ issued: 0, refreshApplied: 0, undoApplied: 0 });
  const takeReadTicket = useCallback(() => ++readOrder.current.issued, []);
  // The change stamp (#650) the newest applied refresh read, refreshes still running, and
  // whether one has finished: `checkForChanges` compares against the first and waits for the
  // others.
  const changeStamp = useRef<{ stamp: ChangeStamp | null; running: number; settled: boolean }>({
    stamp: null,
    running: 0,
    settled: false,
  });
  // What the history reads on screen were read for (#685): the stamp's `refs` part, the graph
  // selection, "Collapse merges" and the limit. A refresh with the same key keeps them, so
  // staging, unstaging or editing a file reads no graph, branches, tags or upstreams; `null`
  // after a failed refresh.
  const historyKey = useRef<{ base: string; limit: number } | null>(null);
  // What the next page of history continues (#685): the selection the rows were read with and
  // the last page's cursor (`null`: no more history).
  const graphPaging = useRef<{ selection: GraphSelection; cursor: string | null } | null>(null);
  // The graph rows loaded, with the walk and the badges' version they came from (#835): a
  // refresh after the refs moved sends them, so the worker sends only what is new. `null` when
  // they can't be continued (a failed read, a page with other badges than the rows before it).
  const graphLoaded = useRef<{ walk: string; badges: string; rows: GraphCommit[] } | null>(null);
  const readAll = useCallback(async (full: boolean) => {
    const tracking = changeStamp.current;
    tracking.running += 1;
    // Taken before any read is sent, the status among them.
    const ticket = takeReadTicket();
    let stamp: ChangeStamp | null = null;
    try {
      // The status and the stamp come from one scan of the work tree (#841), read before the
      // reads below are sent: a change landing while they run then differs from this stamp, and
      // the next check shows it.
      const [local, remote, collapseMerges, { status, stamp: readStamp }] = await Promise.all([
        client.getGraphBranchSelection(repoPath),
        client.getGraphRemoteBranchSelection(repoPath),
        client.getGraphCollapseMerges(repoPath),
        client.getStatusWithStamp(repoPath),
      ]);
      stamp = readStamp;
      const limit = graphLimit.current;
      const graphOrder = readGraphOrder();
      const base = JSON.stringify([readStamp.refs, local, remote, collapseMerges, graphOrder]);
      const known = historyKey.current;
      const keepHistory = !full && base !== null && known !== null && known.base === base && known.limit === limit;
      const graphSelection = toGraphSelection({ local, remote }, collapseMerges, graphOrder);
      // The Refresh command reads every row again; any other refresh continues the loaded rows.
      const continuing = full || graphLoaded.current?.walk === "" ? null : graphLoaded.current;
      const repositoryReads = Promise.all([
        client.listWorktrees(repoPath),
        client.listSubmodules(repoPath),
        client.listReflogRefs(repoPath),
        client.listRemotes(repoPath),
        client.listStashes(repoPath),
        client.getMergeMessage(repoPath),
        client.detectForgeRepository(repoPath),
        client.getHeadInfo(repoPath),
        client.getUndoState(repoPath),
      ]);
      // The reads that walk history or count ahead/behind: only when the key changed.
      const historyReads = keepHistory
        ? null
        : Promise.all([
            continuing === null
              ? client.getCommitGraph(repoPath, limit, graphSelection, null)
              : client.getCommitGraph(repoPath, GRAPH_PAGE_SIZE, graphSelection, null, {
                  walk: continuing.walk,
                  badges: continuing.badges,
                  rows: continuing.rows.length,
                }),
            client.listBranches(repoPath),
            client.listTags(repoPath),
            client.getCurrentUpstream(repoPath),
            repositoryReads.then(async ([, , , remotes]) =>
              Object.fromEntries(
                await Promise.all(
                  remotes.map(async (remote) => [remote.name, await client.getRemoteUpstreams(repoPath, remote.name)]),
                ),
              ) as Record<string, UpstreamInfo[]>,
            ),
          ]);
      const [[worktrees, submodules, reflogRefs, remotes, stashes, mergeMessage, forgeRepositories, headInfo, undoState], historyRead] =
        await Promise.all([repositoryReads, historyReads]);
      let history: {
        graphRows: GraphCommit[];
        graphCursor: string | null;
        graphWalk: string;
        graphBadges: string;
        rowsLimit: number;
        branches: BranchInfo[];
        tags: TagInfo[];
        upstream: UpstreamInfo | null;
        remoteUpstreams: Record<string, UpstreamInfo[]>;
        expandable: Set<string>;
        reloaded: Record<string, MergeExpansion>;
      } | null = null;
      if (historyRead !== null) {
        const [page, branches, tags, upstream, remoteUpstreams] = historyRead;
        const graphRows = continuing === null ? page.commits : applyGraphRefresh(continuing.rows, page);
        const graphCursor = page.nextCursor;
        // A continued refresh has as many rows as the answer made, however many were asked for.
        const rowsLimit = continuing === null ? limit : graphRows.length;
        // An expanded merge stays expanded while it is a merge row of the graph (#617).
        const expandable = new Set(graphRows.filter((row) => row.mergedCount !== undefined).map((row) => row.id));
        for (const mergeId of [...mergeLimits.current.keys()]) {
          if (!expandable.has(mergeId)) mergeLimits.current.delete(mergeId);
        }
        const reloaded: Record<string, MergeExpansion> = Object.fromEntries(
          await Promise.all(
            [...mergeLimits.current].map(async ([mergeId, mergeLimit]) => [
              mergeId,
              { commits: await client.getMergedCommits(repoPath, mergeId, mergeLimit), limit: mergeLimit },
            ]),
          ),
        );
        history = {
          graphRows,
          graphCursor,
          graphWalk: page.walk,
          graphBadges: page.badges,
          rowsLimit,
          branches,
          tags,
          upstream,
          remoteUpstreams,
          expandable,
          reloaded,
        };
      }
      const reference = selectedReflogReference.current;
      const selectedReference = reference !== null && reflogRefs.includes(reference)
        ? reference
        : null;
      selectedReflogReference.current = selectedReference;
      // A reflog only changes when a reference moves, which the `refs` stamp covers (#1161).
      const loadedReflog = reflogLoaded.current;
      const reflogLimitRead = reflogLimit.current;
      const keepReflog =
        keepHistory &&
        selectedReference !== null &&
        loadedReflog?.reference === selectedReference &&
        loadedReflog.limit === reflogLimitRead;
      const reflogPage =
        selectedReference === null
          ? { entries: [], hasMore: false }
          : keepReflog
            ? null
            : await readReflogPage(client, repoPath, selectedReference, reflogLimitRead);
      const order = readOrder.current;
      if (ticket < order.refreshApplied) {
        // A refresh that sent its reads later has already landed: these results are older.
        setState((prev) => ({
          ...prev,
          refreshGeneration: prev.refreshGeneration + 1,
          historyGeneration: prev.historyGeneration + (history === null ? 0 : 1),
          loaded: true,
        }));
        return;
      }
      order.refreshApplied = ticket;
      tracking.stamp = stamp;
      if (reflogPage !== null) {
        reflogLoaded.current =
          selectedReference === null ? null : { reference: selectedReference, limit: reflogLimitRead };
      }
      if (history !== null) {
        historyKey.current = { base, limit: history.rowsLimit };
        graphLimit.current = history.rowsLimit;
        graphPaging.current = { selection: graphSelection, cursor: history.graphCursor };
        graphLoaded.current = { walk: history.graphWalk, badges: history.graphBadges, rows: history.graphRows };
      }
      const undoIsNewest = ticket > order.undoApplied;
      if (undoIsNewest) order.undoApplied = ticket;
      const own = refreshError.take();
      setState((prev) => {
        // Kept history (#685): the rows, branches, tags and upstreams already on screen.
        let historyState: Partial<AppState> = {};
        if (history !== null) {
          const { graphRows, expandable, reloaded } = history;
          // A merge expanded (or grown) while these reads were out keeps what its own read loaded.
          const expandedMerges: Record<string, MergeExpansion> = {};
          for (const [mergeId, mergeLimit] of mergeLimits.current) {
            if (!expandable.has(mergeId)) continue;
            const candidates = [reloaded[mergeId], prev.expandedMerges[mergeId]];
            const expansion =
              candidates.find((candidate) => candidate?.limit === mergeLimit) ?? candidates.find((c) => c !== undefined);
            if (expansion !== undefined) expandedMerges[mergeId] = expansion;
          }
          historyState = {
            commits: withExpandedMerges(graphRows, expandedMerges),
            graphRows,
            collapseMerges,
            expandedMerges,
            graphLimit: history.rowsLimit,
            hasMoreHistory: history.graphCursor !== null,
            graphSelection: { local, remote },
            branches: history.branches,
            tags: history.tags,
            upstream: history.upstream,
            remoteUpstreams: history.remoteUpstreams,
          };
        }
        return {
          ...prev,
          ...historyState,
          status,
          worktrees,
          submodules,
          reflogRefs,
          selectedReflogReference: selectedReference,
          ...(reflogPage === null ? {} : { reflog: reflogPage.entries, reflogHasMore: reflogPage.hasMore }),
          remotes,
          stashes,
          ...splitMergeMessage(mergeMessage, headInfo),
          headInfo,
          // The backend reports a paused rebase in `HeadInfo`, restored from disk after a restart.
          rebaseProgress: headInfo.rebase
            ? { currentStep: headInfo.rebase.currentStep, totalSteps: headInfo.rebase.totalSteps }
            : null,
          forgeRepositories,
          undoState: undoIsNewest ? undoState : prev.undoState,
          error: errorAfterOwnSuccess(prev.error, own),
          refreshGeneration: prev.refreshGeneration + 1,
          historyGeneration: prev.historyGeneration + (history === null ? 0 : 1),
          loaded: true,
        };
      });
    } catch (err) {
      // Runs the same worker-death/credential classification as every mutation's catch block
      // (`useMutationRunner`'s `credentialFailureMessage`) — a `refresh()` call after a
      // successful mutation can hit a worker that died in between just as easily as the mutation
      // itself, and it shouldn't fall back to a raw, unclassified message just because it's this
      // call site instead of one of `runMutation`'s. See AUD-2026-09-05-CONC-002.
      // Still advances `refreshGeneration`: a mutation that landed before this refresh failed has
      // changed the working tree all the same, so open diffs shouldn't keep trusting what they
      // last fetched.
      if (ticket < readOrder.current.refreshApplied) {
        // Superseded as above: a later refresh already succeeded.
        setState((prev) => ({
          ...prev,
          refreshGeneration: prev.refreshGeneration + 1,
          historyGeneration: prev.historyGeneration + 1,
          loaded: true,
        }));
        return;
      }
      const failure = failureError(err);
      refreshError.set(failure.error);
      historyKey.current = null;
      graphPaging.current = null;
      graphLoaded.current = null;
      // Kept even though the reads failed: the next check must not retry (and show the same
      // error) every few seconds. The next change, or Refresh, reloads. When the combined read
      // itself failed, the stamp alone; optional, a failed read only means one more refresh.
      if (stamp === null) stamp = await client.getChangeStamp(repoPath).catch(() => null);
      tracking.stamp = stamp;
      setState((prev) => ({
        ...prev,
        ...failure,
        errorSource: { error: failure.error, source: "read" },
        refreshGeneration: prev.refreshGeneration + 1,
        historyGeneration: prev.historyGeneration + 1,
        loaded: true,
      }));
    } finally {
      tracking.running -= 1;
      tracking.settled = true;
    }
  }, [client, repoPath, refreshError, setState, takeReadTicket]);

  // The tab's reads run one after another: refreshes and pages of history (#685). At most one
  // refresh runs and one waits per tab (#222): a call while one waits joins it, and it starts
  // once what runs before it has ended, so it still reads what the caller's change left behind.
  // A busy repository (a long hook, a transfer) then never piles up stale refreshes on its worker.
  // `full` (the Refresh command): read the history too, even when the key says it is current.
  const readQueue = useRef<{ tail: Promise<void>; waitingRefresh: Promise<void> | null; full: boolean }>({
    tail: Promise.resolve(),
    waitingRefresh: null,
    full: false,
  });
  const enqueueRead = useCallback((job: () => Promise<void>): Promise<void> => {
    const queue = readQueue.current;
    const run = queue.tail.then(job);
    queue.tail = run.catch(() => {});
    return run;
  }, []);
  const refresh = useCallback(
    (options?: { full?: boolean }): Promise<void> => {
      const queue = readQueue.current;
      if (options?.full === true) queue.full = true;
      if (queue.waitingRefresh !== null) return queue.waitingRefresh;
      const run = enqueueRead(() => {
        queue.waitingRefresh = null;
        const full = queue.full;
        queue.full = false;
        return readAll(full);
      });
      queue.waitingRefresh = run;
      return run;
    },
    [enqueueRead, readAll],
  );

  // Preferences → Graph → Commit order (#1255): a history on screen is read again in the new
  // order; one not read yet will be.
  useEffect(
    () =>
      subscribeGraphOrder(() => {
        if (historyKey.current !== null) void refresh();
      }),
    [refresh],
  );

  const checkForChanges = useCallback(
    async (wanted: () => boolean = () => true) => {
      const tracking = changeStamp.current;
      // A refresh that runs or waits reads the stamp itself.
      const busy = () => tracking.running > 0 || readQueue.current.waitingRefresh !== null;
      if (busy() || !tracking.settled) return;
      let stamp: ChangeStamp;
      try {
        stamp = await client.getChangeStamp(repoPath);
      } catch {
        // The repository went away or the backend refused: quiet, like a background fetch.
        return;
      }
      const known = tracking.stamp;
      const same = known !== null && stamp.refs === known.refs && stamp.workTree === known.workTree;
      if (busy() || same || !wanted()) return;
      await refresh();
    },
    [client, repoPath, refresh],
  );

  // Cheap focus-time re-check: another process (CLI, the other frontend) may have changed what
  // undo would do. Errors are ignored — the next full refresh reports them. Ordered with
  // `refresh()`'s reads (see `readOrder`): a focus that lands during a commit must not put the
  // pre-commit state back after the commit's refresh.
  const refreshUndoState = useCallback(async () => {
    const ticket = takeReadTicket();
    try {
      const undoState = await client.getUndoState(repoPath);
      if (ticket < readOrder.current.undoApplied) return;
      readOrder.current.undoApplied = ticket;
      setState((prev) => ({ ...prev, undoState }));
    } catch {
      // ignored, see above
    }
  }, [client, repoPath, setState, takeReadTicket]);

  // Appends `count` more rows of history from the last page's cursor (#685), in the read queue so
  // no refresh replaces the rows meanwhile. A stale cursor (a branch moved since) reads the
  // history again from the start, as many rows as wanted. A call while one is queued joins it.
  const loadingMore = useRef<Promise<void> | null>(null);
  const loadMoreRows = useCallback(
    (count: number): Promise<void> => {
      if (loadingMore.current !== null) return loadingMore.current;
      const run = enqueueRead(async () => {
        const paging = graphPaging.current;
        if (paging === null || paging.cursor === null) return;
        setState((prev) => ({ ...prev, loadingMoreHistory: true }));
        try {
          const page = await client.getCommitGraph(repoPath, count, paging.selection, paging.cursor);
          graphLimit.current += count;
          if (page.stale) {
            await readAll(true);
            setState((prev) => ({ ...prev, loadingMoreHistory: false }));
            return;
          }
          if (historyKey.current !== null) historyKey.current = { ...historyKey.current, limit: graphLimit.current };
          paging.cursor = page.nextCursor;
          const loaded = graphLoaded.current;
          graphLoaded.current =
            loaded !== null && loaded.walk === page.walk && loaded.badges === page.badges
              ? { ...loaded, rows: [...loaded.rows, ...page.commits] }
              : null;
          const limit = graphLimit.current;
          setState((prev) => {
            const graphRows = [...prev.graphRows, ...page.commits];
            return {
              ...prev,
              graphRows,
              commits: withExpandedMerges(graphRows, prev.expandedMerges),
              graphLimit: limit,
              hasMoreHistory: page.nextCursor !== null,
              loadingMoreHistory: false,
            };
          });
        } catch (err) {
          setState((prev) => ({ ...prev, ...failureError(err), loadingMoreHistory: false }));
        }
      }).finally(() => {
        loadingMore.current = null;
      });
      loadingMore.current = run;
      return run;
    },
    [client, enqueueRead, readAll, repoPath, setState],
  );

  const loadMoreHistory = useCallback(() => loadMoreRows(GRAPH_PAGE_SIZE), [loadMoreRows]);

  const loadHistoryThrough = useCallback(
    async (count: number) => {
      // A refresh still on its way decides what is loaded first.
      await readQueue.current.tail;
      const missing = count - graphLimit.current;
      if (missing <= 0) return;
      await loadMoreRows(Math.ceil(missing / GRAPH_PAGE_SIZE) * GRAPH_PAGE_SIZE);
    },
    [loadMoreRows],
  );

  const expandMerge = useCallback(
    async (mergeId: string, atLeast = 0) => {
      const limit = Math.max(
        mergeLimits.current.get(mergeId) ?? 0,
        Math.ceil(Math.max(atLeast, 1) / MERGE_PAGE_SIZE) * MERGE_PAGE_SIZE,
      );
      mergeLimits.current.set(mergeId, limit);
      try {
        const commits = await client.getMergedCommits(repoPath, mergeId, limit);
        // Collapsed again, or grown by a later call, while this read was out.
        if (mergeLimits.current.get(mergeId) !== limit) return;
        setState((prev) => {
          const expandedMerges = { ...prev.expandedMerges, [mergeId]: { commits, limit } };
          return { ...prev, expandedMerges, commits: withExpandedMerges(prev.graphRows, expandedMerges) };
        });
      } catch (err) {
        if (mergeLimits.current.get(mergeId) === limit) mergeLimits.current.delete(mergeId);
        setState((prev) => ({ ...prev, ...failureError(err) }));
      }
    },
    [client, repoPath, setState],
  );

  const collapseMerge = useCallback(
    (mergeId: string) => {
      mergeLimits.current.delete(mergeId);
      setState((prev) => {
        if (!(mergeId in prev.expandedMerges)) return prev;
        const expandedMerges = Object.fromEntries(
          Object.entries(prev.expandedMerges).filter(([id]) => id !== mergeId),
        );
        return { ...prev, expandedMerges, commits: withExpandedMerges(prev.graphRows, expandedMerges) };
      });
    },
    [setState],
  );

  const mutationRunner = useMutationRunner(refresh, setState, mutationsInFlight);
  const { runMutation, runMutationWithOutcome, runOptimisticMutation, runOptimisticMutationWithMessage } =
    mutationRunner;

  const setCollapseMerges = useCallback(
    (collapse: boolean) =>
      runMutation(() => client.setGraphCollapseMerges(repoPath, collapse), failedOperation.collapseMerges(collapse)),
    [client, repoPath, runMutation],
  );

  const dialogs = useDialogActions(setState);
  const staging = useStagingActions(client, repoPath, runMutation, runMutationWithOutcome, runOptimisticMutation, setState);
  const patches = usePatchActions(client, repoPath, runMutationWithOutcome, setState);

  const branchNames = useMemo(() => state.branches.map((branch) => branch.name), [state.branches]);
  const currentBranch = state.branches.find((branch) => branch.isCurrent)?.name ?? null;

  const { afterUndoStep, ...branches } = useBranchActions(
    client,
    repoPath,
    runMutation,
    runOptimisticMutation,
    runOptimisticMutationWithMessage,
    setState,
    state.graphSelection,
    branchNames,
  );
  const worktrees = useWorktreeActions(
    client,
    repoPath,
    runMutation,
    runOptimisticMutation,
    runOptimisticMutationWithMessage,
    setState,
    state.worktrees,
  );

  const submodules = useSubmoduleActions(client, repoPath, runMutation, mutationRunner.runMutationWithMessage);

  const reflog = useReflogActions(
    client,
    repoPath,
    runMutation,
    setState,
    selectedReflogReference,
    reflogRequestGeneration,
    reflogLimit,
    reflogLoaded,
    reflogError,
  );

  const remoteTransfer = useRemoteTransferActions({
    client,
    repoPath,
    refresh,
    runners: mutationRunner,
    setState,
    snapshot: {
      upstream: state.upstream,
      autoPushRemote: state.headInfo.autoPushRemote ?? null,
      fetchPrune: state.fetchPrune,
      currentBranch,
      remotes: state.remotes,
      tags: state.tags,
    },
  });

  const stash = useStashActions(
    client,
    repoPath,
    runMutation,
    runOptimisticMutation,
    setState,
    state.stashes,
    state.status,
    mutationRunner.runMutationWithMessage,
  );

  const mergeRebase = useMergeRebaseActions(client, repoPath, runMutation, setState);

  const history = useHistoryActions(client, repoPath, runMutation, runMutationWithOutcome, setState, state.headInfo.headId, state.headInfo);
  const hooks = useHookActions(client, repoPath, state.hookRun, setState);
  // The slice objects are new on every render, their actions are not: the callback depends on
  // the actions, so it stays as stable as they are.
  const { commit } = staging;
  const { amendCommit, rewordHead, continueSequence } = history;
  const { pushCurrentBranch, forcePushCurrentBranch, pushTags, pushCommit, pushNotes, pushBranch, deleteRemoteBranch, deleteRemoteTag } =
    remoteTransfer;
  const { startRebase, editHistory, foldStaged } = mergeRebase;
  // A diverged pull goes on as a merge or rebase; a sync waiting on it pushes once it landed
  // (#1392). The merge of a pull is left to commit unless it fast-forwarded.
  const { continueSync } = remoteTransfer;
  const mergePullOf = mergeRebase.mergePull;
  const rebasePullOf = mergeRebase.rebasePull;
  const mergePull = useCallback(
    async (upstreamRef: string, fastForward?: FastForwardMode) => {
      const outcome = await mergePullOf(upstreamRef, fastForward);
      const name = shortRefName(upstreamRef);
      if (outcome === null) await continueSync({ stopped: SYNC_PULL_FAILED });
      else if (outcome.kind === "FastForwarded" || outcome.kind === "UpToDate") await continueSync({ pulled: `Pulled ${name}` });
      else if (outcome.kind === "Conflicted")
        await continueSync({ stopped: "Sync stopped: resolve the conflicts and commit the merge, then push. Nothing was pushed." });
      else await continueSync({ stopped: "Sync stopped: commit the merge, then push. Nothing was pushed." });
      return outcome;
    },
    [continueSync, mergePullOf],
  );
  const rebasePull = useCallback(
    async (upstreamRef: string, keepMerges?: boolean, noVerify?: boolean) => {
      const step = await rebasePullOf(upstreamRef, keepMerges, noVerify);
      if (step === null) await continueSync({ stopped: SYNC_PULL_FAILED });
      else if (step.kind === "Done") await continueSync({ pulled: `Rebased onto ${shortRefName(upstreamRef)}` });
      else await continueSync({ stopped: "Sync stopped: finish the rebase, then push. Nothing was pushed." });
      return step;
    },
    [continueSync, rebasePullOf],
  );
  const retryWithoutHooks = useCallback(
    async (retry: HookRetry) => {
      setState((prev) => ({ ...prev, hookFailure: null, error: null }));
      if (retry.kind === "commit") {
        const ok = await commit(retry.message, true, retry.trailers, undefined, retry.mode);
        if (ok) setState((prev) => ({ ...prev, clearCommitMessage: retry.message }));
        return ok;
      }
      if (retry.kind === "amend") {
        // No clear request: a landed amend leaves amend mode, which already puts the
        // pre-amend draft back into the CommitBox.
        return amendCommit(retry.message, true, retry.options);
      }
      if (retry.kind === "reword") return rewordHead(retry.commitId, retry.message, true);
      if (retry.kind === "continueSequence") return (await continueSequence(true)) !== null;
      // A pick's `prepare-commit-msg` can't be skipped; the dialog offers no retry for it.
      if (retry.kind === "pick" || retry.kind === "applyPatch") return false;
      if (retry.kind === "rebase") {
        const request = retry.request;
        if (request.kind === "start") await startRebase(request.onto, request.plan, true);
        else if (request.kind === "pull") await rebasePull(request.upstreamRef, request.keepMerges, true);
        else if (request.kind === "fold") return (await foldStaged(request.commitId, true)) !== null;
        else return (await editHistory(request.commitId, request.onto, request.edit, true)) !== null;
        return true;
      }
      const push = retry.push;
      if (push.operation === "PushBranch") await pushCurrentBranch(push.remoteName, true);
      else if (push.operation === "ForcePushBranch") await forcePushCurrentBranch(push.remoteName, true, push.leases);
      else if (push.operation === "PushTags") await pushTags(push.remoteName, push.names, true);
      else if (push.operation === "PushCommit") await pushCommit(push.remoteName, push.commitId, push.remoteBranch, true);
      else if (push.operation === "PushNotes") await pushNotes(push.remoteName, true);
      else if (push.operation === "PushBranchTo")
        await pushBranch(push.remoteName, push.localBranch, push.remoteBranch, push.setUpstream, true);
      else if (push.operation === "DeleteRemoteTag")
        await deleteRemoteTag(push.remoteName, push.tagName, push.deleteLocal, true);
      else await deleteRemoteBranch(push.remoteName, push.branchName, true);
      return true;
    },
    [commit, amendCommit, rewordHead, continueSequence, pushCurrentBranch, forcePushCurrentBranch, pushTags, pushCommit, pushNotes, pushBranch, deleteRemoteBranch, deleteRemoteTag, startRebase, editHistory, rebasePull, foldStaged, setState],
  );

  const undoActions = useUndoActions(client, repoPath, runMutationWithOutcome, setState, afterUndoStep);

  const forge = useForgeActions(client, repoPath, mutationRunner.runMutationWithMessage, setState, forgeError);
  const dismissError = useCallback(() => {
    setState((prev) => ({
      ...prev,
      error: null,
      forcePushOffer: null,
      dialog: withoutDialog(prev.dialog, "forcePush"),
      hookFailure: null,
    }));
  }, [setState]);

  const { navigation, selectedRow } = state;
  const stepNavigation = useCallback(
    (direction: -1 | 1, isAvailable: (row: SelectedRow) => boolean): SelectedRow | null => {
      const synced = recordVisit(navigation, selectedRow, "jump");
      const index = navigationTarget(synced, direction, isAvailable);
      if (index === null) return null;
      const row = synced.entries[index];
      setState((prev) => ({ ...prev, selectedRow: row, navigation: moveToEntry(synced, index) }));
      return row;
    },
    [navigation, selectedRow, setState],
  );

  return {
    state,
    stepNavigation,
    retryWithoutHooks,
    loadMoreHistory,
    loadHistoryThrough,
    setCollapseMerges,
    expandMerge,
    collapseMerge,
    refresh,
    refreshUndoState,
    checkForChanges,
    dismissError,
    ...dialogs,
    ...staging,
    ...patches,
    ...branches,
    ...worktrees,
    ...submodules,
    ...reflog,
    ...remoteTransfer,
    ...stash,
    ...mergeRebase,
    mergePull,
    rebasePull,
    ...history,
    ...hooks,
    ...undoActions,
    ...forge,
  };
}
