import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CommitOutcome, RepoClient } from "../ipc/RepoClient";
import { writeSignOff } from "../lib/signOff";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

const committed = async (): Promise<CommitOutcome> => ({ kind: "Committed", commitId: "c1" });

// #1299: the repository's Sign off choice goes with every commit and amend, whichever control
// started it (the commit box, Commit and push, the palette, a retry without hooks).
describe("Sign off (#1299)", () => {
  afterEach(() => localStorage.clear());

  it("asks the backend to sign off a commit while the repository's choice is on", async () => {
    writeSignOff(TEST_REPO_PATH, true);
    const commit = vi.fn<RepoClient["commit"]>(committed);
    const { result } = renderHook(() => useAppState(transferClient({ commit }), TEST_REPO_PATH));

    await act(async () => void (await result.current.commit("msg", false)));

    expect(commit).toHaveBeenCalledWith(TEST_REPO_PATH, "msg", false, [], true);
  });

  it("doesn't ask for a sign-off while it is off", async () => {
    const commit = vi.fn<RepoClient["commit"]>(committed);
    const { result } = renderHook(() => useAppState(transferClient({ commit }), TEST_REPO_PATH));

    await act(async () => void (await result.current.commit("msg", false)));

    expect(commit).toHaveBeenCalledWith(TEST_REPO_PATH, "msg", false, []);
  });

  it("signs off a retry without hooks too", async () => {
    writeSignOff(TEST_REPO_PATH, true);
    const commit = vi.fn<RepoClient["commit"]>(committed);
    const { result } = renderHook(() => useAppState(transferClient({ commit }), TEST_REPO_PATH));

    await act(async () => {
      await result.current.retryWithoutHooks({ kind: "commit", message: "msg", trailers: [] });
    });

    expect(commit).toHaveBeenCalledWith(TEST_REPO_PATH, "msg", true, [], true);
  });

  it("asks the backend to sign off an amend while it is on", async () => {
    writeSignOff(TEST_REPO_PATH, true);
    const amendCommit = vi.fn<RepoClient["amendCommit"]>(committed);
    const { result } = renderHook(() => useAppState(transferClient({ amendCommit }), TEST_REPO_PATH));

    await act(async () => void (await result.current.amendCommit("msg", false, { author: null, trailers: [] })));

    expect(amendCommit).toHaveBeenCalledWith(TEST_REPO_PATH, "msg", false, { author: null, trailers: [], signOff: true });
  });

  it("never signs off a Reword of HEAD", async () => {
    writeSignOff(TEST_REPO_PATH, true);
    const amendCommit = vi.fn<RepoClient["amendCommit"]>(committed);
    const { result } = renderHook(() => useAppState(transferClient({ amendCommit }), TEST_REPO_PATH));

    await act(async () => void (await result.current.rewordHead("c0", "new message")));

    const options = amendCommit.mock.calls[0][3];
    expect(options?.messageOnly).toBe(true);
    expect(options?.signOff).toBeUndefined();
  });
});
