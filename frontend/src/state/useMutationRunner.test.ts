import { act, renderHook } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import type { AppState } from "./useAppState";
import { RepoError } from "../ipc/RepoClient";
import { credentialRemediation } from "../lib/errorMessages";
import { FailureWithNextStep } from "../lib/operationErrors";
import {
  credentialFailureMessage,
  failureError,
  REPO_CONNECTION_LOST_MESSAGE,
  useMutationRunner,
  withoutStaleErrorHint,
} from "./useMutationRunner";

const BASE_STATE: AppState = {
  repoPath: "/repo",
  selectedRow: "uncommitted",
  navigation: { entries: ["uncommitted"], index: 0, merging: false },
  status: [],
  commits: [],
  graphRows: [],
  collapseMerges: false,
  expandedMerges: {},
  graphLimit: 300,
  hasMoreHistory: false,
  loadingMoreHistory: false,
  graphSelection: { local: null, remote: null },
  branches: [],
  worktrees: [],
  submodules: [],
  reflogRefs: [],
  selectedReflogReference: null,
  reflog: [],
  reflogHasMore: false,
  remotes: [],
  tags: [],
  upstream: null,
  remoteUpstreams: {},
  forgeRepositories: [],
  pullRequests: {},
  createBranchDraft: null,
  stashes: [],
  mergeMessage: null,
  preparedMessage: null,
  rebaseProgress: null,
  rebaseOnto: null,
  rebasePreset: null,
  historyEditOutcome: null,
  patchOutcome: null,
  pendingPull: null,
  syncNotice: null,
  switchConflict: null,
  editRest: null,
  splitting: null,
  editing: null,
  editMessage: "unchanged",
  stashSwitchOutcome: null,
  identityRequired: null,
  pullOutcome: null,
  mergeOutcome: null,
  stashOutcome: null,
  transfer: null,
  error: null,
  errorHint: null,
  pending: false,
  addRemoteDraftOpen: false,
  dialog: null,
  refreshGeneration: 0,
  historyGeneration: 0,
  transferSubject: null,
  transferOutcome: null,
  loaded: true,
  headInfo: { headId: null, detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
  forcePushOffer: null,
  fetchPrune: null,
  amendMode: false,
  skipHooks: false,
  hookRun: null,
  hookFailure: null,
  clearCommitMessage: null,
  undoState: { undo: null, redo: null },
};

function setupRunner(initial: AppState = BASE_STATE) {
  return renderHook(() => {
    const [state, setState] = useState<AppState>(initial);
    const refresh = async () => {};
    const runner = useMutationRunner(refresh, setState);
    return { state, setState, ...runner };
  });
}

describe("credentialFailureMessage", () => {
  // AUD-2026-09-05-CONC-002: `WorkerHandle` methods across `crates/repo-service/src/worker/*`
  // reject every subsequent call on a repo whose worker thread has died, with the `WorkerStopped`
  // kind (#496). It maps to a distinct reconnect message — retrying the same mutation can't help
  // once the worker itself is gone.
  it.each([
    "worker thread stopped",
    "worker thread stopped before replying",
  ])("maps a WorkerStopped %s to the reconnect message instead of surfacing it verbatim", (workerError) => {
    expect(credentialFailureMessage(new RepoError("WorkerStopped", workerError))).toBe(
      "Connection to this repository was lost. Close and reopen the repository to reconnect.",
    );
  });

  it("maps a CredentialStoreFailure to its remediation", () => {
    expect(credentialFailureMessage(new RepoError("CredentialStoreFailure", "credential keychain failure: locked"))).toBe(
      "The operating-system credential store is unavailable. Unlock it and try again.",
    );
  });

  // #496: only the kind counts; the old substring checks matched these texts.
  it("leaves other errors as they are, whatever their text", () => {
    expect(credentialFailureMessage(new Error("some other failure"))).toBe("some other failure");
    expect(credentialFailureMessage(new RepoError("Other", "worker thread stopped"))).toBe("worker thread stopped");
    expect(credentialFailureMessage("missing credential")).toBe("missing credential");
    expect(credentialFailureMessage(new RepoError("Other", "SSH agent failure"))).toBe("SSH agent failure");
  });
});

describe("credentialRemediation", () => {
  it.each([
    ["MissingCredential", "Save an HTTPS token for this remote before retrying."],
    ["CredentialStoreFailure", "The operating-system credential store is unavailable. Unlock it and try again."],
    ["SshAgentFailure", "Load a key into your SSH agent and try again."],
  ] as const)("gives %s its fixed hint", (kind, hint) => {
    expect(credentialRemediation(kind)).toBe(hint);
  });
});

describe("useMutationRunner's optimistic variants", () => {
  it("runOptimisticMutation applies the update before the mutation resolves, keeps it after success", async () => {
    const { result } = setupRunner();
    let resolveMutate: (() => void) | null = null;

    let mutationPromise!: Promise<void>;
    act(() => {
      mutationPromise = result.current.runOptimisticMutation(
        (prev) => ({ ...prev, branches: [{ name: "feature", isCurrent: false }] }),
        () => new Promise<void>((resolve) => { resolveMutate = resolve; }),
      );
    });

    expect(result.current.state.branches).toEqual([{ name: "feature", isCurrent: false }]);
    expect(result.current.state.pending).toBe(true);

    await act(async () => {
      resolveMutate?.();
      await mutationPromise;
    });

    expect(result.current.state.branches).toEqual([{ name: "feature", isCurrent: false }]);
    expect(result.current.state.pending).toBe(false);
  });

  it("runOptimisticMutation rolls back to the pre-call snapshot on failure", async () => {
    const { result } = setupRunner();

    await act(() =>
      result.current.runOptimisticMutation(
        (prev) => ({ ...prev, branches: [{ name: "feature", isCurrent: false }] }),
        async () => {
          throw new Error("boom");
        },
      ),
    );

    expect(result.current.state.branches).toEqual([]);
    expect(result.current.state.error).toBe("boom");
    expect(result.current.state.pending).toBe(false);
  });

  it("runOptimisticMutationWithMessage resolves null on success, restores state and resolves the message on failure", async () => {
    const { result } = setupRunner();

    const successResult = await act(() =>
      result.current.runOptimisticMutationWithMessage(
        (prev) => ({ ...prev, tags: [{ name: "v1", targetId: "", commitId: null, annotated: false, message: null, taggerName: null, timestamp: null, creatorTimestamp: null, versionRank: 0 }] }),
        async () => {},
      ),
    );
    expect(successResult).toBeNull();
    expect(result.current.state.tags).toHaveLength(1);

    const failureResult = await act(() =>
      result.current.runOptimisticMutationWithMessage(
        (prev) => ({ ...prev, tags: [...prev.tags, { name: "v2", targetId: "", commitId: null, annotated: false, message: null, taggerName: null, timestamp: null, creatorTimestamp: null, versionRank: 0 }] }),
        async () => {
          throw new Error("tag exists");
        },
      ),
    );
    expect(failureResult).toBe("tag exists");
    expect(result.current.state.tags).toHaveLength(1);
  });

  it("runOptimisticMutationWithOutcome resolves true on success, restores state and resolves false on failure", async () => {
    const { result } = setupRunner();

    const succeeded = await act(() =>
      result.current.runOptimisticMutationWithOutcome(
        (prev) => ({ ...prev, remotes: [{ name: "upstream", fetchUrl: "u", pushUrl: null, authMode: null, authUsername: null }] }),
        async () => {},
      ),
    );
    expect(succeeded).toBe(true);
    expect(result.current.state.remotes).toHaveLength(1);

    const failed = await act(() =>
      result.current.runOptimisticMutationWithOutcome(
        (prev) => ({ ...prev, remotes: prev.remotes.map((r) => ({ ...r, name: "renamed" })) }),
        async () => {
          throw new Error("rename failed");
        },
      ),
    );
    expect(failed).toBe(false);
    expect(result.current.state.remotes[0].name).toBe("upstream");
  });
});

// #411: overlapping mutations (Stage all, then Commit while it runs) each keep `pending` set
// until the last of them has finished, whichever variant runs them and however they end.
describe("useMutationRunner with overlapping mutations", () => {
  type Run = (runner: ReturnType<typeof setupRunner>["result"]["current"], mutate: () => Promise<void>) => Promise<unknown>;
  const variants: [string, Run][] = [
    ["runMutation", (r, m) => r.runMutation(m)],
    ["runMutationWithOutcome", (r, m) => r.runMutationWithOutcome(m)],
    ["runMutationWithMessage", (r, m) => r.runMutationWithMessage(m)],
    ["runOptimisticMutation", (r, m) => r.runOptimisticMutation((prev) => prev, m)],
    ["runOptimisticMutationWithMessage", (r, m) => r.runOptimisticMutationWithMessage((prev) => prev, m)],
    ["runOptimisticMutationWithOutcome", (r, m) => r.runOptimisticMutationWithOutcome((prev) => prev, m)],
  ];

  function held() {
    let resolve: () => void = () => {};
    let reject: (err: Error) => void = () => {};
    const promise = new Promise<void>((res, rej) => {
      resolve = res;
      reject = rej;
    });
    return { promise, resolve, reject };
  }

  it.each(variants)("%s keeps pending while a later mutation still runs", async (_name, run) => {
    const { result } = setupRunner();
    const first = held();
    const second = held();
    let firstDone!: Promise<unknown>;
    let secondDone!: Promise<unknown>;
    act(() => {
      firstDone = run(result.current, () => first.promise);
    });
    act(() => {
      secondDone = result.current.runMutation(() => second.promise);
    });

    await act(async () => {
      first.resolve();
      await firstDone;
    });
    expect(result.current.state.pending).toBe(true);

    await act(async () => {
      second.resolve();
      await secondDone;
    });
    expect(result.current.state.pending).toBe(false);
  });

  it.each(variants)("%s keeps pending when it fails while an earlier mutation still runs", async (_name, run) => {
    const { result } = setupRunner();
    const first = held();
    const second = held();
    let firstDone!: Promise<unknown>;
    let secondDone!: Promise<unknown>;
    act(() => {
      firstDone = result.current.runMutation(() => first.promise);
    });
    act(() => {
      secondDone = run(result.current, () => second.promise);
    });

    await act(async () => {
      second.reject(new Error("boom"));
      await secondDone;
    });
    expect(result.current.state.error).toBe("boom");
    expect(result.current.state.pending).toBe(true);

    await act(async () => {
      first.resolve();
      await firstDone;
    });
    expect(result.current.state.pending).toBe(false);
  });

  it.each(variants)("%s leaves pending set for a transfer still running when it ends", async (_name, run) => {
    const fetching: AppState = {
      ...BASE_STATE,
      pending: true,
      transfer: { operationId: "fetch-1", operation: "FetchAll", phase: "Receiving", errorKind: null, current: 1, total: 2, receivedBytes: 0, message: null, hookOutput: null },
      transferSubject: { kind: "fetchAll", remoteCount: 1 },
    };
    const { result } = setupRunner(fetching);

    await act(() => run(result.current, async () => {}));

    expect(result.current.state.pending).toBe(true);
  });
});

// #1115: a failed optimistic action restores only what its own update changed. Whatever else
// changed while the request was out (a transfer that finished, a row the user selected, a
// refresh) stays as it is now.
describe("useMutationRunner's optimistic variants keep changes made while the request was out", () => {
  type Run = (
    runner: ReturnType<typeof setupRunner>["result"]["current"],
    update: (prev: AppState) => AppState,
    mutate: () => Promise<void>,
  ) => Promise<unknown>;
  const variants: [string, Run][] = [
    ["runOptimisticMutation", (r, u, m) => r.runOptimisticMutation(u, m)],
    ["runOptimisticMutationWithMessage", (r, u, m) => r.runOptimisticMutationWithMessage(u, m)],
    ["runOptimisticMutationWithOutcome", (r, u, m) => r.runOptimisticMutationWithOutcome(u, m)],
  ];

  it.each(variants)("%s restores only the fields its update changed", async (_name, run) => {
    const fetching: AppState = {
      ...BASE_STATE,
      transfer: { operationId: "fetch-1", operation: "FetchAll", phase: "Receiving", errorKind: null, current: 1, total: 2, receivedBytes: 0, message: null, hookOutput: null },
      transferSubject: { kind: "fetchAll", remoteCount: 1 },
      branches: [{ name: "main", isCurrent: true }],
    };
    const { result } = setupRunner(fetching);
    let rejectMutate: (err: Error) => void = () => {};
    let done!: Promise<unknown>;
    act(() => {
      done = run(
        result.current,
        (prev) => ({ ...prev, branches: [...prev.branches, { name: "feature", isCurrent: false }] }),
        () => new Promise<void>((_resolve, reject) => { rejectMutate = reject; }),
      );
    });
    expect(result.current.state.branches.map((b) => b.name)).toEqual(["main", "feature"]);

    act(() => {
      result.current.setState((prev) => ({
        ...prev,
        transfer: null,
        transferSubject: null,
        selectedRow: { commitId: "abc" },
        refreshGeneration: prev.refreshGeneration + 1,
      }));
    });

    await act(async () => {
      rejectMutate(new Error("index.lock exists"));
      await done;
    });

    expect(result.current.state.branches.map((b) => b.name)).toEqual(["main"]);
    expect(result.current.state.transfer).toBeNull();
    expect(result.current.state.transferSubject).toBeNull();
    expect(result.current.state.selectedRow).toEqual({ commitId: "abc" });
    expect(result.current.state.refreshGeneration).toBe(1);
    expect(result.current.state.error).toBe("index.lock exists");
    expect(result.current.state.pending).toBe(false);
  });
});

describe("useMutationRunner's optimistic rollback and a newer value", () => {
  it("keeps a field its update changed when something else changed it again before the failure", async () => {
    const { result } = setupRunner({ ...BASE_STATE, branches: [{ name: "main", isCurrent: true }] });
    let rejectMutate: (err: Error) => void = () => {};
    let done!: Promise<void>;
    act(() => {
      done = result.current.runOptimisticMutation(
        (prev) => ({ ...prev, branches: [...prev.branches, { name: "feature", isCurrent: false }] }),
        () => new Promise<void>((_resolve, reject) => { rejectMutate = reject; }),
      );
    });
    // A refresh read the branches again while the request was out.
    act(() => {
      result.current.setState((prev) => ({ ...prev, branches: [{ name: "main", isCurrent: true }, { name: "other", isCurrent: false }] }));
    });
    await act(async () => {
      rejectMutate(new Error("boom"));
      await done;
    });
    expect(result.current.state.branches.map((b) => b.name)).toEqual(["main", "other"]);
  });
});

// #177: an error stays on screen until it is dismissed or the next change starts — so every
// variant clears it when it starts, not when its trailing refresh lands.
describe("useMutationRunner clears a previous error when a mutation starts", () => {
  type Run = (runner: ReturnType<typeof setupRunner>["result"]["current"], mutate: () => Promise<void>) => Promise<unknown>;
  const variants: [string, Run][] = [
    ["runMutation", (r, m) => r.runMutation(m)],
    ["runMutationWithOutcome", (r, m) => r.runMutationWithOutcome(m)],
    ["runMutationWithMessage", (r, m) => r.runMutationWithMessage(m)],
    ["runOptimisticMutation", (r, m) => r.runOptimisticMutation((prev) => prev, m)],
    ["runOptimisticMutationWithMessage", (r, m) => r.runOptimisticMutationWithMessage((prev) => prev, m)],
    ["runOptimisticMutationWithOutcome", (r, m) => r.runOptimisticMutationWithOutcome((prev) => prev, m)],
  ];

  it.each(variants)("%s clears a previous error when it starts", async (_name, run) => {
    const { result } = setupRunner({ ...BASE_STATE, error: "old" });
    let resolveMutate: () => void = () => {};
    let done!: Promise<unknown>;
    act(() => {
      done = run(result.current, () => new Promise<void>((resolve) => { resolveMutate = resolve; }));
    });
    expect(result.current.state.error).toBeNull();
    expect(result.current.state.pending).toBe(true);
    await act(async () => {
      resolveMutate();
      await done;
    });
    expect(result.current.state.error).toBeNull();
    expect(result.current.state.pending).toBe(false);
  });

  it("an optimistic failure shows the new error, not the restored one", async () => {
    const { result } = setupRunner({ ...BASE_STATE, error: "old" });
    await act(() =>
      result.current.runOptimisticMutation(
        (prev) => ({ ...prev, branches: [{ name: "feature", isCurrent: false }] }),
        async () => {
          throw new Error("new");
        },
      ),
    );
    expect(result.current.state.error).toBe("new");
    expect(result.current.state.branches).toEqual([]);
  });
});

// #573: a failed request's banner text and the hint for its kind.
describe("failureError", () => {
  it("pairs the message with describeError's hint for the kind", () => {
    expect(failureError(new RepoError("PermissionDenied", "Permission denied"))).toEqual({
      error: "Permission denied",
      errorHint: "File permissions blocked this. Check that you can read and write the file or folder.",
    });
  });

  it("has no hint for a kind without one, or a plain error", () => {
    expect(failureError(new RepoError("CredentialStoreFailure", "locked"))).toEqual({
      error: credentialRemediation("CredentialStoreFailure"),
      errorHint: null,
    });
    expect(failureError(new Error("boom"))).toEqual({ error: "boom", errorHint: null });
  });
});

// #1032: a failed operation's banner names it and its object first, and ends with a next step.
describe("failureError with the operation that failed", () => {
  const operation = { failed: "Couldn't switch to feature/x", next: "Switch again." };

  it("starts with the operation and ends with its next step for an error only git's text explains", () => {
    expect(failureError(new RepoError("Other", "reference 'refs/heads/feature/x' not found"), operation)).toEqual({
      error: "Couldn't switch to feature/x: reference 'refs/heads/feature/x' not found",
      errorHint: "Switch again.",
    });
    expect(failureError(new Error("boom"), operation)).toEqual({
      error: "Couldn't switch to feature/x: boom",
      errorHint: "Switch again.",
    });
  });

  it.each([
    ["LocalChanges", "Commit or stash the changes to those files first, or use Stash and switch."],
    ["DirtyWorktree", "Commit or stash your changes, then try again."],
    ["PermissionDenied", "File permissions blocked this. Check that you can read and write the file or folder."],
    ["Cancelled", "It was cancelled before it finished. Run it again when you are ready."],
    // #1033: in place of the operation's guess for an error only git's text explains.
    [
      "LockHeld",
      "Another Git program is using the repository. Wait until it finishes, then try again. If none is running, delete the leftover lock file: index.lock in the .git folder, or the one the message names.",
    ],
    ["NotFastForward", "The branches have diverged. Merge again without Fast-forward only, or rebase onto the branch first."],
  ] as const)("ends with the next step %s has", (kind, hint) => {
    expect(failureError(new RepoError(kind, "raw"), operation)).toEqual({
      error: "Couldn't switch to feature/x: raw",
      errorHint: hint,
    });
  });

  it("adds no next step to a message that already is the remediation", () => {
    expect(failureError(new RepoError("WorkerStopped", "gone"), operation)).toEqual({
      error: `Couldn't switch to feature/x: ${REPO_CONNECTION_LOST_MESSAGE}`,
      errorHint: null,
    });
    expect(failureError(new RepoError("CredentialStoreFailure", "locked"), operation)).toEqual({
      error: `Couldn't switch to feature/x: ${credentialRemediation("CredentialStoreFailure")}`,
      errorHint: null,
    });
  });

  it("takes the next step a failure made in the app carries over the operation's", () => {
    const hook = new FailureWithNextStep("The pre-commit hook failed.", "Fix what the hook reports, then commit again.");
    expect(failureError(hook, operation)).toEqual({
      error: "Couldn't switch to feature/x: The pre-commit hook failed.",
      errorHint: "Fix what the hook reports, then commit again.",
    });
  });
});

describe("withoutStaleErrorHint", () => {
  const failed = { ...BASE_STATE, error: "Permission denied", errorHint: "hint" };

  it("drops the hint when error changes without a new hint", () => {
    expect(withoutStaleErrorHint(failed, { ...failed, error: null }).errorHint).toBeNull();
    expect(withoutStaleErrorHint(failed, { ...failed, error: "other" }).errorHint).toBeNull();
  });

  it("keeps a hint set with its error, and one whose error is unchanged", () => {
    expect(withoutStaleErrorHint(BASE_STATE, failed)).toBe(failed);
    const next = { ...failed, pending: true };
    expect(withoutStaleErrorHint(failed, next)).toBe(next);
  });

  it("keeps the hint when the message is only prefixed, as Undo does", () => {
    const prefixed = { ...failed, error: "Undo failed: Permission denied" };
    expect(withoutStaleErrorHint(failed, prefixed)).toBe(prefixed);
  });
});
