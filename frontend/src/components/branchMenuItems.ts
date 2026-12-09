import type { BranchInfo, UpstreamInfo } from "../ipc/RepoClient";
import { menuItem } from "../lib/actions/action";
import {
  branchActions,
  mergeRefAction,
  rebaseOntoAction,
  remoteBranchActions,
  type BranchDrop,
  type RebaseTarget,
} from "../lib/actions/branchActions";
import type { CommitDrop, CommitDropRun, DraggedCommits } from "../lib/actions/commitActions";
import { addRemoteAction, remoteActions } from "../lib/actions/remoteActions";
import type { OperationBlockers } from "../lib/operationStatus";
import type { CopyToClipboard } from "../state/useCopyToClipboard";
import type { ContextMenuItem } from "./primitives/ContextMenu";
import { upstreamPushRemote } from "../lib/pushTarget";
import type { ForgeLinks } from "../state/forgeLinksContext";
import { branchUrl, forgeName, upstreamBranchPage } from "../lib/forgeLinks";

/**
 * The context menus of the Branches section (`BranchTree`), like `tagMenuItems.ts` for tags. The
 * items' availability and labels come from the shared action rules (#509), like the palette's;
 * these functions only add the handlers and the items that have no shared rule.
 *
 * The "Copy …" items (#614) sit last, before the destructive item, and are never disabled:
 * copying is not a Git operation, so the busy rule doesn't apply.
 */

/**
 * The open row menu and what it was opened on. `returnFocusTo`: the element the menu was opened
 * from by the pointer, which is not necessarily focused (WebKit focuses neither a clicked button
 * nor a right-clicked row); without it `ContextMenu` returns focus to whatever had focus when it
 * opened (right for a key).
 */
export type RowContextMenu = { x: number; y: number; returnFocusTo?: HTMLElement } & (
  | { kind: "local-branch"; name: string }
  | { kind: "add" }
  | { kind: "remote-folder"; name: string }
  | { kind: "remote-branch"; remoteName: string; branchName: string }
  /** The choices of a branch dropped on a branch (#744). */
  | { kind: "branch-drop"; source: RebaseTarget; target: RebaseTarget }
  /** The choice of commits dragged from the graph onto a branch (#744). */
  | { kind: "commit-drop"; dragged: DraggedCommits; target: RebaseTarget }
);

/**
 * A menu's identity: the `key` that gives each target a fresh `ContextMenu` (so a menu re-targeted
 * while open never keeps the old one's focus state), and the `data-menu-key` of its button.
 */
export function rowMenuKey(menu: RowContextMenu): string {
  switch (menu.kind) {
    case "local-branch":
    case "remote-folder":
      return `${menu.kind}:${menu.name}`;
    case "remote-branch":
      return `${menu.kind}:${menu.remoteName}/${menu.branchName}`;
    case "add":
    case "branch-drop":
    case "commit-drop":
      return menu.kind;
  }
}

/** "Compare with current branch", or "Compare with HEAD" on a detached HEAD. Read-only, so never disabled. */
export function compareLabel(branches: BranchInfo[]): string {
  return compareLabelFor(branches.find((branch) => branch.isCurrent)?.name ?? null);
}

/** `compareLabel` by the checked-out branch's name, `null` on a detached HEAD. */
export function compareLabelFor(currentBranch: string | null): string {
  return currentBranch !== null ? "Compare with current branch" : "Compare with HEAD";
}

/** The current branch's name, `null` on a detached HEAD. */
export function currentBranchName(branches: BranchInfo[]): string | null {
  return branches.find((branch) => branch.isCurrent)?.name ?? null;
}

/** Whether a graph selection is saved, and how to forget it: "Show all branches" (#402, #985). */
export type GraphFilter = {
  /** A local or a remote graph selection is saved: "Show all branches" has something to undo. */
  active: boolean;
  onShowAll: () => void;
};

/** "Show all branches", in the "+" menu and every branch menu (#985); off while nothing is saved. */
function showAllBranchesItem({ active, onShowAll }: GraphFilter): ContextMenuItem {
  return { label: "Show all branches", disabled: !active, onSelect: onShowAll, group: "view" };
}

/**
 * "Show in graph": the branch swatch's toggle as a menu item (#143), so the tree's keyboard and
 * screen-reader users have it without a control nested in the row.
 */
function showInGraphItem(shown: boolean, onToggle: () => void): ContextMenuItem {
  return { label: "Show in graph", checked: shown, onSelect: onToggle, group: "view" };
}

