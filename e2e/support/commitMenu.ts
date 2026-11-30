import { browser } from "@wdio/globals";

/**
 * One poll of `chooseFromCommitMenu`, run inside the page (it uses nothing from this module): if
 * an open menu shows `label` available, clicks it and returns `true`; otherwise opens the menu
 * on the row of `commitId` (again, if a refresh closed it) and returns `false`.
 *
 * The menu marks an unavailable item `aria-disabled` (#355), and a click on it does nothing.
 * Right after an action, its items stay unavailable until the action and its refresh are done
 * ("Another action is in progress."): a poll that clicked one then would wait for an action
 * that never started (#1269).
 */
export function pickFromCommitMenuInPage(commitId: string, label: string): boolean {
  const item = Array.from(document.querySelectorAll<HTMLButtonElement>('[role="menu"] button')).find(
    (button) =>
      !button.disabled &&
      button.getAttribute("aria-disabled") !== "true" &&
      (button.textContent ?? "").trim() === label,
  );
  if (item !== undefined) {
    item.click();
    return true;
  }
  document
    .querySelector(`li[data-commit-id="${commitId}"]`)
    ?.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 50, clientY: 50 }));
  return false;
}

/**
 * Picks `label` from the context menu of `commitId`'s row in the commit graph.
 *
 * A command run from the app lands before the graph refreshes, and a refresh closes an open
 * menu. A click on an item of a menu that a refresh already closed does nothing (#182). Seeing
 * the new commit's row doesn't prove the graph has settled either. So each poll, inside the
 * page: if the menu shows `label`, click it (found and clicked in one step, so nothing can close
 * the menu in between); otherwise open the menu on the row (again, if a refresh closed it).
 */
export async function chooseFromCommitMenu(commitId: string, label: string): Promise<void> {
  await browser.waitUntil(() => browser.execute(pickFromCommitMenuInPage, commitId, label), {
    timeoutMsg: `could not pick "${label}" from the menu of commit ${commitId}`,
  });
}
