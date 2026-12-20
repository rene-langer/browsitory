import * as path from "node:path";
import { StringDecoder } from "node:string_decoder";
import type { ExtensionContext, OpenDialogOptions, Uri } from "vscode";
import { NO_OPEN_REPOS, OPEN_REPOS_KEY, parseOpenRepos, type OpenRepos } from "./openRepos";
import {
  diffSides,
  isSafeRelativePath,
  mergeSides,
  resolveRepoFile,
  type DiffSource,
  type FileVersionRef,
} from "./toolUris";

const LAST_SEEN_VERSION_KEY = "lastSeenVersion";
// Listed in `frontend/src/ipc/generated/extension-native-methods.json` for the transport
// parity check (#306); `nativeMethods.test.ts` keeps that file current.
export const NATIVE_METHODS: ReadonlySet<string> = new Set([
  "pick_repo_folder",
  "open_external_url",
  "get_app_version",
  "get_last_seen_version",
  "set_last_seen_version",
  "log_frontend_error",
  // External tools open in VSCode itself; the sidecar is only asked for the work tree root.
  "open_in_editor",
  // Open .git/info/exclude (#1418): the sidecar names the file (outside the work tree).
  "open_info_exclude",
  "reveal_in_file_manager",
  "open_terminal",
  "open_diff_tool",
  "open_merge_tool",
  // "Save as…" of a file at a commit (#446): VSCode's save dialog, then `write_file_version`.
  "save_file_version",
  // "Export as archive…" (#1303): VSCode's save dialog, then `write_archive`.
  "export_archive",
  // "Save as patch…" / "Apply patch…" (#448): the dialogs and the file I/O.
  "save_patch_file",
  "open_patch_file",
  // Drops on the panel (#818): a dropped patch file, and the paths of URIs from the Explorer.
  "read_patch_file",
  "resolve_dropped_uris",
  // The picker's Clone… and New repository… buttons (#680): VSCode's own Git commands.
  "run_vscode_git_command",
  // Preferences > Keyboard (#900): VSCode's Keyboard Shortcuts, on Browsitory's shortcuts.
  "open_vscode_keybindings",
  // Help > Show Browsitory output (#1491): the output channel, the extension's log.
  "open_logs",
  // User commands (#896): why they can't run here (an untrusted workspace), or `null`.
  "user_commands_blocked",
  // The panel's open tabs, kept per window in its workspaceState (#1128, `openRepos.ts`).
  "list_open_repos",
  "persist_open_repos",
]);

/** Why user commands don't run in an untrusted workspace (#896, owner decision). */
export const UNTRUSTED_USER_COMMANDS =
  "Your commands don't run in an untrusted workspace. Trust this workspace to run them.";

/** The VSCode Git commands the webview may run (#680), by the name it sends. */
const VSCODE_GIT_COMMANDS: Readonly<Record<string, string>> = {
  clone: "git.clone",
  init: "git.init",
};

/** The largest patch file "Apply patch…" reads. */
const MAX_PATCH_FILE_BYTES = 64 * 1024 * 1024;
/** The names "Apply patch…" offers, which a dropped patch file must have (#818). */
const PATCH_FILE_NAME = /\.(patch|diff|mbox|txt)$/i;

// Sidecar methods only the extension host calls (#306). The webview may not call them: a
// request for one gets an error reply instead of reaching the sidecar. Listed in
// `frontend/src/ipc/generated/extension-host-sidecar-methods.json`; `nativeMethods.test.ts`
// keeps that file current.
export const HOST_SIDECAR_METHODS = {
  readFileVersion: "read_file_version",
  repoWorkdir: "repo_workdir",
  checkMergeTarget: "check_merge_target",
  writeFileVersion: "write_file_version",
  writeArchive: "write_archive",
  infoExcludeFile: "info_exclude_file",
  // Restricted Mode: the sidecar refuses operations that would run a repository hook.
  setWorkspaceTrust: "set_workspace_trust",
} as const;
const HOST_SIDECAR_METHOD_NAMES: ReadonlySet<string> = new Set(Object.values(HOST_SIDECAR_METHODS));

// JSON-RPC "method not found".
const METHOD_NOT_FOUND = -32601;

interface SidecarReadable {
  on(event: "data", listener: (chunk: Buffer | string) => void): unknown;
  off(event: "data", listener: (chunk: Buffer | string) => void): unknown;
}

interface SidecarWritable {
  write(chunk: string): boolean;
  end(): unknown;
  on(event: "error", listener: (error: Error) => void): unknown;
  off(event: "error", listener: (error: Error) => void): unknown;
}

export interface SidecarProcess {
  readonly stdin: SidecarWritable;
  readonly stdout: SidecarReadable;
  readonly stderr: SidecarReadable;
  kill(): boolean;
  on(event: "error", listener: (error: Error) => void): unknown;
  on(
    event: "exit",
    listener: (code: number | null, signal: NodeJS.Signals | null) => void,
  ): unknown;
  off(event: "error", listener: (error: Error) => void): unknown;
  off(
    event: "exit",
    listener: (code: number | null, signal: NodeJS.Signals | null) => void,
  ): unknown;
}

export interface JsonRpcRequest {
  readonly jsonrpc: "2.0";
  readonly id: number;
  readonly method: string;
  readonly params: Record<string, unknown>;
}

type JsonRpcMessage = Record<string, unknown>;

interface InternalRequestWaiter {
  readonly resolve: (value: unknown) => void;
  readonly reject: (error: Error) => void;
}

