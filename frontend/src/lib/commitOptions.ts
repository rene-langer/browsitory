// Per machine: UI preferences, not repository state, kept the way Sign off is (`signOff.ts`), so
// they work in both frontends without a config.toml entry.

type Listener = () => void;
const listeners = new Set<Listener>();

/**
 * Preferences → Commit message → "Commit all when nothing is staged" (#1349): with nothing
 * staged, Commit stages every change to a tracked file first, as `git commit -a`. On until
 * turned off.
 */
export function readCommitAllWhenNothingStaged(): boolean {
  return true;
}

export function writeCommitAllWhenNothingStaged(_on: boolean): void {}

/**
 * Whether cherry-picks in `repoPath` record their origin, as `git cherry-pick -x` (#1350). Off
 * until turned on.
 */
export function readRecordOrigin(_repoPath: string): boolean {
  return false;
}

export function writeRecordOrigin(_repoPath: string, _on: boolean): void {}

/** Calls `listener` after either preference changed in this window. */
export function subscribeCommitOptions(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
