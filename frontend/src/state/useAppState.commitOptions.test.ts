import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CommitOutcome, RepoClient } from "../ipc/RepoClient";
import { writeRecordOrigin } from "../lib/commitOptions";
import { writeSignOff } from "../lib/signOff";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

const committed = async (): Promise<CommitOutcome> => ({ kind: "Committed", commitId: "c1" });

// #1349: Commit all and Commit with no changes reach the backend as `git commit -a` /
// `--allow-empty`, from the commit box and from a retry without hooks.
describe("Commit all and commit with no changes (#1349)", () => {
  afterEach(() => localStorage.clear());

  it("asks the backend to stage every tracked change for Commit all", async () => {
    const commit = vi.fn<RepoClient["commit"]>(committed);
    const { result } = renderHook(() => useAppState(transferClient({ commit }), TEST_REPO_PATH));

    await act(async () => void (await result.current.commit("msg", false, [], undefined, "all")));

    expect(commit).toHaveBeenCalledWith(TEST_REPO_PATH, "msg", false, [], false, { all: true });
  });

  it("asks for an empty commit, with the sign-off when it is on", async () => {
    writeSignOff(TEST_REPO_PATH, true);
    const commit = vi.fn<RepoClient["commit"]>(committed);
    const { result } = renderHook(() => useAppState(transferClient({ commit }), TEST_REPO_PATH));

    await act(async () => void (await result.current.commit("msg", false, [], undefined, "empty")));

    expect(commit).toHaveBeenCalledWith(TEST_REPO_PATH, "msg", false, [], true, { allowEmpty: true });
  });

  it("keeps an ordinary commit's call as it was", async () => {
    const commit = vi.fn<RepoClient["commit"]>(committed);
    const { result } = renderHook(() => useAppState(transferClient({ commit }), TEST_REPO_PATH));

    await act(async () => void (await result.current.commit("msg", false)));

    expect(commit).toHaveBeenCalledWith(TEST_REPO_PATH, "msg", false, []);
  });

  it("retries a failed Commit all without hooks as Commit all", async () => {
    const commit = vi
      .fn<RepoClient["commit"]>()
      .mockResolvedValueOnce({ kind: "HookFailed", hook: "pre-commit", output: "lint" })
      .mockResolvedValueOnce({ kind: "Committed", commitId: "c2" });
    const { result } = renderHook(() => useAppState(transferClient({ commit }), TEST_REPO_PATH));

    await act(async () => void (await result.current.commit("msg", false, [], undefined, "all")));
    const retry = result.current.state.hookFailure?.retry;
    expect(retry).toEqual({ kind: "commit", message: "msg", trailers: [], mode: "all" });
    await act(async () => {
      if (retry !== undefined) await result.current.retryWithoutHooks(retry);
    });

    expect(commit).toHaveBeenLastCalledWith(TEST_REPO_PATH, "msg", true, [], false, { all: true });
  });
});

// #1350: the repository's "record origin" choice goes with every cherry-pick, and the commit
// menu's "without committing" items reach `applyWithoutCommit`.
describe("Record origin and apply without committing (#1350)", () => {
  afterEach(() => localStorage.clear());

  it("asks a cherry-pick and a cherry-pick sequence to record their origin while it is on", async () => {
    writeRecordOrigin(TEST_REPO_PATH, true);
    const cherryPick = vi.fn(async () => ({ kind: "Committed", commitId: "n1" }) as const);
    const cherryPickMany = vi.fn(async () => ({ kind: "Completed" as const, applied: 2, skipped: [] }));
    const { result } = renderHook(() => useAppState(transferClient({ cherryPick, cherryPickMany }), TEST_REPO_PATH));

    await act(async () => {
      await result.current.cherryPick("c1");
      await result.current.cherryPickMany(["a", "b"]);
    });

    expect(cherryPick).toHaveBeenCalledWith(TEST_REPO_PATH, "c1", null, true);
    expect(cherryPickMany).toHaveBeenCalledWith(TEST_REPO_PATH, ["a", "b"], true);
  });

  it("is per repository", async () => {
    writeRecordOrigin("/elsewhere", true);
    const cherryPick = vi.fn(async () => ({ kind: "Committed", commitId: "n1" }) as const);
    const { result } = renderHook(() => useAppState(transferClient({ cherryPick }), TEST_REPO_PATH));

    await act(async () => void (await result.current.cherryPick("c1")));

    expect(cherryPick).toHaveBeenCalledWith(TEST_REPO_PATH, "c1", null);
  });

  it("applies commits without committing, recording the origin of a pick while it is on", async () => {
    writeRecordOrigin(TEST_REPO_PATH, true);
    const applyWithoutCommit = vi.fn<RepoClient["applyWithoutCommit"]>(async () => ({ kind: "Staged" }));
    const { result } = renderHook(() => useAppState(transferClient({ applyWithoutCommit }), TEST_REPO_PATH));

    let outcome: unknown = null;
    await act(async () => {
      outcome = await result.current.applyWithoutCommit("CherryPick", ["a", "b"], null);
      await result.current.applyWithoutCommit("Revert", ["m"], 1);
    });

    expect(outcome).toEqual({ kind: "Staged" });
    expect(applyWithoutCommit).toHaveBeenNthCalledWith(1, TEST_REPO_PATH, "CherryPick", ["a", "b"], null, true);
    expect(applyWithoutCommit).toHaveBeenNthCalledWith(2, TEST_REPO_PATH, "Revert", ["m"], 1, false);
  });

  // The MERGE_MSG a pick without committing leaves pre-fills the commit box, but no merge or
  // cherry-pick is in progress: nothing is blocked and there is nothing to abort.
  it("keeps a MERGE_MSG without a paused operation as the prepared message, not a merge's", async () => {
    const getMergeMessage = vi.fn(async () => "add g\n");
    const { result } = renderHook(() => useAppState(transferClient({ getMergeMessage }), TEST_REPO_PATH));

    await act(() => result.current.refresh());

    expect(result.current.state.mergeMessage).toBeNull();
    expect(result.current.state.preparedMessage).toBe("add g\n");
  });

  it("keeps a paused cherry-pick's MERGE_MSG as the operation's message", async () => {
    const getMergeMessage = vi.fn(async () => "add g\n");
    const getHeadInfo: RepoClient["getHeadInfo"] = async () => ({
      headId: "h",
      detachedAt: null,
      headPushed: false,
      operation: "CherryPick",
      operationLeftover: false,
      squashMessage: null,
      commitHooks: [],
      sequence: null,
      rebase: null,
      bisect: null,
      terminalSequence: null,
      terminalRebase: null,
    });
    const { result } = renderHook(() => useAppState(transferClient({ getMergeMessage, getHeadInfo }), TEST_REPO_PATH));

    await act(() => result.current.refresh());

    expect(result.current.state.mergeMessage).toBe("add g\n");
    expect(result.current.state.preparedMessage).toBeNull();
  });

  it("resolves null and shows the refusal when applying fails", async () => {
    const applyWithoutCommit = vi.fn<RepoClient["applyWithoutCommit"]>(async () => {
      throw new Error("Commit or unstage your staged changes first.");
    });
    const { result } = renderHook(() => useAppState(transferClient({ applyWithoutCommit }), TEST_REPO_PATH));

    let outcome: unknown = "unset";
    await act(async () => {
      outcome = await result.current.applyWithoutCommit("CherryPick", ["a"], null);
    });

    expect(outcome).toBeNull();
    expect(result.current.state.error).toContain("Commit or unstage your staged changes first.");
  });
});