/** A branch menu's "Show all branches": only while the graph is filtered, never a disabled one. */
function showAllBranchesItems(filter: GraphFilter): ContextMenuItem[] {
  return filter.active ? [showAllBranchesItem(filter)] : [];
}

const COUNTING_REASON = "Counting the commits only this branch has…";

/** The menu of a local branch row. */
export function localBranchMenuItems({
  branch,
  branches,
  blockers,
  remoteCount,
  upstream,
  onSwitchBranch,
  onStartRename,
  onMergeBranch,
  onRebaseOnto,
  onCompareBranch,
  onPushCurrentBranch,
  onOpenSetUpstream,
  onClearUpstream,
  onOpenPushDialog,
  onIsolateGraphBranch,
  shownInGraph,
  onToggleShownInGraph,
  graphFilter,
  onCopy,
  onDelete,
  counting = false,
  forge = null,
}: {
  branch: BranchInfo;
  branches: BranchInfo[];
  blockers: OperationBlockers;
  remoteCount: number;
  upstream: UpstreamInfo | null;
  onSwitchBranch: (name: string) => void;
  onStartRename: (name: string) => void;
  onMergeBranch: (name: string) => void;
  /** Opens the rebase planner onto `onto`, a full ref name (#619). */
  onRebaseOnto: (onto: string) => void;
  onCompareBranch?: (refName: string, label: string) => void;
  onPushCurrentBranch: (remoteName: string) => Promise<void>;
  onOpenSetUpstream: () => void;
  /** Asks to stop the current branch tracking its upstream (#1025). */
  onClearUpstream: () => void;
  onOpenPushDialog: (localBranch: string) => void;
  onIsolateGraphBranch: (kind: "local" | "remote", name: string) => void;
  /** The graph shows the branch: "Show in graph" is checked (its swatch's action, #143). */
  shownInGraph: boolean;
  onToggleShownInGraph: () => void;
  graphFilter: GraphFilter;
  onCopy: CopyToClipboard;
  /** A soft delete that fails asks to force delete. */
  onDelete: (name: string) => void;
  /** Delete is counting this branch's own commits (#1067): Delete is off until it is done. */
  counting?: boolean;
  /** The forge page links (#1347): "Open branch on …" for an upstream on a forge remote. */
  forge?: ForgeLinks | null;
}): ContextMenuItem[] {
  const actions = branchActions({ blockers, remoteCount, upstream }, branch);
  const items: ContextMenuItem[] = [
    {
      ...menuItem(actions.checkout, () => onSwitchBranch(branch.name)),
      title: actions.checkout.reason ?? "Same as double-clicking the branch.",
      group: "branch",
    },
    { ...menuItem(actions.rename, () => onStartRename(branch.name)), group: "branch" },
  ];
  // Grouped (#645): the branch itself, merging, the remote, viewing and copying, then Delete.
  if (!branch.isCurrent) {
    items.push({ ...menuItem(actions.merge, () => onMergeBranch(branch.name)), group: "merge" });
    const rebase = rebaseOntoAction(blockers, currentBranchName(branches), { kind: "local", name: branch.name });
    if (rebase !== null) items.push({ ...menuItem(rebase, () => onRebaseOnto(rebase.onto)), group: "merge" });
    if (onCompareBranch !== undefined) {
      items.push({
        label: compareLabel(branches),
        onSelect: () => onCompareBranch(`refs/heads/${branch.name}`, branch.name),
        group: "merge",
      });
    }
  }
  if (actions.pushToUpstream !== null && upstream !== null) {
    const remoteName = upstreamPushRemote(upstream);
    items.push({ ...menuItem(actions.pushToUpstream, () => void onPushCurrentBranch(remoteName)), group: "remote" });
  }
  if (actions.setUpstream !== null) {
    items.push({ ...menuItem(actions.setUpstream, onOpenSetUpstream), group: "remote" });
  }
  if (actions.clearUpstream !== null) {
    items.push({ ...menuItem(actions.clearUpstream, onClearUpstream), group: "remote" });
  }
  items.push({ ...menuItem(actions.pushTo, () => onOpenPushDialog(branch.name)), group: "remote" });
  items.push(showInGraphItem(shownInGraph, onToggleShownInGraph));
  items.push({
    label: "Isolate branch",
    title: "Show only this branch in the commit graph",
    onSelect: () => onIsolateGraphBranch("local", branch.name),
    group: "view",
  });
  items.push(...showAllBranchesItems(graphFilter));
  items.push({ label: "Copy branch name", onSelect: () => onCopy(branch.name, "branch name"), group: "view" });
  const page = forge === null || branch.upstream == null ? null : upstreamBranchPage(forge.remotes, branch.upstream);
  if (forge !== null && page !== null) items.push(openBranchItem(forge, forgeName(page.web), page.url));
  const deleteItem = menuItem(actions.delete, () => onDelete(branch.name));
  items.push({
    ...deleteItem,
    ...(counting && !deleteItem.disabled ? { disabled: true, title: COUNTING_REASON } : {}),
    destructive: true,
    group: "delete",
  });
  return items;
}

