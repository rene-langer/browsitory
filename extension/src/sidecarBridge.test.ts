import { EventEmitter } from "node:events";
import { describe, expect, it, vi } from "vitest";
import type { ExtensionContext, Uri } from "vscode";
import {
  LineAccumulator,
  resolveDevelopmentSidecarPath,
  resolvePackagedSidecarPath,
  SIDECAR_EXIT_GRACE_MS,
  SidecarBridge,
  type SidecarProcess,
} from "./sidecarBridge";

class FakeReadable extends EventEmitter {
  push(chunk: Buffer | string) {
    this.emit("data", typeof chunk === "string" ? Buffer.from(chunk) : chunk);
  }
}

class FakeWritable extends EventEmitter {
  readonly write = vi.fn((_chunk: string) => true);
  readonly end = vi.fn();
}

class FakeSidecar extends EventEmitter implements SidecarProcess {
  readonly stdout = new FakeReadable();
  readonly stderr = new FakeReadable();
  readonly stdin = new FakeWritable();
  readonly kill = vi.fn(() => true);
}

function fakeContext(version = "1.2.3", openRepos: readonly string[] = []) {
  const values = new Map<string, unknown>([["lastSeenVersion", "0.9.0"]]);
  const get = vi.fn(<T>(key: string) => values.get(key) as T | undefined);
  const update = vi.fn(async (key: string, value: unknown) => {
    values.set(key, value);
  });
  // The window's own state (#1128): the tabs its panel had open.
  const windowValues = new Map<string, unknown>();
  if (openRepos.length > 0) {
    windowValues.set("openRepos", {
      entries: openRepos.map((path) => ({ path, workspaceId: null })),
      activePath: openRepos[0] ?? null,
    });
  }
  const workspaceGet = vi.fn(<T>(key: string) => windowValues.get(key) as T | undefined);
  const workspaceUpdate = vi.fn(async (key: string, value: unknown) => {
    windowValues.set(key, value);
  });
  return {
    context: {
      extension: { packageJSON: { version } },
      globalState: { get, update },
      workspaceState: { get: workspaceGet, update: workspaceUpdate },
    } as unknown as ExtensionContext,
    get,
    update,
    workspaceGet,
    workspaceUpdate,
  };
}

function createBridge(overrides: {
  folder?: Uri[] | undefined;
  externalResult?: boolean;
  spawnResults?: Array<FakeSidecar | Error>;
  mergeEditorOpened?: boolean;
  savePath?: string | undefined;
  fileBytes?: Uint8Array;
  trusted?: boolean;
  /** Read on each request instead of `trusted`: trust granted while the panel is open. */
  trustedNow?: () => boolean;
  /** The repositories the window's state lists as open tabs (#1128). */
  openRepos?: readonly string[];
  /** The files `readFilePath` reads, by path (#818); others fail with ENOENT. */
  files?: Record<string, Uint8Array>;
} = {}) {
  const child = new FakeSidecar();
  const spawnResults = overrides.spawnResults ?? [child];
  let spawnIndex = 0;
  const spawn = vi.fn(() => {
    const result = spawnResults[spawnIndex++] ?? spawnResults.at(-1) ?? child;
    if (result instanceof Error) throw result;
    return result;
  });
  const postToWebview = vi.fn();
  const showOpenDialog = vi.fn(async () => overrides.folder);
  const showSaveDialog = vi.fn(async (_fileName: string) => overrides.savePath);
  const readFile = vi.fn(async (_uri: Uri) => overrides.fileBytes ?? new Uint8Array());
  const writeFile = vi.fn(async (_path: string, _content: Uint8Array) => {});
  const readFilePath = vi.fn(async (file: string) => {
    const bytes = overrides.files?.[file];
    if (bytes === undefined) throw new Error("ENOENT: no such file or directory");
    return bytes;
  });
  // A dropped URI's path (#818): `file:` URIs only, as in a local window.
  const droppedUriPath = vi.fn((uri: string) =>
    uri.startsWith("file://") ? decodeURIComponent(uri.slice(7).split("#")[0]!) : undefined,
  );
  const openExternal = vi.fn(async () => overrides.externalResult ?? true);
  const appendLine = vi.fn();
  const showOutput = vi.fn();
  const openFile = vi.fn(async (_path: string, _line: number | null) => undefined);
  const revealInOS = vi.fn(async (_path: string) => undefined);
  const createTerminal = vi.fn((_cwd: string, _name: string) => {});
  const openDiff = vi.fn(async (_left: string, _right: string, _title: string) => undefined);
  const openMergeEditor = vi.fn(
    async (_sides: { base: string; ours: string; theirs: string; output: string }) =>
      overrides.mergeEditorOpened ?? true,
  );
  const executeCommand = vi.fn(async (_command: string, ..._args: unknown[]) => undefined);
  const state = fakeContext(undefined, overrides.openRepos);
  const bridge = new SidecarBridge({
    spawn,
    executablePath: "/workspace/target/debug/vscode-sidecar",
    context: state.context,
    postToWebview,
    showOpenDialog,
    showSaveDialog,
    readFile,
    readFilePath,
    droppedUriPath,
    writeFile,
    openExternal,
    appendLine,
    showOutput,
    openFile,
    revealInOS,
    createTerminal,
    openDiff,
    openMergeEditor,
    executeCommand,
    isWorkspaceTrusted: () => overrides.trustedNow?.() ?? overrides.trusted ?? true,
  });
  return {
    bridge,
    child,
    spawn,
    postToWebview,
    showOpenDialog,
    showSaveDialog,
    readFile,
    readFilePath,
    droppedUriPath,
    writeFile,
    openExternal,
    appendLine,
    showOutput,
    openFile,
    revealInOS,
    createTerminal,
    openDiff,
    openMergeEditor,
    executeCommand,
    ...state,
  };
}

function writtenRequest(sidecar: FakeSidecar, index: number) {
  const chunk = sidecar.stdin.write.mock.calls[index]?.[0];
  if (typeof chunk !== "string") throw new Error(`missing sidecar request ${index}`);
  return JSON.parse(chunk) as {
    jsonrpc: "2.0";
    id: number;
    method: string;
    params: Record<string, unknown>;
  };
}

/**
 * Answers the `open_repo` requests a replacement sidecar gets for the repositories the window's
 * state lists (#1128); the bridge reads that list itself, so they are its first requests.
 */
async function completePersistedRepositoryRestore(
  sidecar: FakeSidecar,
  repoPaths: readonly string[] = [],
) {
  for (const [index, repoPath] of repoPaths.entries()) {
    await vi.waitFor(() => expect(sidecar.stdin.write).toHaveBeenCalledTimes(index + 1));
    const openRequest = writtenRequest(sidecar, index);
    expect(openRequest).toMatchObject({
      jsonrpc: "2.0",
      method: "open_repo",
      params: { path: repoPath },
    });
    sidecar.stdout.push(
      `${JSON.stringify({ jsonrpc: "2.0", id: openRequest.id, result: null })}\n`,
    );
  }
}

