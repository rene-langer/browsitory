import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
} from "react";
import { type DiffHunk, type DiffLine, type DiffLineOrigin } from "../ipc/RepoClient";
import { EMPTY_SELECTION, reduceSelection, type LineSelection, type SelectionAction } from "../lib/lineSelection";
import { useDiffSettingsContext } from "../state/useDiffSettings";
import { useRegisterDiffView } from "../state/useCurrentDiff";
import { Toolbar } from "./primitives/Toolbar";
import { useDiffViewOptions } from "../state/useDiffViewOptions";
import { useAutoSplit } from "../state/useAutoSplit";
import { wordDiff, type Segment } from "../lib/wordDiff";
import { logHighlightError, useHunkTokens } from "../lib/highlight";
import { languageForPath } from "../lib/languageForPath";
import { wrapLines } from "../lib/wordWrap";
import { DiffLineContent } from "./DiffLineContent";
import { DIFF_WINDOW_LINES, collapseReason, diffLineCount, windowHunks } from "../lib/largeDiff";
import { hunkRange } from "../lib/hunkRange";
import { formatNumber } from "../lib/formatNumber";
import { useDateFormat } from "../state/useDateFormat";
import { EMPTY_LINES, useFindDocument } from "./findDocument";
import styles from "./DiffView.module.css";

/** A selectable line's element id, which the diff's `aria-activedescendant` names. */
const lineRowId = (idBase: string, hunkIndex: number, lineIndex: number) => `${idBase}-${hunkIndex}-${lineIndex}`;

/**
 * Pairs up a hunk's Remove/Add lines so word-level diffing and the split view can line them up.
 *
 * A "replace block" is one or more consecutive `Remove` lines immediately followed by one or more
 * consecutive `Add` lines; pair them 1:1 in encounter order (first Remove with first Add, etc.).
 * Leftover lines on either side (an uneven count, or a Remove/Add with no counterpart at all)
 * render unpaired — `pairedWith` is `null`.
 */
function pairReplaceBlocks(lines: DiffLine[]): Array<{ line: DiffLine; pairedWith: DiffLine | null }> {
  const result: Array<{ line: DiffLine; pairedWith: DiffLine | null }> = [];
  let i = 0;
  while (i < lines.length) {
    if (lines[i].origin !== "Remove") {
      result.push({ line: lines[i], pairedWith: null });
      i++;
      continue;
    }
    const removeStart = i;
    while (i < lines.length && lines[i].origin === "Remove") i++;
    const removes = lines.slice(removeStart, i);
    const addStart = i;
    while (i < lines.length && lines[i].origin === "Add") i++;
    const adds = lines.slice(addStart, i);
    const pairCount = Math.min(removes.length, adds.length);
    for (let k = 0; k < pairCount; k++) {
      result.push({ line: removes[k], pairedWith: adds[k] });
    }
    for (let k = pairCount; k < removes.length; k++) result.push({ line: removes[k], pairedWith: null });
    for (let k = 0; k < pairCount; k++) result.push({ line: adds[k], pairedWith: removes[k] });
    for (let k = pairCount; k < adds.length; k++) result.push({ line: adds[k], pairedWith: null });
  }
  return result;
}

/**
 * Word-level segments for every paired Remove/Add line in `hunks`, keyed by the `DiffLine` object
 * itself. Computed once per pair (the old code ran `wordDiff` twice per pair, once from each side)
 * and memoized on the `hunks` array by `DiffView`, so re-renders that don't refetch — toggling
 * split view, moving the active hunk, arming a discard — never redo the LCS work.
 */
function computeWordSegments(hunks: DiffHunk[] | null): Map<DiffLine, Segment[]> {
  const segments = new Map<DiffLine, Segment[]>();
  for (const hunk of hunks ?? []) {
    for (const { line, pairedWith } of pairReplaceBlocks(hunk.lines)) {
      if (pairedWith === null || line.origin !== "Remove") continue;
      const { oldSegments, newSegments } = wordDiff(line.content, pairedWith.content);
      segments.set(line, oldSegments);
      segments.set(pairedWith, newSegments);
    }
  }
  return segments;
}

type SplitRow =
  | { kind: "context"; line: DiffLine }
  | { kind: "pair"; oldLine: DiffLine; newLine: DiffLine }
  | { kind: "old-only"; line: DiffLine }
  | { kind: "new-only"; line: DiffLine };

/**
 * Groups a hunk's lines into rows for the split (side-by-side) layout: a `Context` line becomes
 * its own full-width row, a paired Remove/Add (see `pairReplaceBlocks`) becomes one two-column
 * row, and a leftover unpaired Remove or Add becomes a row with only its own column filled.
 */