/** "Open branch on …" (#1347): the branch's page on its remote's forge. */
function openBranchItem(forge: ForgeLinks, name: string, url: string): ContextMenuItem {
  return { label: `Open branch on ${name}`, onSelect: () => forge.open(url), group: "view" };
}

function remoteBranchLink(forge: ForgeLinks | null, remoteName: string, branchName: string): ContextMenuItem[] {
  const web = forge?.remotes.find((remote) => remote.name === remoteName)?.web;
  if (forge == null || web == null) return [];
  return [openBranchItem(forge, forgeName(web), branchUrl(web, branchName))];
}

/** The menu of a remote folder header. "Copy push URL" only when it differs from the fetch URL. */
export function remoteFolderMenuItems({
  remoteName,
  fetchUrl,
  pushUrl,
  branches,
  blockers,
  onFetch,
  onPushCurrentBranch,
  onEdit,
  onCredentials,
  onCopy,
  onRemove,
}: {
  remoteName: string;
  fetchUrl: string;
  /** `null`: pushes go to the fetch URL. */
  pushUrl: string | null;
  branches: BranchInfo[];
  blockers: OperationBlockers;
  onFetch: () => void;
  onPushCurrentBranch: () => void;
  onEdit: () => void;
  onCredentials: () => void;
  onCopy: CopyToClipboard;
  onRemove: () => void;
}): ContextMenuItem[] {
  const actions = remoteActions(blockers, remoteName, currentBranchName(branches));
  return [
    { ...menuItem(actions.fetch, onFetch), group: "sync" },
    { ...menuItem(actions.pushCurrentBranch, onPushCurrentBranch), group: "sync" },
    { ...menuItem(actions.edit, onEdit), group: "settings" },
    { ...menuItem(actions.credentials, onCredentials), group: "settings" },
    { label: "Copy fetch URL", onSelect: () => onCopy(fetchUrl, "fetch URL"), group: "copy" },
    ...(pushUrl !== null && pushUrl !== fetchUrl
      ? [{ label: "Copy push URL", onSelect: () => onCopy(pushUrl, "push URL"), group: "copy" }]
      : []),
    { ...menuItem(actions.remove, onRemove), destructive: true, group: "delete" },
  ];
}

/** The menu of a remote-tracking branch row. */
export function remoteBranchMenuItems({
  remoteName,
  branchName,
  branches,
  blockers,
  onCheckout,
  onSetUpstream,
  onRebaseOnto,
  onMergeBranch,
  onCompareBranch,
  onIsolateGraphBranch,
  shownInGraph,
  onToggleShownInGraph,
  graphFilter,
  onCopy,
  onOpenDeleteRemoteBranch,
  forge = null,
}: {
  remoteName: string;
  branchName: string;
  branches: BranchInfo[];
  blockers: OperationBlockers;
  onCheckout: () => void;
  onSetUpstream: (remoteName: string, remoteBranch: string) => Promise<void>;
  /** Opens the rebase planner onto `onto`, a full ref name (#619). */
  onRebaseOnto: (onto: string) => void;
  /** Opens the merge dialog for `target`, the remote-tracking ref's full name (#1393). */
  onMergeBranch?: (target: string) => void;
  onCompareBranch?: (refName: string, label: string) => void;
  onIsolateGraphBranch: (kind: "local" | "remote", name: string) => void;
  /** The graph shows the branch: "Show in graph" is checked (its swatch's action, #143). */
  shownInGraph: boolean;
  onToggleShownInGraph: () => void;
  graphFilter: GraphFilter;
  onCopy: CopyToClipboard;
  onOpenDeleteRemoteBranch: (remoteName: string, branchName: string) => void;
  /** The forge page links (#1347): "Open branch on …" when the remote is on a forge. */
  forge?: ForgeLinks | null;
}): ContextMenuItem[] {
  const current = currentBranchName(branches);
  const actions = remoteBranchActions(blockers, remoteName, branchName, current);
  const rebase = rebaseOntoAction(blockers, current, { kind: "remote", remoteName, branchName });
  // #1393: merged by its remote-tracking ref, as `git merge origin/x`.
  const merge = mergeRefAction(blockers, current, `${remoteName}/${branchName}`);
  return [
    { ...menuItem(actions.checkout, onCheckout), group: "branch" },
    { ...menuItem(actions.setAsUpstream, () => void onSetUpstream(remoteName, branchName)), group: "branch" },
    ...(onMergeBranch !== undefined
      ? [{ ...menuItem(merge, () => onMergeBranch(`refs/remotes/${remoteName}/${branchName}`)), group: "merge" }]
      : []),
    ...(rebase !== null ? [{ ...menuItem(rebase, () => onRebaseOnto(rebase.onto)), group: "merge" }] : []),
    ...(onCompareBranch !== undefined
      ? [
          {
            label: compareLabel(branches),
            onSelect: () => onCompareBranch(`refs/remotes/${remoteName}/${branchName}`, `${remoteName}/${branchName}`),
            group: "view",
          },
        ]
      : []),
    showInGraphItem(shownInGraph, onToggleShownInGraph),
    {
      label: "Isolate branch",
      title: "Show only this branch in the commit graph",
      onSelect: () => onIsolateGraphBranch("remote", `${remoteName}/${branchName}`),
      group: "view",
    },
    ...showAllBranchesItems(graphFilter),
    { label: "Copy branch name", onSelect: () => onCopy(`${remoteName}/${branchName}`, "branch name"), group: "view" },
    ...remoteBranchLink(forge, remoteName, branchName),
    {
      ...menuItem(actions.delete, () => onOpenDeleteRemoteBranch(remoteName, branchName)),
      destructive: true,
      group: "delete",
    },
  ];
}

