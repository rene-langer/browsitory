import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createFinder, FIND_MATCH_LIMIT, findStatusText, type FindRange } from "../lib/findText";
import { chordsFor, matchesChord } from "../lib/keybindings";
import { useDateFormat } from "../state/useDateFormat";
import { FindBar } from "./FindBar";
import styles from "./FindScope.module.css";
import {
  OPEN_EVENT,
  RegistryContext,
  ResultsContext,
  scopes,
  touch,
  type Registry,
  type Results,
  type StoredDocument,
} from "./findDocument";

function isFindKey(event: KeyboardEvent): boolean {
  return chordsFor("find").some((chord) => matchesChord(event, chord));
}

function documentOrder(a: StoredDocument, b: StoredDocument): number {
  if (a.element === null || b.element === null) return a.element === null ? (b.element === null ? 0 : 1) : -1;
  if (a.element === b.element) return 0;
  return a.element.compareDocumentPosition(b.element) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1;
}

/**
 * A pane with a find bar (#1345): Ctrl/Cmd+F (the "find" shortcut) with the focus in it opens
 * the bar at its top, which searches every view inside that registered a document
 * (`useFindDocument`: a diff, a blame, a file header), the data and not only the rendered rows.
 * Enter / Shift+Enter and F3 / Shift+F3 move between the matches, wrapping around; the view of
 * the current one renders and scrolls to it. Escape or × closes the bar and puts the focus back.
 * The wrapper takes no box (`display: contents`), so the pane's layout stays as it was.
 */
