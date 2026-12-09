import { SearchMatchBar } from "./components/SearchMatchBar";
import { useSearchView, writeSearchView } from "./lib/searchViewPreference";
import { useSearchMatches } from "./state/useSearchMatches";
import type { CommitGraphLayout } from "./lib/useCommitGraphLayout";
import type { GraphStashRows } from "./lib/graphStashRows";
import type { StashBlockers } from "./lib/actions/stashActions";
import { useCallback, useMemo, useRef, useState } from "react";
import type { CommitDraft } from "./components/CommitBox";
import { CommitGraph } from "./components/CommitGraph";
import { GraphFilterStrip } from "./components/GraphFilterStrip";
import { remoteBranchesAt } from "./lib/graphSelection";
import { CommitSearchBar } from "./components/CommitSearchBar";
import { CommitSearchResults } from "./components/CommitSearchResults";
import { CompareDiffPane } from "./components/CompareDiffPane";
import { DiffPane, type DiscardRequest } from "./components/DiffPane";
import type { WorkingFileRequest } from "./components/UncommittedDiffPane";
import { FileBlamePane, type FileBlameRequest } from "./components/FileBlamePane";
import { FileHistoryList } from "./components/FileHistoryList";
import { GoToNotice } from "./components/GoToNotice";
import { SkeletonRows } from "./components/primitives/SkeletonRows";
import { SplitView } from "./components/primitives/SplitView";
import { StackedSplitView } from "./components/primitives/StackedSplitView";
import { useDetailsPosition } from "./lib/layoutPreferences";
import type { RepoClient, SequenceKind } from "./ipc/RepoClient";
import { issueForgeRepository } from "./lib/messageLinks";
import { sequenceToast, sequenceUndoable } from "./lib/operationStatus";
import type { useAnnounce } from "./state/useAnnounce";
import type { SelectedRow, UseAppStateResult } from "./state/useAppState";
import type { UseCommitSearchResult } from "./state/useCommitSearch";
import type { UseCompareResult } from "./state/useCompare";
import type { ExternalToolsApi } from "./state/useExternalTools";
import type { UseFileHistoryResult } from "./state/useFileHistory";
import type { UseGoToResult } from "./state/useGoTo";
import type { VisitKind } from "./lib/navigationHistory";
import { commitsPatchName } from "./state/usePatchActions";
import type { useSequenceActions } from "./state/useSequenceActions";
import { useCommitLineStats } from "./state/useCommitLineStats";
import { useShowLineStats, writeShowLineStats } from "./lib/lineStatsPreference";
import { FETCH_MORE_COMMITS } from "./lib/shallowHistory";
import { upstreamFetchRemote, upstreamRemoteName } from "./lib/upstream";
import { upstreamPushTarget } from "./lib/pushTarget";
import { useCopyToClipboard } from "./state/useCopyToClipboard";
import { FindScope } from "./components/FindScope";

/**
 * `RepoWorkspace`'s main area (#491): the commit list (the graph, search results or a file's
 * history) beside the diff pane (or a compare), or above it (Preferences → Layout, #1263). The sync actions are in `RepoToolbar` (#637). The diff pane's actions come from
 * `WorkspaceActionsContext`.
 */
