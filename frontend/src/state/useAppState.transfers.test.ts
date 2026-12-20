import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { RepoError, type BranchInfo, type TransferProgress } from "../ipc/RepoClient";
import { lastFetchAt } from "../lib/autoFetch";
import { useAppState } from "./useAppState";
import { resetDetachedTransfers } from "./useRemoteTransferActions";
import { unimplemented, TEST_REPO_PATH, upstream, transferClient } from "./useAppStateTestClient";

describe("useAppState", () => {
  it("tracks a current-branch push using its transfer operation ID", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pushCurrentBranch: async () => {
        listener?.({ operationId: "push-42", operation: "PushBranch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        return "push-42";
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pushCurrentBranch("origin"));

    expect(result.current.state.transfer).toMatchObject({ operationId: "push-42", phase: "Starting" });
    expect(result.current.state.pending).toBe(true);
  });

  it("tracks synchronous pull progress and cleans up after completion", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    let resolvePull: ((outcome: import("../ipc/RepoClient").PullOutcome) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pullCurrentUpstream: () => new Promise((resolve) => {
        resolvePull = resolve;
        listener?.({ operationId: "pull-42", operation: "Pull", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        listener?.({ operationId: "pull-42", operation: "Pull", phase: "Receiving", errorKind: null, current: 1, total: 2, receivedBytes: 128, message: null, hookOutput: null });
      }),
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    let pull: Promise<void> = Promise.resolve();
    act(() => {
      pull = result.current.pullCurrentUpstream();
    });

    expect(result.current.state.transfer).toMatchObject({ operationId: "pull-42", phase: "Receiving" });
    expect(result.current.state.pending).toBe(true);

    await act(async () => {
      listener?.({ operationId: "pull-42", operation: "Pull", phase: "Completed", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
      resolvePull?.({ kind: "UpToDate" });
      await pull;
    });

    expect(result.current.state.transfer).toBeNull();
    expect(result.current.state.pending).toBe(false);
  });

  it("renders a burst of progress events a bounded number of times, ending with the latest (#1496)", async () => {
    let listener: ((progress: TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pushCurrentBranch: async () => {
        listener?.({ operationId: "push-7", operation: "PushBranch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        return "push-7";
      },
    });
    let renders = 0;
    const { result } = renderHook(() => {
      renders++;
      return useAppState(client, TEST_REPO_PATH);
    });
    await act(() => result.current.refresh());
    await act(() => result.current.pushCurrentBranch("origin"));
    const before = renders;

    // Each IPC event arrives as its own task, so each is its own `act`.
    for (let current = 1; current <= 1000; current++) {
      act(() =>
        listener?.({ operationId: "push-7", operation: "PushBranch", phase: "Receiving", errorKind: null, current, total: 1000, receivedBytes: current, message: null, hookOutput: null }),
      );
    }

    expect(renders - before).toBeLessThan(200);
    await waitFor(() => expect(result.current.state.transfer).toMatchObject({ phase: "Receiving", current: 1000 }));
  });

  it("accepts a pull start event that arrives after the outcome fallback", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pullCurrentUpstream: async () => ({ kind: "UpToDate" }),
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    expect(result.current.state.transfer).toBeNull();
    expect(result.current.state.pending).toBe(false);

    act(() => {
      listener?.({ operationId: "pull-late", operation: "Pull", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
    });

    expect(result.current.state.transfer?.operationId).toBe("pull-late");
  });

  it.each([
    { kind: "UpToDate" } as const,
    { kind: "FastForwarded", upstreamRef: "refs/remotes/origin/main" } as const,
  ])("refreshes immediately after a $kind pull", async (outcome) => {
    let statusCalls = 0;
    const client = transferClient({
      getStatus: async () => {
        statusCalls += 1;
        return [];
      },
      pullCurrentUpstream: async () => outcome,
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    expect(statusCalls).toBe(2);
    expect(result.current.state.pendingPull).toBeNull();
    expect(result.current.state.pullOutcome).toEqual(outcome);
  });

  it("clears the last pull outcome when switching branches", async () => {
    const client = transferClient({
      pullCurrentUpstream: async () => ({ kind: "UpToDate" }),
      switchBranch: async () => {},
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    await act(() => result.current.switchBranch("feature"));

    expect(result.current.state.pullOutcome).toBeNull();
  });

  it("clears the last pull outcome when setting a different upstream", async () => {
    const client = transferClient({
      listBranches: async () => [{ name: "main", isCurrent: true }],
      pullCurrentUpstream: async () => ({ kind: "UpToDate" }),
      setCurrentUpstream: async () => {},
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    await act(() => result.current.setCurrentUpstream("backup", "main"));

    expect(result.current.state.pullOutcome).toBeNull();
  });

  it("clears the last pull outcome when clearing the current upstream", async () => {
    const client = transferClient({
      pullCurrentUpstream: async () => ({ kind: "UpToDate" }),
      clearCurrentUpstream: async () => {},
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    await act(() => result.current.clearCurrentUpstream());

    expect(result.current.state.pullOutcome).toBeNull();
  });

  it("setCurrentUpstream updates state before the backend call resolves", async () => {
    const branchA: BranchInfo = { name: "main", isCurrent: true };
    let resolveSet: (() => void) | null = null;
    const client = transferClient({
      listBranches: async () => [branchA],
      getCurrentUpstream: async () => null,
      setCurrentUpstream: async () => new Promise<void>((resolve) => { resolveSet = resolve; }),
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    let setPromise!: Promise<void>;
    act(() => {
      setPromise = result.current.setCurrentUpstream("origin", "main");
    });

    expect(result.current.state.upstream).toEqual({ localBranch: "main", remoteName: "origin", remoteBranch: "main" });

    await act(async () => {
      resolveSet?.();
      await setPromise;
    });
  });

  it("clearCurrentUpstream clears state before the backend call resolves, restores it on failure", async () => {
    const branchA: BranchInfo = { name: "main", isCurrent: true };
    const client = transferClient({
      listBranches: async () => [branchA],
      getCurrentUpstream: async () => upstream,
      clearCurrentUpstream: async () => {
        throw new Error("clear failed");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    expect(result.current.state.upstream).toEqual(upstream);

    await act(() => result.current.clearCurrentUpstream());

    expect(result.current.state.upstream).toEqual(upstream);
    expect(result.current.state.error).toBe("Couldn't clear the upstream: clear failed");
  });

  it("records a divergent pull without beginning reconciliation", async () => {
    let mergeCalls = 0;
    let rebaseCalls = 0;
    const client = transferClient({
      pullCurrentUpstream: async () => ({ kind: "Diverged", upstreamRef: "refs/remotes/origin/main" }),
      mergeBranch: async () => {
        mergeCalls += 1;
        return unimplemented();
      },
      startRebase: async () => {
        rebaseCalls += 1;
        return unimplemented();
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    expect(result.current.state.pendingPull).toEqual({ upstreamRef: "refs/remotes/origin/main" });
    expect(result.current.state.rebaseOnto).toBeNull();
    expect(mergeCalls).toBe(0);
    expect(rebaseCalls).toBe(0);
  });

  it("records a pull that git config wants as a merge commit, without merging yet (#740)", async () => {
    const mergeBranch = vi.fn(async () => unimplemented());
    const client = transferClient({
      pullCurrentUpstream: async () => ({ kind: "NoFastForward", upstreamRef: "refs/remotes/origin/main" }),
      mergeBranch,
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    expect(result.current.state.pendingPull).toEqual({
      upstreamRef: "refs/remotes/origin/main",
      noFastForward: true,
    });
    expect(result.current.state.pending).toBe(false);
    expect(result.current.state.pullOutcome).toBeNull();
    expect(mergeBranch).not.toHaveBeenCalled();
  });

  it("dismisses a divergent pull without changing the chosen reconciliation flow", async () => {
    const client = transferClient({
      pullCurrentUpstream: async () => ({ kind: "Diverged", upstreamRef: "refs/remotes/origin/main" }),
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());
    act(() => result.current.clearPendingPull());

    expect(result.current.state.pendingPull).toBeNull();
    expect(result.current.state.rebaseOnto).toBeNull();
  });

  it("opens the rebase planner with the given preset when acting on a graph selection", async () => {
    const client = transferClient({});
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    act(() =>
      result.current.openRebaseSelection(
        "aaa",
        new Map([
          ["ccc", "Squash"],
          ["bbb", "Squash"],
        ]),
      ),
    );

    expect(result.current.state.rebaseOnto).toBe("aaa");
    expect(result.current.state.rebasePreset).toEqual(
      new Map([
        ["ccc", "Squash"],
        ["bbb", "Squash"],
      ]),
    );
  });

  it("clears the rebase preset when the rebase planner is closed", async () => {
    const client = transferClient({});
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    act(() => result.current.openRebaseSelection("aaa", new Map([["ccc", "Drop"]])));

    act(() => result.current.closeRebasePlanner());

    expect(result.current.state.rebaseOnto).toBeNull();
    expect(result.current.state.rebasePreset).toBeNull();
  });

  // #1152: the message names the files the pull would overwrite; the hint says what to do.
  it("reports a dirty pull without leaving reconciliation pending", async () => {
    const client = transferClient({
      pullCurrentUpstream: async () => {
        throw new RepoError("DirtyWorktree", "the pull would overwrite your local changes to notes.txt");
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    expect(result.current.state.pendingPull).toBeNull();
    expect(result.current.state.error).toBe("the pull would overwrite your local changes to notes.txt");
    expect(result.current.state.errorHint).toBe("Commit or stash your changes, then try again.");
  });

  // #496: the kind decides, not the text.
  it("shows a pull failure that only mentions a dirty worktree as it is", async () => {
    const client = transferClient({
      pullCurrentUpstream: async () => {
        throw new RepoError("Other", "post-merge: cannot pull with a dirty worktree");
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    expect(result.current.state.error).toBe("post-merge: cannot pull with a dirty worktree");
    expect(result.current.state.pending).toBe(false);
  });

  // #496: a cancelled pull rejects before its terminal event arrives; the event says so.
  it("reports a cancelled pull from its terminal event, not the rejection", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pullCurrentUpstream: async () => {
        listener?.({ operationId: "cancelled-pull", operation: "Pull", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        throw new RepoError("Cancelled", "the transfer was cancelled");
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    expect(result.current.state.error).toBeNull();

    act(() => {
      listener?.({ operationId: "cancelled-pull", operation: "Pull", phase: "Failed", errorKind: "Cancelled", current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
    });

    expect(result.current.state.pending).toBe(false);
    expect(result.current.state.error).toBe("Pull cancelled.");
  });

  it("uses the terminal missing-credential event after a pull request rejects", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pullCurrentUpstream: async () => {
        listener?.({ operationId: "rejected-pull", operation: "Pull", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        throw new RepoError("PullFailed", "pull failed");
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pullCurrentUpstream());

    act(() => {
      listener?.({ operationId: "rejected-pull", operation: "Pull", phase: "Failed", errorKind: "MissingCredential", current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
    });

    expect(result.current.state.transfer).toBeNull();
    expect(result.current.state.pending).toBe(false);
    expect(result.current.state.error).toBe("Save an HTTPS token for this remote before retrying.");
  });

  it("handles a fast fetch that completes before its operation ID reply", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    let statusCalls = 0;
    const client = transferClient({
      getStatus: async () => {
        statusCalls += 1;
        return [];
      },
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchRemote: async () => {
        listener?.({ operationId: "fast-fetch", operation: "Fetch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        listener?.({ operationId: "fast-fetch", operation: "Fetch", phase: "Completed", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        return "fast-fetch";
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.fetchRemote("origin"));

    expect(statusCalls).toBe(2);
    expect(result.current.state.transfer).toBeNull();
    expect(result.current.state.pending).toBe(false);
  });

  it("never adopts a background fetch's events as the transfer the user started (#440)", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const event = (operationId: string, operation: "FetchAll" | "BackgroundFetch", phase: "Starting" | "Completed") => ({
      operationId, operation, phase, errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null,
    });
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchAllRemotes: async () => {
        // A background fetch queued just before still reports while the user's request is pending.
        listener?.(event("background-fetch-1", "BackgroundFetch", "Starting"));
        listener?.(event("fetch-all-2", "FetchAll", "Starting"));
        return "fetch-all-2";
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.fetchAllRemotes());
    expect(result.current.state.transfer).toMatchObject({ operationId: "fetch-all-2", operation: "FetchAll" });

    await act(async () => listener?.(event("background-fetch-1", "BackgroundFetch", "Completed")));
    expect(result.current.state.transfer).toMatchObject({ operationId: "fetch-all-2" });
    expect(result.current.state.pending).toBe(true);

    await act(async () => listener?.(event("fetch-all-2", "FetchAll", "Completed")));
    expect(result.current.state.transfer).toBeNull();
    expect(lastFetchAt(TEST_REPO_PATH)).not.toBeNull();
  });

  it("clears a failed transfer so retry can start while retaining safe error feedback", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    let fetchCalls = 0;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchRemote: async () => {
        fetchCalls += 1;
        const operationId = `fetch-${fetchCalls}`;
        listener?.({ operationId, operation: "Fetch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        if (fetchCalls === 1) {
          listener?.({ operationId, operation: "Fetch", phase: "Failed", errorKind: "TransferFailed", current: 0, total: 0, receivedBytes: 0, message: "https://alice:secret@example.test/repo.git", hookOutput: null });
        }
        return operationId;
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.fetchRemote("origin"));

    expect(result.current.state.transfer).toBeNull();
    expect(result.current.state.error).toBe("Couldn't fetch from origin. Check the remote's URL and your connection, then try again.");
    expect(result.current.state.pending).toBe(false);

    await act(() => result.current.fetchRemote("origin"));

    expect(fetchCalls).toBe(2);
    expect(result.current.state.transfer?.operationId).toBe("fetch-2");
    expect(result.current.state.pending).toBe(true);
    expect(result.current.state.error).toBeNull();
  });

  it("reports a cancelled transfer as cancelled, not as a failure (PERF-002)", async () => {
    // A cancellation arrives on the wire as a `Failed` terminal event, but the user pressed
    // Cancel themselves: "Fetch failed" would be wrong. Reporting it (rather than treating it
    // as a completion) is also what keeps `App`'s success toast from announcing "Fetch
    // complete" for a transfer that never completed.
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchRemote: async () => {
        listener?.({ operationId: "cancelled-fetch", operation: "Fetch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        listener?.({ operationId: "cancelled-fetch", operation: "Fetch", phase: "Failed", errorKind: "Cancelled", current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        return "cancelled-fetch";
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.fetchRemote("origin"));

    expect(result.current.state.transfer).toBeNull();
    expect(result.current.state.error).toBe("Fetch cancelled.");
    expect(result.current.state.pending).toBe(false);
  });

  it("guides a fetch missing an HTTPS credential toward saving a token", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchRemote: async () => {
        listener?.({ operationId: "credential-fetch", operation: "Fetch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        listener?.({
          operationId: "credential-fetch",
          operation: "Fetch",
          phase: "Failed",
          errorKind: "MissingCredential",
          current: 0,
          total: 0,
          receivedBytes: 0,
          message: null,
          hookOutput: null,
        });
        return "credential-fetch";
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.fetchRemote("origin"));

    expect(result.current.state.error).toBe("Save an HTTPS token for this remote before retrying.");
  });

  // A fetch answers its operation id at once and reports a failure only through its terminal
  // event, so a rejected fetch request is shown like any failed request (#496: the old "Fetch
  // failed" rejection is gone).
  it("shows a rejected fetch request's error", async () => {
    const client = transferClient({
      fetchRemote: async () => {
        throw new RepoError("WorkerStopped", "worker thread stopped");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.fetchRemote("origin"));

    expect(result.current.state.error).toBe(
      "Connection to this repository was lost. Close and reopen the repository to reconnect.",
    );
    expect(result.current.state.pending).toBe(false);
  });

  it("renders safe keychain and SSH-agent transfer remediation without provider diagnostics", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => { listener = next; return () => {}; },
      fetchRemote: async () => {
        listener?.({ operationId: "keychain-fetch", operation: "Fetch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        listener?.({ operationId: "keychain-fetch", operation: "Fetch", phase: "Failed", errorKind: "CredentialStoreFailure", current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        return "keychain-fetch";
      },
      pushCurrentBranch: async () => {
        listener?.({ operationId: "agent-push", operation: "PushBranch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        listener?.({ operationId: "agent-push", operation: "PushBranch", phase: "Failed", errorKind: "SshAgentFailure", current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        return "agent-push";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.fetchRemote("origin"));
    expect(result.current.state.error).toBe("The operating-system credential store is unavailable. Unlock it and try again.");
    await act(() => result.current.pushCurrentBranch("origin"));
    expect(result.current.state.error).toBe("Load a key into your SSH agent and try again.");
    expect(result.current.state.error).not.toContain("test SSH agent was invoked");
  });

  it("guides a non-fast-forward push toward pull or history reconciliation", async () => {
    let listener: ((progress: import("../ipc/RepoClient").TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pushCurrentBranch: async () => {
        const operationId = "push-42";
        listener?.({
          operationId,
          operation: "PushBranch",
          phase: "Starting",
          errorKind: null,
          current: 0,
          total: 0,
          receivedBytes: 0,
          message: null,
          hookOutput: null,
        });
        listener?.({
          operationId,
          operation: "PushBranch",
          phase: "Failed",
          errorKind: "NonFastForward",
          current: 0,
          total: 0,
          receivedBytes: 0,
          message: null,
          hookOutput: null,
        });
        return operationId;
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.pushCurrentBranch("origin"));

    expect(result.current.state.error).toBe(
      "Push was rejected because the remote has newer commits. Pull or reconcile history, then try again.",
    );
    expect(result.current.state.error).not.toBe("Fetch failed");
  });

  it("passes the dialog's target commit to createTag", async () => {
    const createTag = vi.fn(async () => {});
    const { result } = renderHook(() => useAppState(transferClient({ createTag }), TEST_REPO_PATH));
    await act(() => result.current.refresh());

    act(() => result.current.openDialog({ kind: "createTag", commitId: "abc123" }));
    expect(result.current.state.dialog).toEqual({ kind: "createTag", commitId: "abc123" });
    await act(() => result.current.createTag("v1", "notes", "abc123"));

    expect(createTag).toHaveBeenCalledWith(TEST_REPO_PATH, "v1", "notes", "abc123");
    act(() => result.current.closeDialog("createTag"));
    expect(result.current.state.dialog).toBeNull();
  });

  const progress = (phase: "Starting" | "Completed" | "Failed", errorKind: TransferProgress["errorKind"] = null): TransferProgress => ({
    operationId: "delete-remote-7",
    operation: "DeleteRemoteTag",
    phase,
    errorKind,
    current: 0,
    total: 0,
    receivedBytes: 0,
    message: null,
    hookOutput: null,
  });

  it.each([true, false])("deletes the local tag after a remote tag delete lands only when asked (%s)", async (deleteLocal) => {
    let listener: ((progress: TransferProgress) => void) | null = null;
    const deleteRemoteTag = vi.fn(async () => "delete-remote-7");
    const deleteTag = vi.fn(async () => {});
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      deleteRemoteTag,
      deleteTag,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    act(() => result.current.openDialog({ kind: "deleteRemoteTag", tagName: "v1" }));
    expect(result.current.state.dialog).toEqual({ kind: "deleteRemoteTag", tagName: "v1" });

    await act(() => result.current.deleteRemoteTag("origin", "v1", deleteLocal));
    expect(deleteRemoteTag).toHaveBeenCalledWith(TEST_REPO_PATH, "origin", "v1", false);
    expect(result.current.state.dialog).toBeNull();
    expect(deleteTag).not.toHaveBeenCalled();

    await act(async () => listener?.(progress("Completed")));

    await waitFor(() => expect(result.current.state.pending).toBe(false));
    if (deleteLocal) await waitFor(() => expect(deleteTag).toHaveBeenCalledWith(TEST_REPO_PATH, "v1"));
    else expect(deleteTag).not.toHaveBeenCalled();
  });

  it("keeps the local tag when the remote tag delete fails, and reports the refusal", async () => {
    let listener: ((progress: TransferProgress) => void) | null = null;
    const deleteTag = vi.fn(async () => {});
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      deleteRemoteTag: async () => "delete-remote-7",
      deleteTag,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.deleteRemoteTag("origin", "v1", true));
    await act(async () => listener?.(progress("Failed", "RejectedRemoteRef")));

    expect(result.current.state.error).toBe("The remote refused to delete the tag.");
    expect(deleteTag).not.toHaveBeenCalled();
  });

  it("retries a remote tag delete without hooks, keeping the also-delete-locally choice", async () => {
    let listener: ((progress: TransferProgress) => void) | null = null;
    const deleteRemoteTag = vi.fn(async () => "delete-remote-7");
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      deleteRemoteTag,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.deleteRemoteTag("origin", "v1", true));
    await act(async () => listener?.({ ...progress("Failed", "HookFailed"), hookOutput: "no" }));
    expect(result.current.state.hookFailure?.retry).toEqual({
      kind: "push",
      push: { operation: "DeleteRemoteTag", remoteName: "origin", tagName: "v1", deleteLocal: true },
    });

    await act(() => result.current.retryWithoutHooks(result.current.state.hookFailure!.retry));
    expect(deleteRemoteTag).toHaveBeenLastCalledWith(TEST_REPO_PATH, "origin", "v1", true);
  });

  describe("the running transfer's subject and closing toast (#659, #661)", () => {
    const event = (operationId: string, operation: TransferProgress["operation"], phase: TransferProgress["phase"]): TransferProgress => ({
      operationId, operation, phase, errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null,
    });

    it("names a push from its request until it completes, then hands it to the toast", async () => {
      let listener: ((progress: TransferProgress) => void) | null = null;
      let reply: ((id: string) => void) | null = null;
      const client = transferClient({
        getCurrentUpstream: async () => ({ ...upstream, ahead: 2, behind: 0 }),
        subscribeTransferProgress: (next) => {
          listener = next;
          return () => {};
        },
        pushCurrentBranch: () => new Promise<string>((resolve) => (reply = resolve)),
      });

      const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
      await act(() => result.current.refresh());
      await act(async () => {
        void result.current.pushCurrentBranch("origin");
      });
      // Before the backend answers: named, busy, and the reason says what it waits for.
      expect(result.current.state.transferSubject).toEqual({
        kind: "push", localBranch: "main", target: "origin/main", ahead: 2, setUpstream: false, force: false,
      });
      expect(result.current.state.transfer).toBeNull();

      await act(async () => reply?.("push-1"));
      await act(async () => listener?.(event("push-1", "PushBranch", "Completed")));
      await waitFor(() => expect(result.current.state.transferSubject).toBeNull());
      expect(result.current.state.pending).toBe(false);
      expect(result.current.state.transferOutcome?.subject).toMatchObject({ kind: "push", target: "origin/main" });
    });

    it("clears the subject when a transfer fails, with no toast", async () => {
      let listener: ((progress: TransferProgress) => void) | null = null;
      const client = transferClient({
        subscribeTransferProgress: (next) => {
          listener = next;
          return () => {};
        },
        fetchRemote: async () => {
          listener?.(event("fetch-1", "Fetch", "Starting"));
          listener?.({ ...event("fetch-1", "Fetch", "Failed"), errorKind: "Cancelled" });
          return "fetch-1";
        },
      });

      const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
      await act(() => result.current.refresh());
      await act(() => result.current.fetchRemote("origin"));
      expect(result.current.state.transferSubject).toBeNull();
      expect(result.current.state.transferOutcome).toBeNull();
      expect(result.current.state.error).toBe("Fetch cancelled.");
    });

    it("clears the subject when the request itself is refused", async () => {
      const client = transferClient({
        fetchRemote: async () => {
          throw new RepoError("Other", "no such remote");
        },
      });
      const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
      await act(() => result.current.refresh());
      await act(() => result.current.fetchRemote("gone"));
      expect(result.current.state.transferSubject).toBeNull();
      expect(result.current.state.pending).toBe(false);
    });

    it("gives a partial Fetch all its error, not a toast", async () => {
      let listener: ((progress: TransferProgress) => void) | null = null;
      const client = transferClient({
        subscribeTransferProgress: (next) => {
          listener = next;
          return () => {};
        },
        fetchAllRemotes: async () => {
          listener?.(event("fetch-all-1", "FetchAll", "Starting"));
          listener?.({ ...event("fetch-all-1", "FetchAll", "RemoteFailed"), remoteName: "fork" });
          listener?.(event("fetch-all-1", "FetchAll", "Completed"));
          return "fetch-all-1";
        },
      });
      const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
      await act(() => result.current.refresh());
      await act(() => result.current.fetchAllRemotes());
      await waitFor(() => expect(result.current.state.transferSubject).toBeNull());
      expect(result.current.state.transferOutcome).toBeNull();
      expect(result.current.state.error).toContain("Could not fetch from fork.");
    });

    it("leaves a pull's toast to its outcome, and clears its subject", async () => {
      let listener: ((progress: TransferProgress) => void) | null = null;
      const client = transferClient({
        subscribeTransferProgress: (next) => {
          listener = next;
          return () => {};
        },
        pullCurrentUpstream: async () => {
          listener?.(event("pull-1", "Pull", "Starting"));
          listener?.(event("pull-1", "Pull", "Completed"));
          return { kind: "UpToDate" };
        },
      });
      const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
      await act(() => result.current.refresh());
      await act(() => result.current.pullCurrentUpstream());
      await waitFor(() => expect(result.current.state.transfer).toBeNull());
      expect(result.current.state.transferSubject).toBeNull();
      expect(result.current.state.transferOutcome).toBeNull();
      expect(result.current.state.pullOutcome).toEqual({ kind: "UpToDate" });
    });

    it("names the branch and target of a Push dialog push", async () => {
      const client = transferClient({ pushBranch: () => new Promise<string>(() => {}) });
      const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
      await act(() => result.current.refresh());
      await act(async () => {
        void result.current.pushBranch("origin", "feature", "topic", true);
      });
      expect(result.current.state.transferSubject).toEqual({
        kind: "push", localBranch: "feature", target: "origin/topic", ahead: null, setUpstream: true, force: false,
      });
    });
  });

  it("picks a running transfer up again when its tab comes back, and ends it once the worker answers (#659)", async () => {
    resetDetachedTransfers();
    let listener: ((progress: TransferProgress) => void) | null = null;
    let headInfoGate: (() => void) | null = null;
    let gated = false;
    const base = transferClient();
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchRemote: async () => {
        listener?.({ operationId: "fetch-9", operation: "Fetch", phase: "Starting", errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null });
        return "fetch-9";
      },
      // The remounted tab's probe waits behind the transfer, as the serial worker makes it.
      getHeadInfo: async (path) => {
        if (gated) await new Promise<void>((resolve) => (headInfoGate = resolve));
        return base.getHeadInfo(path);
      },
    });

    const first = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => first.result.current.refresh());
    await act(() => first.result.current.fetchRemote("origin"));
    expect(first.result.current.state.transferSubject).toEqual({ kind: "fetch", remoteName: "origin" });
    first.unmount();

    gated = true;
    const second = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await waitFor(() => expect(second.result.current.state.transferSubject).toEqual({ kind: "fetch", remoteName: "origin" }));
    expect(second.result.current.state.pending).toBe(true);
    expect(second.result.current.state.transfer).toMatchObject({ operationId: "fetch-9" });

    // Its events are followed again.
    await act(async () =>
      listener?.({ operationId: "fetch-9", operation: "Fetch", phase: "Receiving", errorKind: null, current: 1, total: 2, receivedBytes: 1, message: null, hookOutput: null }),
    );
    expect(second.result.current.state.transfer).toMatchObject({ phase: "Receiving" });

    // The terminal event was missed: the answer of a read sent after it ends the transfer.
    await act(async () => headInfoGate?.());
    await waitFor(() => expect(second.result.current.state.transferSubject).toBeNull());
    expect(second.result.current.state.pending).toBe(false);
    expect(second.result.current.state.transfer).toBeNull();

    // Nothing is left to restore after that.
    second.unmount();
    gated = false;
    const third = renderHook(() => useAppState(client, TEST_REPO_PATH));
    expect(third.result.current.state.transferSubject).toBeNull();
  });

  it("keeps a running transfer through renders that pass a new client object", async () => {
    resetDetachedTransfers();
    let headInfoCalls = 0;
    const overrides = {
      fetchRemote: async () => "fetch-1",
      getHeadInfo: async (path: string) => {
        headInfoCalls += 1;
        return transferClient().getHeadInfo(path);
      },
    };
    // A new client each render, as callers that build one inline do.
    const { result, rerender } = renderHook(() => useAppState(transferClient(overrides), TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const before = headInfoCalls;
    await act(() => result.current.fetchRemote("origin"));
    rerender();
    rerender();
    // No save-and-restore cycle: no probe reads, still the same transfer.
    expect(headInfoCalls).toBe(before);
    expect(result.current.state.transferSubject).toEqual({ kind: "fetch", remoteName: "origin" });
    expect(result.current.state.pending).toBe(true);
  });

  it("is not loaded until its first refresh has answered (#660)", async () => {
    const { result } = renderHook(() => useAppState(transferClient(), TEST_REPO_PATH));
    expect(result.current.state.loaded).toBe(false);
    await act(() => result.current.refresh());
    expect(result.current.state.loaded).toBe(true);
  });

  it("counts a failed first refresh as loaded, so its error shows instead of placeholders", async () => {
    const client = transferClient({
      getStatus: async () => {
        throw new RepoError("Other", "boom");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    expect(result.current.state.loaded).toBe(true);
    expect(result.current.state.error).not.toBeNull();
  });
  // #411: the transfer ending must not clear `pending` for a mutation still running.
  it("keeps pending when a fetch ends while a mutation still runs", async () => {
    let listener: ((progress: TransferProgress) => void) | null = null;
    const event = (phase: "Starting" | "Completed") => ({
      operationId: "fetch-all-1", operation: "FetchAll" as const, phase, errorKind: null, current: 0, total: 0, receivedBytes: 0, message: null, hookOutput: null,
    });
    let resolveCommit: () => void = () => {};
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchAllRemotes: async () => {
        listener?.(event("Starting"));
        return "fetch-all-1";
      },
      commit: () => new Promise((resolve) => {
        resolveCommit = () => resolve({ kind: "Committed", commitId: "c0ffee" });
      }),
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.fetchAllRemotes());
    let committing!: Promise<boolean>;
    act(() => {
      committing = result.current.commit("message", false);
    });

    await act(async () => listener?.(event("Completed")));
    await waitFor(() => expect(result.current.state.transfer).toBeNull());
    expect(result.current.state.pending).toBe(true);

    await act(async () => {
      resolveCommit();
      await committing;
    });
    expect(result.current.state.pending).toBe(false);
  });
});