export interface SidecarBridgeDependencies {
  readonly spawn: (executablePath: string) => SidecarProcess;
  readonly executablePath: string;
  readonly context: ExtensionContext;
  readonly postToWebview: (message: JsonRpcMessage) => unknown;
  readonly showOpenDialog: (
    options: OpenDialogOptions,
  ) => PromiseLike<readonly Uri[] | undefined>;
  /**
   * VSCode's save dialog, suggesting `fileName`; resolves the picked file's path, or `undefined`
   * when the user cancelled.
   */
  readonly showSaveDialog: (fileName: string) => PromiseLike<string | undefined>;
  /** Writes `content` to the file at `path` (a patch the user chose to save). */
  readonly writeFile: (path: string, content: Uint8Array) => PromiseLike<void>;
  readonly readFile: (uri: Uri) => PromiseLike<Uint8Array>;
  /** Reads the file at `path` on the extension host's file system (a dropped patch, #818). */
  readonly readFilePath: (path: string) => PromiseLike<Uint8Array>;
  /** The path a URI dropped on the panel names on the extension host's file system, if any. */
  readonly droppedUriPath: (uri: string) => string | undefined;
  readonly openExternal: (url: string) => PromiseLike<boolean>;
  readonly appendLine: (message: string) => void;
  /** Shows the "Browsitory" output channel, where `appendLine` writes. */
  readonly showOutput: () => void;
  /** Opens a work tree file in a VSCode editor, at the 1-based `line` when given. */
  readonly openFile: (path: string, line: number | null) => PromiseLike<unknown>;
  readonly revealInOS: (path: string) => PromiseLike<unknown>;
  readonly createTerminal: (cwd: string, name: string) => void;
  /** `left`/`right` are URI strings (`browsitory-file:` or `file:`). */
  readonly openDiff: (left: string, right: string, title: string) => PromiseLike<unknown>;
  /** Resolves `false` when the merge editor wasn't available and the file opened plainly. */
  readonly openMergeEditor: (sides: {
    base: string;
    ours: string;
    theirs: string;
    output: string;
  }) => PromiseLike<boolean>;
  /** Runs a VSCode command (`vscode.commands.executeCommand`). */
  readonly executeCommand: (command: string, ...args: unknown[]) => PromiseLike<unknown>;
  /** `vscode.workspace.isTrusted`, read on each request: trust can be granted while open. */
  readonly isWorkspaceTrusted: () => boolean;
  /** Called with each notification the sidecar sends (`repoWatch`, `operationLog`, ...). */
  readonly onSidecarNotification?: (method: string, params: unknown) => void;
}

class InvalidParamsError extends Error {}
class MethodNotFoundError extends Error {}

type SidecarBridgeState = "idle" | "running" | "reconnecting" | "failed";

const TRANSPORT_ERROR_CODE = -32001;
const DISPOSED_MESSAGE = "Browsitory sidecar bridge disposed";
/**
 * How long a disposed bridge lets its sidecar finish the requests it is running before killing it
 * (#961): ample for a libgit2 write, which a kill would cut off with `.git/index.lock` left behind.
 */
export const SIDECAR_EXIT_GRACE_MS = 5000;
/** How much of its stderr a sidecar that couldn't start shows (#1465); the output channel has it all. */
const STARTUP_STDERR_CHARS = 1000;

/**
 * Splits a text stream into `\n`-terminated lines. Only each new chunk is scanned for a newline,
 * and a partial line is kept as a list of pieces joined once its newline arrives, so a single
 * multi-megabyte line delivered in many small chunks costs linear rather than quadratic time.
 */
export class LineAccumulator {
  private pending: string[] = [];

  constructor(private readonly onLine: (line: string) => void) {}

  push(text: string): void {
    let start = 0;
    let newline = text.indexOf("\n");
    while (newline !== -1) {
      const tail = text.slice(start, newline);
      const line = this.pending.length === 0 ? tail : this.pending.join("") + tail;
      this.pending = [];
      start = newline + 1;
      this.onLine(line);
      newline = text.indexOf("\n", start);
    }
    if (start < text.length) this.pending.push(text.slice(start));
  }
}

export class SidecarBridge {
  private sidecar: SidecarProcess | undefined;
  private state: SidecarBridgeState = "idle";
  private detachSidecarListeners: (() => void) | undefined;
  private readonly pendingRequestIds = new Set<number>();
  private readonly internalRequestWaiters = new Map<number, InternalRequestWaiter>();
  private nextInternalRequestId = Number.MAX_SAFE_INTEGER;
  private sidecarStartup: Promise<SidecarProcess | undefined> | undefined;
  private restoreRepositoriesOnNextSpawn = false;
  private disposed = false;
  // Why the sidecar couldn't start (#1465): later requests get this instead of another start.
  private startupFailure: string | undefined;
  // The workspace trust last told to which sidecar (Restricted Mode).
  private toldTrust: { sidecar: SidecarProcess; trusted: boolean } | undefined;

  constructor(private readonly dependencies: SidecarBridgeDependencies) {}

