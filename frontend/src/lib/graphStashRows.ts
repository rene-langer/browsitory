import type { GraphCommit, StashEntry } from "../ipc/RepoClient";

/** The graph's rows with its stashes drawn in (#1254). */
export interface GraphStashRows {
  /** The rows, each stash right above the commit it was made from. */
  commits: GraphCommit[];
  /** The rows of `commits` that are stashes, by their commit id. */
  stashes: ReadonlyMap<string, StashEntry>;
}

const NO_STASHES: ReadonlyMap<string, StashEntry> = new Map();

/**
 * `commits` with a row for each stash whose base commit is one of them (#1254): right above that
 * commit (several stashes of one commit newest first), the stash's only parent that commit, so
 * the list stays children-before-parents and the lanes draw it beside the commit. A stash whose
 * commit isn't loaded yet, or not shown (another branch's, an isolated or hidden one), has no row;
 * one past the loaded rows gets its row with the page that brings its commit. The stash's own
 * commits never become rows: the graph's walk leaves them out, and a stash commit that is a row
 * already (a branch points at it) stays that row. `commits` itself when no stash has a row.
 */
export function withStashRows(commits: GraphCommit[], stashes: readonly StashEntry[]): GraphStashRows {
  if (stashes.length === 0) return { commits, stashes: NO_STASHES };
  const listed = new Set(commits.map((commit) => commit.id));
  const byBase = new Map<string, StashEntry[]>();
  for (const stash of stashes) {
    const base = stash.baseId;
    if (base == null || !listed.has(base) || listed.has(stash.commitId)) continue;
    const onBase = byBase.get(base);
    if (onBase === undefined) byBase.set(base, [stash]);
    else onBase.push(stash);
  }
  if (byBase.size === 0) return { commits, stashes: NO_STASHES };
  const rows: GraphCommit[] = [];
  const shown = new Map<string, StashEntry>();
  for (const commit of commits) {
    for (const stash of byBase.get(commit.id) ?? []) {
      rows.push(stashRow(stash, commit.id));
      shown.set(stash.commitId, stash);
    }
    rows.push(commit);
  }
  return { commits: rows, stashes: shown };
}

function stashRow(stash: StashEntry, baseId: string): GraphCommit {
  return {
    id: stash.commitId,
    shortId: stash.commitId.slice(0, 7),
    summary: stash.message,
    authorName: "",
    authorEmail: "",
    timestamp: stash.timestamp,
    authorTimestamp: stash.timestamp,
    parentIds: [baseId],
    branchRefs: [],
    remoteBranchRefs: [],
    tags: [],
  };
}
