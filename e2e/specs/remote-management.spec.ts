import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { expect } from "@wdio/globals";
import { clickInPage } from "../support/dom";
import { ADD_REMOTE_NAME_INPUT, expandSidebarSection, sidebarRemoteFolder } from "../support/sidebar";
import { git } from "../support/git";

const E2E_REPO_PATH = path.join(os.tmpdir(), "browsitory-e2e-repo");
const BARE_REMOTE_PATH = path.join(os.tmpdir(), "browsitory-e2e-remote.git");
// Not "origin": the fixture repo is a clone and already has that remote, so adding it would fail
// and the test would go on with the fixture's remote (#394).
const REMOTE = "e2e-managed-remote";

describe("Browsitory remote management", () => {
  before(() => {
    git(E2E_REPO_PATH, "add", "README.md");
    git(E2E_REPO_PATH, "commit", "--allow-empty", "-m", "e2e: seed remote management branch");
    fs.rmSync(BARE_REMOTE_PATH, { recursive: true, force: true });
    git(os.tmpdir(), "init", "--bare", BARE_REMOTE_PATH);
  });

  after(() => {
    fs.rmSync(BARE_REMOTE_PATH, { recursive: true, force: true });
  });

  it("clears affected upstreams when removing a remote", async () => {
    // Remotes now live inside the unified "Branches" tree (`BranchTree.tsx`), not their own
    // "Remotes" section — it defaults closed; expand it before its Add button exists.
    await expandSidebarSection("Branches");

    // Adding a remote is reached via the tree's "Add" toolbar button (opens a context menu with
    // "New branch…"/"Add remote…"), not a standalone "Add remote" toggle.
    const addButton = await $('[aria-label="Add"]');
    await addButton.waitForExist();
    await addButton.click();
    await (await $("button=Add remote…")).click();

    const remoteNameInput = await $(ADD_REMOTE_NAME_INPUT);
    await remoteNameInput.waitForExist();
    const addRemoteButton = await (await $("form[aria-label='Add remote']")).$("button=Add remote");
    await addRemoteButton.waitForEnabled();
    await remoteNameInput.setValue(REMOTE);
    const fetchUrlInput = await $("[data-testid='add-remote-fetch-url']");
    await fetchUrlInput.setValue(BARE_REMOTE_PATH);
    await addRemoteButton.click();

    // The new remote renders as its own folder header in the tree.
    const remoteFolderHeader = await $(sidebarRemoteFolder(REMOTE));
    await remoteFolderHeader.waitForExist();

    // Setting upstream is a context-menu action on the *current* local branch (its row carries
    // the " (current)" suffix, and the row itself is the interactive element — a `role="treeitem"`
    // `<li>` of the branch tree, see `BranchTreeView.tsx`).
    const currentBranchButton = await $('//li[@role="treeitem" and contains(@aria-label, \' (current)\')]');
    await currentBranchButton.waitForExist();
    await browser.execute((el) => {
      el.dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 50, clientY: 50 }),
      );
    }, currentBranchButton);
    // Add remote is optimistic: the folder header above shows up at once, while the request and
    // its refresh still run, and until they finish every branch action is disabled ("Another
    // action is in progress."). A click on the still-disabled "Set upstream…" did nothing, so the
    // dialog never opened (#862). `clickInPage` clicks the item once it is enabled.
    await clickInPage("[role='menu'] button", "Set upstream…");

    const upstreamDialog = await $("dialog[aria-label^='Set upstream for']");
    await upstreamDialog.waitForExist();
    const upstreamRemote = await upstreamDialog.$("select");
    await upstreamRemote.selectByAttribute("value", REMOTE);
    const upstreamBranch = await upstreamDialog.$("input");
    await upstreamBranch.setValue("main");
    await (await upstreamDialog.$("button=Set upstream")).click();

    // The current branch's name says what it tracks in its tooltip ("main\nTracks origin/main",
    // #1025): the name is the element whose `title` starts with the branch's name and that
    // holds the " (current)" suffix.
    const currentBranchTitle = () =>
      browser.execute(() => {
        const names = document.querySelectorAll<HTMLElement>(
          "[data-active-repo='true'] li[role='treeitem'] span[title]",
        );
        return Array.from(names).find((name) => name.textContent?.endsWith(" (current)") === true)?.title ?? "";
      });

    // `onSetUpstream` is an async IPC round-trip; without waiting for `state.upstream` to
    // actually reflect it, the immediate remove-remote click below can race ahead of the
    // mutation (observed as an intermittent failure under load: `requestRemove` reads a stale
    // `remoteUpstreams[REMOTE]` and skips the "clear upstreams" confirmation entirely, so the
    // confirmation `<dialog>` never appears).
    await browser.waitUntil(
      async () => (await currentBranchTitle()).includes(`Tracks ${REMOTE}/main`),
      { timeoutMsg: "expected the upstream to be set before removing its remote" },
    );

    // Removing a remote is now a context-menu item ("Remove remote…") on the remote's folder
    // header, not a standalone "Remove <name>" icon button.
    await browser.execute((el) => {
      el.dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 50, clientY: 50 }),
      );
    }, remoteFolderHeader);
    await (await $("button=Remove remote…")).click();
    const blockingDialog = await $(`dialog[aria-label='Remove remote ${REMOTE}']`);
    await blockingDialog.waitForExist();
    expect(await blockingDialog.getText()).toContain("clears the upstream of");
    await (await blockingDialog.$("button=Remove remote")).click();
    await browser.waitUntil(
      async () => !(await currentBranchTitle()).includes("Tracks "),
      { timeoutMsg: "expected removing the remote to clear its upstream" },
    );

    await browser.waitUntil(
      () => !git(E2E_REPO_PATH, "remote").split("\n").includes(REMOTE),
      { timeoutMsg: `expected ${REMOTE} to be removed after confirmation` },
    );
  });
});