  async handleWebviewMessage(message: unknown): Promise<void> {
    if (!isJsonRpcRequest(message)) {
      this.dependencies.appendLine("Browsitory: ignoring malformed webview JSON-RPC request");
      return;
    }

    if (NATIVE_METHODS.has(message.method)) {
      await this.handleNativeRequest(message);
      return;
    }

    if (HOST_SIDECAR_METHOD_NAMES.has(message.method)) {
      this.dependencies.postToWebview({
        jsonrpc: "2.0",
        id: message.id,
        error: {
          code: METHOD_NOT_FOUND,
          message: `${message.method} is not available to the webview`,
        },
      });
      return;
    }

    // In an untrusted workspace no user command runs (#896): the request never reaches the
    // sidecar, whatever the webview sends.
    if (message.method === "run_user_command" && !this.dependencies.isWorkspaceTrusted()) {
      this.dependencies.postToWebview({
        jsonrpc: "2.0",
        id: message.id,
        error: { code: -32000, message: UNTRUSTED_USER_COMMANDS },
      });
      return;
    }

    this.pendingRequestIds.add(message.id);
    if (this.disposed) {
      this.rejectPendingAndNotify("failed", DISPOSED_MESSAGE);
      return;
    }

    const sidecar = await this.ensureSidecar();
    if (!sidecar) return;
    this.tellWorkspaceTrust(sidecar);
    try {
      sidecar.stdin.write(JSON.stringify(message) + "\n");
    } catch (error) {
      this.handleProcessLoss(
        sidecar,
        "Browsitory sidecar stdin write failed: " + errorMessage(error),
        true,
      );
    }
  }

  dispose(): Promise<void> {
    if (this.disposed) return Promise.resolve();
    this.disposed = true;
    const sidecar = this.sidecar;
    this.sidecarStartup = undefined;
    this.detachCurrentSidecar();
    this.sidecar = undefined;
    this.state = "idle";
    this.rejectInternalRequests(DISPOSED_MESSAGE);
    if (sidecar) this.stopSidecar(sidecar);
    if (this.pendingRequestIds.size > 0) {
      this.rejectPendingAndNotify("failed", DISPOSED_MESSAGE);
    }
    return Promise.resolve();
  }

  private async ensureSidecar(): Promise<SidecarProcess | undefined> {
    if (this.startupFailure !== undefined) {
      this.rejectPendingAndNotify("failed", this.startupFailure);
      return undefined;
    }
    if (this.state === "running" && this.sidecar) return this.sidecar;
    if (this.sidecarStartup) return this.sidecarStartup;

    const startup = this.spawnSidecar();
    this.sidecarStartup = startup;
    try {
      return await startup;
    } finally {
      if (this.sidecarStartup === startup) this.sidecarStartup = undefined;
    }
  }

  private async spawnSidecar(): Promise<SidecarProcess | undefined> {
    let sidecar: SidecarProcess;
    try {
      sidecar = this.dependencies.spawn(this.dependencies.executablePath);
    } catch (error) {
      const message = "Browsitory sidecar failed to start: " + errorMessage(error);
      this.state = "failed";
      this.dependencies.appendLine(message);
      this.rejectPendingAndNotify("failed", message);
      return undefined;
    }

    this.sidecar = sidecar;
    this.attachSidecar(sidecar);
    this.tellWorkspaceTrust(sidecar);
    if (this.restoreRepositoriesOnNextSpawn) {
      try {
        await this.restorePersistedRepositories(sidecar);
      } catch (error) {
        if (sidecar !== this.sidecar || this.disposed) return undefined;
        const message =
          "Browsitory sidecar failed to restore persisted repositories: " +
          errorMessage(error);
        this.detachCurrentSidecar();
        this.sidecar = undefined;
        this.state = "failed";
        this.killSidecar(sidecar);
        this.dependencies.appendLine(message);
        this.rejectInternalRequests(message);
        this.rejectPendingAndNotify("failed", message);
        return undefined;
      }
    }

    if (sidecar !== this.sidecar || this.disposed) return undefined;
    this.restoreRepositoriesOnNextSpawn = false;
    this.state = "running";
    return sidecar;
  }

  /** The window's saved tabs (#1128); none when it saved none or the state is malformed. */
  private openRepos(): OpenRepos {
    return parseOpenRepos(this.dependencies.context.workspaceState.get(OPEN_REPOS_KEY)) ?? NO_OPEN_REPOS;
  }

  private async restorePersistedRepositories(sidecar: SidecarProcess): Promise<void> {
    for (const { path: repoPath } of this.openRepos().entries) {
      try {
        await this.callSidecar(sidecar, "open_repo", { path: repoPath });
      } catch (error) {
        if (sidecar !== this.sidecar || this.disposed) throw error;
        this.dependencies.appendLine(
          `Browsitory: failed to reopen persisted repository ${repoPath}: ${errorMessage(error)}`,
        );
      }
    }
  }

  private callSidecar(
    sidecar: SidecarProcess,
    method: string,
    params: Record<string, unknown>,
  ): Promise<unknown> {
    const id = this.allocateInternalRequestId();
    return new Promise((resolve, reject) => {
      this.internalRequestWaiters.set(id, { resolve, reject });
      try {
        sidecar.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
      } catch (error) {
        this.internalRequestWaiters.delete(id);
        reject(error instanceof Error ? error : new Error(errorMessage(error)));
        this.handleProcessLoss(
          sidecar,
          "Browsitory sidecar stdin write failed: " + errorMessage(error),
          true,
        );
      }
    });
  }

  /**
   * Tells `sidecar` the workspace's trust when it differs from what the sidecar goes by (a new
   * sidecar trusts), before the request written next. The sidecar applies it before it reads
   * that request. Every path that writes a request calls it first: on spawn (before the
   * repositories are reopened), before a forwarded webview request and before a host request.
   */
  private tellWorkspaceTrust(sidecar: SidecarProcess): void {
    const trusted = this.dependencies.isWorkspaceTrusted();
    const told = this.toldTrust?.sidecar === sidecar ? this.toldTrust.trusted : true;
    if (trusted === told) return;
    this.toldTrust = { sidecar, trusted };
    this.callSidecar(sidecar, HOST_SIDECAR_METHODS.setWorkspaceTrust, { trusted }).catch(
      (error: unknown) => {
        this.dependencies.appendLine(
          "Browsitory: failed to tell the sidecar the workspace's trust: " + errorMessage(error),
        );
      },
    );
  }

