import { useStableValue } from "./lib/useStableValue";
import { useCommitGraphLayout } from "./lib/useCommitGraphLayout";
import { useGraphStashRows } from "./state/useGraphStashRows";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { CommitDraft } from "./components/CommitBox";
import { folderSearchQuery } from "./lib/folderHistory";
import { repoPanelId, repoTabId } from "./components/repoTabIds";
import { OperationStatusStrip } from "./components/OperationStatusStrip";
import { HookRunStrip } from "./components/HookRunStrip";
import { OperationLogDialog } from "./components/OperationLogDialog";
import { rerunBlockedReason, runRerun } from "./lib/rerun";
import type { PushToast } from "./state/useToasts";
import { InlineError, type InlineErrorAction } from "./components/primitives/InlineError";
import { SplitView, type SplitViewLeftState, type SplitViewRequest } from "./components/primitives/SplitView";
import { RepoToolbar } from "./components/RepoToolbar";
import { RepoActivity } from "./components/RepoActivity";
import type { GraphCommit, RepoClient, SequenceKind, StatusEntry } from "./ipc/RepoClient";
import type { CommitMode } from "./lib/commitOptions";
import { buildPaletteCommands, SWITCH_BRANCH_PICKER_ID, type AppCommands, type CommitCommands } from "./lib/commands";
import { effectiveFetchPrune } from "./lib/fetchPrune";
import { upstreamRemoteName } from "./lib/upstream";
import { readRecentBranches, recordRecentBranch } from "./lib/recentBranches";
import { useExternalTools } from "./state/useExternalTools";
import { useRootFiles } from "./state/useRootFiles";
import { rootFileItems } from "./lib/rootFiles";
import {
  effectiveAutoFetchMinutes,
  lastFetchAt,
  readAutoFetchOverride,
  subscribeAutoFetchOverride,
  subscribeLastFetch,
} from "./lib/autoFetch";
import { useAutoFetch } from "./state/useAutoFetch";
import { useExternalChanges } from "./state/useExternalChanges";
import { useScrollMemory } from "./state/useScrollMemory";
import { useFetchSettingsContext } from "./state/useFetchSettings";
import { useAppState } from "./state/useAppState";
import { useFileHistory } from "./state/useFileHistory";
import {
  busyReason,
  operationBlockers,
  pickToast,
  stagedToast,
  rebaseOntoName,
  rebasingBranch,
  sequenceToast,
  sequenceUndoable,
  stashBlockReason,
} from "./lib/operationStatus";
import { useAbortWork } from "./state/useAbortWork";
import { CommitDragContext, useCommitDragSession } from "./state/useCommitDrag";
import { stashBlockers } from "./lib/actions/stashActions";
import { stashedMessage } from "./lib/externalFilters";
import { useCommitSearch } from "./state/useCommitSearch";
import { useCompare } from "./state/useCompare";
import { CurrentDiffContext, useCurrentDiffRegistry } from "./state/useCurrentDiff";
import { MergeEditorContext, useMergeEditorRegistry } from "./state/useCurrentMergeEditor";
import { type RevealOptions, useGoTo } from "./state/useGoTo";
import { useSearchView } from "./lib/searchViewPreference";
import { useCommitNavigation } from "./state/useCommitNavigation";
import type { VisitKind } from "./lib/navigationHistory";
import type { SelectedRow } from "./state/useAppState";
import { useDiffSettingsContext } from "./state/useDiffSettings";
import type { DiffPanePatchActions, DiscardRequest, ReportedFileSelection } from "./components/DiffPane";
import type { OpenRepo } from "./state/useOpenRepos";
import { useSidebarPanelVisibility } from "./state/useSidebarPanelVisibility";
import { useSidebarReveal } from "./state/useSidebarReveal";
import styles from "./App.module.css";
import { useAnnounce } from "./state/useAnnounce";
import { CopyToClipboardContext, useClipboardFeedback } from "./state/useCopyToClipboard";
import { useEarlierErrors } from "./state/useEarlierErrors";
import { useCommitDraftActions } from "./state/useCommitDraftActions";
import { useCommitFlow } from "./state/useCommitFlow";
import { useNarrowLayout } from "./state/useNarrowLayout";
import { useRemoteBranchList } from "./state/useRemoteBranchList";
import { usePullStrategy } from "./state/usePullStrategy";
import { useStashSwitchToasts } from "./state/useStashSwitchToasts";
import { useOutcomeToasts } from "./state/useOutcomeToasts";
import { useSequenceActions } from "./state/useSequenceActions";
import { useUndoRedoActions } from "./state/useUndoRedoActions";
import { useWorkspaceShortcuts } from "./state/useWorkspaceShortcuts";
import { runShortcutCommand } from "./lib/shortcutCommands";
import {
  onBlameRequest,
  onChangesRequest,
  onCommitRequest,
  onFolderHistoryRequest,
  onHistoryRequest,
  onUserCommandRequest,
  onWorkspaceRequest,
  takeBlameRequest,
  takeChangesRequest,
  takeCommitRequest,
  takeFolderHistoryRequest,
  takeHistoryRequest,
  takeUserCommandRequest,
} from "./lib/workspaceRequests";
import type { WorkingFileRequest } from "./components/UncommittedDiffPane";
import { WorkspaceActionsContext, type WorkspaceActions } from "./state/useWorkspaceActions";
import { WorkspaceDialogs, type CommitDialogRequest } from "./WorkspaceDialogs";
import { WorkspaceMain } from "./WorkspaceMain";
import type { FileBlameRequest } from "./components/FileBlamePane";
import { ConfirmDialog } from "./components/primitives/ConfirmDialog";
import { UserCommandOutputDialog } from "./components/UserCommandOutputDialog";
import { UserCommandsContext, type UserCommandsApi } from "./state/userCommandsContext";
import { ForgeLinksContext, useForgeLinksValue } from "./state/forgeLinksContext";
import { useUserCommandRunner } from "./state/useUserCommandRunner";
import { useUserCommands } from "./state/useUserCommands";
import { NO_SELECTION } from "./lib/userCommands";
import { WorkspaceSidebar } from "./WorkspaceSidebar";
import { defaultPushRemote } from "./lib/pushTarget";

// Toast copy for line-level stage/unstage/discard ("Staged 1 line", "Discarded 3 lines").
const linesToast = (verb: string, n: number) => `${verb} ${n} ${n === 1 ? "line" : "lines"}`;
/** One path by name, several by their number ("2 files"), for a toast. */
const filesNamed = (paths: readonly string[]) => (paths.length === 1 ? paths[0] : `${paths.length} files`);

