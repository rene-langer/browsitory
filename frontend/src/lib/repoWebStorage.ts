import type { RepoClient } from "../ipc/RepoClient";
import { RECORDED_MESSAGE_LIMIT } from "./commitMessageHistory";
import { RECENT_BRANCH_LIMIT } from "./recentBranches";
import { RECENT_SEARCH_LIMIT } from "./recentSearches";

// What the app keeps per repository in web storage, by key prefix (the repository path
// follows): recent searches (`recentSearches.ts`), recent commit messages
// (`commitMessageHistory.ts`), the commit message being written (`commitDraftStorage.ts`,
// #1143), the last branches switched to (`recentBranches.ts`), the Prune choice
// (`fetchPrune.ts`), Fetch automatically (`autoFetch.ts`) and the Tags panel's order
// (`tagSort.ts`, #1351). It goes when the repository leaves
// Recent repositories (#1096). A history (a JSON list, newest first) keeps at most `limit`.
const REPO_KEYS: readonly { prefix: string; limit?: number }[] = [
  { prefix: "commit-searches:", limit: RECENT_SEARCH_LIMIT },
  { prefix: "commit-messages:", limit: RECORDED_MESSAGE_LIMIT },
  { prefix: "commit-draft:" },
  { prefix: "recent-branches:", limit: RECENT_BRANCH_LIMIT },
  { prefix: "fetch-prune:" },
  { prefix: "auto-fetch:" },
  { prefix: "tag-order:" },
];
const REPO_KEY_PREFIXES = REPO_KEYS.map((key) => key.prefix);

// Set once the paths saved before #230 have moved to canonical ones.
const CANONICAL_MARKER = "repo-paths-canonical";

/** Removes everything web storage keeps for `repoPath`. */
export function forgetRepoWebStorage(repoPath: string): void {
  try {
    for (const prefix of REPO_KEY_PREFIXES) localStorage.removeItem(prefix + repoPath);
  } catch {
    // Blocked storage holds nothing to remove.
  }
}

/** Removes what web storage keeps for every repository but those in `keep`. */
export function forgetRepoWebStorageExcept(keep: Iterable<string>): void {
  const kept = new Set(keep);
  try {
    const gone: string[] = [];
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      const prefix = key === null ? undefined : REPO_KEY_PREFIXES.find((p) => key.startsWith(p));
      if (key !== null && prefix !== undefined && !kept.has(key.slice(prefix.length))) gone.push(key);
    }
    for (const key of gone) localStorage.removeItem(key);
  } catch {
    // Blocked storage holds nothing to remove.
  }
}

function asList(stored: string): unknown[] | null {
  try {
    const parsed: unknown = JSON.parse(stored);
    return Array.isArray(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

/**
 * Moves what web storage keeps for the spelling `from` to `to`, the path of the repository `from`
 * names (#230). `to`'s own choice or draft wins; a history gets `from`'s entries after its own,
 * without repeats, up to its limit.
 */
export function moveRepoWebStorage(from: string, to: string): void {
  if (from === to) return;
  try {
    for (const { prefix, limit } of REPO_KEYS) {
      const moved = localStorage.getItem(prefix + from);
      if (moved === null) continue;
      const own = localStorage.getItem(prefix + to);
      const ownList = own === null ? null : asList(own);
      const movedList = asList(moved);
      if (own === null) {
        localStorage.setItem(prefix + to, moved);
      } else if (limit !== undefined && ownList !== null && movedList !== null) {
        const seen = new Set(ownList.map((entry) => JSON.stringify(entry)));
        const added = movedList.filter((entry) => !seen.has(JSON.stringify(entry)));
        localStorage.setItem(prefix + to, JSON.stringify([...ownList, ...added].slice(0, limit)));
      }
      localStorage.removeItem(prefix + from);
    }
  } catch {
    // Blocked or full storage: what was kept stays where it was.
  }
}

/** Every repository path web storage keeps something for, sorted. */
function storedRepoPaths(): string[] {
  const paths = new Set<string>();
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    const prefix = key === null ? undefined : REPO_KEY_PREFIXES.find((p) => key.startsWith(p));
    if (key !== null && prefix !== undefined) paths.add(key.slice(prefix.length));
  }
  return [...paths].sort();
}

/**
 * Moves what web storage keeps under each saved spelling of a repository to the repository's
 * path (#230), once: earlier versions kept it under the path the user happened to open. Spellings
 * are moved in sorted order, so of two spellings' drafts the first one's is kept. A spelling that
 * no longer resolves stays as it is. Rejects, changing nothing and trying again next time, when
 * the paths can't be resolved.
 */
export async function canonicalizeRepoWebStorage(client: Pick<RepoClient, "canonicalRepoPaths">): Promise<void> {
  let paths: string[];
  try {
    if (localStorage.getItem(CANONICAL_MARKER) !== null) return;
    paths = storedRepoPaths();
  } catch {
    return;
  }
  if (paths.length > 0) {
    const canonical = await client.canonicalRepoPaths(paths);
    paths.forEach((path, i) => {
      const to = canonical[i];
      if (typeof to === "string" && to !== "") moveRepoWebStorage(path, to);
    });
  }
  try {
    localStorage.setItem(CANONICAL_MARKER, "1");
  } catch {
    // Blocked storage: nothing to move next time either.
  }
}
