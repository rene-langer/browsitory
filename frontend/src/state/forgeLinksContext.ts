import { createContext, useContext, useMemo } from "react";
import type { RemoteInfo, RemoteWeb } from "../ipc/RepoClient";
import { describeError } from "../lib/errorMessages";
import { forgeName, linkWeb } from "../lib/forgeLinks";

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

/**
 * The provider's value: `null` without a remote on a known forge. A link opens through
 * `openExternalUrl` (the host's "open external" path in both frontends); a failure is `onError`'s.
 */
export function useForgeLinksValue({
  remotes,
  upstreamRemote,
  openExternalUrl,
  copy,
  onError,
}: {
  remotes: readonly RemoteInfo[];
  upstreamRemote: string | null;
  openExternalUrl: (url: string) => Promise<void>;
  copy: (text: string, what: string) => void;
  onError: (message: string) => void;
}): ForgeLinks | null {
  return useMemo(() => {
    const web = linkWeb(remotes, upstreamRemote);
    if (web === null) return null;
    return {
      remotes,
      web,
      name: forgeName(web),
      open: (url: string) => {
        Promise.resolve()
          .then(() => openExternalUrl(url))
          .catch((error: unknown) => onError(`Couldn't open the link: ${describeError(error).message}`));
      },
      copy,
    };
  }, [remotes, upstreamRemote, openExternalUrl, copy, onError]);
}
