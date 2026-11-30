import type { GraphOrder, GraphSelection } from "../ipc/RepoClient";
import { readGraphOrder } from "../lib/graphPreferences";

/**
 * The graph's saved branch selection (#498): `local` `null` = no filter saved (every local
 * branch), `remote` `null` = no remote selection saved (no remote branch walked, every remote
 * badge shown). The client takes a `GraphSelection` instead, where the remote list is never null.
 */
export interface SavedGraphSelection {
  local: string[] | null;
  remote: string[] | null;
}

/**
 * What the backend walks for a saved selection: a never-saved remote selection walks none.
 * `collapseMerges` (#617) adds `firstParent`, sent only when on; `order` (#1255, Preferences →
 * Graph unless given) adds itself unless it is the default, so the graph, Go to and search walk
 * the rows in the same order.
 */
export function toGraphSelection(
  saved: SavedGraphSelection,
  collapseMerges = false,
  order: GraphOrder = readGraphOrder(),
): GraphSelection {
  const selection: GraphSelection = { local: saved.local, remote: saved.remote ?? [] };
  if (collapseMerges) selection.firstParent = true;
  if (order !== "Default") selection.order = order;
  return selection;
}
