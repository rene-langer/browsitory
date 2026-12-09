import {
  useEffect,
  useId,
  useMemo,
  useState,
  type CSSProperties,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { ChevronRight, Cloud, MoreHorizontal } from "lucide-react";
import type { BranchInfo, RemoteInfo, UpstreamInfo } from "../ipc/RepoClient";
import { branchActions, remoteBranchActions, type RebaseTarget } from "../lib/actions/branchActions";
import { buildBranchTree, type BranchTreeNode } from "../lib/branchTree";
import { type BranchLaneColors, NO_BRANCH_LANE_COLORS } from "../lib/laneColors";
import { menuAnchor, rectAnchor } from "../lib/menuKeys";
import type { OperationBlockers } from "../lib/operationStatus";
import { loadPersistedOpen, persistOpen } from "../lib/persistedOpenState";
import { dropTargetProps } from "../state/usePointerDrag";
import { ownTreeEvent, treeRowLine, useTreeKeyboard, type TreeKeyNode } from "../state/useTreeKeyboard";
import { branchDropKey } from "../lib/branchDropKey";
import { currentBranchName, type RowContextMenu } from "./branchMenuItems";
import type { RemoteBranchCache } from "./useRemoteBranchCache";
import rowStyles from "./primitives/ListRow.module.css";
import styles from "./BranchTree.module.css";
import { upstreamName } from "../lib/upstream";

const LOCAL_FOLDER_KEY = "branchtree.local";
const LOCAL_ROOT = "folder:local";
const MENU_KEYS = "Shift+F10 ContextMenu";

/** The drop-target scope of the Branches section's rows and folder headers (#744). */
export const BRANCH_DROP_SCOPE = "branch";
/** How long a drag hovers a collapsed folder before it opens (#744). */
export const FOLDER_OPEN_DELAY_MS = 600;

/** What the tree shows of a branch drag (#744): the dragged row, the hovered one and its verdict. */
export type BranchTreeDrag = {
  sourceKey: string | null;
  overKey: string | null;
  /** `on`: the drop would offer something; `refused`: it can't run (the label says why). */
  overState: "on" | "refused" | null;
};

/** A folder header's drop key: the drag opens the folder after hovering it a moment. */
function folderDropProps(folderPath: string) {
  return dropTargetProps(BRANCH_DROP_SCOPE, `folder:${folderPath}`);
}

/** Ahead/behind badge text for a local branch, or `null` when in sync or unknown. */
function aheadBehind(branch: BranchInfo): { ahead: number; behind: number; label: string } | null {
  const ahead = branch.ahead ?? null;
  const behind = branch.behind ?? null;
  if (branch.upstream == null || ahead === null || behind === null || (ahead === 0 && behind === 0)) return null;
  return { ahead, behind, label: `${ahead} ahead, ${behind} behind ${branch.trackingName ?? branch.upstream}` };
}

/**
 * A branch swatch's colour, look and title (#673): the colour of the lane its tip sits on in the
 * graph. A tip that isn't a loaded row has no lane: a neutral swatch, dashed while the branch is
 * shown, with the reason in its title.
 */
function swatchLook(color: string | undefined, shown: boolean): { className: string; style: CSSProperties; title: string } {
  if (color !== undefined) {
    return {
      className: styles.swatch,
      style: { "--swatch": color } as CSSProperties,
      title: shown ? "Shown in the graph, in this colour" : "Hidden from the graph",
    };
  }
  return {
    className: `${styles.swatch} ${styles.swatchNoLane}`,
    style: { "--swatch": "var(--color-text-muted)" } as CSSProperties,
    title: shown
      ? "Its latest commit isn't in the loaded history: older than the loaded commits, or inside a collapsed merge"
      : "Hidden from the graph",
  };
}

/**
 * A remote's loaded branch list as a tree, built once per list (#844): the remote cache keeps a
 * list's identity until the remote is read again.
 */
const remoteTrees = new WeakMap<readonly string[], BranchTreeNode<string>[]>();
/** The same, filtered or sorted by date (#1317): the last such tree per list. */
const shapedRemoteTrees = new WeakMap<
  readonly string[],
  { needle: string; times: ReadonlyMap<string, number> | null; tree: BranchTreeNode<string>[] }
>();
const NO_REMOTE_BRANCHES: readonly string[] = [];
function remoteTree(
  remoteName: string,
  loaded: readonly string[] | undefined,
  needle: string,
  times: ReadonlyMap<string, number> | null,
): BranchTreeNode<string>[] {
  const list = loaded ?? NO_REMOTE_BRANCHES;
  if (needle === "" && times === null) {
    let tree = remoteTrees.get(list);
    if (tree === undefined) {
      tree = buildBranchTree(list.map((name) => ({ path: name, value: name })));
      remoteTrees.set(list, tree);
    }
    return tree;
  }
  const cached = shapedRemoteTrees.get(list);
  if (cached !== undefined && cached.needle === needle && cached.times === times) return cached.tree;
  // Matched on the name the row stands for, `<remote>/<branch>`.
  const shown = needle === "" ? list : list.filter((name) => `${remoteName}/${name}`.toLowerCase().includes(needle));
  const tree = buildBranchTree(
    shown.map((name) => ({ path: name, value: name })),
    times === null ? undefined : (name) => times.get(`refs/remotes/${remoteName}/${name}`),
  );
  shapedRemoteTrees.set(list, { needle, times, tree });
  return tree;
}

/** What a gone upstream's marker says (#1318). */
function goneLabel(upstream: string): string {
  // `branch.<name>.remote = .`: the upstream is a branch of this repository.
  if (upstream.startsWith("./")) return `${upstream.slice(2)} was deleted`;
  return `${upstream} was deleted on the remote`;
}

/**
 * A local branch's tooltip: its full name and, for the current branch, what it tracks (#1025, in
 * place of the Upstream block the section had).
 */
function branchTitle(branch: BranchInfo, upstream: UpstreamInfo | null): string {
  if (!branch.isCurrent || upstream === null) return branch.name;
  return `${branch.name}\nTracks ${upstreamName(upstream)}`;
}

/**
 * One row of the tree, shown now (`activate` on a branch: what a double-click does), as the
 * keys of `useTreeKeyboard` see it, plus how it is drawn.
 */
interface TreeNode extends TreeKeyNode<TreeNode> {
  level: number;
  /** A "/" folder's drop key path (#744): a drag hovering it opens it. */
  dropPath?: string;
  render: (children: ReactNode) => ReactNode;
}

/**
 * The Local folder and one folder per remote, each split into "/" subfolders, as a WAI-ARIA tree
 * (#143, the APG tree view pattern): one Tab stop (roving `tabIndex` over the rows), ↑/↓ and
 * Home/End between the rows shown, → opens a folder or goes to its first row, ← closes it or goes
 * to its folder, Enter or Space opens and closes a folder or switches to a branch (a
 * double-click), a letter goes to the next row starting with it, and the Menu key or Shift+F10
 * opens a branch's or a remote's menu. A row's swatch and "…" stay for the pointer, out of the
 * Tab order: its menu has their actions ("Show in graph", #355), so no control is nested in a
 * row's keyboard model. The menus themselves and the Rename branch dialog belong to `BranchTree`;
 * the remote branch lists to `useRemoteBranchCache`.
 */
export function BranchTreeView({
  branches,
  remotes,
  blockers,
  upstream,
  shownLocal,
  shownRemote,
  onToggleGraphBranch,
  onToggleGraphRemoteBranch,
  branchColors = NO_BRANCH_LANE_COLORS,
  remoteCache,
  remoteHeaders,
  rowMenu,
  onOpenRowMenu,
  onToggleRowMenu,
  onSwitchBranch,
  onCheckoutRemoteBranch,
  onGoToBranch,
  drag = null,
  onStartDrag,
  filter = "",
  tipTimes = null,
}: {
  branches: BranchInfo[];
  remotes: RemoteInfo[];
  blockers: OperationBlockers;
  upstream: UpstreamInfo | null;
  /** The local branches the graph shows, looked up per row (#844: a set, not a list search). */
  shownLocal: ReadonlySet<string>;
  /** The same for the remote branches, as `<remote>/<branch>`. */
  shownRemote: ReadonlySet<string>;
  onToggleGraphBranch: (name: string) => void;
  onToggleGraphRemoteBranch: (qualifiedName: string) => void;
  /** Each branch tip's lane colour in the graph, for the swatches (#673). */
  branchColors?: BranchLaneColors;
  remoteCache: RemoteBranchCache;
  /** Each remote folder's row by remote name, for `BranchTree`'s reveal request (#494). */
  remoteHeaders?: RefObject<Map<string, HTMLElement>>;
  rowMenu: RowContextMenu | null;
  onOpenRowMenu: (menu: RowContextMenu) => void;
  onToggleRowMenu: (menu: RowContextMenu) => void;
  onSwitchBranch: (name: string) => void;
  onCheckoutRemoteBranch: (remoteName: string, branchName: string) => void;
  onGoToBranch?: (kind: "local" | "remote", name: string) => void;
  /** A branch drag in progress (#744), owned by `BranchTree`; `null` while there is none. */
  drag?: BranchTreeDrag | null;
  /** A press on a row that may become a drag of that branch. */
  onStartDrag?: (event: PointerEvent, source: RebaseTarget) => void;
  /**
   * The Filter branches field's text (#1317): only the branches whose full name holds it (any
   * case) show, their folders open, remotes without one hidden.
   */
  filter?: string;
  /** Each branch tip's committer time by full ref name: the rows newest first (#1317); `null`: by name. */
  tipTimes?: ReadonlyMap<string, number> | null;
}) {
  const [localOpen, setLocalOpen] = useState(() => loadPersistedOpen(LOCAL_FOLDER_KEY, true));
  // The row last clicked: a highlight, and where a click went in the graph. Keyed like the rows.
  const [selectedRow, setSelectedRow] = useState<string | null>(null);
  // Open/closed state for the "/"-split subfolders inside the Local tree and inside each remote's
  // tree — distinct from `localOpen` (the top-level "Local" folder) and the remote cache's open
  // remotes (the top-level remote folders, which also trigger the lazy branch-list fetch on first expand).
  const [openSubfolders, setOpenSubfolders] = useState<Record<string, boolean>>({});
  const idPrefix = useId();
  const needle = filter.trim().toLowerCase();
  const filtering = needle !== "";
  // While filtering every folder is open but the ones closed meanwhile, until the text changes;
  // the folders' own open state is left as it was.
  const [filterClosed, setFilterClosed] = useState<ReadonlySet<string>>(new Set());
  const [closedFor, setClosedFor] = useState(needle);
  if (closedFor !== needle) {
    setClosedFor(needle);
    setFilterClosed(new Set());
  }
  function toggleWhileFiltering(key: string): void {
    setFilterClosed((prev) => {
      const next = new Set(prev);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  }

  function isSubfolderOpen(folderPath: string): boolean {
    return openSubfolders[folderPath] ?? loadPersistedOpen(`branchtree.folder.${folderPath}`, true);
  }

  function toggleSubfolder(folderPath: string): void {
    const next = !isSubfolderOpen(folderPath);
    setOpenSubfolders((prev) => ({ ...prev, [folderPath]: next }));
    persistOpen(`branchtree.folder.${folderPath}`, next);
  }

  function toggleLocal(): void {
    const next = !localOpen;
    setLocalOpen(next);
    persistOpen(LOCAL_FOLDER_KEY, next);
  }

  // A drag hovering a collapsed folder opens it after a moment (#744), for this session only.
  const hoveredFolder = drag?.overKey?.startsWith("folder:") === true ? drag.overKey.slice("folder:".length) : null;
  useEffect(() => {
    if (hoveredFolder === null) return;
    const timer = setTimeout(() => {
      if (hoveredFolder === "local") setLocalOpen(true);
      else if (hoveredFolder.startsWith("remote-folder/")) remoteCache.openForDrag(hoveredFolder.slice("remote-folder/".length));
      else setOpenSubfolders((prev) => ({ ...prev, [hoveredFolder]: true }));
    }, FOLDER_OPEN_DELAY_MS);
    return () => clearTimeout(timer);
    // Only a newly hovered folder restarts the wait.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hoveredFolder]);

  const localTree = useMemo(() => {
    const shown = needle === "" ? branches : branches.filter((branch) => branch.name.toLowerCase().includes(needle));
    return buildBranchTree(
      shown.map((branch) => ({ path: branch.name, value: branch })),
      tipTimes === null ? undefined : (branch) => tipTimes.get(`refs/heads/${branch.name}`),
    );
  }, [branches, needle, tipTimes]);
  const current = currentBranchName(branches);

  /** A branch row's drop target, drag styling and drag start (#744). */
  function dragProps(ref: RebaseTarget) {
    const key = branchDropKey(ref);
    const hovered = drag !== null && drag.overKey === key && drag.sourceKey !== key;
    return {
      ...dropTargetProps(BRANCH_DROP_SCOPE, key),
      "data-drop-position": hovered ? (drag?.overState ?? undefined) : undefined,
      "data-dragging": drag?.sourceKey === key ? true : undefined,
      onPointerDown:
        onStartDrag === undefined
          ? undefined
          : (event: PointerEvent<HTMLLIElement>) => {
              // The row's own controls (swatch, "…") keep their press.
              if ((event.target as Element).closest("button, input, textarea, select") !== null) return;
              onStartDrag(event, ref);
            },
    };
  }

  function folderNode(
    key: string,
    name: string,
    dropPath: string,
    level: number,
    parent: string | null,
    open: boolean,
    toggle: () => void,
    children: (key: string) => TreeNode[],
  ): TreeNode {
    return {
      key,
      label: name,
      level,
      parent,
      expanded: open,
      toggle,
      dropPath,
      children: open ? children(key) : [],
      render: (rows) => (
        <>
          <div data-tree-line className={styles.folderHeader}>
            <ChevronRight
              size={14}
              aria-hidden="true"
              className={open ? `${styles.chevron} ${styles.chevronOpen}` : styles.chevron}
            />
            {name}
          </div>
          {open && (
            <ul role="group" className={styles.folderBody}>
              {rows}
            </ul>
          )}
        </>
      ),
    };
  }

  /** A "/" folder's open state and toggle: its own, or while filtering the filter's. */
  function subfolderState(folderPath: string): [boolean, () => void] {
    const key = `folder:${folderPath}`;
    if (filtering) return [!filterClosed.has(key), () => toggleWhileFiltering(key)];
    return [isSubfolderOpen(folderPath), () => toggleSubfolder(folderPath)];
  }

  function localNodes(nodes: BranchTreeNode<BranchInfo>[], level: number, parent: string): TreeNode[] {
    return nodes.map((node) => {
      if (node.kind === "folder") {
        const folderPath = `local/${node.path}`;
        return folderNode(
          `folder:${folderPath}`,
          node.name,
          folderPath,
          level,
          parent,
          ...subfolderState(folderPath),
          (key) => localNodes(node.children, level + 1, key),
        );
      }
      return localBranchNode(node.value, node.name, level, parent);
    });
  }

  function localBranchNode(branch: BranchInfo, label: string, level: number, parent: string): TreeNode {
    const key = `local:${branch.name}`;
    const menuKey = `local-branch:${branch.name}`;
    const shownInGraph = shownLocal.has(branch.name);
    const counts = aheadBehind(branch);
    const countsId = `${idPrefix}-counts-${encodeURIComponent(branch.name)}`;
    const gone = branch.upstreamGone === true && branch.upstream != null ? goneLabel(branch.upstream) : null;
    const goneId = `${idPrefix}-gone-${encodeURIComponent(branch.name)}`;
    const description = [counts === null ? null : countsId, gone === null ? null : goneId].filter((id) => id !== null);
    const activate = () => {
      if (branchActions({ blockers, remoteCount: remotes.length, upstream }, branch).checkout.enabled) {
        onSwitchBranch(branch.name);
      }
    };
    const openMenu = (anchor: { x: number; y: number }, returnFocusTo?: HTMLElement) =>
      onOpenRowMenu({ kind: "local-branch", name: branch.name, ...anchor, returnFocusTo });
    return {
      key,
      label,
      level,
      parent,
      activate,
      openMenu,
      children: [],
      render: () => (
        <li
          key={key}
          role="treeitem"
          aria-level={level}
          // One marker for the current branch (#1025): the bold name and its "(current)".
          aria-label={branch.isCurrent ? `${label} (current)` : label}
          aria-describedby={description.length === 0 ? undefined : description.join(" ")}
          aria-keyshortcuts={MENU_KEYS}
          tabIndex={tabIndex(key)}
          data-tree-key={key}
          data-menu-key={menuKey}
          className={rowClass(key)}
          {...dragProps({ kind: "local", name: branch.name })}
          onClick={(event) => {
            if (!ownTreeEvent(event)) return;
            setSelectedRow(key);
            onGoToBranch?.("local", branch.name);
          }}
          onDoubleClick={(event) => {
            if (ownTreeEvent(event)) activate();
          }}
          onContextMenu={(event) => openFromPointer(event, openMenu)}
        >
          <div className={styles.rowInner}>
            <button
              type="button"
              tabIndex={-1}
              {...swatchLook(branchColors.local.get(branch.name), shownInGraph)}
              aria-label={`Show ${branch.name} in graph`}
              aria-pressed={shownInGraph}
              onClick={(event) => {
                event.stopPropagation();
                onToggleGraphBranch(branch.name);
              }}
              onDoubleClick={(event) => event.stopPropagation()}
            />
            <span
              className={branch.isCurrent ? `${styles.name} ${styles.currentName}` : styles.name}
              title={branchTitle(branch, upstream)}
            >
              {label}
              {branch.isCurrent && " (current)"}
            </span>
            {counts !== null && (
              // role="img": a plain span's aria-label is ignored by screen readers; the arrows
              // themselves are hidden so they are not read as "up arrow 2". The row's description.
              <span id={countsId} className={styles.aheadBehind} role="img" aria-label={counts.label} title={counts.label}>
                {counts.ahead > 0 && <span aria-hidden="true">↑{counts.ahead}</span>}
                {counts.behind > 0 && <span aria-hidden="true">↓{counts.behind}</span>}
              </span>
            )}
            {gone !== null && (
              // Like `git branch -vv`'s `[gone]` (#1318); the row's description says what it means.
              <>
                <span className={styles.gone} title={gone} aria-hidden="true">
                  gone
                </span>
                <span id={goneId} className={styles.srOnly}>
                  {gone}
                </span>
              </>
            )}
            <button
              type="button"
              tabIndex={-1}
              className={styles.iconButton}
              aria-label={`Actions for ${branch.name}`}
              aria-haspopup="menu"
              data-menu-key={menuKey}
              aria-expanded={rowMenu?.kind === "local-branch" && rowMenu.name === branch.name}
              onClick={(event) => {
                // Opening the menu doesn't also go to the branch (the row's click).
                event.stopPropagation();
                onToggleRowMenu({
                  kind: "local-branch",
                  name: branch.name,
                  ...rectAnchor(event.currentTarget),
                  returnFocusTo: event.currentTarget,
                });
              }}
            >
              <MoreHorizontal size={12} aria-hidden="true" />
            </button>
          </div>
        </li>
      ),
    };
  }

  function remoteNodes(remoteName: string, nodes: BranchTreeNode<string>[], level: number, parent: string): TreeNode[] {
    return nodes.map((node) => {
      if (node.kind === "folder") {
        const folderPath = `remote/${remoteName}/${node.path}`;
        return folderNode(
          `folder:${folderPath}`,
          node.name,
          folderPath,
          level,
          parent,
          ...subfolderState(folderPath),
          (key) => remoteNodes(remoteName, node.children, level + 1, key),
        );
      }
      return remoteBranchNode(remoteName, node.value, node.name, level, parent);
    });
  }

  function remoteBranchNode(remoteName: string, branchName: string, label: string, level: number, parent: string): TreeNode {
    const key = `remote:${remoteName}:${branchName}`;
    const qualified = `${remoteName}/${branchName}`;
    const menuKey = `remote-branch:${qualified}`;
    const shownInGraph = shownRemote.has(qualified);
    const activate = () => {
      if (remoteBranchActions(blockers, remoteName, branchName, current).checkout.enabled) {
        onCheckoutRemoteBranch(remoteName, branchName);
      }
    };
    const openMenu = (anchor: { x: number; y: number }, returnFocusTo?: HTMLElement) =>
      onOpenRowMenu({ kind: "remote-branch", remoteName, branchName, ...anchor, returnFocusTo });
    return {
      key,
      label,
      level,
      parent,
      activate,
      openMenu,
      children: [],
      render: () => (
        <li
          key={key}
          role="treeitem"
          aria-level={level}
          aria-label={label}
          aria-keyshortcuts={MENU_KEYS}
          tabIndex={tabIndex(key)}
          data-tree-key={key}
          data-menu-key={menuKey}
          className={rowClass(key)}
          {...dragProps({ kind: "remote", remoteName, branchName })}
          onClick={(event) => {
            if (!ownTreeEvent(event)) return;
            setSelectedRow(key);
            onGoToBranch?.("remote", qualified);
          }}
          onDoubleClick={(event) => {
            if (ownTreeEvent(event)) activate();
          }}
          onContextMenu={(event) => openFromPointer(event, openMenu)}
        >
          <div className={styles.rowInner}>
            <button
              type="button"
              tabIndex={-1}
              {...swatchLook(branchColors.remote.get(qualified), shownInGraph)}
              aria-label={`Show ${qualified} in graph`}
              aria-pressed={shownInGraph}
              onClick={(event) => {
                event.stopPropagation();
                onToggleGraphRemoteBranch(qualified);
              }}
              onDoubleClick={(event) => event.stopPropagation()}
            />
            <span className={styles.name} title={branchName}>
              {label}
            </span>
            {/* Visible affordance for the row's menu (which the row itself also opens on
                right-click, the Menu key or Shift+F10): without it a pointer user has no
                indication those actions exist (AUD-2026-09-05-FE-001). */}
            <button
              type="button"
              tabIndex={-1}
              className={styles.iconButton}
              aria-label={`Actions for ${qualified}`}
              aria-haspopup="menu"
              data-menu-key={menuKey}
              aria-expanded={
                rowMenu?.kind === "remote-branch" && rowMenu.remoteName === remoteName && rowMenu.branchName === branchName
              }
              onClick={(event) => {
                event.stopPropagation();
                onToggleRowMenu({
                  kind: "remote-branch",
                  remoteName,
                  branchName,
                  ...rectAnchor(event.currentTarget),
                  returnFocusTo: event.currentTarget,
                });
              }}
            >
              <MoreHorizontal size={12} aria-hidden="true" />
            </button>
          </div>
        </li>
      ),
    };
  }

  function statusNode(key: string, text: string, parent: string): TreeNode {
    return {
      key,
      label: text,
      level: 2,
      parent,
      children: [],
      render: () => (
        <li key={key} role="treeitem" aria-level={2} tabIndex={tabIndex(key)} data-tree-key={key} className={styles.statusRow}>
          {text}
        </li>
      ),
    };
  }

  function remoteNode(remote: RemoteInfo): TreeNode {
    const name = remote.name;
    const key = `remote-folder:${name}`;
    const open = filtering ? !filterClosed.has(key) : remoteCache.isOpen(name);
    const toggle = filtering ? () => toggleWhileFiltering(key) : () => remoteCache.toggle(name);
    const openMenu = (anchor: { x: number; y: number }, returnFocusTo?: HTMLElement) =>
      onOpenRowMenu({ kind: "remote-folder", name, ...anchor, returnFocusTo });
    const children = (): TreeNode[] => {
      const loaded = remoteCache.branches[name];
      const rows: TreeNode[] = [];
      if (loaded === undefined && remoteCache.error === null) {
        rows.push(statusNode(`status:${name}`, filtering ? `Loading ${name}…` : "Loading…", key));
      }
      if (loaded?.length === 0 && !filtering) rows.push(statusNode(`status:${name}`, "No branches", key));
      return [...rows, ...remoteNodes(name, remoteTree(name, loaded, needle, tipTimes), 2, key)];
    };
    return {
      key,
      label: name,
      level: 1,
      parent: null,
      expanded: open,
      toggle,
      openMenu,
      children: open ? children() : [],
      render: (rows) => (
        <li
          key={key}
          ref={(element) => {
            if (element === null || remoteHeaders === undefined) return;
            remoteHeaders.current.set(name, element);
            return () => {
              remoteHeaders.current.delete(name);
            };
          }}
          role="treeitem"
          aria-level={1}
          aria-expanded={open}
          aria-label={name}
          aria-keyshortcuts={MENU_KEYS}
          tabIndex={tabIndex(key)}
          data-tree-key={key}
          data-menu-key={key}
          className={styles.folder}
          {...folderDropProps(`remote-folder/${name}`)}
          onClick={(event) => toggleFromPointer(event, toggle)}
          onContextMenu={(event) => openFromPointer(event, openMenu)}
        >
          <div data-tree-line className={styles.folderRow}>
            <div className={styles.folderHeader}>
              <ChevronRight
                size={14}
                aria-hidden="true"
                className={open ? `${styles.chevron} ${styles.chevronOpen}` : styles.chevron}
              />
              <Cloud size={14} aria-hidden="true" />
              {name}
            </div>
            {/* The remote's actions without knowing Shift+F10 (macOS keyboards have no Menu key). */}
            <button
              type="button"
              tabIndex={-1}
              className={styles.iconButton}
              aria-label={`Actions for remote ${name}`}
              aria-haspopup="menu"
              data-menu-key={key}
              aria-expanded={rowMenu?.kind === "remote-folder" && rowMenu.name === name}
              onClick={(event) =>
                onToggleRowMenu({
                  kind: "remote-folder",
                  name,
                  ...rectAnchor(event.currentTarget),
                  returnFocusTo: event.currentTarget,
                })
              }
            >
              <MoreHorizontal size={12} aria-hidden="true" />
            </button>
          </div>
          {open && (
            <ul role="group" className={styles.folderBody}>
              {rows}
            </ul>
          )}
        </li>
      ),
    };
  }

  /** A right-click on a row: its menu at the pointer, focus back to the row when it closes. */
  function openFromPointer(
    event: MouseEvent<HTMLElement>,
    openMenu: (anchor: { x: number; y: number }, returnFocusTo?: HTMLElement) => void,
  ) {
    if (!ownTreeEvent(event)) return;
    event.preventDefault();
    openMenu(menuAnchor(event, treeRowLine(event.currentTarget)), event.currentTarget);
  }

  /** A click on a folder's own line opens or closes it; its "…" keeps its click. */
  function toggleFromPointer(event: MouseEvent<HTMLElement>, toggle: () => void) {
    if (!ownTreeEvent(event) || (event.target as Element).closest("button") !== null) return;
    toggle();
  }

  function rowClass(key: string): string {
    const classes = [rowStyles.row, rowStyles.interactive, styles.treeRow];
    if (selectedRow === key) classes.push(styles.selectedRow);
    return classes.join(" ");
  }

  // While filtering, a remote shows once its list holds a match, or while it loads.
  const remoteShown = (remote: RemoteInfo): boolean => {
    if (!filtering) return true;
    const loaded = remoteCache.branches[remote.name];
    if (loaded === undefined) return remoteCache.error === null;
    return remoteTree(remote.name, loaded, needle, tipTimes).length > 0;
  };
  const localRoot = filtering
    ? folderNode(LOCAL_ROOT, "Local", "local", 1, null, !filterClosed.has(LOCAL_ROOT), () => toggleWhileFiltering(LOCAL_ROOT), (key) =>
        localNodes(localTree, 2, key),
      )
    : folderNode(LOCAL_ROOT, "Local", "local", 1, null, localOpen, toggleLocal, (key) => localNodes(localTree, 2, key));
  const roots: TreeNode[] = [
    ...(filtering && localTree.length === 0 ? [] : [localRoot]),
    ...remotes.filter(remoteShown).map(remoteNode),
  ];
  const { tabIndex, treeProps } = useTreeKeyboard(roots);

  function renderNodes(nodes: TreeNode[]): ReactNode {
    return nodes.map((node) => {
      const rendered = node.render(renderNodes(node.children));
      if (node.expanded === undefined || node.key.startsWith("remote-folder:")) return rendered;
      // A "/" folder (or Local): its row is the treeitem around its header and group.
      return (
        <li
          key={node.key}
          role="treeitem"
          aria-level={node.level}
          aria-expanded={node.expanded}
          aria-label={node.label}
          tabIndex={tabIndex(node.key)}
          data-tree-key={node.key}
          className={styles.folder}
          {...(node.dropPath === undefined ? {} : folderDropProps(node.dropPath))}
          onClick={(event) => {
            if (node.toggle !== undefined) toggleFromPointer(event, node.toggle);
          }}
        >
          {rendered}
        </li>
      );
    });
  }

  if (filtering && roots.length === 0) {
    return <p className={styles.noMatch}>No branches match “{filter.trim()}”.</p>;
  }
  return (
    <ul role="tree" aria-label="Branches" className={styles.tree} {...treeProps}>
      {renderNodes(roots)}
    </ul>
  );
}
