import { useCallback, useState } from "react";
import { errorKind } from "../ipc/RepoClient";
import { credentialRemediation, describeError } from "../lib/errorMessages";
import { FailureWithNextStep, type FailedOperation } from "../lib/operationErrors";
import type { AppState } from "./useAppState";

// Shared by every domain action hook composed inside `useAppState`: wraps a mutation with the
// same pending/refresh/error bookkeeping, in one of three result shapes depending on how the
// caller needs to observe success/failure (see each variant below).
// `operation`: what the banner names when the mutation fails (#1032, `failureError`).
export type RunMutation = (mutate: () => Promise<void>, operation?: FailedOperation) => Promise<void>;
export type RunMutationWithOutcome = (mutate: () => Promise<void>, operation?: FailedOperation) => Promise<boolean>;
/**
 * `inDialog`: the caller's dialog shows the failure it resolves to, so the banner leaves it out
 * (#996, `AppState.errorSource`).
 */
export interface WithMessageOptions {
  inDialog?: boolean;
}
export type RunMutationWithMessage = (
  mutate: () => Promise<void>,
  operation?: FailedOperation,
  options?: WithMessageOptions,
) => Promise<string | null>;
export type OptimisticUpdate = (prev: AppState) => AppState;
export type RunOptimisticMutation = (
  optimisticUpdate: OptimisticUpdate,
  mutate: () => Promise<void>,
  operation?: FailedOperation,
) => Promise<void>;
export type RunOptimisticMutationWithMessage = (
  optimisticUpdate: OptimisticUpdate,
  mutate: () => Promise<void>,
  operation?: FailedOperation,
  options?: WithMessageOptions,
) => Promise<string | null>;
export type RunOptimisticMutationWithOutcome = (
  optimisticUpdate: OptimisticUpdate,
  mutate: () => Promise<void>,
  operation?: FailedOperation,
) => Promise<boolean>;

export interface MutationRunner {
  runMutation: RunMutation;
  runMutationWithOutcome: RunMutationWithOutcome;
  runMutationWithMessage: RunMutationWithMessage;
  runOptimisticMutation: RunOptimisticMutation;
  runOptimisticMutationWithMessage: RunOptimisticMutationWithMessage;
  runOptimisticMutationWithOutcome: RunOptimisticMutationWithOutcome;
}

// The message shown for a `WorkerStopped` rejection (#496): the per-repo worker thread has crashed
// and can no longer take requests. A plain retry of the same action can't help here: the worker is
// gone, so every subsequent call on this repo will keep failing the same way until the repository
// is closed and reopened (which spawns a fresh worker). AUD-2026-09-05-CONC-002.
export const REPO_CONNECTION_LOST_MESSAGE =
  "Connection to this repository was lost. Close and reopen the repository to reconnect.";

/**
 * What a failed request shows: a fixed remediation for the kinds that have one (#496), else the
 * backend's message. `Error`s are unwrapped rather than stringified: `String(new Error("x"))` is
 * `"Error: x"`, and `RemotePanel` renders this message inline under the Fetch URL field, not just
 * in the generic error banner.
 */
export function credentialFailureMessage(error: unknown): string {
  switch (errorKind(error)) {
    case "WorkerStopped":
      return REPO_CONNECTION_LOST_MESSAGE;
    case "CredentialStoreFailure":
      return credentialRemediation("CredentialStoreFailure");
    default:
      return error instanceof Error ? error.message : String(error);
  }
}

/**
 * `AppState`'s `error` and `errorHint` for a failed request: `credentialFailureMessage`'s message
 * plus the hint `describeError` gives the error's kind (#573), so the banner explains a failed
 * mutation (a `PermissionDenied` Stage, say) the same way a failed read's inline error does.
 *
 * With the `operation` that failed (#1032), the message starts with it and its object, and an
 * error only git's text explains (kind `Other`) ends with the operation's next step, or the one a
 * `FailureWithNextStep` carries. A kind whose message is already the remediation gets none.
 */
