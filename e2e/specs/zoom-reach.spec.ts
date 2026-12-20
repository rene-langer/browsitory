import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { openPalette, waitForAppReady } from "../support/app";
import { clickInPage, waitUntilInPage } from "../support/dom";
import { unreachableControls } from "../support/reach";

// #1524 (WCAG 1.4.4 and 1.4.10): at 200 % zoom in a 1280x800 window, the page is 640x400 CSS
// pixels; every main pane and a representative set of dialogs must still let the user reach
// every control, by scrolling if need be, with none cut off. `unreachableControls` scrolls each
// control into view and reports the ones a window edge or a clipping ancestor still cuts.
// The zoom and the window size go back at the end: every spec file shares this session.

const E2E_REPO_PATH = path.join(os.tmpdir(), "browsitory-e2e-repo");
const FILE = "zoom-reach-change.txt";
const WINDOW = { width: 1280, height: 800 };
const DEFAULT_SIZE = { width: 1200, height: 800 };

/** The page's width in CSS pixels at 100 %, measured once the window has its size. */
let fullWidth = 0;

async function viewportWidth(): Promise<number> {
  return browser.execute(() => window.innerWidth);
}

/** Zooms to `level` % the way the app keeps it (`lib/zoom.ts`) and waits for the page to follow. */
async function zoomTo(level: 100 | 200): Promise<void> {
  // Ctrl+0 resets, Ctrl+= steps up: 100, 110, 125, 150, 175, 200.
  await browser.keys(["Control", "0"]);
  await browser.waitUntil(async () => Math.abs((await viewportWidth()) - fullWidth) <= 4, {
    timeoutMsg: "expected the reset zoom to give the page its full width",
  });
  if (level === 100) return;
  for (let step = 0; step < 5; step++) await browser.keys(["Control", "="]);
  await browser.waitUntil(async () => Math.abs((await viewportWidth()) - fullWidth / 2) <= 4, {
    timeoutMsg: `expected 200 % zoom to halve the page's width (${fullWidth} CSS px)`,
  });
}

async function expectAllReachable(selector: string): Promise<void> {
  expect(await unreachableControls(selector)).toEqual([]);
}

/** Runs the palette command `label`, which opens a dialog, and checks that dialog. */
async function checkDialogFromPalette(label: string): Promise<void> {
  const input = await openPalette();
  await input.setValue(label);
  await browser.keys(["Enter"]);
  await input.waitForDisplayed({ reverse: true });
  await $("dialog[open]").waitForExist();
  const problems = await unreachableControls("dialog[open]");
  expect({ label, problems }).toEqual({ label, problems: [] });
  await browser.keys(["Escape"]);
  await $("dialog[open]").waitForExist({ reverse: true });
}

describe("Browsitory at 200 % zoom in a 1280x800 window (#1524)", () => {
  before(async () => {
    fs.writeFileSync(path.join(E2E_REPO_PATH, FILE), "changed at 200 %\n");
    await browser.setWindowSize(WINDOW.width, WINDOW.height);
    await waitForAppReady();
    await browser.keys(["Control", "0"]);
    await browser.waitUntil(async () => (await viewportWidth()) > 1000, {
      timeoutMsg: "expected the 1280 px window at 100 %",
    });
    fullWidth = await viewportWidth();
  });

  after(async () => {
    await zoomTo(100);
    await browser.setWindowSize(DEFAULT_SIZE.width, DEFAULT_SIZE.height);
    fs.rmSync(path.join(E2E_REPO_PATH, FILE), { force: true });
  });

  beforeEach(async () => {
    await waitForAppReady();
    await zoomTo(200);
  });

  it("reaches every control of the working copy: changes, diff and commit message", async () => {
    await waitUntilInPage("[data-active-repo='true'] [role='listbox'][aria-label='Unstaged changes'] [role='option']");
    await clickInPage("[data-active-repo='true'] [role='listbox'][aria-label='Unstaged changes'] [role='option']", FILE, {
      contains: true,
    });
    await expectAllReachable("body");
  });

  it("reaches every control of a commit's details, files and diff", async () => {
    await clickInPage("[data-active-repo='true'] [aria-label='Commit history'] [data-commit-id]");
    await $("[data-active-repo='true'] [role='group'][aria-label='Commit files']").waitForExist();
    await expectAllReachable("body");
  });

  it("reaches every control of the sidebar, opened as a drawer", async () => {
    await clickInPage("div[aria-label='Repository'] button[aria-label='Sidebar']");
    await browser.waitUntil(
      () =>
        browser.execute(
          () =>
            (document.querySelector('[role="separator"][aria-label="Sidebar width"]')?.previousElementSibling as HTMLElement | null)
              ?.dataset.overlay === "true",
        ),
      { timeoutMsg: "expected the sidebar to open as a drawer" },
    );
    await expectAllReachable("[data-active-repo='true']");
    await browser.keys(["Escape"]);
  });

  it("reaches every control of each Preferences page", async () => {
    await clickInPage("button[aria-label='Preferences']");
    const dialog = "dialog[open][aria-label='Preferences']";
    await $(dialog).waitForExist();
    const tabs = await browser.execute(
      (sel: string) => Array.from(document.querySelectorAll(`${sel} [role='tab']`)).map((tab) => (tab.textContent ?? "").trim()),
      dialog,
    );
    expect(tabs.length).toBeGreaterThan(3);
    for (const tab of tabs) {
      await clickInPage(`${dialog} [role='tab']`, tab);
      await waitUntilInPage(`${dialog} [role='tab'][aria-selected='true']`, tab);
      const problems = await unreachableControls(dialog);
      expect({ tab, problems }).toEqual({ tab, problems: [] });
    }
    await clickInPage(`${dialog} button`, "Close");
    await $(dialog).waitForExist({ reverse: true });
  });

  it("reaches every control of the command palette", async () => {
    await openPalette();
    await expectAllReachable("dialog[open]");
    await browser.keys(["Escape"]);
  });

  for (const command of [
    "Show keyboard shortcuts",
    "Show operation log",
    "Stash…",
    "Create tag at HEAD…",
    "Add submodule…",
    "Clone repository…",
    "Third-party licences",
  ]) {
    it(`reaches every control of the dialog "${command}" opens`, async () => {
      await checkDialogFromPalette(command);
    });
  }
});
