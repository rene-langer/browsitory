import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { expect } from "@wdio/globals";
import { appIdle } from "../support/app";
import { chooseFromCommitMenu } from "../support/commitMenu";
import { clickInPage, setValueInPage, waitUntilGoneInPage, waitUntilInPage } from "../support/dom";
import { gitIn } from "../support/git";
import { SLOW_UI_TIMEOUT } from "../support/timeouts";

const E2E_REPO_PATH = path.join(os.tmpdir(), "browsitory-e2e-repo");
const git = gitIn(E2E_REPO_PATH);

async function clickButton(label: string) {
  const item = await $(`button*=${label}`);
  await item.waitForExist();
  await browser.execute((el) => (el as HTMLElement).click(), item);
}

describe("Browsitory history rewrite", () => {
  let baseBranch = "";
  let startTip = "";
  let sourceCommit = "";

  before(() => {
    baseBranch = git("rev-parse", "--abbrev-ref", "HEAD");
    git("checkout", "-b", "e2e-pick-source");
    fs.writeFileSync(path.join(E2E_REPO_PATH, "picked.txt"), "picked\n");
    git("add", "picked.txt");
    git("commit", "-m", "e2e: commit to cherry-pick");
    sourceCommit = git("rev-parse", "HEAD");
    git("checkout", baseBranch);
    startTip = git("rev-parse", "HEAD");
  });

  it("cherry-picks a commit, reverts it, then resets hard back", async () => {
    await chooseFromCommitMenu(sourceCommit, `Cherry-pick onto ${baseBranch}`);
    // Wait on the commit, not the file: checkout writes picked.txt before the commit lands.
    await browser.waitUntil(() => git("log", "-1", "--format=%s") === "e2e: commit to cherry-pick");
    expect(fs.existsSync(path.join(E2E_REPO_PATH, "picked.txt"))).toBe(true);

    // The picked copy is HEAD now. (Picked in the same second as the original, it has the same
    // id, as nothing in the commit differs.)
    await chooseFromCommitMenu(git("rev-parse", "HEAD"), `Revert (new commit on ${baseBranch})`);
    await browser.waitUntil(
      () => git("log", "-1", "--format=%s") === 'Revert "e2e: commit to cherry-pick"',
    );
    expect(fs.existsSync(path.join(E2E_REPO_PATH, "picked.txt"))).toBe(false);

    await chooseFromCommitMenu(startTip, `Reset ${baseBranch} to here…`);
    const hard = await $("input[type=radio][value=hard]");
    await hard.waitForExist();
    await browser.execute((el) => (el as HTMLElement).click(), hard);
    await clickButton("Reset");
    await clickButton("Reset hard");
    // Idle too: the next suite's `before` commits with git (#1518).
    await browser.waitUntil(async () => git("rev-parse", "HEAD") === startTip && (await appIdle()));
  });
});

