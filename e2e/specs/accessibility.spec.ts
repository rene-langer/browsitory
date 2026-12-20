import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { $, expect } from "@wdio/globals";
import { waitForAppReady } from "../support/app";
import { seriousViolations, setTheme } from "../support/axe";
import { clickInPage, waitUntilInPage } from "../support/dom";
import { expandSidebarSection } from "../support/sidebar";

const E2E_REPO_PATH = path.join(os.tmpdir(), "browsitory-e2e-repo");
const FILE = "a11y-change.txt";

// axe-core over the main window and Preferences, in the light and the dark palette (#1458):
// serious and critical violations fail, colour contrast included.
describe("Browsitory accessibility (axe)", () => {
  before(() => {
    fs.writeFileSync(path.join(E2E_REPO_PATH, FILE), "changed\n");
  });

  after(() => {
    fs.rmSync(path.join(E2E_REPO_PATH, FILE), { force: true });
  });

  for (const theme of ["light", "dark"] as const) {
    it(`finds no serious violation in the main window and Preferences (${theme})`, async () => {
      await waitForAppReady();
      await expandSidebarSection("Branches");
      await waitUntilInPage("[data-active-repo='true'] [role='listbox'][aria-label='Unstaged changes'] [role='option']");
      await setTheme(theme);
      expect(await seriousViolations()).toEqual([]);

      await clickInPage("[data-active-repo='true'] [aria-label='Commit history'] [data-commit-id]");
      await $("[data-active-repo='true'] [role='group'][aria-label='Commit files']").waitForExist();
      expect(await seriousViolations()).toEqual([]);

      await clickInPage("button[aria-label='Preferences']");
      await $("dialog[aria-label='Preferences']").waitForExist();
      expect(await seriousViolations()).toEqual([]);
    });
  }
});
