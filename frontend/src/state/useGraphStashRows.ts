import type { GraphCommit, StashEntry } from "../ipc/RepoClient";
import type { GraphStashRows } from "../lib/graphStashRows";

export function useGraphStashRows(commits: GraphCommit[], _stashes: readonly StashEntry[]): GraphStashRows {
  return { commits, stashes: new Map() };
}
