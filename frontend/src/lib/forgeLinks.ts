import type { RemoteInfo, RemoteWeb } from "../ipc/RepoClient";

/**
 * The forge page links (#1347) go to: the remote the current branch tracks, else `origin`, else
 * the first remote with a page (the remote issue links use, `issueForgeRepository`); `null` when
 * no remote is on a known forge.
 */
export function linkWeb(remotes: readonly RemoteInfo[], upstreamRemote: string | null): RemoteWeb | null {
  const withPage = remotes.filter((remote) => remote.web != null);
  const chosen =
    withPage.find((remote) => remote.name === upstreamRemote) ??
    withPage.find((remote) => remote.name === "origin") ??
    withPage[0];
  return chosen?.web ?? null;
}

/** The forge's name for the menu items: "GitHub", "GitLab", "Bitbucket", "Codeberg", "Forgejo" or "Gitea". */
export function forgeName(web: RemoteWeb): string {
  if (web.provider !== "Gitea") return web.provider;
  const host = hostOf(web.url);
  if (host === "codeberg.org") return "Codeberg";
  if (host.startsWith("forgejo.")) return "Forgejo";
  return "Gitea";
}

function hostOf(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return "";
  }
}

/** Whether `revision` is a full commit id (SHA-1 or SHA-256), which a permalink needs. */
export function isCommitId(revision: string): boolean {
  return /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(revision);
}

/** Each `/`-separated segment percent-encoded, the slashes kept. */
function encodePath(path: string): string {
  return path.split("/").map(encodeURIComponent).join("/");
}

/** The commit's page. */
export function commitUrl(web: RemoteWeb, commitId: string): string {
  switch (web.provider) {
    case "GitHub":
    case "Gitea":
      return `${web.url}/commit/${commitId}`;
    case "GitLab":
      return `${web.url}/-/commit/${commitId}`;
    case "Bitbucket":
      return `${web.url}/commits/${commitId}`;
  }
}

/** The file `path` as it is at `commitId` (a permalink). */
export function fileUrl(web: RemoteWeb, commitId: string, path: string): string {
  const file = encodePath(path);
  switch (web.provider) {
    case "GitHub":
      return `${web.url}/blob/${commitId}/${file}`;
    case "GitLab":
      return `${web.url}/-/blob/${commitId}/${file}`;
    case "Bitbucket":
      return `${web.url}/src/${commitId}/${file}`;
    case "Gitea":
      return `${web.url}/src/commit/${commitId}/${file}`;
  }
}

/** Line `line` (1-based) of `path` at `commitId` (a permalink). */
export function lineUrl(web: RemoteWeb, commitId: string, path: string, line: number): string {
  const anchor = web.provider === "Bitbucket" ? `#lines-${line}` : `#L${line}`;
  return `${fileUrl(web, commitId, path)}${anchor}`;
}

/** The branch `branch` (its name on the remote). */
export function branchUrl(web: RemoteWeb, branch: string): string {
  const name = encodePath(branch);
  switch (web.provider) {
    case "GitHub":
      return `${web.url}/tree/${name}`;
    case "GitLab":
      return `${web.url}/-/tree/${name}`;
    case "Bitbucket":
      return `${web.url}/branch/${name}`;
    case "Gitea":
      return `${web.url}/src/branch/${name}`;
  }
}

/**
 * The page of a local branch's upstream (`<remote>/<branch>`, as `BranchInfo.upstream` holds
 * it), on the remote whose name is the longest prefix; `null` when that remote has no page.
 */
export function upstreamBranchUrl(remotes: readonly RemoteInfo[], upstream: string): string | null {
  return upstreamBranchPage(remotes, upstream)?.url ?? null;
}

/** `upstreamBranchUrl` with the remote's page, for the forge's name. */
export function upstreamBranchPage(remotes: readonly RemoteInfo[], upstream: string): { web: RemoteWeb; url: string } | null {
  const remote = remotes
    .filter((candidate) => upstream.startsWith(`${candidate.name}/`))
    .reduce<RemoteInfo | null>((longest, candidate) => (longest === null || candidate.name.length > longest.name.length ? candidate : longest), null);
  if (remote?.web == null) return null;
  return { web: remote.web, url: branchUrl(remote.web, upstream.slice(remote.name.length + 1)) };
}
