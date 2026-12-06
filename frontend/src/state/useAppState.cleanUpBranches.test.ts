import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { BranchInfo, UndoOutcome } from "../ipc/RepoClient";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

// #1318: Clean up branches deletes several branches in one step; the saved graph selection loses
// them, and an Undo of that step puts them back into it.

function cleanupClient(names: string[], selection: string[] | null) {
  const repo = { branches: [...names], saved: selection, deleted: [] as string[] };
  const done = (label: string): UndoOutcome => ({ kind: "Done", label });
  const deleteBranches = vi.fn(async (_path: string, gone: string[]) => {
    repo.deleted = gone;
    repo.branches = repo.branches.filter((name) => !gone.includes(name));
  });
  const client = transferClient({
    listBranches: async (): Promise<BranchInfo[]> => repo.branches.map((name, index) => ({ name, isCurrent: index === 0 })),
    getGraphBranchSelection: async () => repo.saved,
    setGraphBranchSelection: async (_path: string, local: string[]) => {
      repo.saved = local;
    },
    clearGraphBranchSelection: async () => {
      repo.saved = null;
    },
    deleteBranches,
    undo: async () => {
      repo.branches = [...repo.branches, ...repo.deleted];
      return done(`Delete ${repo.deleted.length} branches`);
    },
  });
  return { client, repo, deleteBranches };
}

describe("useAppState — deleteBranches (#1318)", () => {
  it("deletes the branches in one call and drops them from the saved selection", async () => {
    const { client, repo, deleteBranches } = cleanupClient(["main", "a", "b", "c"], ["main", "a", "b"]);
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.deleteBranches(["a", "b"]));

    expect(deleteBranches).toHaveBeenCalledWith(TEST_REPO_PATH, ["a", "b"]);
    expect(repo.saved).toEqual(["main"]);
    expect(result.current.state.branches.map((branch) => branch.name)).toEqual(["main", "c"]);
  });

  it("undoing the step puts the branches back into the saved selection", async () => {
    const { client, repo } = cleanupClient(["main", "a", "b", "c"], ["main", "a", "b"]);
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    await act(() => result.current.deleteBranches(["a", "b"]));

    await act(async () => {
      await result.current.undo();
    });

    expect(repo.saved).toEqual(["main", "a", "b"]);
  });

  it("reads the cleanup candidates and the tip times through the client", async () => {
    const cleanup = { target: "refs/heads/main", targets: ["refs/heads/main"], merged: ["a"], gone: [] };
    const times = [{ refName: "refs/heads/main", time: 5 }];
    const branchCleanup = vi.fn().mockResolvedValue(cleanup);
    const listBranchTipTimes = vi.fn().mockResolvedValue(times);
    const client = transferClient({ branchCleanup, listBranchTipTimes });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await expect(result.current.branchCleanup("refs/heads/main")).resolves.toEqual(cleanup);
    expect(branchCleanup).toHaveBeenCalledWith(TEST_REPO_PATH, "refs/heads/main");
    await expect(result.current.listBranchTipTimes()).resolves.toEqual(times);
  });
});
