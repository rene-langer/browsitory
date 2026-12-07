import type { RemoteInfo, RemoteWeb } from "../ipc/RepoClient";

/**
 * The forge page links (#1347) go to: the remote the current branch tracks, else `origin`, else
 * the first remote with a page (the remote issue links use, `issueForgeRepository`); `null` when
 * no remote is on a known forge.
 */
export function linkWeb(remotes: readonly RemoteInfo[], upstreamRemote: string | null): RemoteWeb | null {
  void remotes;
  void upstreamRemote;
  throw new Error("not implemented");
}

/** The forge's name for the menu items: "GitHub", "GitLab", "Bitbucket", "Codeberg", "Forgejo" or "Gitea". */
export function forgeName(web: RemoteWeb): string {
  void web;
  throw new Error("not implemented");
}

/** The commit's page. */
export function commitUrl(web: RemoteWeb, commitId: string): string {
  void web;
  void commitId;
  throw new Error("not implemented");
}

/** The file `path` as it is at `commitId` (a permalink). */
export function fileUrl(web: RemoteWeb, commitId: string, path: string): string {
  void web;
  void commitId;
  void path;
  throw new Error("not implemented");
}

/** Line `line` (1-based) of `path` at `commitId` (a permalink). */
export function lineUrl(web: RemoteWeb, commitId: string, path: string, line: number): string {
  void web;
  void commitId;
  void path;
  void line;
  throw new Error("not implemented");
}

/** The branch `branch` (its name on the remote). */
export function branchUrl(web: RemoteWeb, branch: string): string {
  void web;
  void branch;
  throw new Error("not implemented");
}

/**
 * The page of a local branch's upstream (`<remote>/<branch>`, as `BranchInfo.upstream` holds
 * it), on the remote whose name is the longest prefix; `null` when that remote has no page.
 */
export function upstreamBranchUrl(remotes: readonly RemoteInfo[], upstream: string): string | null {
  void remotes;
  void upstream;
  throw new Error("not implemented");
}