export function failureError(error: unknown, operation?: FailedOperation): { error: string; errorHint: string | null } {
  const message = credentialFailureMessage(error);
  const hint = describeError(error).hint ?? null;
  if (operation === undefined) return { error: message, errorHint: hint };
  const next = error instanceof FailureWithNextStep ? error.next : operation.next;
  return {
    error: `${operation.failed}: ${message}`,
    errorHint: hint ?? (errorKind(error) === "Other" ? next : null),
  };
}

/**
 * Drops `errorHint` when an update changes `error` without setting a hint of its own (cleared,
 * dismissed, or replaced by a message set without `failureError`), so a hint never sits under
 * another error's message. A message that still contains the old one (Undo's "Undo failed: …"
 * prefix) is the same error and keeps its hint. `useAppState` runs every update through this.
 */
export function withoutStaleErrorHint(prev: AppState, next: AppState): AppState {
  if (next.errorHint === null || next.errorHint !== prev.errorHint || next.error === prev.error) return next;
  const reworded = next.error !== null && prev.error !== null && next.error.includes(prev.error);
  return reworded ? next : { ...next, errorHint: null };
}

/**
 * Drops `errorSource` when an update changes `error` without saying where the new one comes
 * from, so a dialog's or a read's mark never sits on another error. `useAppState` runs every
 * update through this.
 */
export function withoutStaleErrorSource(prev: AppState, next: AppState): AppState {
  if (next.error === prev.error || (next.errorSource ?? null) === null || next.errorSource !== prev.errorSource) {
    return next;
  }
  return { ...next, errorSource: null };
}

/** `errorSource` for a failure the caller's dialog shows itself (#996), else nothing. */
const inDialogSource = (error: string, options: WithMessageOptions | undefined): Pick<AppState, "errorSource"> =>
  options?.inDialog === true ? { errorSource: { error, source: "dialog" } } : {};

/**
 * Applies `optimisticUpdate` to `prev`. `rollback` puts the fields it changed back to their values
 * in `prev` (#1115), except a field something else changed since, such as a refresh that read it
 * again: that value is newer than both.
 */
function applyOptimistic(
  prev: AppState,
  optimisticUpdate: OptimisticUpdate,
): { next: AppState; rollback: (current: AppState) => AppState } {
  const next = optimisticUpdate(prev);
  const changed = (Object.keys(next) as (keyof AppState)[]).filter((key) => next[key] !== prev[key]);
  const rollback = (current: AppState): AppState => {
    const restored: Record<string, unknown> = { ...current };
    for (const key of changed) if (current[key] === next[key]) restored[key] = prev[key];
    return restored as unknown as AppState;
  };
  return { next, rollback };
}

/** The mutations started and not yet ended (#411). */
export class InFlightCount {
  private count = 0;

  begin(): void {
    this.count += 1;
  }

  end(): void {
    this.count -= 1;
  }

  active(): boolean {
    return this.count > 0;
  }
}

/** What one mutation run came to: success, or the error its mutation or refresh threw. */
type RunResult = { ok: true } | { ok: false; error: unknown };

