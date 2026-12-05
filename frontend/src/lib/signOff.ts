// Per repo, per machine: a UI preference, not repository state, kept the way the per-repo Prune
// choice is (`fetchPrune.ts`), so it works in both frontends.
const storageKey = (repoPath: string) => `sign-off:${repoPath}`;

/**
 * Whether commits and amends in `repoPath` get the committer's `Signed-off-by` trailer, as
 * `git commit -s` adds it (#1299). Off until turned on.
 */
export function readSignOff(repoPath: string): boolean {
  try {
    return localStorage.getItem(storageKey(repoPath)) === "on";
  } catch {
    return false;
  }
}

export function writeSignOff(repoPath: string, on: boolean): void {
  try {
    if (on) localStorage.setItem(storageKey(repoPath), "on");
    else localStorage.removeItem(storageKey(repoPath));
  } catch {
    // Blocked storage: the choice lasts until the box remounts.
  }
}
