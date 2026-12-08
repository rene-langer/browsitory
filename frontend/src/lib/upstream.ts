import type { RemoteInfo, UpstreamInfo } from "../ipc/RepoClient";

export function upstreamName(upstream: UpstreamInfo): string {
  return `${upstream.remoteName}/${upstream.remoteBranch}`;
}

export function upstreamFetchRemote(upstream: UpstreamInfo | null, remotes: RemoteInfo[]): string | null {
  return upstream?.remoteName ?? remotes[0]?.name ?? null;
}
