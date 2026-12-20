import { EventEmitter } from "node:events";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ExtensionContext, Uri } from "vscode";

class FakeWritable extends EventEmitter {
  readonly write = vi.fn((_chunk: string) => true);
  readonly end = vi.fn();
}

class FakeChild extends EventEmitter {
  readonly stdin = new FakeWritable();
  readonly stdout = new EventEmitter();
  readonly stderr = new EventEmitter();
  readonly kill = vi.fn(() => true);
}

function fakeUri(fsPath: string): Uri {
  return {
    fsPath,
    toString: () => `vscode-resource:${fsPath}`,
  } as unknown as Uri;
}

function createHarness() {
  const child = new FakeChild();
  const spawn = vi.fn(() => child);
  const postMessage = vi.fn(async (_message: unknown) => true);
  const appendLine = vi.fn();
  const showOutput = vi.fn();
  const messageListeners = new Set<(message: unknown) => void>();
  const panelDisposeListeners = new Set<() => void>();
  const viewStateListeners = new Set<(event: { webviewPanel: { visible: boolean } }) => void>();
  const commands = new Map<string, (...args: unknown[]) => unknown>();
  let serializer: { deserializeWebviewPanel: (panel: unknown, state: unknown) => Promise<void> } | undefined;
  /** Paths `workspace.fs.stat` finds. */
  const existing = new Set<string>();
  /** The folders `workspace.fs.readDirectory` lists, by parent folder. */
  const subfolders = new Map<string, string[]>();
  const settings = new Map<string, unknown>();
  /** Files `workspace.fs.readFile` reads, by path. */
  const files = new Map<string, string>();
  /** The file watchers' change listeners (#900). */
  const watchers: Array<{ base: string; pattern: string; listeners: Set<() => void> }> = [];
  const configurationListeners = new Set<(event: { affectsConfiguration: (section: string) => boolean }) => void>();
  const statusBarItem = {
    text: "",
    tooltip: undefined as string | undefined,
    command: undefined as string | undefined,
    name: undefined as string | undefined,
    visible: false,
    show: vi.fn(() => {
      statusBarItem.visible = true;
    }),
    hide: vi.fn(() => {
      statusBarItem.visible = false;
    }),
    dispose: vi.fn(),
  };
  /** VSCode's Git extension (#781): its API's commit hover providers, and whether it is enabled. */
  type HoverProvider = {
    provideAvatar: (...args: unknown[]) => unknown;
    provideHoverCommands: (repository: unknown) => unknown;
    provideMessageLinks: (...args: unknown[]) => unknown;
  };
  const hoverProviders = new Set<HoverProvider>();
  const enablementListeners = new Set<(enabled: boolean) => void>();
  const gitExports = {
    enabled: true,
    onDidChangeEnablement: (listener: (enabled: boolean) => void) => {
      enablementListeners.add(listener);
      return { dispose: () => enablementListeners.delete(listener) };
    },
    getAPI: vi.fn((_version: number) => {
      if (!gitExports.enabled) throw new Error("Git model not found");
      return {
        registerSourceControlHistoryItemDetailsProvider: vi.fn((provider: HoverProvider) => {
          hoverProviders.add(provider);
          return { dispose: () => hoverProviders.delete(provider) };
        }),
      };
    }),
  };
  const gitExtension = {
    isActive: true,
    exports: gitExports,
    activate: vi.fn(async () => {
      gitExtension.isActive = true;
      return gitExports;
    }),
  };
  let gitInstalled = true;
  let contentProvider:
    | {
        provideTextDocumentContent: (uri: { path: string; query: string }) => Promise<string>;
        onDidChange?: (listener: (uri: unknown) => void) => { dispose: () => void };
      }
    | undefined;

  const webview = {
    cspSource: "vscode-webview:",
    html: "",
    asWebviewUri: (uri: Uri) => uri,
    postMessage,
    onDidReceiveMessage(listener: (message: unknown) => void) {
      messageListeners.add(listener);
      return { dispose: () => messageListeners.delete(listener) };
    },
  };
  const panel = {
    webview,
    viewColumn: 1,
    reveal: vi.fn(),
    dispose: vi.fn(),
    iconPath: undefined as Uri | undefined,
    visible: true,
    active: true,
    onDidDispose(listener: () => void) {
      panelDisposeListeners.add(listener);
      return { dispose: () => panelDisposeListeners.delete(listener) };
    },
    onDidChangeViewState(listener: (event: { webviewPanel: { visible: boolean } }) => void) {
      viewStateListeners.add(listener);
      return { dispose: () => viewStateListeners.delete(listener) };
    },
  };
  const vscode = {
    window: {
      createOutputChannel: vi.fn(() => ({ appendLine, show: showOutput, dispose: vi.fn() })),
      createWebviewPanel: vi.fn(() => panel),
      showOpenDialog: vi.fn(async () => undefined),
      showInformationMessage: vi.fn(async () => undefined),
      showQuickPick: vi.fn(async (_items: unknown, _options?: unknown): Promise<unknown> => undefined),
      createStatusBarItem: vi.fn(() => statusBarItem),
      activeTextEditor: undefined as
        | undefined
        | {
            document: { uri: { scheme: string; fsPath: string } };
            selection: {
              start: { line: number };
              end: { line: number; character: number };
              active?: { line: number };
            };
          },
      registerWebviewPanelSerializer: vi.fn((_viewType: string, value: typeof serializer) => {
        serializer = value;
        return { dispose: vi.fn() };
      }),
    },
    commands: {
      registerCommand: vi.fn((name: string, handler: (...args: unknown[]) => unknown) => {
        commands.set(name, handler);
        return { dispose: () => commands.delete(name) };
      }),
      executeCommand: vi.fn(async () => undefined),
    },
    workspace: {
      /** A trusted workspace, VSCode's default; the bridge tells an untrusted one's sidecar. */
      isTrusted: true,
      workspaceFolders: undefined as undefined | Array<{ uri: { scheme: string; fsPath: string } }>,
      /** The documents VSCode has open, diff editor sides included (#1132). */
      textDocuments: [] as Array<{ uri: unknown }>,
      fs: {
        stat: vi.fn(async (uri: Uri) => {
          if (!existing.has(uri.fsPath)) throw new Error("ENOENT");
          return {};
        }),
        readDirectory: vi.fn(async (uri: Uri) => (subfolders.get(uri.fsPath) ?? []).map((name) => [name, 2])),
        readFile: vi.fn(async (uri: Uri) => {
          const text = files.get(uri.fsPath);
          if (text === undefined) throw new Error("ENOENT");
          return new TextEncoder().encode(text);
        }),
      },
      createFileSystemWatcher: vi.fn((pattern: { base: string; pattern: string }) => {
        const watcher = { base: pattern.base, pattern: pattern.pattern, listeners: new Set<() => void>() };
        watchers.push(watcher);
        const on = (listener: () => void) => {
          watcher.listeners.add(listener);
          return { dispose: () => watcher.listeners.delete(listener) };
        };
        return { onDidChange: on, onDidCreate: on, onDidDelete: on, dispose: vi.fn() };
      }),
      getConfiguration: vi.fn((section: string) => ({
        get: (key: string, fallback?: unknown) => settings.get(`${section}.${key}`) ?? fallback,
      })),
      onDidChangeConfiguration: vi.fn((listener: (event: { affectsConfiguration: (section: string) => boolean }) => void) => {
        configurationListeners.add(listener);
        return { dispose: () => configurationListeners.delete(listener) };
      }),
      registerTextDocumentContentProvider: vi.fn((_scheme: string, provider: NonNullable<typeof contentProvider>) => {
        contentProvider = provider;
        return { dispose: vi.fn() };
      }),
    },
    extensions: {
      getExtension: vi.fn((id: string) => (id === "vscode.git" && gitInstalled ? gitExtension : undefined)),
    },
    env: { openExternal: vi.fn(async () => true) },
    Uri: {
      joinPath: (base: Uri, ...parts: string[]) => fakeUri([base.fsPath, ...parts].join("/")),
      parse: (value: string) => fakeUri(value),
      file: (value: string) => fakeUri(value),
    },
    RelativePattern: class {
      readonly base: string;
      constructor(
        base: Uri,
        readonly pattern: string,
      ) {
        this.base = base.fsPath;
      }
    },
    EventEmitter: class<T> {
      private readonly listeners = new Set<(value: T) => void>();
      readonly event = (listener: (value: T) => void) => {
        this.listeners.add(listener);
        return { dispose: () => this.listeners.delete(listener) };
      };
      fire(value: T) {
        for (const listener of [...this.listeners]) listener(value);
      }
      dispose() {
        this.listeners.clear();
      }
    },
    ViewColumn: { One: 1, Active: -1 },
    StatusBarAlignment: { Left: 1, Right: 2 },
    FileType: { File: 1, Directory: 2 },
    ExtensionMode: { Development: 1, Production: 2, Test: 3 },
  };
  const context = {
    subscriptions: [],
    extensionUri: fakeUri("/workspace/extension"),
    extensionMode: 1,
    extension: {
      packageJSON: {
        version: "1.2.3",
        contributes: {
          commands: [
            { command: "browsitory.open" },
            { command: "browsitory.shortcut.close-tab" },
            { command: "browsitory.shortcut.tab-by-number" },
          ],
        },
      },
    },
    globalState: { get: vi.fn(), update: vi.fn(async () => undefined) },
  } as unknown as ExtensionContext;

  return {
    child,
    spawn,
    postMessage,
    appendLine,
    showOutput,
    messageListeners,
    panelDisposeListeners,
    viewStateListeners,
    vscode,
    panel,
    existing,
    subfolders,
    files,
    watchers,
    statusBarItem,
    commands,
    hoverProviders,
    gitExtension,
    gitExports,
    uninstallGit: () => {
      gitInstalled = false;
    },
    setGitEnabled: (enabled: boolean) => {
      gitExports.enabled = enabled;
      for (const listener of [...enablementListeners]) listener(enabled);
    },
    changeSetting: (key: string, value: unknown) => {
      settings.set(key, value);
      for (const listener of [...configurationListeners]) listener({ affectsConfiguration: (section) => key.startsWith(section) });
    },
    runCommand: (name: string, ...args: unknown[]) => {
      const handler = commands.get(name);
      if (!handler) throw new Error(`${name} was not registered`);
      return handler(...args);
    },
    restorePanel: () => {
      if (!serializer) throw new Error("no serializer registered");
      return serializer.deserializeWebviewPanel(panel, undefined);
    },
    setPanelVisible: (visible: boolean) => {
      panel.visible = visible;
      for (const listener of [...viewStateListeners]) listener({ webviewPanel: panel });
    },
    context,
    provideContent: (uri: { path: string; query: string }) => {
      if (!contentProvider) throw new Error("content provider was not registered");
      return contentProvider.provideTextDocumentContent(uri);
    },
    /** Listens to the content provider's `onDidChange`, as VSCode does for open documents. */
    onContentChange: (listener: (uri: unknown) => void) => {
      if (!contentProvider?.onDidChange) throw new Error("the content provider has no onDidChange");
      return contentProvider.onDidChange(listener);
    },
    openPanel: () => {
      const open = commands.get("browsitory.open");
      if (!open) throw new Error("open command was not registered");
      return open();
    },
    dispatch: async (message: unknown) => {
      for (const listener of [...messageListeners]) listener(message);
      await Promise.resolve();
    },
    disposePanel: async () => {
      for (const listener of [...panelDisposeListeners]) listener();
      await Promise.resolve();
    },
  };
}

