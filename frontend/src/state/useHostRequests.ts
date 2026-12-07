import { useEffect, useRef } from "react";
import type { HostRequest, RepoClient } from "../ipc/RepoClient";
import { applyHostKeybindings } from "../lib/keymap";
import {
  requestBlame,
  requestChanges,
  requestCommit,
  requestFolderHistory,
  requestHistory,
  requestWorkspace,
} from "../lib/workspaceRequests";

/**
 * Carries out the VSCode extension host's requests (#677, #678, #679, #759): opening repositories
 * as tabs, a file's or lines' history, its blame (#1322), a folder's history or a working tree
 * file (#1353) or a commit in a repository's tab, global
 * shortcuts VSCode took first, and the keys VSCode runs them with (#900). The desktop app sends
 * only the repositories a launch names (#1316).
 * Subscribes once `ready` (the restored tabs are open), so a request's tab isn't replaced by the
 * restore; the host (or the desktop app) holds its requests until then. `openRepoTab` resolves to the repository's
 * path, which names its tab (#230), or `null` when it didn't open.
 */
export function useHostRequests(
  client: RepoClient,
  ready: boolean,
  openRepoTab: (path: string) => Promise<string | null>,
): void {
  const openRef = useRef(openRepoTab);
  useEffect(() => {
    openRef.current = openRepoTab;
  });

  useEffect(() => {
    if (!ready) return;
    // One request after the other: each opens tabs the next may switch away from.
    let queue: Promise<unknown> = Promise.resolve();
    const handle = async (request: HostRequest) => {
      const open = openRef.current;
      switch (request.kind) {
        case "openRepositories":
          // The first one ends up active.
          for (const path of [...request.paths].reverse()) await open(path);
          return;
        // VSCode spells the folder its own way (a lower-case drive letter on Windows): the
        // request is for the tab of the path the open answers (#230).
        case "showHistory": {
          const repoPath = await open(request.repoPath);
          if (repoPath !== null) requestHistory({ repoPath, path: request.path, lines: request.lines });
          return;
        }
        case "showBlame": {
          const repoPath = await open(request.repoPath);
          if (repoPath !== null) requestBlame({ repoPath, path: request.path, line: request.line });
          return;
        }
        case "showFolderHistory": {
          const repoPath = await open(request.repoPath);
          if (repoPath !== null) requestFolderHistory({ repoPath, path: request.path });
          return;
        }
        case "showChanges": {
          const repoPath = await open(request.repoPath);
          if (repoPath !== null) requestChanges({ repoPath, path: request.path, staged: request.staged });
          return;
        }
        case "showCommit": {
          const repoPath = await open(request.repoPath);
          if (repoPath !== null) requestCommit({ repoPath, commitId: request.commitId });
          return;
        }
        case "shortcut":
          requestWorkspace({ kind: "shortcut", id: request.id, index: request.index });
          return;
        case "keybindings":
          applyHostKeybindings(request.keys);
          return;
      }
    };
    return client.subscribeHostRequests((request) => {
      queue = queue.then(() => handle(request)).catch(() => {});
    });
  }, [client, ready]);
}
