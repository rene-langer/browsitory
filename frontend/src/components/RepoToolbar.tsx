import type { ComponentProps } from "react";
import { GitBranch, PanelLeft, RefreshCw } from "lucide-react";
import type { UpstreamInfo } from "../ipc/RepoClient";
import { upstreamName } from "../lib/upstream";
import type { SplitViewLeftState } from "./primitives/SplitView";
import { ariaKeyShortcuts, shortcutLabel, withShortcutLabel } from "../lib/keybindings";
import { useKeymap } from "../lib/keymap";
import { NavigationButtons } from "./NavigationButtons";
import { SyncBar } from "./SyncBar";
import { UndoRedoButtons } from "./UndoRedoButtons";
import styles from "./RepoToolbar.module.css";


/**
 * The one repository toolbar above the sidebar, graph and diff (#637): the sidebar toggle (a
 * drawer in a narrow layout, #635), the current branch, which opens the branch switcher (#638),
 * Back/Forward, Fetch/Pull/Push with the ahead/behind counts, what is running (a transfer's
 * progress and Cancel, #659), Stash (with Apply patch… in its menu, #649, #1006), Undo/Redo and
 * Refresh.
 */
export function RepoToolbar({
  sidebar,
  branch,
  navigation,
  sync,
  undo,
  applyPatch,
  onRefresh,
}: {
  /** `onToggle` gets the button, for the drawer to return focus to. */
  sidebar: { state: SplitViewLeftState; controls: string; onToggle: (button: HTMLElement) => void };
  branch: {
    current: string | null;
    detachedAt: string | null;
    /** The branch a paused rebase rebases (#995): named instead of the detached HEAD. */
    rebasing?: string | null;
    /** The branch of a repository with no commits yet (#983). */
    unbornBranch?: string | null;
    upstream: UpstreamInfo | null;
    onOpenSwitcher: () => void;
  };
  navigation: ComponentProps<typeof NavigationButtons>;
  /** Includes `activity`, the running transfer or action (#659, #660). */
  sync: Omit<ComponentProps<typeof SyncBar>, "leading" | "trailing" | "ariaLabel" | "pane" | "applyPatch">;
  undo: ComponentProps<typeof UndoRedoButtons>;
  /** "Apply patch…" (#649), disabled with `disabledReason` while repository actions can't run. */
  applyPatch: { disabledReason: string | null; onApplyPatch: () => void; onApplyPatchFromClipboard?: () => void };
  onRefresh: () => void;
}) {
  useKeymap();
  const sidebarShown = sidebar.state !== "collapsed";
  return (
    <SyncBar
      {...sync}
      // A paused rebase's detached HEAD is the rebase's, which the branch chip names (#995).
      detachedAt={branch.rebasing == null ? sync.detachedAt : null}
      ariaLabel="Repository"
      pane
      applyPatch={{
        reason: applyPatch.disabledReason,
        onApplyPatch: applyPatch.onApplyPatch,
        onApplyPatchFromClipboard: applyPatch.onApplyPatchFromClipboard,
      }}
      leading={
        <>
          <button
            type="button"
            className={styles.iconButton}
            aria-label="Sidebar"
            aria-expanded={sidebarShown}
            aria-controls={sidebar.controls}
            title={withShortcutLabel(`${sidebarShown ? "Hide" : "Show"} the sidebar`, shortcutLabel("toggle-sidebar"))}
            aria-keyshortcuts={ariaKeyShortcuts("toggle-sidebar") || undefined}
            onClick={(event) => sidebar.onToggle(event.currentTarget)}
          >
            <PanelLeft size={16} aria-hidden="true" />
          </button>
          <BranchChip {...branch} />
          <NavigationButtons {...navigation} />
        </>
      }
      trailing={
        <>
          <UndoRedoButtons {...undo} />
          <button
            type="button"
            className={styles.iconButton}
            aria-label="Refresh"
            title={withShortcutLabel("Refresh", shortcutLabel("refresh"))}
            aria-keyshortcuts={ariaKeyShortcuts("refresh") || undefined}
            onClick={onRefresh}
          >
            <RefreshCw size={14} aria-hidden="true" />
          </button>
        </>
      }
    />
  );
}

/** "main → origin/main": the current branch and its upstream; a click opens "Switch branch…". */
function BranchChip({
  current,
  detachedAt,
  rebasing = null,
  unbornBranch = null,
  upstream,
  onOpenSwitcher,
}: {
  current: string | null;
  detachedAt: string | null;
  rebasing?: string | null;
  unbornBranch?: string | null;
  upstream: UpstreamInfo | null;
  onOpenSwitcher: () => void;
}) {
  const name =
    rebasing !== null
      ? `Rebasing ${rebasing}`
      : (current ??
        (detachedAt !== null
          ? `detached at ${detachedAt}`
          : unbornBranch !== null
            ? `${unbornBranch} (no commits yet)`
            : "no branch"));
  const tracking = current !== null && upstream !== null ? upstreamName(upstream) : null;
  // Named by its text, the visible part included as shown (#1458): "Current branch main,
  // tracking origin/main. Switch branch…".
  return (
    <button type="button" className={styles.branchChip} title="Switch branch, or create one" onClick={onOpenSwitcher}>
      <GitBranch size={14} aria-hidden="true" />
      <span className={styles.srOnly}>Current branch</span>{" "}
      <span className={styles.branchName}>{name}</span>
      {tracking !== null && (
        <>
          <span className={styles.srOnly}>, tracking</span>{" "}
          <span className={styles.tracking}>
            <span aria-hidden="true">→ </span>
            {tracking}
          </span>
        </>
      )}
      <span className={styles.srOnly}>. Switch branch…</span>
    </button>
  );
}
