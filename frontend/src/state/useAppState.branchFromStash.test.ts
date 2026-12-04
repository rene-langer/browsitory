import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { RepoClient } from "../ipc/RepoClient";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

const stash = { index: 1, message: "On main: wip", commitId: "s1", branch: "main", timestamp: 1700000000, fileCount: 1, hasStagedChanges: true };
const top = { ...stash, index: 0, message: "On main: newer", commitId: "s0" };

// #1300: Branch from stash creates the branch, switches and pops the stash, from its dialog.
describe("branchFromStash (#1300)", () => {
  it("sends the listed stash's index and commit, records the pop and closes the dialog", async () => {
    const branchFromStash = vi.fn<RepoClient["branchFromStash"]>(async () => ({ kind: "Applied" }));
    const client = transferClient({ listStashes: async () => [top, stash], branchFromStash });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    act(() => result.current.openDialog({ kind: "branchFromStash", commitId: "s1" }));
    act(() => result.current.selectRow({ commitId: "s1" }));

    let failure: string | null = "unset";
    await act(async () => {
      failure = await result.current.branchFromStash(1, "rescue");
    });

    expect(failure).toBeNull();
    expect(branchFromStash).toHaveBeenCalledWith(TEST_REPO_PATH, "rescue", 1, "s1");
    expect(result.current.state.dialog).toBeNull();
    expect(result.current.state.selectedRow).toBe("uncommitted");
    expect(result.current.state.stashOutcome).toEqual({ action: "pop", outcome: { kind: "Applied" } });
  });

  it("keeps the dialog open with the failure, not in the banner", async () => {
    const client = transferClient({
      listStashes: async () => [top, stash],
      branchFromStash: async () => {
        throw new Error("Your local changes would be overwritten by switching to rescue. Commit or stash them first.");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    act(() => result.current.openDialog({ kind: "branchFromStash", commitId: "s1" }));

    let failure: string | null = null;
    await act(async () => {
      failure = await result.current.branchFromStash(1, "rescue");
    });

    expect(failure).toContain("Your local changes would be overwritten by switching to rescue.");
    expect(result.current.state.dialog).toEqual({ kind: "branchFromStash", commitId: "s1" });
  });

  it("refuses a stash missing from the list without calling the backend", async () => {
    const branchFromStash = vi.fn<RepoClient["branchFromStash"]>();
    const client = transferClient({ listStashes: async () => [top], branchFromStash });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    let failure: string | null = null;
    await act(async () => {
      failure = await result.current.branchFromStash(3, "rescue");
    });

    expect(failure).toBe("The stash list changed; refresh and try again.");
    expect(branchFromStash).not.toHaveBeenCalled();
  });
});