/** A `browsitory-file:` URI of `a.ts` in `/repo`, as VSCode hands it to the content provider. */
function fileVersion(version: Record<string, unknown>) {
  const query = Buffer.from(JSON.stringify({ repoPath: "/repo", path: "a.ts", version }), "utf8").toString("base64url");
  return { scheme: "browsitory-file", path: "/a.ts", query, fsPath: "/a.ts" };
}

describe("extension lifecycle", () => {
  let harness: ReturnType<typeof createHarness>;
  let activate: typeof import("./extension.js").activate;
  let deactivate: typeof import("./extension.js").deactivate;

  beforeEach(async () => {
    vi.resetModules();
    harness = createHarness();
    vi.doMock("node:child_process", () => ({ spawn: harness.spawn }));
    vi.doMock("vscode", () => harness.vscode);
    const extension = await import("./extension.js");
    activate = extension.activate;
    deactivate = extension.deactivate;
  });

  afterEach(async () => {
    await deactivate();
    vi.doUnmock("node:child_process");
    vi.doUnmock("vscode");
    vi.useRealTimers();
  });

  it("deactivate stops the sidecar, rejects pending work, and removes host listeners", async () => {
    vi.useFakeTimers();
    activate(harness.context);
    await harness.openPanel();
    await harness.dispatch({
      jsonrpc: "2.0", id: 91, method: "get_status", params: { repoPath: "/repo" },
    });

    await deactivate();

    expect(harness.child.stdin.end).toHaveBeenCalledOnce();
    expect(harness.child.kill).not.toHaveBeenCalled();
    harness.child.emit("exit", 0, null);
    expect(harness.child.kill).not.toHaveBeenCalled();
    expect(harness.postMessage.mock.calls.map(([message]) => message)).toEqual([
      {
        jsonrpc: "2.0",
        id: 91,
        error: { code: -32001, message: "Browsitory sidecar bridge disposed" },
      },
      {
        jsonrpc: "2.0",
        method: "transportStatus",
        params: { state: "failed", message: "Browsitory sidecar bridge disposed" },
      },
    ]);
    expect(harness.messageListeners.size).toBe(0);
    expect(harness.panelDisposeListeners.size).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("serves browsitory-file URIs through the open panel's sidecar", async () => {
    activate(harness.context);
    expect(harness.vscode.workspace.registerTextDocumentContentProvider).toHaveBeenCalledWith(
      "browsitory-file",
      expect.anything(),
    );
    const query = Buffer.from(
      JSON.stringify({ repoPath: "/repo", path: "a.ts", version: { kind: "Head" } }),
      "utf8",
    ).toString("base64url");

    await expect(harness.provideContent({ path: "/a.ts", query })).rejects.toThrow("Browsitory is not open.");

    await harness.openPanel();
    const content = harness.provideContent({ path: "/a.ts", query });
    await vi.waitFor(() => expect(harness.child.stdin.write).toHaveBeenCalledTimes(1));
    const request = JSON.parse(harness.child.stdin.write.mock.calls[0]?.[0] ?? "{}") as { id: number; method: string };
    expect(request.method).toBe("read_file_version");
    harness.child.stdout.emit(
      "data",
      Buffer.from(`${JSON.stringify({ jsonrpc: "2.0", id: request.id, result: { text: "hi" } })}\n`),
    );
    await expect(content).resolves.toBe("hi");
    await expect(harness.provideContent({ path: "/a.ts", query: "bogus" })).rejects.toThrow();
  });

  // #1491: the sidecar logs the release's version at start; its crate version isn't it.
  it("passes the extension's version to the sidecar", async () => {
    activate(harness.context);
    await harness.openPanel();
    await harness.dispatch({ jsonrpc: "2.0", id: 95, method: "get_status", params: { repoPath: "/repo" } });
    await vi.waitFor(() => expect(harness.spawn).toHaveBeenCalledOnce());
    const options = (harness.spawn.mock.calls[0] as unknown[])[2] as { env?: Record<string, string | undefined> };
    expect(options.env?.["BROWSITORY_VERSION"]).toBe("1.2.3");
    expect(options.env?.["PATH"]).toBe(process.env["PATH"]);
  });

  // #1491: Help → Show Browsitory output.
  it("shows the Browsitory output channel when the panel asks", async () => {
    activate(harness.context);
    await harness.openPanel();
    await harness.dispatch({ jsonrpc: "2.0", id: 96, method: "open_logs", params: {} });
    expect(harness.showOutput).toHaveBeenCalledOnce();
    expect(harness.postMessage).toHaveBeenCalledWith({ jsonrpc: "2.0", id: 96, result: null });
  });

  // #1132: VSCode keeps a virtual document until the provider says it changed.
  it("asks VSCode to read the open index, HEAD and conflict stage versions again when the repository changes", async () => {
    activate(harness.context);
    await harness.openPanel();
    const head = fileVersion({ kind: "Head" });
    const index = fileVersion({ kind: "Index" });
    const stage = fileVersion({ kind: "Stage", stage: 2 });
    const commit = fileVersion({ kind: "Commit", commitId: "abcdef1" });
    const firstParent = fileVersion({ kind: "FirstParent", commitId: "abcdef1" });
    const workTreeFile = { scheme: "file", path: "/repo/a.ts", query: "", fsPath: "/repo/a.ts" };
    harness.vscode.workspace.textDocuments = [head, index, stage, commit, firstParent, workTreeFile].map((uri) => ({ uri }));
    const changed: unknown[] = [];
    harness.onContentChange((uri) => changed.push(uri));
    await harness.dispatch({ jsonrpc: "2.0", id: 94, method: "get_status", params: { repoPath: "/repo" } });
    await vi.waitFor(() => expect(harness.spawn).toHaveBeenCalledOnce());
    const notify = (method: string, params: unknown) =>
      harness.child.stdout.emit("data", Buffer.from(`${JSON.stringify({ jsonrpc: "2.0", method, params })}\n`));

    notify("repoWatch", { repoPath: "/repo", kind: "Changed" });
    expect(changed).toEqual([head, index, stage]);

    // An operation of the app itself (stage, commit, undo), once the operation log is followed.
    changed.length = 0;
    notify("operationLog", { repo: "/repo", kind: "Finished" });
    expect(changed).toEqual([head, index, stage]);

    changed.length = 0;
    notify("repoWatch", { repoPath: "/repo", kind: "Stopped" });
    notify("transferProgress", { operation: "Fetch" });
    expect(changed).toEqual([]);
  });

  it("asks VSCode to read the open versions again when the diff tool opens", async () => {
    activate(harness.context);
    await harness.openPanel();
    const index = fileVersion({ kind: "Index" });
    harness.vscode.workspace.textDocuments = [{ uri: index }];
    const changed: unknown[] = [];
    harness.onContentChange((uri) => changed.push(uri));

    await harness.dispatch({
      jsonrpc: "2.0",
      id: 95,
      method: "open_diff_tool",
      params: { repoPath: "/repo", path: "a.ts", source: { kind: "Unstaged" } },
    });
    await vi.waitFor(() => expect(harness.child.stdin.write).toHaveBeenCalledTimes(1));
    const request = JSON.parse(harness.child.stdin.write.mock.calls[0]?.[0] ?? "{}") as { id: number; method: string };
    expect(request.method).toBe("repo_workdir");
    harness.child.stdout.emit("data", Buffer.from(`${JSON.stringify({ jsonrpc: "2.0", id: request.id, result: "/repo" })}\n`));

    await vi.waitFor(() =>
      expect(harness.vscode.commands.executeCommand).toHaveBeenCalledWith(
        "vscode.diff",
        expect.anything(),
        expect.anything(),
        expect.anything(),
      ),
    );
    expect(changed).toEqual([index]);
  });

  it("retains the webview context while the panel is hidden", async () => {
    activate(harness.context);
    await harness.openPanel();

    expect(harness.vscode.window.createWebviewPanel).toHaveBeenCalledWith(
      "browsitory",
      "Browsitory",
      -1,
      expect.objectContaining({
        enableScripts: true,
        retainContextWhenHidden: true,
      }),
    );
  });

  it("tells the webview when its panel is hidden or shown, and stops when the panel closes", async () => {
    activate(harness.context);
    await harness.openPanel();
    harness.postMessage.mockClear();

    harness.setPanelVisible(false);
    harness.setPanelVisible(true);

    expect(harness.postMessage.mock.calls.map(([message]) => message)).toEqual([
      { jsonrpc: "2.0", method: "panelVisibility", params: { visible: false } },
      { jsonrpc: "2.0", method: "panelVisibility", params: { visible: true } },
    ]);
    await harness.disposePanel();
    expect(harness.viewStateListeners.size).toBe(0);
  });

  it("delivers delayed sidecar replies through Webview.postMessage", async () => {
    activate(harness.context);
    await harness.openPanel();
    await harness.dispatch({
      jsonrpc: "2.0", id: 93, method: "get_status", params: { repoPath: "/repo" },
    });
    harness.postMessage.mockClear();

    const response = { jsonrpc: "2.0", id: 93, result: [] };
    harness.child.stdout.emit("data", Buffer.from(`${JSON.stringify(response)}\n`));

    await vi.waitFor(() => expect(harness.postMessage).toHaveBeenCalledWith(response));
  });

  it("closing the panel disposes the same bridge and message listener", async () => {
    activate(harness.context);
    await harness.openPanel();
    await harness.dispatch({
      jsonrpc: "2.0", id: 92, method: "list_recent_repos", params: {},
    });

    await harness.disposePanel();

    expect(harness.child.stdin.end).toHaveBeenCalledOnce();
    expect(harness.child.kill).not.toHaveBeenCalled();
    expect(harness.postMessage).toHaveBeenCalledWith({
      jsonrpc: "2.0",
      id: 92,
      error: { code: -32001, message: "Browsitory sidecar bridge disposed" },
    });
    expect(harness.messageListeners.size).toBe(0);
  });
});

describe("extension commands and integration points (#677, #678, #679)", () => {
  let harness: ReturnType<typeof createHarness>;
  let activate: typeof import("./extension.js").activate;
  let deactivate: typeof import("./extension.js").deactivate;

  beforeEach(async () => {
    vi.resetModules();
    harness = createHarness();
    vi.doMock("node:child_process", () => ({ spawn: harness.spawn }));
    vi.doMock("vscode", () => harness.vscode);
    const extension = await import("./extension.js");
    activate = extension.activate;
    deactivate = extension.deactivate;
  });

  afterEach(async () => {
    await deactivate();
    vi.doUnmock("node:child_process");
    vi.doUnmock("vscode");
  });

  const hostRequests = () =>
    harness.postMessage.mock.calls
      .map(([message]) => message as { method?: string; params?: unknown })
      .filter((message) => message.method === "hostRequest")
      .map((message) => message.params);

  it("opens the workspace folders' repositories once the webview listens", async () => {
    harness.vscode.workspace.workspaceFolders = [
      { uri: { scheme: "file", fsPath: "/work/app" } },
      { uri: { scheme: "file", fsPath: "/work/notes" } },
      { uri: { scheme: "file", fsPath: "/work/app/sub" } },
    ];
    harness.existing.add("/work/app/.git");
    activate(harness.context);

    await harness.openPanel();
    expect(hostRequests()).toEqual([]);
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });

    // /work/notes isn't a repository; /work/app/sub is inside /work/app.
    expect(hostRequests()).toEqual([{ kind: "openRepositories", paths: ["/work/app"] }]);
  });

  it("prefers the active editor's repository, and opens a folder passed by a menu", async () => {
    harness.existing.add("/work/lib/.git");
    harness.existing.add("/other/.git");
    harness.vscode.workspace.workspaceFolders = [{ uri: { scheme: "file", fsPath: "/other" } }];
    harness.vscode.window.activeTextEditor = {
      document: { uri: { scheme: "file", fsPath: "/work/lib/src/a.ts" } },
      selection: { start: { line: 0 }, end: { line: 0, character: 0 } },
    };
    activate(harness.context);
    await harness.openPanel();
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });
    await harness.runCommand("browsitory.openRepository", { scheme: "file", fsPath: "/other/docs" });
    // The Source Control title bar passes its provider.
    await harness.runCommand("browsitory.openRepository", { rootUri: { scheme: "file", fsPath: "/work/lib" } });

    expect(hostRequests()).toEqual([
      { kind: "openRepositories", paths: ["/work/lib"] },
      { kind: "openRepositories", paths: ["/other"] },
      { kind: "openRepositories", paths: ["/work/lib"] },
    ]);
    expect(harness.vscode.window.createWebviewPanel).toHaveBeenCalledOnce();
    expect(harness.panel.reveal).toHaveBeenCalledTimes(2);
    expect(harness.panel.iconPath?.fsPath).toBe("/workspace/extension/icon.png");
  });

  it("says so when a folder isn't in a repository", async () => {
    activate(harness.context);
    await harness.runCommand("browsitory.openRepository", { scheme: "file", fsPath: "/tmp/plain" });
    expect(harness.vscode.window.showInformationMessage).toHaveBeenCalledWith("plain isn't in a Git repository.");
  });

  it("shows a file's history and the selected lines' history", async () => {
    harness.existing.add("/work/lib/.git");
    harness.vscode.window.activeTextEditor = {
      document: { uri: { scheme: "file", fsPath: "/work/lib/src/a.ts" } },
      // Lines 3 to 5; the selection ends at the start of line 6.
      selection: { start: { line: 2 }, end: { line: 5, character: 0 } },
    };
    activate(harness.context);
    await harness.runCommand("browsitory.showFileHistory", { scheme: "file", fsPath: "/work/lib/README.md" });
    await harness.runCommand("browsitory.showLineHistory", { scheme: "file", fsPath: "/work/lib/src/a.ts" });
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });

    expect(hostRequests()).toEqual([
      { kind: "showHistory", repoPath: "/work/lib", path: "README.md" },
      { kind: "showHistory", repoPath: "/work/lib", path: "src/a.ts", lines: { startLine: 3, endLine: 5 } },
    ]);
  });

  it("shows a file's blame, at the cursor's line when the file is in the editor (#1322)", async () => {
    harness.existing.add("/work/lib/.git");
    harness.vscode.window.activeTextEditor = {
      document: { uri: { scheme: "file", fsPath: "/work/lib/src/a.ts" } },
      // The cursor on line 7, the selection anchored above it.
      selection: { start: { line: 2 }, end: { line: 6, character: 4 }, active: { line: 6 } },
    };
    activate(harness.context);
    await harness.runCommand("browsitory.showBlame", { scheme: "file", fsPath: "/work/lib/src/a.ts" });
    // From the Explorer, on a file other than the editor's.
    await harness.runCommand("browsitory.showBlame", { scheme: "file", fsPath: "/work/lib/README.md" });
    // From the Command Palette: the editor's file.
    await harness.runCommand("browsitory.showBlame");
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });

    expect(hostRequests()).toEqual([
      { kind: "showBlame", repoPath: "/work/lib", path: "src/a.ts", line: 7 },
      { kind: "showBlame", repoPath: "/work/lib", path: "README.md" },
      { kind: "showBlame", repoPath: "/work/lib", path: "src/a.ts", line: 7 },
    ]);
  });

  it("says so when there is no file to blame or it isn't in a repository (#1322)", async () => {
    activate(harness.context);
    await harness.runCommand("browsitory.showBlame");
    expect(harness.vscode.window.showInformationMessage).toHaveBeenLastCalledWith("Open a file to see its blame in Browsitory.");
    await harness.runCommand("browsitory.showBlame", { scheme: "file", fsPath: "/tmp/plain/notes.txt" });
    expect(harness.vscode.window.showInformationMessage).toHaveBeenLastCalledWith("notes.txt isn't in a Git repository.");
    expect(harness.vscode.window.createWebviewPanel).not.toHaveBeenCalled();
  });

  it("shows a folder's history from the Explorer, and opens the repository for its root folder (#1353)", async () => {
    harness.existing.add("/work/lib/.git");
    activate(harness.context);
    await harness.runCommand("browsitory.showFolderHistory", { scheme: "file", fsPath: "/work/lib/src/parser" });
    await harness.runCommand("browsitory.showFolderHistory", { scheme: "file", fsPath: "/work/lib" });
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });

    expect(hostRequests()).toEqual([
      { kind: "showFolderHistory", repoPath: "/work/lib", path: "src/parser" },
      { kind: "openRepositories", paths: ["/work/lib"] },
    ]);
  });

  it("says so when a folder for its history isn't in a repository (#1353)", async () => {
    activate(harness.context);
    await harness.runCommand("browsitory.showFolderHistory", { scheme: "file", fsPath: "/tmp/plain/docs" });
    expect(harness.vscode.window.showInformationMessage).toHaveBeenLastCalledWith("docs isn't in a Git repository.");
    expect(harness.vscode.window.createWebviewPanel).not.toHaveBeenCalled();
  });

  // The Git extension's changes are `SourceControlResourceState`s with their group: 0 merge,
  // 1 index (staged), 2 working tree, 3 untracked.
  it("shows a Source Control change's history, blame and changes, for the first of several (#1353)", async () => {
    harness.existing.add("/work/lib/.git");
    const change = (fsPath: string, resourceGroupType: number) => ({ resourceUri: { scheme: "file", fsPath }, resourceGroupType });
    activate(harness.context);
    await harness.runCommand("browsitory.showFileHistory", change("/work/lib/src/a.ts", 2));
    await harness.runCommand("browsitory.showBlame", change("/work/lib/src/a.ts", 1));
    await harness.runCommand("browsitory.showChanges", change("/work/lib/src/a.ts", 1), change("/work/lib/b.txt", 2));
    await harness.runCommand("browsitory.showChanges", change("/work/lib/b.txt", 2));
    await harness.runCommand("browsitory.showChanges", change("/work/lib/new.txt", 3));
    await harness.runCommand("browsitory.showChanges", change("/work/lib/c.txt", 0));
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });

    expect(hostRequests()).toEqual([
      { kind: "showHistory", repoPath: "/work/lib", path: "src/a.ts" },
      { kind: "showBlame", repoPath: "/work/lib", path: "src/a.ts" },
      { kind: "showChanges", repoPath: "/work/lib", path: "src/a.ts", staged: true },
      { kind: "showChanges", repoPath: "/work/lib", path: "b.txt", staged: false },
      { kind: "showChanges", repoPath: "/work/lib", path: "new.txt", staged: false },
      { kind: "showChanges", repoPath: "/work/lib", path: "c.txt", staged: false },
    ]);
  });

  it("says so when a change isn't in a repository, and ignores a call without one (#1353)", async () => {
    activate(harness.context);
    await harness.runCommand("browsitory.showChanges");
    expect(harness.vscode.window.showInformationMessage).not.toHaveBeenCalled();
    await harness.runCommand("browsitory.showChanges", { resourceUri: { scheme: "file", fsPath: "/tmp/plain/notes.txt" }, resourceGroupType: 2 });
    expect(harness.vscode.window.showInformationMessage).toHaveBeenLastCalledWith("notes.txt isn't in a Git repository.");
    expect(harness.vscode.window.createWebviewPanel).not.toHaveBeenCalled();
  });

  it("hands contributed shortcut keys to the webview and tracks its focus for their when clause", async () => {
    activate(harness.context);
    expect([...harness.commands.keys()].filter((name) => name.startsWith("browsitory.shortcut."))).toEqual([
      "browsitory.shortcut.close-tab",
      "browsitory.shortcut.tab-by-number",
    ]);
    await harness.openPanel();
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });
    await harness.dispatch({ jsonrpc: "2.0", method: "webviewFocus", params: { focused: true } });
    await harness.runCommand("browsitory.shortcut.close-tab");
    await harness.runCommand("browsitory.shortcut.tab-by-number", { index: 3 });

    expect(hostRequests()).toEqual([
      { kind: "shortcut", id: "close-tab" },
      { kind: "shortcut", id: "tab-by-number", index: 3 },
    ]);
    expect(harness.vscode.commands.executeCommand).toHaveBeenCalledWith("setContext", "browsitory.webviewFocused", true);
    await harness.disposePanel();
    expect(harness.vscode.commands.executeCommand).toHaveBeenLastCalledWith("setContext", "browsitory.webviewFocused", false);
    // Host notifications never reach the sidecar.
    expect(harness.spawn).not.toHaveBeenCalled();
  });

  it("tells the webview the keys VSCode runs the shortcuts with, again when keybindings.json changes (#900)", async () => {
    const user = "/home/u/.config/Code/User";
    const file = `${user}/keybindings.json`;
    Object.assign(harness.context, { globalStorageUri: fakeUri(`${user}/globalStorage/rene-langer.browsitory`) });
    Object.assign(harness.context.extension.packageJSON.contributes, {
      keybindings: [
        { command: "browsitory.shortcut.close-tab", key: "ctrl+w", mac: "cmd+w", when: "x" },
        { command: "browsitory.shortcut.refresh", key: "f5", when: "x" },
      ],
    });
    harness.files.set(file, '// mine\n[{ "key": "ctrl+shift+w", "command": "browsitory.shortcut.close-tab" },]');
    activate(harness.context);
    await harness.openPanel();
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });
    await vi.waitFor(() =>
      expect(hostRequests()).toEqual([{ kind: "keybindings", keys: { "close-tab": ["ctrl+w", "ctrl+shift+w"], refresh: ["f5"] } }]),
    );

    harness.files.set(file, '[{ "key": "f5", "command": "-browsitory.shortcut.refresh" }]');
    const watcher = harness.watchers.find((candidate) => candidate.pattern === "keybindings.json" && candidate.base === user);
    expect(watcher).toBeDefined();
    for (const listener of watcher!.listeners) listener();
    await vi.waitFor(() =>
      expect(hostRequests().at(-1)).toEqual({ kind: "keybindings", keys: { "close-tab": ["ctrl+w"], refresh: [] } }),
    );
  });

  it("opens a commit picked in the Timeline view in the graph (#759)", async () => {
    harness.existing.add("/work/lib/.git");
    activate(harness.context);
    // What the Git timeline passes: its item (with the commit as `ref` and `id`), the file's Uri
    // and the source.
    const commitId = "0123456789abcdef0123456789abcdef01234567";
    await harness.runCommand(
      "browsitory.showCommit",
      { id: commitId, ref: commitId, label: "Fix", contextValue: "git:file:commit" },
      { scheme: "file", fsPath: "/work/lib/src/a.ts" },
      "git-history",
    );
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });

    expect(hostRequests()).toEqual([{ kind: "showCommit", repoPath: "/work/lib", commitId }]);
  });

  it("ignores a Timeline item that isn't a commit", async () => {
    harness.existing.add("/work/lib/.git");
    activate(harness.context);
    await harness.runCommand("browsitory.showCommit", { id: "~", label: "Uncommitted Changes" }, { scheme: "file", fsPath: "/work/lib/a.ts" });
    await harness.runCommand("browsitory.showCommit", undefined, undefined);

    expect(harness.vscode.window.createWebviewPanel).not.toHaveBeenCalled();
    expect(hostRequests()).toEqual([]);
  });

  it("asks which repositories to open when the workspace holds several, all ticked (#759)", async () => {
    harness.vscode.workspace.workspaceFolders = [
      { uri: { scheme: "file", fsPath: "/work/app" } },
      { uri: { scheme: "file", fsPath: "/work/mono" } },
    ];
    harness.existing.add("/work/app/.git");
    // /work/mono isn't a repository; two of its folders are, one level down.
    harness.subfolders.set("/work/mono", ["api", "docs", "web"]);
    harness.existing.add("/work/mono/api/.git");
    harness.existing.add("/work/mono/web/.git");
    // A repository nested in a repository is offered too.
    harness.subfolders.set("/work/app", ["vendor"]);
    harness.existing.add("/work/app/vendor/.git");
    harness.vscode.window.showQuickPick.mockImplementation(async (items: unknown) =>
      (items as Array<{ description: string }>).filter((item) => item.description !== "/work/mono/api"),
    );
    activate(harness.context);

    await harness.openPanel();
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });

    const [items, options] = harness.vscode.window.showQuickPick.mock.calls[0] as [
      Array<{ label: string; description: string; picked: boolean }>,
      { canPickMany: boolean },
    ];
    expect(items).toEqual([
      { label: "app", description: "/work/app", picked: true },
      { label: "vendor", description: "/work/app/vendor", picked: true },
      { label: "api", description: "/work/mono/api", picked: true },
      { label: "web", description: "/work/mono/web", picked: true },
    ]);
    expect(options.canPickMany).toBe(true);
    expect(hostRequests()).toEqual([{ kind: "openRepositories", paths: ["/work/app", "/work/app/vendor", "/work/mono/web"] }]);
  });

  it("opens nothing when the repository picker is cancelled", async () => {
    harness.vscode.workspace.workspaceFolders = [
      { uri: { scheme: "file", fsPath: "/work/app" } },
      { uri: { scheme: "file", fsPath: "/work/lib" } },
    ];
    harness.existing.add("/work/app/.git");
    harness.existing.add("/work/lib/.git");
    activate(harness.context);

    await harness.openPanel();

    expect(harness.vscode.window.showQuickPick).toHaveBeenCalledOnce();
    expect(harness.vscode.window.createWebviewPanel).not.toHaveBeenCalled();
  });

  it("doesn't ask when the active editor's file is in a repository", async () => {
    harness.vscode.workspace.workspaceFolders = [
      { uri: { scheme: "file", fsPath: "/work/app" } },
      { uri: { scheme: "file", fsPath: "/work/lib" } },
    ];
    harness.existing.add("/work/app/.git");
    harness.existing.add("/work/lib/.git");
    harness.vscode.window.activeTextEditor = {
      document: { uri: { scheme: "file", fsPath: "/work/lib/a.ts" } },
      selection: { start: { line: 0 }, end: { line: 0, character: 0 } },
    };
    activate(harness.context);

    await harness.openPanel();
    await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });

    expect(harness.vscode.window.showQuickPick).not.toHaveBeenCalled();
    expect(hostRequests()).toEqual([{ kind: "openRepositories", paths: ["/work/lib"] }]);
  });

  it("shows a Browsitory button in the status bar that runs Open, unless the setting hides it (#759)", async () => {
    activate(harness.context);
    const item = harness.statusBarItem;
    expect(item.text).toBe("$(git-branch) Browsitory");
    expect(item.command).toBe("browsitory.open");
    expect(item.tooltip).toBe("Open the active editor's repository in Browsitory");
    expect(item.visible).toBe(true);

    harness.changeSetting("browsitory.statusBar.enabled", false);
    expect(item.visible).toBe(false);
    harness.changeSetting("browsitory.statusBar.enabled", true);
    expect(item.visible).toBe(true);
  });

  it("leaves the status bar button out when the setting is off at startup", async () => {
    harness.changeSetting("browsitory.statusBar.enabled", false);
    activate(harness.context);
    expect(harness.statusBarItem.show).not.toHaveBeenCalled();
  });

  it("restores the panel after a reload, once", async () => {
    activate(harness.context);
    await harness.restorePanel();
    expect(harness.panel.webview.html).toContain("vscode-main.js");
    await harness.restorePanel();
    expect(harness.panel.dispose).toHaveBeenCalledOnce();
  });

  describe("the Git extension's commit hovers (#781)", () => {
    const commitId = "0123456789abcdef0123456789abcdef01234567";
    /** What the Git extension passes a provider: its API `Repository`, with the work tree root. */
    const repository = { rootUri: { scheme: "file", fsPath: "/work/lib" } };
    const onlyProvider = () => {
      expect(harness.hoverProviders.size).toBe(1);
      return [...harness.hoverProviders][0]!;
    };

    it("adds Show in Browsitory to the hovers, which selects the commit in the graph", async () => {
      activate(harness.context);
      await vi.waitFor(() => expect(harness.hoverProviders.size).toBe(1));
      const provider = onlyProvider();

      // The Git extension appends the commit's hash to the arguments.
      expect(await provider.provideHoverCommands(repository)).toEqual([
        {
          command: "browsitory.showHoverCommit",
          title: "Show in Browsitory",
          tooltip: "Show Commit in Browsitory",
          arguments: ["/work/lib"],
        },
      ]);
      // The other provider methods leave avatars and message links to other providers.
      expect(await provider.provideAvatar(repository, { commits: [], size: 16 })).toBeUndefined();
      expect(await provider.provideMessageLinks(repository, "Fix #1")).toBeUndefined();

      await harness.runCommand("browsitory.showHoverCommit", "/work/lib", commitId);
      await harness.dispatch({ jsonrpc: "2.0", method: "hostReady" });
      expect(hostRequests()).toEqual([{ kind: "showCommit", repoPath: "/work/lib", commitId }]);
    });

    it("ignores a hover command without a repository and a commit", async () => {
      activate(harness.context);
      await harness.runCommand("browsitory.showHoverCommit", "/work/lib", "not a commit");
      await harness.runCommand("browsitory.showHoverCommit", undefined, commitId);
      await harness.runCommand("browsitory.showHoverCommit");

      expect(harness.vscode.window.createWebviewPanel).not.toHaveBeenCalled();
    });

    it("offers nothing for a repository that isn't on disk, so other extensions' links show", async () => {
      activate(harness.context);
      await vi.waitFor(() => expect(harness.hoverProviders.size).toBe(1));
      expect(await onlyProvider().provideHoverCommands({ rootUri: { scheme: "vscode-vfs", fsPath: "/x" } })).toBeUndefined();
    });

    it("activates the Git extension when it isn't active yet", async () => {
      harness.gitExtension.isActive = false;
      activate(harness.context);
      await vi.waitFor(() => expect(harness.hoverProviders.size).toBe(1));
      expect(harness.gitExtension.activate).toHaveBeenCalledOnce();
      expect(harness.gitExports.getAPI).toHaveBeenCalledWith(1);
    });

    it("adds nothing without the Git extension", async () => {
      harness.uninstallGit();
      activate(harness.context);
      await Promise.resolve();
      expect(harness.hoverProviders.size).toBe(0);
      expect(harness.commands.has("browsitory.showHoverCommit")).toBe(true);
    });

    it("waits until Git is enabled", async () => {
      harness.gitExports.enabled = false;
      activate(harness.context);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(harness.hoverProviders.size).toBe(0);

      harness.setGitEnabled(true);
      await vi.waitFor(() => expect(harness.hoverProviders.size).toBe(1));
    });

    // VSCode shows only the first provider's links that returns any: the setting gives another
    // extension's links back.
    it("leaves the hovers alone while its setting is off", async () => {
      harness.changeSetting("browsitory.gitHover.enabled", false);
      activate(harness.context);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(harness.hoverProviders.size).toBe(0);

      harness.changeSetting("browsitory.gitHover.enabled", true);
      await vi.waitFor(() => expect(harness.hoverProviders.size).toBe(1));
      harness.changeSetting("browsitory.gitHover.enabled", false);
      await vi.waitFor(() => expect(harness.hoverProviders.size).toBe(0));
    });

    it("removes its provider when the extension stops", async () => {
      activate(harness.context);
      await vi.waitFor(() => expect(harness.hoverProviders.size).toBe(1));
      for (const subscription of harness.context.subscriptions as Array<{ dispose: () => void }>) subscription.dispose();
      expect(harness.hoverProviders.size).toBe(0);
    });
  });
});

