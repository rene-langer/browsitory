import { useCallback } from "react";
import type { RepoClient, UndoOutcome } from "../ipc/RepoClient";
import type { AppState } from "./useAppState";
import type { AfterUndoStep } from "./useBranchActions";
import type { RunMutationWithOutcome } from "./useMutationRunner";

export interface UndoActions {
  /**
   * `expected`: the `undoId` of the step meant (#1490); the backend then restores nothing when
   * another step is the newest (`Superseded`).
   */
  undo(expected?: string): Promise<UndoOutcome | null>;
  redo(): Promise<UndoOutcome | null>;
  /** Forgets the undo and redo history and the refs that keep its snapshots (#1123). */
  clearHistory(): Promise<void>;
}

// Refusals arrive as resolved outcomes (they cross the VSCode transport as plain data); they are
// turned into the shared error banner here. Real failures reject and are prefixed after
// `runMutationWithOutcome` has stored them.
function refusalMessage(verb: "undo" | "redo", outcome: UndoOutcome): string | null {
  switch (outcome.kind) {
    case "RepositoryChanged":
      return `Can't ${verb} ${outcome.label}: the repository changed since. Use the reflog to recover.`;
    case "BranchHeld":
    case "FileNotSaved":
      return `Can't ${verb} ${outcome.label}: ${outcome.message}${outcome.message.endsWith(".") ? "" : "."}`;
    case "OperationInProgress":
      return "Finish or abort the merge or rebase first.";
    default:
      return null;
  }
}

export function useUndoActions(
  client: RepoClient,
  repoPath: string,
  runMutationWithOutcome: RunMutationWithOutcome,
  setState: (updater: (prev: AppState) => AppState) => void,
  // Runs after a step that didn't throw, before the refresh (#112).
  afterStep: AfterUndoStep,
): UndoActions {
  const step = useCallback(
    async (verb: "undo" | "redo", expected?: string): Promise<UndoOutcome | null> => {
      let outcome: UndoOutcome | null = null;
      const ok = await runMutationWithOutcome(async () => {
        const result =
          verb === "redo"
            ? await client.redo(repoPath)
            : expected === undefined
              ? await client.undo(repoPath)
              : await client.undo(repoPath, expected);
        outcome = result;
        await afterStep(verb, result);
      });
      if (!ok) {
        const prefix = verb === "undo" ? "Undo failed: " : "Redo failed: ";
        setState((prev) => ({ ...prev, error: prev.error === null ? null : `${prefix}${prev.error}` }));
        return null;
      }
      const message = outcome === null ? null : refusalMessage(verb, outcome);
      if (message !== null) setState((prev) => ({ ...prev, error: message }));
      return outcome;
    },
    [client, repoPath, runMutationWithOutcome, setState, afterStep],
  );
  const undo = useCallback((expected?: string) => step("undo", expected), [step]);
  const redo = useCallback(() => step("redo"), [step]);
  const clearHistory = useCallback(async () => {
    await runMutationWithOutcome(() => client.clearUndoHistory(repoPath));
  }, [client, repoPath, runMutationWithOutcome]);
  return { undo, redo, clearHistory };
}
