import { afterEach, describe, expect, it } from "vitest";
import { DEFAULT_ZOOM, ZOOM_LEVELS, nextZoom, readZoom, writeZoom } from "./zoom";
import { matchShortcut, shortcutLabel } from "./keybindings";
import { isRebindable } from "./keymap";
import { shortcutGroups } from "./shortcuts";

afterEach(() => {
  writeZoom(DEFAULT_ZOOM);
  localStorage.clear();
});

// #1459: the desktop window's zoom, a per-machine preference kept like the other view choices.
describe("zoom levels", () => {
  it("run from 50 % to 300 %, past the 200 % text size WCAG 1.4.4 asks for", () => {
    expect(ZOOM_LEVELS).toEqual([50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300]);
    expect(DEFAULT_ZOOM).toBe(100);
  });

  it("step to the next level either way and stop at the ends", () => {
    expect(nextZoom(100, 1)).toBe(110);
    expect(nextZoom(100, -1)).toBe(90);
    expect(nextZoom(175, 1)).toBe(200);
    expect(nextZoom(300, 1)).toBe(300);
    expect(nextZoom(50, -1)).toBe(50);
  });

  it("step from a value between levels to the next level in that direction", () => {
    expect(nextZoom(105, 1)).toBe(110);
    expect(nextZoom(105, -1)).toBe(100);
  });

  it("is kept on this computer, and an unknown stored value reads as 100 %", () => {
    expect(readZoom()).toBe(100);
    writeZoom(150);
    expect(readZoom()).toBe(150);
    expect(localStorage.getItem("zoom")).toBe("150");
    localStorage.setItem("zoom", "999");
    expect(readZoom()).toBe(100);
    localStorage.setItem("zoom", "large");
    expect(readZoom()).toBe(100);
  });
});

describe("zoom shortcuts", () => {
  const press = (key: string, modifiers: Partial<KeyboardEvent> = {}) =>
    matchShortcut({ key, code: "", altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, ...modifiers }, false)?.id;

  it("are Ctrl+= (or Ctrl++ with Shift or the keypad), Ctrl+- and Ctrl+0", () => {
    expect(press("=", { ctrlKey: true })).toBe("zoom-in");
    expect(press("+", { ctrlKey: true, shiftKey: true })).toBe("zoom-in");
    expect(press("+", { ctrlKey: true })).toBe("zoom-in");
    expect(press("-", { ctrlKey: true })).toBe("zoom-out");
    expect(press("0", { ctrlKey: true, code: "Digit0" })).toBe("zoom-reset");
    expect(press("=")).toBeUndefined();
    expect(press("-")).toBeUndefined();
  });

  it("use Cmd on Apple platforms", () => {
    const apple = (key: string) =>
      matchShortcut({ key, code: "", altKey: false, ctrlKey: false, metaKey: true, shiftKey: false }, true)?.id;
    expect(apple("=")).toBe("zoom-in");
    expect(apple("-")).toBe("zoom-out");
    expect(apple("0")).toBe("zoom-reset");
    expect(shortcutLabel("zoom-in", true)).toBe("⌘= / ⌘+");
  });

  it("can be given other keys", () => {
    expect(isRebindable("zoom-in")).toBe(true);
    expect(isRebindable("zoom-out")).toBe(true);
    expect(isRebindable("zoom-reset")).toBe(true);
  });

  it("are listed in the desktop app's shortcut sheet, not in VSCode's, whose own zoom applies", () => {
    const global = (vscode: boolean) =>
      shortcutGroups(false, vscode)
        .find((group) => group.title === "Global")!
        .shortcuts.filter((entry) => entry.description.toLowerCase().includes("zoom"));
    expect(global(false)).toEqual([
      { keys: "Ctrl+= / Ctrl++", description: "Zoom in" },
      { keys: "Ctrl+-", description: "Zoom out" },
      { keys: "Ctrl+0", description: "Reset zoom" },
    ]);
    expect(global(true)).toEqual([]);
  });
});
