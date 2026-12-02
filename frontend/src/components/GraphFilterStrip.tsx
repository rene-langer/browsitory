import { Filter } from "lucide-react";
import styles from "./GraphFilterStrip.module.css";

/**
 * What the strip says about a saved selection, `null` while every branch is shown: every local
 * branch, and every remote branch in the graph (`remoteInGraph`) a saved remote selection lists.
 */
function filterText(
  selection: { local: string[] | null; remote: string[] | null },
  remoteInGraph: readonly string[],
): string | null {
  if (selection.local === null) {
    const saved = selection.remote;
    const hidden = saved === null ? [] : remoteInGraph.filter((name) => !saved.includes(name));
    if (hidden.length === 0) return null;
    return hidden.length === 1 ? `Hiding ${hidden[0]}` : `Hiding ${hidden.length} remote branches`;
  }
  const shown = [...selection.local, ...(selection.remote ?? [])];
  if (shown.length === 0) return "No branches shown";
  if (shown.length === 1) return `Showing ${shown[0]} only`;
  return `Showing ${shown.length} selected branches`;
}

/**
 * The strip above the commit graph while it shows only some branches (#985): "Isolate branch" and
 * the sidebar's swatches are saved per repository, so without it a filtered graph looks like the
 * whole history. Shown while a local selection is saved (some local branch is hidden), or a remote
 * selection hides a remote branch the graph has (#1260); a remote selection otherwise only adds
 * commits.
 */
export function GraphFilterStrip({
  selection,
  remoteInGraph = [],
  onShowAll,
}: {
  /** The saved graph selection (`AppState.graphSelection`): `null` lists are "nothing saved". */
  selection: { local: string[] | null; remote: string[] | null };
  /** The remote branches whose tip is a loaded commit (`GraphCommit.remoteBranchRefs`). */
  remoteInGraph?: readonly string[];
  /** Forgets both selections: every branch again. */
  onShowAll: () => void;
}) {
  const text = filterText(selection, remoteInGraph);
  if (text === null) return null;
  return (
    <div className={styles.strip}>
      <Filter size={14} aria-hidden="true" className={styles.icon} />
      <span role="status" aria-label="Graph filter" className={styles.text} title={text}>
        {text}
      </span>
      <button type="button" className={styles.showAll} onClick={onShowAll}>
        Show all branches
      </button>
    </div>
  );
}