describe("SidecarBridge", () => {
  it("lazily spawns one sidecar, writes one request per line, and preserves split UTF-8 replies", async () => {
    const { bridge, child, spawn, postToWebview } = createBridge();
    const first = {
      jsonrpc: "2.0" as const,
      id: 7,
      method: "get_status",
      params: { repoPath: "/repo" },
    };
    const second = {
      jsonrpc: "2.0" as const,
      id: 8,
      method: "list_recent_repos",
      params: {},
    };

    await bridge.handleWebviewMessage(first);
    await bridge.handleWebviewMessage(second);

    expect(spawn).toHaveBeenCalledOnce();
    expect(spawn).toHaveBeenCalledWith("/workspace/target/debug/vscode-sidecar");
    expect(child.stdin.write).toHaveBeenNthCalledWith(1, `${JSON.stringify(first)}\n`);
    expect(child.stdin.write).toHaveBeenNthCalledWith(2, `${JSON.stringify(second)}\n`);

    const response = { jsonrpc: "2.0", id: 7, result: { summary: "café 🚀" } };
    const notification = {
      jsonrpc: "2.0",
      method: "transferProgress",
      params: { message: "reçu" },
    };
    const bytes = Buffer.from(`${JSON.stringify(response)}\n${JSON.stringify(notification)}\n`);
    const splitAt = bytes.indexOf(Buffer.from("é")) + 1;
    child.stdout.push(bytes.subarray(0, splitAt));
    child.stdout.push(bytes.subarray(splitAt));

    expect(postToWebview).toHaveBeenNthCalledWith(1, response);
    expect(postToWebview).toHaveBeenNthCalledWith(2, notification);
  });

  it("logs malformed stdout lines and continues relaying later JSON-RPC objects", async () => {
    const { bridge, child, postToWebview, appendLine } = createBridge();
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 2, method: "get_status", params: { repoPath: "/repo" },
    });
    postToWebview.mockClear();
    appendLine.mockClear();
    // id 2 is the one actually pending (from the request above) — using a never-requested id here
    // would now be silently dropped per AUD-2026-09-05-VSCE-004's fix, which isn't what this test
    // is checking (that a malformed line doesn't stop later valid lines from relaying).
    const valid = { jsonrpc: "2.0", id: 2, result: null };

    child.stdout.push(`not-json\n${JSON.stringify(valid)}\n`);

    expect(appendLine).toHaveBeenCalledWith(expect.stringContaining("malformed sidecar stdout"));
    expect(postToWebview).toHaveBeenCalledWith(valid);
  });

  it("drops a sidecar response whose id was never requested by the webview", async () => {
    const { bridge, child, postToWebview } = createBridge();
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 91, method: "get_status", params: { repoPath: "/repo" },
    });
    postToWebview.mockClear();

    // id 999 was never sent via handleWebviewMessage (only 91 was, and it's still pending), so
    // this is exactly the "stray or duplicate sidecar response" case AUD-2026-09-05-VSCE-004
    // flags: relaySidecarLine must not forward it just because it's a well-formed JSON-RPC
    // response with a numeric id.
    const stray = { jsonrpc: "2.0", id: 999, result: "unsolicited" };
    child.stdout.push(`${JSON.stringify(stray)}\n`);

    expect(postToWebview).not.toHaveBeenCalled();
  });

  it("routes the native picker, URL and version methods without spawning the sidecar", async () => {
    const folder = { fsPath: "/repos/a" } as Uri;
    const {
      bridge,
      spawn,
      postToWebview,
      showOpenDialog,
      openExternal,
      get,
      update,
    } = createBridge({ folder: [folder], externalResult: true });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "pick_repo_folder", params: {} });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 2,
      method: "open_external_url",
      params: { url: "https://example.com/pull/1" },
    });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 3, method: "get_app_version", params: {} });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 4, method: "get_last_seen_version", params: {} });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 5,
      method: "set_last_seen_version",
      params: { version: "1.2.3" },
    });

    expect(spawn).not.toHaveBeenCalled();
    expect(showOpenDialog).toHaveBeenCalledWith({
      canSelectFiles: false,
      canSelectFolders: true,
      canSelectMany: false,
      openLabel: "Open Repository",
    });
    expect(openExternal).toHaveBeenCalledWith("https://example.com/pull/1");
    expect(get).toHaveBeenCalledWith("lastSeenVersion");
    expect(update).toHaveBeenCalledWith("lastSeenVersion", "1.2.3");
    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", id: 1, result: "/repos/a" },
      { jsonrpc: "2.0", id: 2, result: null },
      { jsonrpc: "2.0", id: 3, result: "1.2.3" },
      { jsonrpc: "2.0", id: 4, result: "0.9.0" },
      { jsonrpc: "2.0", id: 5, result: null },
    ]);
  });

  it("saves a patch where the user picks, without spawning the sidecar (#448)", async () => {
    const target = "/home/me/fix.patch";
    const { bridge, spawn, postToWebview, showSaveDialog, writeFile } = createBridge({ savePath: target });

    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 1,
      method: "save_patch_file",
      params: { suggestedName: "../dir/fix.patch", content: { base64: "aGk=" } },
    });

    expect(spawn).not.toHaveBeenCalled();
    expect(showSaveDialog).toHaveBeenCalledWith("fix.patch");
    expect(writeFile).toHaveBeenCalledWith(target, new Uint8Array([0x68, 0x69]));
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: "/home/me/fix.patch" });
  });

  it("writes nothing when the save dialog is cancelled, and refuses content that isn't base64", async () => {
    const { bridge, postToWebview, writeFile } = createBridge({ savePath: undefined });

    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 1,
      method: "save_patch_file",
      params: { suggestedName: "x.patch", content: { base64: "aGk=" } },
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 2,
      method: "save_patch_file",
      params: { suggestedName: "x.patch", content: { base64: "not base64!" } },
    });

    expect(writeFile).not.toHaveBeenCalled();
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: null });
    expect(postToWebview).toHaveBeenCalledWith(
      expect.objectContaining({ id: 2, error: expect.objectContaining({ code: -32602 }) }),
    );
  });

  it("opens a patch file and answers its bytes as base64 (#448)", async () => {
    const file = { fsPath: "/home/me/in.patch" } as Uri;
    const { bridge, postToWebview, readFile } = createBridge({
      folder: [file],
      fileBytes: new Uint8Array([0x68, 0x69]),
    });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "open_patch_file", params: {} });

    expect(readFile).toHaveBeenCalledWith(file);
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: { base64: "aGk=" } });
  });

  it("reads a patch file dropped on the panel, with the desktop's limits (#818)", async () => {
    const big = new Uint8Array(64 * 1024 * 1024 + 1);
    const { bridge, postToWebview, readFilePath, spawn } = createBridge({
      files: { "/home/me/fix.PATCH": new Uint8Array([0x68, 0x69]), "/home/me/big.diff": big },
    });
    const read = (id: number, file: unknown) =>
      bridge.handleWebviewMessage({ jsonrpc: "2.0", id, method: "read_patch_file", params: { path: file } });

    await read(1, "/home/me/fix.PATCH");
    await read(2, "/home/me/notes.md");
    await read(3, "/home/me/big.diff");
    await read(4, "/home/me/gone.mbox");
    await read(5, 42);

    expect(spawn).not.toHaveBeenCalled();
    expect(readFilePath.mock.calls.map(([file]) => file)).toEqual(["/home/me/fix.PATCH", "/home/me/big.diff", "/home/me/gone.mbox"]);
    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", id: 1, result: { base64: "aGk=" } },
      { jsonrpc: "2.0", id: 2, error: { code: -32000, message: "/home/me/notes.md isn't a patch file (.patch, .diff, .mbox or .txt)" } },
      { jsonrpc: "2.0", id: 3, error: { code: -32000, message: "Couldn't read /home/me/big.diff: the file is larger than 64 MB" } },
      { jsonrpc: "2.0", id: 4, error: { code: -32000, message: "Couldn't read /home/me/gone.mbox: ENOENT: no such file or directory" } },
      expect.objectContaining({ id: 5, error: expect.objectContaining({ code: -32602 }) }),
    ]);
  });

  it("answers the paths of the URIs dropped on the panel that name files of its file system (#818)", async () => {
    const { bridge, postToWebview, spawn } = createBridge();

    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 1,
      method: "resolve_dropped_uris",
      params: { uris: ["file:///repos/app", "untitled:Untitled-1", "file:///home/me/fix.patch#3,1"] },
    });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 2, method: "resolve_dropped_uris", params: { uris: ["a", 1] } });

    expect(spawn).not.toHaveBeenCalled();
    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", id: 1, result: ["/repos/app", "/home/me/fix.patch"] },
      expect.objectContaining({ id: 2, error: expect.objectContaining({ code: -32602 }) }),
    ]);
  });

  it("fails open_external_url when VSCode doesn't open the link (#320)", async () => {
    const { bridge, postToWebview, openExternal } = createBridge({ externalResult: false });

    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 7,
      method: "open_external_url",
      params: { url: "https://rene-langer.github.io/browsitory/" },
    });

    expect(openExternal).toHaveBeenCalledWith("https://rene-langer.github.io/browsitory/");
    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 7,
      error: { code: -32000, message: "VSCode did not open https://rene-langer.github.io/browsitory/." },
    });
  });

  it("refuses to open a URL that is not http or https (#612)", async () => {
    const { bridge, spawn, postToWebview, openExternal } = createBridge({ externalResult: true });

    const urls = ["javascript:alert(1)", "file:///etc/passwd", "vscode://settings", "not a url"];
    for (const [index, url] of urls.entries()) {
      await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 30 + index, method: "open_external_url", params: { url } });
    }

    expect(spawn).not.toHaveBeenCalled();
    expect(openExternal).not.toHaveBeenCalled();
    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual(
      urls.map((url, index) => ({
        jsonrpc: "2.0",
        id: 30 + index,
        error: { code: -32000, message: `Only http and https links can be opened: ${url}` },
      })),
    );
  });

  it("returns null when the native folder picker is cancelled", async () => {
    const { bridge, spawn, postToWebview } = createBridge({ folder: undefined });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 11, method: "pick_repo_folder", params: {} });

    expect(spawn).not.toHaveBeenCalled();
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 11, result: null });
  });

  it("logs a frontend error into the output channel without spawning the sidecar", async () => {
    const { bridge, spawn, postToWebview, appendLine } = createBridge();

    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 6,
      method: "log_frontend_error",
      params: { context: "Uncaught error", message: "Error: boom" },
    });

    expect(spawn).not.toHaveBeenCalled();
    expect(appendLine).toHaveBeenCalledWith("Uncaught error: Error: boom");
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 6, result: null });
  });

  it("returns an invalid-params error with the incoming id", async () => {
    const { bridge, spawn, postToWebview, openExternal, update } = createBridge();

    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 21,
      method: "open_external_url",
      params: { url: 42 },
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 22,
      method: "set_last_seen_version",
      params: {},
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 23,
      method: "log_frontend_error",
      params: { context: "Uncaught error" },
    });

    expect(spawn).not.toHaveBeenCalled();
    expect(openExternal).not.toHaveBeenCalled();
    expect(update).not.toHaveBeenCalled();
    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      {
        jsonrpc: "2.0",
        id: 21,
        error: { code: -32602, message: "open_external_url requires a string url" },
      },
      {
        jsonrpc: "2.0",
        id: 22,
        error: { code: -32602, message: "set_last_seen_version requires a string version" },
      },
      {
        jsonrpc: "2.0",
        id: 23,
        error: {
          code: -32602,
          message: "log_frontend_error requires string context and message params",
        },
      },
    ]);
  });
  it("runs VSCode's Git: Clone and Git: Initialize Repository for the picker's buttons, and no other command", async () => {
    const { bridge, child, postToWebview, executeCommand } = createBridge();
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "run_vscode_git_command", params: { command: "clone" } });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 2, method: "run_vscode_git_command", params: { command: "init" } });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 3,
      method: "run_vscode_git_command",
      params: { command: "workbench.action.terminal.new" },
    });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 4, method: "run_vscode_git_command", params: { command: "toString" } });

    expect(executeCommand.mock.calls).toEqual([["git.clone"], ["git.init"]]);
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: null });
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 2, result: null });
    expect(postToWebview).toHaveBeenCalledWith(
      expect.objectContaining({ id: 3, error: expect.objectContaining({ code: -32602 }) }),
    );
    expect(postToWebview).toHaveBeenCalledWith(
      expect.objectContaining({ id: 4, error: expect.objectContaining({ code: -32602 }) }),
    );
    expect(child.stdin.write).not.toHaveBeenCalled();
  });

  it("says whether user commands may run: only in a trusted workspace (#896)", async () => {
    const trusted = createBridge({ trusted: true });
    await trusted.bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "user_commands_blocked", params: {} });
    expect(trusted.postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: null });

    const untrusted = createBridge({ trusted: false });
    await untrusted.bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "user_commands_blocked", params: {} });
    expect(untrusted.postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 1,
      result: "Your commands don't run in an untrusted workspace. Trust this workspace to run them.",
    });
    expect(untrusted.child.stdin.write).not.toHaveBeenCalled();
  });

  it("never lets a user command reach the sidecar in an untrusted workspace (#896)", async () => {
    const { bridge, child, postToWebview } = createBridge({ trusted: false });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 7,
      method: "run_user_command",
      params: { repoPath: "/r", commandId: "c", runId: "r1", context: { commitId: null, branch: null, refName: null, paths: [] } },
    });
    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 7,
      error: {
        code: -32000,
        message: "Your commands don't run in an untrusted workspace. Trust this workspace to run them.",
      },
    });
    expect(child.stdin.write).not.toHaveBeenCalled();
  });

  it("passes a user command to the sidecar in a trusted workspace (#896)", async () => {
    const { bridge, child } = createBridge({ trusted: true });
    const request = { jsonrpc: "2.0", id: 7, method: "run_user_command", params: { repoPath: "/r", commandId: "c", runId: "r1", context: {} } };
    void bridge.handleWebviewMessage(request);
    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledWith(`${JSON.stringify(request)}\n`));
  });

  // Restricted Mode: the sidecar refuses an operation that would run one of the repository's
  // hooks, so it must know the workspace's trust before the first request it gets.
  it("tells the sidecar an untrusted workspace's trust before the first request it forwards", async () => {
    const { bridge, child } = createBridge({ trusted: false });
    const request = { jsonrpc: "2.0" as const, id: 3, method: "commit", params: { repoPath: "/r", message: "m" } };

    await bridge.handleWebviewMessage(request);

    expect(child.stdin.write).toHaveBeenCalledTimes(2);
    expect(writtenRequest(child, 0)).toMatchObject({ method: "set_workspace_trust", params: { trusted: false } });
    expect(writtenRequest(child, 1)).toEqual(request);
  });

  it("tells a sidecar in a trusted workspace nothing: it starts trusting", async () => {
    const { bridge, child } = createBridge({ trusted: true });
    const request = { jsonrpc: "2.0" as const, id: 3, method: "commit", params: { repoPath: "/r", message: "m" } };

    await bridge.handleWebviewMessage(request);

    expect(child.stdin.write).toHaveBeenCalledTimes(1);
    expect(writtenRequest(child, 0)).toEqual(request);
  });

  it("tells the sidecar once when trust is granted while the panel is open", async () => {
    let trusted = false;
    const { bridge, child } = createBridge({ trustedNow: () => trusted });
    const request = (id: number) => ({ jsonrpc: "2.0" as const, id, method: "get_status", params: { repoPath: "/r" } });

    await bridge.handleWebviewMessage(request(1));
    await bridge.handleWebviewMessage(request(2));
    trusted = true;
    await bridge.handleWebviewMessage(request(3));
    await bridge.handleWebviewMessage(request(4));

    const written = child.stdin.write.mock.calls.map((_, index) => writtenRequest(child, index));
    expect(written.map(({ method, params }) => (method === "set_workspace_trust" ? params : method))).toEqual([
      { trusted: false },
      "get_status",
      "get_status",
      { trusted: true },
      "get_status",
      "get_status",
    ]);
  });

  it("tells a restarted sidecar the workspace's trust again", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const { bridge } = createBridge({ trusted: false, spawnResults: [first, replacement] });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "get_status", params: { repoPath: "/r" } });
    first.emit("exit", 1, null);

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 2, method: "get_status", params: { repoPath: "/r" } });

    expect(writtenRequest(replacement, 0)).toMatchObject({ method: "set_workspace_trust", params: { trusted: false } });
    expect(writtenRequest(replacement, 1)).toMatchObject({ id: 2, method: "get_status" });
  });

  // The sidecar starts trusting: no request of any kind may reach it in an untrusted window
  // before it is told, or that request could run a hook.
  it("tells the sidecar an untrusted workspace's trust before a host request it starts with", async () => {
    const { bridge, child } = createBridge({ trusted: false });

    void bridge.readFileVersion({ repoPath: "/r", path: "a.ts", version: { kind: "Head" } });

    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(2));
    expect(writtenRequest(child, 0)).toMatchObject({ method: "set_workspace_trust", params: { trusted: false } });
    expect(writtenRequest(child, 1)).toMatchObject({ method: "read_file_version" });
  });

  it("tells a restarted sidecar an untrusted workspace's trust before it reopens the window's repositories", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const { bridge } = createBridge({ trusted: false, spawnResults: [first, replacement], openRepos: ["/repo"] });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "get_status", params: { repoPath: "/repo" } });
    first.emit("exit", 1, null);

    void bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 2, method: "get_status", params: { repoPath: "/repo" } });

    await vi.waitFor(() => expect(replacement.stdin.write).toHaveBeenCalledTimes(2));
    expect(writtenRequest(replacement, 0)).toMatchObject({ method: "set_workspace_trust", params: { trusted: false } });
    expect(writtenRequest(replacement, 1)).toMatchObject({ method: "open_repo", params: { path: "/repo" } });
  });

  it("tells a host request the trust granted since the last request", async () => {
    let trusted = false;
    const { bridge, child } = createBridge({ trustedNow: () => trusted });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "get_status", params: { repoPath: "/r" } });
    trusted = true;

    void bridge.readFileVersion({ repoPath: "/r", path: "a.ts", version: { kind: "Head" } });

    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(4));
    expect(writtenRequest(child, 2)).toMatchObject({ method: "set_workspace_trust", params: { trusted: true } });
    expect(writtenRequest(child, 3)).toMatchObject({ method: "read_file_version" });
  });

  it("never lets the webview set the workspace's trust", async () => {
    const { bridge, child, postToWebview } = createBridge({ trusted: false });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 5, method: "set_workspace_trust", params: { trusted: true } });

    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 5,
      error: { code: -32601, message: "set_workspace_trust is not available to the webview" },
    });
    expect(child.stdin.write).not.toHaveBeenCalled();
  });

  it("opens VSCode's Keyboard Shortcuts on Browsitory's shortcut commands (#900)", async () => {
    const { bridge, child, postToWebview, executeCommand } = createBridge();
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "open_vscode_keybindings", params: {} });
    expect(executeCommand.mock.calls).toEqual([["workbench.action.openGlobalKeybindings", "browsitory.shortcut."]]);
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: null });
    expect(child.stdin.write).not.toHaveBeenCalled();
  });

  it("shows the Browsitory output channel for the panel's log command (#1491)", async () => {
    const { bridge, child, postToWebview, showOutput } = createBridge();
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "open_logs", params: {} });
    expect(showOutput).toHaveBeenCalledOnce();
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: null });
    expect(child.stdin.write).not.toHaveBeenCalled();
  });

  it("opens .git/info/exclude in VSCode at the path the sidecar names (#1418)", async () => {
    const { bridge, child, postToWebview, openFile } = createBridge();
    const open = bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 1,
      method: "open_info_exclude",
      params: { repoPath: "/repos/wt" },
    });
    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(1));
    const request = writtenRequest(child, 0);
    expect(request).toMatchObject({ method: "info_exclude_file", params: { repoPath: "/repos/wt" } });
    child.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: request.id, result: "/repos/main/.git/info/exclude" })}\n`);
    await open;
    expect(openFile).toHaveBeenCalledWith("/repos/main/.git/info/exclude", null);
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: null });
  });

  it("opens files, terminals, diffs and merges through VSCode using the sidecar's work tree root", async () => {
    const { bridge, child, postToWebview, openFile, revealInOS, createTerminal, openDiff, openMergeEditor } =
      createBridge({ mergeEditorOpened: false });
    const answerWorkdir = async (index: number) => {
      await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(index + 1));
      const request = writtenRequest(child, index);
      expect(request).toMatchObject({ method: "repo_workdir", params: { repoPath: "/repos/a/sub" } });
      child.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: request.id, result: "/repos/a" })}\n`);
    };

    const editor = bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 1,
      method: "open_in_editor",
      params: { repoPath: "/repos/a/sub", path: "src/x.ts", line: 4 },
    });
    await answerWorkdir(0);
    await editor;
    expect(openFile).toHaveBeenCalledWith("/repos/a/src/x.ts", 4);

    const reveal = bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 2,
      method: "reveal_in_file_manager",
      params: { repoPath: "/repos/a/sub", path: null },
    });
    await answerWorkdir(1);
    await reveal;
    expect(revealInOS).toHaveBeenCalledWith("/repos/a");

    const terminal = bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 3,
      method: "open_terminal",
      params: { repoPath: "/repos/a/sub" },
    });
    await answerWorkdir(2);
    await terminal;
    expect(createTerminal).toHaveBeenCalledWith("/repos/a", "Browsitory: a");

    const diff = bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 4,
      method: "open_diff_tool",
      params: { repoPath: "/repos/a/sub", path: "x.ts", source: { kind: "Unstaged" } },
    });
    await answerWorkdir(3);
    await diff;
    expect(openDiff).toHaveBeenCalledWith(
      expect.stringMatching(/^browsitory-file:\/x\.ts\?/),
      "file:///repos/a/x.ts",
      "x.ts (Index ↔ Working Tree)",
    );

    const merge = bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 5,
      method: "open_merge_tool",
      params: { repoPath: "/repos/a/sub", path: "x.ts" },
    });
    await answerWorkdir(4);
    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(6));
    const check = writtenRequest(child, 5);
    expect(check).toMatchObject({ method: "check_merge_target", params: { repoPath: "/repos/a/sub", path: "x.ts" } });
    child.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: check.id, result: null })}\n`);
    await merge;
    expect(openMergeEditor).toHaveBeenCalledWith(expect.objectContaining({ output: "file:///repos/a/x.ts" }));

    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", id: 1, result: null },
      { jsonrpc: "2.0", id: 2, result: null },
      { jsonrpc: "2.0", id: 3, result: null },
      { jsonrpc: "2.0", id: 4, result: null },
      // The merge editor fell back to a plain open: still handed off to VSCode.
      { jsonrpc: "2.0", id: 5, result: "HandedOff" },
    ]);
  });

  it("saves a file version to the path picked in the save dialog (#446)", async () => {
    const { bridge, child, postToWebview, showSaveDialog } = createBridge({ savePath: "/home/me/main.rs" });
    const save = bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 1,
      method: "save_file_version",
      params: { repoPath: "/repos/a", commitId: "abc", path: "src/main.rs" },
    });
    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(1));
    expect(showSaveDialog).toHaveBeenCalledWith("main.rs");
    const write = writtenRequest(child, 0);
    expect(write).toMatchObject({
      method: "write_file_version",
      params: { repoPath: "/repos/a", commitId: "abc", path: "src/main.rs", destination: "/home/me/main.rs" },
    });
    child.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: write.id, result: null })}\n`);
    await save;
    expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: "/home/me/main.rs" });
  });

  it("writes nothing when the save dialog is cancelled, and refuses an unsafe path", async () => {
    const { bridge, spawn, postToWebview, showSaveDialog } = createBridge({ savePath: undefined });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 1,
      method: "save_file_version",
      params: { repoPath: "/repos/a", commitId: "abc", path: "a.txt" },
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 2,
      method: "save_file_version",
      params: { repoPath: "/repos/a", commitId: "abc", path: "../a.txt" },
    });
    expect(spawn).not.toHaveBeenCalled();
    expect(showSaveDialog).toHaveBeenCalledTimes(1);
    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", id: 1, result: null },
      { jsonrpc: "2.0", id: 2, error: { code: -32602, message: "Invalid path." } },
    ]);
  });


  describe("export_archive (#1303)", () => {
    const request = {
      operationId: "export-1",
      commitId: "abc",
      folder: null,
      prefix: "repo-abc1234/",
      format: "Zip",
      suggestedName: "repo-abc1234.zip",
    };

    it("writes the archive to the path picked in the save dialog", async () => {
      const { bridge, child, postToWebview, showSaveDialog } = createBridge({ savePath: "/home/me/release.zip" });
      const exported = bridge.handleWebviewMessage({
        jsonrpc: "2.0",
        id: 1,
        method: "export_archive",
        params: { repoPath: "/repos/a", request },
      });
      await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(1));
      expect(showSaveDialog).toHaveBeenCalledWith("repo-abc1234.zip");
      const write = writtenRequest(child, 0);
      expect(write).toMatchObject({
        method: "write_archive",
        params: { repoPath: "/repos/a", request, destination: "/home/me/release.zip" },
      });
      const outcome = { path: "/home/me/release.zip", format: "Zip", files: 3 };
      child.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: write.id, result: outcome })}\n`);
      await exported;
      expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: outcome });
    });

    it("offers only the suggested name's last part, and writes nothing when cancelled", async () => {
      const { bridge, spawn, postToWebview, showSaveDialog } = createBridge({ savePath: undefined });
      await bridge.handleWebviewMessage({
        jsonrpc: "2.0",
        id: 1,
        method: "export_archive",
        params: { repoPath: "/repos/a", request: { ...request, suggestedName: "../up\\release.tar.gz" } },
      });
      expect(showSaveDialog).toHaveBeenCalledWith("release.tar.gz");
      expect(spawn).not.toHaveBeenCalled();
      expect(postToWebview).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 1, result: null });
    });

    it("refuses a request without the archive's details", async () => {
      const { bridge, spawn, postToWebview, showSaveDialog } = createBridge({ savePath: "/home/me/x.zip" });
      await bridge.handleWebviewMessage({
        jsonrpc: "2.0",
        id: 1,
        method: "export_archive",
        params: { repoPath: "/repos/a", request: "x" },
      });
      expect(showSaveDialog).not.toHaveBeenCalled();
      expect(spawn).not.toHaveBeenCalled();
      expect(postToWebview).toHaveBeenCalledWith(
        expect.objectContaining({ id: 1, error: expect.objectContaining({ code: -32602 }) }),
      );
    });

    it("never forwards the webview's write_archive to the sidecar", async () => {
      const { bridge, spawn, postToWebview } = createBridge();
      await bridge.handleWebviewMessage({
        jsonrpc: "2.0",
        id: 1,
        method: "write_archive",
        params: { repoPath: "/repos/a", request, destination: "/etc/passwd" },
      });
      expect(spawn).not.toHaveBeenCalled();
      expect(postToWebview).toHaveBeenCalledWith(expect.objectContaining({ id: 1, error: expect.anything() }));
    });
  });
  it("never forwards the webview's write_file_version to the sidecar", async () => {
    const { bridge, spawn, postToWebview } = createBridge();
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 1,
      method: "write_file_version",
      params: { repoPath: "/repos/a", commitId: "abc", path: "a.txt", destination: "/etc/passwd" },
    });
    expect(spawn).not.toHaveBeenCalled();
    expect(postToWebview).toHaveBeenCalledWith(expect.objectContaining({ id: 1, error: expect.anything() }));
  });

  it("does not open the merge editor when the sidecar refuses the merge target", async () => {
    const { bridge, child, postToWebview, openMergeEditor } = createBridge();
    const merge = bridge.handleWebviewMessage({
      jsonrpc: "2.0",
      id: 7,
      method: "open_merge_tool",
      params: { repoPath: "/r", path: "link" },
    });
    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(1));
    const workdir = writtenRequest(child, 0);
    child.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: workdir.id, result: "/r" })}\n`);
    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(2));
    const check = writtenRequest(child, 1);
    expect(check).toMatchObject({ method: "check_merge_target" });
    child.stdout.push(
      `${JSON.stringify({
        jsonrpc: "2.0",
        id: check.id,
        error: { code: -32000, message: "link is a symbolic link, which a merge tool can't merge." },
      })}\n`,
    );
    await merge;
    expect(openMergeEditor).not.toHaveBeenCalled();
    const reply = postToWebview.mock.calls.at(-1)?.[0] as { id: number; error?: { message: string } };
    expect(reply.id).toBe(7);
    expect(reply.error?.message).toContain("is a symbolic link");
  });

  it("rejects malformed launch params without asking the sidecar", async () => {
    const { bridge, spawn, postToWebview, openFile, openDiff } = createBridge();
    const send = (id: number, method: string, params: Record<string, unknown>) =>
      bridge.handleWebviewMessage({ jsonrpc: "2.0", id, method, params });

    await send(1, "open_in_editor", { repoPath: "/r", path: "../x", line: null });
    await send(2, "open_in_editor", { repoPath: "/r", path: "/etc/passwd", line: null });
    await send(3, "open_in_editor", { repoPath: "/r", path: "a", line: "4" });
    await send(4, "open_diff_tool", { repoPath: "/r", path: "a", source: { kind: "Commit", commitId: "abc" } });
    await send(5, "open_diff_tool", { repoPath: "/r", path: "a", source: { kind: "Range", fromId: "-x", toId: null, oldPath: null } });
    await send(6, "open_merge_tool", { repoPath: "/r", path: "a", extra: true });
    await send(7, "open_diff_tool", { repoPath: "/r", path: "a", source: { kind: "Commit", commitId: "abc", oldPath: "../b" } });
    await send(8, "open_diff_tool", { repoPath: "/r", path: "a", source: { kind: "Staged", oldPath: "../b" } });
    await send(9, "open_diff_tool", { repoPath: "/r", path: "a", source: { kind: "Staged", oldPath: 3 } });

    expect(spawn).not.toHaveBeenCalled();
    expect(openFile).not.toHaveBeenCalled();
    expect(openDiff).not.toHaveBeenCalled();
    const replies = postToWebview.mock.calls.map(([message]) => message as { id: number; error: { code: number; message: string } });
    expect(replies.map((r) => [r.id, r.error.code])).toEqual([
      [1, -32602],
      [2, -32602],
      [3, -32602],
      [4, -32602],
      [5, -32602],
      [6, -32602],
      [7, -32602],
      [8, -32602],
      [9, -32602],
    ]);
    expect(replies[0]?.error.message).toBe("Invalid path.");
  });

  it("serves file versions to the content provider through the sidecar", async () => {
    const { bridge, child } = createBridge();
    const text = bridge.readFileVersion({ repoPath: "/r", path: "a.ts", version: { kind: "Head" } });
    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(1));
    const request = writtenRequest(child, 0);
    expect(request).toMatchObject({
      method: "read_file_version",
      params: { repoPath: "/r", path: "a.ts", version: { kind: "Head" } },
    });
    child.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: request.id, result: { text: null } })}\n`);
    await expect(text).resolves.toBe("");

    const second = bridge.readFileVersion({ repoPath: "/r", path: "a.ts", version: { kind: "Index" } });
    await vi.waitFor(() => expect(child.stdin.write).toHaveBeenCalledTimes(2));
    const next = writtenRequest(child, 1);
    child.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: next.id, result: { text: "hello" } })}\n`);
    await expect(second).resolves.toBe("hello");
  });

  it("resolves development and packaged binaries at isolated paths", () => {
    expect(resolveDevelopmentSidecarPath("/workspace/extension", "linux")).toBe(
      "/workspace/target/debug/vscode-sidecar",
    );
    expect(resolveDevelopmentSidecarPath("/workspace/extension", "win32")).toBe(
      "/workspace/target/debug/vscode-sidecar.exe",
    );
    expect(resolvePackagedSidecarPath("/workspace/extension", "linux")).toBe(
      "/workspace/extension/bin/vscode-sidecar",
    );
  });

  it("ends the sidecar's stdin when disposed and kills it only after the grace period (#961)", async () => {
    vi.useFakeTimers();
    try {
      const { bridge, child } = createBridge();
      await bridge.handleWebviewMessage({
        jsonrpc: "2.0",
        id: 31,
        method: "get_status",
        params: { repoPath: "/repo" },
      });

      await bridge.dispose();

      expect(child.stdin.end).toHaveBeenCalledOnce();
      expect(child.kill).not.toHaveBeenCalled();
      vi.advanceTimersByTime(SIDECAR_EXIT_GRACE_MS - 1);
      expect(child.kill).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1);
      expect(child.kill).toHaveBeenCalledOnce();
      expect(child.listenerCount("exit")).toBe(0);
      expect(child.stdin.listenerCount("error")).toBe(0);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("never kills a disposed sidecar that exits within the grace period (#961)", async () => {
    vi.useFakeTimers();
    try {
      const { bridge, child } = createBridge();
      await bridge.handleWebviewMessage({
        jsonrpc: "2.0",
        id: 32,
        method: "stage_file",
        params: { repoPath: "/repo", path: "a.txt" },
      });

      await bridge.dispose();
      vi.advanceTimersByTime(SIDECAR_EXIT_GRACE_MS - 1);
      child.emit("exit", 0, null);
      vi.advanceTimersByTime(SIDECAR_EXIT_GRACE_MS);

      expect(child.stdin.end).toHaveBeenCalledOnce();
      expect(child.kill).not.toHaveBeenCalled();
      expect(child.listenerCount("exit")).toBe(0);
      expect(child.stdin.listenerCount("error")).toBe(0);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("restores persisted repositories before forwarding the first request after exit", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const { bridge, spawn, postToWebview } = createBridge({
      spawnResults: [first, replacement],
      openRepos: ["/repo"],
    });

    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 41, method: "get_status", params: { repoPath: "/repo" },
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 42, method: "list_recent_repos", params: {},
    });

    first.emit("exit", 17, null);

    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      {
        jsonrpc: "2.0",
        id: 41,
        error: { code: -32001, message: "Browsitory sidecar exited with code 17" },
      },
      {
        jsonrpc: "2.0",
        id: 42,
        error: { code: -32001, message: "Browsitory sidecar exited with code 17" },
      },
      {
        jsonrpc: "2.0",
        method: "transportStatus",
        params: {
          state: "reconnecting",
          message: "Browsitory sidecar exited with code 17",
        },
      },
    ]);
    expect(spawn).toHaveBeenCalledOnce();

    const next = {
      jsonrpc: "2.0" as const,
      id: 43,
      method: "get_status",
      params: { repoPath: "/repo" },
    };
    const handling = bridge.handleWebviewMessage(next);
    await completePersistedRepositoryRestore(replacement, ["/repo"]);
    await handling;

    expect(spawn).toHaveBeenCalledTimes(2);
    expect(writtenRequest(replacement, 1)).toEqual(next);
    expect(first.stdin.write).not.toHaveBeenCalledWith(`${JSON.stringify(next)}\n`);
  });

  it("handles a process error like an exit without replaying pending requests", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const { bridge, spawn, postToWebview } = createBridge({
      spawnResults: [first, replacement],
    });
    const pending = [
      { jsonrpc: "2.0" as const, id: 51, method: "get_status", params: { repoPath: "/repo" } },
      { jsonrpc: "2.0" as const, id: 52, method: "commit", params: { repoPath: "/repo", message: "once" } },
    ];
    for (const request of pending) await bridge.handleWebviewMessage(request);

    first.emit("error", new Error("crashed"));

    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      {
        jsonrpc: "2.0",
        id: 51,
        error: { code: -32001, message: "Browsitory sidecar process error: crashed" },
      },
      {
        jsonrpc: "2.0",
        id: 52,
        error: { code: -32001, message: "Browsitory sidecar process error: crashed" },
      },
      {
        jsonrpc: "2.0",
        method: "transportStatus",
        params: {
          state: "reconnecting",
          message: "Browsitory sidecar process error: crashed",
        },
      },
    ]);

    const retry = {
      jsonrpc: "2.0" as const,
      id: 53,
      method: "get_status",
      params: { repoPath: "/repo" },
    };
    const handling = bridge.handleWebviewMessage(retry);
    await completePersistedRepositoryRestore(replacement);
    await handling;

    expect(spawn).toHaveBeenCalledTimes(2);
    expect(replacement.stdin.write).toHaveBeenCalledTimes(1);
    expect(replacement.stdin.write).toHaveBeenCalledWith(`${JSON.stringify(retry)}\n`);
    expect(first.stdin.write).toHaveBeenCalledTimes(2);
  });

  it("aborts repository restoration when the replacement sidecar exits", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const nextReplacement = new FakeSidecar();
    const { bridge, spawn, postToWebview } = createBridge({
      spawnResults: [first, replacement, nextReplacement],
      openRepos: ["/repo-a", "/repo-b"],
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 54, method: "get_status", params: { repoPath: "/repo-a" },
    });
    first.emit("exit", 1, null);
    postToWebview.mockClear();

    const retry = {
      jsonrpc: "2.0" as const,
      id: 55,
      method: "get_status",
      params: { repoPath: "/repo-a" },
    };
    const handling = bridge.handleWebviewMessage(retry);
    await vi.waitFor(() => expect(replacement.stdin.write).toHaveBeenCalledTimes(1));
    expect(writtenRequest(replacement, 0)).toMatchObject({ method: "open_repo", params: { path: "/repo-a" } });
    replacement.emit("exit", 9, null);
    await handling;

    expect(replacement.stdin.write).toHaveBeenCalledTimes(1);
    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 55,
      error: { code: -32001, message: "Browsitory sidecar exited with code 9" },
    });

    const nextHandling = bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 56, method: "list_recent_repos", params: {},
    });
    await completePersistedRepositoryRestore(nextReplacement, ["/repo-a", "/repo-b"]);
    await nextHandling;
    expect(spawn).toHaveBeenCalledTimes(3);
  });

  it("handles a synchronous stdin write failure and never replays the failed mutation", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    first.stdin.write
      .mockImplementationOnce(() => true)
      .mockImplementationOnce(() => {
        throw new Error("broken pipe");
      });
    const { bridge, spawn, postToWebview } = createBridge({
      spawnResults: [first, replacement],
    });
    const status = {
      jsonrpc: "2.0" as const,
      id: 61,
      method: "get_status",
      params: { repoPath: "/repo" },
    };
    const mutation = {
      jsonrpc: "2.0" as const,
      id: 62,
      method: "commit",
      params: { repoPath: "/repo", message: "once" },
    };

    await bridge.handleWebviewMessage(status);
    await bridge.handleWebviewMessage(mutation);

    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      {
        jsonrpc: "2.0",
        id: 61,
        error: {
          code: -32001,
          message: "Browsitory sidecar stdin write failed: broken pipe",
        },
      },
      {
        jsonrpc: "2.0",
        id: 62,
        error: {
          code: -32001,
          message: "Browsitory sidecar stdin write failed: broken pipe",
        },
      },
      {
        jsonrpc: "2.0",
        method: "transportStatus",
        params: {
          state: "reconnecting",
          message: "Browsitory sidecar stdin write failed: broken pipe",
        },
      },
    ]);

    const retry = {
      jsonrpc: "2.0" as const,
      id: 63,
      method: "get_status",
      params: { repoPath: "/repo" },
    };
    const handling = bridge.handleWebviewMessage(retry);
    await completePersistedRepositoryRestore(replacement);
    await handling;

    expect(spawn).toHaveBeenCalledTimes(2);
    expect(replacement.stdin.write).toHaveBeenCalledWith(`${JSON.stringify(retry)}\n`);
    expect(replacement.stdin.write).not.toHaveBeenCalledWith(`${JSON.stringify(mutation)}\n`);
  });

  it("moves to failed when a reconnect spawn fails and retries only on a later request", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const { bridge, spawn, postToWebview } = createBridge({
      spawnResults: [first, new Error("executable missing"), replacement],
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 71, method: "get_status", params: { repoPath: "/repo" },
    });
    first.emit("exit", 1, null);
    postToWebview.mockClear();

    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 72, method: "get_status", params: { repoPath: "/repo" },
    });

    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      {
        jsonrpc: "2.0",
        id: 72,
        error: {
          code: -32001,
          message: "Browsitory sidecar failed to start: executable missing",
        },
      },
      {
        jsonrpc: "2.0",
        method: "transportStatus",
        params: {
          state: "failed",
          message: "Browsitory sidecar failed to start: executable missing",
        },
      },
    ]);
    expect(spawn).toHaveBeenCalledTimes(2);

    const retry = {
      jsonrpc: "2.0" as const,
      id: 73,
      method: "list_recent_repos",
      params: {},
    };
    const handling = bridge.handleWebviewMessage(retry);
    await completePersistedRepositoryRestore(replacement);
    await handling;

    expect(spawn).toHaveBeenCalledTimes(3);
    expect(replacement.stdin.write).toHaveBeenCalledWith(`${JSON.stringify(retry)}\n`);
  });

  it("rejects pending requests and removes process listeners when disposed", async () => {
    vi.useFakeTimers();
    try {
      const child = new FakeSidecar();
      const { bridge, postToWebview } = createBridge({ spawnResults: [child] });
      await bridge.handleWebviewMessage({
        jsonrpc: "2.0", id: 81, method: "get_status", params: { repoPath: "/repo" },
      });
      await bridge.handleWebviewMessage({
        jsonrpc: "2.0", id: 82, method: "list_recent_repos", params: {},
      });

      await bridge.dispose();
      vi.advanceTimersByTime(SIDECAR_EXIT_GRACE_MS);

      expect(child.stdin.end).toHaveBeenCalledOnce();
      expect(child.kill).toHaveBeenCalledOnce();
      expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
        {
          jsonrpc: "2.0",
          id: 81,
          error: { code: -32001, message: "Browsitory sidecar bridge disposed" },
        },
        {
          jsonrpc: "2.0",
          id: 82,
          error: { code: -32001, message: "Browsitory sidecar bridge disposed" },
        },
        {
          jsonrpc: "2.0",
          method: "transportStatus",
          params: { state: "failed", message: "Browsitory sidecar bridge disposed" },
        },
      ]);
      expect(child.listenerCount("error")).toBe(0);
      expect(child.listenerCount("exit")).toBe(0);
      expect(child.stdin.listenerCount("error")).toBe(0);
      expect(child.stdout.listenerCount("data")).toBe(0);
      expect(child.stderr.listenerCount("data")).toBe(0);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

});