  private allocateInternalRequestId(): number {
    while (
      this.pendingRequestIds.has(this.nextInternalRequestId) ||
      this.internalRequestWaiters.has(this.nextInternalRequestId)
    ) {
      this.nextInternalRequestId -= 1;
    }
    return this.nextInternalRequestId--;
  }

  private attachSidecar(sidecar: SidecarProcess): void {
    const onProcessError = (error: Error) => {
      this.handleProcessLoss(
        sidecar,
        "Browsitory sidecar process error: " + errorMessage(error),
        true,
      );
    };
    // A sidecar that exits before writing anything to stdout, saying why on stderr, couldn't
    // start on this machine (#1465: a C library too old for it, a broken install), and starting
    // it again won't help.
    let answered = false;
    let stderr = "";
    const onExit = (code: number | null, signal: NodeJS.Signals | null) => {
      const exit = sidecarExitMessage(code, signal);
      if (answered || stderr.trim().length === 0) {
        this.handleProcessLoss(sidecar, exit, false);
      } else {
        this.handleStartupFailure(sidecar, startupFailureMessage(exit, stderr));
      }
    };
    const onStdinError = (error: Error) => {
      this.handleProcessLoss(
        sidecar,
        "Browsitory sidecar stdin write failed: " + errorMessage(error),
        true,
      );
    };
    const onStderrData = (chunk: Buffer | string) => {
      const raw = chunkToBuffer(chunk).toString("utf8");
      if (!answered && stderr.length <= STARTUP_STDERR_CHARS) stderr += raw;
      const text = raw.trimEnd();
      if (text.length > 0) this.dependencies.appendLine("vscode-sidecar stderr: " + text);
    };
    const decoder = new StringDecoder("utf8");
    const stdoutLines = new LineAccumulator((rawLine) => {
      const line = rawLine.endsWith("\r") ? rawLine.slice(0, -1) : rawLine;
      if (line.trim().length === 0) return;
      this.relaySidecarLine(line);
    });
    const onStdoutData = (chunk: Buffer | string) => {
      answered = true;
      stdoutLines.push(decoder.write(chunkToBuffer(chunk)));
    };

    sidecar.on("error", onProcessError);
    sidecar.on("exit", onExit);
    sidecar.stdin.on("error", onStdinError);
    sidecar.stdout.on("data", onStdoutData);
    sidecar.stderr.on("data", onStderrData);
    this.detachSidecarListeners = () => {
      sidecar.off("error", onProcessError);
      sidecar.off("exit", onExit);
      sidecar.stdin.off("error", onStdinError);
      sidecar.stdout.off("data", onStdoutData);
      sidecar.stderr.off("data", onStderrData);
    };
  }

  private handleProcessLoss(
    sidecar: SidecarProcess,
    message: string,
    kill: boolean,
  ): void {
    if (sidecar !== this.sidecar || this.disposed) return;
    this.detachCurrentSidecar();
    this.sidecar = undefined;
    this.sidecarStartup = undefined;
    this.state = "reconnecting";
    this.restoreRepositoriesOnNextSpawn = true;
    if (kill) this.killSidecar(sidecar);
    this.dependencies.appendLine(message);
    this.rejectInternalRequests(message);
    this.rejectPendingAndNotify("reconnecting", message);
  }

  private handleStartupFailure(sidecar: SidecarProcess, message: string): void {
    if (sidecar !== this.sidecar || this.disposed) return;
    this.detachCurrentSidecar();
    this.sidecar = undefined;
    this.sidecarStartup = undefined;
    this.state = "failed";
    this.startupFailure = message;
    this.dependencies.appendLine(message);
    this.rejectInternalRequests(message);
    this.rejectPendingAndNotify("failed", message);
  }

  private detachCurrentSidecar(): void {
    const detach = this.detachSidecarListeners;
    this.detachSidecarListeners = undefined;
    detach?.();
  }

  /**
   * Ends the sidecar's stdin, so it finishes the requests it is running and exits (#961), and
   * kills it if it is still running after `SIDECAR_EXIT_GRACE_MS`. The timer doesn't keep the
   * extension host alive.
   */
  private stopSidecar(sidecar: SidecarProcess): void {
    // A stdin error now (the sidecar already gone) needs no handling, only a listener.
    const ignoreStdinError = () => {};
    const finish = () => {
      clearTimeout(timer);
      sidecar.off("exit", finish);
      sidecar.stdin.off("error", ignoreStdinError);
    };
    const timer = setTimeout(() => {
      finish();
      this.killSidecar(sidecar);
    }, SIDECAR_EXIT_GRACE_MS);
    timer.unref?.();
    sidecar.on("exit", finish);
    sidecar.stdin.on("error", ignoreStdinError);
    try {
      sidecar.stdin.end();
    } catch {
      finish();
      this.killSidecar(sidecar);
    }
  }

  private killSidecar(sidecar: SidecarProcess): void {
    try {
      sidecar.kill();
    } catch (error) {
      this.dependencies.appendLine(
        "Browsitory: failed to stop vscode-sidecar: " + errorMessage(error),
      );
    }
  }

  private rejectInternalRequests(message: string): void {
    const waiters = [...this.internalRequestWaiters.values()];
    this.internalRequestWaiters.clear();
    const error = new Error(message);
    for (const waiter of waiters) {
      waiter.reject(error);
    }
  }

