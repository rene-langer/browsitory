import { stableMemo } from "../lib/stableMemo";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type RefObject,
} from "react";
import { Archive } from "lucide-react";
import type { BisectInfo, BisectMark, CommitStats, GraphCommit, HeadInfo, RemoteInfo, StashEntry, StatusEntry, TagInfo, UpstreamInfo } from "../ipc/RepoClient";
import { type CommitGraphLayout, useCommitGraphLayout } from "../lib/useCommitGraphLayout";
import { laneColor } from "../lib/laneColors";
import {
  EMPTY_SELECTION,
  extendSelection,
  selectOnly,
  toggleCommit,
  type CommitSelection,
} from "../lib/commitSelection";
import {
  planRebaseSelection,
  presetForAction,
  presetPickAll,
  type PresetAction,
  type RebaseSelectionResult,
} from "../lib/rebaseSelection";
import { foldStagedCheck, historyEditChecks, type HistoryEditCheck, type HistoryEditRequest } from "../lib/historyEdits";
import { commitActions, commitMergePushActions, type PickAction } from "../lib/actions/commitActions";
import { commitRelations } from "../lib/commitRelation";
import { NO_BRANCH } from "../lib/actions/action";
import type { VisitKind } from "../lib/navigationHistory";
import type { SelectedRow } from "../state/useAppState";
import { useCopyToClipboard } from "../state/useCopyToClipboard";
import { useCommitDrag } from "../state/useCommitDrag";
import { CommitLaneGraphic, WorkingTreeLaneGraphic } from "./CommitLaneGraphic";
import { createLaneHover } from "../lib/laneHover";
import { formatAbsoluteDate, formatCompactAge, formatRelativeDate } from "../lib/formatDate";
import { useDateFormat } from "../state/useDateFormat";
import { useGraphDateColumn } from "../lib/graphPreferences";
import { menuItem as actionMenuItem } from "../lib/actions/action";
import { stashActions, stashTitle, type StashBlockers } from "../lib/actions/stashActions";
import { DropStashMessage } from "./DropStashMessage";
import { ListRow } from "./primitives/ListRow";
import { ContextMenu, type ContextMenuItem } from "./primitives/ContextMenu";
import { isMenuKey, menuAnchor } from "../lib/menuKeys";
import { ConfirmDialog } from "./primitives/ConfirmDialog";
import { LineStatsBadge } from "./LineStatsBadge";
import { expansionHasMore, MERGE_PAGE_SIZE, type MergeExpansion } from "../lib/mergeExpansion";
import { RefBadges } from "./RefBadges";
import { useActiveRow } from "./useActiveRow";
import { useVirtualRows } from "./useVirtualRows";
import { tagMenuItems } from "./tagMenuItems";
import { branchesAt, type BranchesAtCommit } from "../lib/graphSelection";
import type { SequenceKind, UserCommand } from "../ipc/RepoClient";
import { NO_SELECTION, userCommandMenuItems, type RunUserCommand } from "../lib/userCommands";
import { useUserCommandsContext } from "../state/userCommandsContext";
import { useForgeLinks } from "../state/forgeLinksContext";
import { commitUrl } from "../lib/forgeLinks";
import { DeleteTagMessage } from "./DeleteTagMessage";
import styles from "./CommitGraph.module.css";

const PAGE_SIZE = 10;
/** The next page of history loads once the rows in view come this close to the last one (#685). */
export const LOAD_AHEAD_ROWS = 50;
const NO_EXPANSIONS: Readonly<Record<string, MergeExpansion>> = {};
const NO_TAGS: readonly TagInfo[] = [];
const NO_COMMITS: GraphCommit[] = [];
const NO_STASH_ROWS: ReadonlyMap<string, StashEntry> = new Map();
const NOT_BLOCKED: StashBlockers = { apply: null, drop: null };

