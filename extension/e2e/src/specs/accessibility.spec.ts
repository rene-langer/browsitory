import fs from "node:fs";
import path from "node:path";
import * as vscode from "vscode";
import { connectToWebview } from "../support/webviewPage";

// axe-core over the extension's main view and Preferences in VSCode's own theme (#1458): serious
// and critical violations fail, colour contrast included.
describe("Browsitory VSCode extension accessibility (axe)", () => {
  const FILE = "vscode-a11y.txt";
  let cwd = "";

  before(() => {
    const workspaceFolder = vscode.workspace.workspaceFolders?.[0];
    if (!workspaceFolder) throw new Error("no workspace folder open");
    cwd = workspaceFolder.uri.fsPath;
  });

  after(async () => {
    // Later specs share the fixture repository: leave no stray file behind.
    fs.rmSync(path.join(cwd, FILE), { force: true });
    await vscode.commands.executeCommand("workbench.action.closeAllEditors");
  });

  it("finds no serious violation in the main view and Preferences", async function () {
    this.timeout(120000);
    fs.writeFileSync(path.join(cwd, FILE), "changed\n");
    await vscode.commands.executeCommand("workbench.action.closeAllEditors");
    await vscode.commands.executeCommand("browsitory.open");
    const cdpPort = process.env["BROWSITORY_VSCODE_E2E_CDP_PORT"];
    if (!cdpPort) throw new Error("BROWSITORY_VSCODE_E2E_CDP_PORT not set");
    const webview = await connectToWebview(`http://127.0.0.1:${cdpPort}`);
    try {
      await webview.waitForText("span", `${FILE} (New)`, 15000);
      const main = await webview.axeViolations();
      if (main.length > 0) throw new Error(`main view:\n${main.join("\n")}`);

      await webview.clickBySelector('button[aria-label="Preferences"]');
      await webview.waitForSelector('dialog[aria-label="Preferences"]', 15000);
      const preferences = await webview.axeViolations();
      if (preferences.length > 0) throw new Error(`Preferences:\n${preferences.join("\n")}`);
    } finally {
      await webview.close();
    }
  });
});