  private rejectPendingAndNotify(
    state: "reconnecting" | "failed",
    message: string,
  ): void {
    const pendingIds = [...this.pendingRequestIds];
    this.pendingRequestIds.clear();
    for (const id of pendingIds) {
      this.postLifecycleMessage({
        jsonrpc: "2.0",
        id,
        error: { code: TRANSPORT_ERROR_CODE, message },
      });
    }
    this.postLifecycleMessage({
      jsonrpc: "2.0",
      method: "transportStatus",
      params: { state, message },
    });
  }

  private postLifecycleMessage(message: JsonRpcMessage): void {
    try {
      const posted = this.dependencies.postToWebview(message);
      if (isPromiseLike(posted)) {
        void Promise.resolve(posted).catch((error: unknown) => {
          this.dependencies.appendLine(
            "Browsitory: failed to post lifecycle message: " + errorMessage(error),
          );
        });
      }
    } catch (error) {
      this.dependencies.appendLine(
        "Browsitory: failed to post lifecycle message: " + errorMessage(error),
      );
    }
  }

  private relaySidecarLine(line: string): void {
    try {
      const message: unknown = JSON.parse(line);
      if (!isJsonRpcMessage(message)) {
        throw new Error("not a JSON-RPC response or notification");
      }
      if (typeof message["id"] === "number") {
        const internalWaiter = this.internalRequestWaiters.get(message["id"]);
        if (internalWaiter) {
          this.internalRequestWaiters.delete(message["id"]);
          const rpcError = message["error"];
          if (isRecord(rpcError) && typeof rpcError["message"] === "string") {
            internalWaiter.reject(new Error(rpcError["message"]));
          } else if (Object.prototype.hasOwnProperty.call(message, "result")) {
            internalWaiter.resolve(message["result"]);
          } else {
            internalWaiter.reject(new Error("malformed internal JSON-RPC response"));
          }
          return;
        }
        if (!this.pendingRequestIds.has(message["id"])) {
          // No internal waiter and no recorded pending webview request for this id — a stray or
          // duplicate response from the sidecar (or one that arrived after `handleProcessLoss`
          // already cleared `pendingRequestIds`). Drop it rather than forwarding it to the
          // webview as if it answered a request the webview actually made.
          return;
        }
        this.pendingRequestIds.delete(message["id"]);
      } else if (typeof message["method"] === "string") {
        this.dependencies.onSidecarNotification?.(message["method"], message["params"]);
      }
      this.dependencies.postToWebview(message);
    } catch (error) {
      this.dependencies.appendLine(
        "Browsitory: malformed sidecar stdout: " + errorMessage(error),
      );
    }
  }

  /** Contents of a repository file version for the `browsitory-file:` content provider. */
  async readFileVersion(ref: FileVersionRef): Promise<string> {
    const result = await this.callRunningSidecar(HOST_SIDECAR_METHODS.readFileVersion, {
      repoPath: ref.repoPath,
      path: ref.path,
      version: ref.version,
    });
    if (!isRecord(result) || (typeof result["text"] !== "string" && result["text"] !== null)) {
      throw new Error("read_file_version returned an invalid result");
    }
    return result["text"] ?? "";
  }

  /** The work tree root of an open repository (its path may be a subdirectory). */
  private async workdir(repoPath: string): Promise<string> {
    const result = await this.callRunningSidecar(HOST_SIDECAR_METHODS.repoWorkdir, { repoPath });
    if (typeof result !== "string" || result === "") {
      throw new Error("repo_workdir returned an invalid result");
    }
    return result;
  }

  private async callRunningSidecar(method: string, params: Record<string, unknown>): Promise<unknown> {
    if (this.disposed) throw new Error(DISPOSED_MESSAGE);
    const sidecar = await this.ensureSidecar();
    if (!sidecar) throw new Error("Browsitory sidecar is not running");
    this.tellWorkspaceTrust(sidecar);
    return this.callSidecar(sidecar, method, params);
  }