function CommitGraphContent({
  status,
  commits,
  selectedRow,
  operationsBlocked,
  operationsBlockedReason = null,
  onSelectRow,
  onGoToCommit,
  onBranchFromCommit,
  onRebaseFromCommit,
  onRebaseSelection,
  headInfo,
  currentBranch,
  currentBranchShown = true,
  userCommands: userCommandsProp,
  onRunUserCommand: onRunUserCommandProp,
  onCherryPick,
  onRevert,
  onCherryPickMany,
  onRevertMany,
  onApplyWithoutCommit,
  onCheckoutCommit,
  onBisectStart,
  onBisectMark,
  onBisectReset,
  onChooseParent,
  onRequestReset,
  onEditHeadMessage,
  onEditHistory,
  onRewordCommit,
  onFoldStaged,
  hasMore = false,
  loadingMore = false,
  onLoadMore,
  onFetchMoreHistory,
  onFetchFullHistory,
  onCopyDescribe,
  graphRemoteBranchSelection = null,
  onRequestSearch,
  onCompareCommits,
  onCompareWithWorkingTree,
  onSavePatch,
  onCopyPatch,
  onExportArchive,
  remotes = [],
  tags = NO_TAGS,
  onPushTag,
  onDeleteTag,
  onCreateTag,
  onEditNote,
  onHideBranchesAt,
  onShowOnlyBranchesAt,
  onDeleteTagFromRemote,
  onCompareTag,
  onMergeTag,
  onMergeCommit,
  pushUpToHere,
  revealRequest = 0,
  lineStats,
  onCommitsVisible,
  expandedMerges = NO_EXPANSIONS,
  onExpandMerge,
  onCollapseMerge,
  layout: sharedLayout,
  searchMatches = null,
  onStepMatch,
  listRef: outerListRef,
  stashRows = NO_STASH_ROWS,
  stashBlockers = NOT_BLOCKED,
  onApplyStash,
  onPopStash,
  onDropStash,
  onBranchFromStash,
}: {
  status: StatusEntry[];
  commits: GraphCommit[];
  selectedRow: SelectedRow;
  // True while repository operations are blocked (`operationBlockers`): disables the menus'
  // mutating entries.
  operationsBlocked: boolean;
  /** `operationBlockers`' reason, the title of the entries `operationsBlocked` disables. */
  operationsBlockedReason?: string | null;
  /** `kind` `"step"` for a keyboard move by row (Back/Forward merge those, #618). */
  onSelectRow: (row: SelectedRow, kind?: VisitKind) => void;
  /** Selects a parent outside the loaded history, as Go to does (#618). */
  onGoToCommit?: (commitId: string) => void;
  onBranchFromCommit: (commitId: string) => void;
  onRebaseFromCommit: (commitId: string) => void;
  // Called when the user acts on a multi-commit selection (Interactive rebase…, Squash, Fixup,
  // Drop). `onto` is the oldest selected commit's own parent — the base the planner rebases onto;
  // `preset` maps commit ids to the action to pre-mark in the planner (every selected
  // id as "Pick" for a plain Interactive rebase…, so the planner still checks they are on the branch).
  onRebaseSelection?: (onto: string, preset: ReadonlyMap<string, PresetAction>) => void;
  headInfo: HeadInfo;
  // Name of the checked-out branch; `null` on a detached HEAD (reset is then unavailable).
  currentBranch: string | null;
  /**
   * False while the saved graph selection hides `currentBranch` (an isolated other branch, #985):
   * the Uncommitted changes row then names the branch its changes are on.
   */
  currentBranchShown?: boolean;
  /** The user commands (#895), else the workspace's; those set for commits close the commit menu. */
  userCommands?: UserCommand[];
  onRunUserCommand?: RunUserCommand;
  // A non-merge commit's pick or revert (`mainline` is always `null` here).
  onCherryPick: (commitId: string, mainline: number | null) => void;
  onRevert: (commitId: string, mainline: number | null) => void;
  /** Multi-selection "Cherry-pick N commits" / "Revert N commits"; ids oldest-first. */
  onCherryPickMany?: (commitIdsOldestFirst: string[]) => void;
  onRevertMany?: (commitIdsOldestFirst: string[]) => void;
  /** "Cherry-pick … without committing" / "Revert … without committing" (#1350); ids oldest-first. */
  onApplyWithoutCommit?: (kind: SequenceKind, commitIdsOldestFirst: string[]) => void;
  onCheckoutCommit: (commitId: string) => void;
  /**
   * Bisect (#1278): "Start bisect here (bad)" without a bisect; while one runs, the marks (in
   * its terms) and "Reset bisect". Omitted: no such items.
   */
  onBisectStart?: (commitId: string) => void;
  onBisectMark?: (mark: BisectMark, commitId: string) => void;
  onBisectReset?: () => void;
  /**
   * A merge commit's Cherry-pick… / Revert…: opens the parent picker. Like the reset dialog it
   * is rendered by `RepoWorkspace`, the one instance the command palette opens too (#514);
   * `returnFocusTo` is this list (#146).
   */
  onChooseParent: (
    action: "Cherry-pick" | "Revert",
    commitId: string,
    returnFocusTo: HTMLElement | null,
    /** Applied without committing (#1350); absent for a commit. */
    withoutCommitting?: boolean,
  ) => void;
  /** "Reset <branch> to here…": opens the reset dialog (see `onChooseParent`). */
  onRequestReset: (commitId: string, returnFocusTo: HTMLElement | null) => void;
  /** HEAD's Reword…: opens the amend box with its message. */
  onEditHeadMessage: () => void;
  /**
   * The one-click edits of a commit of the current branch (#442): Squash with parent, Fixup
   * into parent, Move up/down, Drop, each a one-step rebase from `onto`. Without it, the
   * menu offers only HEAD's Reword….
   */
  onEditHistory?: (commitId: string, onto: string, request: HistoryEditRequest) => void;
  /** Reword… of a commit below HEAD: opens the Reword dialog (a one-step rebase from `onto`). */
  onRewordCommit?: (commitId: string, onto: string) => void;
  /** "Fold staged changes into this commit" (#883), offered while changes are staged. */
  onFoldStaged?: (commitId: string) => void;
  // True when older history exists beyond the loaded rows (#685): scrolling near the end, End,
  // or a key past the last row calls `onLoadMore`.
  hasMore?: boolean;
  /** The next page is on its way. */
  loadingMore?: boolean;
  onLoadMore?: () => void;
  /**
   * In a shallow repository (`headInfo.shallow`, #1319): Fetch more history and Fetch full history,
   * below the last row once every page is loaded and in a boundary row's menu.
   */
  onFetchMoreHistory?: () => void;
  onFetchFullHistory?: () => void;
  /** "Copy describe" in the Copy submenu (#1323): the commit's `git describe --tags`. */
  onCopyDescribe?: (commitId: string) => void;
  // `null`/omitted means "show every remote badge present" — mirrors BranchTree's local
  // `graphBranchSelection ?? branches.map(...)` fallback, but computed here from the commits
  // actually on screen: `null` walks no remote branch, so there is no list to derive it from.
  // Non-null: those remote branches' commits are in the graph too (#385), only their badges show.
  graphRemoteBranchSelection?: string[] | null;
  /** Ctrl/Cmd+F while the list has focus: focus the commit search field. */
  onRequestSearch?: () => void;
  // Read-only compare actions: never disabled by `operationsBlocked`.
  /** Exactly two commits selected: compare `fromId` (further down the graph) with `toId`. */
  onCompareCommits?: (fromId: string, toId: string) => void;
  /** Single-commit menu: compare that commit with the working tree. */
  onCompareWithWorkingTree?: (commitId: string) => void;
  /** "Save as patch…" for the commit, or the selected commits (#448); ids oldest-first. Read-only. */
  onSavePatch?: (commitIdsOldestFirst: string[]) => void;
  /** "Copy as patch" for the commit, or the selected commits (#1321); ids oldest-first. Read-only. */
  onCopyPatch?: (commitIdsOldestFirst: string[]) => void;
  /**
   * "Export as archive…" (#1303) of a commit (`label` `null`) or a tag badge's commit (`label` the
   * tag). Read-only.
   */
  onExportArchive?: (commitId: string, label: string | null) => void;
  /** Push targets offered by a tag badge's menu. */
  remotes?: RemoteInfo[];
  /** The repository's tags: an annotated tag's badge shows its tagger, date and message (#1297). */
  tags?: readonly TagInfo[];
  /**
   * Tag badge menu actions (push, branch, checkout, delete locally or on a remote). Without
   * `onPushTag`, tag badges have no menu and a right-click on them opens the commit menu. Badges
   * stay non-focusable; `TagPanel` is the keyboard path for push and delete, and the commit menu
   * has "Branch from here" and "Switch to (detached)".
   */
  onPushTag?: (remoteName: string, tag: string) => void;
  onDeleteTag?: (tag: string) => Promise<void>;
  /** "Hide branches at this commit" (#1260): the local and remote branches whose tip it is. */
  onHideBranchesAt?: (at: BranchesAtCommit) => void;
  /** "Show only branches at this commit" (#1260). */
  onShowOnlyBranchesAt?: (at: BranchesAtCommit) => void;
  /** Opens the create-tag dialog for that commit (the single-commit menu's "Create tag…"). */
  onCreateTag?: (commitId: string) => void;
  /** Opens the note dialog for that commit (#1352): "Add or edit note…". */
  onEditNote?: (commitId: string) => void;
  /** Opens the "Delete from remote" dialog for that tag (the tag badge menu). */
  onDeleteTagFromRemote?: (tag: string) => void;
  /** A tag badge's "Compare with current branch" (#119): `refs/tags/<tag>` and the tag. Read-only. */
  onCompareTag?: (refName: string, label: string) => void;
  /** Opens the merge dialog for a tag, `refs/tags/<name>` (#1393). */
  onMergeTag?: (refName: string) => void;
  /** Opens the merge dialog for a commit, by its full id: "Merge into <current>…" (#1393). */
  onMergeCommit?: (commitId: string) => void;
  /**
   * "Push up to here" (#1398) on one of the current branch's commits its upstream doesn't have:
   * pushes it where Push sends the branch (`pushTarget`, `<remote>/<branch>`, on `pushRemote`).
   */
  pushUpToHere?: { upstream: UpstreamInfo; pushRemote: string; pushTarget: string; onPush: (commitId: string) => void };
  /** Bumped by "Go to" (#441): scrolls the selected row into view even when it was already
   *  selected. */
  revealRequest?: number;
  /**
   * Lines-changed badges (#620): the counted commits (`useCommitLineStats`); a row shows its
   * badge once its numbers are in, and none for a commit over the cap (`null`). Omitted: no
   * badges.
   */
  lineStats?: ReadonlyMap<string, CommitStats | null>;
  /** The commits whose rows are on screen, in graph order, whenever that changes. */
  onCommitsVisible?: (commitIds: string[]) => void;
  /**
   * Collapsed merges (#617): the expanded ones, whose commits `commits` already lists below them.
   * A row with `mergedCount` gets a "+N" control (and ArrowRight/ArrowLeft on the selected row)
   * when `onExpandMerge` is given; `atLeast` is how many of its commits to load.
   */
  expandedMerges?: Readonly<Record<string, MergeExpansion>>;
  onExpandMerge?: (mergeId: string, atLeast?: number) => void;
  onCollapseMerge?: (mergeId: string) => void;
  /**
   * The lanes of `commits` with `expandedMerges`, when the caller computed them already for the
   * sidebar's swatches (#673); omitted, the graph computes them itself.
   */
  layout?: CommitGraphLayout;
  /**
   * An open search's matches (#687): the other rows are dimmed, lines included, so the matches
   * stand out where they sit in the graph. `null`: no search.
   */
  searchMatches?: ReadonlySet<string> | null;
  /** F3 / Shift+F3 in the list: the next / previous match. */
  onStepMatch?: (direction: -1 | 1) => void;
  /** Also set to the list, so the search field's ↓ can move into it (#687). */
  listRef?: RefObject<HTMLUListElement | null>;
  /**
   * The rows of `commits` that are stashes (#1254), each right above the commit it was made from
   * (`withStashRows`): drawn beside that commit's line, selected like a commit (which shows the
   * stash's changes) but never part of a multi-selection, with the stash's actions in their menu.
   */
  stashRows?: ReadonlyMap<string, StashEntry>;
  /** Why a stash's Apply/Pop and Drop can't run now (`stashBlockers`), the menu's reasons. */
  stashBlockers?: StashBlockers;
  /** `restoreIndex`: false for "Apply/Pop as unstaged". */
  onApplyStash?: (index: number, restoreIndex: boolean) => void;
  onPopStash?: (index: number, restoreIndex: boolean) => void;
  onDropStash?: (index: number) => void | Promise<unknown>;
  /** Branch from stash… (#1300): opens its name dialog; omit to leave it out. */
  onBranchFromStash?: (stash: StashEntry) => void;
}) {
  const tagInfo = useMemo(() => new Map(tags.map((tag) => [tag.name, tag])), [tags]);
  const dateFormat = useDateFormat();
  const dateColumn = useGraphDateColumn();
  const shownDate = (commit: GraphCommit) =>
    dateColumn === "Author" ? (commit.authorTimestamp ?? commit.timestamp) : commit.timestamp;
  // The commit rows alone, without the stash rows (#1254): what selections, history edits and
  // rebase plans work on.
  const plainCommits = useMemo(
    () => (stashRows.size === 0 ? commits : commits.filter((commit) => !stashRows.has(commit.id))),
    [commits, stashRows],
  );
  const stashIds = useMemo(() => new Set(stashRows.keys()), [stashRows]);
  // The stash whose Drop… asks for confirmation.
  const [stashToDrop, setStashToDrop] = useState<StashEntry | null>(null);
  if (stashToDrop !== null && !stashRows.has(stashToDrop.commitId)) setStashToDrop(null);
  const [contextMenu, setContextMenu] = useState<{
    commitId: string;
    x: number;
    y: number;
  } | null>(null);
  const [tagMenu, setTagMenu] = useState<{ tag: string; commitId: string; x: number; y: number } | null>(null);
  const [tagToDelete, setTagToDelete] = useState<string | null>(null);
  const copyToClipboard = useCopyToClipboard();
  // The parent or child picker of the parent/child keys (#618).
  const [navigationPicker, setNavigationPicker] = useState<{ items: ContextMenuItem[]; x: number; y: number } | null>(
    null,
  );
  // The commit of an expanded merge each listed commit belongs to (#617), and the lanes.
  const ownLayout = useCommitGraphLayout(sharedLayout === undefined ? commits : NO_COMMITS, expandedMerges, stashIds);
  const { mergeOwners, layouts: commitLayouts, laneCount, indexById } = sharedLayout ?? ownLayout;
  // The hovered row's lane segment (#837): kept out of the graph's state, so a hover renders only
  // the lane graphics it dims or undims, not the graph.
  const [hover] = useState(createLaneHover);
  // `focusId` is the last focus the graph itself reported through `onSelectRow`. A focus that
  // differs from it came from outside (search, sidebar, refresh) and drops the multi-selection.
  const [{ selection, focusId }, setGraphSelection] = useState<{
    selection: CommitSelection;
    focusId: string | null;
  }>({ selection: EMPTY_SELECTION, focusId: null });

  // Row 0 is "Uncommitted changes"; commit rows are offset by one. Looked up in the layout's
  // index, not searched (#837): a render does work for the rows in view, not every loaded one.
  const rowCount = commits.length + 1;
  const rowAt = (index: number): SelectedRow => (index === 0 ? "uncommitted" : { commitId: commits[index - 1].id });
  const selectedIndex = selectedRow === "uncommitted" ? 0 : (indexById.get(selectedRow.commitId) ?? -2) + 1;

  // The multi-selection only counts while the focused commit is the one the graph last set and
  // belongs to it, and only for commits still loaded. Anything else (a click outside the graph,
  // search, the Uncommitted row, a refresh) collapses or prunes it without an effect keeping two
  // sources of truth in sync.
  const primaryId = typeof selectedRow === "object" ? selectedRow.commitId : null;
  const effectiveSelection: CommitSelection = (() => {
    if (primaryId === null) return EMPTY_SELECTION;
    if (primaryId !== focusId || stashRows.has(primaryId)) return selectOnly(primaryId);
    const ids = new Set([...selection.ids].filter((id) => indexById.has(id)));
    if (!ids.has(primaryId)) return selectOnly(primaryId);
    if (ids.size === selection.ids.size) return selection;
    const anchorId = selection.anchorId !== null && ids.has(selection.anchorId) ? selection.anchorId : primaryId;
    return { ids, anchorId };
  })();

  const setSelection = (next: CommitSelection, row: SelectedRow, kind?: VisitKind) => {
    setGraphSelection({ selection: next, focusId: typeof row === "object" ? row.commitId : null });
    if (kind === undefined) onSelectRow(row);
    else onSelectRow(row, kind);
  };

  const listRef = useRef<HTMLUListElement>(null);
  // The same element as state, for the menus' `returnFocusTo` (a ref can't be read in render):
  // focus goes from a chosen item straight to the list, never back through whatever was focused
  // before the menu opened (#146).
  const [listElement, setListElement] = useState<HTMLUListElement | null>(null);
  const attachList = useCallback(
    (element: HTMLUListElement | null) => {
      listRef.current = element;
      if (outerListRef !== undefined) outerListRef.current = element;
      setListElement(element);
    },
    [outerListRef],
  );

  const busyTitle = operationsBlocked ? (operationsBlockedReason ?? undefined) : undefined;

  // Only the rows in view render (#685); row 0 is "Uncommitted changes".
  const virtual = useVirtualRows(listElement, rowCount);
  const { rowId, activeDescendant, announcement } = useActiveRow({
    index: selectedIndex,
    start: virtual.start,
    end: virtual.end,
    label: (index) => {
      const commit = commits[index - 1];
      const stash = commit === undefined ? undefined : stashRows.get(commit.id);
      const row =
        commit === undefined
          ? "Uncommitted changes"
          : stash !== undefined
            ? `Stash: ${stashTitle(stash)}`
            : `${commit.shortId} ${commit.summary}`;
      return `${row}, ${index + 1} of ${rowCount}`;
    },
  });
  const rowElement = (list: HTMLElement, index: number) =>
    list.querySelector<HTMLElement>(`:scope > li[data-row-index="${index}"]`) ?? undefined;

  const userCommandsApi = useUserCommandsContext();
  const forgeLinks = useForgeLinks();
  const userCommands = userCommandsProp ?? userCommandsApi?.commands ?? [];
  const onRunUserCommand = onRunUserCommandProp ?? userCommandsApi?.run;

  function singleCommitItems(commitId: string): ContextMenuItem[] {
    const commit = commits.find((candidate) => candidate.id === commitId);
    const isHead = headInfo.headId === commitId;
    // Grouped (#645): new refs, rebasing, applying the commit elsewhere, moving HEAD, history
    // edits, read-only exports, then the Copy submenu (#992).
    const items: ContextMenuItem[] = [
      { label: "Branch from here", onSelect: () => onBranchFromCommit(commitId), group: "refs" },
    ];
    if (commit !== undefined) {
      // Availability, reasons and labels shared with the command palette (#495).
      const actions = commitActions(
        { blockers: { blocked: operationsBlocked, reason: operationsBlockedReason }, headId: headInfo.headId, currentBranch },
        commit,
      );
      const menuItem = (
        action: { label: string; enabled: boolean; reason: string | undefined },
        run: () => void,
        group: string,
      ): ContextMenuItem => ({
        label: action.label,
        onSelect: run,
        disabled: !action.enabled,
        title: action.reason,
        group,
      });
      if (onCreateTag !== undefined) items.push(menuItem(actions.createTag, () => onCreateTag(commitId), "refs"));
      // Only opens the dialog, whose Save button carries the busy rule, as Create tag… does.
      if (onEditNote !== undefined) {
        items.push({ label: "Add or edit note…", onSelect: () => onEditNote(commitId), group: "refs" });
      }
      items.push(...branchFilterItems(commit));
      // Both open the planner (#991): onto this commit, or from it (onto its parent, the commit
      // itself the first Pick).
      const interactive = actions.interactiveRebase;
      items.push(
        menuItem(actions.rebaseOnto, () => onRebaseFromCommit(commitId), "rebase"),
        menuItem(
          interactive,
          () => {
            if (interactive.onto !== null) onRebaseSelection?.(interactive.onto, new Map([[commitId, "Pick"]]));
          },
          "rebase",
        ),
        // A merge commit needs a parent to apply against: the ellipsis opens the parent picker.
        menuItem(
          actions.cherryPick,
          () =>
            actions.cherryPick.needsParent
              ? onChooseParent("Cherry-pick", commitId, listElement)
              : onCherryPick(commitId, null),
          "apply",
        ),
        menuItem(
          actions.revert,
          () => (actions.revert.needsParent ? onChooseParent("Revert", commitId, listElement) : onRevert(commitId, null)),
          "apply",
        ),
      );
      // Their change staged instead of committed (#1350).
      if (onApplyWithoutCommit !== undefined) {
        const withoutCommit = (action: "Cherry-pick" | "Revert", pick: PickAction, kind: SequenceKind) =>
          menuItem(
            pick,
            () =>
              pick.needsParent ? onChooseParent(action, commitId, listElement, true) : onApplyWithoutCommit(kind, [commitId]),
            "apply",
          );
        items.push(
          withoutCommit("Cherry-pick", actions.cherryPickWithoutCommit, "CherryPick"),
          withoutCommit("Revert", actions.revertWithoutCommit, "Revert"),
        );
      }
      // #1393, #1398: merging the commit into the current branch, pushing up to it.
      if (onMergeCommit !== undefined || pushUpToHere !== undefined) {
        const relations = commitRelations(commits, headInfo.headId, pushUpToHere?.upstream ?? null);
        const branchActions = commitMergePushActions(
          {
            blockers: { blocked: operationsBlocked, reason: operationsBlockedReason },
            currentBranch,
            onCurrentBranch: relations.onHead.has(commitId),
            pushTarget: relations.unpushed?.has(commitId) === true ? (pushUpToHere?.pushTarget ?? null) : null,
          },
          commit,
        );
        if (onMergeCommit !== undefined) items.push(menuItem(branchActions.mergeInto, () => onMergeCommit(commitId), "apply"));
        const push = branchActions.pushUpToHere;
        if (push !== null && pushUpToHere !== undefined) {
          items.push(menuItem(push, () => pushUpToHere.onPush(commitId), "apply"));
        }
      }
      items.push(
        menuItem(actions.checkout, () => onCheckoutCommit(commitId), "head"),
        // Reset can discard work (Hard), so it is marked like Drop (#988).
        { ...menuItem(actions.reset, () => onRequestReset(commitId, listElement), "head"), destructive: true },
      );
    }
    items.push(...bisectItems(commitId));
    items.push(...editItems(commitId, isHead));
    if (onCompareWithWorkingTree !== undefined) {
      items.push({
        label: "Diff against working tree",
        onSelect: () => onCompareWithWorkingTree(commitId),
        group: "export",
      });
    }
    if (onSavePatch !== undefined) {
      items.push({ label: "Save as patch…", onSelect: () => onSavePatch([commitId]), group: "export" });
    }
    if (onCopyPatch !== undefined) {
      items.push({ label: "Copy as patch", onSelect: () => onCopyPatch([commitId]), group: "export" });
    }
    if (onExportArchive !== undefined) {
      items.push({ label: "Export as archive…", onSelect: () => onExportArchive(commitId, null), group: "export" });
    }
    if (commit?.shallow === true) items.push(...historyItems());
    items.push(...forgeItems(commitId));
    items.push({ label: "Copy", onSelect: () => {}, submenu: copyItems(commitId, commit), group: "copy" });
    if (onRunUserCommand !== undefined) {
      items.push(...userCommandMenuItems(userCommands, "Commit", { ...NO_SELECTION, commitId }, onRunUserCommand));
    }
    return items;
  }

  // Bisect (#1278): start here as the bad commit, or, while one runs, mark this commit or end
  // the bisect. Starting and marking check commits out, so they wait like the other HEAD moves;
  // a bisect only a terminal continues offers Reset only.
  function bisectItems(commitId: string): ContextMenuItem[] {
    const bisect = headInfo.bisect ?? null;
    const moving = { disabled: operationsBlocked, title: busyTitle, group: "bisect" };
    if (bisect === null) {
      return onBisectStart === undefined
        ? []
        : [{ label: "Start bisect here (bad)", onSelect: () => onBisectStart(commitId), ...moving }];
    }
    const items: ContextMenuItem[] = [];
    if (!bisect.terminalOnly && onBisectMark !== undefined) {
      items.push(
        { label: `Mark ${bisect.termGood}`, onSelect: () => onBisectMark("Good", commitId), ...moving },
        { label: `Mark ${bisect.termBad}`, onSelect: () => onBisectMark("Bad", commitId), ...moving },
        { label: "Skip", onSelect: () => onBisectMark("Skip", commitId), ...moving },
      );
    }
    if (onBisectReset !== undefined) {
      items.push({ label: "Reset bisect", onSelect: onBisectReset, group: "bisect" });
    }
    return items;
  }

  // The graph filter by the branches at a commit (#1260), next to "Branch from here": a view
  // setting, never disabled. A branch badge's right-click opens this menu too.
  function branchFilterItems(commit: GraphCommit): ContextMenuItem[] {
    const at = branchesAt(commit);
    if (at.local.length === 0 && at.remote.length === 0) return [];
    const items: ContextMenuItem[] = [];
    if (onHideBranchesAt !== undefined) {
      items.push({ label: "Hide branches at this commit", onSelect: () => onHideBranchesAt(at), group: "refs" });
    }
    if (onShowOnlyBranchesAt !== undefined) {
      items.push({ label: "Show only branches at this commit", onSelect: () => onShowOnlyBranchesAt(at), group: "refs" });
    }
    return items;
  }

  // The commit's page on its forge (#1347), before the Copy submenu, which copies its link.
  function forgeItems(commitId: string): ContextMenuItem[] {
    if (forgeLinks === null) return [];
    const url = commitUrl(forgeLinks.web, commitId);
    return [{ label: `Open on ${forgeLinks.name}`, onSelect: () => forgeLinks.open(url), group: "forge" }];
  }

  // "Copy …" (#614): the Copy submenu, last in the menu (#992), never disabled (copying is not a Git
  // operation). The date is the instant the commit details show, in ISO 8601.
  function copyItems(commitId: string, commit: GraphCommit | undefined): ContextMenuItem[] {
    const copy = (label: string, text: string, what: string): ContextMenuItem => ({
      label,
      onSelect: () => copyToClipboard(text, what),
      group: "copy",
    });
    const items: ContextMenuItem[] = [copy("Copy SHA", commitId, "SHA")];
    if (forgeLinks !== null) {
      const url = commitUrl(forgeLinks.web, commitId);
      items.push({ label: "Copy link to commit", onSelect: () => forgeLinks.copy(url, "link to commit"), group: "copy" });
    }
    if (commit === undefined) return items;
    const author = `${commit.authorName} <${commit.authorEmail}>`;
    const date = new Date(commit.timestamp * 1000).toISOString();
    items.push(copy("Copy short SHA", commit.shortId, "short SHA"));
    if (onCopyDescribe !== undefined) {
      items.push({ label: "Copy describe", onSelect: () => onCopyDescribe(commitId), group: "copy" });
    }
    items.push(
      copy("Copy subject", commit.summary, "subject"),
      copy("Copy author", author, "author"),
      copy("Copy date", date, "date"),
    );
    return items;
  }

  // A shallow boundary row's menu (#1319): the history below it, as the footer offers it.
  function historyItems(): ContextMenuItem[] {
    const items: ContextMenuItem[] = [];
    const busy = { disabled: operationsBlocked, title: busyTitle, group: "history" };
    if (onFetchMoreHistory !== undefined) items.push({ label: "Fetch more history", onSelect: onFetchMoreHistory, ...busy });
    if (onFetchFullHistory !== undefined) items.push({ label: "Fetch full history", onSelect: onFetchFullHistory, ...busy });
    return items;
  }

  // One-click history edits (#442). HEAD's Reword… amends, so it needs neither a clean tree nor
  // a parent, as "Edit commit message…" before it.
  function editItems(commitId: string, isHead: boolean): ContextMenuItem[] {
    const headReword: ContextMenuItem = {
      label: "Reword…",
      onSelect: onEditHeadMessage,
      disabled: operationsBlocked,
      title: busyTitle,
      group: "edit",
    };
    if (onEditHistory === undefined) return isHead ? [headReword] : [];
    const checks = historyEditChecks({ commits: plainCommits, headInfo, currentBranch, status }, commitId);
    const item = (label: string, check: HistoryEditCheck, run: (onto: string) => void): ContextMenuItem => ({
      label,
      onSelect: () => {
        if (check.ok) run(check.onto);
      },
      disabled: operationsBlocked || !check.ok,
      title: check.ok ? busyTitle : check.reason,
      group: "edit",
    });
    const edit = (request: HistoryEditRequest) => (onto: string) => onEditHistory(commitId, onto, request);
    return [
      isHead ? headReword : item("Reword…", checks.Reword, (onto) => onRewordCommit?.(commitId, onto)),
      // Stops at the commit with its changes staged (#882).
      item("Edit commit…", checks.Edit, edit({ kind: "Edit" })),
      // The same stop, to commit the changes as several parts (#884).
      item("Split commit…", checks.Split, edit({ kind: "Split" })),
      item("Squash with parent", checks.Squash, edit({ kind: "Squash" })),
      item("Fixup into parent", checks.Fixup, edit({ kind: "Fixup" })),
      item("Move up", checks.MoveUp, edit({ kind: "MoveUp" })),
      item("Move down", checks.MoveDown, edit({ kind: "MoveDown" })),
      ...foldItem(commitId),
      { ...item("Drop", checks.Drop, edit({ kind: "Drop" })), destructive: true, group: "drop" },
    ];
  }

  // Fold staged changes (#883): only while something is staged.
  function foldItem(commitId: string): ContextMenuItem[] {
    if (onFoldStaged === undefined || !status.some((entry) => entry.staged)) return [];
    const check = foldStagedCheck({ commits: plainCommits, headInfo, currentBranch, status }, commitId);
    return [
      {
        label: "Fold staged changes into this commit",
        onSelect: () => {
          if (check.ok) onFoldStaged(commitId);
        },
        disabled: operationsBlocked || !check.ok,
        title: check.ok ? busyTitle : check.reason,
        group: "edit",
      },
    ];
  }

  // A stash row's menu (#1254): its changes, then the Stashes panel's actions.
  function stashItems(stash: StashEntry): ContextMenuItem[] {
    const actions = stashActions(stashBlockers, stash);
    const item = (action: Parameters<typeof actionMenuItem>[0], run: () => void, group: string): ContextMenuItem => ({
      ...actionMenuItem(action, run),
      group,
    });
    return [
      {
        label: "Show changes",
        onSelect: () => setSelection(selectOnly(stash.commitId), { commitId: stash.commitId }),
        group: "show",
      },
      item(actions.apply, () => onApplyStash?.(stash.index, true), "apply"),
      ...(actions.applyUnstaged === null
        ? []
        : [item(actions.applyUnstaged, () => onApplyStash?.(stash.index, false), "apply")]),
      item(actions.pop, () => onPopStash?.(stash.index, true), "apply"),
      ...(actions.popUnstaged === null ? [] : [item(actions.popUnstaged, () => onPopStash?.(stash.index, false), "apply")]),
      ...(onBranchFromStash === undefined ? [] : [item(actions.branch, () => onBranchFromStash(stash), "apply")]),
      { ...item(actions.drop, () => setStashToDrop(stash), "drop"), destructive: true },
    ];
  }

  function tagItems(tag: string, commitId: string): ContextMenuItem[] {
    return tagMenuItems({
      tag,
      commitId,
      remotes,
      disabled: operationsBlocked,
      disabledReason: operationsBlockedReason,
      onPushTag,
      onBranchFromCommit,
      onCheckoutCommit,
      onCompareTag,
      onMergeTag,
      currentBranch,
      onExportArchive: onExportArchive === undefined ? undefined : (id, tag) => onExportArchive(id, tag),
      onDeleteFromRemote: onDeleteTagFromRemote,
      onCopy: copyToClipboard,
      onDelete: setTagToDelete,
    });
  }

  // The rows on screen, for the lazily counted badges (#620). One observer per list (#837): rows
  // are observed as they render and dropped as they unmount, instead of observing every rendered
  // row anew on each scroll step. Without IntersectionObserver every loaded row counts as visible.
  const { end: endRendered } = virtual;
  const visibility = useRef<{
    observer: IntersectionObserver;
    rows: Map<Element, string>;
    visible: Set<string>;
  } | null>(null);
  const latestForVisibility = useRef({ commits, indexById, onCommitsVisible });
  useEffect(() => {
    latestForVisibility.current = { commits, indexById, onCommitsVisible };
  });
  const reportsVisibility = onCommitsVisible !== undefined;
  const observesVisibility = typeof IntersectionObserver !== "undefined";
  useEffect(() => {
    if (!reportsVisibility || observesVisibility) return;
    onCommitsVisible?.(plainCommits.map((commit) => commit.id));
  }, [plainCommits, onCommitsVisible, reportsVisibility, observesVisibility]);
  useEffect(() => {
    if (!reportsVisibility || !observesVisibility || listElement === null) return;
    const visible = new Set<string>();
    const observer = new IntersectionObserver((records) => {
      for (const record of records) {
        const id = (record.target as HTMLElement).dataset.commitId;
        if (id === undefined) continue;
        if (record.isIntersecting) visible.add(id);
        else visible.delete(id);
      }
      // In graph order, and only commits still loaded.
      const { indexById: rowsOf, onCommitsVisible: report } = latestForVisibility.current;
      const ids = [...visible]
        .map((id) => [id, rowsOf.get(id)] as const)
        .filter((entry): entry is readonly [string, number] => entry[1] !== undefined)
        .sort((a, b) => a[1] - b[1])
        .map(([id]) => id);
      report?.(ids);
    });
    visibility.current = { observer, rows: new Map(), visible };
    return () => {
      observer.disconnect();
      visibility.current = null;
    };
  }, [listElement, reportsVisibility, observesVisibility]);
  // After every render: observe the rows that just mounted, forget the ones that unmounted. The
  // work is the rows in view, not the loaded history.
  useEffect(() => {
    const watch = visibility.current;
    if (watch === null || listElement === null) return;
    for (const [row, id] of watch.rows) {
      if (row.isConnected) continue;
      watch.observer.unobserve(row);
      watch.rows.delete(row);
      watch.visible.delete(id);
    }
    for (const row of listElement.querySelectorAll<HTMLElement>("[data-commit-id]")) {
      if (watch.rows.has(row)) continue;
      watch.rows.set(row, row.dataset.commitId ?? "");
      watch.observer.observe(row);
    }
  });

  // Keep the keyboard-driven selection visible in a long history, and a "Go to" target too.
  const { scrollToIndex, windowed } = virtual;
  useEffect(() => {
    if (selectedIndex >= 0) scrollToIndex(selectedIndex);
  }, [selectedIndex, revealRequest, scrollToIndex]);

  // Infinite scroll (#685): the next page loads before the last loaded row comes into view.
  useEffect(() => {
    if (windowed && hasMore && !loadingMore && endRendered >= rowCount - LOAD_AHEAD_ROWS) onLoadMore?.();
  }, [windowed, hasMore, loadingMore, endRendered, rowCount, onLoadMore]);

  const moveSelection = (nextIndex: number, extendRange: boolean) => {
    // Arrowing/paging past the last loaded row pulls in the next page instead of dead-ending.
    if (nextIndex > rowCount - 1 && hasMore) onLoadMore?.();
    const next = Math.max(0, Math.min(nextIndex, rowCount - 1));
    if (next < 1) {
      setSelection(EMPTY_SELECTION, rowAt(next), "step");
    } else if (extendRange && !stashRows.has(commits[next - 1].id)) {
      // Row 0 is "Uncommitted changes"; commit rows are offset by one. A stash row is never part
      // of a range, and a range from a stash starts at the commit.
      setSelection(extendSelection(effectiveSelection, plainCommits, commits[next - 1].id), rowAt(next), "step");
    } else {
      setSelection(selectOnly(commits[next - 1].id), rowAt(next), "step");
    }
  };

  // Parent and child keys (#618). A loaded commit is selected here; a parent outside the loaded
  // history is found as Go to does.
  const goToCommit = (commitId: string) => {
    if (commits.some((commit) => commit.id === commitId)) setSelection(selectOnly(commitId), { commitId });
    else onGoToCommit?.(commitId);
  };
  const describeCommit = (commitId: string) => {
    const commit = commits.find((candidate) => candidate.id === commitId);
    return commit === undefined ? commitId.slice(0, 7) : `${commit.shortId} ${commit.summary}`;
  };
  const openPicker = (list: HTMLUListElement, items: ContextMenuItem[]) => {
    const rect = rowElement(list, selectedIndex)?.getBoundingClientRect();
    setNavigationPicker({ items, x: rect?.left ?? 0, y: rect?.bottom ?? 0 });
  };
  // `[`: the first parent; Shift+`[` on a merge commit: a picker of its parents.
  const goToParent = (list: HTMLUListElement, choose: boolean) => {
    if (selectedIndex < 1) return;
    const { parentIds } = commits[selectedIndex - 1];
    if (parentIds.length === 0) return;
    if (!choose || parentIds.length === 1) {
      goToCommit(parentIds[0]);
      return;
    }
    openPicker(
      list,
      parentIds.map((parentId, index) => ({
        label: `Parent ${index + 1}: ${describeCommit(parentId)}`,
        onSelect: () => goToCommit(parentId),
      })),
    );
  };
  // `]`: the loaded child; of several, the one on the same lane, else a picker.
  const goToChild = (list: HTMLUListElement) => {
    if (selectedIndex < 1) return;
    const commitId = commits[selectedIndex - 1].id;
    const lane = commitLayouts[selectedIndex - 1].lane;
    // A stash row is no child to go to: the stash is not part of the history (#1254).
    const children = commits.flatMap((commit, index) =>
      commit.parentIds.includes(commitId) && !stashRows.has(commit.id) ? [index] : [],
    );
    if (children.length === 0) return;
    const sameLane = children.filter((index) => commitLayouts[index].lane === lane);
    const only = children.length === 1 ? children[0] : sameLane.length === 1 ? sameLane[0] : null;
    if (only !== null) {
      goToCommit(commits[only].id);
      return;
    }
    openPicker(
      list,
      children.map((index) => ({
        label: describeCommit(commits[index].id),
        onSelect: () => goToCommit(commits[index].id),
      })),
    );
  };

  // Collapsed merges (#617). Collapsing a merge whose commits hold the selection selects the merge,
  // so the selection never sits on a row that is gone.
  const canExpand = (commit: GraphCommit) =>
    onExpandMerge !== undefined && commit.mergedCount !== undefined && commit.mergedCount > 0;
  const expandMerge = (mergeId: string) => onExpandMerge?.(mergeId);
  const collapseMerge = (mergeId: string) => {
    const inside = primaryId !== null && primaryId !== mergeId && mergeOwners.get(primaryId) === mergeId;
    if (inside) setSelection(selectOnly(mergeId), { commitId: mergeId });
    onCollapseMerge?.(mergeId);
  };
  // ArrowRight expands the selected merge; ArrowLeft collapses it, or from one of its commits
  // goes to the merge. `true` when the key did something.
  const expandOrCollapseSelected = (expand: boolean): boolean => {
    if (selectedIndex < 1) return false;
    const commit = commits[selectedIndex - 1];
    const expanded = commit.id in expandedMerges;
    if (expand) {
      if (!canExpand(commit) || expanded) return false;
      expandMerge(commit.id);
      return true;
    }
    if (expanded) {
      collapseMerge(commit.id);
      return true;
    }
    const owner = mergeOwners.get(commit.id);
    if (owner === undefined) return false;
    setSelection(selectOnly(owner), { commitId: owner }, "step");
    return true;
  };

  const openMenuForSelected = (list: HTMLUListElement) => {
    if (selectedIndex < 1) return;
    const rect = rowElement(list, selectedIndex)?.getBoundingClientRect();
    setContextMenu({
      commitId: commits[selectedIndex - 1].id,
      x: rect?.left ?? 0,
      y: rect?.bottom ?? 0,
    });
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLUListElement>) => {
    // Keys from the open context menu (or any nested control) are not list navigation.
    if (event.target !== event.currentTarget) return;
    if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === "f" && onRequestSearch) {
      event.preventDefault();
      onRequestSearch();
      return;
    }
    if (event.key === "F3" && searchMatches !== null && onStepMatch !== undefined) {
      event.preventDefault();
      onStepMatch(event.shiftKey ? -1 : 1);
      return;
    }
    // Cmd+[ / Cmd+] are Back/Forward on macOS (`useWorkspaceShortcuts`); AltGr (Ctrl+Alt) types
    // the brackets on some layouts.
    const bracketKey = !event.metaKey && !(event.ctrlKey && !event.altKey);
    if (bracketKey && (event.key === "[" || event.key === "{")) {
      event.preventDefault();
      goToParent(event.currentTarget, event.key === "{" || event.shiftKey);
      return;
    }
    if (bracketKey && event.key === "]") {
      event.preventDefault();
      goToChild(event.currentTarget);
      return;
    }
    if (
      (event.key === "ArrowRight" || event.key === "ArrowLeft") &&
      !event.shiftKey &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey
    ) {
      if (expandOrCollapseSelected(event.key === "ArrowRight")) event.preventDefault();
      return;
    }
    const extend = event.shiftKey;
    if (event.key === "ArrowDown" || event.key === "j") {
      event.preventDefault();
      moveSelection(selectedIndex + 1, extend);
    } else if (event.key === "ArrowUp" || event.key === "k") {
      event.preventDefault();
      moveSelection(selectedIndex - 1, extend);
    } else if (event.key === "Home") {
      event.preventDefault();
      moveSelection(0, false);
    } else if (event.key === "End") {
      event.preventDefault();
      moveSelection(rowCount - 1, false);
    } else if (event.key === "PageDown") {
      event.preventDefault();
      moveSelection(selectedIndex + PAGE_SIZE, false);
    } else if (event.key === "PageUp") {
      event.preventDefault();
      moveSelection(selectedIndex - PAGE_SIZE, false);
    } else if (event.key === "Escape") {
      if (effectiveSelection.ids.size > 1 && primaryId !== null) {
        event.preventDefault();
        setSelection(selectOnly(primaryId), { commitId: primaryId });
      }
    } else if (event.key === "Enter" || isMenuKey(event)) {
      event.preventDefault();
      openMenuForSelected(event.currentTarget);
    }
  };

  const handleContextMenu = (event: MouseEvent, commitId: string) => {
    event.preventDefault();
    setContextMenu({ commitId, ...menuAnchor(event, event.currentTarget as Element) });
  };

  const handleCommitClick = (event: MouseEvent | undefined, commitId: string) => {
    // A stash row selects itself alone, and a stash is never the start of a multi-selection.
    if (stashRows.has(commitId) || (primaryId !== null && stashRows.has(primaryId))) {
      setSelection(selectOnly(commitId), { commitId });
      return;
    }
    if (event?.ctrlKey || event?.metaKey) {
      const next = toggleCommit(effectiveSelection, commitId);
      if (next.ids.size === 0) return; // the only selected commit can't be toggled off
      // Keep focus where it is unless the focused commit itself was toggled off.
      const focus = next.ids.has(commitId)
        ? commitId
        : primaryId !== null && next.ids.has(primaryId)
          ? primaryId
          : (next.anchorId ?? commitId);
      setSelection(next, { commitId: focus });
      return;
    }
    setSelection(
      event?.shiftKey ? extendSelection(effectiveSelection, plainCommits, commitId) : selectOnly(commitId),
      { commitId },
    );
  };

  const multiSelected = effectiveSelection.ids.size >= 2;

  // A row dragged onto a branch in the sidebar cherry-picks it (#744); a row of the
  // multi-selection drags the whole selection, oldest first. The menus stay the other way.
  const commitDrag = useCommitDrag();
  const draggedIds = new Set(commitDrag?.drag?.payload.commits.map((commit) => commit.id) ?? []);
  const startCommitDrag = (event: PointerEvent<HTMLLIElement>, commit: GraphCommit) => {
    if (commitDrag === null) return;
    // The row's own controls ("+N", tag badges) keep their press.
    if ((event.target as Element).closest("button, input, textarea, select") !== null) return;
    const dragged =
      multiSelected && effectiveSelection.ids.has(commit.id)
        ? commits.filter((candidate) => effectiveSelection.ids.has(candidate.id)).reverse()
        : [commit];
    commitDrag.startDrag(event, { commits: dragged, headId: headInfo.headId });
  };
  // Every one of them rewrites the current branch: none on a detached HEAD (#1119).
  const rebasePlan: RebaseSelectionResult | null = !multiSelected
    ? null
    : currentBranch === null
      ? { ok: false, reason: NO_BRANCH }
      : planRebaseSelection(plainCommits, effectiveSelection.ids);

  // The same actions back the context menu and the toolbar under the list.
  const rebaseItems: ContextMenuItem[] = (() => {
    if (rebasePlan === null) return [];
    const count = effectiveSelection.ids.size;
    if (!rebasePlan.ok) {
      const blocked = (label: string): ContextMenuItem => ({
        label,
        onSelect: () => {},
        disabled: true,
        title: rebasePlan.reason,
        group: "rebase",
      });
      return [
        blocked("Interactive rebase…"),
        blocked(`Squash ${count} commits…`),
        blocked(`Fixup ${count} commits…`),
        { ...blocked(`Drop ${count} commits…`), group: "drop" },
      ];
    }
    const { selection: plan } = rebasePlan;
    const needsRun = "Squash and Fixup need commits that are next to each other.";
    const act = (action: Exclude<PresetAction, "Pick">) => () =>
      onRebaseSelection?.(plan.onto, presetForAction(plan, action));
    return [
      {
        label: "Interactive rebase…",
        onSelect: () => onRebaseSelection?.(plan.onto, presetPickAll(plan)),
        disabled: operationsBlocked,
        group: "rebase",
      },
      {
        label: `Squash ${count} commits…`,
        onSelect: act("Squash"),
        disabled: operationsBlocked || !plan.contiguous,
        title: plan.contiguous ? undefined : needsRun,
        group: "rebase",
      },
      {
        label: `Fixup ${count} commits…`,
        onSelect: act("Fixup"),
        disabled: operationsBlocked || !plan.contiguous,
        title: plan.contiguous ? undefined : needsRun,
        group: "rebase",
      },
      {
        label: `Drop ${count} commits…`,
        onSelect: act("Drop"),
        disabled: operationsBlocked,
        destructive: true,
        group: "drop",
      },
    ];
  })();

  // The multi-selection's commits, oldest first (graph order is newest first), from the row index
  // instead of a scan of every loaded commit (#837).
  const selectedOldestFirst = (): GraphCommit[] =>
    [...effectiveSelection.ids]
      .map((id) => indexById.get(id))
      .filter((index): index is number => index !== undefined)
      .sort((a, b) => b - a)
      .map((index) => commits[index]);

  // Read-only, so neither `operationsBlocked` nor a blocked rebase plan disables it.
  const compareItem: ContextMenuItem | null = (() => {
    if (onCompareCommits === undefined || effectiveSelection.ids.size !== 2) return null;
    const [first, second] = [...effectiveSelection.ids];
    // Graph order is newest first, so the higher index is the older commit.
    const firstIndex = indexById.get(first) ?? -1;
    const secondIndex = indexById.get(second) ?? -1;
    const [fromId, toId] = firstIndex > secondIndex ? [first, second] : [second, first];
    return { label: "Compare these commits", onSelect: () => onCompareCommits(fromId, toId), group: "export" };
  })();
  // Several commits as one cherry-pick/revert sequence. Unlike the rebase items they don't need
  // a rebasable plan (root commits are fine), only no merge commit: one mainline can't sensibly
  // apply to several merges.
  const pickItems: ContextMenuItem[] = (() => {
    if (!multiSelected || (onCherryPickMany === undefined && onRevertMany === undefined)) return [];
    const count = effectiveSelection.ids.size;
    // Graph order is newest first; the backend wants oldest first.
    const selected = selectedOldestFirst();
    const idsOldestFirst = selected.map((commit) => commit.id);
    const hasMerge = selected.some((commit) => commit.parentIds.length > 1);
    const items: ContextMenuItem[] = [];
    if (onCherryPickMany !== undefined) {
      items.push({
        label: `Cherry-pick ${count} commits`,
        onSelect: () => onCherryPickMany(idsOldestFirst),
        disabled: operationsBlocked || hasMerge,
        title: hasMerge ? "Cherry-pick merge commits one at a time." : undefined,
        group: "apply",
      });
    }
    if (onRevertMany !== undefined) {
      items.push({
        label: `Revert ${count} commits`,
        onSelect: () => onRevertMany(idsOldestFirst),
        disabled: operationsBlocked || hasMerge,
        title: hasMerge ? "Revert merge commits one at a time." : undefined,
        group: "apply",
      });
    }
    return items;
  })();
  // The same commits as one change staged instead of committed (#1350): in the menu, after the
  // picks; the selection toolbar keeps its shorter list.
  const noCommitItems: ContextMenuItem[] = (() => {
    if (!multiSelected || onApplyWithoutCommit === undefined) return [];
    const count = effectiveSelection.ids.size;
    const selected = selectedOldestFirst();
    const idsOldestFirst = selected.map((commit) => commit.id);
    const hasMerge = selected.some((commit) => commit.parentIds.length > 1);
    return (["CherryPick", "Revert"] as const).map((kind) => {
      const verb = kind === "CherryPick" ? "Cherry-pick" : "Revert";
      return {
        label: `${verb} ${count} commits without committing`,
        onSelect: () => onApplyWithoutCommit(kind, idsOldestFirst),
        disabled: operationsBlocked || hasMerge,
        title: hasMerge ? `${verb} merge commits one at a time.` : undefined,
        group: "apply",
      };
    });
  })();
  // Read-only too: a mailbox of the selected commits, oldest first.
  const selectedIdsOldestFirst = () => selectedOldestFirst().map((commit) => commit.id);
  const savePatchItem: ContextMenuItem | null =
    onSavePatch === undefined || !multiSelected
      ? null
      : {
          label: `Save ${effectiveSelection.ids.size} commits as patch…`,
          group: "export",
          onSelect: () => onSavePatch(selectedIdsOldestFirst()),
        };
  const copyPatchItem: ContextMenuItem | null =
    onCopyPatch === undefined || !multiSelected
      ? null
      : {
          label: `Copy ${effectiveSelection.ids.size} commits as patch`,
          group: "export",
          onSelect: () => onCopyPatch(selectedIdsOldestFirst()),
        };
  // Grouped like the single-commit menu (#645): the destructive Drop goes last.
  const multiSelectItems: ContextMenuItem[] = [
    ...rebaseItems.filter((item) => item.group !== "drop"),
    ...pickItems,
    ...(compareItem === null ? [] : [compareItem]),
    ...(savePatchItem === null ? [] : [savePatchItem]),
    ...(copyPatchItem === null ? [] : [copyPatchItem]),
    ...rebaseItems.filter((item) => item.group === "drop"),
  ];
  const multiSelectMenuItems: ContextMenuItem[] = multiSelectItems.flatMap((item) =>
    item === pickItems[pickItems.length - 1] ? [item, ...noCommitItems] : [item],
  );

  // `null` means "show every remote badge" — skip building the membership set entirely in that
  // case rather than deriving one from `commits` just to have every `.includes()` check pass.
  const shownRemoteBranches = graphRemoteBranchSelection === null ? null : new Set(graphRemoteBranchSelection);
  // The first commit's lane, which the Uncommitted changes row links down to: past a stash drawn
  // above it, the lane the stash joins.
  const firstLayout = commitLayouts[0];
  const headLane =
    firstLayout === undefined
      ? 0
      : stashRows.has(firstLayout.commitId)
        ? (firstLayout.parentConnections[0]?.lane ?? firstLayout.lane)
        : firstLayout.lane;

  return (
    <>
    <span aria-live="polite" className={styles.srOnly}>
      {announcement}
    </span>
    <ul
      ref={attachList}
      className={styles.list}
      onKeyDown={handleKeyDown}
      tabIndex={0}
      role="listbox"
      aria-multiselectable="true"
      aria-label="Commit history"
      aria-activedescendant={activeDescendant}
      aria-keyshortcuts={`ArrowUp ArrowDown ArrowLeft ArrowRight Home End PageUp PageDown Shift+ArrowUp Shift+ArrowDown Enter ContextMenu Shift+F10 Escape Control+F Meta+F [ ] Shift+[${searchMatches === null ? "" : " F3 Shift+F3"}`}
      style={virtual.windowed ? { paddingTop: virtual.padTop, paddingBottom: virtual.padBottom } : undefined}
    >
      {virtual.start === 0 && (
      <ListRow
        id={rowId(0)}
        className={searchMatches === null ? styles.uncommittedRow : `${styles.uncommittedRow} ${styles.searchDimmed}`}
        rowIndex={0}
        setSize={rowCount}
        selected={selectedRow === "uncommitted"}
        onClick={() => {
          setSelection(EMPTY_SELECTION, "uncommitted");
        }}
      >
        <div className={styles.graphCell}>
          <WorkingTreeLaneGraphic lane={headLane} totalLanes={laneCount} />
        </div>
        {currentBranchShown || currentBranch === null ? (
          <span className={styles.commitSummary}>
            Uncommitted changes{status.length > 0 && ` (${status.length})`}
          </span>
        ) : (
          <span
            className={styles.commitSummary}
            title={`Changes in your working tree, on ${currentBranch}. The graph doesn't show ${currentBranch}.`}
          >
            Uncommitted changes on {currentBranch}
            {status.length > 0 && ` (${status.length})`}
          </span>
        )}
      </ListRow>
      )}
      {commits.slice(Math.max(virtual.start - 1, 0), Math.max(virtual.end - 1, 0)).map((commit, offset) => {
        const index = Math.max(virtual.start - 1, 0) + offset;
        const stash = stashRows.get(commit.id);
        if (stash !== undefined) {
          return (
            <ListRow
              key={commit.id}
              id={rowId(index + 1)}
              rowIndex={index + 1}
              setSize={rowCount}
              className={["stash-row", styles.stashRow, searchMatches === null ? null : styles.searchDimmed]
                .filter((name) => name !== null)
                .join(" ")}
              selected={effectiveSelection.ids.has(commit.id)}
              onClick={(event) => handleCommitClick(event, commit.id)}
              onContextMenu={(event) => handleContextMenu(event, commit.id)}
              onMouseEnter={() => hover.set(commitLayouts[index].laneSegmentId)}
              onMouseLeave={() => hover.set(null)}
            >
              <div className={styles.graphCell}>
                <CommitLaneGraphic layout={commitLayouts[index]} totalLanes={laneCount} hover={hover} stash />
              </div>
              <span className={styles.commitSummary} title={stash.message}>
                <Archive size={12} aria-hidden="true" className={styles.stashIcon} />
                <span className={styles.srOnly}>Stash:</span> {stashTitle(stash)}
              </span>
              <span className={styles.author}>{stash.branch === null ? "Stash" : `Stash on ${stash.branch}`}</span>
              <span
                className={styles.date}
                data-testid="commit-date"
                aria-hidden="true"
                title={formatAbsoluteDate(stash.timestamp, dateFormat)}
              >
                {formatCompactAge(stash.timestamp)}
              </span>
              <span className={styles.srOnly}>{formatRelativeDate(stash.timestamp)}</span>
            </ListRow>
          );
        }
        return (
        <ListRow
          key={commit.id}
          id={rowId(index + 1)}
          rowIndex={index + 1}
          setSize={rowCount}
          className={[
            "commit-row",
            mergeOwners.has(commit.id) ? styles.mergedRow : null,
            searchMatches === null ? null : searchMatches.has(commit.id) ? styles.searchMatch : styles.searchDimmed,
          ]
            .filter((name) => name !== null)
            .join(" ")}
          data-commit-id={commit.id}
          selected={effectiveSelection.ids.has(commit.id)}
          onClick={(event) => handleCommitClick(event, commit.id)}
          onContextMenu={(event) => handleContextMenu(event, commit.id)}
          onMouseEnter={() => hover.set(commitLayouts[index].laneSegmentId)}
          onMouseLeave={() => hover.set(null)}
          onPointerDown={commitDrag === null ? undefined : (event) => startCommitDrag(event, commit)}
          dragging={draggedIds.has(commit.id)}
        >
          <div className={styles.graphCell}>
            <CommitLaneGraphic
              layout={commitLayouts[index]}
              totalLanes={laneCount}
              hover={hover}
            />
          </div>
          <RefBadges
            commit={commit}
            collapse
            laneColor={laneColor(commitLayouts[index].lane)}
            currentBranch={currentBranch}
            detachedHead={headInfo.detachedAt !== null && headInfo.headId === commit.id}
            shownRemoteBranches={shownRemoteBranches}
            tagInfo={tagInfo}
            onTagContextMenu={
              onPushTag === undefined
                ? undefined
                : (tag, event) => setTagMenu({ tag, commitId: commit.id, ...menuAnchor(event, event.currentTarget as Element) })
            }
          />
          <BisectMarker bisect={headInfo.bisect ?? null} commitId={commit.id} />
          <span className={styles.commitSummary}>
            {commit.shortId} {commit.summary}
          </span>
          {commit.shallow === true && (
            <span className={styles.shallowMark} title={SHALLOW_HERE}>
              Shallow
            </span>
          )}
          {canExpand(commit) && (
            <MergeToggle
              mergedCount={commit.mergedCount ?? 0}
              expansion={expandedMerges[commit.id]}
              onExpand={() => expandMerge(commit.id)}
              onCollapse={() => collapseMerge(commit.id)}
              onShowMore={(atLeast) => onExpandMerge?.(commit.id, atLeast)}
            />
          )}
          <CommitRowLineStats stats={lineStats?.get(commit.id)} />
          <span className={styles.author} title={commit.authorEmail}>
            {commit.authorName}
          </span>
          {/* "3d" on screen, "3 days ago" for screen readers. */}
          <span
            className={styles.date}
            data-testid="commit-date"
            aria-hidden="true"
            title={formatAbsoluteDate(shownDate(commit), dateFormat)}
          >
            {formatCompactAge(shownDate(commit))}
          </span>
          <span className={styles.srOnly}>{formatRelativeDate(shownDate(commit))}</span>
        </ListRow>
        );
      })}
    </ul>
    {/* The menus sit next to the list, not in it (#669): a listbox holds only options. */}
    {contextMenu !== null && (
      <ContextMenu
        key={contextMenu.commitId}
        returnFocusTo={listElement}
        x={contextMenu.x}
        y={contextMenu.y}
        onClose={() => {
          setContextMenu(null);
          listRef.current?.focus();
        }}
        items={(() => {
          const stash = stashRows.get(contextMenu.commitId);
          if (stash !== undefined) return stashItems(stash);
          return multiSelected && effectiveSelection.ids.has(contextMenu.commitId)
            ? multiSelectMenuItems
            : singleCommitItems(contextMenu.commitId);
        })()}
      />
    )}
    {tagMenu !== null && (
      <ContextMenu
        key={`${tagMenu.commitId}:${tagMenu.tag}`}
        returnFocusTo={listElement}
        x={tagMenu.x}
        y={tagMenu.y}
        onClose={() => {
          setTagMenu(null);
          listRef.current?.focus();
        }}
        items={tagItems(tagMenu.tag, tagMenu.commitId)}
      />
    )}
    {navigationPicker !== null && (
      <ContextMenu
        returnFocusTo={listElement}
        x={navigationPicker.x}
        y={navigationPicker.y}
        onClose={() => {
          setNavigationPicker(null);
          listRef.current?.focus();
        }}
        items={navigationPicker.items}
      />
    )}
    {tagToDelete !== null && (
      <ConfirmDialog
        title={`Delete local tag ${tagToDelete}`}
        message={<DeleteTagMessage name={tagToDelete} />}
        confirmLabel="Delete tag"
        confirmDisabled={operationsBlocked}
        // #521: the repository can become busy while the confirmation is open.
        confirmReason={operationsBlocked ? operationsBlockedReason : null}
        onConfirm={() => {
          if (operationsBlocked) return;
          void onDeleteTag?.(tagToDelete).then(() => setTagToDelete(null));
        }}
        onCancel={() => setTagToDelete(null)}
      />
    )}
    {stashToDrop !== null && (
      <ConfirmDialog
        title={`Drop stash ${stashTitle(stashToDrop)}`}
        message={<DropStashMessage />}
        confirmLabel="Drop stash"
        tone="danger"
        // The repository can become busy while the confirmation is open (#521).
        confirmReason={stashBlockers.drop}
        onConfirm={() => {
          if (stashBlockers.drop !== null) return;
          // A refresh while it was open can have moved the stash to another index, or dropped it.
          const current = stashRows.get(stashToDrop.commitId);
          setStashToDrop(null);
          if (current !== undefined) void onDropStash?.(current.index);
        }}
        onCancel={() => setStashToDrop(null)}
      />
    )}
    {multiSelected && (
      <div className={styles.selectionBar} role="toolbar" aria-label="Selected commits">
        <span>{effectiveSelection.ids.size} commits selected</span>
        {multiSelectItems.map((item) => (
          <button
            key={item.label}
            type="button"
            onClick={item.onSelect}
            disabled={item.disabled}
            title={item.title}
          >
            {item.label}
          </button>
        ))}
      </div>
    )}
    {hasMore && (
      <p className={styles.loadMore} role="status">
        {loadingMore ? "Loading older commits…" : `Showing the latest ${plainCommits.length} commits; scroll for older ones.`}
      </p>
    )}
    {!hasMore && headInfo.shallow === true && (onFetchMoreHistory !== undefined || onFetchFullHistory !== undefined) && (
      <div className={styles.loadMore}>
        <span>{SHALLOW_HERE}</span>
        {onFetchMoreHistory !== undefined && (
          <button type="button" disabled={operationsBlocked} title={busyTitle} onClick={onFetchMoreHistory}>
            Fetch more history
          </button>
        )}
        {onFetchFullHistory !== undefined && (
          <button type="button" disabled={operationsBlocked} title={busyTitle} onClick={onFetchFullHistory}>
            Fetch full history
          </button>
        )}
      </div>
    )}
    </>
  );
}