export function RepoWorkspace({
  repoPath,
  active,
  client,
  onOpenRepoTab,
  onBusyChange,
  openRepos,
  onSwitchRepoTab,
  onCloseRepoTab,
  getCommitDraft,
  onCommitDraftChange,
  appCommands,
  pushToast,
  onStatusChange,
}: {
  repoPath: string;
  client: RepoClient;
  active: boolean;
  // A promise rather than the plan's `void`: `WorktreePanel`'s `onOpenWorktree` returns one, and
  // this is the only value passed to it. It stays assignable to `TabCommands.onOpenRepoTab`'s
  // `(path: string) => void` (Task 8).
  onOpenRepoTab: (path: string) => Promise<unknown>;
  onBusyChange: (repoPath: string, busy: boolean) => void;
  openRepos: OpenRepo[];
  onSwitchRepoTab: (path: string) => void;
  onCloseRepoTab: (path: string) => void;
  // `App`'s per-repo commit-message drafts (see `useCommitDrafts`): `App` unmounts the
  // workspaces of tabs not shown for a while (#642), so `CommitBox`'s own state can't be relied
  // on to outlive a tab switch.
  getCommitDraft: (repoPath: string) => CommitDraft | undefined;
  onCommitDraftChange: (repoPath: string, draft: CommitDraft) => void;
  appCommands?: AppCommands;
  // The single app-level toast stack (`App` owns the one `ToastRegion`).
  pushToast: PushToast;
  // The live status, for the tab strip's "uncommitted changes" marker (#613).
  onStatusChange?: (repoPath: string, status: StatusEntry[]) => void;
}) {
  const appState = useAppState(client, repoPath);
  // Reported once loaded: the initial empty list is no answer yet.
  const initialStatus = useRef(appState.state.status);
  const liveStatus = appState.state.status;
  useEffect(() => {
    if (liveStatus === initialStatus.current) return;
    onStatusChange?.(repoPath, liveStatus);
  }, [liveStatus, onStatusChange, repoPath]);
  const fileHistory = useFileHistory(
    client,
    repoPath,
    appState.state.historyGeneration,
    appState.state.selectedRow,
    appState.selectRow,
  );
  // "Show File History" / "Show Line History in Browsitory" from VSCode's menus (#678): taken
  // when this workspace mounts (the request may have opened its tab) or when one arrives.
  const { open: openFileHistory, openLines: openLineHistory } = fileHistory;
  useEffect(() => {
    if (!active) return;
    const take = () => {
      const request = takeHistoryRequest(repoPath);
      if (request === null) return;
      if (request.lines === undefined) openFileHistory(request.path);
      else openLineHistory(request.path, "HEAD", request.lines.startLine, request.lines.endLine);
    };
    take();
    return onHistoryRequest(take);
  }, [active, repoPath, openFileHistory, openLineHistory]);
  // A search highlighting its matches in the graph (#687) selects its first match as Go to does
  // (loading history, expanding a merge); in the List view it only selects it. `goTo` comes
  // later, so the search calls through a ref.
  const searchView = useSearchView();
  const selectSearchRowRef = useRef<(row: SelectedRow) => void>(appState.selectRow);
  const selectSearchRow = useCallback((row: SelectedRow) => selectSearchRowRef.current(row), []);
  const commitSearch = useCommitSearch(
    client,
    repoPath,
    appState.state.historyGeneration,
    appState.state.graphSelection,
    appState.state.selectedRow,
    selectSearchRow,
  );
  const compare = useCompare(client, repoPath, appState.state.historyGeneration, appState.state.selectedRow);
  // The graph's rows with the stashes drawn in (#1254), and their lanes, once for the commit list
  // and the sidebar's branch swatches (#673).
  const graphRows = useGraphStashRows(appState.state.commits, appState.state.stashes);
  const graphStashIds = useMemo(() => new Set(graphRows.stashes.keys()), [graphRows.stashes]);
  const graphLayout = useCommitGraphLayout(graphRows.commits, appState.state.expandedMerges, graphStashIds);
  const conflictedPaths = useMemo(
    () => appState.state.status.filter((entry) => entry.kind === "Conflicted").map((entry) => entry.path),
    [appState.state.status],
  );
  const externalTools = useExternalTools(client, repoPath, conflictedPaths, appState.refresh);
  const rootFiles = useRootFiles(client, repoPath, appState.state.refreshGeneration);
  // The user commands (#895): the app-wide ones, then the repository's own.
  const storedUserCommands = useUserCommands(client, repoPath).commands;
  const userCommandRunner = useUserCommandRunner({ client, repoPath, refresh: appState.refresh, pushToast });
  const runUserCommand = userCommandRunner.run;
  // In an untrusted VSCode workspace no user command runs (#896): the menus leave them out and
  // the palette lists them as unavailable, saying why.
  const [userCommandsBlocked, setUserCommandsBlocked] = useState<string | null>(null);
  useEffect(() => {
    let ignore = false;
    client.userCommandsBlocked().then(
      (reason) => {
        if (!ignore) setUserCommandsBlocked(reason);
      },
      () => {},
    );
    return () => {
      ignore = true;
    };
  }, [client]);
  const allUserCommands = useMemo(
    () => (storedUserCommands === null ? [] : [...storedUserCommands.global, ...storedUserCommands.repository]),
    [storedUserCommands],
  );
  const userCommandsApi = useMemo<UserCommandsApi | null>(
    () =>
      storedUserCommands === null || userCommandsBlocked !== null
        ? null
        : { commands: allUserCommands, run: runUserCommand },
    [storedUserCommands, userCommandsBlocked, allUserCommands, runUserCommand],
  );
  // A repository tab menu's command (#895): run on the repository, with its current branch.
  const userCommandBranch = appState.state.branches.find((branch) => branch.isCurrent)?.name ?? null;
  useEffect(() => {
    if (!active || userCommandsApi === null) return;
    const take = () => {
      const request = takeUserCommandRequest(repoPath);
      if (request === null) return;
      const command = userCommandsApi.commands.find((candidate) => candidate.id === request.commandId);
      if (command !== undefined) userCommandsApi.run(command, { ...NO_SELECTION, branch: userCommandBranch });
    };
    take();
    return onUserCommandRequest(take);
  }, [active, repoPath, userCommandsApi, userCommandBranch]);
  // A click on a row closes an open compare even when it is the row already selected (the
  // compare otherwise only closes when `selectedRow` changes), so clicking a stash or commit
  // always shows it.
  const closeCompare = compare.close;
  const selectRow = appState.selectRow;
  // "Show Blame in Browsitory" from VSCode's menus (#1322): the file's blame in place of the diff
  // pane until closed, a row is picked or a compare opens. `id` tells a repeated request apart.
  const [fileBlame, setFileBlame] = useState<FileBlameRequest | null>(null);
  const closeFileBlame = useCallback(() => setFileBlame(null), []);
  const comparing = compare.compare !== null;
  const [wasComparing, setWasComparing] = useState(comparing);
  if (wasComparing !== comparing) {
    setWasComparing(comparing);
    if (comparing) setFileBlame(null);
  }
  const selectRowClosingCompare = useCallback(
    (row: SelectedRow, kind?: VisitKind) => {
      closeCompare();
      setFileBlame(null);
      selectRow(row, kind);
    },
    [closeCompare, selectRow],
  );
  useEffect(() => {
    if (!active) return;
    const take = () => {
      const request = takeBlameRequest(repoPath);
      if (request === null) return;
      closeCompare();
      setFileBlame((current) => ({ id: (current?.id ?? 0) + 1, path: request.path, line: request.line }));
    };
    take();
    return onBlameRequest(take);
  }, [active, repoPath, closeCompare]);
  // "Show Changes in Browsitory" from VSCode's Source Control (#1353): the working tree, with the
  // file current in the list it was clicked in.
  const [fileRequest, setFileRequest] = useState<WorkingFileRequest | null>(null);
  const clearFileRequest = useCallback(() => setFileRequest(null), []);
  useEffect(() => {
    if (!active) return;
    const take = () => {
      const request = takeChangesRequest(repoPath);
      if (request === null) return;
      selectRowClosingCompare("uncommitted");
      setFileRequest({ path: request.path, staged: request.staged });
    };
    take();
    return onChangesRequest(take);
  }, [active, repoPath, selectRowClosingCompare]);
  const [searchFocusRequested, setSearchFocusRequested] = useState(false);
  const clearSearchFocusRequest = useCallback(() => setSearchFocusRequested(false), []);
  const closeFileHistory = fileHistory.close;
  const fileHistoryOpen = fileHistory.history !== null;
  // Ctrl/Cmd+F on a commit list, or the palette: the field is hidden while file history is
  // open, so close that first.
  const requestSearchFocus = useCallback(() => {
    if (fileHistoryOpen) closeFileHistory();
    setSearchFocusRequested(true);
  }, [fileHistoryOpen, closeFileHistory]);
  // "Go to" (#441): show the graph (closing search, file history and compare), select the row
  // and scroll to it, even when it was already selected.
  const [revealRequest, setRevealRequest] = useState(0);
  const closeSearch = commitSearch.close;
  const reveal = useCallback(
    (row: SelectedRow, options?: RevealOptions) => {
      if (options?.keepSearch !== true) closeSearch();
      if (fileHistoryOpen) closeFileHistory();
      selectRowClosingCompare(row);
      setRevealRequest((n) => n + 1);
    },
    [closeSearch, fileHistoryOpen, closeFileHistory, selectRowClosingCompare],
  );
  const goTo = useGoTo(client, repoPath, appState, reveal);
  const { goToRevision } = goTo;
  // A commit picked in VSCode's Timeline view (#759): selected as Go to does, which loads history
  // as far as it is. Taken once the first read is in, so that read doesn't replace the selection.
  const loaded = appState.state.loaded;
  useEffect(() => {
    if (!active || !loaded) return;
    const take = () => {
      const request = takeCommitRequest(repoPath);
      if (request !== null) void goToRevision(request.commitId);
    };
    take();
    return onCommitRequest(take);
  }, [active, loaded, repoPath, goToRevision]);
  useEffect(() => {
    selectSearchRowRef.current = (row) => {
      if (searchView === "graph" && row !== "uncommitted") void goToRevision(row.commitId, undefined, { keepSearch: true });
      else selectRow(row);
    };
  }, [searchView, goToRevision, selectRow]);
  // Back/Forward through the visited commits (#618).
  const navigation = useCommitNavigation(appState, fileHistory, commitSearch, reveal, selectRowClosingCompare);
  const setSearchQuery = commitSearch.setQuery;
  const searchHistory = useCallback(
    (query: string) => {
      setSearchQuery(query);
      requestSearchFocus();
    },
    [setSearchQuery, requestSearchFocus],
  );
  // "Folder history" (#447) is a `path:` search for the folder.
  const openFolderHistory = useCallback((folder: string) => searchHistory(folderSearchQuery(folder)), [searchHistory]);
  // "Show Folder History in Browsitory" from VSCode's Explorer (#1353), taken as a file history
  // request is.
  useEffect(() => {
    if (!active) return;
    const take = () => {
      const request = takeFolderHistoryRequest(repoPath);
      if (request !== null) openFolderHistory(request.path);
    };
    take();
    return onFolderHistoryRequest(take);
  }, [active, repoPath, openFolderHistory]);
  const { handleCommitDraftChange, commitAndClearDraft, amendAndRecord, retryWithCurrentMessage } = useCommitDraftActions(
    repoPath,
    getCommitDraft,
    onCommitDraftChange,
    appState,
  );
  const panelVisibility = useSidebarPanelVisibility();
  // The palette's sidebar commands ("Go to Tags", "Browse branches on origin", #494).
  const sidebarReveal = useSidebarReveal();
  const [focusCommitMessage, setFocusCommitMessage] = useState(false);
  const clearFocusCommitMessage = useCallback(() => setFocusCommitMessage(false), []);
  // The palette's Commit all changes / Commit with no changes (#1349), for the commit box.
  const [commitRequest, setCommitRequest] = useState<CommitMode | null>(null);
  const clearCommitRequest = useCallback(() => setCommitRequest(null), []);
  // Discard confirmations live here (not in DiffPane) so the palette can open the same dialogs.
  const [discardRequest, setDiscardRequest] = useState<DiscardRequest | null>(null);
  // The operation strip's "Go to conflict" (#665): the working tree shows its first conflict.
  const [conflictRequest, setConflictRequest] = useState(false);
  // The palette's Clear undo history asks first (#1123).
  const [clearUndoOpen, setClearUndoOpen] = useState(false);
  const goToConflict = useCallback(() => {
    appState.selectRow("uncommitted");
    setConflictRequest(true);
  }, [appState]);
  // The parent picker and reset dialog of one commit (#507, #514): the commit menu and the
  // palette open this one instance, so the palette needs no rendered graph row (search results,
  // file history) and both get the same busy guard.
  const [commitDialog, setCommitDialog] = useState<CommitDialogRequest | null>(null);
  // State, not a ref: the palette's commands are built during render (`react-hooks/refs`).
  const [workspaceElement, setWorkspaceElement] = useState<HTMLDivElement | null>(null);
  const [currentFile, setCurrentFile] = useState<string | null>(null);
  // DiffPane's selection of two or more changed files, for the palette's selection commands (#449).
  const [fileSelection, setFileSelection] = useState<ReportedFileSelection | null>(null);
  const diffSettings = useDiffSettingsContext();
  // The tab's diff views, for the palette's "Wrap lines" / "Show whole file" (#469).
  const currentDiff = useCurrentDiffRegistry();
  // "Blame of current file" (#1340): the current diff's file, at the selected commit or, in the
  // working tree, at HEAD. Not in a compare, whose two sides leave the commit open.
  const blameFile = compare.compare === null ? (currentDiff.current?.path ?? currentFile) : null;
  // The tab's merge editor, for the palette's conflict moves and choices (#764).
  const mergeEditor = useMergeEditorRegistry();
  // The toolbar and the panes below it; its width, not the window's, decides the narrow layout.
  const [bodyElement, setBodyElement] = useState<HTMLDivElement | null>(null);
  const narrow = useNarrowLayout(bodyElement);
  const sidebarId = `${repoPanelId(repoPath)}-sidebar`;
  // The sidebar toggle (toolbar, shortcut, palette): docked collapse/expand, or the drawer while
  // there is no room for it (#635).
  const [sidebarState, setSidebarState] = useState<SplitViewLeftState>("docked");
  const [sidebarRequest, setSidebarRequest] = useState<SplitViewRequest | undefined>(undefined);
  const requestSidebar = useCallback(
    (kind: SplitViewRequest["kind"], returnFocusTo?: HTMLElement) =>
      setSidebarRequest((prev) => ({ kind, nonce: (prev?.nonce ?? 0) + 1, returnFocusTo })),
    [],
  );
  const toggleSidebar = useCallback((returnFocusTo?: HTMLElement) => requestSidebar("toggle", returnFocusTo), [requestSidebar]);
  // The inline New branch and Add remote forms live in the sidebar: opening one shows it.
  const sidebarDraftOpen = appState.state.createBranchDraft !== null || appState.state.addRemoteDraftOpen;
  const [seenSidebarDraftOpen, setSeenSidebarDraftOpen] = useState(sidebarDraftOpen);
  if (sidebarDraftOpen !== seenSidebarDraftOpen) {
    setSeenSidebarDraftOpen(sidebarDraftOpen);
    if (sidebarDraftOpen) requestSidebar("show");
  }
  // The recent branches the switcher lists first (#638): every change of the current branch,
  // wherever it came from, puts the old and the new one in front.
  const currentBranch = appState.state.branches.find((branch) => branch.isCurrent)?.name ?? null;
  const previousBranch = useRef(currentBranch);
  useEffect(() => {
    const previous = previousBranch.current;
    previousBranch.current = currentBranch;
    if (previous === null || currentBranch === null || previous === currentBranch) return;
    recordRecentBranch(repoPath, previous);
    recordRecentBranch(repoPath, currentBranch);
  }, [currentBranch, repoPath]);

  // Populate this tab's state as soon as it mounts. `useAppState` no longer fetches anything on
  // its own — its old `openRepo` method (removed when repo-opening moved out to `useOpenRepos`)
  // used to be what triggered the first `refresh()` right after a repo opened, via
  // `runMutation`'s trailing `await refresh()`. `RepoWorkspace` only ever mounts once a repo is
  // already open (`App`'s `openRepos.openRepos.map`, keyed by `repo.path` so each tab gets
  // exactly one fresh `RepoWorkspace`/`useAppState` instance for its lifetime), so firing this
  // once on mount reproduces that old behavior without needing `useAppState` itself to auto-fetch
  // — which would also fire on every render in hook-level tests that manage refresh manually.
  useEffect(() => {
    void appState.refresh();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The one "repository busy" rule and its reason (#495), shared with the command palette.
  // `operationDisabledReason` is threaded into the sidebar mutation panels (`BranchTree`,
  // `WorktreePanel`, `TagPanel`, `PullRequestPanel`) so their disabled buttons carry a `title`
  // explaining the block instead of just going inert (issue #31/UX-003). Deliberately not a
  // fine-grained per-panel lock — that's the "Large" option the issue called out of scope.
  const { blocked: repositoryOperationDisabled, reason: operationDisabledReason } = operationBlockers(appState.state);
  // Discarding changes and dropping a stash stay allowed during a paused merge, rebase or
  // sequence step (users discard while resolving one); only an action in flight or a transfer
  // blocks them (#521).
  const discardDropBlockedReason = busyReason(appState.state);
  // Re-checked: the repository can become busy while a Drop confirmation is open (#521).
  const dropStash = (index: number): Promise<void> =>
    discardDropBlockedReason !== null ? Promise.resolve() : appState.dropStash(index);

  const { pending, transfer } = appState.state;
  // The commit view's revert/apply/save (#448).
  const diffPanePatchActions: DiffPanePatchActions = {
    blockedReason: operationDisabledReason,
    onApplyCommitChange: (change) => void appState.applyCommitChange(change),
    onSavePatch: (source, suggestedName) => void appState.savePatch(source, suggestedName),
    onCopyPatch: (source) => void appState.copyPatch(source),
  };
  const { mounted, handleUndo, handleRedo, undoToastAction } = useUndoRedoActions(appState, active, pushToast);
  const { onCommit: commitWithToast, commitFlow } = useCommitFlow(appState, commitAndClearDraft, pushToast, undoToastAction);

  const { paletteOpen, setPaletteOpen, shortcutsOpen, setShortcutsOpen } = useWorkspaceShortcuts({
    active,
    onToggleSidebar: toggleSidebar,
    repositoryOperationDisabled,
    onCloseRepoTab,
    onReopenClosedTab: appCommands?.onReopenClosedTab,
    onNavigateBack: navigation.goBack,
    onNavigateForward: navigation.goForward,
    repoPath,
    handleUndo,
    handleRedo,
    pending,
    transfer,
    // Refresh, Fetch, Pull, Push, Stage all and the commit message run the palette's commands
    // (#646), so they follow its rules and say why they can't run.
    runCommand: (shortcut) => {
      const problem = runShortcutCommand(paletteCommands(), shortcut, pending || transfer !== null);
      if (problem !== null) pushToast(problem, { tone: "info" });
    },
    tabs: { paths: openRepos.map((repo) => repo.path), onSwitch: onSwitchRepoTab },
    workspaceElement,
  });

  // The toolbar's branch chip opens the palette straight into "Switch branch…" (#638).
  const [paletteInitialPicker, setPaletteInitialPicker] = useState<string | null>(null);
  if (!paletteOpen && paletteInitialPicker !== null) setPaletteInitialPicker(null);
  // The toolbar's Pull menu (#652).
  const pullStrategy = usePullStrategy(appState);
  // The switcher's remote-only branches (#726), read while the palette is open.
  const remoteBranches = useRemoteBranchList(client, repoPath, appState.state.remotes, paletteOpen);
  const openBranchSwitcher = () => {
    setPaletteInitialPicker(SWITCH_BRANCH_PICKER_ID);
    setPaletteOpen(true);
  };

  // A stored stash's Apply/Pop and Drop rules, shared by the stash list, the stash view and the
  // palette (#509). One object while the reasons stay, so the graph, which shows them in its stash
  // rows' menus (#1254), doesn't render again for them.
  const { apply: stashApplyBlocker, drop: stashDropBlocker } = stashBlockers(appState.state);
  const storedStashBlockers = useMemo(
    () => ({ apply: stashApplyBlocker, drop: stashDropBlocker }),
    [stashApplyBlocker, stashDropBlocker],
  );

  const announce = useAnnounce(appState, pushToast, undoToastAction);
  // The context menus' "Copy …" items (#614).
  const clipboard = useClipboardFeedback(pushToast);
  // The forge page links of the commit, file, blame and branch menus (#1347).
  const showLinkError = useCallback((message: string) => pushToast(message, { tone: "error" }), [pushToast]);
  const forgeLinks = useForgeLinksValue({
    remotes: appState.state.remotes,
    upstreamRemote: upstreamRemoteName(appState.state.upstream),
    openExternalUrl: appState.openExternalUrl,
    copy: clipboard.copy,
    onError: showLinkError,
  });
  // The errors the banner's current one replaced, shown under it until it is dismissed (#663).
  const earlierErrors = useEarlierErrors(appState.state.error, appState.dismissError);

  // "Fetch automatically" (#440): the repository's override, else the app setting.
  const fetchSettings = useFetchSettingsContext();
  const autoFetchOverride = useSyncExternalStore(subscribeAutoFetchOverride, () => readAutoFetchOverride(repoPath));
  const autoFetchMinutes = effectiveAutoFetchMinutes(autoFetchOverride, fetchSettings.settings.autoFetchMinutes);
  const lastFetchedAt = useSyncExternalStore(subscribeLastFetch, () => lastFetchAt(repoPath));
  const { openDialog } = appState;
  const openCredentials = useCallback(
    (remoteName: string) => openDialog({ kind: "remote", action: "credentials", remoteName }),
    [openDialog],
  );
  useAutoFetch({
    client,
    repoPath,
    // Only the shown tab fetches; a tab kept mounted in the background (#642) waits.
    minutes: active ? autoFetchMinutes : 0,
    prune: appState.state.fetchPrune,
    busy: pending || transfer !== null,
    refresh: appState.refresh,
    notify: pushToast,
    openCredentials,
  });
  // A tab switched back to shows its lists where they were (#642).
  useScrollMemory(workspaceElement, active);
  // Changes made outside the app show without a manual refresh (#650).
  useExternalChanges({
    client,
    repoPath,
    active,
    busy: discardDropBlockedReason !== null,
    checkForChanges: appState.checkForChanges,
  });
  // What an Abort would lose, for its confirmation (#979).
  const abortWork = useAbortWork(appState.state, mergeEditor.current?.edited ?? false);
  const {
    abortRequest,
    setAbortRequest,
    continueRebase,
    terminalAbortRequest,
    setTerminalAbortRequest,
    runPickAction,
    runContinueSequence,
    continueSequence,
    abortSequence,
    abortRebase,
    terminalSequence,
    runTerminalAbort,
    abortTerminalSequence,
    abortMergeOrSequence,
    paletteAbortSequence,
    paletteAbortMerge,
  } = useSequenceActions(appState, pushToast, mounted, announce, undoToastAction, abortWork);
  // Cherry-pick, revert and reset of one commit, shared by the commit menu and the palette
  // (#507): the toast comes from the outcome (#107).
  const cherryPickCommit = (commitId: string, mainline: number | null) =>
    void runPickAction(
      () => appState.cherryPick(commitId, mainline),
      (outcome) => pickToast("CherryPick", outcome, commitId),
      (outcome) => outcome.kind === "Committed",
    );
  const revertCommit = (commitId: string, mainline: number | null) =>
    void runPickAction(
      () => appState.revertCommit(commitId, mainline),
      (outcome) => pickToast("Revert", outcome, commitId),
      (outcome) => outcome.kind === "Committed",
    );
  // Without committing (#1350): the change is staged and the commit box filled; a staged result
  // is one undo step.
  const applyWithoutCommit = (kind: SequenceKind, commitIds: string[], mainline: number | null = null) =>
    void runPickAction(
      () => appState.applyWithoutCommit(kind, commitIds, mainline),
      (outcome) => stagedToast(kind, outcome, commitIds),
      (outcome) => outcome.kind === "Staged",
    );
  const currentBranchName = appState.state.branches.find((branch) => branch.isCurrent)?.name ?? "HEAD";
  const resetToCommit = announce(
    (...[commitId]) => `Reset ${currentBranchName} to ${commitId.slice(0, 7)}`,
    appState.resetToCommit,
    { undoable: true },
  );
  // The commits the open search results or file history list, which the loaded graph may lack
  // (#515): the palette offers their commit actions too.
  const listedCommits = (): GraphCommit[] => [
    ...(commitSearch.results?.commits ?? []),
    ...(fileHistory.history?.entries.map((entry) => entry.commit) ?? []),
  ];
  // The dialogs return focus to the list showing the selection (#146): the commit menu passes
  // its list; from the palette, which is gone by then, it is looked up.
  const openCommitDialog = (
    kind: "Cherry-pick" | "Revert" | "Reset",
    commitId: string,
    returnFocusTo?: HTMLElement | null,
    withoutCommitting?: boolean,
  ) => {
    const isTarget = (candidate: GraphCommit) => candidate.id === commitId;
    const commit = appState.state.commits.find(isTarget) ?? listedCommits().find(isTarget);
    if (commit === undefined) return;
    setCommitDialog({
      kind,
      ...(withoutCommitting === true ? { withoutCommitting } : {}),
      commit,
      returnFocusTo:
        returnFocusTo ??
        workspaceElement?.querySelector<HTMLElement>(
          '[role="listbox"][aria-label="Commit history"], [role="listbox"][aria-label="Search results"], [role="listbox"][aria-label="File history commits"]',
        ) ??
        null,
    });
  };
  // Commits dragged from the graph onto the current branch (#744) run the commit menu's own
  // Cherry-pick, its parent picker, or the multi-selection's sequence.
  const commitDrag = useCommitDragSession((run) => {
    if (run.kind === "pick") cherryPickCommit(run.commitId, null);
    else if (run.kind === "choose-parent") openCommitDialog("Cherry-pick", run.commitId);
    else {
      void runPickAction(
        () => appState.cherryPickMany(run.commitIds),
        (outcome) => sequenceToast("CherryPick", outcome),
        sequenceUndoable,
      );
    }
  });
  const commitCommands: CommitCommands = {
    onCherryPick: (commitId) => cherryPickCommit(commitId, null),
    onRevert: (commitId) => revertCommit(commitId, null),
    onChooseParent: (action, commitId, withoutCommitting) => openCommitDialog(action, commitId, undefined, withoutCommitting),
    onApplyWithoutCommit: (kind, commitId) => applyWithoutCommit(kind, [commitId]),
    onReset: (commitId) => openCommitDialog("Reset", commitId),
    onEditNote: (commitId) => openDialog({ kind: "editNote", commitId }),
  };
  // A fetch's toast offers Pull when it left the branch behind (#661). Checked when clicked, not
  // when the toast appeared: the repository may have become busy since, and then it says why.
  const pullBlockedReason =
    operationDisabledReason ??
    (appState.state.pendingPull !== null ? "Choose how to finish the diverged pull first." : null);
  const latestPullBlock = useRef(pullBlockedReason);
  useEffect(() => {
    latestPullBlock.current = pullBlockedReason;
  });
  const { pullCurrentUpstream } = appState;
  const pullFromToast = useCallback(() => {
    const reason = latestPullBlock.current;
    if (reason !== null) pushToast(`Can't pull now. ${reason}`, { tone: "info" });
    else void pullCurrentUpstream();
  }, [pullCurrentUpstream, pushToast]);
  // A fetch that left the branch only ahead offers Push to its upstream (#999).
  const pushRemote = defaultPushRemote(appState.state.upstream, appState.state.headInfo.autoPushRemote);
  const latestPush = useRef({ reason: operationDisabledReason, remote: pushRemote });
  useEffect(() => {
    latestPush.current = { reason: operationDisabledReason, remote: pushRemote };
  });
  const { pushCurrentBranch } = appState;
  const pushFromToast = useCallback(() => {
    const { reason, remote } = latestPush.current;
    if (reason !== null) pushToast(`Can't push now. ${reason}`, { tone: "info" });
    else if (remote !== null) void pushCurrentBranch(remote);
  }, [pushCurrentBranch, pushToast]);
  useOutcomeToasts(appState.state, pushToast, undoToastAction, pullFromToast, pushFromToast);
  // A transfer that failed while another tab is shown (#1116): its banner waits in this tab, so a
  // toast says so where the user is, as a success would. A failure sets its error in the update
  // that ends the transfer; an error that was there before is another action's.
  const transferError = appState.state.error;
  const lastTransfer = useRef({ running: transfer !== null, error: transferError });
  useEffect(() => {
    const last = lastTransfer.current;
    lastTransfer.current = { running: transfer !== null, error: transferError };
    if (last.running && transfer === null && transferError !== null && transferError !== last.error && !active) {
      pushToast(transferError, { tone: "error" });
    }
  }, [transfer, transferError, active, pushToast]);
  // No banner while a dialog handles the same error (#996): the identity dialog, the hook
  // failure's output, the force push confirm. Closing the last two brings it back. A dialog that
  // shows its own failure (Rename branch, Create tag, New worktree, Connect, New pull request)
  // keeps it, Cancel too.
  const { error, errorSource } = appState.state;
  const errorFrom = (source: "dialog" | "read") =>
    error !== null && errorSource?.source === source && errorSource.error === error;
  const errorInDialog =
    appState.state.identityRequired !== null ||
    appState.state.hookFailure?.dialogOpen === true ||
    appState.state.dialog?.kind === "forcePush" ||
    errorFrom("dialog");
  // A failed read has no operation log entry for Details to open (#984): Copy details instead.
  const errorFromRead = errorFrom("read");
  // The banner's next steps, in its row (#984): a rejected push offers Pull first.
  const { forcePushOffer, hookFailure } = appState.state;
  const errorActions: InlineErrorAction[] = [
    ...(forcePushOffer !== null
      ? [
          { label: "Pull", primary: true, onClick: pullFromToast },
          {
            label: "Force push…",
            onClick: () => openDialog({ kind: "forcePush", remoteName: forcePushOffer.remoteName }),
          },
        ]
      : []),
    ...(hookFailure !== null && !hookFailure.dialogOpen
      ? [{ label: "Show hook output…", onClick: appState.openHookFailure }]
      : []),
  ];
  useStashSwitchToasts(appState.state, pushToast, undoToastAction);

  // The palette's commands, built only while it is open.
  const paletteCommands = () =>
    buildPaletteCommands({
      appState: {
        ...appState,
        abortRebase,
        abortSequence: paletteAbortSequence,
        abortMerge: paletteAbortMerge,
        rebaseContinue: continueRebase,
      },
      onShowShortcuts: () => setShortcutsOpen(true),
      onShowOperationLog: () => setOperationLog("latest"),
      onFocusCommitMessage: () => {
        selectRowClosingCompare("uncommitted");
        setFocusCommitMessage(true);
      },
      onCommitWith: (mode) => {
        selectRowClosingCompare("uncommitted");
        setCommitRequest(mode);
      },
      app: appCommands,
      tabs: {
        onOpenRepoTab: (path) => void onOpenRepoTab(path),
        otherOpenRepos: openRepos.filter((repo) => repo.path !== repoPath),
        onSwitchRepoTab,
        onCloseActiveRepoTab: () => onCloseRepoTab(repoPath),
      },
      sidebar: {
        panelVisibility: panelVisibility.visibility,
        // A section or remote the palette goes to shows the sidebar (a drawer when narrow).
        revealSection: (section) => {
          requestSidebar("show");
          sidebarReveal.revealSection(section);
        },
        revealRemote: (remoteName) => {
          requestSidebar("show");
          sidebarReveal.revealRemote(remoteName);
        },
        toggle: { shown: sidebarState !== "collapsed", run: () => toggleSidebar() },
      },
      userCommands: { commands: allUserCommands, run: runUserCommand, blockedReason: userCommandsBlocked },
      branchSwitch: {
        recentBranches: readRecentBranches(repoPath),
        onSwitchBranch: (name) => {
          recordRecentBranch(repoPath, name);
          void announce("Switched branch", appState.switchBranch)(name);
        },
        remoteBranches,
        // Like the Branches tree's remote Checkout: a local branch from the remote one (#726),
        // from the full ref so a tag named `origin/x` can't win (#1331). The backend sets its
        // upstream with the create, as `branch.autoSetupMerge` says (#1359).
        onCheckoutRemoteBranch: (remoteName, branchName) =>
          void (async () => {
            const failure = await announce(`Switched to ${branchName} from ${remoteName}/${branchName}`, appState.createBranch, {
              undoable: true,
            })(branchName, `refs/remotes/${remoteName}/${branchName}`, true);
            // The banner shows the failure (#1124).
            if (failure !== null) return;
            recordRecentBranch(repoPath, branchName);
          })(),
        // One step that creates and checks out (#656), so one Undo takes it back.
        onCreateAndSwitch: (name) =>
          void (async () => {
            const failure = await announce(`Created and switched to ${name}`, appState.createBranch, {
              undoable: true,
            })(name, "HEAD", true);
            if (failure !== null) return;
            recordRecentBranch(repoPath, name);
          })(),
      },
      diff: {
        settings: diffSettings.settings,
        update: diffSettings.update,
        currentFile,
        openCurrentFileHistory: () => {
          if (currentFile !== null) fileHistory.open(currentFile);
        },
        blameFile,
        openCurrentFileBlame: () => {
          if (blameFile === null) return;
          const selected = appState.state.selectedRow;
          const commitId = selected === "uncommitted" ? undefined : selected.commitId;
          setFileBlame((current) => ({ id: (current?.id ?? 0) + 1, path: blameFile, commitId }));
        },
        requestDiscardCurrentFile: () => {
          if (currentFile === null) return;
          appState.selectRow("uncommitted");
          setDiscardRequest({ kind: "file", path: currentFile });
        },
        requestDiscardAllUnstaged: () => {
          appState.selectRow("uncommitted");
          setDiscardRequest({ kind: "all" });
        },
        requestDeleteUntracked: () => {
          appState.selectRow("uncommitted");
          setDiscardRequest({ kind: "untracked" });
        },
        currentDiff:
          currentDiff.current === null
            ? null
            : {
                ...currentDiff.current,
                wrapped: currentDiff.isWrapped(),
                wholeFile: currentDiff.isWholeFile(),
                toggleWrap: currentDiff.toggleWrap,
                toggleWholeFile: currentDiff.toggleWholeFile,
              },
        mergeEditor: mergeEditor.current,
        selection: fileSelection,
        requestDiscardSelection: () => {
          if (fileSelection === null || fileSelection.staged) return;
          appState.selectRow("uncommitted");
          setDiscardRequest({ kind: "files", paths: fileSelection.paths });
        },
      },
      undo: {
        undoLabel: appState.state.undoState.undo,
        redoLabel: appState.state.undoState.redo,
        onUndo: handleUndo,
        onRedo: handleRedo,
        onClearHistory: () => setClearUndoOpen(true),
      },
      search: { onSearchCommits: requestSearchFocus },
      tools: {
        onOpenTerminal: externalTools.openTerminal,
        onRevealRepository: () => externalTools.reveal(null),
        onOpenCurrentFileInEditor: () => {
          if (currentFile !== null) externalTools.openInEditor(currentFile, null);
        },
        onOpenCurrentFileInDiffTool: () => {
          if (currentFile !== null) externalTools.openDiffTool(currentFile, { kind: "Unstaged" });
        },
        rootFiles: rootFileItems(rootFiles),
        onOpenRootFile: externalTools.openRootFile,
      },
      goTo: {
        onGoToCommit: (revision) => void goTo.goToRevision(revision),
        onSearchHistory: searchHistory,
        onGoToBranch: (kind, name) => void goTo.goToBranch(kind, name),
        onGoToTag: (name, commitId) => void goTo.goToTag(name, commitId),
        onGoToStash: (commitId) => reveal({ commitId }),
        onGoBack: navigation.canGoBack ? navigation.goBack : undefined,
        onGoForward: navigation.canGoForward ? navigation.goForward : undefined,
      },
      commit: { ...commitCommands, listedCommits: listedCommits() },
      forgeLinks,
    });

  // What the diff pane's views and the commit dock can do (#491), read from
  // `WorkspaceActionsContext` instead of being passed down through every level.
  const workspaceActions: WorkspaceActions = {
    onSelectRow: appState.selectRow,
    onStageFile: appState.stageFile,
    onUnstageFile: appState.unstageFile,
    onStageAllFiles: appState.stageAllFiles,
    onUnstageAllFiles: appState.unstageAllFiles,
    onStageHunk: appState.stageHunk,
    onUnstageHunk: appState.unstageHunk,
    // One press, like every undoable action: the toast offers Undo (#662).
    onDiscardHunk: (path, oldStart, newStart, hunk, expectedLines) =>
      announce(`Discarded a hunk in ${path}`, appState.discardHunk, { undoable: true })(path, oldStart, newStart, hunk, expectedLines),
    onStageLines: (p, o, n, c, idx, shown) =>
      announce(linesToast("Staged", idx.length), appState.stageLines, { undoable: true })(p, o, n, c, idx, shown),
    onUnstageLines: (p, o, n, c, idx, shown) =>
      announce(linesToast("Unstaged", idx.length), appState.unstageLines, { undoable: true })(p, o, n, c, idx, shown),
    onDiscardLines: (p, o, n, c, idx, shown) =>
      announce(linesToast("Discarded", idx.length), appState.discardLines, { undoable: true })(p, o, n, c, idx, shown),
    // Re-checked: the repository can become busy while a confirmation is open (#521).
    onDiscardFile: (path) =>
      discardDropBlockedReason !== null
        ? undefined
        : announce(`Discarded changes to ${path}`, appState.discardFile, { undoable: true })(path),
    onDiscardAllUnstaged: (paths) => {
      if (discardDropBlockedReason === null) void announce("Discarded all unstaged changes", appState.discardAllUnstaged, { undoable: true })(paths);
    },
    onDiscardFiles: (paths) => {
      if (discardDropBlockedReason !== null) return;
      void announce(`Discarded changes to ${paths.length} ${paths.length === 1 ? "file" : "files"}`, appState.discardAllUnstaged, {
        undoable: true,
      })(paths);
    },
    // `discardAllUnstaged` deletes the untracked paths it is given (#622).
    onDeleteUntracked: (paths) => {
      if (discardDropBlockedReason !== null) return;
      void announce(`Deleted ${paths.length} untracked ${paths.length === 1 ? "file" : "files"}`, appState.discardAllUnstaged, {
        undoable: true,
      })(paths);
    },
    stagedEditor: {
      read: appState.readStagedText,
      save: (path, expected, text) =>
        announce(`Saved the staged version of ${path}`, appState.writeStagedText, { undoable: true })(path, expected, text),
    },
    onIgnorePath: (pattern) => announce(`Added ${pattern} to .gitignore`, appState.ignorePath, { undoable: true })(pattern),
    onIgnorePaths: (patterns) =>
      // One undo step for all of them (#528), so the toast offers Undo like `onIgnorePath`'s.
      announce(`Added ${patterns.length} ${patterns.length === 1 ? "pattern" : "patterns"} to .gitignore`, appState.ignorePaths, {
        undoable: true,
      })(patterns),
    onResolveConflict: appState.resolveConflict,
    onResolveAddDeleteConflict: appState.resolveAddDeleteConflict,
    onExcludePaths: (patterns) =>
      announce(
        patterns.length === 1
          ? `Added ${patterns[0]} to .git/info/exclude`
          : `Added ${patterns.length} patterns to .git/info/exclude`,
        appState.excludePaths,
        { undoable: true },
      )(patterns),
    onStopTracking: (paths, ignore) =>
      announce(`Stopped tracking ${filesNamed(paths)}`, appState.stopTracking, { undoable: true })(paths, ignore),
    onSetExecutable: (paths, executable) =>
      announce(`Marked ${filesNamed(paths)} as ${executable ? "executable" : "not executable"}`, appState.setExecutable, {
        undoable: true,
      })(paths, executable),
    onMarkResolved: appState.markResolved,
    onForgetResolution: (path) => announce(`Forgot the recorded resolution of ${path}`, appState.forgetResolution)(path),
    onResolveWholeFile: (path, side) => void appState.resolveWholeFile(path, side),
    // Not undo steps, as no conflict resolution is: aborting the merge or rebase undoes them.
    onResolveWholeFiles: appState.resolveWholeFiles,
    onMarkResolvedPaths: appState.markResolvedPaths,
    onCommit: commitWithToast,
    commitFlow,
    onAmendCommit: (message, options) => announce("Amended commit", amendAndRecord, { undoable: true })(message, appState.state.skipHooks, options),
    onSetAmendMode: appState.setAmendMode,
    onSaveStash: announce(stashedMessage(appState.state.status), () => appState.saveStash()),
    onOpenStashDialog: (paths) => openDialog({ kind: "stash", paths }),
    onOpenStashLines: (lines) => openDialog({ kind: "stash", paths: [lines.path], lines }),
    onRebaseEditMessage: appState.setRebaseEditMessage,
    onRebaseCommitPart: appState.rebaseCommitPart,
    splittingCommit: appState.state.splitting,
    onCommitDraftChange: handleCommitDraftChange,
    onCommitMessageFocused: clearFocusCommitMessage,
    commitRequest,
    onCommitRequestHandled: clearCommitRequest,
    onCommitMessageCleared: appState.clearCommitMessageHandled,
    commitHooks: {
      skip: appState.state.skipHooks,
      onToggleSkip: appState.setSkipHooks,
      // Only a commit's, amend's or Continue's hooks; the others show in the "Hook status" strip
      // (#185).
      running: appState.state.hookRun?.source === "Commit" ? appState.state.hookRun : null,
      onCancel: () => void appState.cancelHookRun(),
    },
    onOpenFileHistory: fileHistory.open,
    onOpenLineHistory: fileHistory.openLines,
    onOpenFolderHistory: openFolderHistory,
    onExportFolder: (commitId, folder) => openDialog({ kind: "exportArchive", commitId, label: null, folder }),
    onEditNote: (commitId) => openDialog({ kind: "editNote", commitId }),
    externalTools,
    onRestoreFileVersion: (commitId, path) =>
      announce(`Restored ${path} from ${commitId.slice(0, 7)}`, appState.restoreFileVersion, { undoable: true })(commitId, path),
    patchActions: diffPanePatchActions,
    stashActions: {
      onApply: (index, restoreIndex) => void appState.applyStash(index, restoreIndex),
      onPop: (index, restoreIndex) => void appState.popStash(index, restoreIndex),
      onDrop: (index) => void dropStash(index),
      onRestoreFile: (stashId, path, untracked) =>
        void announce(`Restored ${path} from the stash`, appState.restoreStashFile, { undoable: true })(stashId, path, untracked),
      blockers: storedStashBlockers,
    },
    onCurrentFileChange: setCurrentFile,
    onSelectionChange: setFileSelection,
  };

  // One value for as long as nothing in it changed (#844): its consumers (the diff panes, the
  // commit dock) skip the workspace's other updates.
  const stableWorkspaceActions = useStableValue(workspaceActions);

  // The operation log (#889): from the palette, the Help menu, and the error banner's "Show
  // details", which opens it on the newest failed operation.
  const [operationLog, setOperationLog] = useState<"latest" | "latestFailed" | null>(null);
  useEffect(() => {
    if (!active) return;
    return onWorkspaceRequest((request) => {
      if (request === "operationLog") setOperationLog("latest");
    });
  }, [active]);

  // Patch files dropped on the window (#649), applied like "Apply patch…": behind the repository
  // guard, whose reason a warning names instead.
  const { applyPatchFiles } = appState;
  const dropBlockedReason = repositoryOperationDisabled ? (operationDisabledReason ?? "Another action is running.") : null;
  useEffect(() => {
    if (!active) return;
    return onWorkspaceRequest((request) => {
      if (typeof request !== "object" || request.kind !== "applyPatches") return;
      if (dropBlockedReason !== null) pushToast(`Can't apply the patch now. ${dropBlockedReason}`, { tone: "warning" });
      else void applyPatchFiles(request.paths, request.files);
    });
  }, [active, applyPatchFiles, dropBlockedReason, pushToast]);

  // Closing this tab while a transfer/merge/rebase is in progress would orphan it mid-operation
  // — report busy status up so `App`'s `RepoTabs` can disable this tab's close button, the same
  // rule that already disables every other mutating action while this is true.
  // A tab in the background (#642) counts only while something of it runs: a paused merge or
  // rebase lives on disk, so closing that tab loses nothing, as when it was unmounted.
  const reportedBusy = active ? repositoryOperationDisabled : discardDropBlockedReason !== null;
  useEffect(() => {
    onBusyChange(repoPath, reportedBusy);
  }, [repoPath, reportedBusy, onBusyChange]);
  // `App` unmounts a background tab's workspace once enough other tabs were shown since (#642),
  // possibly mid-operation, before its "no longer busy" report can ever fire — which would leave
  // that tab's close button disabled for good. Clear it on the way out: the worker
  // finishes its current command and exits cleanly, and every paused operation lives on disk
  // (`MERGE_HEAD`, `sequence.json`, `rebase.json`), so `refresh()` re-reads it on remount.
  useEffect(() => () => onBusyChange(repoPath, false), [repoPath, onBusyChange]);

  return (
    // `data-active-repo` marks which workspace is the visible one. `App` keeps the workspaces of
    // the last few shown tabs mounted (#642), hidden with `display: none` while another tab is
    // shown, so their selection, scroll position and open panels survive a tab switch. `active`
    // gates everything that listens globally (shortcuts, palette and drop requests, focus
    // checks, automatic fetch), so a hidden workspace never reacts.
    <CurrentDiffContext.Provider value={currentDiff}>
    <MergeEditorContext.Provider value={mergeEditor}>
    <WorkspaceActionsContext.Provider value={stableWorkspaceActions}>
    <CopyToClipboardContext.Provider value={clipboard.copy}>
    <CommitDragContext.Provider value={commitDrag}>
    <UserCommandsContext.Provider value={userCommandsApi}>
    <ForgeLinksContext.Provider value={forgeLinks}>
    <div
      ref={setWorkspaceElement}
      style={{ display: active ? "contents" : "none" }}
      data-active-repo={active ? "true" : "false"}
      role="tabpanel"
      id={repoPanelId(repoPath)}
      aria-labelledby={repoTabId(repoPath)}
    >
      <OperationStatusStrip
        merging={appState.state.mergeMessage !== null}
        operation={appState.state.headInfo.operation}
        operationLeftover={appState.state.headInfo.operationLeftover}
        rebaseProgress={appState.state.rebaseProgress}
        rebase={appState.state.headInfo.rebase}
        splittingCommit={appState.state.splitting}
        editingCommit={appState.state.editing}
        rebaseOnto={
          appState.state.headInfo.rebase === null
            ? null
            : rebaseOntoName(appState.state.headInfo.rebase.onto, appState.state.commits)
        }
        // An edit stop's message box left empty, before any part (#995): as the dock said.
        continueBlockedReason={
          appState.state.editMessage === "blank" && (appState.state.headInfo.rebase?.splitParts ?? 0) === 0
            ? "Write a commit message."
            : null
        }
        sequence={appState.state.headInfo.sequence}
        bisect={appState.state.headInfo.bisect}
        headId={appState.state.headInfo.headId}
        onBisectMark={(mark, commitId) => void appState.bisectMark(mark, commitId)}
        onBisectReset={() => void appState.bisectReset()}
        terminalSequence={terminalSequence}
        terminalRebase={appState.state.headInfo.terminalRebase}
        onAbortTerminalSequence={abortTerminalSequence}
        pending={appState.state.pending}
        conflictCount={appState.state.status.filter((entry) => entry.kind === "Conflicted").length}
        onAbortMerge={abortMergeOrSequence}
        onAbortRebase={() => void abortRebase()}
        onContinueSequence={continueSequence}
        onAbortSequence={abortSequence}
        mergeMessage={appState.state.mergeMessage}
        currentBranch={appState.state.branches.find((branch) => branch.isCurrent)?.name ?? null}
        onGoToConflict={goToConflict}
        onContinueRebase={() => void continueRebase()}
      />
      <HookRunStrip running={appState.state.hookRun} onCancel={() => void appState.cancelHookRun()} />
      {externalTools.error !== null && (
        <div className={styles.errorLayer}>
          <InlineError message={externalTools.error} copyDetails onDismiss={externalTools.dismissError} />
        </div>
      )}
      {clipboard.error !== null && (
        <div className={styles.errorLayer}>
          <InlineError message={clipboard.error} copyDetails onDismiss={clipboard.dismissError} />
        </div>
      )}
      {appState.state.error !== null && !errorInDialog && (
        <div className={styles.errorLayer}>
          <InlineError
            message={appState.state.error}
            hint={appState.state.errorHint ?? undefined}
            earlier={earlierErrors.earlier}
            actions={errorActions}
            copyDetails={errorFromRead}
            onDetails={errorFromRead ? undefined : () => setOperationLog("latestFailed")}
            onDismiss={earlierErrors.dismiss}
          />
        </div>
      )}
      {active && operationLog !== null && (
        <OperationLogDialog
          client={client}
          repoPath={repoPath}
          focus={operationLog}
          runAgain={{
            run: (rerun) =>
              runRerun(rerun, {
                ...appState,
                // As its menu item would: asking first, showing output, as the command is set up.
                runUserCommand: (commandId, context) => {
                  const command = userCommandsApi?.commands.find((candidate) => candidate.id === commandId);
                  if (command !== undefined) userCommandsApi?.run(command, context);
                },
              }),
            blockedReason: (rerun) =>
              repositoryOperationDisabled
                ? (operationDisabledReason ?? "Another action is running.")
                : rerunBlockedReason(rerun, {
                    remotes: appState.state.remotes.map((remote) => remote.name),
                    branches: appState.state.branches.map((branch) => branch.name),
                    userCommands: userCommandsApi?.commands.map((command) => command.id) ?? [],
                    userCommandsBlocked,
                  }),
          }}
          onClose={() => setOperationLog(null)}
        />
      )}
      {active && clearUndoOpen && (
        <ConfirmDialog
          title="Clear undo history"
          message={
            <>
              <p>
                Undo and Redo keep copies of your uncommitted and untracked files, and of changes you discarded, in
                this repository. A mirror push, a bundle of all refs or a mirror clone copies them too.
              </p>
              <p>Clear the undo history of this repository? Undo and Redo then have nothing to go back to.</p>
              <p>This can't be undone.</p>
            </>
          }
          confirmLabel="Clear undo history"
          tone="danger"
          confirmDisabled={discardDropBlockedReason !== null}
          confirmReason={discardDropBlockedReason}
          onConfirm={() => {
            void appState.clearHistory().then(() => setClearUndoOpen(false));
          }}
          onCancel={() => setClearUndoOpen(false)}
        />
      )}
      {active && userCommandRunner.confirming !== null && (
        <ConfirmDialog
          title={`Run ${userCommandRunner.confirming.command.name}`}
          message={
            <>
              <p>Run {userCommandRunner.confirming.command.name}?</p>
              <p>
                <code>{userCommandRunner.confirming.command.commandLine}</code>
              </p>
            </>
          }
          confirmLabel="Run"
          onConfirm={userCommandRunner.confirm}
          onCancel={userCommandRunner.cancelConfirm}
        />
      )}
      {active && userCommandRunner.output !== null && (
        <UserCommandOutputDialog
          output={userCommandRunner.output}
          onStop={userCommandRunner.stop}
          onClose={userCommandRunner.closeOutput}
        />
      )}
      <WorkspaceDialogs
        active={active}
        repoPath={repoPath}
        client={client}
        appState={appState}
        announce={announce}
        pushToast={pushToast}
        operationDisabled={repositoryOperationDisabled}
        operationDisabledReason={operationDisabledReason}
        runContinueSequence={runContinueSequence}
        retryWithCurrentMessage={retryWithCurrentMessage}
        terminalAbortRequest={terminalAbortRequest}
        onTerminalAbortRequestChange={setTerminalAbortRequest}
        runTerminalAbort={runTerminalAbort}
        abortRequest={abortRequest}
        onAbortRequestChange={setAbortRequest}
        onRebaseContinue={continueRebase}
        commitDialog={commitDialog}
        onCommitDialogChange={setCommitDialog}
        onCherryPick={cherryPickCommit}
        onRevert={revertCommit}
        onApplyWithoutCommit={applyWithoutCommit}
        onReset={resetToCommit}
        paletteOpen={paletteOpen}
        onPaletteOpenChange={setPaletteOpen}
        paletteCommands={paletteCommands}
        paletteInitialPicker={paletteInitialPicker}
        shortcutsOpen={shortcutsOpen}
        onShortcutsOpenChange={setShortcutsOpen}
      />
      {/* Busy while the first reads are out, or while an action other than a transfer runs: a
          transfer leaves browsing to the user and says so in the toolbar instead (#659, #660). */}
      <div
        ref={setBodyElement}
        className={styles.workspaceBody}
        aria-busy={!appState.state.loaded || (pending && appState.state.transferSubject === null)}
      >
      <RepoToolbar
        sidebar={{ state: sidebarState, controls: sidebarId, onToggle: toggleSidebar }}
        branch={{
          current: currentBranch,
          detachedAt: appState.state.headInfo.detachedAt,
          rebasing: rebasingBranch(appState.state.headInfo),
          unbornBranch: appState.state.headInfo.unbornBranch ?? null,
          upstream: appState.state.upstream,
          onOpenSwitcher: openBranchSwitcher,
        }}
        navigation={{
          canGoBack: navigation.canGoBack,
          canGoForward: navigation.canGoForward,
          onGoBack: navigation.goBack,
          onGoForward: navigation.goForward,
        }}
        sync={{
          remotes: appState.state.remotes,
          upstream: appState.state.upstream,
          detachedAt: appState.state.headInfo.detachedAt,
          operationDisabled: repositoryOperationDisabled,
          operationDisabledReason,
          onFetch: appState.fetchRemote,
          onPull: appState.pullCurrentUpstream,
          onSync: appState.syncCurrentBranch,
          pullPending: appState.state.pendingPull !== null,
          pullStrategy,
          onPush: appState.pushCurrentBranch,
          autoPushRemote: appState.state.headInfo.autoPushRemote ?? null,
          prune: effectiveFetchPrune(appState.state.fetchPrune, appState.state.remotes, appState.state.upstream),
          onFetchAll: appState.fetchAllRemotes,
          onTogglePrune: appState.setFetchPrune,
          lastFetchedAt,
          autoFetchMinutes,
          activity: (
            <RepoActivity
              subject={appState.state.transferSubject}
              progress={transfer}
              pending={pending}
              // Fire-and-forget: the backend records the request, and the transfer's own terminal
              // event (errorKind "Cancelled") ends it.
              onCancel={(operationId) => void client.cancelTransfer(repoPath, operationId)}
            />
          ),
          onPublish: () => {
            if (currentBranch !== null) openDialog({ kind: "push", localBranch: currentBranch });
          },
          stash: {
            reason: stashBlockReason(appState.state),
            onStash: announce(stashedMessage(appState.state.status), () => appState.saveStash()),
            onStashWithOptions: () => openDialog({ kind: "stash", paths: [] }),
          },
        }}
        undo={{
          undoLabel: appState.state.undoState.undo,
          redoLabel: appState.state.undoState.redo,
          disabled: pending || transfer !== null,
          disabledReason: operationDisabledReason,
          onUndo: handleUndo,
          onRedo: handleRedo,
        }}
        applyPatch={{
          // Like the palette's "Apply patch…": behind the repository guard.
          disabledReason: repositoryOperationDisabled ? (operationDisabledReason ?? "Another action is running.") : null,
          onApplyPatch: () => void appState.applyPatchFile(),
          onApplyPatchFromClipboard: () => void appState.applyPatchFromClipboard(),
        }}
        onRefresh={() => void appState.refresh({ full: true })}
      />
      <SplitView
        storageKey="sidebar-width"
        defaultWidth={260}
        minWidth={200}
        maxWidth={420}
        collapsible
        forceCollapsed={narrow}
        label="Sidebar width"
        leftRegion="Sidebar"
        leftId={sidebarId}
        request={sidebarRequest}
        onLeftStateChange={setSidebarState}
        left={
          <WorkspaceSidebar
            appState={appState}
            announce={announce}
            operationDisabled={repositoryOperationDisabled}
            operationDisabledReason={operationDisabledReason}
            panelVisibility={panelVisibility}
            compare={compare}
            goTo={goTo}
            onSelectRow={selectRowClosingCompare}
            onDropStash={dropStash}
            stashBlockers={storedStashBlockers}
            onOpenRepoTab={onOpenRepoTab}
            revealRequest={sidebarReveal.request}
            graphLayout={graphLayout}
          />
        }
        right={
          <WorkspaceMain
            graphLayout={graphLayout}
            graphRows={graphRows}
            stashBlockers={storedStashBlockers}
            onDropStash={dropStash}
            repoPath={repoPath}
            client={client}
            appState={appState}
            announce={announce}
            operationDisabled={repositoryOperationDisabled}
            operationDisabledReason={operationDisabledReason}
            goTo={goTo}
            fileHistory={fileHistory}
            commitSearch={commitSearch}
            compare={compare}
            fileBlame={fileBlame}
            onCloseFileBlame={closeFileBlame}
            searchFocusRequested={searchFocusRequested}
            onSearchFocusHandled={clearSearchFocusRequest}
            onRequestSearch={requestSearchFocus}
            onSelectRow={selectRowClosingCompare}
            revealRequest={revealRequest}
            onCherryPick={cherryPickCommit}
            onRevert={revertCommit}
            runPickAction={runPickAction}
            onApplyWithoutCommit={(kind, ids) => applyWithoutCommit(kind, ids)}
            onOpenCommitDialog={openCommitDialog}
            onEditHeadMessage={() => {
              // Reword… on HEAD (#981): the Reword dialog, which changes the message only.
              const headId = appState.state.headInfo.headId;
              if (headId !== null) openDialog({ kind: "reword", commitId: headId, onto: null });
            }}
            onOpenFolderHistory={openFolderHistory}
            externalTools={externalTools}
            discardRequest={discardRequest}
            onDiscardRequestChange={setDiscardRequest}
            conflictRequest={conflictRequest}
            onConflictRequestHandled={() => setConflictRequest(false)}
            fileRequest={fileRequest}
            onFileRequestHandled={clearFileRequest}
            initialCommitDraft={getCommitDraft(repoPath)}
            discardBlockedReason={discardDropBlockedReason}
            focusCommitMessage={focusCommitMessage}
          />
        }
      />
      </div>
    </div>
    </ForgeLinksContext.Provider>
    </UserCommandsContext.Provider>
    </CommitDragContext.Provider>
    </CopyToClipboardContext.Provider>
    </WorkspaceActionsContext.Provider>
    </MergeEditorContext.Provider>
    </CurrentDiffContext.Provider>
  );
}
