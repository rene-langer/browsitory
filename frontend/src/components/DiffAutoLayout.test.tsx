import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useState, type ReactNode } from "react";
import { DEFAULT_DIFF_SETTINGS, type DiffHunk, type DiffSettings } from "../ipc/RepoClient";
import { DiffSettingsContext } from "../state/useDiffSettings";
import { DiffViewOptionsProvider } from "../state/DiffViewOptionsProvider";
import { DiffOptionsToolbar } from "./DiffOptionsToolbar";
import { DiffView } from "./DiffView";

// #1256: besides Unified and Split, the diff layout can be Auto: split while the diff is at least
// the `autoSplitWidth` setting wide, unified below it, with some slack so it doesn't flicker at
// the threshold.

const hunks: DiffHunk[] = [
  {
    oldStart: 1,
    oldLines: 1,
    newStart: 1,
    newLines: 1,
    lines: [
      { origin: "Remove", content: "old" },
      { origin: "Add", content: "new" },
    ],
  },
];

function Settings({ initial = {}, children }: { initial?: Partial<DiffSettings>; children: ReactNode }) {
  const [settings, setSettings] = useState<DiffSettings>({ ...DEFAULT_DIFF_SETTINGS, ...initial });
  return (
    <DiffSettingsContext.Provider
      value={{
        settings,
        update: (partial) => setSettings((prev) => ({ ...prev, ...partial })),
        error: null,
        dismissError: () => {},
      }}
    >
      {children}
    </DiffSettingsContext.Provider>
  );
}

function Pane({ initial }: { initial?: Partial<DiffSettings> }) {
  return (
    <Settings initial={initial}>
      <DiffViewOptionsProvider>
        <DiffOptionsToolbar />
        <DiffView hunks={hunks} path="a.txt" />
        <DiffView hunks={hunks} path="b.txt" />
      </DiffViewOptionsProvider>
    </Settings>
  );
}

interface FakeObserver {
  callback: ResizeObserverCallback;
  elements: Set<Element>;
}

let observers: FakeObserver[] = [];

beforeEach(() => {
  localStorage.clear();
  observers = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private readonly observer: FakeObserver;
      constructor(callback: ResizeObserverCallback) {
        this.observer = { callback, elements: new Set() };
        observers.push(this.observer);
      }
      observe(element: Element) {
        this.observer.elements.add(element);
      }
      unobserve(element: Element) {
        this.observer.elements.delete(element);
      }
      disconnect() {
        this.observer.elements.clear();
      }
    },
  );
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

/** Every observed element becomes `width` pixels wide. */
function resize(width: number) {
  act(() => {
    for (const { callback, elements } of observers) {
      if (elements.size === 0) continue;
      const entries = [...elements].map((target) => ({ target, contentRect: { width } }) as unknown as ResizeObserverEntry);
      callback(entries, {} as ResizeObserver);
    }
  });
}

const splitDiffs = () => document.querySelectorAll('[data-diff-column="old"]').length;
const button = (name: string) => screen.getByRole("button", { name });

describe("the diff layout choice (#1256)", () => {
  it("offers Unified, Split and Auto as one choice, and keeps Auto across a remount", () => {
    const { unmount } = render(<Pane />);
    expect(button("Unified view")).toHaveAttribute("aria-pressed", "true");
    expect(button("Auto view")).toHaveAttribute("aria-pressed", "false");

    fireEvent.click(button("Auto view"));
    expect(button("Auto view")).toHaveAttribute("aria-pressed", "true");
    expect(button("Unified view")).toHaveAttribute("aria-pressed", "false");
    expect(button("Split view")).toHaveAttribute("aria-pressed", "false");
    expect(localStorage.getItem("diff.layout")).toBe("auto");
    unmount();

    render(<Pane />);
    expect(button("Auto view")).toHaveAttribute("aria-pressed", "true");
  });

  it("keeps a Split choice made before Auto existed", () => {
    localStorage.setItem("diff.split", "true");
    render(<Pane />);
    expect(button("Split view")).toHaveAttribute("aria-pressed", "true");
    expect(splitDiffs()).toBe(2);
  });

  it("names the setting's width in Auto's tooltip", () => {
    render(<Pane initial={{ autoSplitWidth: 1400 }} />);
    expect(button("Auto view").getAttribute("title")).toContain("1400 px");
  });
});

describe("Auto (#1256)", () => {
  it("shows split while a diff is at least the setting's width, unified below it, with slack", () => {
    render(<Pane initial={{ autoSplitWidth: 1000 }} />);
    fireEvent.click(button("Auto view"));

    resize(1200);
    expect(splitDiffs()).toBe(2);
    resize(1000);
    expect(splitDiffs()).toBe(2);
    // Just below the threshold the layout stays: a scrollbar coming and going can't flip it.
    resize(980);
    expect(splitDiffs()).toBe(2);
    resize(930);
    expect(splitDiffs()).toBe(0);
    resize(990);
    expect(splitDiffs()).toBe(0);
    resize(1000);
    expect(splitDiffs()).toBe(2);
  });

  it("uses 1000 px when the setting is the default", () => {
    render(<Pane />);
    fireEvent.click(button("Auto view"));
    resize(1100);
    expect(splitDiffs()).toBe(2);
    resize(800);
    expect(splitDiffs()).toBe(0);
  });

  it("follows a changed width setting", () => {
    render(<Pane initial={{ autoSplitWidth: 1400 }} />);
    fireEvent.click(button("Auto view"));
    resize(1200);
    expect(splitDiffs()).toBe(0);
    resize(1500);
    expect(splitDiffs()).toBe(2);
  });

  it("leaves the choice to the user once Split or Unified is picked", () => {
    render(<Pane initial={{ autoSplitWidth: 1000 }} />);
    fireEvent.click(button("Split view"));
    resize(300);
    expect(splitDiffs()).toBe(2);
    fireEvent.click(button("Unified view"));
    resize(3000);
    expect(splitDiffs()).toBe(0);
  });

  it("keeps the layout of a diff that has no width (a hidden tab)", () => {
    render(<Pane initial={{ autoSplitWidth: 1000 }} />);
    fireEvent.click(button("Auto view"));
    resize(1200);
    resize(0);
    expect(splitDiffs()).toBe(2);
  });

  it("decides from the diff's width when it first shows, before any resize", () => {
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
      width: 1200,
      height: 100,
      x: 0,
      y: 0,
      top: 0,
      left: 0,
      right: 1200,
      bottom: 100,
      toJSON: () => ({}),
    });
    localStorage.setItem("diff.layout", "auto");
    render(<Pane initial={{ autoSplitWidth: 1000 }} />);
    expect(button("Auto view")).toHaveAttribute("aria-pressed", "true");
    expect(splitDiffs()).toBe(2);
  });
});