  private async handleNativeRequest(request: JsonRpcRequest): Promise<void> {
    try {
      let result: unknown;
      switch (request.method) {
        case "pick_repo_folder": {
          requireEmptyParams(request);
          const selected = await this.dependencies.showOpenDialog({
            canSelectFiles: false,
            canSelectFolders: true,
            canSelectMany: false,
            openLabel: "Open Repository",
          });
          result = selected?.[0]?.fsPath ?? null;
          break;
        }
        case "open_external_url": {
          const url = requireStringParam(request, "url");
          // A link can come from a commit message, which is untrusted: only web links open, never
          // another scheme an OS or VSCode handler would act on (#612). Same rule as the
          // desktop app's `open_external_url`.
          if (!isWebUrl(url)) {
            throw new Error(`Only http and https links can be opened: ${url}`);
          }
          // `openExternal` resolves to false when nothing opened the link (for example the user
          // declined VSCode's "open external website" prompt). Report that as a failure, like
          // the desktop app's opener does, so the webview can say so.
          if (!(await this.dependencies.openExternal(url))) {
            throw new Error(`VSCode did not open ${url}.`);
          }
          result = null;
          break;
        }
        case "get_app_version": {
          requireEmptyParams(request);
          const version: unknown = this.dependencies.context.extension.packageJSON["version"];
          if (typeof version !== "string") {
            throw new Error("extension manifest version is missing");
          }
          result = version;
          break;
        }
        case "get_last_seen_version": {
          requireEmptyParams(request);
          result =
            this.dependencies.context.globalState.get<string>(LAST_SEEN_VERSION_KEY) ?? null;
          break;
        }
        case "set_last_seen_version": {
          const version = requireStringParam(request, "version");
          await this.dependencies.context.globalState.update(LAST_SEEN_VERSION_KEY, version);
          result = null;
          break;
        }
        case "log_frontend_error": {
          const { context, message } = requireLogFrontendErrorParams(request);
          this.dependencies.appendLine(`${context}: ${message}`);
          result = null;
          break;
        }
        case "open_in_editor": {
          const params = requireParams(request, { repoPath: "string", path: "string", line: "number|null" });
          const rel = requireRepoPath(params["path"]);
          const line = params["line"];
          if (line !== null && (!Number.isSafeInteger(line) || (line as number) < 1)) {
            throw new InvalidParamsError("open_in_editor requires a positive line");
          }
          const file = repoFile(await this.workdir(params["repoPath"] as string), rel);
          await this.dependencies.openFile(file, line as number | null);
          result = null;
          break;
        }
        case "open_info_exclude": {
          const params = requireParams(request, { repoPath: "string" });
          const repoPath = params["repoPath"] as string;
          const file = await this.callRunningSidecar(HOST_SIDECAR_METHODS.infoExcludeFile, { repoPath });
          if (typeof file !== "string" || file === "") {
            throw new Error("info_exclude_file returned an invalid result");
          }
          await this.dependencies.openFile(file, null);
          result = null;
          break;
        }
        case "reveal_in_file_manager": {
          const params = requireParams(request, { repoPath: "string", path: "string|null" });
          const rel = params["path"] === null ? null : requireRepoPath(params["path"]);
          const workdir = await this.workdir(params["repoPath"] as string);
          await this.dependencies.revealInOS(rel === null ? workdir : repoFile(workdir, rel));
          result = null;
          break;
        }
        case "open_terminal": {
          const params = requireParams(request, { repoPath: "string" });
          const workdir = await this.workdir(params["repoPath"] as string);
          const name = path.basename(workdir.replace(/[\\/]+$/, "")) || workdir;
          this.dependencies.createTerminal(workdir, `Browsitory: ${name}`);
          result = null;
          break;
        }
        case "open_diff_tool": {
          const params = requireParams(request, { repoPath: "string", path: "string", source: "object" });
          const rel = requireRepoPath(params["path"]);
          const source = requireDiffSource(params["source"]);
          const repoPath = params["repoPath"] as string;
          const workdir = await this.workdir(repoPath);
          repoFile(workdir, rel);
          const sides = diffSides(repoPath, workdir, rel, source);
          await this.dependencies.openDiff(sides.left, sides.right, sides.title);
          result = null;
          break;
        }
        case "open_merge_tool": {
          const params = requireParams(request, { repoPath: "string", path: "string" });
          const rel = requireRepoPath(params["path"]);
          const repoPath = params["repoPath"] as string;
          const workdir = await this.workdir(repoPath);
          repoFile(workdir, rel);
          // The desktop merge tool's guards (a text conflict, no symlink or submodule, a work
          // tree file inside the tree): the merge editor writes its result to that file.
          await this.callRunningSidecar(HOST_SIDECAR_METHODS.checkMergeTarget, { repoPath, path: rel });
          await this.dependencies.openMergeEditor(mergeSides(repoPath, workdir, rel));
          // VSCode owns the merge from here; Browsitory can't see when it's done.
          result = "HandedOff";
          break;
        }
        case "save_file_version": {
          const params = requireParams(request, { repoPath: "string", commitId: "string", path: "string" });
          const rel = requireRepoPath(params["path"]);
          const destination = await this.dependencies.showSaveDialog(path.posix.basename(rel));
          if (destination === undefined) {
            result = null;
            break;
          }
          await this.callRunningSidecar(HOST_SIDECAR_METHODS.writeFileVersion, {
            repoPath: params["repoPath"],
            commitId: params["commitId"],
            path: rel,
            destination,
          });
          result = destination;
          break;
        }
        case "export_archive": {
          const params = requireParams(request, { repoPath: "string", request: "object" });
          const archive = params["request"] as Record<string, unknown>;
          if (typeof archive["suggestedName"] !== "string") {
            throw new InvalidParamsError("export_archive requires { request: { suggestedName: string } }");
          }
          // The dialog offers a name, never a folder the frontend picked.
          const fileName = path.basename(archive["suggestedName"].replace(/\\/g, "/")) || "archive.zip";
          const destination = await this.dependencies.showSaveDialog(fileName);
          if (destination === undefined) {
            result = null;
            break;
          }
          result = await this.callRunningSidecar(HOST_SIDECAR_METHODS.writeArchive, {
            repoPath: params["repoPath"],
            request: archive,
            destination,
          });
          break;
        }
        case "save_patch_file": {
          const params = requireParams(request, { suggestedName: "string", content: "object" });
          const bytes = requirePatchContent(params["content"]);
          const fileName = path.basename((params["suggestedName"] as string).replace(/\\/g, "/")) || "changes.patch";
          const target = await this.dependencies.showSaveDialog(fileName);
          if (target === undefined) {
            result = null;
            break;
          }
          await this.dependencies.writeFile(target, bytes);
          result = target;
          break;
        }
        case "open_patch_file": {
          requireEmptyParams(request);
          const selected = await this.dependencies.showOpenDialog({
            canSelectFiles: true,
            canSelectFolders: false,
            canSelectMany: false,
            openLabel: "Apply Patch",
            filters: { Patch: ["patch", "diff", "mbox", "txt"], "All files": ["*"] },
          });
          const file = selected?.[0];
          if (file === undefined) {
            result = null;
            break;
          }
          const bytes = await this.dependencies.readFile(file);
          if (bytes.byteLength > MAX_PATCH_FILE_BYTES) {
            throw new Error(`Couldn't read ${file.fsPath}: the file is larger than 64 MB`);
          }
          result = { base64: Buffer.from(bytes).toString("base64") };
          break;
        }
        case "read_patch_file": {
          // The desktop's `read_patch_file`: only a file named like a patch, up to 64 MB.
          const file = requireStringParam(request, "path");
          if (!PATCH_FILE_NAME.test(file)) {
            throw new Error(`${file} isn't a patch file (.patch, .diff, .mbox or .txt)`);
          }
          let bytes: Uint8Array;
          try {
            bytes = await this.dependencies.readFilePath(file);
          } catch (error) {
            throw new Error(`Couldn't read ${file}: ${errorMessage(error)}`);
          }
          if (bytes.byteLength > MAX_PATCH_FILE_BYTES) {
            throw new Error(`Couldn't read ${file}: the file is larger than 64 MB`);
          }
          result = { base64: Buffer.from(bytes).toString("base64") };
          break;
        }
        case "resolve_dropped_uris": {
          const uris = (request.params as { uris?: unknown }).uris;
          if (!Array.isArray(uris) || !uris.every((uri) => typeof uri === "string")) {
            throw new InvalidParamsError("resolve_dropped_uris requires { uris: string[] }");
          }
          result = uris.flatMap((uri) => this.dependencies.droppedUriPath(uri) ?? []);
          break;
        }
        case "run_vscode_git_command": {
          const params = requireParams(request, { command: "string" });
          const name = params["command"] as string;
          const command = Object.hasOwn(VSCODE_GIT_COMMANDS, name) ? VSCODE_GIT_COMMANDS[name] : undefined;
          if (command === undefined) {
            throw new InvalidParamsError(`run_vscode_git_command can't run ${name}`);
          }
          // VSCode asks for the URL or folder and offers to open the result itself.
          await this.dependencies.executeCommand(command);
          result = null;
          break;
        }
        case "user_commands_blocked":
          result = this.dependencies.isWorkspaceTrusted() ? null : UNTRUSTED_USER_COMMANDS;
          break;
        case "list_open_repos":
          requireEmptyParams(request);
          result = this.openRepos();
          break;
        case "persist_open_repos": {
          const openRepos = parseOpenRepos(request.params);
          if (openRepos === undefined) {
            throw new InvalidParamsError(
              "persist_open_repos requires { entries: { path: string, workspaceId: string|null }[], activePath: string|null }",
            );
          }
          await this.dependencies.context.workspaceState.update(OPEN_REPOS_KEY, openRepos);
          result = null;
          break;
        }
        case "open_logs":
          this.dependencies.showOutput();
          result = null;
          break;
        case "open_vscode_keybindings":
          // Filtered to the commands the shortcut keybindings run (#900).
          await this.dependencies.executeCommand("workbench.action.openGlobalKeybindings", "browsitory.shortcut.");
          result = null;
          break;
        default:
          // A name in NATIVE_METHODS without a case here: reply, so the webview's call
          // doesn't wait forever.
          throw new MethodNotFoundError(`unknown native method: ${request.method}`);
      }

      this.dependencies.postToWebview({
        jsonrpc: "2.0",
        id: request.id,
        result,
      });
    } catch (error) {
      this.dependencies.postToWebview({
        jsonrpc: "2.0",
        id: request.id,
        error: {
          code:
            error instanceof InvalidParamsError
              ? -32602
              : error instanceof MethodNotFoundError
                ? METHOD_NOT_FOUND
                : -32000,
          message: errorMessage(error),
        },
      });
    }
  }
}

