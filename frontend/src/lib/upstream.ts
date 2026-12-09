import type { RemoteInfo, UpstreamInfo } from "../ipc/RepoClient";

/** `branch.<name>.remote = .`: the upstream is a local branch, not a remote's (#1412). */
export const LOCAL_REMOTE = ".";

/**
 * The upstream as git names it (`%(upstream:short)`, `git branch -vv`, #1412): its tracking ref's
 * short name (`main` for a local upstream, `mirror/feature` when the remote's fetch refspec stores
 * it there), else `<remote>/<branch>`, or the branch alone for a local upstream.
 */
export function upstreamName(upstream: UpstreamInfo): string {
  if (upstream.trackingName != null) return upstream.trackingName;
  if (upstream.remoteName === LOCAL_REMOTE) return upstream.remoteBranch;
  return `${upstream.remoteName}/${upstream.remoteBranch}`;
}

/**
 * The remote the toolbar's Fetch fetches: the upstream's, else the first remote. A local upstream
 * has no remote to fetch (`git fetch` there fetches the repository itself, changing no ref), so
 * the first remote it is (#1412).
 */
export function upstreamFetchRemote(upstream: UpstreamInfo | null, remotes: RemoteInfo[]): string | null {
  if (upstream !== null && upstream.remoteName !== LOCAL_REMOTE) return upstream.remoteName;
  return remotes[0]?.name ?? null;
}

/** The upstream's remote, `null` for a local upstream (or none): for forge links and the like. */
export function upstreamRemoteName(upstream: UpstreamInfo | null): string | null {
  return upstream === null || upstream.remoteName === LOCAL_REMOTE ? null : upstream.remoteName;
}
