import { createContext, useCallback, useContext, useMemo, useState } from "react";

/**
 * How diffs lay out their lines: one column (`unified`), old and new side by side (`split`), or
 * `auto` (#1256): split while a diff is at least the `autoSplitWidth` diff setting wide, unified
 * below it (`useAutoSplit`). A picked Split or Unified applies whatever the width.
 */
export type DiffViewLayout = "unified" | "split" | "auto";

/**
 * The diff options that apply to every diff on screen but aren't diff settings (#640): the layout
 * and "Show whole file". The pane's one `DiffOptionsToolbar` sets them; each `DiffView` and file
 * section reads them. They persist in `localStorage`, per viewer, like the pane widths; the rest
 * of the toolbar persists in the diff settings.
 */
export interface DiffViewOptions {
  layout: DiffViewLayout;
  setLayout(layout: DiffViewLayout): void;
  wholeFile: boolean;
  toggleWholeFile(): void;
}

const LAYOUT_KEY = "diff.layout";
// Where the Split | Unified choice was kept before Auto existed: `"true"` for Split.
const LEGACY_SPLIT_KEY = "diff.split";
const WHOLE_FILE_KEY = "diff.wholeFile";

// Storage can be missing or throw (a blocked or private context): the options then last as long
// as the provider does.
function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function save(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Not persisted; the in-memory value still applies.
  }
}

function loadLayout(): DiffViewLayout {
  const layout = read(LAYOUT_KEY);
  if (layout === "unified" || layout === "split" || layout === "auto") return layout;
  return read(LEGACY_SPLIT_KEY) === "true" ? "split" : "unified";
}

export const DiffViewOptionsContext = createContext<DiffViewOptions | null>(null);

/** A fresh set of options, loaded from storage; `DiffViewOptionsProvider` shares one. */
export function useOwnOptions(): DiffViewOptions {
  const [layout, setLayoutState] = useState(loadLayout);
  const [wholeFile, setWholeFile] = useState(() => read(WHOLE_FILE_KEY) === "true");
  const setLayout = useCallback((next: DiffViewLayout) => {
    setLayoutState(next);
    save(LAYOUT_KEY, next);
  }, []);
  const toggleWholeFile = useCallback(() => {
    setWholeFile((prev) => {
      save(WHOLE_FILE_KEY, String(!prev));
      return !prev;
    });
  }, []);
  return useMemo(() => ({ layout, setLayout, wholeFile, toggleWholeFile }), [layout, setLayout, wholeFile, toggleWholeFile]);
}

/** The shared options; outside any provider, this component's own (not shared, not reset). */
export function useDiffViewOptions(): DiffViewOptions {
  const shared = useContext(DiffViewOptionsContext);
  const own = useOwnOptions();
  return shared ?? own;
}
