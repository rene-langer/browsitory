import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { HostRequest } from "../ipc/RepoClient";
import {
  onWorkspaceRequest,
  takeBlameRequest,
  takeChangesRequest,
  takeCommitRequest,
  takeFolderHistoryRequest,
  takeHistoryRequest,
  type WorkspaceRequest,
} from "../lib/workspaceRequests";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { chordsFor } from "../lib/keybindings";
import { resetAllShortcuts } from "../lib/keymap";
import { useHostRequests } from "./useHostRequests";

describe("useHostRequests (#677, #678, #679)", () => {
  let stopListening: (() => void) | undefined;
  afterEach(() => {
    stopListening?.();
    takeHistoryRequest("/repos/app");
    takeCommitRequest("/repos/app");
    takeBlameRequest("/repos/app");
    takeFolderHistoryRequest("/repos/app");
    takeChangesRequest("/repos/app");
  });

  function setup(ready: boolean, openedAs: (path: string) => string | null = (path) => path) {
    let emit: (request: HostRequest) => void = () => {};
    const subscribe = vi.fn((listener: (request: HostRequest) => void) => {
      emit = listener;
      return () => {};
    });
    const client = fakeRepoClient({ subscribeHostRequests: subscribe });
    const opened: string[] = [];
    const openRepoTab = vi.fn(async (path: string): Promise<string | null> => {
      opened.push(path);
      return openedAs(path);
    });
    const hook = renderHook(({ isReady }) => useHostRequests(client, isReady, openRepoTab), { initialProps: { isReady: ready } });
    return { emit: (request: HostRequest) => emit(request), subscribe, opened, hook };
  }

  it("listens only once the restored tabs are open", () => {
    const { subscribe, hook } = setup(false);
    expect(subscribe).not.toHaveBeenCalled();
    hook.rerender({ isReady: true });
    expect(subscribe).toHaveBeenCalledOnce();
  });

  it("opens the repositories so that the first one ends up active", async () => {
    const { emit, opened } = setup(true);
    act(() => emit({ kind: "openRepositories", paths: ["/repos/app", "/repos/lib"] }));
    await waitFor(() => expect(opened).toEqual(["/repos/lib", "/repos/app"]));
  });

  it("opens the repository's tab and leaves the history request for its workspace", async () => {
    const { emit, opened } = setup(true);
    act(() => emit({ kind: "showHistory", repoPath: "/repos/app", path: "src/a.ts", lines: { startLine: 2, endLine: 4 } }));
    await waitFor(() => expect(opened).toEqual(["/repos/app"]));
    expect(takeHistoryRequest("/repos/lib")).toBeNull();
    expect(takeHistoryRequest("/repos/app")).toEqual({
      repoPath: "/repos/app",
      path: "src/a.ts",
      lines: { startLine: 2, endLine: 4 },
    });
    expect(takeHistoryRequest("/repos/app")).toBeNull();
  });

  it("opens the repository's tab and leaves the commit to select for its workspace (#759)", async () => {
    const { emit, opened } = setup(true);
    act(() => emit({ kind: "showCommit", repoPath: "/repos/app", commitId: "abc1234" }));
    await waitFor(() => expect(opened).toEqual(["/repos/app"]));
    expect(takeCommitRequest("/repos/lib")).toBeNull();
    expect(takeCommitRequest("/repos/app")).toEqual({ repoPath: "/repos/app", commitId: "abc1234" });
    expect(takeCommitRequest("/repos/app")).toBeNull();
  });

  // VSCode names the repository by its own spelling of the folder (a lower-case drive letter on
  // Windows); its tab is named by the path the open answers (#230).
  it("leaves the history and commit requests for the tab of the path the open answers (#230)", async () => {
    const { emit, opened } = setup(true, () => "/repos/app");
    act(() => emit({ kind: "showHistory", repoPath: "/link/app/", path: "src/a.ts" }));
    await waitFor(() => expect(opened).toEqual(["/link/app/"]));
    act(() => emit({ kind: "showCommit", repoPath: "/link/app/", commitId: "abc1234" }));
    await waitFor(() => expect(opened).toEqual(["/link/app/", "/link/app/"]));
    await waitFor(() => expect(takeCommitRequest("/repos/app")).toEqual({ repoPath: "/repos/app", commitId: "abc1234" }));
    expect(takeHistoryRequest("/link/app/")).toBeNull();
    expect(takeHistoryRequest("/repos/app")).toEqual({ repoPath: "/repos/app", path: "src/a.ts" });
  });

  it("leaves no history request when the repository doesn't open (#230)", async () => {
    const { emit, opened } = setup(true, () => null);
    act(() => emit({ kind: "showHistory", repoPath: "/repos/app", path: "src/a.ts" }));
    await waitFor(() => expect(opened).toEqual(["/repos/app"]));
    await act(async () => {});
    expect(takeHistoryRequest("/repos/app")).toBeNull();
  });

  it("opens the repository's tab and leaves the blame request for its workspace (#1322)", async () => {
    const { emit, opened } = setup(true);
    act(() => emit({ kind: "showBlame", repoPath: "/repos/app", path: "src/a.ts", line: 7 }));
    await waitFor(() => expect(opened).toEqual(["/repos/app"]));
    expect(takeBlameRequest("/repos/lib")).toBeNull();
    expect(takeBlameRequest("/repos/app")).toEqual({ repoPath: "/repos/app", path: "src/a.ts", line: 7 });
    expect(takeBlameRequest("/repos/app")).toBeNull();
  });

  it("leaves the blame request for the tab of the path the open answers, and none when it doesn't open (#1322)", async () => {
    const answers: (string | null)[] = ["/repos/app", null];
    const { emit, opened } = setup(true, () => answers.shift() ?? null);
    act(() => emit({ kind: "showBlame", repoPath: "/link/app/", path: "src/a.ts" }));
    await waitFor(() => expect(opened).toEqual(["/link/app/"]));
    await waitFor(() => expect(takeBlameRequest("/repos/app")).toEqual({ repoPath: "/repos/app", path: "src/a.ts" }));
    expect(takeBlameRequest("/link/app/")).toBeNull();

    act(() => emit({ kind: "showBlame", repoPath: "/repos/gone", path: "src/a.ts", line: 1 }));
    await waitFor(() => expect(opened).toEqual(["/link/app/", "/repos/gone"]));
    await act(async () => {});
    expect(takeBlameRequest("/repos/gone")).toBeNull();
  });

  it("opens the repository's tab and leaves the folder history request for its workspace (#1353)", async () => {
    const { emit, opened } = setup(true, () => "/repos/app");
    act(() => emit({ kind: "showFolderHistory", repoPath: "/link/app/", path: "src/parser" }));
    await waitFor(() => expect(opened).toEqual(["/link/app/"]));
    await waitFor(() => expect(takeFolderHistoryRequest("/repos/app")).toEqual({ repoPath: "/repos/app", path: "src/parser" }));
    expect(takeFolderHistoryRequest("/repos/app")).toBeNull();
    expect(takeHistoryRequest("/repos/app")).toBeNull();
  });

  it("opens the repository's tab and leaves the working tree file to show for its workspace (#1353)", async () => {
    const { emit, opened } = setup(true, () => "/repos/app");
    act(() => emit({ kind: "showChanges", repoPath: "/link/app/", path: "src/a.ts", staged: true }));
    await waitFor(() => expect(opened).toEqual(["/link/app/"]));
    await waitFor(() =>
      expect(takeChangesRequest("/repos/app")).toEqual({ repoPath: "/repos/app", path: "src/a.ts", staged: true }),
    );
    expect(takeChangesRequest("/repos/app")).toBeNull();
  });

  it("leaves no folder history or changes request when the repository doesn't open (#1353)", async () => {
    const { emit, opened } = setup(true, () => null);
    act(() => emit({ kind: "showFolderHistory", repoPath: "/repos/app", path: "src" }));
    act(() => emit({ kind: "showChanges", repoPath: "/repos/app", path: "a.txt", staged: false }));
    await waitFor(() => expect(opened).toEqual(["/repos/app", "/repos/app"]));
    await act(async () => {});
    expect(takeFolderHistoryRequest("/repos/app")).toBeNull();
    expect(takeChangesRequest("/repos/app")).toBeNull();
  });

  it("hands a shortcut to the active workspace", async () => {
    const received: WorkspaceRequest[] = [];
    stopListening = onWorkspaceRequest((request) => received.push(request));
    const { emit } = setup(true);
    act(() => emit({ kind: "shortcut", id: "tab-by-number", index: 2 }));
    await waitFor(() => expect(received).toEqual([{ kind: "shortcut", id: "tab-by-number", index: 2 }]));
  });

  it("takes the keys VSCode runs the shortcuts with (#900)", async () => {
    document.documentElement.dataset.host = "vscode";
    try {
      const { emit } = setup(true);
      act(() => emit({ kind: "keybindings", keys: { refresh: ["f4"] } }));
      await waitFor(() => expect(chordsFor("refresh", false)).toEqual([{ key: "F4" }]));
    } finally {
      delete document.documentElement.dataset.host;
      resetAllShortcuts();
    }
  });
});
