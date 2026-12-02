/**
 * Whether `selection` names every one of `branchNames`: the default graph, which callers
 * restore by clearing the saved selection rather than saving the names (#402). A saved list
 * would hide branches created later, and with one local branch walk first parents only.
 */
export function coversEveryBranch(selection: string[], branchNames: string[]): boolean {
  return branchNames.every((name) => selection.includes(name));
}

/**
 * The persisted graph branch selection after deleting `name`, or `null` when it needs no write.
 * An emptied selection becomes `remaining` (every local branch left, i.e. "show all") so
 * isolating a branch and then deleting it never leaves an empty graph (#97); the caller then
 * clears the selection (`coversEveryBranch`, #402).
 */
export function withoutBranch(selection: string[] | null, name: string, remaining: string[]): string[] | null {
  if (selection === null || !selection.includes(name)) return null;
  const next = selection.filter((candidate) => candidate !== name);
  return next.length > 0 ? next : remaining;
}

/** The selection after renaming `oldName`, or `null` when it needs no write. */
export function withRenamedBranch(selection: string[] | null, oldName: string, newName: string): string[] | null {
  if (selection === null || !selection.includes(oldName)) return null;
  return selection.map((candidate) => (candidate === oldName ? newName : candidate));
}

/** The local and remote (`<remote>/<branch>`) branches whose tip is one commit (#1260). */
export interface BranchesAtCommit {
  local: string[];
  remote: string[];
}

/** Every remote branch whose tip is one of `commits`, each once, in order. */
export function remoteBranchesAt(commits: readonly { remoteBranchRefs: string[] }[]): string[] {
  return Array.from(new Set(commits.flatMap((commit) => commit.remoteBranchRefs)));
}

/** The branches at `commit`'s tip. */
export function branchesAt(commit: { branchRefs: string[]; remoteBranchRefs: string[] }): BranchesAtCommit {
  return { local: [...commit.branchRefs], remote: [...commit.remoteBranchRefs] };
}

/**
 * The saved selection after "Hide branches at this commit" (#1260): `at`'s local branches out of
 * the shown ones (every one of `localBranches` while none is saved), `at`'s remote ones out of
 * the shown remote ones (those in the graph, `remoteInGraph`, while none is saved), as the
 * sidebar's swatches toggle them. A side `at` has no branch on stays as it is.
 */
export function hidingBranchesAt(
  saved: { local: string[] | null; remote: string[] | null },
  at: BranchesAtCommit,
  localBranches: string[],
  remoteInGraph: string[],
): { local: string[] | null; remote: string[] | null } {
  const local =
    at.local.length === 0 ? saved.local : (saved.local ?? localBranches).filter((name) => !at.local.includes(name));
  const remote =
    at.remote.length === 0 ? saved.remote : (saved.remote ?? remoteInGraph).filter((name) => !at.remote.includes(name));
  return { local, remote };
}

/**
 * The saved selection after "Show only branches at this commit" (#1260): `at`'s branches, as
 * "Isolate branch" saves one. Without a remote branch at the commit, a never-saved remote
 * selection stays unsaved (every remote badge shows) and a saved one is emptied, so no other
 * remote branch joins the walk.
 */
export function showingOnlyBranchesAt(
  saved: { local: string[] | null; remote: string[] | null },
  at: BranchesAtCommit,
): { local: string[] | null; remote: string[] | null } {
  const remote = at.remote.length > 0 ? at.remote : saved.remote === null ? null : [];
  return { local: at.local, remote };
}