/** The menu of the section header's "+" button. */
export function addMenuItems({
  hasGraphSelection,
  onOpenCreateBranchDraft,
  onOpenAddRemoteDraft,
  onShowAllGraphBranches,
  cleanUp,
  sortByDate,
}: {
  /** A local or a remote graph selection is saved: "Show all branches" has something to undo. */
  hasGraphSelection: boolean;
  onOpenCreateBranchDraft: (startPoint: string) => void;
  onOpenAddRemoteDraft: () => void;
  onShowAllGraphBranches: () => void;
  /** "Clean up branches…" (#1318), off with the reason while an operation runs. */
  cleanUp?: { blockedReason: string | null; onOpen: () => void };
  /** "Sort by most recent commit" (#1317), a checkbox item. */
  sortByDate?: { checked: boolean; onToggle: () => void };
}): ContextMenuItem[] {
  return [
    { label: "New branch…", onSelect: () => onOpenCreateBranchDraft("HEAD"), group: "new" },
    { ...menuItem(addRemoteAction(), onOpenAddRemoteDraft), group: "new" },
    ...(cleanUp === undefined
      ? []
      : [
          {
            ...menuItem(
              { label: "Clean up branches…", enabled: cleanUp.blockedReason === null, reason: cleanUp.blockedReason ?? undefined },
              cleanUp.onOpen,
            ),
            group: "clean",
          },
        ]),
    ...(sortByDate === undefined
      ? []
      : [{ label: "Sort by most recent commit", checked: sortByDate.checked, onSelect: sortByDate.onToggle, group: "view" }]),
    showAllBranchesItem({ active: hasGraphSelection, onShowAll: onShowAllGraphBranches }),
  ];
}

/**
 * The menu a branch drop opens (#744): its choices (`branchDropActions`), then Cancel, so a drop
 * that landed by mistake has an explicit way out besides Escape.
 */
export function branchDropMenuItems(
  drop: Extract<BranchDrop, { kind: "menu" }>,
  {
    onMergeBranch,
    onRebaseOnto,
  }: { onMergeBranch: (name: string) => void; onRebaseOnto: (onto: string) => void },
): ContextMenuItem[] {
  return [
    ...drop.items.map((item) => ({
      ...menuItem(item, () => (item.run.kind === "merge" ? onMergeBranch(item.run.name) : onRebaseOnto(item.run.onto))),
      group: "drop",
    })),
    { label: "Cancel", onSelect: () => {}, group: "cancel" },
  ];
}

/** The menu commits dropped on a branch open (#744): the cherry-pick, then Cancel. */
export function commitDropMenuItems(
  drop: Extract<CommitDrop, { kind: "menu" }>,
  onRun: (run: CommitDropRun) => void,
): ContextMenuItem[] {
  return [
    { ...menuItem(drop.item, () => onRun(drop.item.run)), group: "drop" },
    { label: "Cancel", onSelect: () => {}, group: "cancel" },
  ];
}