// #1465: a sidecar the machine can't run (a C library too old for it, a missing file) dies
// before it answers anything, writing why to stderr. The banner says why, and it isn't started
// again for every later request.
describe("SidecarBridge when the sidecar can't start", () => {
  const LOADER_ERROR =
    "/ext/bin/vscode-sidecar: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.38' not found (required by /ext/bin/vscode-sidecar)\n" +
    "/ext/bin/vscode-sidecar: /lib/x86_64-linux-gnu/libc.so.6: weak version `GLIBC_2.39' not found (required by /ext/bin/vscode-sidecar)\n";
  const EXPECTED =
    "Browsitory sidecar couldn't start (exited with code 1): " +
    "/ext/bin/vscode-sidecar: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.38' not found (required by /ext/bin/vscode-sidecar) " +
    "/ext/bin/vscode-sidecar: /lib/x86_64-linux-gnu/libc.so.6: weak version `GLIBC_2.39' not found (required by /ext/bin/vscode-sidecar). " +
    "Close and reopen the Browsitory panel to try again.";

  it("shows the stderr of a sidecar that exits before answering, and doesn't start it again", async () => {
    const first = new FakeSidecar();
    const second = new FakeSidecar();
    const { bridge, spawn, postToWebview, appendLine } = createBridge({ spawnResults: [first, second] });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "list_recent_repos", params: {} });
    first.stderr.push(LOADER_ERROR);
    first.emit("exit", 1, null);

    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", id: 1, error: { code: -32001, message: EXPECTED } },
      { jsonrpc: "2.0", method: "transportStatus", params: { state: "failed", message: EXPECTED } },
    ]);
    expect(appendLine).toHaveBeenCalledWith(EXPECTED);
    postToWebview.mockClear();

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 2, method: "list_recent_repos", params: {} });

    expect(spawn).toHaveBeenCalledOnce();
    expect(second.stdin.write).not.toHaveBeenCalled();
    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", id: 2, error: { code: -32001, message: EXPECTED } },
      { jsonrpc: "2.0", method: "transportStatus", params: { state: "failed", message: EXPECTED } },
    ]);
  });

  it("keeps only the start of a long stderr", async () => {
    const { bridge, child, postToWebview } = createBridge();

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 3, method: "list_recent_repos", params: {} });
    child.stderr.push("x".repeat(5000));
    child.emit("exit", 1, null);

    const status = postToWebview.mock.calls.map(([message]) => message).at(-1) as {
      params: { state: string; message: string };
    };
    expect(status.params.state).toBe("failed");
    expect(status.params.message).toBe(
      `Browsitory sidecar couldn't start (exited with code 1): ${"x".repeat(1000)}…. Close and reopen the Browsitory panel to try again.`,
    );
  });

  it("starts a sidecar again after it exits with stderr once it had answered", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const { bridge, spawn, postToWebview } = createBridge({ spawnResults: [first, replacement] });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 4, method: "list_recent_repos", params: {} });
    first.stdout.push(`${JSON.stringify({ jsonrpc: "2.0", id: 4, result: [] })}\n`);
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 5, method: "list_recent_repos", params: {} });
    first.stderr.push("thread 'main' panicked\n");
    first.emit("exit", 101, null);

    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      method: "transportStatus",
      params: { state: "reconnecting", message: "Browsitory sidecar exited with code 101" },
    });

    const handling = bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 6, method: "list_recent_repos", params: {} });
    await completePersistedRepositoryRestore(replacement);
    await handling;
    expect(spawn).toHaveBeenCalledTimes(2);
  });

  it("starts a sidecar again after it exits before answering without a word on stderr", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const { bridge, spawn, postToWebview } = createBridge({ spawnResults: [first, replacement] });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 7, method: "list_recent_repos", params: {} });
    first.emit("exit", null, "SIGKILL");

    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      method: "transportStatus",
      params: { state: "reconnecting", message: "Browsitory sidecar exited after signal SIGKILL" },
    });

    const handling = bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 8, method: "list_recent_repos", params: {} });
    await completePersistedRepositoryRestore(replacement);
    await handling;
    expect(spawn).toHaveBeenCalledTimes(2);
  });
});