// One-click history edits from the commit menu (#442): each runs as a one-step rebase.
describe("Browsitory one-click history edits", () => {
  const commitFile = (file: string, content: string, message: string) => {
    fs.writeFileSync(path.join(E2E_REPO_PATH, file), content);
    git("add", file);
    git("commit", "-m", message);
  };
  // The newest commit with exactly this subject (ids change with every edit).
  const idOf = (subject: string) =>
    git("log", "--format=%H%x09%s", "-50")
      .split("\n")
      .map((line) => line.split("\t"))
      .find(([, s]) => s === subject)![0];
  const subjects = (count: number) => git("log", "--format=%s", `-${count}`).split("\n");
  // The message names the history when the wait gave up. (Built in `timeoutMsg`, it would name
  // the history when the wait started, mid-rebase, which once read as a lost commit, #783.)
  // The app idle too: the history reads as expected once a rebase's last step lands on the
  // detached HEAD, before the rebase moves the branch there (#1518).
  const waitForSubjects = async (expected: string[]) => {
    try {
      await browser.waitUntil(
        async () => JSON.stringify(subjects(expected.length)) === JSON.stringify(expected) && (await appIdle()),
        { timeout: SLOW_UI_TIMEOUT },
      );
    } catch {
      throw new Error(
        `history never became ${JSON.stringify(expected)} with the app idle; it is ${JSON.stringify(subjects(expected.length))}`,
      );
    }
  };

  before(() => {
    commitFile("edit-1.txt", "1\n", "e2e: edit one");
    commitFile("edit-2.txt", "2\n", "e2e: edit two");
    commitFile("edit-3.txt", "3\n", "e2e: edit three");
    commitFile("edit-4.txt", "4\n", "e2e: edit four");
  });

  it("rewords an older commit, squashes one into its parent, moves one up and drops one", async () => {
    await browser.refresh();

    await chooseFromCommitMenu(idOf("e2e: edit two"), "Reword…");
    const field = await $("dialog[aria-label^='Reword commit'] textarea");
    await field.waitForExist();
    await browser.waitUntil(async () => (await field.getValue()).startsWith("e2e: edit two"));
    // Not `setValue`: the field starts with the old message, and a render between its clear
    // and the typing put that back, so the commit got both messages run together (#783).
    await setValueInPage("dialog[aria-label^='Reword commit'] textarea", "e2e: edit two reworded");
    await clickInPage("dialog[aria-label^='Reword commit'] button", "Reword");
    await waitForSubjects(["e2e: edit four", "e2e: edit three", "e2e: edit two reworded", "e2e: edit one"]);

    await chooseFromCommitMenu(idOf("e2e: edit three"), "Squash with parent");
    await waitForSubjects(["e2e: edit four", "e2e: edit two reworded", "e2e: edit one"]);
    expect(git("log", "-1", "--format=%B", idOf("e2e: edit two reworded"))).toBe(
      "e2e: edit two reworded\n\ne2e: edit three",
    );
    expect(fs.existsSync(path.join(E2E_REPO_PATH, "edit-3.txt"))).toBe(true);

    await chooseFromCommitMenu(idOf("e2e: edit two reworded"), "Move up");
    await waitForSubjects(["e2e: edit two reworded", "e2e: edit four", "e2e: edit one"]);

    await chooseFromCommitMenu(idOf("e2e: edit four"), "Drop");
    await waitForSubjects(["e2e: edit two reworded", "e2e: edit one"]);
    expect(fs.existsSync(path.join(E2E_REPO_PATH, "edit-4.txt"))).toBe(false);
    expect(git("status", "--porcelain", "--untracked-files=no")).toBe("");
  });

  // Edit an older commit (#882, #885): the stop has the commit's changes staged on its parent;
  // a changed file staged there goes into the commit, and Continue replays the rest.
  it("edits an older commit's file and continues: the history keeps the edit", async () => {
    commitFile("edit-older.txt", "first\n", "e2e: edit older");
    commitFile("edit-newer.txt", "newer\n", "e2e: edit newer");
    await browser.refresh();

    await chooseFromCommitMenu(idOf("e2e: edit older"), "Edit commit…");
    await waitUntilInPage("[role='status'][aria-label='Operation status']", "Editing ", {
      contains: true,
      timeout: SLOW_UI_TIMEOUT,
    });
    fs.writeFileSync(path.join(E2E_REPO_PATH, "edit-older.txt"), "first, edited\n");
    git("add", "edit-older.txt");
    // Edit commit…'s Continue is named after the edit (#994).
    await clickInPage("[role='status'][aria-label='Operation status'] button", "Finish editing");

    await browser.waitUntil(() => git("rev-parse", "--abbrev-ref", "HEAD") !== "HEAD", {
      timeout: SLOW_UI_TIMEOUT,
      timeoutMsg: "the edit never finished: HEAD is still detached",
    });
    await waitForSubjects(["e2e: edit newer", "e2e: edit older"]);
    expect(git("show", `${idOf("e2e: edit older")}:edit-older.txt`)).toBe("first, edited");
    expect(git("show", "HEAD:edit-newer.txt")).toBe("newer");
    expect(git("status", "--porcelain", "--untracked-files=no")).toBe("");
  });

  it("pauses a move that conflicts, and Abort puts the branch back", async () => {
    commitFile("edit-move.txt", "one\n", "e2e: move base");
    commitFile("edit-move.txt", "two\n", "e2e: move first");
    commitFile("edit-move.txt", "three\n", "e2e: move second");
    const tipBefore = git("rev-parse", "HEAD");
    await browser.refresh();

    // "second" changes the line "first" wrote: replayed before it, it conflicts. The status
    // strip alone shows the paused rebase and its Abort (#995); nothing is resolved, so Abort
    // asks nothing (#979).
    await chooseFromCommitMenu(idOf("e2e: move second"), "Move down");
    await waitUntilInPage("[role='status'][aria-label='Operation status']", "Rebasing ", {
      contains: true,
      timeout: SLOW_UI_TIMEOUT,
    });
    await waitUntilInPage("span", "edit-move.txt (Conflicted)", { contains: true });

    await clickInPage("[role='status'][aria-label='Operation status'] button", "Abort rebase");
    await waitUntilGoneInPage("[role='status'][aria-label='Operation status']");
    await browser.waitUntil(async () => git("rev-parse", "HEAD") === tipBefore && (await appIdle()));
    expect(git("rev-parse", "--abbrev-ref", "HEAD")).not.toBe("HEAD");
    expect(fs.readFileSync(path.join(E2E_REPO_PATH, "edit-move.txt"), "utf8")).toBe("three\n");
  });
});
