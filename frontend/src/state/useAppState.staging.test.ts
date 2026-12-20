import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { RepoClient, StatusEntry } from "../ipc/RepoClient";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

describe("useAppState", () => {
  it("stageFile calls client.stageFile then refreshes status", async () => {
    const entryA: StatusEntry = { path: "a.txt", oldPath: null, staged: false, kind: "Modified" };
    let getStatusCalls = 0;
    let stageFileArg: string | null = null;
    const client: RepoClient = transferClient({
      getStatus: async () => {
        getStatusCalls += 1;
        return getStatusCalls === 1 ? [entryA] : [];
      },
      stageFile: async (_repoPath: string, path: string) => {
        stageFileArg = path;
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(() => result.current.refresh());
    expect(result.current.state.status).toEqual([entryA]);

    await act(() => result.current.stageFile("a.txt"));

    expect(stageFileArg).toBe("a.txt");
    expect(result.current.state.status).toEqual([]);
  });

  it("stageFile shows the file as staged before the backend call resolves, keeps it after success", async () => {
    const entryA: StatusEntry = { path: "a.txt", oldPath: null, staged: false, kind: "Modified" };
    let staged = false;
    let resolveStageFile: (() => void) | null = null;
    const client = transferClient({
      getStatus: async () => [{ ...entryA, staged }],
      stageFile: async () => new Promise<void>((resolve) => {
        resolveStageFile = () => {
          staged = true;
          resolve();
        };
      }),
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    let stagePromise!: Promise<void>;
    act(() => {
      stagePromise = result.current.stageFile("a.txt");
    });

    expect(result.current.state.status).toEqual([{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" }]);

    await act(async () => {
      resolveStageFile?.();
      await stagePromise;
    });

    expect(result.current.state.status).toEqual([{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" }]);
  });

  it("stageFile rolls back the optimistic staged flag if the backend call fails", async () => {
    const entryA: StatusEntry = { path: "a.txt", oldPath: null, staged: false, kind: "Modified" };
    const client = transferClient({
      getStatus: async () => [entryA],
      stageFile: async () => {
        throw new Error("stage failed");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    await act(() => result.current.stageFile("a.txt"));

    expect(result.current.state.status).toEqual([entryA]);
    expect(result.current.state.error).toBe("Couldn't stage a.txt: stage failed");
  });

  it("stageFile merges a partially-staged file's two status rows into one staged row", async () => {
    const unstagedPart: StatusEntry = { path: "a.txt", oldPath: null, staged: false, kind: "Modified" };
    const stagedPart: StatusEntry = { path: "a.txt", oldPath: null, staged: true, kind: "Modified" };
    const client = transferClient({
      getStatus: async () => [unstagedPart, stagedPart],
      stageFile: async () => new Promise<void>(() => {}),
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());

    act(() => {
      void result.current.stageFile("a.txt");
    });

    expect(result.current.state.status).toEqual([{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" }]);
  });

  // DiffPane's "Stage all" used to loop the per-file `stageFile`, and every one of those is its
  // own `runMutation` — so an N-file batch cost N stage calls *plus* N full `refresh()` rounds
  // (~13 IPC reads each, plus one per remote), all serialized through the single per-repo worker
  // thread. The bulk variants make one multi-path backend call (one undo step, #528) inside a
  // single mutation, so the whole batch refreshes once.
  it("stageAllFiles stages every path in one call and refreshes only once (#528)", async () => {
    let getStatusCalls = 0;
    const stagePaths = vi.fn(async () => {});
    const client = transferClient({
      getStatus: async () => {
        getStatusCalls += 1;
        return [];
      },
      stagePaths,
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const refreshesBefore = getStatusCalls;

    await act(() => result.current.stageAllFiles(["a.txt", "b.txt", "c.txt"]));

    expect(stagePaths).toHaveBeenCalledTimes(1);
    expect(stagePaths).toHaveBeenCalledWith(TEST_REPO_PATH, ["a.txt", "b.txt", "c.txt"]);
    expect(getStatusCalls - refreshesBefore).toBe(1);
    expect(result.current.state.pending).toBe(false);
  });

  it("unstageAllFiles unstages every path in one call and refreshes only once (#528)", async () => {
    let getStatusCalls = 0;
    const unstagePaths = vi.fn(async () => {});
    const client = transferClient({
      getStatus: async () => {
        getStatusCalls += 1;
        return [];
      },
      unstagePaths,
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const refreshesBefore = getStatusCalls;

    await act(() => result.current.unstageAllFiles(["a.txt", "b.txt"]));

    expect(unstagePaths).toHaveBeenCalledTimes(1);
    expect(unstagePaths).toHaveBeenCalledWith(TEST_REPO_PATH, ["a.txt", "b.txt"]);
    expect(getStatusCalls - refreshesBefore).toBe(1);
  });

  it("ignorePaths adds every pattern in order in one call and refreshes only once (#449, #528)", async () => {
    let getStatusCalls = 0;
    const ignorePaths = vi.fn(async () => {});
    const client = transferClient({
      getStatus: async () => {
        getStatusCalls += 1;
        return [];
      },
      ignorePaths,
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const refreshesBefore = getStatusCalls;

    await act(() => result.current.ignorePaths(["/a.log", "/b.log"]));

    expect(ignorePaths).toHaveBeenCalledTimes(1);
    expect(ignorePaths).toHaveBeenCalledWith(TEST_REPO_PATH, ["/a.log", "/b.log"]);
    expect(getStatusCalls - refreshesBefore).toBe(1);
  });

  it("stageHunk calls client.stageHunk then refreshes status", async () => {
    const entryA: StatusEntry = { path: "a.txt", oldPath: null, staged: true, kind: "Modified" };
    let getStatusCalls = 0;
    let stageHunkArgs: [string, number, number] | null = null;
    const client: RepoClient = transferClient({
      getStatus: async () => {
        getStatusCalls += 1;
        return getStatusCalls === 1 ? [] : [entryA];
      },
      stageHunk: async (_repoPath: string, path: string, oldStart: number, newStart: number) => {
        stageHunkArgs = [path, oldStart, newStart];
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(() => result.current.refresh());
    expect(result.current.state.status).toEqual([]);

    await act(() => result.current.stageHunk("a.txt", 3, 4, { contextLines: 3, algorithm: "Default" }, ["x\n"]));

    expect(stageHunkArgs).toEqual(["a.txt", 3, 4]);
    expect(result.current.state.status).toEqual([entryA]);
  });

  it("unstageHunk calls client.unstageHunk with the given path and hunk identity", async () => {
    let unstageHunkArgs: [string, number, number] | null = null;
    const client: RepoClient = transferClient({
      unstageHunk: async (_repoPath: string, path: string, oldStart: number, newStart: number) => {
        unstageHunkArgs = [path, oldStart, newStart];
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(() => result.current.unstageHunk("a.txt", 3, 4, { contextLines: 3, algorithm: "Default" }, ["x\n"]));

    expect(unstageHunkArgs).toEqual(["a.txt", 3, 4]);
  });

  it("readStagedText reads the staged text of the path (#1261)", async () => {
    const readStagedText = vi.fn(async () => "staged\n");
    const client: RepoClient = transferClient({ readStagedText });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await expect(result.current.readStagedText("a.txt")).resolves.toBe("staged\n");
    expect(readStagedText).toHaveBeenCalledWith(TEST_REPO_PATH, "a.txt");
  });

  it("writeStagedText saves the edit, refreshes, and resolves whether it landed (#1261)", async () => {
    const writeStagedText = vi.fn(async () => {});
    const getStatus = vi.fn(async () => []);
    const client: RepoClient = transferClient({ writeStagedText, getStatus });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let saved: boolean | undefined;
    await act(async () => {
      saved = await result.current.writeStagedText("a.txt", "old\n", "new\n");
    });

    expect(saved).toBe(true);
    expect(writeStagedText).toHaveBeenCalledWith(TEST_REPO_PATH, "a.txt", "old\n", "new\n");
    expect(getStatus).toHaveBeenCalled();
  });

  it("writeStagedText resolves false and shows the failure when the save is refused (#1261)", async () => {
    const client: RepoClient = transferClient({
      writeStagedText: async () => {
        throw new Error("The staged version of 'a.txt' changed since it was opened; nothing was saved. Open it again.");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let saved: boolean | undefined;
    await act(async () => {
      saved = await result.current.writeStagedText("a.txt", "old\n", "new\n");
    });

    expect(saved).toBe(false);
    expect(result.current.state.error).toContain("Couldn't save the staged version of a.txt");
  });

  it("discardHunk calls client.discardHunk with the given path and hunk identity", async () => {
    let discardHunkArgs: [string, number, number] | null = null;
    const client: RepoClient = transferClient({
      discardHunk: async (_repoPath: string, path: string, oldStart: number, newStart: number) => {
        discardHunkArgs = [path, oldStart, newStart];
      },
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(() => result.current.discardHunk("a.txt", 3, 4, { contextLines: 3, algorithm: "Default" }, ["x\n"]));

    expect(discardHunkArgs).toEqual(["a.txt", 3, 4]);
  });
  // #411: Commit clicked while Stage all still runs (the optimistic stage enables it at once).
  it("keeps pending until both Stage all and a Commit started meanwhile have finished", async () => {
    const entryA: StatusEntry = { path: "a.txt", oldPath: null, staged: false, kind: "Modified" };
    let resolveStage: () => void = () => {};
    let resolveCommit: () => void = () => {};
    const client = transferClient({
      getStatus: async () => [entryA],
      stagePaths: () => new Promise<void>((resolve) => {
        resolveStage = resolve;
      }),
      commit: () => new Promise((resolve) => {
        resolveCommit = () => resolve({ kind: "Committed", commitId: "c0ffee" });
      }),
    });

    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    let staging!: Promise<void>;
    let committing!: Promise<boolean>;
    act(() => {
      staging = result.current.stageAllFiles(["a.txt"]);
    });
    act(() => {
      committing = result.current.commit("message", false);
    });

    await act(async () => {
      resolveStage();
      await staging;
    });
    expect(result.current.state.pending).toBe(true);

    await act(async () => {
      resolveCommit();
      await committing;
    });
    expect(result.current.state.pending).toBe(false);
  });
});