export function WorkspaceMain({
  repoPath,
  client,
  appState,
  announce,
  operationDisabled: repositoryOperationDisabled,
  operationDisabledReason,
  goTo,
  fileHistory,
  commitSearch,
  compare,
  fileBlame,
  onCloseFileBlame,
  searchFocusRequested,
  onSearchFocusHandled: clearSearchFocusRequest,
  onRequestSearch: requestSearchFocus,
  onSelectRow: selectRowClosingCompare,
  revealRequest,
  onCherryPick: cherryPickCommit,
  onRevert: revertCommit,
  runPickAction,
  onApplyWithoutCommit,
  onOpenCommitDialog: openCommitDialog,
  onEditHeadMessage,
  onOpenFolderHistory: openFolderHistory,
  externalTools,
  discardRequest,
  onDiscardRequestChange: setDiscardRequest,
  conflictRequest,
  onConflictRequestHandled,
  fileRequest,
  onFileRequestHandled,
  initialCommitDraft,
  discardBlockedReason: discardDropBlockedReason,
  focusCommitMessage,
  graphLayout,
  graphRows,
  stashBlockers,
  onDropStash,
}: {
  repoPath: string;
  client: RepoClient;
  appState: UseAppStateResult;
  announce: ReturnType<typeof useAnnounce>;
  // The one "repository busy" rule and its reason (`operationBlockers`, #495).
  operationDisabled: boolean;
  operationDisabledReason: string | null;
  goTo: UseGoToResult;
  fileHistory: UseFileHistoryResult;
  commitSearch: UseCommitSearchResult;
  compare: UseCompareResult;
  /** A file's blame VSCode asked for (#1322), shown in place of the diff pane; `null` for none. */
  fileBlame: FileBlameRequest | null;
  onCloseFileBlame: () => void;
  // Ctrl/Cmd+F or the palette asked to focus the search field.
  searchFocusRequested: boolean;
  onSearchFocusHandled: () => void;
  onRequestSearch: () => void;
  // Selects a row, closing an open compare; `kind` as `selectRow`'s.
  onSelectRow: (row: SelectedRow, kind?: VisitKind) => void;
  // "Go to" (#441): bumped to scroll the graph to the selected row.
  revealRequest: number;
  onCherryPick: (commitId: string, mainline: number | null) => void;
  onRevert: (commitId: string, mainline: number | null) => void;
  runPickAction: ReturnType<typeof useSequenceActions>["runPickAction"];
  // Opens the parent picker or the reset dialog of one commit (#507).
  // `withoutCommitting`: a merge commit's pick or revert without committing (#1350).
  onOpenCommitDialog: (
    kind: "Cherry-pick" | "Revert" | "Reset",
    commitId: string,
    returnFocusTo?: HTMLElement | null,
    withoutCommitting?: boolean,
  ) => void;
  // The commit menu's "without committing" items (#1350): ids oldest first.
  onApplyWithoutCommit: (kind: SequenceKind, commitIdsOldestFirst: string[]) => void;
  // "Edit commit message…" on HEAD: amend mode with the message field focused.
  onEditHeadMessage: () => void;
  onOpenFolderHistory: (folder: string) => void;
  externalTools: ExternalToolsApi;
  discardRequest: DiscardRequest | null;
  onDiscardRequestChange: (request: DiscardRequest | null) => void;
  /** "Go to conflict" (#665): show the first conflicted file, then call the handler. */
  conflictRequest: boolean;
  onConflictRequestHandled: () => void;
  /** "Show Changes in Browsitory" (#1353): make the working tree file current, then call the handler. */
  fileRequest: WorkingFileRequest | null;
  onFileRequestHandled: () => void;
  initialCommitDraft: CommitDraft | undefined;
  // Why discarding can't run now (`busyReason`, #521), else `null`.
  discardBlockedReason: string | null;
  focusCommitMessage: boolean;
  // The graph's lanes, shared with the sidebar's swatches (#673).
  graphLayout: CommitGraphLayout;
  /** The graph's rows with the stashes drawn in (#1254), which `graphLayout` lays out. */
  graphRows: GraphStashRows;
  stashBlockers: StashBlockers;
  onDropStash: (index: number) => Promise<void>;
}) {
  const searchResultsRef = useRef<HTMLUListElement>(null);
  // #1263: the commit details beside the commit list, or below it (Preferences → Layout).
  const detailsPosition = useDetailsPosition();
  // A conflicted file is open in the merge editor (#980): the history column narrows meanwhile.
  const [conflictFileOpen, setConflictFileOpen] = useState(false);
  // #620: the commit list's lines-changed badges, counted as rows come into view.
  const showLineStats = useShowLineStats();
  const lineStats = useCommitLineStats(client, repoPath);
  const selectedRow = appState.state.selectedRow;
  const historyEntry =
    fileHistory.history !== null && typeof selectedRow === "object"
      ? fileHistory.history.entries.find((e) => e.commit.id === selectedRow.commitId) ?? null
      : null;
  const historyEntries = fileHistory.history?.entries;
  const searchCommits = commitSearch.results?.commits;
  // A search shows its matches in the graph (#687) or, with List, as a list of them alone.
  const searchView = useSearchView();
  const searchInGraph = commitSearch.results !== null && searchView === "graph";
  const graphCommits = appState.state.commits;
  // The remote branches whose tip is a loaded commit (#1260): the shown remote ones while no
  // remote selection is saved, and the ones the filter strip can say are hidden.
  const remoteInGraph = useMemo(() => remoteBranchesAt(graphCommits), [graphCommits]);
  const diffPaneCommits = useMemo(() => {
    if (historyEntries !== undefined) return historyEntries.map((e) => e.commit);
    if (searchCommits === undefined) return graphCommits;
    if (!searchInGraph) return searchCommits;
    // Any graph row can be selected, and a match the graph doesn't hold too.
    const loaded = new Set(graphCommits.map((commit) => commit.id));
    return [...graphCommits, ...searchCommits.filter((commit) => !loaded.has(commit.id))];
  }, [historyEntries, searchCommits, searchInGraph, graphCommits]);
  const { goToRevision } = goTo;
  const revealMatch = useCallback(
    (commitId: string) => {
      if (searchView === "graph") void goToRevision(commitId, undefined, { keepSearch: true });
      else selectRowClosingCompare({ commitId });
    },
    [searchView, goToRevision, selectRowClosingCompare],
  );
  const searchMatches = useSearchMatches(
    commitSearch.results,
    appState.state.selectedRow,
    graphCommits,
    commitSearch.loadMore,
    revealMatch,
  );
  const stepMatch = (direction: -1 | 1) => void searchMatches.step(direction);
  // "Push up to here" (#1398): where Push sends the current branch, when that is settled.
  const pushUpToHere = useMemo(() => {
    const target = upstreamPushTarget(appState.state.upstream);
    if (target === null) return undefined;
    return {
      ...target,
      onPush: (commitId: string) => void appState.pushCommit(target.pushRemote, commitId, null),
    };
  }, [appState]);
  // #612: the repository a commit message's `#123` links to.
  const upstreamRemote = upstreamRemoteName(appState.state.upstream);
  const issueForge = useMemo(
    () => issueForgeRepository(appState.state.forgeRepositories, upstreamRemote),
    [appState.state.forgeRepositories, upstreamRemote],
  );
  const currentBranch = appState.state.branches.find((branch) => branch.isCurrent)?.name ?? null;
  const shallow = appState.state.headInfo.shallow === true;
  // A shallow repository's history (#1319), from the remote the toolbar's Fetch uses.
  const historyRemote = upstreamFetchRemote(appState.state.upstream, appState.state.remotes) ?? undefined;
  const copyToClipboard = useCopyToClipboard();
  // "Copy describe" (#1323): `git describe --tags`, or the short SHA when no tag was found
  // before the commit, as `--always` gives it.
  const copyDescribe = (commitId: string) => {
    Promise.resolve()
      .then(() => client.getCommitDetails(repoPath, commitId))
      .then((details) => copyToClipboard(details.describe?.text ?? commitId.slice(0, 7), "describe"))
      .catch(() => copyToClipboard(commitId.slice(0, 7), "describe"));
  };
  // #448: "Save as patch…" for commits (oldest first).
  const savePatchOfCommits = (commitIds: string[]) =>
    void appState.savePatch({ kind: "Commits", commitIds }, commitsPatchName(commitIds, appState.state.commits));
  // #1321: "Copy as patch" for commits (oldest first).
  const copyPatchOfCommits = (commitIds: string[]) => void appState.copyPatch({ kind: "Commits", commitIds });
  // #1303: "Export as archive…" for a commit, or a tag badge's commit named after the tag.
  const exportArchive = (commitId: string, label: string | null) =>
    appState.openDialog({ kind: "exportArchive", commitId, label, folder: null });
  const history = (
    <>
    {goTo.notice !== null && <GoToNotice notice={goTo.notice} onDismiss={goTo.dismissNotice} />}
    {fileHistory.history !== null ? (
      <FileHistoryList
        history={fileHistory.history}
        selectedRow={appState.state.selectedRow}
        onSelectRow={selectRowClosingCompare}
        onClose={fileHistory.close}
        onLoadMore={fileHistory.loadMore}
        onRetry={fileHistory.retry}
        shallow={shallow}
      />
    ) : (
      <>
        <CommitSearchBar
          query={commitSearch.query}
          onQueryChange={commitSearch.setQuery}
          onClose={commitSearch.close}
          onFocusResults={() => searchResultsRef.current?.focus()}
          focusRequested={searchFocusRequested}
          onFocusHandled={clearSearchFocusRequest}
          error={commitSearch.results?.queryError ?? null}
          recentSearches={commitSearch.recentSearches}
          onRemoveRecentSearch={commitSearch.removeRecentSearch}
          showLineStats={showLineStats}
          onToggleLineStats={() => writeShowLineStats(!showLineStats)}
          collapseMerges={appState.state.collapseMerges}
          onToggleCollapseMerges={() => void appState.setCollapseMerges(!appState.state.collapseMerges)}
          onStepMatch={commitSearch.results === null ? undefined : stepMatch}
        />
        {commitSearch.results !== null && (
          <SearchMatchBar
            matches={searchMatches}
            view={searchView}
            onToggleList={() => writeSearchView(searchView === "list" ? "graph" : "list")}
          />
        )}
        <GraphFilterStrip
          selection={appState.state.graphSelection}
          remoteInGraph={remoteInGraph}
          onShowAll={() => void appState.showAllGraphBranches()}
        />
        {commitSearch.results !== null && !searchInGraph ? (
          <CommitSearchResults
            results={commitSearch.results}
            selectedRow={appState.state.selectedRow}
            onSelectRow={selectRowClosingCompare}
            onClose={commitSearch.close}
            onLoadMore={commitSearch.loadMore}
            onRetry={commitSearch.retry}
            onRequestSearch={requestSearchFocus}
            listRef={searchResultsRef}
            onStepMatch={stepMatch}
            shallow={shallow}
          />
        ) : !appState.state.loaded ? (
          // The first reads are still out (#660): placeholder rows, not an empty history.
          <SkeletonRows label="Loading history…" rows={12} />
        ) : (
          <CommitGraph
            onRequestSearch={requestSearchFocus}
            onCompareCommits={compare.compareCommits}
            onCompareWithWorkingTree={compare.compareWorkingTree}
            onSavePatch={savePatchOfCommits}
            onCopyPatch={copyPatchOfCommits}
            onExportArchive={exportArchive}
            hasMore={appState.state.hasMoreHistory}
            loadingMore={appState.state.loadingMoreHistory}
            onLoadMore={() => void appState.loadMoreHistory()}
            onFetchMoreHistory={
              historyRemote === undefined
                ? undefined
                : () => void appState.fetchHistory(historyRemote, { kind: "Deepen", commits: FETCH_MORE_COMMITS })
            }
            onFetchFullHistory={
              historyRemote === undefined ? undefined : () => void appState.fetchHistory(historyRemote, { kind: "Unshallow" })
            }
            onCopyDescribe={copyDescribe}
            status={appState.state.status}
            commits={graphRows.commits}
            stashRows={graphRows.stashes}
            stashBlockers={stashBlockers}
            onApplyStash={(index, restoreIndex) => void appState.applyStash(index, restoreIndex)}
            onPopStash={(index, restoreIndex) => void appState.popStash(index, restoreIndex)}
            onDropStash={onDropStash}
            onBranchFromStash={(stash) => appState.openDialog({ kind: "branchFromStash", commitId: stash.commitId })}
            selectedRow={appState.state.selectedRow}
            operationsBlocked={repositoryOperationDisabled}
            operationsBlockedReason={operationDisabledReason}
            onSelectRow={selectRowClosingCompare}
            onGoToCommit={(commitId) => void goTo.goToRevision(commitId)}
            onBranchFromCommit={appState.openCreateBranchDraft}
            onRebaseFromCommit={appState.openRebasePlanner}
            onRebaseSelection={appState.openRebaseSelection}
            headInfo={appState.state.headInfo}
            currentBranch={currentBranch}
            tags={appState.state.tags}
            currentBranchShown={
              currentBranch === null ||
              appState.state.graphSelection.local === null ||
              appState.state.graphSelection.local.includes(currentBranch)
            }
            onCherryPick={cherryPickCommit}
            onRevert={revertCommit}
            onApplyWithoutCommit={onApplyWithoutCommit}
            onCherryPickMany={(ids) =>
              void runPickAction(
                () => appState.cherryPickMany(ids),
                (outcome) => sequenceToast("CherryPick", outcome),
                sequenceUndoable,
              )
            }
            onRevertMany={(ids) =>
              void runPickAction(
                () => appState.revertMany(ids),
                (outcome) => sequenceToast("Revert", outcome),
                sequenceUndoable,
              )
            }
            onCheckoutCommit={announce((commitId) => `Checked out ${commitId.slice(0, 7)}`, appState.checkoutCommit, { undoable: true })}
            onBisectStart={(commitId) => void appState.bisectStart(commitId)}
            onBisectMark={(mark, commitId) => void appState.bisectMark(mark, commitId)}
            onBisectReset={() => void appState.bisectReset()}
            onChooseParent={openCommitDialog}
            onRequestReset={(commitId, returnFocusTo) => openCommitDialog("Reset", commitId, returnFocusTo)}
            onEditHeadMessage={onEditHeadMessage}
            onEditHistory={(commitId, onto, request) => void appState.editHistory(commitId, onto, request)}
            onFoldStaged={(commitId) => void appState.foldStaged(commitId)}
            onRewordCommit={(commitId, onto) => appState.openDialog({ kind: "reword", commitId, onto })}
            graphRemoteBranchSelection={appState.state.graphSelection.remote}
            onHideBranchesAt={(at) => void appState.hideGraphBranchesAt(at, remoteInGraph)}
            onShowOnlyBranchesAt={(at) => void appState.showOnlyGraphBranchesAt(at)}
            remotes={appState.state.remotes}
            onPushTag={(remoteName, tag) => void appState.pushTags(remoteName, [tag])}
            onDeleteTag={appState.deleteTag}
            onCreateTag={(commitId) => appState.openDialog({ kind: "createTag", commitId })}
            onEditNote={(commitId) => appState.openDialog({ kind: "editNote", commitId })}
            onDeleteTagFromRemote={(tagName) => appState.openDialog({ kind: "deleteRemoteTag", tagName })}
            onCompareTag={compare.compareBranch}
            onMergeTag={(refName) => appState.openDialog({ kind: "merge", branchName: refName })}
            onMergeCommit={(commitId) => appState.openDialog({ kind: "merge", branchName: commitId })}
            pushUpToHere={pushUpToHere}
            revealRequest={revealRequest}
            lineStats={showLineStats ? lineStats.stats : undefined}
            onCommitsVisible={showLineStats ? lineStats.request : undefined}
            expandedMerges={appState.state.expandedMerges}
            onExpandMerge={(mergeId, atLeast) => void appState.expandMerge(mergeId, atLeast)}
            onCollapseMerge={appState.collapseMerge}
            layout={graphLayout}
            searchMatches={searchInGraph ? searchMatches.ids : null}
            listRef={searchResultsRef}
            onStepMatch={stepMatch}
          />
        )}
      </>
    )}
    </>
  );
  // One find bar for the details pane (#1345): its diffs, blame and file headers.
  const detailsContent =
    fileBlame !== null ? (
      <FileBlamePane
        key={fileBlame.id}
        client={client}
        repoPath={repoPath}
        path={fileBlame.path}
        line={fileBlame.line}
        commitId={fileBlame.commitId}
        onClose={onCloseFileBlame}
        onSelectRow={selectRowClosingCompare}
      />
    ) : compare.compare !== null ? (
      <CompareDiffPane
        repoPath={repoPath}
        client={client}
        compare={compare.compare}
        commits={diffPaneCommits}
        refreshGeneration={appState.state.refreshGeneration}
        onSwap={compare.swap}
        onClose={compare.close}
        onRetry={compare.retry}
        onSelectRow={selectRowClosingCompare}
        onOpenFileHistory={fileHistory.open}
        onOpenLineHistory={fileHistory.openLines}
        onOpenFolderHistory={openFolderHistory}
        externalTools={externalTools}
        view={compare.view}
        onViewChange={compare.setView}
        sidesSwapped={compare.sidesSwapped}
        currentLabel={currentBranch ?? "HEAD"}
        onRevealCommit={(commitId) => {
          // Back returns to the compare (#1397).
          compare.park(commitId);
          void goTo.goToRevision(commitId);
        }}
        onCherryPickMany={(ids) =>
          void runPickAction(
            () => appState.cherryPickMany(ids),
            (outcome) => sequenceToast("CherryPick", outcome),
            sequenceUndoable,
          )
        }
        operationBlockedReason={operationDisabledReason}
      />
    ) : (
      <DiffPane
        repoPath={repoPath}
        client={client}
        selectedRow={appState.state.selectedRow}
        commits={diffPaneCommits}
        branchCommits={appState.state.commits}
        fileHistoryFocus={historyEntry === null ? null : { path: historyEntry.path, oldPath: historyEntry.oldPath }}
        stashes={appState.state.stashes}
        restoreBlockedReason={operationDisabledReason}
        issueForge={issueForge}
        tags={appState.state.tags}
        status={appState.state.status}
        refreshGeneration={appState.state.refreshGeneration}
        discardRequest={discardRequest}
        onDiscardRequestChange={setDiscardRequest}
        conflictRequest={conflictRequest}
        onConflictRequestHandled={onConflictRequestHandled}
        fileRequest={fileRequest}
        onFileRequestHandled={onFileRequestHandled}
        statusLoaded={appState.state.loaded}
        initialCommitDraft={initialCommitDraft}
        discardBlockedReason={discardDropBlockedReason}
        selectionBusyReason={appState.state.pending ? "Another action is in progress." : null}
        // A message prepared by a pick without committing (#1350) pre-fills the box the same way.
        mergeMessage={appState.state.mergeMessage ?? appState.state.preparedMessage}
        amendMode={appState.state.amendMode}
        headInfo={appState.state.headInfo}
        focusCommitMessage={focusCommitMessage}
        clearCommitMessage={appState.state.clearCommitMessage}
        rebaseProgress={appState.state.rebaseProgress}
        onConflictFileOpenChange={setConflictFileOpen}
      />
    );
  const details = <FindScope>{detailsContent}</FindScope>;
  if (detailsPosition === "below") {
    return (
      <StackedSplitView
        storageKey="history-diff-height"
        defaultHeight={defaultHistoryHeight()}
        minHeight={HISTORY_MIN_HEIGHT}
        maxHeight={HISTORY_MAX_HEIGHT}
        label="History and diff height"
        topRegion="History"
        bottomRegion="Diff"
        top={history}
        bottom={details}
      />
    );
  }
  return (
    <SplitView
      storageKey="history-diff-width"
      defaultWidth={defaultHistoryWidth()}
      minWidth={HISTORY_MIN_WIDTH}
      maxWidth={HISTORY_MAX_WIDTH}
      overrideWidth={conflictFileOpen ? MERGE_EDITOR_HISTORY_WIDTH : null}
      label="History and diff width"
      leftRegion="History"
      rightRegion="Diff"
      left={history}
      right={details}
    />
  );
}

const HISTORY_MIN_WIDTH = 280;
const HISTORY_MAX_WIDTH = 1200;
/**
 * The history column's width while a conflicted file is open (#980), not saved: at 1280×800 with
 * the sidebar at its default, it leaves the merge editor about 696 px, room for its three panes
 * (680). Below the 280 px a drag can reach; a drag or arrow key during it ends it.
 */
const MERGE_EDITOR_HISTORY_WIDTH = 240;

const HISTORY_MIN_HEIGHT = 120;
const HISTORY_MAX_HEIGHT = 2000;

/** The history's height with the details below it (#1263) until the user drags it: about 40% of the window. */
function defaultHistoryHeight(): number {
  return Math.min(HISTORY_MAX_HEIGHT, Math.max(HISTORY_MIN_HEIGHT, Math.round(window.innerHeight * 0.4)));
}

/**
 * The history column's width until the user drags it (#1004): about 40% of the window it opens
 * in, so a wide window shows longer subjects instead of an empty diff pane.
 */
function defaultHistoryWidth(): number {
  return Math.min(HISTORY_MAX_WIDTH, Math.max(HISTORY_MIN_WIDTH, Math.round(window.innerWidth * 0.4)));
}