export function resolveDevelopmentSidecarPath(
  extensionRoot: string,
  platform: NodeJS.Platform = process.platform,
): string {
  return path.resolve(
    extensionRoot,
    "..",
    "target",
    "debug",
    sidecarExecutableName(platform),
  );
}

export function resolvePackagedSidecarPath(
  extensionRoot: string,
  platform: NodeJS.Platform = process.platform,
): string {
  return path.join(extensionRoot, "bin", sidecarExecutableName(platform));
}

function sidecarExecutableName(platform: NodeJS.Platform): string {
  return platform === "win32" ? "vscode-sidecar.exe" : "vscode-sidecar";
}

function isJsonRpcRequest(value: unknown): value is JsonRpcRequest {
  if (!isRecord(value) || value["jsonrpc"] !== "2.0") return false;
  return (
    typeof value["id"] === "number" &&
    Number.isSafeInteger(value["id"]) &&
    value["id"] >= 0 &&
    typeof value["method"] === "string" &&
    value["method"].length > 0 &&
    isRecord(value["params"])
  );
}

function isJsonRpcMessage(value: unknown): value is JsonRpcMessage {
  if (!isRecord(value) || value["jsonrpc"] !== "2.0") return false;
  if (
    typeof value["method"] === "string" &&
    !Object.prototype.hasOwnProperty.call(value, "id")
  ) {
    return true;
  }
  return (
    typeof value["id"] === "number" &&
    (Object.prototype.hasOwnProperty.call(value, "result") ||
      Object.prototype.hasOwnProperty.call(value, "error"))
  );
}

function requireEmptyParams(request: JsonRpcRequest): void {
  if (Object.keys(request.params).length !== 0) {
    throw new InvalidParamsError(request.method + " does not accept parameters");
  }
}

/** Whether `url` parses as an `http:` or `https:` URL. */
function isWebUrl(url: string): boolean {
  try {
    const { protocol } = new URL(url);
    return protocol === "http:" || protocol === "https:";
  } catch {
    return false;
  }
}