describe("LineAccumulator", () => {
  it("emits each complete line, joins a line split across chunks, and holds a trailing partial", () => {
    const lines: string[] = [];
    const accumulator = new LineAccumulator((line) => lines.push(line));

    accumulator.push("one\ntwo\nthr");
    expect(lines).toEqual(["one", "two"]);
    accumulator.push("e");
    accumulator.push("e\n\nfour");
    expect(lines).toEqual(["one", "two", "three", ""]);
    accumulator.push("\n");
    expect(lines).toEqual(["one", "two", "three", "", "four"]);
  });

  it("reassembles one huge line from many small chunks in linear time", () => {
    const lines: string[] = [];
    const accumulator = new LineAccumulator((line) => lines.push(line));
    const chunk = "x".repeat(16 * 1024);
    const chunkCount = 1024; // 16 MiB: the old `buffered += chunk; split` took tens of seconds here

    const started = performance.now();
    for (let index = 0; index < chunkCount; index += 1) accumulator.push(chunk);
    accumulator.push("\n");
    const elapsedMs = performance.now() - started;

    expect(lines).toHaveLength(1);
    expect(lines[0]).toHaveLength(chunk.length * chunkCount);
    // Generous bound: linear accumulation finishes in milliseconds; this only trips on a
    // regression back to rescanning the whole buffer per chunk.
    expect(elapsedMs).toBeLessThan(3000);
  });
});

