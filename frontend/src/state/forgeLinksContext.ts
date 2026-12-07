import { createContext, useContext } from "react";
import type { RemoteInfo, RemoteWeb } from "../ipc/RepoClient";

/**
 * The forge page links of the workspace (#1347), for the commit, file, blame and branch menus deep
 * in the views. `null` (no provider, or no remote on a known forge): no link items.
 */
export interface ForgeLinks {
  /** The remotes, for a branch's page on its own remote. */
  remotes: readonly RemoteInfo[];
  /** The page commit, file and line links use (`linkWeb`). */
  web: RemoteWeb;
  /** The forge's name for the item labels (`forgeName`): "Open on GitHub". */
  name: string;
  /** Opens a link through the host's "open external" path. */
  open(url: string): void;
  /** Copies a link, with the workspace's copy toast ("Copied link to commit"). */
  copy(url: string, what: string): void;
}

export const ForgeLinksContext = createContext<ForgeLinks | null>(null);

export function useForgeLinks(): ForgeLinks | null {
  return useContext(ForgeLinksContext);
}
