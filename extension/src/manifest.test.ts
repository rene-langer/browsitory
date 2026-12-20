import { readFileSync } from "node:fs";
import * as path from "node:path";
import { describe, expect, it } from "vitest";

interface Manifest {
  activationEvents: string[];
  capabilities?: {
    untrustedWorkspaces?: { supported: boolean | "limited"; description?: string; restrictedConfigurations?: string[] };
    virtualWorkspaces?: boolean | { supported: boolean | "limited"; description?: string };
  };
  contributes: {
    commands: Array<{ command: string; title: string }>;
    keybindings: Array<{ command: string; key: string; mac?: string; when?: string }>;
    menus: Record<string, Array<{ command: string; when?: string; group?: string }>>;
    configuration: { properties: Record<string, { type: string; default: unknown }> };
  };
}

const manifest = JSON.parse(readFileSync(path.join(__dirname, "..", "package.json"), "utf8")) as Manifest;

describe("extension/package.json's integration points (#759)", () => {
  it("binds Browsitory: Open to Ctrl+K Ctrl+G (Cmd+K Cmd+G on macOS)", () => {
    expect(manifest.contributes.keybindings).toContainEqual({
      command: "browsitory.open",
      key: "ctrl+k ctrl+g",
      mac: "cmd+k cmd+g",
      // Inside the panel, Ctrl/Cmd+K is the app's own command palette (#679).
      when: "!browsitory.webviewFocused",
    });
  });

  it("offers Show Commit in Browsitory on the Timeline's commits only", () => {
    expect(manifest.contributes.commands).toContainEqual({ command: "browsitory.showCommit", title: "Show Commit in Browsitory" });
    expect(manifest.contributes.menus["timeline/item/context"]).toEqual([
      {
        command: "browsitory.showCommit",
        when: "timelineItem =~ /git:(file|folder|workspace):commit\\b/ && !listMultiSelection",
        group: "browsitory@1",
      },
    ]);
    expect(manifest.contributes.menus["commandPalette"]).toContainEqual({ command: "browsitory.showCommit", when: "false" });
  });

  // #1134: `when` clauses are evaluated in the window, where a file of a remote window (WSL,
  // SSH, Dev Containers) has the scheme `vscode-remote`; the extension host gets it as `file:`.
  it("offers its Explorer, editor and command palette entries on files of local and remote windows", () => {
    const clauses = Object.values(manifest.contributes.menus)
      .flat()
      .map((entry) => entry.when ?? "")
      .filter((when) => when.includes("resourceScheme"));
    expect(clauses.length).toBeGreaterThanOrEqual(7);
    for (const when of clauses) {
      const match = /resourceScheme =~ \/(.+?)\/(?:\s|$)/.exec(when);
      expect(match, `${when} doesn't match resourceScheme against a pattern`).not.toBeNull();
      const scheme = new RegExp(match![1]!);
      expect(["file", "vscode-remote"].filter((name) => scheme.test(name)), when).toEqual(["file", "vscode-remote"]);
      expect(["untitled", "browsitory-file", "git", "vscode-remote-x", "xfile"].filter((name) => scheme.test(name)), when).toEqual([]);
    }
  });

  // #1322: wherever the file history is offered, with the same `when` clause.
  it("offers Show Blame in Browsitory beside Show File History in every menu", () => {
    expect(manifest.contributes.commands).toContainEqual({ command: "browsitory.showBlame", title: "Show Blame in Browsitory" });
    const menus = manifest.contributes.menus;
    const withHistory = Object.keys(menus).filter((name) =>
      menus[name]!.some((entry) => entry.command === "browsitory.showFileHistory"),
    );
    expect(withHistory.sort()).toEqual([
      "commandPalette",
      "editor/context",
      "editor/title/context",
      "explorer/context",
      "scm/resourceState/context",
    ]);
    for (const name of withHistory) {
      const history = menus[name]!.find((entry) => entry.command === "browsitory.showFileHistory")!;
      const blame = menus[name]!.find((entry) => entry.command === "browsitory.showBlame");
      expect(blame, name).toBeDefined();
      expect(blame!.when, name).toBe(history.when);
      // In the menu's Browsitory group, after the history entries.
      expect(blame!.group?.split("@")[0], name).toBe(history.group?.split("@")[0]);
    }
    expect(Object.keys(menus).filter((name) => menus[name]!.some((entry) => entry.command === "browsitory.showBlame")).sort()).toEqual(
      withHistory.sort(),
    );
  });

  // #1353: a folder's history from the Explorer; a change's history, blame and diff from Source
  // Control. Both need the resource they are invoked on, so the Command Palette leaves them out.
  it("offers Show Folder History on Explorer folders and Show Changes on Source Control changes", () => {
    const menus = manifest.contributes.menus;
    expect(manifest.contributes.commands).toContainEqual({
      command: "browsitory.showFolderHistory",
      title: "Show Folder History in Browsitory",
    });
    expect(manifest.contributes.commands).toContainEqual({ command: "browsitory.showChanges", title: "Show Changes in Browsitory" });
    expect(menus["explorer/context"]).toContainEqual({
      command: "browsitory.showFolderHistory",
      when: "explorerResourceIsFolder && resourceScheme =~ /^(file|vscode-remote)$/",
      group: "browsitory@2",
    });
    expect(menus["scm/resourceState/context"]).toEqual([
      { command: "browsitory.showChanges", when: "scmProvider == git", group: "browsitory@1" },
      { command: "browsitory.showFileHistory", when: "scmProvider == git", group: "browsitory@2" },
      { command: "browsitory.showBlame", when: "scmProvider == git", group: "browsitory@3" },
    ]);
    expect(menus["commandPalette"]).toContainEqual({ command: "browsitory.showFolderHistory", when: "false" });
    expect(menus["commandPalette"]).toContainEqual({ command: "browsitory.showChanges", when: "false" });
  });

  it("starts after VSCode does, for the status bar button, which a setting hides", () => {
    expect(manifest.activationEvents).toContain("onStartupFinished");
    expect(manifest.contributes.configuration.properties["browsitory.statusBar.enabled"]).toMatchObject({
      type: "boolean",
      default: true,
    });
  });

  it("has a setting that leaves the Git extension's commit hovers alone (#781)", () => {
    expect(manifest.contributes.configuration.properties["browsitory.gitHover.enabled"]).toMatchObject({
      type: "boolean",
      default: true,
    });
  });

  // #1469: without the declaration VSCode disables the extension in Restricted Mode. It runs
  // there with user commands withheld (#896); its two settings run nothing, so neither is
  // restricted.
  it("runs in Restricted Mode with limited support, saying what it withholds", () => {
    const untrusted = manifest.capabilities?.untrustedWorkspaces;
    expect(untrusted?.supported).toBe("limited");
    expect(untrusted?.description).toMatch(/commands/i);
    expect(untrusted?.restrictedConfigurations ?? []).toEqual([]);
  });

  // #1469: a virtual workspace (Remote Repositories, vscode-vfs:) has no files on disk for the
  // sidecar's libgit2.
  it("doesn't run in virtual workspaces", () => {
    const virtual = manifest.capabilities?.virtualWorkspaces;
    expect(virtual).toEqual({ supported: false, description: expect.stringMatching(/file system/) });
  });
});
