// Runs inside the VSCode that `runVsixSmoke.ts` starts, with the packaged extension installed.
// Not a Mocha suite: one linear check that throws on the first failure. The window is in
// Restricted Mode (#1469, see runVsixSmoke.ts).
import fs from "node:fs";
import path from "node:path";
import * as vscode from "vscode";
import { RESTRICTED_USER_COMMAND } from "../support/restrictedMode";
import { connectToWebview } from "../support/webviewPage";

const EXTENSION_ID = "browsitory.browsitory";
const UNTRUSTED_REASON = "Your commands don't run in an untrusted workspace.";
const PALETTE_INPUT = '[data-command-palette] input[role="combobox"]';
const PALETTE_OPTION = '[data-command-palette] [role="option"]';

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
  console.log(`${EXTENSION_ID} ${version}: activated in Restricted Mode, sidecar running, repository history shown, highlight worker running, user command withheld`);
}
