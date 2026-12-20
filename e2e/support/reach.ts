import { browser } from "@wdio/globals";

/**
 * The controls under `rootSelector` that the user can't fully see, even after scrolling them
 * into view (#1524): each one is scrolled into view (`scrollIntoView`, which scrolls every
 * scrollable ancestor), then compared with the window and with every ancestor that clips its
 * content (`overflow` other than `visible`). A control larger than such a box must fill it in
 * that direction (a list taller than its pane scrolls inside itself); a smaller one must lie
 * inside it. Hidden and zero-size controls are left out (closed sections, visually hidden
 * inputs, background tabs).
 *
 * Each entry names the control (tag, label or text) and the box that cuts it.
 */
export function unreachableControls(rootSelector: string): Promise<string[]> {
  return browser.execute((selector: string) => {
    const root = document.querySelector(selector);
    if (root === null) return [`${selector}: not in the page`];
    const controls = root.querySelectorAll<HTMLElement>(
      [
        "button",
        "input:not([type='hidden'])",
        "select",
        "textarea",
        "a[href]",
        "summary",
        "[role='button']",
        "[role='tab']",
        "[role='checkbox']",
        "[role='switch']",
        "[role='menuitem']",
        "[role='combobox']",
        "[role='separator'][tabindex]",
      ].join(", "),
    );
    const name = (element: Element): string => {
      const label =
        element.getAttribute("aria-label") ??
        element.getAttribute("title") ??
        (element.textContent ?? "").replace(/\s+/g, " ").trim().slice(0, 40);
      return `<${element.tagName.toLowerCase()}> "${label}"`;
    };
    const problems: string[] = [];
    for (const control of controls) {
      if (control.closest("[hidden], [inert], [aria-hidden='true']") !== null) continue;
      const style = getComputedStyle(control);
      if (style.visibility === "hidden" || style.display === "none") continue;
      const before = control.getBoundingClientRect();
      // Visually hidden on purpose (a file input behind its button) or not rendered at all.
      if (before.width <= 2 || before.height <= 2) continue;
      control.scrollIntoView({ block: "nearest", inline: "nearest" });
      const rect = control.getBoundingClientRect();
      const boxes: Array<{ what: string; left: number; top: number; right: number; bottom: number }> = [
        {
          what: "the window",
          left: 0,
          top: 0,
          right: document.documentElement.clientWidth,
          bottom: document.documentElement.clientHeight,
        },
      ];
      for (let ancestor = control.parentElement; ancestor !== null; ancestor = ancestor.parentElement) {
        const ancestorStyle = getComputedStyle(ancestor);
        if (ancestorStyle.overflowX !== "visible" || ancestorStyle.overflowY !== "visible") {
          const box = ancestor.getBoundingClientRect();
          // The content box the overflow is clipped to: inside the borders and scroll bars.
          const left = box.left + ancestor.clientLeft;
          const top = box.top + ancestor.clientTop;
          boxes.push({
            what: name(ancestor),
            left,
            top,
            right: left + ancestor.clientWidth,
            bottom: top + ancestor.clientHeight,
          });
        }
        // A fixed element and a modal dialog (top layer) escape their ancestors' clipping.
        if (ancestorStyle.position === "fixed" || ancestor.matches("dialog:modal")) break;
      }
      for (const box of boxes) {
        const visibleWidth = Math.min(rect.right, box.right) - Math.max(rect.left, box.left);
        const visibleHeight = Math.min(rect.bottom, box.bottom) - Math.max(rect.top, box.top);
        const neededWidth = Math.min(rect.width, box.right - box.left) - 1;
        const neededHeight = Math.min(rect.height, box.bottom - box.top) - 1;
        if (visibleWidth < neededWidth || visibleHeight < neededHeight) {
          problems.push(
            `${name(control)} (${Math.round(rect.width)}x${Math.round(rect.height)} at ` +
              `${Math.round(rect.left)},${Math.round(rect.top)}) is cut by ${box.what}, ` +
              `${Math.round(Math.max(0, visibleWidth))}x${Math.round(Math.max(0, visibleHeight))} visible`,
          );
          break;
        }
      }
    }
    return problems;
  }, rootSelector);
}