function buildSplitRows(lines: DiffLine[]): SplitRow[] {
  const rows: SplitRow[] = [];
  let i = 0;
  while (i < lines.length) {
    if (lines[i].origin === "Context") {
      rows.push({ kind: "context", line: lines[i] });
      i++;
      continue;
    }
    if (lines[i].origin !== "Remove") {
      rows.push({ kind: "new-only", line: lines[i] });
      i++;
      continue;
    }
    const removeStart = i;
    while (i < lines.length && lines[i].origin === "Remove") i++;
    const removes = lines.slice(removeStart, i);
    const addStart = i;
    while (i < lines.length && lines[i].origin === "Add") i++;
    const adds = lines.slice(addStart, i);
    const pairCount = Math.min(removes.length, adds.length);
    for (let k = 0; k < pairCount; k++) {
      rows.push({ kind: "pair", oldLine: removes[k], newLine: adds[k] });
    }
    for (let k = pairCount; k < removes.length; k++) rows.push({ kind: "old-only", line: removes[k] });
    for (let k = pairCount; k < adds.length; k++) rows.push({ kind: "new-only", line: adds[k] });
  }
  return rows;
}

// `expectedLines` is every line's content of the hunk as displayed; the backend refuses the
// action (and the diff refetches) if the hunk no longer reads exactly like that.
type LineCallback = (oldStart: number, newStart: number, lineIndices: number[], expectedLines: string[]) => void;
// A whole-hunk action, with the same `expectedLines` guard (#1494).
type HunkCallback = (oldStart: number, newStart: number, expectedLines: string[]) => void;

const shownLines = (hunk: DiffHunk) => hunk.lines.map((l) => l.content);

/**
 * "Show whole file" (#444), for a parent that fetches the diff itself: `on` is the toggle,
 * `tooLongLines` the line count of a whole-file diff that was too long to show (the parent then
 * shows the normal context instead).
 */
export interface WholeFileToggle {
  on: boolean;
  onToggle: () => void;
  tooLongLines: number | null;
}

/**
 * `hunks === null` means "not loaded yet" (renders a loading placeholder); `[]` is a real,
 * resolved empty diff (binary file, mode-only change, or no changes).
 *
 * Hunk actions are not tab stops: the diff container is one tab stop and handles `[`/`]`
 * (previous/next hunk), `s` (stage or unstage the active hunk) and `d` (discard it: one press, as
 * Undo brings it back and the toast offers Undo, #662).
 * The per-hunk buttons stay clickable but are removed from the tab order.
 *
 * The view options (layout, Wrap lines, whitespace, context, whole file, highlighting) are the
 * pane's: one `DiffOptionsToolbar` per pane sets them for every diff in it (#640). On Auto each
 * diff picks split or unified from its own width (`useAutoSplit`, #1256). Lines wrap as
 * the `wordWrap` setting says (`lib/wordWrap.ts`). `wholeFile` is the file's "Show whole file"
 * state, for the hint shown when the file is too long for it.
 *
 * With line callbacks, Add/Remove lines are selectable (click, shift-click, ctrl/cmd-click, drag,
 * ArrowUp/ArrowDown with optional Shift) within one hunk; `s`/`d` and the hunk header buttons
 * then act on the selected lines instead of the whole hunk. Each hunk's lines are then a
 * listbox whose Add/Remove lines are options, the keyboard cursor its active descendant (#668).
 *
 * Every line tells a screen reader what it is and its number ("Added line 12: …", #668).
 *
 * A diff of a generated file, or longer than `LARGE_DIFF_LINES`, starts collapsed behind "Load
 * diff (N lines)"; a loaded one renders `DIFF_WINDOW_LINES` at a time (#686, `lib/largeDiff.ts`).
 */
/**
 * In place of a diff the backend refused for its size (#1066): its message, and "Load diff
 * anyway" (`useDiffSizeLimit`).
 */
export function DiffTooLarge({ message, onLoadAnyway }: { message: string; onLoadAnyway: () => void }) {
  return (
    <div className={styles.collapsed}>
      <p className={styles.placeholder}>{message}</p>
      <button type="button" onClick={onLoadAnyway}>
        Load diff anyway
      </button>
    </div>
  );
}

/** A button in a hunk's header (`DiffView`'s `hunkActions`). */
export interface HunkHeaderAction {
  label: string;
  /** `shiftKey`: the click held Shift (a commit's hunk then also stages, #536). */
  run: (event: { shiftKey: boolean }) => void;
  disabled?: boolean;
  /** Why it is disabled, or what it does. */
  title?: string;
}