// Builds the `runMutation*` variants that every domain action hook composed inside
// `useAppState` uses to wrap its mutations. All share the same pending/refresh/error bookkeeping
// against the top-level `AppState`; they differ only in what they resolve to (see each type
// above). Every variant clears `error` when it *starts* (#177): an error stays on screen until it
// is dismissed or the next change starts, and the trailing `refresh()` no longer clears it.
//
// `pending` stays set until the last mutation in flight has ended, and while a transfer runs
// (#411): `inFlight` counts the mutations started and not yet ended. `useAppState` passes the
// count it also reads, so a transfer that ends first leaves `pending` set too.
export function useMutationRunner(
  refresh: () => Promise<void>,
  setState: (updater: (prev: AppState) => AppState) => void,
  inFlight?: InFlightCount,
): MutationRunner {
  const [ownCount] = useState(() => new InFlightCount());
  const count = inFlight ?? ownCount;

  // Applies `start` (and `pending`), runs `mutate` and the refresh, and leaves this run's count.
  const run = useCallback(
    async (start: (prev: AppState) => AppState, mutate: () => Promise<void>): Promise<RunResult> => {
      count.begin();
      let result: RunResult;
      try {
        setState((prev) => ({ ...start(prev), pending: true, error: null }));
        await mutate();
        await refresh();
        result = { ok: true };
      } catch (error) {
        result = { ok: false, error };
      }
      count.end();
      return result;
    },
    [count, refresh, setState],
  );

  // `pending` once a run has ended: still set for another mutation or a transfer in flight.
  const stillPending = useCallback(
    (prev: AppState) => count.active() || prev.transferSubject !== null,
    [count],
  );

  // Runs `mutate` with the plain bookkeeping and returns the failure it showed, or `null`.
  const runPlain = useCallback(
    async (
      mutate: () => Promise<void>,
      operation: FailedOperation | undefined,
      options?: WithMessageOptions,
    ): Promise<string | null> => {
      const result = await run((prev) => prev, mutate);
      if (result.ok) {
        setState((prev) => ({ ...prev, pending: stillPending(prev) }));
        return null;
      }
      const failure = failureError(result.error, operation);
      setState((prev) => ({ ...prev, ...failure, ...inDialogSource(failure.error, options), pending: stillPending(prev) }));
      return failure.error;
    },
    [run, setState, stillPending],
  );

  const runMutation = useCallback<RunMutation>(
    async (mutate, operation) => {
      await runPlain(mutate, operation);
    },
    [runPlain],
  );

  const runMutationWithOutcome = useCallback<RunMutationWithOutcome>(
    async (mutate, operation) => (await runPlain(mutate, operation)) === null,
    [runPlain],
  );

  // Same pending/refresh/`state.error` behaviour as `runMutation`, but resolves to the failure
  // message instead of swallowing it — the shared shape behind `addRemote`, `createBranch`,
  // `createWorktree`, and `createTag`'s inline-error results (see each of those in
  // `UseAppStateResult` for why: a create-form has one obvious trigger point to show its own
  // failure next to, per issue #30/UX-002).
  const runMutationWithMessage = useCallback<RunMutationWithMessage>(
    (mutate, operation, options) => runPlain(mutate, operation, options),
    [runPlain],
  );

  // Optimistic counterparts of the three variants above: apply `optimisticUpdate` to `AppState`
  // immediately (before awaiting `mutate`), so the UI reflects the predicted result with no
  // visible round-trip. On failure, only the fields the update changed go back to their values
  // from before the call (#1115): `pending` locks neither transfers nor the selection, so
  // whatever else changed while the request was out (a fetch that finished, a selected row, a
  // refresh) stays as it is now.
  const runOptimistic = useCallback(
    async (
      optimisticUpdate: OptimisticUpdate,
      mutate: () => Promise<void>,
      operation: FailedOperation | undefined,
      options?: WithMessageOptions,
    ): Promise<string | null> => {
      let rollback = (current: AppState) => current;
      const result = await run((prev) => {
        const applied = applyOptimistic(prev, optimisticUpdate);
        rollback = applied.rollback;
        return applied.next;
      }, mutate);
      if (result.ok) {
        setState((prev) => ({ ...prev, pending: stillPending(prev) }));
        return null;
      }
      const failure = failureError(result.error, operation);
      setState((current) => ({
        ...rollback(current),
        ...failure,
        ...inDialogSource(failure.error, options),
        pending: stillPending(current),
      }));
      return failure.error;
    },
    [run, setState, stillPending],
  );

  const runOptimisticMutation = useCallback<RunOptimisticMutation>(
    async (optimisticUpdate, mutate, operation) => {
      await runOptimistic(optimisticUpdate, mutate, operation);
    },
    [runOptimistic],
  );

  const runOptimisticMutationWithMessage = useCallback<RunOptimisticMutationWithMessage>(
    (optimisticUpdate, mutate, operation, options) => runOptimistic(optimisticUpdate, mutate, operation, options),
    [runOptimistic],
  );

  const runOptimisticMutationWithOutcome = useCallback<RunOptimisticMutationWithOutcome>(
    async (optimisticUpdate, mutate, operation) => (await runOptimistic(optimisticUpdate, mutate, operation)) === null,
    [runOptimistic],
  );

  return {
    runMutation,
    runMutationWithOutcome,
    runMutationWithMessage,
    runOptimisticMutation,
    runOptimisticMutationWithMessage,
    runOptimisticMutationWithOutcome,
  };
}