// #818: the webview hands over the URIs dropped from VSCode's Explorer as the window wrote them;
// a remote window's files are `vscode-remote:` there, while the extension host runs beside them.
describe("droppedPath", () => {
  it("takes a local window's files and a remote window's remote files, nothing else", async () => {
    const { droppedPath } = await import("./hostRequests.js");
    expect(droppedPath({ scheme: "file", fsPath: "/repos/app" }, false)).toBe("/repos/app");
    expect(droppedPath({ scheme: "vscode-remote", fsPath: "/home/me/app" }, true)).toBe("/home/me/app");
    // A remote window's `file:` URI is a file of the machine VSCode runs on, not of the host's.
    expect(droppedPath({ scheme: "file", fsPath: "/repos/app" }, true)).toBeUndefined();
    expect(droppedPath({ scheme: "vscode-remote", fsPath: "/home/me/app" }, false)).toBeUndefined();
    for (const scheme of ["untitled", "https", "browsitory-file", "git"]) {
      expect(droppedPath({ scheme, fsPath: "/x" }, false)).toBeUndefined();
      expect(droppedPath({ scheme, fsPath: "/x" }, true)).toBeUndefined();
    }
  });
});

describe("selectedLines", () => {
  it("counts from 1 and leaves out a last line the selection only touches", async () => {
    const { selectedLines } = await import("./hostRequests.js");
    expect(selectedLines({ start: { line: 4 }, end: { line: 4, character: 7 } })).toEqual({ startLine: 5, endLine: 5 });
    expect(selectedLines({ start: { line: 0 }, end: { line: 2, character: 0 } })).toEqual({ startLine: 1, endLine: 2 });
  });
});