export function DiffView({
  hunks,
  onStageHunk,
  onUnstageHunk,
  onDiscardHunk,
  onStageLines,
  onUnstageLines,
  onDiscardLines,
  onStashLines,
  stashLinesDisabledReason,
  partialActionsDisabled = false,
  path,
  wholeFile,
  hunkActions,
  current = false,
  focusKey,
}: {
  hunks: DiffHunk[] | null;
  onStageHunk?: HunkCallback;
  onUnstageHunk?: HunkCallback;
  onDiscardHunk?: HunkCallback;
  onStageLines?: LineCallback;
  onUnstageLines?: LineCallback;
  onDiscardLines?: LineCallback;
  /** "Stash hunk" / "Stash lines" (#1320): the hunk's changed lines, or the selected ones. */
  onStashLines?: LineCallback;
  /** Why stashing lines can't run for this file: the button shows disabled with it. */
  stashLinesDisabledReason?: string;
  partialActionsDisabled?: boolean;
  path?: string;
  wholeFile?: WholeFileToggle;
  /** Extra buttons in each hunk's header (a commit's Revert hunk / Apply hunk, #448). */
  hunkActions?: (hunk: DiffHunk) => HunkHeaderAction[];
  /**
   * The working tree's current file: the palette's "Wrap lines" and "Show whole file" then act on
   * this diff. Clicking or focusing a diff makes it current too.
   */
  current?: boolean;
  /**
   * A change moves focus into the diff (once its hunks are loaded): the working tree's keys
   * that go to another file from inside the diff, or Enter in its file list.
   */
  focusKey?: number;
}) {
  const [previousHunks, setPreviousHunks] = useState(hunks);
  const [activeIndex, setActiveIndex] = useState(0);
  // The layout is the pane's (#640): its one `DiffOptionsToolbar` sets it for every diff.
  const { layout } = useDiffViewOptions();
  const [selection, setSelection] = useState<LineSelection>(EMPTY_SELECTION);
  // Large and generated diffs (#686): whether this file's collapsed diff was loaded, and how many
  // lines a loaded one renders. Both belong to the file, so another file resets them; a refetch
  // of the same file (after staging a hunk, say) keeps them.
  const [previousPath, setPreviousPath] = useState(path);
  const [opened, setOpened] = useState(false);
  const [shownLimit, setShownLimit] = useState(DIFF_WINDOW_LINES);
  const dragging = useRef<{ hunkIndex: number; line: number } | null>(null);
  const hunkRefs = useRef<Record<number, HTMLDivElement | null>>({});
  const diffRef = useRef<HTMLDivElement | null>(null);
  // The diff element as state too, for Auto to measure (#1256).
  const [diffElement, setDiffElement] = useState<HTMLDivElement | null>(null);
  const diffRefCallback = useCallback((node: HTMLDivElement | null) => {
    diffRef.current = node;
    setDiffElement(node);
  }, []);
  const loadRef = useRef<HTMLButtonElement | null>(null);
  const focusAfterLoad = useRef(false);
  const scrollPending = useRef<number | null>(null);
  const revealCursor = useRef(false);
  const focusedKey = useRef<number | undefined>(undefined);
  const idBase = useId();
  const loaded = hunks !== null;

  // The active hunk and the line selection are indexes into `hunks`, so a new hunk list resets
  // them. Reset-during-render (as `TagPanel` does) rather than an effect, which would cost a
  // second render per refetch.
  if (previousHunks !== hunks) {
    setPreviousHunks(hunks);
    setActiveIndex(0);
    setSelection(EMPTY_SELECTION);
  }
  if (previousPath !== path) {
    setPreviousPath(path);
    setOpened(false);
    setShownLimit(DIFF_WINDOW_LINES);
  }

  const dateFormat = useDateFormat();
  const totalLines = useMemo(() => (hunks === null ? 0 : diffLineCount(hunks)), [hunks]);
  const collapsed = opened ? null : collapseReason(path, totalLines);
  // Where each hunk starts, in lines from the top of the diff.
  const starts = useMemo(() => {
    const out: number[] = [];
    let n = 0;
    for (const hunk of hunks ?? []) {
      out.push(n);
      n += hunk.lines.length;
    }
    return out;
  }, [hunks]);
  // The find bar's text (#1345): every loaded line, whether the window renders it or not; a
  // collapsed diff's lines aren't loaded and only counted.
  const findLines = useMemo(
    () =>
      hunks === null || collapsed !== null
        ? EMPTY_LINES
        : hunks.flatMap((hunk) => hunk.lines.map((line) => line.content.replace(/\r?\n$/, ""))),
    [hunks, collapsed],
  );
  const flatIndex = useMemo(() => {
    const index = new Map<DiffLine, number>();
    for (const hunk of hunks ?? []) for (const line of hunk.lines) index.set(line, index.size);
    return index;
  }, [hunks]);
  const findAt = useFindDocument({
    lines: findLines,
    notLoadedLines: collapsed !== null ? totalLines : 0,
    element: diffElement,
    reveal: (line) =>
      setShownLimit((shown) => Math.max(shown, Math.ceil((line + 1) / DIFF_WINDOW_LINES) * DIFF_WINDOW_LINES)),
  });
  const active = hunks === null || hunks.length === 0 ? 0 : Math.min(activeIndex, hunks.length - 1);
  // The window always holds the active hunk's start and the keyboard cursor: `]` and ArrowDown
  // past its end show more, a window at a time.
  const cursorAt =
    selection.hunkIndex !== null && selection.cursor !== null ? (starts[selection.hunkIndex] ?? 0) + selection.cursor : 0;
  const needed = Math.max((starts[active] ?? 0) + 1, cursorAt + 1);
  const limit = Math.max(shownLimit, Math.ceil(needed / DIFF_WINDOW_LINES) * DIFF_WINDOW_LINES);
  const windowed = useMemo(
    () => (hunks === null || collapsed !== null ? null : windowHunks(hunks, limit)),
    [hunks, collapsed, limit],
  );
  const shownCount = windowed === null ? 0 : diffLineCount(windowed);

  useEffect(() => {
    if (focusKey === undefined || focusKey === focusedKey.current || !loaded) return;
    focusedKey.current = focusKey;
    (diffRef.current ?? loadRef.current)?.focus({ preventScroll: true });
  }, [focusKey, loaded]);
  // Loading a collapsed diff removes its button: focus goes to the diff instead of the page.
  useEffect(() => {
    if (!focusAfterLoad.current || diffRef.current === null) return;
    focusAfterLoad.current = false;
    diffRef.current.focus({ preventScroll: true });
  });
  // `]`/`[` to a hunk the window did not hold yet: scroll once it has rendered.
  useEffect(() => {
    const index = scrollPending.current;
    if (index === null || hunkRefs.current[index] == null) return;
    scrollPending.current = null;
    hunkRefs.current[index]?.scrollIntoView?.({ block: "nearest" });
  });
  const rowId = (hunkIndex: number, lineIndex: number) => lineRowId(idBase, hunkIndex, lineIndex);
  // The arrow keys keep the focus on the diff and prevent its scroll, so the cursor's row is
  // scrolled into view here (#1138): `s` and `d` act on it. Only after a key: a clicked row is in
  // view already.
  useLayoutEffect(() => {
    if (!revealCursor.current || selection.hunkIndex === null || selection.cursor === null) return;
    revealCursor.current = false;
    document.getElementById(lineRowId(idBase, selection.hunkIndex, selection.cursor))?.scrollIntoView?.({ block: "nearest" });
  }, [idBase, selection.hunkIndex, selection.cursor]);
  const wordSegments = useMemo(() => computeWordSegments(windowed), [windowed]);
  const { settings, update } = useDiffSettingsContext();
  const autoSplit = useAutoSplit(diffElement, settings.autoSplitWidth, layout === "auto");
  const split = layout === "split" || (layout === "auto" && autoSplit);
  const tokens = useHunkTokens(
    collapsed === null ? hunks : null,
    path ? languageForPath(path) : null,
    settings.syntaxHighlight,
    logHighlightError,
  );
  const wrapBySetting = useMemo(
    () => wrapLines(settings.wordWrap, { split, path, hunks }),
    [settings.wordWrap, split, path, hunks],
  );
  const wrap = wrapBySetting;
  const wholeFileOn = wholeFile?.on === true;
  // The palette's "Wrap lines" flips what this diff shows, for every diff: it sets the setting.
  const claimCurrent = useRegisterDiffView(
    path ?? null,
    {
      toggleWrap: () => update({ wordWrap: wrap ? "Off" : "On" }),
      toggleWholeFile: wholeFile?.onToggle ?? null,
      wrapped: wrap,
      wholeFile: wholeFileOn,
    },
    current,
  );
  const claimHandlers = { onPointerDownCapture: claimCurrent, onFocusCapture: claimCurrent };

  // A drag ends wherever the button is released, even outside the diff.
  useEffect(() => {
    const endDrag = () => {
      dragging.current = null;
    };
    window.addEventListener("mouseup", endDrag);
    return () => window.removeEventListener("mouseup", endDrag);
  }, []);

  if (hunks === null) {
    return (
      <p role="status" className={styles.placeholder}>
        Loading diff…
      </p>
    );
  }

  const hint = (
    <>
      {partialActionsDisabled && <p className={styles.hint}>Turn off Ignore whitespace to stage partially.</p>}
      {wholeFileOn && wholeFile?.tooLongLines != null && (
        <p className={styles.hint}>
          This file is too long to show whole ({formatNumber(wholeFile.tooLongLines, dateFormat)} lines); showing the
          changes with context instead.
        </p>
      )}
    </>
  );

  // An empty diff still shows its hints: ignoring whitespace can hide every hunk.
  if (hunks.length === 0) {
    return (
      <>
        {hint}
        <p className={styles.placeholder}>No text differences (binary file or mode-only change)</p>
      </>
    );
  }

  if (collapsed !== null || windowed === null) {
    const count = formatNumber(totalLines, dateFormat);
    return (
      <>
        {hint}
        <div className={styles.collapsed} {...claimHandlers}>
          <p className={styles.placeholder}>
            {collapsed === "generated"
              ? "This file looks generated (a lockfile, minified code or a source map), so its diff is collapsed."
              : `This diff is large (${count} lines), so it is collapsed.`}
          </p>
          <button
            ref={loadRef}
            type="button"
            onClick={() => {
              focusAfterLoad.current = true;
              setOpened(true);
            }}
          >
            Load diff ({count} {totalLines === 1 ? "line" : "lines"})
          </button>
        </div>
      </>
    );
  }

  const lineActions =
    !partialActionsDisabled &&
    (onStageLines !== undefined || onUnstageLines !== undefined || onDiscardLines !== undefined || onStashLines !== undefined);
  const hasActions =
    !partialActionsDisabled &&
    (onStageHunk !== undefined || onUnstageHunk !== undefined || onDiscardHunk !== undefined || lineActions);
  const selectedCount = selection.selected.size;
  // Selectable lines are a listbox per hunk (#668): each Add/Remove line an option with its
  // selected state, the keyboard cursor the diff's active descendant.
  const cursorId =
    lineActions && selection.hunkIndex !== null && selection.cursor !== null
      ? rowId(selection.hunkIndex, selection.cursor)
      : undefined;

  const apply = (action: SelectionAction) => {
    setSelection((prev) => reduceSelection(prev, action, hunks));
  };

  const selectedIn = (hunkIndex: number) =>
    selection.hunkIndex === hunkIndex ? [...selection.selected].sort((a, b) => a - b) : [];

  const moveTo = (index: number) => {
    setActiveIndex(index);
    const hunk = hunkRefs.current[index];
    if (hunk == null) scrollPending.current = index;
    else hunk.scrollIntoView?.({ block: "nearest" });
  };

  // Handlers only go on Add/Remove rows, so `shiftClick`/`dragTo` always target a selectable line
  // and the reducer's cursor never lands on a Context line.
  const lineProps = (hunkIndex: number, lineIndex: number) => {
    const base = { "data-hunk-index": hunkIndex, "data-line-index": lineIndex };
    if (!lineActions) return base;
    return {
      ...base,
      id: rowId(hunkIndex, lineIndex),
      role: "option",
      "aria-selected": selection.hunkIndex === hunkIndex && selection.selected.has(lineIndex),
      onMouseDown: (event: MouseEvent<HTMLDivElement>) => {
        if (event.button !== 0) return;
        dragging.current = { hunkIndex, line: lineIndex };
        // A drag ending on another row fires `click` on a common ancestor, not this row, so the
        // hunk must become active here for `s`/`d` to target the dragged lines.
        setActiveIndex(hunkIndex);
        // Anchor a plain-click drag right away; the following `click` re-applies it harmlessly.
        if (!event.shiftKey && !event.ctrlKey && !event.metaKey) apply({ type: "click", hunkIndex, line: lineIndex });
      },
      onMouseEnter: () => {
        if (dragging.current?.hunkIndex === hunkIndex) apply({ type: "dragTo", hunkIndex, line: lineIndex });
      },
      onClick: (event: MouseEvent<HTMLDivElement>) => {
        setActiveIndex(hunkIndex);
        apply(
          event.shiftKey
            ? { type: "shiftClick", hunkIndex, line: lineIndex }
            : event.ctrlKey || event.metaKey
              ? { type: "toggle", hunkIndex, line: lineIndex }
              : { type: "click", hunkIndex, line: lineIndex },
        );
      },
    };
  };
  // A context line in a hunk's listbox: an option that can't be selected, so it is still read.
  const contextProps = lineActions ? { role: "option", "aria-disabled": true } : {};
  // A split row only lays out its two columns; in a listbox it must not hide them.
  const splitRowProps = lineActions ? { role: "none" } : {};

  const lineClass = (hunkIndex: number, lineIndex: number) => {
    if (!lineActions || selection.hunkIndex !== hunkIndex) return "";
    return `${selection.selected.has(lineIndex) ? ` ${styles.lineSelected}` : ""}${selection.cursor === lineIndex ? ` ${styles.lineCursor}` : ""}`;
  };

  // "Stash hunk" / "Stash lines (n)" (#1320): the selected lines, else every changed line.
  const stashAction = (hunk: DiffHunk, lines: number[]) => {
    if (onStashLines === undefined) return undefined;
    const indices = lines.length > 0 ? lines : hunk.lines.flatMap((line, index) => (line.origin === "Context" ? [] : [index]));
    return {
      label: lines.length > 0 ? `Stash lines (${lines.length})` : "Stash hunk",
      disabled: stashLinesDisabledReason !== undefined,
      run: () => onStashLines(hunk.oldStart, hunk.newStart, indices, shownLines(hunk)),
    };
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget || event.ctrlKey || event.metaKey || event.altKey) return;
    const hunk = hunks[active];
    const lines = selectedIn(active);
    // With lines selected, `s`/`d` act on those lines only. A missing line callback means "no
    // such action here", never "fall back to the whole hunk" — that hunk was not what the user
    // picked (and for discard, it may not even be this section's diff side).
    const byLines = lines.length > 0;
    const stageLines = onStageLines ?? onUnstageLines;
    const discard = byLines
      ? onDiscardLines && (() => onDiscardLines(hunk.oldStart, hunk.newStart, lines, shownLines(hunk)))
      : onDiscardHunk && (() => onDiscardHunk(hunk.oldStart, hunk.newStart, shownLines(hunk)));
    const stash = stashAction(hunk, lines);
    let handled = true;
    if (event.key === "]") {
      moveTo(Math.min(active + 1, hunks.length - 1));
      apply({ type: "clear" });
    } else if (event.key === "[") {
      moveTo(Math.max(active - 1, 0));
      apply({ type: "clear" });
    } else if ((event.key === "ArrowDown" || event.key === "ArrowUp") && lineActions) {
      const delta = event.key === "ArrowDown" ? 1 : -1;
      revealCursor.current = true;
      if (selection.hunkIndex !== active) apply({ type: "focusHunk", hunkIndex: active });
      apply(event.shiftKey ? { type: "extend", delta } : { type: "moveCursor", delta });
    } else if (event.key === "s" && byLines) {
      if (stageLines !== undefined) stageLines(hunk.oldStart, hunk.newStart, lines, shownLines(hunk));
      else handled = false;
    } else if (event.key === "s") {
      if (onStageHunk !== undefined) onStageHunk(hunk.oldStart, hunk.newStart, shownLines(hunk));
      else if (onUnstageHunk !== undefined) onUnstageHunk(hunk.oldStart, hunk.newStart, shownLines(hunk));
    } else if (event.key === "d" && discard !== undefined) {
      discard();
    } else if (event.key === "z" && stash !== undefined && !stash.disabled) {
      stash.run();
    } else {
      handled = false;
    }
    if (handled) {
      // The enclosing file list owns j/k/s/arrows for file navigation; hunk keys must not leak to it.
      event.preventDefault();
      event.stopPropagation();
    }
  };

  const content = (line: DiffLine) => (
    <span className={styles.content}>
      <DiffLineContent
        line={line}
        tokens={tokens?.get(line)}
        segments={wordSegments.get(line)}
        showWhitespace={settings.showWhitespace}
        find={findAt(flatIndex.get(line) ?? -1)}
      />
    </span>
  );
  const notShown = totalLines - shownCount;

  return (
    <>
      {hint}
      <div
        ref={diffRefCallback}
        className={wrap ? styles.diff : `${styles.diff} ${styles.nowrap}`}
        data-wrap={wrap}
        {...claimHandlers}
        {...(hasActions
          ? {
              tabIndex: 0,
              role: "group",
              "aria-label": "Diff hunks",
              "aria-keyshortcuts": `[ ] s d${onStashLines === undefined ? "" : " z"} ArrowUp ArrowDown Shift+ArrowUp Shift+ArrowDown`,
              "aria-activedescendant": cursorId,
              onKeyDown: handleKeyDown,
            }
          : opened
            ? { tabIndex: -1 }
            : {})}
      >
        {lineActions && (
          <span role="status" aria-live="polite" className={styles.srOnly}>
            {selectedCount > 0 ? `${selectedCount} ${selectedCount === 1 ? "line" : "lines"} selected` : ""}
          </span>
        )}
        {windowed.map((shownHunk, hunkIndex) => {
          // `shownHunk` is the part of the hunk the window holds; actions act on the whole hunk.
          const hunk = hunks[hunkIndex];
          let oldLine = hunk.oldStart;
          let newLine = hunk.newStart;
          const splitRows = split ? buildSplitRows(shownHunk.lines) : null;
          const indexOf = split ? new Map(shownHunk.lines.map((l, i) => [l, i])) : null;
          const lines = selectedIn(hunkIndex);
          const byLines = lines.length > 0;
          const n = lines.length;
          const { oldStart, newStart } = hunk;
          const stage = byLines
            ? onStageLines && { label: `Stage lines (${n})`, run: () => onStageLines(oldStart, newStart, lines, shownLines(hunk)) }
            : onStageHunk && { label: "Stage hunk", run: () => onStageHunk(oldStart, newStart, shownLines(hunk)) };
          const unstage = byLines
            ? onUnstageLines && { label: `Unstage lines (${n})`, run: () => onUnstageLines(oldStart, newStart, lines, shownLines(hunk)) }
            : onUnstageHunk && { label: "Unstage hunk", run: () => onUnstageHunk(oldStart, newStart, shownLines(hunk)) };
          const discard = byLines
            ? onDiscardLines && { label: `Discard lines (${n})`, run: () => onDiscardLines(oldStart, newStart, lines, shownLines(hunk)) }
            : onDiscardHunk && { label: "Discard hunk", run: () => onDiscardHunk(oldStart, newStart, shownLines(hunk)) };
          const stash = stashAction(hunk, lines);
          // Split-view cells: the line's index in `hunk.lines` (the selection's coordinate space).
          const cell = (line: DiffLine) => indexOf!.get(line)!;
          const range = hunkRange(hunk);
          const listboxProps = lineActions
            ? {
                role: "listbox",
                "aria-multiselectable": true,
                "aria-label": `Lines of hunk ${hunkIndex + 1} of ${hunks.length}`,
              }
            : {};
          return (
            <div
              key={hunkIndex}
              ref={(el) => {
                hunkRefs.current[hunkIndex] = el;
              }}
              className={hasActions && hunkIndex === active ? styles.activeHunk : undefined}
            >
              <div className={styles.hunkHeader}>
                <span className={`${styles.hunkRange} diff-hunk-range`} title={range.title}>
                  {range.label}
                </span>
                {hunkActions !== undefined && (
                  <Toolbar aria-label="Hunk actions">
                    {hunkActions(hunk).map((action) => (
                      <button
                        key={action.label}
                        type="button"
                        disabled={action.disabled}
                        title={action.title}
                        onClick={action.run}
                      >
                        {action.label}
                      </button>
                    ))}
                  </Toolbar>
                )}
                {hasActions && (
                  <Toolbar>
                    {stage && (
                      <button tabIndex={-1} title={`${stage.label} (s)`} onClick={stage.run}>
                        {stage.label}
                      </button>
                    )}
                    {unstage && (
                      <button tabIndex={-1} title={`${unstage.label} (s)`} onClick={unstage.run}>
                        {unstage.label}
                      </button>
                    )}
                    {discard && (
                      <button
                        tabIndex={-1}
                        data-tone="danger"
                        title={`${discard.label} (d). Undo brings it back.`}
                        onClick={discard.run}
                      >
                        {discard.label}
                      </button>
                    )}
                    {stash && (
                      <button
                        tabIndex={-1}
                        disabled={stash.disabled}
                        title={stashLinesDisabledReason ?? `${stash.label} (z). Pop the stash to bring it back.`}
                        onClick={stash.run}
                      >
                        {stash.label}
                      </button>
                    )}
                  </Toolbar>
                )}
              </div>
              {split ? (
                <div className={`${styles.lines} ${styles.splitLines}`} {...listboxProps}>
                  {splitRows!.map((row, rowIndex) => {
                    if (row.kind === "context") {
                      const oldNo = oldLine++;
                      const newNo = newLine++;
                      return (
                        <div
                          key={rowIndex}
                          data-line-number={newNo}
                          {...contextProps}
                          className={`${styles.line} ${styles.lineContext} diff-line diff-line-context`}
                        >
                          <span className={styles.gutter} aria-hidden="true">
                            {oldNo}
                          </span>
                          <span className={styles.gutter} aria-hidden="true">
                            {newNo}
                          </span>
                          <Marker line={row.line} lineNo={newNo} />
                          {content(row.line)}
                        </div>
                      );
                    }
                    if (row.kind === "pair") {
                      const oldNo = oldLine++;
                      const newNo = newLine++;
                      const oldIndex = cell(row.oldLine);
                      const newIndex = cell(row.newLine);
                      return (
                        <div key={rowIndex} className={styles.splitRow} {...splitRowProps}>
                          <div
                            data-diff-column="old"
                            {...lineProps(hunkIndex, oldIndex)}
                            className={`${styles.splitColumn} ${styles.line} ${styles.lineRemove} diff-line diff-line-remove${lineClass(hunkIndex, oldIndex)}`}
                          >
                            <span className={styles.gutter} aria-hidden="true">
                              {oldNo}
                            </span>
                            <Marker line={row.oldLine} lineNo={oldNo} />
                            {content(row.oldLine)}
                          </div>
                          <div
                            data-diff-column="new"
                            data-line-number={newNo}
                            {...lineProps(hunkIndex, newIndex)}
                            className={`${styles.splitColumn} ${styles.line} ${styles.lineAdd} diff-line diff-line-add${lineClass(hunkIndex, newIndex)}`}
                          >
                            <span className={styles.gutter} aria-hidden="true">
                              {newNo}
                            </span>
                            <Marker line={row.newLine} lineNo={newNo} />
                            {content(row.newLine)}
                          </div>
                        </div>
                      );
                    }
                    if (row.kind === "old-only") {
                      const oldNo = oldLine++;
                      const index = cell(row.line);
                      return (
                        <div key={rowIndex} className={styles.splitRow} {...splitRowProps}>
                          <div
                            data-diff-column="old"
                            {...lineProps(hunkIndex, index)}
                            className={`${styles.splitColumn} ${styles.line} ${styles.lineRemove} diff-line diff-line-remove${lineClass(hunkIndex, index)}`}
                          >
                            <span className={styles.gutter} aria-hidden="true">
                              {oldNo}
                            </span>
                            <Marker line={row.line} lineNo={oldNo} />
                            {content(row.line)}
                          </div>
                          <div className={styles.splitColumn} aria-hidden="true" />
                        </div>
                      );
                    }
                    const newNo = newLine++;
                    const index = cell(row.line);
                    return (
                      <div key={rowIndex} className={styles.splitRow} {...splitRowProps}>
                        <div className={styles.splitColumn} aria-hidden="true" />
                        <div
                          data-diff-column="new"
                          data-line-number={newNo}
                          {...lineProps(hunkIndex, index)}
                          className={`${styles.splitColumn} ${styles.line} ${styles.lineAdd} diff-line diff-line-add${lineClass(hunkIndex, index)}`}
                        >
                          <span className={styles.gutter} aria-hidden="true">
                            {newNo}
                          </span>
                          <Marker line={row.line} lineNo={newNo} />
                          {content(row.line)}
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : (
                <pre className={`${styles.lines} ${styles.unifiedLines}`} {...listboxProps}>
                  {shownHunk.lines.map((line, lineIndex) => {
                    const oldNo = line.origin !== "Add" ? oldLine++ : null;
                    const newNo = line.origin !== "Remove" ? newLine++ : null;
                    const selectable = line.origin !== "Context";
                    return (
                      <div
                        key={lineIndex}
                        data-line-number={newNo ?? undefined}
                        {...(selectable ? lineProps(hunkIndex, lineIndex) : contextProps)}
                        className={`${styles.line} ${styles[`line${line.origin}`]} diff-line diff-line-${line.origin.toLowerCase()}${selectable ? lineClass(hunkIndex, lineIndex) : ""}`}
                      >
                        <span className={styles.gutter} aria-hidden="true">
                          {oldNo ?? ""}
                        </span>
                        <span className={styles.gutter} aria-hidden="true">
                          {newNo ?? ""}
                        </span>
                        <Marker line={line} lineNo={(newNo ?? oldNo)!} />
                        {content(line)}
                      </div>
                    );
                  })}
                </pre>
              )}
            </div>
          );
        })}
      </div>
      {notShown > 0 && (
        <div className={styles.more}>
          <span>
            {formatNumber(notShown, dateFormat)} more {notShown === 1 ? "line" : "lines"} not shown.
          </span>
          <button type="button" onClick={() => setShownLimit(limit + DIFF_WINDOW_LINES)}>
            Show {formatNumber(Math.min(DIFF_WINDOW_LINES, notShown), dateFormat)} more
          </button>
          {notShown > DIFF_WINDOW_LINES && (
            <button type="button" onClick={() => setShownLimit(Number.POSITIVE_INFINITY)}>
              Show all
            </button>
          )}
        </div>
      )}
    </>
  );
}

// What a line is, for a screen reader (#668): the +/- marker and the gutters are hidden from it.
const ORIGIN_LABEL: Record<DiffLineOrigin, string> = { Add: "Added", Remove: "Removed", Context: "Unchanged" };
const isEofMarker = (line: DiffLine) => line.origin === "Context" && line.content.includes("\\ No newline at end of file");

/**
 * A line's +/- marker, shown, and what it means, read: "Added line 12: ", "Removed line 7: ",
 * "Unchanged line 3: " (the new side's number; the old side's for a removal). Neither is
 * selectable (`.marker`), so copying lines copies only their text. The "No newline at end of
 * file" marker line says what it is itself.
 */
function Marker({ line, lineNo }: { line: DiffLine; lineNo: number }) {
  return (
    <span className={styles.marker}>
      <span aria-hidden="true">{originPrefix(line.origin)}</span>
      {!isEofMarker(line) && <span className={styles.srOnly}>{`${ORIGIN_LABEL[line.origin]} line ${lineNo}: `}</span>}
    </span>
  );
}

function originPrefix(origin: DiffLineOrigin): string {
  switch (origin) {
    case "Add":
      return "+";
    case "Remove":
      return "-";
    case "Context":
      return " ";
  }
}
