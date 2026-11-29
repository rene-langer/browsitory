import { useRef, useState, type FocusEvent, type KeyboardEvent } from "react";
import { isMenuKey, rectAnchor } from "../lib/menuKeys";

/** A tree's rows in the DOM: each carries its node's key as `data-tree-key`. */
export const TREE_ITEM = '[role="treeitem"]';

/** One row of a tree, shown now: what the keys do with it, and its rows when it is open. */
export type TreeKeyNode<N> = {
  key: string;
  /** Its accessible name, and what typeahead matches. */
  label: string;
  parent: string | null;
  /** A folder's open state; `undefined` for a row that doesn't open. */
  expanded?: boolean;
  toggle?: () => void;
  /** Enter and Space on a row that doesn't open. */
  activate?: () => void;
  /** The Menu key or Shift+F10 on the row; without it the row has no menu. */
  openMenu?: (anchor: { x: number; y: number }) => void;
  children: N[];
};

/** Whether an event happened on this row itself, not on a row nested in its group. */
export function ownTreeEvent(event: { target: EventTarget; currentTarget: EventTarget }): boolean {
  return event.target instanceof Element && event.target.closest(TREE_ITEM) === event.currentTarget;
}

/** The part of a row that is drawn as its line: a folder's header row, else the row itself. */
export function treeRowLine(element: HTMLElement): HTMLElement {
  return element.querySelector<HTMLElement>(":scope > [data-tree-line]") ?? element;
}

/**
 * The keyboard of a WAI-ARIA tree (the APG tree view pattern, #143, #1240), for a tree built as
 * `roots` on each render: one Tab stop (roving `tabIndex` over the rows shown: the row focused
 * last while it is shown, else the first), ↑/↓ and Home/End between the rows shown, → opens a
 * folder or goes to its first row, ← closes it or goes to its folder, Enter or Space toggles a
 * folder or activates a row, a letter goes to the next row starting with it, and the Menu key
 * or Shift+F10 opens the row's menu. The rows shown are one list per render, which both the
 * keys and the caller's rendering read, so they can't disagree.
 *
 * Spread `treeProps` on the `role="tree"` element; give each row `role="treeitem"`,
 * `data-tree-key={node.key}` and `tabIndex={tabIndex(node.key)}`.
 */
export function useTreeKeyboard<N extends TreeKeyNode<N>>(roots: readonly N[]) {
  // The row that holds the tree's Tab stop: the one focused last.
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const treeRef = useRef<HTMLUListElement>(null);

  // The rows shown, in order: what the arrow keys, Home/End and typeahead move through.
  const shown: N[] = [];
  const collect = (nodes: readonly N[]) => {
    for (const node of nodes) {
      shown.push(node);
      collect(node.children);
    }
  };
  collect(roots);
  const tabStop =
    activeKey !== null && shown.some((node) => node.key === activeKey) ? activeKey : (shown[0]?.key ?? null);

  function focusRow(key: string | undefined) {
    if (key === undefined) return;
    const rows = treeRef.current?.querySelectorAll<HTMLElement>(TREE_ITEM) ?? [];
    for (const row of rows) {
      if (row.dataset.treeKey === key) {
        row.focus();
        return;
      }
    }
  }

  function onFocus(event: FocusEvent<HTMLUListElement>) {
    const row = (event.target as Element).closest<HTMLElement>(TREE_ITEM);
    const key = row?.dataset.treeKey;
    if (key !== undefined) setActiveKey(key);
  }

  function onKeyDown(event: KeyboardEvent<HTMLUListElement>) {
    const target = event.target as HTMLElement;
    // A text field keeps its keys.
    if (target.closest("input, textarea, select") !== null) return;
    const row = target.closest<HTMLElement>(TREE_ITEM);
    if (row === null) return;
    const index = shown.findIndex((node) => node.key === row.dataset.treeKey);
    if (index === -1) return;
    const node = shown[index];
    if (isMenuKey(event)) {
      if (node.openMenu === undefined) return;
      event.preventDefault();
      node.openMenu(rectAnchor(treeRowLine(row)));
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        focusRow(shown[Math.min(index + 1, shown.length - 1)]?.key);
        return;
      case "ArrowUp":
        event.preventDefault();
        focusRow(shown[Math.max(index - 1, 0)]?.key);
        return;
      case "Home":
        event.preventDefault();
        focusRow(shown[0]?.key);
        return;
      case "End":
        event.preventDefault();
        focusRow(shown[shown.length - 1]?.key);
        return;
      case "ArrowRight":
        event.preventDefault();
        if (node.expanded === false) node.toggle?.();
        else if (node.expanded === true && shown[index + 1]?.parent === node.key) focusRow(shown[index + 1].key);
        return;
      case "ArrowLeft":
        event.preventDefault();
        if (node.expanded === true) node.toggle?.();
        else if (node.parent !== null) focusRow(node.parent);
        return;
      case "Enter":
      case " ":
        // On a button inside the row (a "…" focused again after its menu closed, a Retry) the
        // key is the button's.
        if (target !== row) return;
        event.preventDefault();
        if (node.expanded !== undefined) node.toggle?.();
        else node.activate?.();
        return;
      default:
        if (/^[\p{L}\p{N}]$/u.test(event.key)) {
          const needle = event.key.toLowerCase();
          for (let step = 1; step < shown.length; step += 1) {
            const candidate = shown[(index + step) % shown.length];
            if (candidate.label.toLowerCase().startsWith(needle)) {
              event.preventDefault();
              focusRow(candidate.key);
              return;
            }
          }
        }
    }
  }

  return {
    shown,
    tabIndex: (key: string) => (key === tabStop ? 0 : -1),
    treeProps: { ref: treeRef, onKeyDown, onFocus },
  };
}
