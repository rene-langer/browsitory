import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { expect } from "@wdio/globals";
import { waitForAppReady } from "../support/app";
import { chooseFromCommitMenu } from "../support/commitMenu";
import { gitIn } from "../support/git";

// User-defined commands (#893–#896): a command defined in the app's settings, set for the commit
// menu, runs as a program with `${commit}` as one argument and writes it to a file. The command
// is a shell script run without a shell in between (`sh -c '…' sh ${commit} <file>`), so it is
// skipped on Windows.
const E2E_REPO_PATH = path.join(os.tmpdir(), "browsitory-e2e-repo");
const CONFIG_FILE = path.join(os.tmpdir(), "browsitory-e2e-config", "config.toml");
const OUTPUT = path.join(os.tmpdir(), "browsitory-e2e-user-command.txt");
const NAME = "E2E write commit";
const git = gitIn(E2E_REPO_PATH);

const COMMAND_TABLE = `
[[user_commands]]
id = "e2e-write-commit"
name = "${NAME}"
command_line = "sh -c 'printf %s \\"$1\\" > \\"$2\\"' sh \${commit} ${OUTPUT}"
targets = ["commit"]
show_output = false
refresh = false
`;

describe("Browsitory user commands", () => {
  let original = "";

  before(function () {
    if (process.platform === "win32") this.skip();
    original = fs.readFileSync(CONFIG_FILE, "utf8");
    // Arrays of tables go last in the file, as the app writes them; an empty list it leaves out
    // (#967), so the table can simply be appended.
    fs.writeFileSync(CONFIG_FILE, `${original.trimEnd()}\n${COMMAND_TABLE}`);
    fs.rmSync(OUTPUT, { force: true });
  });

  after(() => {
    if (process.platform === "win32") return;
    fs.writeFileSync(CONFIG_FILE, original);
    fs.rmSync(OUTPUT, { force: true });
  });

  it("runs a command from the commit menu with the commit as its argument", async () => {
    const head = git("rev-parse", "HEAD").trim();
    // The workspace loads the commands when it mounts: reload so it reads the new table.
    await browser.refresh();
    await waitForAppReady();
    try {
      await chooseFromCommitMenu(head, NAME);
    } catch (error) {
      // What the page showed instead: the open menu's items and whether the commit's row exists.
      const seen = await browser.execute(
        (id: string) => ({
          row: document.querySelector(`li[data-commit-id="${id}"]`) !== null,
          rows: Array.from(document.querySelectorAll("li[data-commit-id]"))
            .slice(0, 3)
            .map((row) => row.getAttribute("data-commit-id")),
          tab: document.querySelector('[role="tab"][aria-selected="true"]')?.getAttribute("title") ?? null,
          active: document.querySelector('[data-active-repo="true"]')?.textContent?.slice(0, 200) ?? null,
          menu: Array.from(document.querySelectorAll('[role="menu"] button')).map((b) => b.textContent),
        }),
        head,
      );
      const config = fs.readFileSync(CONFIG_FILE, "utf8");
      throw new Error(`${String(error)}; page: ${JSON.stringify(seen)}; config has the command: ${config.includes(NAME)}`);
    }
    await browser.waitUntil(() => fs.existsSync(OUTPUT) && fs.readFileSync(OUTPUT, "utf8") === head, {
      timeoutMsg: `the command did not write ${head} to ${OUTPUT}`,
    });
    expect(fs.readFileSync(OUTPUT, "utf8")).toBe(head);
  });
});
