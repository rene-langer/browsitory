import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { RepoError, type UpstreamInfo } from "../ipc/RepoClient";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient, upstream } from "./useAppStateTestClient";

const ahead = (count: number): UpstreamInfo => ({ ...upstream, ahead: count, behind: 0, pushRemote: "origin", pushBranch: "main" });

/** A client whose upstream is `before` until the pull ran, then `after`. */
function syncClient(after: UpstreamInfo, overrides: Parameters<typeof transferClient>[0] = {}) {
  let pulled = false;
  const pushCurrentBranch = vi.fn(async () => "push-1");
  const client = transferClient({
    getCurrentUpstream: async () => (pulled ? after : { ...upstream, ahead: 1, behind: 2, pushRemote: "origin", pushBranch: "main" }),
    pullCurrentUpstream: async () => {
      pulled = true;
      return { kind: "FastForwarded", upstreamRef: "refs/remotes/origin/main" };
    },
    pushCurrentBranch,
    ...overrides,
  });
  return { client, pushCurrentBranch, markPulled: () => (pulled = true) };
}

describe("Sync (#1392)", () => {
  it("pulls, then pushes to the push remote when the branch is still ahead", async () => {
    const { client, pushCurrentBranch } = syncClient(ahead(1));
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.syncCurrentBranch());

    expect(pushCurrentBranch).toHaveBeenCalledWith(TEST_REPO_PATH, "origin", false);
    expect(result.current.state.transferSubject).toMatchObject({ kind: "push", target: "origin/main", sync: "Pulled origin/main" });
    expect(result.current.state.syncNotice).toBeNull();
  });

  it("doesn't push when the pull left nothing to push", async () => {
    const { client, pushCurrentBranch } = syncClient(ahead(0));
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.syncCurrentBranch());

    expect(pushCurrentBranch).not.toHaveBeenCalled();
    expect(result.current.state.pullOutcome).toEqual({ kind: "FastForwarded", upstreamRef: "refs/remotes/origin/main" });
  });

  it("names the sync in the pull's progress", async () => {
    let resolvePull: ((outcome: { kind: "UpToDate" }) => void) | null = null;
    const { client } = syncClient(ahead(0), {
      pullCurrentUpstream: () => new Promise((resolve) => (resolvePull = resolve)),
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    let sync: Promise<void> = Promise.resolve();
    act(() => {
      sync = result.current.syncCurrentBranch();
    });

    // While the pull runs.
    expect(result.current.state.transferSubject).toMatchObject({ kind: "pull", target: "origin/main", sync: "main" });
    await act(async () => {
      resolvePull?.({ kind: "UpToDate" });
      await sync;
    });
  });

  it("stops without pushing when the pull fails, and says so", async () => {
    const { client, pushCurrentBranch } = syncClient(ahead(1), {
      pullCurrentUpstream: async () => {
        throw new RepoError("DirtyWorktree", "the pull would overwrite your local changes to a.txt");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.syncCurrentBranch());

    expect(pushCurrentBranch).not.toHaveBeenCalled();
    expect(result.current.state.syncNotice?.message).toBe("Sync stopped: the pull didn't finish, so nothing was pushed.");
  });

  it("pushes once a diverged pull's rebase is done", async () => {
    const { client, pushCurrentBranch, markPulled } = syncClient(ahead(1), {
      pullCurrentUpstream: async () => ({ kind: "Diverged", upstreamRef: "refs/remotes/origin/main" }),
      pullRebase: async () => {
        markPulled();
        return { kind: "Done" };
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.syncCurrentBranch());
    expect(result.current.state.pendingPull).toEqual({ upstreamRef: "refs/remotes/origin/main" });
    expect(pushCurrentBranch).not.toHaveBeenCalled();

    await act(() => result.current.rebasePull("refs/remotes/origin/main"));

    expect(pushCurrentBranch).toHaveBeenCalledWith(TEST_REPO_PATH, "origin", false);
    expect(result.current.state.transferSubject).toMatchObject({ sync: "Rebased onto origin/main" });
  });

  it("stops when a diverged pull's rebase pauses on a conflict", async () => {
    const { client, pushCurrentBranch } = syncClient(ahead(1), {
      pullCurrentUpstream: async () => ({ kind: "Diverged", upstreamRef: "refs/remotes/origin/main" }),
      pullRebase: async () => ({ kind: "Conflicted", files: ["a.txt"] }),
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.syncCurrentBranch());

    await act(() => result.current.rebasePull("refs/remotes/origin/main"));

    expect(pushCurrentBranch).not.toHaveBeenCalled();
    expect(result.current.state.syncNotice?.message).toBe(
      "Sync stopped: finish the rebase, then push. Nothing was pushed.",
    );
  });

  it("stops when a diverged pull's merge leaves a merge to commit", async () => {
    const { client, pushCurrentBranch } = syncClient(ahead(1), {
      pullCurrentUpstream: async () => ({ kind: "Diverged", upstreamRef: "refs/remotes/origin/main" }),
      mergeBranch: async () => ({ kind: "Merged" }),
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.syncCurrentBranch());

    await act(() => result.current.mergePull("refs/remotes/origin/main"));

    expect(pushCurrentBranch).not.toHaveBeenCalled();
    expect(result.current.state.syncNotice?.message).toBe(
      "Sync stopped: commit the merge, then push. Nothing was pushed.",
    );
  });

  it("stops when the diverged pull's prompt is cancelled, and a later merge doesn't push", async () => {
    const { client, pushCurrentBranch } = syncClient(ahead(1), {
      pullCurrentUpstream: async () => ({ kind: "Diverged", upstreamRef: "refs/remotes/origin/main" }),
      mergeBranch: async () => ({ kind: "FastForwarded" }),
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.syncCurrentBranch());

    act(() => result.current.cancelPendingPull());

    expect(result.current.state.pendingPull).toBeNull();
    expect(result.current.state.syncNotice?.message).toBe("Sync stopped: the pull was cancelled, so nothing was pushed.");
    await act(() => result.current.mergePull("refs/remotes/origin/main"));
    expect(pushCurrentBranch).not.toHaveBeenCalled();
  });
});

describe("Push up to a commit (#1398) and Push notes (#1377)", () => {
  it("pushes a commit to the current branch's push target as its own transfer", async () => {
    const pushCommit = vi.fn(async () => "push-7");
    const client = transferClient({ pushCommit });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushCommit("origin", "abc1234def5678abc1234def5678abc1234def56", null));

    expect(pushCommit).toHaveBeenCalledWith(TEST_REPO_PATH, "origin", "abc1234def5678abc1234def5678abc1234def56", null, false);
    expect(result.current.state.transferSubject).toEqual({
      kind: "pushCommit",
      commit: "abc1234",
      target: "origin/main",
    });
  });

  it("pushes a commit to a named remote branch", async () => {
    const pushCommit = vi.fn(async () => "push-7");
    const client = transferClient({ pushCommit });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushCommit("fork", "abc1234def5678abc1234def5678abc1234def56", "review", true));

    expect(pushCommit).toHaveBeenCalledWith(TEST_REPO_PATH, "fork", "abc1234def5678abc1234def5678abc1234def56", "review", true);
    expect(result.current.state.transferSubject).toEqual({ kind: "pushCommit", commit: "abc1234", target: "fork/review" });
  });

  it("pushes notes as their own transfer", async () => {
    const pushNotes = vi.fn(async () => "push-8");
    const client = transferClient({ pushNotes });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.pushNotes("origin"));

    expect(pushNotes).toHaveBeenCalledWith(TEST_REPO_PATH, "origin", false);
    expect(result.current.state.transferSubject).toEqual({ kind: "pushNotes", remoteName: "origin" });
  });
});
