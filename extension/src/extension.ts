import { spawn } from "node:child_process";
import * as os from "node:os";
import * as path from "node:path";
import * as vscode from "vscode";
import {
  resolveDevelopmentSidecarPath,
  resolvePackagedSidecarPath,
  SidecarBridge,
} from "./sidecarBridge";
import {
  commandTargetPath,
  contributedShortcutIds,
  droppedPath,
  findRepositoryRoot,
  type HostRequest,
  isStagedChange,
  repoRelativePath,
  repositoryCandidates,
  repositoryRoots,
  selectedLines,
  SHORTCUT_COMMAND_PREFIX,
  shortcutRequest,
  timelineCommitId,
} from "./hostRequests";
import { GIT_EXTENSION_ID, type GitExtensionExports, HOVER_COMMIT_COMMAND, hoverCommitTarget, registerHoverCommits } from "./gitHover";
import { effectiveShortcutKeys, keybindingsFileCandidates, parseKeybindingsJson } from "./keybindingsFile";
import { FILE_VERSION_SCHEME, isChangingVersion, parseFileVersionUri } from "./toolUris";
import { renderWebviewHtml } from "./webviewHtml";

let currentPanel: vscode.WebviewPanel | undefined;
let currentBridge: SidecarBridge | undefined;
let currentMessageSubscription: vscode.Disposable | undefined;
let currentPanelSubscription: vscode.Disposable | undefined;

export function resolveWebviewAssetRoot(
  extensionUri: vscode.Uri,
  mode: vscode.ExtensionMode,
): vscode.Uri {
  return mode !== vscode.ExtensionMode.Production
    ? vscode.Uri.joinPath(extensionUri, "..", "frontend", "dist-vscode")
    : vscode.Uri.joinPath(extensionUri, "webview");
}

/** The open panel, its sidecar and what the host still has to tell its webview. */
interface PanelSession {
  readonly panel: vscode.WebviewPanel;
  readonly bridge: SidecarBridge;
  /** Set once the webview listens for host requests (`hostReady`); until then they wait. */
  ready: boolean;
  readonly queued: HostRequest[];
}

let session: PanelSession | undefined;

/** The context key the shortcut keybindings need (#679): the Browsitory webview has the focus. */
const FOCUS_CONTEXT_KEY = "browsitory.webviewFocused";

function setWebviewFocused(focused: boolean): void {
  void vscode.commands.executeCommand("setContext", FOCUS_CONTEXT_KEY, focused);
}

/** Sends `request` to the webview now, or once it listens. */
function sendHostRequest(target: PanelSession, request: HostRequest): void {
  if (!target.ready) {
    target.queued.push(request);
    return;
  }
  void target.panel.webview.postMessage({ jsonrpc: "2.0", method: "hostRequest", params: request });
}

/** A notification from the webview to the host itself (no `id`), handled here; else `false`. */
function handleHostNotification(target: PanelSession, message: unknown): boolean {
  if (typeof message !== "object" || message === null || "id" in message || !("method" in message)) return false;
  const { method, params } = message as { method: unknown; params?: unknown };
  if (method === "hostReady") {
    target.ready = true;
    for (const request of target.queued.splice(0)) sendHostRequest(target, request);
    return true;
  }
  if (method === "webviewFocus") {
    const focused = (params as { focused?: unknown } | undefined)?.focused;
    if (typeof focused === "boolean") setWebviewFocused(focused);
    return true;
  }
  return false;
}

async function pathExists(target: string): Promise<boolean> {
  try {
    await vscode.workspace.fs.stat(vscode.Uri.file(target));
    return true;
  } catch {
    return false;
  }
}

/** The active text editor's file, when it is one on disk. */
function activeEditorFile(): string | undefined {
  const uri = vscode.window.activeTextEditor?.document.uri;
  return uri?.scheme === "file" ? uri.fsPath : undefined;
}

/** The folders directly in `folder`; none when it can't be read. */
async function listSubfolders(folder: string): Promise<string[]> {
  try {
    const entries = await vscode.workspace.fs.readDirectory(vscode.Uri.file(folder));
    return entries.filter(([, type]) => (type & vscode.FileType.Directory) !== 0).map(([name]) => name);
  } catch {
    return [];
  }
}