export function FindScope({ children }: { children: ReactNode }) {
  const [root, setRoot] = useState<HTMLDivElement | null>(null);
  const [documents, setDocuments] = useState<ReadonlyMap<string, StoredDocument>>(() => new Map());
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [matchCase, setMatchCase] = useState(false);
  const [currentIndex, setCurrentIndex] = useState(0);
  const [focusRequest, setFocusRequest] = useState(0);
  const dateFormat = useDateFormat();
  const inputRef = useRef<HTMLInputElement>(null);
  // Where the focus goes back to when the bar closes: what had it when the bar opened, else the
  // element in the pane that had it last.
  const returnFocus = useRef<HTMLElement | null>(null);
  const lastFocused = useRef<HTMLElement | null>(null);

  const registry = useMemo<Registry>(
    () => ({
      register: (id, document) => setDocuments((previous) => new Map(previous).set(id, document)),
      unregister: (id) =>
        setDocuments((previous) => {
          if (!previous.has(id)) return previous;
          const next = new Map(previous);
          next.delete(id);
          return next;
        }),
    }),
    [],
  );

  const openBar = useCallback(() => {
    const active = document.activeElement;
    if (!open && active instanceof HTMLElement && root?.contains(active) && active !== inputRef.current) {
      returnFocus.current = active;
    } else if (!open) {
      returnFocus.current = lastFocused.current;
    }
    if (root !== null) touch(root);
    setOpen(true);
    setFocusRequest((n) => n + 1);
  }, [open, root]);

  const closeBar = useCallback(() => {
    setOpen(false);
    const target = returnFocus.current?.isConnected ? returnFocus.current : lastFocused.current;
    if (target?.isConnected) target.focus({ preventScroll: true });
  }, []);

  useEffect(() => {
    if (root === null) return;
    scopes.push(root);
    const remember = (event: FocusEvent) => {
      const target = event.target;
      if (!(target instanceof HTMLElement) || target.closest("[data-find-bar]") !== null) return;
      lastFocused.current = target;
      touch(root);
    };
    root.addEventListener("focusin", remember);
    return () => {
      root.removeEventListener("focusin", remember);
      const index = scopes.indexOf(root);
      if (index >= 0) scopes.splice(index, 1);
    };
  }, [root]);

  useEffect(() => {
    if (root === null) return;
    root.addEventListener(OPEN_EVENT, openBar);
    return () => root.removeEventListener(OPEN_EVENT, openBar);
  }, [root, openBar]);

  useLayoutEffect(() => {
    if (focusRequest === 0) return;
    inputRef.current?.focus();
    inputRef.current?.select();
  }, [focusRequest]);

  const search = useMemo(() => {
    if (!open) return null;
    const ordered = [...documents.entries()].sort(([, a], [, b]) => documentOrder(a, b));
    const find = createFinder(query, matchCase);
    const byDocument = new Map<string, Map<number, FindRange[]>>();
    const all: { id: string; line: number; range: FindRange }[] = [];
    let notLoadedLines = 0;
    let notLoadedFiles = 0;
    let capped = false;
    for (const [id, document] of ordered) {
      notLoadedLines += document.notLoadedLines ?? 0;
      notLoadedFiles += document.notLoadedFiles ?? 0;
      if (find === null || capped) continue;
      const lines = new Map<number, FindRange[]>();
      for (let line = 0; line < document.lines.length && !capped; line++) {
        let ranges = find(document.lines[line]);
        if (ranges.length === 0) continue;
        if (all.length + ranges.length > FIND_MATCH_LIMIT) {
          ranges = ranges.slice(0, FIND_MATCH_LIMIT - all.length);
          capped = true;
        }
        lines.set(line, ranges);
        for (const range of ranges) all.push({ id, line, range });
      }
      if (lines.size > 0) byDocument.set(id, lines);
    }
    return { byDocument, all, notLoadedLines, notLoadedFiles, capped };
  }, [open, documents, query, matchCase]);

  const count = search?.all.length ?? 0;
  const index = count === 0 ? null : Math.min(currentIndex, count - 1);
  const current = index === null ? null : search!.all[index];
  const results = useMemo<Results | null>(
    () => (search === null ? null : { byDocument: search.byDocument, current }),
    [search, current],
  );

  // The current match's view renders it (`reveal`), then it scrolls into view once on screen.
  const currentKey = current === null ? null : `${current.id}\0${current.line}\0${current.range.start}`;
  useEffect(() => {
    if (current === null) return;
    documents.get(current.id)?.revealRef.current?.(current.line);
    let frames = 0;
    let handle = 0;
    const scroll = () => {
      const mark = root?.querySelector<HTMLElement>('mark[data-find="current"]');
      if (mark != null) mark.scrollIntoView?.({ block: "nearest", inline: "nearest" });
      else if (frames++ < 10) handle = requestAnimationFrame(scroll);
    };
    scroll();
    return () => cancelAnimationFrame(handle);
    // Once per match moved to, not on every new document map.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [currentKey]);

  const step = (delta: 1 | -1) => {
    if (count === 0) return;
    setCurrentIndex(((index ?? 0) + delta + count) % count);
  };

  const status = findStatusText({
    query,
    count,
    current: index,
    capped: search?.capped ?? false,
    notLoadedLines: search?.notLoadedLines ?? 0,
    notLoadedFiles: search?.notLoadedFiles ?? 0,
  }, dateFormat);

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.defaultPrevented) return;
    if (isFindKey(event)) {
      event.preventDefault();
      event.stopPropagation();
      openBar();
    } else if (open && event.key === "F3" && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault();
      step(event.shiftKey ? -1 : 1);
    }
  };

  return (
    <RegistryContext.Provider value={registry}>
      <ResultsContext.Provider value={results}>
        <div ref={setRoot} className={styles.scope} data-find-scope="" onKeyDown={handleKeyDown}>
          {open && (
            <FindBar
              inputRef={inputRef}
              query={query}
              matchCase={matchCase}
              status={status}
              hasMatches={count > 0}
              onQueryChange={(next) => {
                setQuery(next);
                setCurrentIndex(0);
              }}
              onToggleMatchCase={() => {
                setMatchCase((previous) => !previous);
                setCurrentIndex(0);
              }}
              onStep={step}
              onClose={closeBar}
            />
          )}
          {children}
        </div>
      </ResultsContext.Provider>
    </RegistryContext.Provider>
  );
}
