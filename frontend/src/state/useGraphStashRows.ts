import { useMemo } from "react";
import type { GraphCommit, StashEntry } from "../ipc/RepoClient";
import { useShowGraphStashes } from "../lib/graphPreferences";
import { type GraphStashRows, withStashRows } from "../lib/graphStashRows";

const NO_STASHES: readonly StashEntry[] = [];

/**
 * The graph's rows with its stashes drawn in (#1254), unless Preferences → Graph hides them; the
 * same object while neither the rows nor the stashes change.
 */
export function useGraphStashRows(commits: GraphCommit[], stashes: readonly StashEntry[]): GraphStashRows {
  const show = useShowGraphStashes();
  return useMemo(() => withStashRows(commits, show ? stashes : NO_STASHES), [commits, stashes, show]);
}
