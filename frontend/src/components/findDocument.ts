import { createContext, useCallback, useContext, useEffect, useId, useLayoutEffect, useRef } from "react";
import type { FindRange } from "../lib/findText";

/**
 * What one view gives the find bar to search (#1345): its lines' text as the view shows them,
 * whether loaded or not. Lines not loaded aren't searched; the bar names them.
 */
export interface FindDocument {
  lines: readonly string[];
  /** Lines of a collapsed diff. */
  notLoadedLines?: number;
  /** Files whose text isn't loaded (collapsed, still loading, too large to load). */
  notLoadedFiles?: number;
  /** Orders the documents as the pane shows them; `null` sorts last. */
  element: Element | null;
  /** Makes line `line` render (a window, a virtualised list), for the bar to scroll to it. */
  reveal?: (line: number) => void;
}

export interface StoredDocument extends FindDocument {
  revealRef: { current: ((line: number) => void) | undefined };
}

export interface Registry {
  register(id: string, document: StoredDocument): void;
  unregister(id: string): void;
}

/** One line's matches as a view highlights them. */
export interface LineFind {
  ranges: readonly FindRange[];
  /** The bar's current match, when it is on this line. */
  current: FindRange | null;
}

export interface Results {
  byDocument: ReadonlyMap<string, ReadonlyMap<number, FindRange[]>>;
  current: { id: string; line: number; range: FindRange } | null;
}

export const RegistryContext = createContext<Registry | null>(null);
export const ResultsContext = createContext<Results | null>(null);

/** No lines: a view with nothing to search, one identity for every render. */
export const EMPTY_LINES: readonly string[] = [];

/**
 * A view's part in the pane's find bar: registers `document` with the `FindScope` around it
 * (none: nothing to do) and says which of its lines match. `lines` must keep its identity while
 * the text is the same, or the bar searches again on every render.
 */
export function useFindDocument({ lines, notLoadedLines = 0, notLoadedFiles = 0, element, reveal }: FindDocument) {
  const registry = useContext(RegistryContext);
  const results = useContext(ResultsContext);
  const id = useId();
  const revealRef = useRef(reveal);
  useEffect(() => {
    revealRef.current = reveal;
  });
  useLayoutEffect(() => {
    registry?.register(id, { lines, notLoadedLines, notLoadedFiles, element, revealRef });
  }, [registry, id, lines, notLoadedLines, notLoadedFiles, element]);
  useLayoutEffect(() => {
    if (registry === null) return;
    return () => registry.unregister(id);
  }, [registry, id]);
  const matches = results?.byDocument.get(id);
  const current = results?.current?.id === id ? results.current : null;
  return useCallback(
    (line: number): LineFind | undefined => {
      const ranges = matches?.get(line);
      if (ranges === undefined) return undefined;
      return { ranges, current: current?.line === line ? current.range : null };
    },
    [matches, current],
  );
}

export const OPEN_EVENT = "browsitory-find-open";

// The mounted scopes, the one used last at the end: the palette's "Find in diff" opens it.
export const scopes: HTMLElement[] = [];

function shown(element: HTMLElement): boolean {
  return element.isConnected && element.closest('[data-active-repo="false"]') === null;
}

export function touch(element: HTMLElement) {
  const index = scopes.indexOf(element);
  if (index >= 0) scopes.splice(index, 1);
  scopes.push(element);
}

/** Opens the find bar of the pane holding `target`; `false` when no pane with one holds it. */
export function openFindAt(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const scope = target.closest<HTMLElement>("[data-find-scope]");
  if (scope === null) return false;
  scope.dispatchEvent(new CustomEvent(OPEN_EVENT));
  return true;
}

/** A pane that can show the find bar is on screen (the palette's "Find in diff"). */
export function hasFindScope(): boolean {
  return scopes.some(shown);
}

/** Opens the find bar of the pane used last; `false` when none is on screen. */
export function openFind(): boolean {
  const scope = [...scopes].reverse().find(shown);
  if (scope === undefined) return false;
  scope.dispatchEvent(new CustomEvent(OPEN_EVENT));
  return true;
}
