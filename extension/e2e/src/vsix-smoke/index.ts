// Runs inside the VSCode that `runVsixSmoke.ts` starts, with the packaged extension installed.
// Not a Mocha suite: one linear check that throws on the first failure. The window is in
// Restricted Mode (#1469, see runVsixSmoke.ts).
import fs from "node:fs";
import path from "node:path";
import * as vscode from "vscode";
import { gitWith } from "../support/git";
import { RESTRICTED_USER_COMMAND } from "../support/restrictedMode";
import { connectToWebview } from "../support/webviewPage";

const EXTENSION_ID = "browsitory.browsitory";
const UNTRUSTED_REASON = "Your commands don't run in an untrusted workspace.";
const PALETTE_INPUT = '[data-command-palette] input[role="combobox"]';
const PALETTE_OPTION = '[data-command-palette] [role="option"]';
const COMMIT_MESSAGE_INPUT = 'textarea[aria-label="Commit message"]';
const COMMIT_BUTTON = 'button[data-action="commit"]';
const HOOK_REFUSED = "The repository's pre-commit hook doesn't run in an untrusted workspace.";

function requireEnv(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set`);
  return value;
}

function isInside(child: string, parent: string): boolean {
  const relative = path.relative(fs.realpathSync(parent), fs.realpathSync(child));
  return relative !== "" && !relative.startsWith("..") && !path.isAbsolute(relative);
}

// Linux only (the CI smoke job): the PIDs whose executable is `sidecarPath`.
function processesRunning(sidecarPath: string): string[] {
  const matches: string[] = [];
  for (const pid of fs.readdirSync("/proc").filter((name) => /^\d+$/.test(name))) {
    try {
      if (fs.readlinkSync(`/proc/${pid}/exe`) === sidecarPath) matches.push(pid);
    } catch {
      // Gone already, or not ours to inspect.
    }
  }
  return matches;
}

/**
 * Restricted Mode refuses a commit that would run the repository's pre-commit hook, saying why
 * and running nothing; once the hook is gone the same commit goes through. Unix only: hooks run
 * through Git for Windows' sh there.
 */
async function checkCommitHooks(webview: Awaited<ReturnType<typeof connectToWebview>>): Promise<void> {
  const folder = vscode.workspace.workspaceFolders?.[0];
  if (!folder) throw new Error("no workspace folder open");
  const repo = folder.uri.fsPath;
  const git = (...args: string[]) => gitWith(repo, args);
  git("config", "user.name", "Smoke Test");
  git("config", "user.email", "smoke@example.com");
  git("config", "commit.gpgsign", "false");
  const hooksDir = path.resolve(repo, git("rev-parse", "--git-path", "hooks"));
  fs.mkdirSync(hooksDir, { recursive: true });
  const hook = path.join(hooksDir, "pre-commit");
  const marker = path.join(hooksDir, "pre-commit-ran");
  fs.writeFileSync(hook, `#!/bin/sh\ntouch '${marker}'\n`, { mode: 0o755 });
  const file = "restricted-mode.txt";
  const summary = "smoke: committed once the hook was gone";
  fs.writeFileSync(path.join(repo, file), "restricted\n");

  await webview.waitForText("span", `${file} (New)`, 15000);
  await webview.clickByText("button", "Stage all");
  await webview.fill(COMMIT_MESSAGE_INPUT, summary);
  await webview.clickBySelector(COMMIT_BUTTON);
  const deadline = Date.now() + 15000;
  while (!(await webview.bodyText()).includes(HOOK_REFUSED)) {
    if (Date.now() > deadline) {
      throw new Error(`the commit wasn't refused for its hook\npage text:\n${await webview.bodyText()}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  if (fs.existsSync(marker)) throw new Error("the pre-commit hook ran in Restricted Mode");
  if (git("log", "-1", "--format=%s") === summary) throw new Error("the commit landed despite its hook");

  fs.rmSync(hook);
  await webview.clickBySelector(COMMIT_BUTTON);
  const landBy = Date.now() + 15000;
  while (git("log", "-1", "--format=%s") !== summary) {
    if (Date.now() > landBy) throw new Error("the commit without a hook didn't land in Restricted Mode");
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
}

export async function run(): Promise<void> {
  const extensionsDir = requireEnv("BROWSITORY_VSIX_SMOKE_EXTENSIONS_DIR");
  const version = requireEnv("BROWSITORY_VSIX_SMOKE_VERSION");
  const commitMessage = requireEnv("BROWSITORY_VSIX_SMOKE_COMMIT");
  const cdpPort = requireEnv("BROWSITORY_VSCODE_E2E_CDP_PORT");
  if (vscode.workspace.isTrusted) throw new Error("the workspace is trusted; the smoke test runs in Restricted Mode");

  const extension = vscode.extensions.getExtension(EXTENSION_ID);
  if (!extension) throw new Error(`${EXTENSION_ID} is not installed`);
  if (!isInside(extension.extensionPath, extensionsDir)) {
    throw new Error(`${EXTENSION_ID} loaded from ${extension.extensionPath}, not from ${extensionsDir}`);
  }
  const loadedVersion = (extension.packageJSON as { version?: unknown }).version;
  if (loadedVersion !== version) {
    throw new Error(`${EXTENSION_ID} version is ${String(loadedVersion)}, expected ${version}`);
  }

  // Fails with "command 'browsitory.open' not found" while VSCode keeps the extension disabled
  // in Restricted Mode.
  await vscode.commands.executeCommand("browsitory.open");
  if (!extension.isActive) throw new Error(`${EXTENSION_ID} did not activate`);

  // The commit only shows up once the packaged webview loaded and the bundled sidecar opened
  // the repository and read its history.
  const webview = await connectToWebview(`http://127.0.0.1:${cdpPort}`);
  try {
    await webview.waitForText("li", commitMessage, 30000);
    // The packaged highlight worker starts under the webview's CSP and tokenizes (#843).
    const colours = await webview.highlightWorkerColours();
    if (!colours.includes("var(--shiki-token-keyword)")) {
      throw new Error(`the highlight worker returned no keyword colour: ${colours.join(", ")}`);
    }
    if (process.platform !== "win32") await checkCommitHooks(webview);
    // Restricted Mode withholds user commands (#896): the palette lists one as unavailable,
    // saying why.
    await vscode.commands.executeCommand("browsitory.shortcut.palette");
    await webview.waitForSelector(PALETTE_INPUT, 15000);
    await webview.fill(PALETTE_INPUT, RESTRICTED_USER_COMMAND);
    await webview.waitForText(PALETTE_OPTION, `Run: ${RESTRICTED_USER_COMMAND}`, 15000);
    await webview.waitForText(PALETTE_OPTION, UNTRUSTED_REASON, 15000);
  } finally {
    await webview.close();
  }

  if (process.platform === "linux") {
    const sidecarPath = path.join(fs.realpathSync(extension.extensionPath), "bin", "vscode-sidecar");
    if (processesRunning(sidecarPath).length === 0) {
      throw new Error(`no running process uses the packaged sidecar ${sidecarPath}`);
    }
  }
  console.log(`${EXTENSION_ID} ${version}: activated in Restricted Mode, sidecar running, repository history shown, highlight worker running, hooked commit refused, user command withheld`);
}
