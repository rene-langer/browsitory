import type { Blame, BlameCommit } from "../ipc/RepoClient";

/**
 * A blamed line with its commit written out, as tests list them; `lineNumber` is its place.
 * `origLine` defaults to the line's place, `previous` to `null` (#1302).
 */
export interface BlameRow extends Omit<BlameCommit, "previous"> {
  lineNumber?: number;
  content: string;
  origLine?: number;
  previous?: BlameCommit["previous"];
}

/** The `Blame` of `rows` (#1158): each commit once, in the order the rows first name it. */
export function blameOf(rows: BlameRow[]): Blame {
  const commits: BlameCommit[] = [];
  const index = new Map<string, number>();
  const lines = rows.map(({ content, commitId, shortId, authorName, timestamp, origLine, previous }, i) => {
    let commit = index.get(commitId);
    if (commit === undefined) {
      commit = commits.length;
      index.set(commitId, commit);
      commits.push({ commitId, shortId, authorName, timestamp, previous: previous ?? null });
    }
    return { content, commit, origLine: origLine ?? i + 1 };
  });
  return { commits, lines };
}

/** The blame of an empty file. */
export const NO_BLAME: Blame = { commits: [], lines: [] };