/** The setting that hides the status bar button (#759). */
const STATUS_BAR_SETTING = "browsitory.statusBar.enabled";
/** The setting that leaves the Git extension's commit hovers alone (#781). */
const GIT_HOVER_SETTING = "browsitory.gitHover.enabled";

function workspaceFolderPaths(): string[] {
  return (vscode.workspace.workspaceFolders ?? [])
    .filter((folder) => folder.uri.scheme === "file")
    .map((folder) => folder.uri.fsPath);
}

export function activate(context: vscode.ExtensionContext): void {
  const output = vscode.window.createOutputChannel("Browsitory");
  context.subscriptions.push(output);

  // Repository file versions for the diff and merge editors (`toolUris.ts`). Read through the
  // open panel's sidecar; without a panel there is no repository to read from.
  const fileVersionChanges = new vscode.EventEmitter<vscode.Uri>();
  context.subscriptions.push(
    fileVersionChanges,
    vscode.workspace.registerTextDocumentContentProvider(FILE_VERSION_SCHEME, {
      onDidChange: fileVersionChanges.event,
      provideTextDocumentContent: async (uri) => {
        if (!currentBridge) throw new Error("Browsitory is not open.");
        return currentBridge.readFileVersion(parseFileVersionUri(uri));
      },
    }),
  );

  /**
   * VSCode keeps a virtual document while it is open and reads it again only when the provider
   * names it (#1132): the open index, HEAD and conflict stage versions, whose URIs stay the same
   * when the repository changes.
   */
  function refreshFileVersions(): void {
    for (const { uri } of vscode.workspace.textDocuments) {
      if (uri.scheme !== FILE_VERSION_SCHEME) continue;
      let ref;
      try {
        ref = parseFileVersionUri(uri);
      } catch {
        continue;
      }
      if (isChangingVersion(ref.version)) fileVersionChanges.fire(uri);
    }
  }

  /**
   * A watcher's report, or an operation of the app itself, may have changed the repository. The
   * sidecar sends `operationLog` once the webview showed the operation log; without either, the
   * versions are read again when the diff or merge tool opens.
   */
  function onSidecarNotification(method: string, params: unknown): void {
    const changed =
      method === "operationLog" ||
      (method === "repoWatch" && (params as { kind?: unknown } | undefined)?.kind === "Changed");
    if (changed) refreshFileVersions();
  }

  const assetRoot = resolveWebviewAssetRoot(context.extensionUri, context.extensionMode);
  const webviewOptions: vscode.WebviewPanelOptions & vscode.WebviewOptions = {
    enableScripts: true,
    retainContextWhenHidden: true,
    localResourceRoots: [assetRoot],
  };

  /** Connects a new or restored panel to a sidecar and loads the app into it. */
  function startSession(panel: vscode.WebviewPanel): PanelSession {
    currentPanel = panel;
    panel.iconPath = vscode.Uri.joinPath(context.extensionUri, "icon.png");

    const executablePath =
      context.extensionMode !== vscode.ExtensionMode.Production
        ? resolveDevelopmentSidecarPath(context.extensionUri.fsPath)
        : resolvePackagedSidecarPath(context.extensionUri.fsPath);

    const bridge = new SidecarBridge({
      spawn: (sidecarPath) =>
        spawn(sidecarPath, [], {
          stdio: ["pipe", "pipe", "pipe"],
          windowsHide: true,
          // The sidecar names the release in its first line (#1491); its crate's version isn't it.
          env: { ...process.env, BROWSITORY_VERSION: String(context.extension.packageJSON.version) },
        }),
      executablePath,
      context,
      postToWebview: (message) => panel.webview.postMessage(message),
      showOpenDialog: (options) => vscode.window.showOpenDialog(options),
      showSaveDialog: async (fileName) => {
        const folder = vscode.workspace.workspaceFolders?.[0]?.uri ?? vscode.Uri.file(os.homedir());
        const picked = await vscode.window.showSaveDialog({
          defaultUri: vscode.Uri.joinPath(folder, fileName),
          saveLabel: "Save",
        });
        return picked?.fsPath;
      },
      writeFile: (file, content) => vscode.workspace.fs.writeFile(vscode.Uri.file(file), content),
      readFile: (uri) => vscode.workspace.fs.readFile(uri),
      readFilePath: (file) => vscode.workspace.fs.readFile(vscode.Uri.file(file)),
      droppedUriPath: (uri) => {
        let parsed: vscode.Uri;
        try {
          parsed = vscode.Uri.parse(uri, true);
        } catch {
          return undefined;
        }
        return droppedPath(parsed, vscode.env.remoteName !== undefined);
      },
      openExternal: (url) => vscode.env.openExternal(vscode.Uri.parse(url, true)),
      appendLine: (message) => output.appendLine(message),
      showOutput: () => output.show(),
      openFile: (file, line) =>
        vscode.commands.executeCommand("vscode.open", vscode.Uri.file(file), {
          preview: false,
          selection: line === null ? undefined : new vscode.Range(line - 1, 0, line - 1, 0),
        }),
      revealInOS: (target) => vscode.commands.executeCommand("revealFileInOS", vscode.Uri.file(target)),
      createTerminal: (cwd, name) => vscode.window.createTerminal({ cwd, name }).show(),
      executeCommand: (command, ...args) => vscode.commands.executeCommand(command, ...args),
      isWorkspaceTrusted: () => vscode.workspace.isTrusted,
      onSidecarNotification,
      // A diff or merge editor opened again shows the same URIs: read them afresh.
      openDiff: (left, right, title) => {
        refreshFileVersions();
        return vscode.commands.executeCommand(
          "vscode.diff",
          vscode.Uri.parse(left, true),
          vscode.Uri.parse(right, true),
          title,
        );
      },
      openMergeEditor: async (sides) => {
        refreshFileVersions();
        const output = vscode.Uri.parse(sides.output, true);
        try {
          // Internal command (the one VSCode's own Git extension uses); a plain open with
          // VSCode's conflict decorations is the fallback.
          await vscode.commands.executeCommand("_open.mergeEditor", {
            base: vscode.Uri.parse(sides.base, true),
            input1: { uri: vscode.Uri.parse(sides.ours, true), title: "Ours" },
            input2: { uri: vscode.Uri.parse(sides.theirs, true), title: "Theirs" },
            output,
          });
          return true;
        } catch {
          await vscode.commands.executeCommand("vscode.open", output);
          return false;
        }
      },
    });
    currentBridge = bridge;
    context.subscriptions.push(bridge);
    const started: PanelSession = { panel, bridge, ready: false, queued: [] };
    session = started;
    void sendKeybindings(started);

    const script = vscode.Uri.joinPath(assetRoot, "assets", "vscode-main.js");
    const style = vscode.Uri.joinPath(assetRoot, "assets", "vscode-main.css");
    panel.webview.html = renderWebviewHtml(panel.webview, { script, style });

    const messageSubscription = panel.webview.onDidReceiveMessage((message: unknown) => {
      if (handleHostNotification(started, message)) return;
      void bridge.handleWebviewMessage(message).catch((error: unknown) => {
        output.appendLine(
          "Browsitory: failed to handle webview request: " +
            (error instanceof Error ? error.message : String(error)),
        );
      });
    });
    currentMessageSubscription = messageSubscription;
    context.subscriptions.push(messageSubscription);

    // A panel behind another editor tab keeps its page "visible"; tell the webview, which
    // pauses background work (Fetch automatically) while hidden.
    const viewStateSubscription = panel.onDidChangeViewState((event) => {
      if (!event.webviewPanel.active) setWebviewFocused(false);
      void panel.webview.postMessage({
        jsonrpc: "2.0",
        method: "panelVisibility",
        params: { visible: event.webviewPanel.visible },
      });
    });
    context.subscriptions.push(viewStateSubscription);

    const panelSubscription = panel.onDidDispose(() => {
      messageSubscription.dispose();
      viewStateSubscription.dispose();
      void bridge.dispose();
      setWebviewFocused(false);
      if (currentMessageSubscription === messageSubscription) {
        currentMessageSubscription = undefined;
      }
      if (currentPanelSubscription === panelSubscription) {
        currentPanelSubscription = undefined;
      }
      if (currentBridge === bridge) currentBridge = undefined;
      if (currentPanel === panel) currentPanel = undefined;
      if (session === started) session = undefined;
    });
    currentPanelSubscription = panelSubscription;
    context.subscriptions.push(panelSubscription);
    return started;
  }

  // The user's keybindings.json (#900): read for each panel and whenever it changes, so the
  // webview shows and matches the keys VSCode runs the shortcuts with. Without the global
  // storage folder (or the file) the webview keeps the built-in keys, which are the contributed ones.
  const keybindingsFiles = context.globalStorageUri === undefined ? [] : keybindingsFileCandidates(context.globalStorageUri.fsPath);

  /** The first readable keybindings.json's entries; `undefined` when none can be read. */
  async function readUserKeybindings(): Promise<unknown[] | undefined> {
    for (const file of keybindingsFiles) {
      try {
        const bytes = await vscode.workspace.fs.readFile(vscode.Uri.file(file));
        return parseKeybindingsJson(new TextDecoder().decode(bytes));
      } catch {
        // Not there: the next candidate.
      }
    }
    return undefined;
  }

  async function sendKeybindings(target: PanelSession): Promise<void> {
    const user = await readUserKeybindings();
    if (user === undefined || session !== target) return;
    const contributed = (context.extension.packageJSON as { contributes?: { keybindings?: unknown[] } }).contributes?.keybindings ?? [];
    sendHostRequest(target, {
      kind: "keybindings",
      keys: effectiveShortcutKeys(contributed, user, process.platform === "darwin"),
    });
  }

  for (const file of keybindingsFiles) {
    const watcher = vscode.workspace.createFileSystemWatcher(
      new vscode.RelativePattern(vscode.Uri.file(path.dirname(file)), path.basename(file)),
    );
    const resend = () => {
      if (session) void sendKeybindings(session);
    };
    context.subscriptions.push(watcher, watcher.onDidChange(resend), watcher.onDidCreate(resend), watcher.onDidDelete(resend));
  }

  /** The open panel, shown; else a new one in the active editor group (#678). */
  function showPanel(): PanelSession {
    if (session) {
      session.panel.reveal();
      return session;
    }
    const panel = vscode.window.createWebviewPanel("browsitory", "Browsitory", vscode.ViewColumn.Active, webviewOptions);
    return startSession(panel);
  }

  /**
   * "Browsitory: Open" (#677): with a resource (Explorer, Source Control), opens its repository;
   * else the active editor's file's repository; else, when the panel opens, the workspace's
   * repositories, asking which when there are several (#759). Without any, the panel restores
   * its tabs or shows the picker.
   */
  async function open(argument?: unknown): Promise<void> {
    const explicit = commandTargetPath(argument);
    const opening = session === undefined;
    const editorFile = explicit === undefined ? activeEditorFile() : undefined;
    let roots: string[];
    if (explicit !== undefined) roots = await repositoryRoots([explicit], pathExists);
    else if (editorFile !== undefined) roots = await repositoryRoots([editorFile], pathExists);
    else roots = [];
    if (roots.length === 0 && explicit === undefined && opening) {
      roots = await repositoryCandidates(workspaceFolderPaths(), listSubfolders, pathExists);
      if (roots.length > 1) {
        const picked = await vscode.window.showQuickPick(
          roots.map((root) => ({ label: path.basename(root), description: root, picked: true })),
          { canPickMany: true, title: "Open in Browsitory", placeHolder: "The repositories to open as tabs" },
        );
        if (picked === undefined) return;
        roots = picked.map((item) => item.description);
      }
    }
    const target = showPanel();
    if (roots.length > 0) sendHostRequest(target, { kind: "openRepositories", paths: roots });
    else if (explicit !== undefined) void vscode.window.showInformationMessage(`${path.basename(explicit)} isn't in a Git repository.`);
  }

  /** "Show File History" and "Show Line History" in Browsitory (#678). */
  async function showHistory(argument: unknown, lines: boolean): Promise<void> {
    const editor = vscode.window.activeTextEditor;
    const file = commandTargetPath(argument) ?? activeEditorFile();
    if (file === undefined) {
      void vscode.window.showInformationMessage("Open a file to see its history in Browsitory.");
      return;
    }
    const root = await findRepositoryRoot(file, pathExists);
    if (root === undefined) {
      void vscode.window.showInformationMessage(`${path.basename(file)} isn't in a Git repository.`);
      return;
    }
    const request: HostRequest = { kind: "showHistory", repoPath: root, path: repoRelativePath(root, file) };
    if (lines) {
      if (editor === undefined || editor.document.uri.fsPath !== file) {
        void vscode.window.showInformationMessage("Select lines in the editor to see their history in Browsitory.");
        return;
      }
      request.lines = selectedLines(editor.selection);
    }
    sendHostRequest(showPanel(), request);
  }

  /** "Show Blame in Browsitory" (#1322): at the cursor's line when the file is in the editor. */
  async function showBlame(argument: unknown): Promise<void> {
    const editor = vscode.window.activeTextEditor;
    const file = commandTargetPath(argument) ?? activeEditorFile();
    if (file === undefined) {
      void vscode.window.showInformationMessage("Open a file to see its blame in Browsitory.");
      return;
    }
    const root = await findRepositoryRoot(file, pathExists);
    if (root === undefined) {
      void vscode.window.showInformationMessage(`${path.basename(file)} isn't in a Git repository.`);
      return;
    }
    const request: HostRequest = { kind: "showBlame", repoPath: root, path: repoRelativePath(root, file) };
    const cursor = editor?.document.uri.fsPath === file ? editor.selection.active : undefined;
    if (cursor !== undefined) request.line = cursor.line + 1;
    sendHostRequest(showPanel(), request);
  }

  /**
   * "Show Folder History in Browsitory" on an Explorer folder (#1353). A repository's root folder
   * has the whole history, so it opens the repository, as "Open in Browsitory" does.
   */
  async function showFolderHistory(argument: unknown): Promise<void> {
    const folder = commandTargetPath(argument);
    if (folder === undefined) return;
    const root = await findRepositoryRoot(folder, pathExists);
    if (root === undefined) {
      void vscode.window.showInformationMessage(`${path.basename(folder)} isn't in a Git repository.`);
      return;
    }
    const relative = repoRelativePath(root, folder);
    sendHostRequest(
      showPanel(),
      relative === "" ? { kind: "openRepositories", paths: [root] } : { kind: "showFolderHistory", repoPath: root, path: relative },
    );
  }

  /**
   * "Show Changes in Browsitory" on a Source Control change (#1353): the working tree with that
   * file current, in the group it was clicked in. Of several selected changes, the first.
   */
  async function showChanges(argument: unknown): Promise<void> {
    const file = commandTargetPath(argument);
    if (file === undefined) return;
    const root = await findRepositoryRoot(file, pathExists);
    if (root === undefined) {
      void vscode.window.showInformationMessage(`${path.basename(file)} isn't in a Git repository.`);
      return;
    }
    sendHostRequest(showPanel(), {
      kind: "showChanges",
      repoPath: root,
      path: repoRelativePath(root, file),
      staged: isStagedChange(argument),
    });
  }

  /** "Show Commit in Browsitory" on a commit in VSCode's Timeline view (#759). */
  async function showCommit(item: unknown, resource: unknown): Promise<void> {
    const commitId = timelineCommitId(item);
    const target = commandTargetPath(resource);
    if (commitId === undefined || target === undefined) return;
    const root = await findRepositoryRoot(target, pathExists);
    if (root === undefined) {
      void vscode.window.showInformationMessage(`${path.basename(target)} isn't in a Git repository.`);
      return;
    }
    sendHostRequest(showPanel(), { kind: "showCommit", repoPath: root, commitId });
  }

  // A button in the status bar that runs "Browsitory: Open" (#759), unless the setting hides it.
  const statusBarItem = vscode.window.createStatusBarItem("browsitory.open", vscode.StatusBarAlignment.Left, 0);
  statusBarItem.name = "Browsitory";
  statusBarItem.text = "$(git-branch) Browsitory";
  statusBarItem.tooltip = "Open the active editor's repository in Browsitory";
  statusBarItem.command = "browsitory.open";
  const updateStatusBarItem = () => {
    if (vscode.workspace.getConfiguration("browsitory").get<boolean>("statusBar.enabled", true)) statusBarItem.show();
    else statusBarItem.hide();
  };
  updateStatusBarItem();
  context.subscriptions.push(
    statusBarItem,
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration(STATUS_BAR_SETTING)) updateStatusBarItem();
    }),
  );

  /** "Show in Browsitory" in a commit hover of the Git extension (#781). */
  function showHoverCommit(root?: unknown, hash?: unknown): void {
    const target = hoverCommitTarget(root, hash);
    if (target !== undefined) sendHostRequest(showPanel(), { kind: "showCommit", ...target });
  }

  // The hover link, while the setting is on: VSCode shows one provider's links per hover, so
  // ours could hide another extension's.
  let stopHoverCommits: (() => void) | undefined;
  let hoverSetup = 0;
  const logError = (what: string, error: unknown) =>
    output.appendLine(`Browsitory: ${what}: ${error instanceof Error ? error.message : String(error)}`);
  async function updateHoverCommits(): Promise<void> {
    const setup = ++hoverSetup;
    stopHoverCommits?.();
    stopHoverCommits = undefined;
    if (!vscode.workspace.getConfiguration("browsitory").get<boolean>("gitHover.enabled", true)) return;
    const extension = vscode.extensions.getExtension<GitExtensionExports>(GIT_EXTENSION_ID);
    if (extension === undefined) return;
    let git: GitExtensionExports;
    try {
      git = extension.isActive ? extension.exports : await extension.activate();
    } catch (error) {
      logError("the Git extension didn't start", error);
      return;
    }
    if (setup !== hoverSetup) return;
    stopHoverCommits = registerHoverCommits(git, (error) => logError("couldn't add the commit hover link", error));
  }
  void updateHoverCommits();
  context.subscriptions.push(
    {
      dispose: () => {
        hoverSetup++;
        stopHoverCommits?.();
        stopHoverCommits = undefined;
      },
    },
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration(GIT_HOVER_SETTING)) void updateHoverCommits();
    }),
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("browsitory.open", open),
    vscode.commands.registerCommand(HOVER_COMMIT_COMMAND, showHoverCommit),
    vscode.commands.registerCommand("browsitory.showCommit", showCommit),
    // The same, as the Explorer and Source Control menus' "Open in Browsitory".
    vscode.commands.registerCommand("browsitory.openRepository", open),
    vscode.commands.registerCommand("browsitory.showFileHistory", (argument?: unknown) => showHistory(argument, false)),
    vscode.commands.registerCommand("browsitory.showLineHistory", (argument?: unknown) => showHistory(argument, true)),
    vscode.commands.registerCommand("browsitory.showBlame", (argument?: unknown) => showBlame(argument)),
    vscode.commands.registerCommand("browsitory.showFolderHistory", (argument?: unknown) => showFolderHistory(argument)),
    vscode.commands.registerCommand("browsitory.showChanges", (argument?: unknown) => showChanges(argument)),
  );

  // The global shortcuts VSCode binds itself (#679): `package.json` contributes a keybinding for
  // each, active while the Browsitory webview has the focus, whose command hands the shortcut to
  // the webview (which then leaves those keys to these commands).
  for (const id of contributedShortcutIds(context.extension.packageJSON)) {
    context.subscriptions.push(
      vscode.commands.registerCommand(SHORTCUT_COMMAND_PREFIX + id, (args?: unknown) => {
        if (session) sendHostRequest(session, shortcutRequest(id, args));
      }),
    );
  }

  // Brings the panel back after a window reload (#678).
  context.subscriptions.push(
    vscode.window.registerWebviewPanelSerializer("browsitory", {
      deserializeWebviewPanel: async (panel) => {
        if (session) {
          panel.dispose();
          return;
        }
        panel.webview.options = webviewOptions;
        startSession(panel);
      },
    }),
  );
}

export async function deactivate(): Promise<void> {
  const bridge = currentBridge;
  const messageSubscription = currentMessageSubscription;
  const panelSubscription = currentPanelSubscription;
  currentBridge = undefined;
  currentMessageSubscription = undefined;
  currentPanelSubscription = undefined;
  currentPanel = undefined;
  session = undefined;
  messageSubscription?.dispose();
  panelSubscription?.dispose();
  await bridge?.dispose();
}