/** What a shallow boundary's mark and the graph's end say (#1319). */
const SHALLOW_HERE = "History is shallow here: older commits aren't downloaded.";

/**
 * A collapsed merge's "+N" (#617): expands the N commits it brought in below its row, "−N" hides
 * them again; "More" loads the next page of a long side branch. A mouse affordance: the list's
 * ArrowRight/ArrowLeft do the same from the keyboard, so the buttons stay out of the tab order.
 */
function MergeToggle({
  mergedCount,
  expansion,
  onExpand,
  onCollapse,
  onShowMore,
}: {
  mergedCount: number;
  expansion: MergeExpansion | undefined;
  onExpand: () => void;
  onCollapse: () => void;
  onShowMore: (atLeast: number) => void;
}) {
  const commitsWord = mergedCount === 1 ? "commit" : "commits";
  const expanded = expansion !== undefined;
  return (
    <span className={styles.mergeToggle}>
      <button
        type="button"
        tabIndex={-1}
        aria-expanded={expanded}
        aria-label={`${expanded ? "Hide" : "Show"} the ${mergedCount} ${commitsWord} this merge brought in`}
        title={`${expanded ? "Hide" : "Show"} the ${mergedCount} merged ${commitsWord}`}
        onClick={(event) => {
          event.stopPropagation();
          if (expanded) onCollapse();
          else onExpand();
        }}
      >
        {expanded ? "−" : "+"}
        {mergedCount}
      </button>
      {expansion !== undefined && expansionHasMore(expansion) && (
        <button
          type="button"
          tabIndex={-1}
          aria-label={`Show more merged commits (${expansion.commits.length} of ${mergedCount} shown)`}
          onClick={(event) => {
            event.stopPropagation();
            onShowMore(expansion.limit + MERGE_PAGE_SIZE);
          }}
        >
          More
        </button>
      )}
    </span>
  );
}

