import type { UpstreamInfo } from "../ipc/RepoClient";

/** The remote Push sends `upstream.localBranch` to (git's `@{push}` remote, #1295). */
export function upstreamPushRemote(upstream: UpstreamInfo): string {
  return upstream.pushRemote ?? upstream.remoteName;
}

/**
 * Where the toolbar's Push goes: the upstream's push remote, else the remote
 * `push.autoSetupRemote` publishes the branch to (#1296), else `null` (the Push to… dialog).
 */
export function defaultPushRemote(upstream: UpstreamInfo | null, autoPushRemote: string | null | undefined): string | null {
  if (upstream !== null) return upstreamPushRemote(upstream);
  return autoPushRemote ?? null;
}

/**
 * The remote branch a push of `upstream.localBranch` to its push remote lands on, as the
 * backend's `push.default` rule resolved it (`UpstreamInfo.pushBranch`), or `null` when the user
 * must choose (the Push to… dialog). An upstream without `pushBranch` is read as
 * `push.default=simple`: only a same-named upstream is pushed to.
 */
export function upstreamPushBranch(upstream: UpstreamInfo): string | null {
  if (upstream.pushBranch !== undefined) return upstream.pushBranch;
  return upstream.remoteBranch === upstream.localBranch ? upstream.remoteBranch : null;
}

/**
 * Where "Push up to here" sends a commit of the current branch (#1398): the push remote and
 * `<remote>/<branch>` Push itself would use, with the upstream the unpushed commits are counted
 * against; `null` without an upstream, when Push would ask where, or for a local push remote
 * (`.`), which is no remote to push to.
 */
export function upstreamPushTarget(
  upstream: UpstreamInfo | null,
): { upstream: UpstreamInfo; pushRemote: string; pushTarget: string } | null {
  if (upstream === null) return null;
  const pushRemote = upstreamPushRemote(upstream);
  const branch = upstreamPushBranch(upstream);
  if (branch === null || pushRemote === ".") return null;
  return { upstream, pushRemote, pushTarget: `${pushRemote}/${branch}` };
}
