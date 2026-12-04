import { failedOperation } from "../lib/operationErrors";
import { useCallback } from "react";
import { errorKind, type RepoClient } from "../ipc/RepoClient";
import type { RunMutation, RunMutationWithMessage } from "./useMutationRunner";

/** How Add submodule ended, for its dialog and the workspace (#1258, #1287). */
export interface AddSubmoduleOutcome {
  /** The failure the dialog shows, `null` once added. */
  failure: string | null;
  /** The server asked for a credential none was typed or saved for: the dialog asks for one. */
  missingCredential: boolean;
  /** Added, but the typed token couldn't be saved. */
  credentialSaveFailed: boolean;
}

export interface SubmoduleActions {
  initSubmodule(path: string): Promise<void>;
  updateSubmodule(path: string, recursive: boolean): Promise<void>;
  /** `https` is the token typed in the dialog (#1287). */
  addSubmodule(
    url: string,
    path: string,
    branch: string | null,
    https: { username: string; token: string } | null,
  ): Promise<AddSubmoduleOutcome>;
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
    async (url: string, path: string, branch: string | null, https: { username: string; token: string } | null) => {
      let credentialSaveFailed = false;
      let missingCredential = false;
      const failure = await runMutationWithMessage(
        async () => {
          try {
            credentialSaveFailed = await client.addSubmodule(repoPath, url, path, branch, https);
          } catch (error) {
            missingCredential = errorKind(error) === "MissingCredential";
            throw error;
          }
        },
        failedOperation.addSubmodule(path),
        { inDialog: true },
      );
      return { failure, missingCredential, credentialSaveFailed };
    },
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
