import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { TransferProgress } from "../ipc/RepoClient";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient, progress } from "./useAppStateTestClient";

describe("useAppState — refs and remotes (4b)", () => {
  it("opens Push to… instead of pushing when push.default does not choose a target", async () => {
    const pushCurrentBranch = vi.fn(async () => "push-1");
    const client = transferClient({
      listBranches: async () => [{ name: "fx", isCurrent: true }],
      getCurrentUpstream: async () => ({ localBranch: "fx", remoteName: "origin", remoteBranch: "feature-x", pushBranch: null }),
      pushCurrentBranch,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushCurrentBranch("origin"));

    expect(pushCurrentBranch).not.toHaveBeenCalled();
    expect(result.current.state.dialog).toEqual({ kind: "push", localBranch: "fx" });
  });

  it("pushes to the upstream's push remote and names its branch there (#1295)", async () => {
    const pushCurrentBranch = vi.fn(() => new Promise<string>(() => {}));
    const client = transferClient({
      listBranches: async () => [{ name: "fx", isCurrent: true }],
      getCurrentUpstream: async () => ({
        localBranch: "fx",
        remoteName: "origin",
        remoteBranch: "main",
        ahead: 3,
        behind: 0,
        pushRemote: "fork",
        pushBranch: "fx",
      }),
      pushCurrentBranch,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(async () => {
      void result.current.pushCurrentBranch("fork");
    });

    expect(pushCurrentBranch).toHaveBeenCalledWith(TEST_REPO_PATH, "fork", false);
    expect(result.current.state.dialog).toBeNull();
    // The ahead count is against origin/main, not what goes to fork.
    expect(result.current.state.transferSubject).toEqual({
      kind: "push", localBranch: "fx", target: "fork/fx", ahead: null, setUpstream: false, force: false,
    });
  });

  it("opens Push to… when push.default chooses no target on the push remote (#1295)", async () => {
    const pushCurrentBranch = vi.fn(async () => "push-1");
    const client = transferClient({
      listBranches: async () => [{ name: "fx", isCurrent: true }],
      getCurrentUpstream: async () => ({
        localBranch: "fx",
        remoteName: "fork",
        remoteBranch: "main",
        pushRemote: "origin",
        pushBranch: null,
      }),
      pushCurrentBranch,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushCurrentBranch("origin"));

    expect(pushCurrentBranch).not.toHaveBeenCalled();
    expect(result.current.state.dialog).toEqual({ kind: "push", localBranch: "fx" });
  });

  it("publishes a branch without an upstream where push.autoSetupRemote sends it (#1296)", async () => {
    const pushCurrentBranch = vi.fn(() => new Promise<string>(() => {}));
    const base = transferClient();
    const client = transferClient({
      listBranches: async () => [{ name: "fresh", isCurrent: true }],
      getCurrentUpstream: async () => null,
      getHeadInfo: async (path) => ({ ...(await base.getHeadInfo(path)), autoPushRemote: "fork" }),
      pushCurrentBranch,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(async () => {
      void result.current.pushCurrentBranch("fork");
    });

    expect(pushCurrentBranch).toHaveBeenCalledWith(TEST_REPO_PATH, "fork", false);
    expect(result.current.state.transferSubject).toEqual({
      kind: "push", localBranch: "fresh", target: "fork/fresh", ahead: null, setUpstream: true, force: false,
    });
  });

  it("treats an upstream without pushBranch like push.default=simple", async () => {
    const pushCurrentBranch = vi.fn(async () => "push-1");
    const client = transferClient({
      listBranches: async () => [{ name: "fx", isCurrent: true }],
      getCurrentUpstream: async () => ({ localBranch: "fx", remoteName: "origin", remoteBranch: "feature-x" }),
      pushCurrentBranch,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushCurrentBranch("origin"));

    expect(pushCurrentBranch).not.toHaveBeenCalled();
    expect(result.current.state.dialog).toEqual({ kind: "push", localBranch: "fx" });
  });

  it("pushes when push.default resolves the differently named upstream", async () => {
    const pushCurrentBranch = vi.fn(async () => "push-1");
    const client = transferClient({
      listBranches: async () => [{ name: "fx", isCurrent: true }],
      getCurrentUpstream: async () => ({
        localBranch: "fx",
        remoteName: "origin",
        remoteBranch: "feature-x",
        pushBranch: "feature-x",
      }),
      pushCurrentBranch,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushCurrentBranch("origin"));

    expect(pushCurrentBranch).toHaveBeenCalledWith(TEST_REPO_PATH, "origin", false);
    expect(result.current.state.dialog).toBeNull();
  });

  it("offers no force push for a rejected push to an upstream push.default does not resolve", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      listBranches: async () => [{ name: "fx", isCurrent: true }],
      getCurrentUpstream: async () => ({ localBranch: "fx", remoteName: "origin", remoteBranch: "feature-x", pushBranch: null }),
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pushBranch: async () => {
        listener?.(progress("push-12", "PushBranch", "Starting"));
        listener?.(progress("push-12", "PushBranch", "Failed", { errorKind: "NonFastForward" }));
        return "push-12";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushBranch("origin", "fx", "feature-x", false));

    expect(result.current.state.forcePushOffer).toBeNull();
  });

  it("names the failed remotes after a partial fetch all, once the refresh lands", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchAllRemotes: async () => {
        listener?.(progress("fetch-all-1", "FetchAll", "Starting"));
        listener?.(progress("fetch-all-1", "FetchAll", "RemoteFailed", { errorKind: "TransferFailed", remoteName: "backup" }));
        listener?.(progress("fetch-all-1", "FetchAll", "Completed"));
        return "fetch-all-1";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.fetchAllRemotes());
    await act(async () => {});

    expect(result.current.state.error).toBe("Could not fetch from backup. The other remotes were fetched.");
    expect(result.current.state.transfer).toBeNull();
    expect(result.current.state.pending).toBe(false);
  });

  it("reports a fetch all where every remote failed", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchAllRemotes: async () => {
        listener?.(progress("fetch-all-2", "FetchAll", "Starting"));
        listener?.(progress("fetch-all-2", "FetchAll", "RemoteFailed", { errorKind: "TransferFailed", remoteName: "a" }));
        listener?.(progress("fetch-all-2", "FetchAll", "RemoteFailed", { errorKind: "MissingCredential", remoteName: "b" }));
        listener?.(progress("fetch-all-2", "FetchAll", "Failed", { errorKind: "TransferFailed" }));
        return "fetch-all-2";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.fetchAllRemotes());

    expect(result.current.state.error).toBe(
      "Could not fetch from a, b. b: Save an HTTPS token for this remote before retrying.",
    );
  });

  it("adds the credential hint per remote after a partial fetch all", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchAllRemotes: async () => {
        listener?.(progress("fetch-all-4", "FetchAll", "Starting"));
        listener?.(progress("fetch-all-4", "FetchAll", "RemoteFailed", { errorKind: "SshAgentFailure", remoteName: "ssh" }));
        listener?.(progress("fetch-all-4", "FetchAll", "RemoteFailed", { errorKind: "CredentialStoreFailure", remoteName: "https" }));
        listener?.(progress("fetch-all-4", "FetchAll", "RemoteFailed", { errorKind: "TransferFailed", remoteName: "dead" }));
        listener?.(progress("fetch-all-4", "FetchAll", "Completed"));
        return "fetch-all-4";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.fetchAllRemotes());
    await act(async () => {});

    expect(result.current.state.error).toBe(
      "Could not fetch from ssh, https, dead. The other remotes were fetched. " +
        "ssh: Load a key into your SSH agent and try again. " +
        "https: The operating-system credential store is unavailable. Unlock it and try again.",
    );
  });

  it("reports a cancelled fetch all as cancelled", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      fetchAllRemotes: async () => {
        listener?.(progress("fetch-all-3", "FetchAll", "Starting"));
        listener?.(progress("fetch-all-3", "FetchAll", "RemoteFailed", { errorKind: "TransferFailed", remoteName: "a" }));
        listener?.(progress("fetch-all-3", "FetchAll", "Failed", { errorKind: "Cancelled" }));
        return "fetch-all-3";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.fetchAllRemotes());

    expect(result.current.state.error).toBe("Fetch cancelled.");
  });

  it("explains a refused or cancelled remote branch delete", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    let errorKind: TransferProgress["errorKind"] = "RejectedRemoteRef";
    const client = transferClient({
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      deleteRemoteBranch: async () => {
        listener?.(progress("delete-remote-1", "DeleteRemoteBranch", "Starting"));
        listener?.(progress("delete-remote-1", "DeleteRemoteBranch", "Failed", { errorKind }));
        return "delete-remote-1";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.deleteRemoteBranch("origin", "topic"));
    expect(result.current.state.error).toBe("The remote refused to delete the branch.");
    errorKind = "Cancelled";
    await act(() => result.current.deleteRemoteBranch("origin", "topic"));
    expect(result.current.state.error).toBe("Delete cancelled.");
    errorKind = "TransferFailed";
    await act(() => result.current.deleteRemoteBranch("origin", "topic"));
    expect(result.current.state.error).toBe(
      "Couldn't delete origin/topic. Check the remote and your connection, then try again.",
    );
  });

  it("passes the prune preference to every fetch once it is set, and null before", async () => {
    localStorage.clear();
    const fetchRemote = vi.fn(async () => "fetch-1");
    const fetchAllRemotes = vi.fn(async () => "fetch-all-1");
    const client = transferClient({ fetchRemote, fetchAllRemotes });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    expect(result.current.state.fetchPrune).toBeNull();
    await act(() => result.current.fetchRemote("origin"));
    await act(() => result.current.fetchAllRemotes());
    expect(fetchRemote).toHaveBeenLastCalledWith(TEST_REPO_PATH, "origin", null);
    expect(fetchAllRemotes).toHaveBeenLastCalledWith(TEST_REPO_PATH, null);

    act(() => result.current.setFetchPrune(true));
    await act(() => result.current.fetchRemote("origin"));
    await act(() => result.current.fetchAllRemotes());
    expect(fetchRemote).toHaveBeenLastCalledWith(TEST_REPO_PATH, "origin", true);
    expect(fetchAllRemotes).toHaveBeenLastCalledWith(TEST_REPO_PATH, true);
    expect(result.current.state.fetchPrune).toBe(true);
    expect(localStorage.getItem(`fetch-prune:${TEST_REPO_PATH}`)).toBe("on");

    act(() => result.current.setFetchPrune(false));
    await act(() => result.current.fetchRemote("origin"));
    expect(fetchRemote).toHaveBeenLastCalledWith(TEST_REPO_PATH, "origin", false);
    localStorage.clear();
  });

  it("starts from the persisted prune preference for this repo", async () => {
    localStorage.setItem(`fetch-prune:${TEST_REPO_PATH}`, "off");
    const fetchRemote = vi.fn(async () => "fetch-1");
    const { result } = renderHook(() => useAppState(transferClient({ fetchRemote }), TEST_REPO_PATH));
    await act(() => result.current.refresh());

    expect(result.current.state.fetchPrune).toBe(false);
    await act(() => result.current.fetchRemote("origin"));
    expect(fetchRemote).toHaveBeenLastCalledWith(TEST_REPO_PATH, "origin", false);
    localStorage.clear();
  });

  it("offers no force push after a rejected push of another branch", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      listBranches: async () => [
        { name: "main", isCurrent: true },
        { name: "topic", isCurrent: false },
      ],
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pushBranch: async () => {
        listener?.(progress("push-9", "PushBranch", "Starting"));
        listener?.(progress("push-9", "PushBranch", "Failed", { errorKind: "NonFastForward" }));
        return "push-9";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushBranch("origin", "topic", "topic", false));

    expect(result.current.state.forcePushOffer).toBeNull();
    expect(result.current.state.error).toMatch(/Push was rejected/);
  });

  it("offers no force push after a rejected push of the current branch to another remote branch name", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      // Default upstream: main tracks origin/main, so force push would target origin/main.
      listBranches: async () => [{ name: "main", isCurrent: true }],
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pushBranch: async () => {
        listener?.(progress("push-11", "PushBranch", "Starting"));
        listener?.(progress("push-11", "PushBranch", "Failed", { errorKind: "NonFastForward" }));
        return "push-11";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushBranch("origin", "main", "elsewhere", false));

    expect(result.current.state.forcePushOffer).toBeNull();
  });

  it("offers force push after a rejected same-name push of the current branch", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      listBranches: async () => [{ name: "main", isCurrent: true }],
      getCurrentUpstream: async () => null,
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      pushBranch: async () => {
        listener?.(progress("push-10", "PushBranch", "Starting"));
        listener?.(progress("push-10", "PushBranch", "Failed", { errorKind: "NonFastForward" }));
        return "push-10";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushBranch("origin", "main", "main", true));

    expect(result.current.state.forcePushOffer).toEqual({ remoteName: "origin" });
  });

  it("names the leased upstream branch when a force push with a renamed upstream is stale", async () => {
    let listener: ((p: TransferProgress) => void) | null = null;
    const client = transferClient({
      listBranches: async () => [{ name: "fx", isCurrent: true }],
      getCurrentUpstream: async () => ({
        localBranch: "fx",
        remoteName: "origin",
        remoteBranch: "feature-x",
        pushBranch: "feature-x",
      }),
      subscribeTransferProgress: (next) => {
        listener = next;
        return () => {};
      },
      forcePushCurrentBranch: async () => {
        listener?.(progress("force-push-1", "ForcePushBranch", "Starting"));
        listener?.(progress("force-push-1", "ForcePushBranch", "Failed", { errorKind: "StaleLease" }));
        return "force-push-1";
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.forcePushCurrentBranch("origin"));

    expect(result.current.state.error).toMatch(/^origin\/feature-x changed since your last fetch/);
  });

  it("closes the push and delete dialogs when their transfer starts", async () => {
    const client = transferClient({});
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    act(() => result.current.openDialog({ kind: "push", localBranch: "topic" }));
    expect(result.current.state.dialog).toEqual({ kind: "push", localBranch: "topic" });
    act(() => result.current.closeDialog("push"));
    expect(result.current.state.dialog).toBeNull();
    act(() => result.current.openDialog({ kind: "push", localBranch: "topic" }));
    await act(() => result.current.pushBranch("origin", "topic", "topic", true));
    expect(result.current.state.dialog).toBeNull();

    const deleteDialog = { kind: "deleteRemoteBranch", remoteName: "origin", branchName: "topic" } as const;
    act(() => result.current.openDialog(deleteDialog));
    expect(result.current.state.dialog).toEqual(deleteDialog);
    act(() => result.current.closeDialog("deleteRemoteBranch"));
    expect(result.current.state.dialog).toBeNull();
    act(() => result.current.openDialog({ kind: "deleteRemoteBranch", remoteName: null, branchName: null }));
    await act(() => result.current.deleteRemoteBranch("origin", "topic"));
    expect(result.current.state.dialog).toBeNull();
  });

  it("openDialog/closeDialog toggle the remote dialog without calling the client", async () => {
    const client = transferClient({});
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const calls = Object.values(client).filter((fn) => vi.isMockFunction(fn)).map((fn) => fn.mock.calls.length);
    expect(result.current.state.dialog).toBeNull();
    act(() => result.current.openDialog({ kind: "remote", action: "credentials", remoteName: "origin" }));
    expect(result.current.state.dialog).toEqual({ kind: "remote", action: "credentials", remoteName: "origin" });
    act(() => result.current.closeDialog());
    expect(result.current.state.dialog).toBeNull();
    expect(Object.values(client).filter((fn) => vi.isMockFunction(fn)).map((fn) => fn.mock.calls.length)).toEqual(calls);
  });

  // #493: one dialog at a time, and a finishing action closes only its own.
  it("opening a dialog replaces the open one, and a closing kind leaves another kind open", async () => {
    const client = transferClient({});
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    act(() => result.current.openDialog({ kind: "merge", branchName: "feature" }));
    act(() => result.current.openDialog({ kind: "push", localBranch: "topic" }));
    expect(result.current.state.dialog).toEqual({ kind: "push", localBranch: "topic" });

    act(() => result.current.closeDialog("merge"));
    expect(result.current.state.dialog).toEqual({ kind: "push", localBranch: "topic" });
    await act(() => result.current.deleteRemoteBranch("origin", "topic"));
    expect(result.current.state.dialog).toEqual({ kind: "push", localBranch: "topic" });
  });

  it("keeps the open dialog, as the same object, through a refresh", async () => {
    const client = transferClient({});
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    act(() => result.current.openDialog({ kind: "remote", action: "edit", remoteName: "origin" }));
    const open = result.current.state.dialog;

    await act(() => result.current.refresh());

    expect(result.current.state.dialog).toBe(open);
  });

  it("removes a deleted branch from the saved graph selection", async () => {
    const setGraphBranchSelection = vi.fn(async () => {});
    const clearGraphBranchSelection = vi.fn(async () => {});
    const client = transferClient({
      listBranches: async () => [
        { name: "main", isCurrent: true },
        { name: "topic", isCurrent: false },
        { name: "other", isCurrent: false },
      ],
      getGraphBranchSelection: async () => ["main", "topic"],
      deleteBranch: async () => {},
      setGraphBranchSelection,
      clearGraphBranchSelection,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.deleteBranch("topic", false));

    expect(setGraphBranchSelection).toHaveBeenCalledWith(TEST_REPO_PATH, ["main"]);
    expect(clearGraphBranchSelection).not.toHaveBeenCalled();
  });

  // #402: a saved list of every remaining branch would hide later branches, and with one branch
  // left walk first parents only, so the selection is forgotten instead.
  it("deleting the only selected branch clears the selection, back to every branch", async () => {
    const setGraphBranchSelection = vi.fn(async () => {});
    const clearGraphBranchSelection = vi.fn(async () => {});
    const client = transferClient({
      listBranches: async () => [
        { name: "main", isCurrent: true },
        { name: "topic", isCurrent: false },
      ],
      getGraphBranchSelection: async () => ["topic"],
      deleteBranch: async () => {},
      setGraphBranchSelection,
      clearGraphBranchSelection,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.deleteBranch("topic", false));

    expect(clearGraphBranchSelection).toHaveBeenCalledWith(TEST_REPO_PATH);
    expect(setGraphBranchSelection).not.toHaveBeenCalled();
  });

  it("deleting a branch from a selection of every branch clears it", async () => {
    const setGraphBranchSelection = vi.fn(async () => {});
    const clearGraphBranchSelection = vi.fn(async () => {});
    const client = transferClient({
      listBranches: async () => [
        { name: "main", isCurrent: true },
        { name: "topic", isCurrent: false },
      ],
      getGraphBranchSelection: async () => ["main", "topic"],
      deleteBranch: async () => {},
      setGraphBranchSelection,
      clearGraphBranchSelection,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.deleteBranch("topic", false));

    expect(clearGraphBranchSelection).toHaveBeenCalledWith(TEST_REPO_PATH);
    expect(setGraphBranchSelection).not.toHaveBeenCalled();
  });

  it("leaves the selection alone when the delete fails", async () => {
    const setGraphBranchSelection = vi.fn(async () => {});
    const client = transferClient({
      listBranches: async () => [
        { name: "main", isCurrent: true },
        { name: "topic", isCurrent: false },
      ],
      getGraphBranchSelection: async () => ["topic"],
      deleteBranch: async () => {
        throw new Error("branch 'topic' has unmerged commits");
      },
      setGraphBranchSelection,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.deleteBranch("topic", false));

    expect(setGraphBranchSelection).not.toHaveBeenCalled();
  });

  it("does not report a successful rename or delete as failed when the selection update fails", async () => {
    const logFrontendError = vi.fn(async () => {});
    const client = transferClient({
      listBranches: async () => [
        { name: "main", isCurrent: true },
        { name: "topic", isCurrent: false },
        { name: "old", isCurrent: false },
      ],
      getGraphBranchSelection: async () => ["topic", "old"],
      renameBranch: async () => {},
      deleteBranch: async () => {},
      setGraphBranchSelection: async () => {
        throw new Error("config locked");
      },
      logFrontendError,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.renameBranch("topic", "feature"));
    expect(result.current.state.error).toBeNull();
    await act(() => result.current.deleteBranch("old", false));
    expect(result.current.state.error).toBeNull();

    expect(logFrontendError).toHaveBeenCalledTimes(2);
    expect(logFrontendError).toHaveBeenCalledWith(expect.stringContaining("graph branch selection"), expect.any(Error));
  });

  it("renames a branch inside the saved graph selection", async () => {
    const setGraphBranchSelection = vi.fn(async () => {});
    const client = transferClient({
      listBranches: async () => [
        { name: "main", isCurrent: true },
        { name: "topic", isCurrent: false },
      ],
      getGraphBranchSelection: async () => ["topic"],
      renameBranch: async () => {},
      setGraphBranchSelection,
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.renameBranch("topic", "feature"));

    expect(setGraphBranchSelection).toHaveBeenCalledWith(TEST_REPO_PATH, ["feature"]);
  });
});
