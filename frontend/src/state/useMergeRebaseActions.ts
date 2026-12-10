import { useCallback, useRef } from "react";
import {
  errorKind,
  type BatchResolution,
  type EditRest,
  type RebaseAbort,
  type ConflictSide,
  type FastForwardMode,
  type FileConflictChoice,
  type MarkResolvedOutcome,
  type MergeOptions,
  type MergeOutcome,
  type MergePreview,
  type PullStrategy,
  type RebasePlanEntry,
  type RebaseStepResult,
  type RepoClient,
} from "../ipc/RepoClient";
import {
  buildHistoryEditPlan,
  HISTORY_CHANGED,
  historyEditDoneMessage,
  squashMessage,
  type HistoryEdit,
  type HistoryEditRequest,
} from "../lib/historyEdits";
import { logFailure } from "../lib/logger";
import type { RebaseRequest } from "../lib/hookFailure";
import { failedOperation, FailureWithNextStep, hookNextStep } from "../lib/operationErrors";
import { shortRefName } from "../lib/shortRefName";
import type { PresetAction } from "../lib/rebaseSelection";
import type { AppState } from "./useAppState";
import type { RunMutation } from "./useMutationRunner";
import { withoutDialog } from "./workspaceDialog";

export interface MergeRebaseActions {
  /** The dialog's preselection: remembered per repo, else from `merge.ff`. */
  getMergeOptions(): Promise<MergeOptions>;
  /** What merging `branchName` into the current branch would do (#1346). */
  getMergePreview(branchName: string): Promise<MergePreview>;
  /**
   * Remembers `options` for this repo, closes the merge dialog (`dialog` kind "merge") and merges
   * `branchName` with them, recording the outcome in `state.mergeOutcome` for the toast.
   */
  mergeBranch(branchName: string, options: MergeOptions): Promise<void>;
  /**
   * A pull's merge, no dialog: "Pull has diverged → Merge" allows a fast-forward (the default);
   * a pull git config wants as a merge commit passes `Never`, or `Only` when a remembered rebase
   * or fast-forward-only strategy fast-forwards it instead (#740).
   */
  mergePull(upstreamRef: string, fastForward?: FastForwardMode): Promise<MergeOutcome | null>;
  /**
   * "Pull has diverged → Rebase" (#652): the rebase `git pull --rebase` runs onto the upstream
   * ref (#1326: both sides of a local merge replayed, the merge dropped), without the planner. A
   * conflict pauses it as any rebase. With `keepMerges` (`pull.rebase=merges`) the merges are
   * kept, and a conflict refuses the pull instead.
   */
  rebasePull(upstreamRef: string, keepMerges?: boolean, noVerify?: boolean): Promise<RebaseStepResult | null>;
  /** The remembered pull strategy, else the git config's, else `null` (ask). */
  getPullStrategy(): Promise<PullStrategy | null>;
  /** Remembers `strategy` for this repository; a failure is logged, never thrown. */
  setPullStrategy(strategy: PullStrategy): Promise<void>;
  resolveConflict(path: string, resolvedContent: string): Promise<void>;
  resolveAddDeleteConflict(path: string, choice: FileConflictChoice): Promise<void>;
  /** Takes one side's whole file for a conflicted path (any conflict shape). */
  resolveWholeFile(path: string, side: ConflictSide): Promise<void>;
  /**
   * Stages a conflicted file as resolved. Without `force` a file that still has conflict markers
   * is left alone ("MarkersRemain"). `null` means it failed; the error is in `state.error`.
   */
  markResolved(path: string, force: boolean): Promise<MarkResolvedOutcome | null>;
  /** "Forget recorded resolution" (#1420): `git rerere forget <path>`. */
  forgetResolution(path: string): Promise<void>;
  /**
   * Takes one side's whole file for each of `paths` (#1395): the files left out (a symbolic link
   * or submodule conflict), or `null` when it failed (the error is in `state.error`).
   */
  resolveWholeFiles(paths: string[], side: ConflictSide): Promise<BatchResolution | null>;
  /**
   * Stages conflicted files as resolved (#1395): the ones left alone because they still hold
   * conflict markers (none with `force`), or `null` when it failed.
   */
  markResolvedPaths(paths: string[], force: boolean): Promise<string[] | null>;
  abortMerge(): Promise<void>;
  openRebasePlanner(commitId: string): void;
  openRebaseSelection(onto: string, preset: ReadonlyMap<string, PresetAction>): void;
  closeRebasePlanner(): void;
  /**
   * A refusing `pre-rebase` hook (here and in the other rebases) opens the hook dialog with a
   * "Rebase without hooks" retry, which passes `noVerify` (#1360).
   */
  startRebase(onto: string, plan: RebasePlanEntry[], noVerify?: boolean): Promise<void>;
  /**
   * Runs a one-click history edit of `commitId` (#442) as a one-step rebase from `onto` (see
   * `historyEditChecks`): the plan is `commitsSince(onto)` with that one change. Resolves the
   * step result (`Done`, or a pause), or `null` when it failed (the error is in `state.error`).
   */
  editHistory(
    commitId: string,
    onto: string,
    request: HistoryEditRequest,
    noVerify?: boolean,
  ): Promise<RebaseStepResult | null>;
  /**
   * Folds the staged changes into `commitId` (#883); toasts when done, a pause shows in the
   * rebase panel. Resolves `null` when it failed (the error is in `state.error`).
   */
  foldStaged(commitId: string, noVerify?: boolean): Promise<RebaseStepResult | null>;
  /**
   * Continues the paused rebase. At an edit stop, an edited message (`setRebaseEditMessage`) is
   * sent along once, as the recommitted commit's message (#882). Changes not staged there open
   * the rest dialog (`state.editRest`) instead; Continue again with `rest` says what to do with
   * them (#884).
   */
  rebaseContinue(rest?: EditRest): Promise<RebaseStepResult | null>;
  /** Closes the rest dialog without continuing (#884). */
  closeEditRest(): void;
  /**
   * Split a commit (#884): commits what is staged at the edit stop as a part, under `message`.
   * Resolves `false` when it failed (the error is in `state.error`).
   */
  rebaseCommitPart(message: string): Promise<boolean>;
  /**
   * The message the commit dock's edit stop holds for the recommit, or `null` when it is the
   * commit's own (unchanged): what the next Continue sends (#882).
   */
  setRebaseEditMessage(message: string | null): void;
  /** The abort's outcome, or `null` when it failed (the error is in `state.error`). */
  abortRebase(): Promise<RebaseAbort | null>;
}

