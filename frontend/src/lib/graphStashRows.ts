import type { GraphCommit, StashEntry } from "../ipc/RepoClient";

export interface GraphStashRows {
  commits: GraphCommit[];
  stashes: ReadonlyMap<string, StashEntry>;
}

export function withStashRows(commits: GraphCommit[], _stashes: readonly StashEntry[]): GraphStashRows {
  return { commits, stashes: new Map() };
}
