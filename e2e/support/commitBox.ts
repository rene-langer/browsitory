import { browser } from "@wdio/globals";
import { withFailureDiagnostics } from "./diagnostics";
import { clickInPage, setValueInPage } from "./dom";
import { UI_TIMEOUT } from "./timeouts";

// The commit box, driven inside the page (#556, #1241). An element handle taken with `$()` can
// point at a message field React has since replaced: a message set through it never reaches
// the Commit button, which stays disabled, and a value read through it is the old field's.

export const COMMIT_MESSAGE = "textarea[placeholder='Commit message']";
const COMMIT_BUTTON = 'button[data-action="commit"]';

/**
 * Types `message` and presses Commit. The field is looked up again inside the page, not taken
 * from an earlier handle (#556, as #810 in `blame-viewer.spec.ts`). On failure, the commit
 * box's state and a screenshot named `name` say which side it was.
 */
export async function commitFromBox(name: string, message: string): Promise<void> {
  await withFailureDiagnostics(name, async () => {
    await setValueInPage(COMMIT_MESSAGE, message);
    await clickInPage(COMMIT_BUTTON);
  });
}

/**
 * Presses Commit with the message the box already holds (a merge's), once it passes
 * `accept`; `wanted` describes it for the failure message.
 */
export async function commitPrefilledFromBox(
  name: string,
  accept: (message: string) => boolean,
  wanted: string,
): Promise<void> {
  await withFailureDiagnostics(name, async () => {
    await waitForCommitMessage(accept, wanted);
    await clickInPage(COMMIT_BUTTON);
  });
}

/**
 * The value of the shown commit message field, read inside the page; `null` while none is
 * shown. A hidden tab's workspace (#642) can hold another one.
 */
export async function commitMessageInPage(): Promise<string | null> {
  return browser.execute((sel: string) => {
    const field = Array.from(document.querySelectorAll(sel)).find(
      (element): element is HTMLTextAreaElement =>
        element instanceof HTMLTextAreaElement && element.getClientRects().length > 0,
    );
    return field === undefined ? null : field.value;
  }, COMMIT_MESSAGE);
}

/** Waits until the shown commit message passes `accept`; `wanted` describes it. */
export async function waitForCommitMessage(
  accept: (message: string) => boolean,
  wanted: string,
  { timeout = UI_TIMEOUT }: { timeout?: number } = {},
): Promise<void> {
  let last: string | null = null;
  try {
    await browser.waitUntil(
      async () => {
        last = await commitMessageInPage();
        return last !== null && accept(last);
      },
      { timeout },
    );
  } catch (error) {
    throw new Error(`the commit message never became ${wanted} (last: ${JSON.stringify(last)})`, { cause: error });
  }
}
