// Per machine: UI preferences, not repository state, kept the way Sign off is (`signOff.ts`), so
// they work in both frontends without a config.toml entry.

/** What a commit takes besides the staged changes (#1349): `git commit -a` or `--allow-empty`. */
export type CommitMode = "all" | "empty";

const COMMIT_ALL_KEY = "commit-all-when-nothing-staged";
const recordOriginKey = (repoPath: string) => `record-origin:${repoPath}`;

type Listener = () => void;
const listeners = new Set<Listener>();

function notify(): void {
  for (const listener of listeners) listener();
}

/**
 * Preferences → Commit message → "Commit all when nothing is staged" (#1349): with nothing
 * staged, Commit stages every change to a tracked file first, as `git commit -a`. On until
 * turned off.
 */
export function readCommitAllWhenNothingStaged(): boolean {
  try {
    return localStorage.getItem(COMMIT_ALL_KEY) !== "off";
  } catch {
    return true;
  }
}

export function writeCommitAllWhenNothingStaged(on: boolean): void {
  try {
    if (on) localStorage.removeItem(COMMIT_ALL_KEY);
    else localStorage.setItem(COMMIT_ALL_KEY, "off");
  } catch {
    // Blocked storage: the choice lasts until the next read.
  }
  notify();
}

/**
 * Whether cherry-picks in `repoPath` record their origin, as `git cherry-pick -x` (#1350). Off
 * until turned on.
 */
export function readRecordOrigin(repoPath: string): boolean {
  try {
    return localStorage.getItem(recordOriginKey(repoPath)) === "on";
  } catch {
    return false;
  }
}

export function writeRecordOrigin(repoPath: string, on: boolean): void {
  try {
    if (on) localStorage.setItem(recordOriginKey(repoPath), "on");
    else localStorage.removeItem(recordOriginKey(repoPath));
  } catch {
    // Blocked storage: picks keep their message as it is.
  }
  notify();
}

/** Calls `listener` after either preference changed in this window. */
export function subscribeCommitOptions(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