export function useMergeRebaseActions(
  client: RepoClient,
  repoPath: string,
  runMutation: RunMutation,
  setState: (updater: (prev: AppState) => AppState) => void,
): MergeRebaseActions {
  const getMergeOptions = useCallback(() => client.getMergeOptions(repoPath), [client, repoPath]);
  const getMergePreview = useCallback(
    (branchName: string) => client.getMergePreview(repoPath, branchName),
    [client, repoPath],
  );
  const runMerge = useCallback(
    async (branchName: string, options: MergeOptions): Promise<MergeOutcome | null> => {
      let merged: MergeOutcome | null = null;
      await runMutation(async () => {
        setState((prev) => ({ ...prev, dialog: withoutDialog(prev.dialog, "merge"), mergeOutcome: null }));
        const outcome: MergeOutcome = await client.mergeBranch(repoPath, branchName, options);
        merged = outcome;
        setState((prev) => ({ ...prev, mergeOutcome: { branchName, outcome } }));
      }, failedOperation.merge(branchName));
      return merged;
    },
    [client, runMutation, repoPath, setState],
  );
  const mergeBranch = useCallback(
    async (branchName: string, options: MergeOptions): Promise<void> => {
      // Remembered before merging, so a merge that fails still keeps the choice. Failing to
      // remember must not block the merge itself.
      try {
        await client.setMergeOptions(repoPath, options);
      } catch (error) {
        logFailure("Remembering merge options failed", error);
      }
      await runMerge(branchName, options);
    },
    [client, repoPath, runMerge],
  );
  // Named as `git pull` names it: "Merge branch 'x' of <url>" (#1401).
  const mergePull = useCallback(
    (upstreamRef: string, fastForward: FastForwardMode = "Allow") =>
      runMerge(upstreamRef, { fastForward, squash: false, pull: true }),
    [runMerge],
  );
  // A refusing `pre-rebase` (#1360): the hook dialog, with `request` to retry without hooks.
  const refusedByHook = useCallback(
    (error: unknown, request: RebaseRequest): never => {
      if (errorKind(error) !== "HookFailed") throw error;
      const output = error instanceof Error ? error.message : String(error);
      setState((prev) => ({
        ...prev,
        hookFailure: { hook: "pre-rebase", output, retry: { kind: "rebase", request }, dialogOpen: true },
      }));
      throw new FailureWithNextStep("The pre-rebase hook refused the rebase.", hookNextStep("rebase again"));
    },
    [setState],
  );
  const rebasePull = useCallback(
    async (upstreamRef: string, keepMerges = false, noVerify = false): Promise<RebaseStepResult | null> => {
      let result: RebaseStepResult | null = null;
      await runMutation(async () => {
        setState((prev) => ({ ...prev, historyEditOutcome: null }));
        const request: RebaseRequest = { kind: "pull", upstreamRef, keepMerges };
        const step = await (noVerify
          ? client.pullRebase(repoPath, upstreamRef, keepMerges, true)
          : client.pullRebase(repoPath, upstreamRef, keepMerges)
        ).catch((error: unknown) => refusedByHook(error, request));
        result = step;
        // A pause shows in the rebase progress panel instead.
        if (step.kind === "Done") {
          const message = `Rebased onto ${shortRefName(upstreamRef)}`;
          setState((prev) => ({ ...prev, historyEditOutcome: { message } }));
        }
      }, failedOperation.rebaseOnto(upstreamRef));
      return result;
    },
    [client, runMutation, repoPath, setState, refusedByHook],
  );
  const getPullStrategy = useCallback(() => client.getPullStrategy(repoPath), [client, repoPath]);
  const setPullStrategy = useCallback(
    async (strategy: PullStrategy): Promise<void> => {
      try {
        await client.setPullStrategy(repoPath, strategy);
      } catch (error) {
        logFailure("Remembering the pull strategy failed", error);
      }
    },
    [client, repoPath],
  );
  const resolveConflict = useCallback(
    (path: string, resolvedContent: string) =>
      runMutation(() => client.resolveConflict(repoPath, path, resolvedContent), failedOperation.resolveConflict(path)),
    [client, runMutation, repoPath],
  );
  const resolveAddDeleteConflict = useCallback(
    (path: string, choice: FileConflictChoice) =>
      runMutation(() => client.resolveAddDeleteConflict(repoPath, path, choice), failedOperation.resolveConflict(path)),
    [client, runMutation, repoPath],
  );
  const resolveWholeFile = useCallback(
    (path: string, side: ConflictSide) =>
      runMutation(() => client.resolveWholeFile(repoPath, path, side), failedOperation.resolveConflict(path)),
    [client, runMutation, repoPath],
  );
  const markResolved = useCallback(
    async (path: string, force: boolean): Promise<MarkResolvedOutcome | null> => {
      let outcome: MarkResolvedOutcome | null = null;
      await runMutation(async () => {
        outcome = await client.markResolved(repoPath, path, force);
      }, failedOperation.markResolved(path));
      return outcome;
    },
    [client, runMutation, repoPath],
  );
  const forgetResolution = useCallback(
    (path: string) => runMutation(() => client.forgetResolution(repoPath, path), failedOperation.forgetResolution(path)),
    [client, runMutation, repoPath],
  );
  const resolveWholeFiles = useCallback(
    async (paths: string[], side: ConflictSide): Promise<BatchResolution | null> => {
      let resolution: BatchResolution | null = null;
      await runMutation(async () => {
        resolution = await client.resolveWholeFiles(repoPath, paths, side);
      }, failedOperation.resolveConflicts(paths));
      return resolution;
    },
    [client, runMutation, repoPath],
  );
  const markResolvedPaths = useCallback(
    async (paths: string[], force: boolean): Promise<string[] | null> => {
      let remaining: string[] | null = null;
      await runMutation(async () => {
        remaining = await client.markResolvedPaths(repoPath, paths, force);
      }, failedOperation.markResolvedPaths(paths));
      return remaining;
    },
    [client, runMutation, repoPath],
  );
  const abortMerge = useCallback(
    () => runMutation(() => client.abortMerge(repoPath), failedOperation.abortMerge()),
    [client, runMutation, repoPath],
  );

  const openRebasePlanner = useCallback(
    (commitId: string) => {
      setState((prev) => ({ ...prev, rebaseOnto: commitId, rebasePreset: null }));
    },
    [setState],
  );
  const openRebaseSelection = useCallback(
    (onto: string, preset: ReadonlyMap<string, PresetAction>) => {
      setState((prev) => ({ ...prev, rebaseOnto: onto, rebasePreset: preset }));
    },
    [setState],
  );
  const closeRebasePlanner = useCallback(() => {
    setState((prev) => ({ ...prev, rebaseOnto: null, rebasePreset: null }));
  }, [setState]);

  const startRebase = useCallback(
    (onto: string, plan: RebasePlanEntry[], noVerify = false): Promise<void> =>
      runMutation(async () => {
        const request: RebaseRequest = { kind: "start", onto, plan };
        const result: RebaseStepResult = await (noVerify
          ? client.startRebase(repoPath, onto, plan, undefined, true)
          : client.startRebase(repoPath, onto, plan)
        ).catch((error: unknown) => refusedByHook(error, request));
        void result;
        setState((prev) => ({ ...prev, rebaseOnto: null, rebasePreset: null }));
      }, failedOperation.rebaseOnto(onto)),
    [client, runMutation, repoPath, setState, refusedByHook],
  );
  const editHistory = useCallback(
    async (commitId: string, onto: string, request: HistoryEditRequest, noVerify = false): Promise<RebaseStepResult | null> => {
      let result: RebaseStepResult | null = null;
      setState((prev) => ({ ...prev, historyEditOutcome: null }));
      await runMutation(async () => {
        const span = await client.commitsSince(repoPath, onto);
        let edit: HistoryEdit;
        if (request.kind === "Squash") {
          // The parent is the span's first commit; `buildHistoryEditPlan` checks the rest.
          if (span[1]?.id !== commitId) throw new FailureWithNextStep(HISTORY_CHANGED, null);
          const [parentMessage, message] = await Promise.all([
            client.getCommitMessage(repoPath, span[0].id),
            client.getCommitMessage(repoPath, commitId),
          ]);
          edit = { kind: "Squash", combinedMessage: squashMessage(parentMessage, message) };
        } else {
          edit = request;
        }
        const plan = buildHistoryEditPlan(edit, commitId, span);
        const target = { kind: request.kind, commitId };
        const retry: RebaseRequest = { kind: "historyEdit", commitId, onto, edit: request };
        const step = await (noVerify
          ? client.startRebase(repoPath, onto, plan, target, true)
          : client.startRebase(repoPath, onto, plan, target)
        ).catch((error: unknown) => refusedByHook(error, retry));
        result = step;
        // Split commit… stops like Edit commit…; the stop says "Splitting" (#884). Both name
        // the stop's controls and toasts after the edit (#994).
        const splitting = request.kind === "Split" && step.kind !== "Done" ? commitId : null;
        const editing = request.kind === "Edit" && step.kind !== "Done" ? commitId : null;
        setState((prev) => ({ ...prev, splitting, editing }));
        // A pause shows in the rebase progress panel instead.
        if (step.kind === "Done") {
          const shortId = span.find((commit) => commit.id === commitId)?.shortId ?? commitId.slice(0, 7);
          const message = historyEditDoneMessage(request.kind, shortId);
          setState((prev) => ({ ...prev, historyEditOutcome: { message } }));
        }
      }, failedOperation.historyEdit(request.kind, commitId));
      return result;
    },
    [client, runMutation, repoPath, setState, refusedByHook],
  );
  const foldStaged = useCallback(
    async (commitId: string, noVerify = false): Promise<RebaseStepResult | null> => {
      let result: RebaseStepResult | null = null;
      setState((prev) => ({ ...prev, historyEditOutcome: null }));
      await runMutation(async () => {
        const request: RebaseRequest = { kind: "fold", commitId };
        const step = await (noVerify
          ? client.foldStagedInto(repoPath, commitId, true)
          : client.foldStagedInto(repoPath, commitId)
        ).catch((error: unknown) => refusedByHook(error, request));
        result = step;
        if (step.kind === "Done") {
          const message = `Folded staged changes into ${commitId.slice(0, 7)}`;
          setState((prev) => ({ ...prev, historyEditOutcome: { message } }));
        }
      }, failedOperation.foldStaged(commitId));
      return result;
    },
    [client, runMutation, repoPath, setState, refusedByHook],
  );
  // Not state: only Continue reads it, and typing in the message box re-renders nothing else.
  const rebaseEditMessage = useRef<string | null>(null);
  const setRebaseEditMessage = useCallback(
    (message: string | null) => {
      rebaseEditMessage.current = message;
      const kind = message === null ? "unchanged" : message.trim() === "" ? "blank" : "changed";
      // Typing re-renders nothing else unless the kind changes.
      setState((prev) => (prev.editMessage === kind ? prev : { ...prev, editMessage: kind }));
    },
    [setState],
  );
  const rebaseContinue = useCallback(
    async (rest?: EditRest): Promise<RebaseStepResult | null> => {
      let result: RebaseStepResult | null = null;
      await runMutation(async () => {
        const message = rebaseEditMessage.current;
        setState((prev) => ({ ...prev, editRest: null }));
        try {
          if (rest !== undefined) result = await client.rebaseContinue(repoPath, message ?? undefined, rest);
          else if (message === null) result = await client.rebaseContinue(repoPath);
          else result = await client.rebaseContinue(repoPath, message);
        } catch (error) {
          if (errorKind(error) !== "RestLeft") throw error;
          // Not an error: the dialog asks what to do with the files (#884).
          const files = await client.getEditRest(repoPath).catch(() => []);
          setState((prev) => ({ ...prev, editRest: files }));
          return;
        }
        // Landed: the message belonged to that stop, not to the next one.
        rebaseEditMessage.current = null;
        setState((prev) => (prev.editMessage === "unchanged" ? prev : { ...prev, editMessage: "unchanged" }));
      }, failedOperation.continueRebase());
      return result;
    },
    [client, runMutation, repoPath, setState],
  );
  const closeEditRest = useCallback(() => {
    setState((prev) => ({ ...prev, editRest: null }));
  }, [setState]);
  const rebaseCommitPart = useCallback(
    async (message: string): Promise<boolean> => {
      let committed = false;
      await runMutation(async () => {
        await client.rebaseCommitPart(repoPath, message);
        committed = true;
      }, failedOperation.commitPart());
      return committed;
    },
    [client, runMutation, repoPath],
  );
  const abortRebase = useCallback(
    async (): Promise<RebaseAbort | null> => {
      let abort: RebaseAbort | null = null;
      await runMutation(async () => {
        abort = await client.abortRebase(repoPath);
      }, failedOperation.abortRebase());
      return abort;
    },
    [client, runMutation, repoPath],
  );

  return {
    getMergeOptions,
    getMergePreview,
    mergeBranch,
    mergePull,
    rebasePull,
    getPullStrategy,
    setPullStrategy,
    resolveConflict,
    resolveAddDeleteConflict,
    resolveWholeFile,
    markResolved,
    forgetResolution,
    resolveWholeFiles,
    markResolvedPaths,
    abortMerge,
    openRebasePlanner,
    openRebaseSelection,
    closeRebasePlanner,
    startRebase,
    editHistory,
    foldStaged,
    rebaseContinue,
    closeEditRest,
    rebaseCommitPart,
    setRebaseEditMessage,
    abortRebase,
  };
}
