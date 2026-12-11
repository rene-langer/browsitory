import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useAppState } from "./useAppState";
import { TEST_REPO_PATH, transferClient } from "./useAppStateTestClient";

/** A `transferClient` counting its status reads, so a test can tell how often a mutation refreshed. */
function countingClient(overrides: Parameters<typeof transferClient>[0]) {
  const reads = { status: 0 };
  const client = transferClient({
    getStatus: async () => {
      reads.status += 1;
      return [];
    },
    ...overrides,
  });
  return { client, reads };
}

describe("useAppState forgetResolution (#1420)", () => {
  it("forgets the file's recorded resolution and refreshes once", async () => {
    const forgetResolution = vi.fn(async () => {});
    const { client, reads } = countingClient({ forgetResolution });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const before = reads.status;

    await act(() => result.current.forgetResolution("f.txt"));

    expect(forgetResolution).toHaveBeenCalledWith(TEST_REPO_PATH, "f.txt");
    expect(reads.status - before).toBe(1);
    expect(result.current.state.error).toBeNull();
  });

  it("names the file when forgetting fails", async () => {
    const forgetResolution = vi.fn(async () => {
      throw new Error("There is no recorded resolution for 'f.txt'.");
    });
    const { client } = countingClient({ forgetResolution });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(() => result.current.forgetResolution("f.txt"));

    expect(JSON.stringify(result.current.state.error)).toContain("Couldn't forget the recorded resolution of f.txt");
  });
});

describe("useAppState index actions (#1394, #1399)", () => {
  it("excludePaths writes every pattern in one call and refreshes once", async () => {
    const excludePaths = vi.fn(async () => {});
    const { client, reads } = countingClient({ excludePaths });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const before = reads.status;

    await act(() => result.current.excludePaths(["/a.log", "/tmp/"]));

    expect(excludePaths).toHaveBeenCalledTimes(1);
    expect(excludePaths).toHaveBeenCalledWith(TEST_REPO_PATH, ["/a.log", "/tmp/"]);
    expect(reads.status - before).toBe(1);
    expect(result.current.state.error).toBeNull();
  });

  it("stopTracking passes the paths and where to ignore them, or null, and refreshes once", async () => {
    const stopTracking = vi.fn(async () => {});
    const { client, reads } = countingClient({ stopTracking });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const before = reads.status;

    await act(() => result.current.stopTracking([".env", "build"], { file: "Local", patterns: ["/.env", "/build/"] }));
    await act(() => result.current.stopTracking(["notes.txt"], null));

    expect(stopTracking).toHaveBeenNthCalledWith(1, TEST_REPO_PATH, [".env", "build"], {
      file: "Local",
      patterns: ["/.env", "/build/"],
    });
    expect(stopTracking).toHaveBeenNthCalledWith(2, TEST_REPO_PATH, ["notes.txt"], null);
    expect(reads.status - before).toBe(2);
    expect(result.current.state.error).toBeNull();
  });

  it("setExecutable passes the paths and the mode", async () => {
    const setExecutable = vi.fn(async () => {});
    const { client } = countingClient({ setExecutable });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    await act(() => result.current.setExecutable(["run.sh", "b.sh"], true));
    await act(() => result.current.setExecutable(["run.sh"], false));

    expect(setExecutable).toHaveBeenNthCalledWith(1, TEST_REPO_PATH, ["run.sh", "b.sh"], true);
    expect(setExecutable).toHaveBeenNthCalledWith(2, TEST_REPO_PATH, ["run.sh"], false);
    expect(result.current.state.error).toBeNull();
  });
});

describe("useAppState batch conflict resolution (#1395)", () => {
  it("resolveWholeFiles returns the files it left out and refreshes once", async () => {
    const resolveWholeFiles = vi.fn(async () => ({ leftOut: ["link"] }));
    const { client, reads } = countingClient({ resolveWholeFiles });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));
    await act(() => result.current.refresh());
    const before = reads.status;

    let outcome: unknown;
    await act(async () => {
      outcome = await result.current.resolveWholeFiles(["a.txt", "link"], "Theirs");
    });

    expect(resolveWholeFiles).toHaveBeenCalledWith(TEST_REPO_PATH, ["a.txt", "link"], "Theirs");
    expect(outcome).toEqual({ leftOut: ["link"] });
    expect(reads.status - before).toBe(1);
    expect(result.current.state.error).toBeNull();
  });

  it("resolveWholeFiles returns null and shows the error when it fails", async () => {
    const { client } = countingClient({
      resolveWholeFiles: async () => {
        throw new Error("no conflict found for path 'a.txt'");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let outcome: unknown = "unset";
    await act(async () => {
      outcome = await result.current.resolveWholeFiles(["a.txt"], "Ours");
    });

    expect(outcome).toBeNull();
    expect(result.current.state.error).toBe("Couldn't resolve a.txt: no conflict found for path 'a.txt'");
  });

  it("markResolvedPaths passes force through and returns the files still holding markers", async () => {
    const markResolvedPaths = vi.fn(async () => ["b.txt"]);
    const { client } = countingClient({ markResolvedPaths });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let outcome: unknown;
    await act(async () => {
      outcome = await result.current.markResolvedPaths(["a.txt", "b.txt"], false);
    });

    expect(markResolvedPaths).toHaveBeenCalledWith(TEST_REPO_PATH, ["a.txt", "b.txt"], false);
    expect(outcome).toEqual(["b.txt"]);
    expect(result.current.state.error).toBeNull();
  });

  it("markResolvedPaths returns null and shows the error when it fails", async () => {
    const { client } = countingClient({
      markResolvedPaths: async () => {
        throw new Error("index is locked");
      },
    });
    const { result } = renderHook(() => useAppState(client, TEST_REPO_PATH));

    let outcome: unknown = "unset";
    await act(async () => {
      outcome = await result.current.markResolvedPaths(["a.txt"], true);
    });

    expect(outcome).toBeNull();
    expect(result.current.state.error).toBe("Couldn't mark a.txt as resolved: index is locked");
  });
});