/** A row's `+12 −3` (#620); nothing until the numbers are in, or for a commit over the cap. */
function CommitRowLineStats({ stats }: { stats: CommitStats | null | undefined }) {
  if (stats == null) return null;
  return <LineStatsBadge insertions={stats.insertions} deletions={stats.deletions} className={styles.lineStats} />;
}

/** Renders again only when its data changed (#844); see `stableMemo`. */
export const CommitGraph = stableMemo(CommitGraphContent, "CommitGraph");

/** A commit's mark in the bisect (#1278): the first bad commit, bad, good or skipped. */
function BisectMarker({ bisect, commitId }: { bisect: BisectInfo | null; commitId: string }) {
  if (bisect === null) return null;
  const mark =
    bisect.firstBad === commitId
      ? { kind: "first-bad", text: `first ${bisect.termBad}`, label: `First ${bisect.termBad} commit` }
      : bisect.bad === commitId
        ? { kind: "bad", text: bisect.termBad, label: `Marked ${bisect.termBad} in the bisect` }
        : bisect.good.includes(commitId)
          ? { kind: "good", text: bisect.termGood, label: `Marked ${bisect.termGood} in the bisect` }
          : bisect.skipped.includes(commitId)
            ? { kind: "skip", text: "skip", label: "Skipped in the bisect" }
            : null;
  if (mark === null) return null;
  return (
    <span className={styles.bisectMark} data-mark={mark.kind} aria-label={mark.label} title={mark.label}>
      {mark.text}
    </span>
  );
}
