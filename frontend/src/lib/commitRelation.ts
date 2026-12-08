import type { GraphCommit, UpstreamInfo } from "../ipc/RepoClient";

export function commitRelations(
  _commits: GraphCommit[],
  _headId: string | null,
  _upstream: UpstreamInfo | null,
): { onHead: Set<string>; unpushed: Set<string> | null } {
  return { onHead: new Set(), unpushed: null };
}
