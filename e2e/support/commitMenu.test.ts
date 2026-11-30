import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { pickFromCommitMenuInPage } from "./commitMenu";

// Unit test of the commit-menu poll (`commitMenu.ts`), run with `pnpm test:support` against a
// stand-in for the page: the menu items and the commit row, recording clicks and menu openings.

interface FakeButton {
  textContent: string;
  disabled: boolean;
  attributes: Record<string, string>;
  getAttribute(name: string): string | null;
  click(): void;
  clicks: number;
}

function button(text: string, attributes: Record<string, string> = {}, disabled = false): FakeButton {
  return {
    textContent: text,
    disabled,
    attributes,
    getAttribute(name) {
      return this.attributes[name] ?? null;
    },
    click() {
      this.clicks += 1;
    },
    clicks: 0,
  };
}

/** A page whose open menu holds `items` and whose graph has a row for commit `rowId`. */
function page(items: FakeButton[], rowId: string) {
  const opened: string[] = [];
  const row = {
    dispatchEvent(event: { type: string }) {
      opened.push(event.type);
      return true;
    },
  };
  Object.assign(globalThis, {
    document: {
      querySelectorAll: (selector: string) => (selector === '[role="menu"] button' ? items : []),
      querySelector: (selector: string) => (selector === `li[data-commit-id="${rowId}"]` ? row : null),
    },
    MouseEvent: class {
      constructor(readonly type: string) {}
    },
  });
  return { opened };
}

afterEach(() => {
  Reflect.deleteProperty(globalThis, "document");
  Reflect.deleteProperty(globalThis, "MouseEvent");
});

test("an enabled item with the label is clicked", () => {
  const revert = button("Revert (new commit on master)");
  const { opened } = page([button("Cherry-pick onto master"), revert], "abc");

  assert.equal(pickFromCommitMenuInPage("abc", "Revert (new commit on master)"), true);

  assert.equal(revert.clicks, 1);
  assert.deepEqual(opened, []);
});

test("without the item, the poll opens the commit's menu", () => {
  const { opened } = page([], "abc");

  assert.equal(pickFromCommitMenuInPage("abc", "Revert (new commit on master)"), false);

  assert.deepEqual(opened, ["contextmenu"]);
});

// The menu marks an unavailable item `aria-disabled` (#355), not `disabled`, and a click on it
// does nothing: while the cherry-pick before it was still refreshing ("Another action is in
// progress."), the spec clicked Revert, counted it as picked and waited 10 s for a revert
// that never started (#1269).
test("an item marked aria-disabled is not clicked, and the poll goes on", () => {
  const revert = button("Revert (new commit on master)", { "aria-disabled": "true" });
  page([revert], "abc");

  assert.equal(pickFromCommitMenuInPage("abc", "Revert (new commit on master)"), false);

  assert.equal(revert.clicks, 0);
});
