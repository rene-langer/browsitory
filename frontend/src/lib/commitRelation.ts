import type { GraphCommit, UpstreamInfo } from "../ipc/RepoClient";
import { LOCAL_REMOTE, upstreamName } from "./upstream";

/** The commits of `commits` reachable from `start` through the parents the graph holds. */
function reachable(byId: Map<string, GraphCommit>, start: string | null): Set<string> {
  const seen = new Set<string>();
  const stack = start === null ? [] : [start];
  while (stack.length > 0) {
    const id = stack.pop() as string;
    if (seen.has(id)) continue;
    const commit = byId.get(id);
    if (commit === undefined) continue;
    seen.add(id);
    stack.push(...commit.parentIds);
  }
  return seen;
}

/**
 * Which loaded commits the current branch has (`onHead`, for "Merge into …", #1393) and which of
 * those its upstream doesn't (`unpushed`, the `↑n` commits "Push up to here" offers, #1398),
 * from the graph's own parents. `unpushed` is `null` without an upstream or when the upstream's
 * tip isn't in the graph, so nothing is offered that can't be told. The graph loads newest first,
 * so every commit between HEAD and a loaded commit is loaded too.
 */
export function commitRelations(
  commits: GraphCommit[],
  headId: string | null,
  upstream: UpstreamInfo | null,
): { onHead: Set<string>; unpushed: Set<string> | null } {
  const byId = new Map(commits.map((commit) => [commit.id, commit]));
  const onHead = reachable(byId, headId);
  if (upstream === null) return { onHead, unpushed: null };
  const name = upstreamName(upstream);
  const local = upstream.remoteName === LOCAL_REMOTE;
  const tip = commits.find((commit) => (local ? commit.branchRefs : commit.remoteBranchRefs).includes(name));
  if (tip === undefined) return { onHead, unpushed: null };
  const pushed = reachable(byId, tip.id);
  return { onHead, unpushed: new Set([...onHead].filter((id) => !pushed.has(id))) };
}