describe("SidecarBridge stdout framing", () => {
  it("relays a multi-megabyte response line delivered in many chunks alongside small lines", async () => {
    const { bridge, child, postToWebview } = createBridge();
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 5, method: "get_file_sides", params: { repoPath: "/repo" },
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 6, method: "get_status", params: { repoPath: "/repo" },
    });
    await bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 7, method: "get_status", params: { repoPath: "/repo" },
    });
    postToWebview.mockClear();

    const big = { jsonrpc: "2.0", id: 5, result: { text: "y".repeat(4 * 1024 * 1024) } };
    const small1 = { jsonrpc: "2.0", id: 6, result: null };
    const small2 = { jsonrpc: "2.0", id: 7, result: "ok" };
    const bytes = Buffer.from(`${JSON.stringify(big)}\n${JSON.stringify(small1)}\r\n${JSON.stringify(small2)}\n`);
    for (let offset = 0; offset < bytes.length; offset += 64 * 1024) {
      child.stdout.push(bytes.subarray(offset, offset + 64 * 1024));
    }

    expect(postToWebview).toHaveBeenCalledTimes(3);
    expect(postToWebview).toHaveBeenNthCalledWith(1, big);
    expect(postToWebview).toHaveBeenNthCalledWith(2, small1);
    expect(postToWebview).toHaveBeenNthCalledWith(3, small2);
  });
});

