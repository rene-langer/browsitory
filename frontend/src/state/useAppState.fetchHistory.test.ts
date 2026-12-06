import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { HistoryFetch, TransferProgress } from "../ipc/RepoClient";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

const event = (phase: "Starting" | "Completed"): TransferProgress => ({
  operationId: "history-1",
  operation: "Fetch",
  phase,
  errorKind: null,
  current: 0,
  total: 0,
  receivedBytes: 0,
  message: null,
  hookOutput: null,
});

describe("useAppState fetchHistory (#1319)", () => {
  it.each<HistoryFetch>([{ kind: "Deepen", commits: 100 }, { kind: "Unshallow" }, { kind: "AllBranches" }])(
    "runs %o as a fetch of the remote and reloads the history when it is done",
    async (history) => {
      let listener: ((progress: TransferProgress) => void) | null = null;
      const getCommitGraph = vi.fn(async () => ({
        commits: [],
        nextCursor: null,
        stale: false,
        walk: "w",
        badges: "b",
        refresh: null,
      }));
      const fetchHistory = vi.fn(async () => {
        listener?.(event("Starting"));
        return "history-1";
      });
      const client = transferClient({
        subscribeTransferProgress: (next) => {
          listener = next;
          return () => {};
        },
        fetchHistory,
        getCommitGraph,
      });

      const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
      await act(() => result.current.refresh());
      await act(() => result.current.fetchHistory("origin", history));

      expect(fetchHistory).toHaveBeenCalledWith(TEST_REPO_PATH, "origin", history);
      expect(result.current.state.transfer).toMatchObject({ operationId: "history-1", operation: "Fetch" });
      expect(result.current.state.pending).toBe(true);

      const reads = getCommitGraph.mock.calls.length;
      await act(async () => listener?.(event("Completed")));
      expect(result.current.state.pending).toBe(false);
      expect(getCommitGraph.mock.calls.length).toBeGreaterThan(reads);
    },
  );
});
