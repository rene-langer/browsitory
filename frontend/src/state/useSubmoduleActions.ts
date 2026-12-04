import { failedOperation } from "../lib/operationErrors";
import { useCallback } from "react";
import type { RepoClient } from "../ipc/RepoClient";
import type { RunMutation, RunMutationWithMessage } from "./useMutationRunner";

export interface SubmoduleActions {
  initSubmodule(path: string): Promise<void>;
  updateSubmodule(path: string, recursive: boolean): Promise<void>;
  /** Resolves to `null` once added, or to the failure the Add submodule dialog shows (#1258). */
  addSubmodule(url: string, path: string, branch: string | null): Promise<string | null>;
  syncSubmodules(recursive: boolean): Promise<void>;
  initAllSubmodules(recursive: boolean): Promise<void>;
  updateAllSubmodules(recursive: boolean): Promise<void>;
}

export function useSubmoduleActions(
  client: RepoClient,
  repoPath: string,
  runMutation: RunMutation,
  runMutationWithMessage: RunMutationWithMessage,
): SubmoduleActions {
  const initSubmodule = useCallback(
    (path: string) => runMutation(() => client.initSubmodule(repoPath, path), failedOperation.initSubmodule(path)),
    [client, runMutation, repoPath],
  );
  const updateSubmodule = useCallback(
    (path: string, recursive: boolean) =>
      runMutation(() => client.updateSubmodule(repoPath, path, recursive), failedOperation.updateSubmodule(path)),
    [client, runMutation, repoPath],
  );
  const addSubmodule = useCallback(
    (url: string, path: string, branch: string | null) =>
      runMutationWithMessage(() => client.addSubmodule(repoPath, url, path, branch), failedOperation.addSubmodule(path), {
        inDialog: true,
      }),
    [client, runMutationWithMessage, repoPath],
  );
  const syncSubmodules = useCallback(
    (recursive: boolean) =>
      runMutation(() => client.syncSubmodules(repoPath, recursive), failedOperation.syncSubmodules()),
    [client, runMutation, repoPath],
  );
  const initAllSubmodules = useCallback(
    (recursive: boolean) =>
      runMutation(() => client.initAllSubmodules(repoPath, recursive), failedOperation.initAllSubmodules()),
    [client, runMutation, repoPath],
  );
  const updateAllSubmodules = useCallback(
    (recursive: boolean) =>
      runMutation(() => client.updateAllSubmodules(repoPath, recursive), failedOperation.updateAllSubmodules()),
    [client, runMutation, repoPath],
  );

  return { initSubmodule, updateSubmodule, addSubmodule, syncSubmodules, initAllSubmodules, updateAllSubmodules };
}