// #1128 (owner decision): each VSCode window keeps its own tabs, in its workspaceState; the
// desktop app keeps its tabs in config.toml, which the extension neither reads nor writes.
describe("SidecarBridge open tabs per window (#1128)", () => {
  const tabs = {
    entries: [
      { path: "/repos/a", workspaceId: null },
      { path: "/repos/b", workspaceId: "ws-1" },
    ],
    activePath: "/repos/b",
  };

  it("keeps the window's open tabs in its workspaceState, without the sidecar", async () => {
    const { bridge, spawn, postToWebview, workspaceUpdate, update } = createBridge();

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 1, method: "persist_open_repos", params: tabs });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 2, method: "list_open_repos", params: {} });

    expect(spawn).not.toHaveBeenCalled();
    expect(workspaceUpdate).toHaveBeenCalledWith("openRepos", tabs);
    expect(update).not.toHaveBeenCalledWith("openRepos", expect.anything());
    expect(postToWebview.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", id: 1, result: null },
      { jsonrpc: "2.0", id: 2, result: tabs },
    ]);
  });

  it("answers no tabs in a window that saved none, without asking the sidecar", async () => {
    const { bridge, spawn, postToWebview } = createBridge();

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 3, method: "list_open_repos", params: {} });

    expect(spawn).not.toHaveBeenCalled();
    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 3,
      result: { entries: [], activePath: null },
    });
  });

  it("answers no tabs when the stored state is malformed", async () => {
    const { bridge, postToWebview, workspaceUpdate } = createBridge();
    await workspaceUpdate("openRepos", { entries: [{ path: 7 }], activePath: null });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 4, method: "list_open_repos", params: {} });

    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 4,
      result: { entries: [], activePath: null },
    });
  });

  it.each([
    ["entries that aren't a list", { entries: "x", activePath: null }],
    ["an entry without workspaceId", { entries: [{ path: "/repos/a" }], activePath: null }],
    ["an entry with another key", { entries: [{ path: "/repos/a", workspaceId: null, x: 1 }], activePath: null }],
    ["a path that isn't a string", { entries: [{ path: 1, workspaceId: null }], activePath: null }],
    ["an activePath that isn't a string or null", { entries: [], activePath: 3 }],
    ["a missing activePath", { entries: [] }],
  ])("refuses persist_open_repos with %s and keeps the stored tabs", async (_name, params) => {
    const { bridge, postToWebview, workspaceUpdate } = createBridge({ openRepos: ["/repos/kept"] });

    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 5, method: "persist_open_repos", params });

    expect(workspaceUpdate).not.toHaveBeenCalled();
    expect(postToWebview).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 5,
      error: { code: -32602, message: expect.stringContaining("persist_open_repos") },
    });
  });

  it("reopens the tabs this window saved after the sidecar restarts", async () => {
    const first = new FakeSidecar();
    const replacement = new FakeSidecar();
    const { bridge } = createBridge({ spawnResults: [first, replacement] });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 6, method: "get_status", params: { repoPath: "/repos/a" } });
    await bridge.handleWebviewMessage({ jsonrpc: "2.0", id: 7, method: "persist_open_repos", params: tabs });
    first.emit("exit", 1, null);

    const handling = bridge.handleWebviewMessage({
      jsonrpc: "2.0", id: 8, method: "get_status", params: { repoPath: "/repos/a" },
    });
    await completePersistedRepositoryRestore(replacement, ["/repos/a", "/repos/b"]);
    await handling;

    expect(writtenRequest(replacement, 2)).toMatchObject({ id: 8, method: "get_status" });
  });
});