function requireStringParam(request: JsonRpcRequest, name: string): string {
  const value = request.params[name];
  const keys = Object.keys(request.params);
  if (typeof value !== "string" || keys.length !== 1 || keys[0] !== name) {
    throw new InvalidParamsError(request.method + " requires a string " + name);
  }
  return value;
}

function requireLogFrontendErrorParams(
  request: JsonRpcRequest,
): { context: string; message: string } {
  const { context, message } = request.params;
  const keys = Object.keys(request.params);
  if (
    typeof context !== "string" ||
    typeof message !== "string" ||
    keys.length !== 2 ||
    !keys.includes("context") ||
    !keys.includes("message")
  ) {
    throw new InvalidParamsError(
      request.method + " requires string context and message params",
    );
  }
  return { context, message };
}

type ParamType = "string" | "number|null" | "string|null" | "object";

/** Checks that `request.params` has exactly the keys of `shape`, each of the given type. */
function requireParams(
  request: JsonRpcRequest,
  shape: Record<string, ParamType>,
): Record<string, unknown> {
  const keys = Object.keys(request.params);
  const names = Object.keys(shape);
  const matches =
    keys.length === names.length &&
    names.every((name) => {
      const value = request.params[name];
      switch (shape[name]) {
        case "string":
          return typeof value === "string";
        case "number|null":
          return value === null || typeof value === "number";
        case "string|null":
          return value === null || typeof value === "string";
        case "object":
          return isRecord(value);
        default:
          return false;
      }
    });
  if (!matches) {
    const expected = names.map((name) => `${name}: ${shape[name]}`).join(", ");
    throw new InvalidParamsError(`${request.method} requires { ${expected} }`);
  }
  return request.params;
}

/** The bytes of a `PatchContent` (`{ base64 }`). */
function requirePatchContent(value: unknown): Uint8Array {
  const invalid = () => new InvalidParamsError("save_patch_file requires { base64: string } content");
  if (!isRecord(value) || Object.keys(value).length !== 1 || typeof value["base64"] !== "string") {
    throw invalid();
  }
  const text = value["base64"];
  if (!/^[A-Za-z0-9+/]*={0,2}$/.test(text) || text.length % 4 !== 0) throw invalid();
  return new Uint8Array(Buffer.from(text, "base64"));
}

/** A work-tree-relative path that cannot escape the work tree. */
function requireRepoPath(value: unknown): string {
  if (typeof value !== "string" || !isSafeRelativePath(value)) {
    throw new InvalidParamsError("Invalid path.");
  }
  return value;
}

function repoFile(workdir: string, rel: string): string {
  try {
    return resolveRepoFile(workdir, rel);
  } catch {
    throw new InvalidParamsError("Invalid path.");
  }
}

const COMMIT_ID = /^[0-9a-fA-F]{4,64}$/;

function requireDiffSource(value: unknown): DiffSource {
  const invalid = () => new InvalidParamsError("open_diff_tool requires a valid source");
  if (!isRecord(value)) throw invalid();
  const keys = Object.keys(value).sort().join(",");
  const commitId = (v: unknown): v is string => typeof v === "string" && COMMIT_ID.test(v);
  const oldPath = (v: unknown): v is string | null =>
    v === null || (typeof v === "string" && isSafeRelativePath(v));
  switch (value["kind"]) {
    case "Unstaged":
      if (keys === "kind") return { kind: "Unstaged" };
      break;
    case "Staged":
      // `oldPath`: a staged rename's HEAD-side path; a bare `{kind}` is still accepted.
      if (keys === "kind") return { kind: "Staged", oldPath: null };
      if (keys === "kind,oldPath" && oldPath(value["oldPath"])) return { kind: "Staged", oldPath: value["oldPath"] };
      break;
    case "Commit":
      if (keys === "commitId,kind,oldPath" && commitId(value["commitId"]) && oldPath(value["oldPath"])) {
        return { kind: "Commit", commitId: value["commitId"], oldPath: value["oldPath"] };
      }
      break;
    case "Range": {
      const toId = value["toId"];
      if (
        keys === "fromId,kind,oldPath,toId" &&
        commitId(value["fromId"]) &&
        (toId === null || commitId(toId)) &&
        oldPath(value["oldPath"])
      ) {
        return { kind: "Range", fromId: value["fromId"], toId, oldPath: value["oldPath"] };
      }
      break;
    }
  }
  throw invalid();
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isPromiseLike(value: unknown): value is PromiseLike<unknown> {
  return isRecord(value) && typeof value["then"] === "function";
}

function sidecarExitMessage(
  code: number | null,
  signal: NodeJS.Signals | null,
): string {
  if (code !== null) return "Browsitory sidecar exited with code " + code;
  if (signal !== null) return "Browsitory sidecar exited after signal " + signal;
  return "Browsitory sidecar exited unexpectedly";
}

/** The banner's text for a sidecar that couldn't start: its stderr on one line, cut short. */
function startupFailureMessage(exit: string, stderr: string): string {
  const reason = stderr
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0)
    .join(" ");
  const shown =
    reason.length > STARTUP_STDERR_CHARS ? `${reason.slice(0, STARTUP_STDERR_CHARS)}…` : reason;
  return (
    `Browsitory sidecar couldn't start (${exit.replace(/^Browsitory sidecar /, "")}): ${shown}. ` +
    "Close and reopen the Browsitory panel to try again."
  );
}

function chunkToBuffer(chunk: Buffer | string): Buffer {
  return typeof chunk === "string" ? Buffer.from(chunk) : chunk;
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
