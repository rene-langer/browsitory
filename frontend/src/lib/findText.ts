import type { DateFormat } from "../ipc/RepoClient";
import type { DateStyle } from "./formatDate";
import { formatNumber } from "./formatNumber";

/** A match in one line of text: `[start, end)` in UTF-16 code units, as the line's string. */
export interface FindRange {
  start: number;
  end: number;
}

/** Past this many matches the find bar stops counting (#1345): a one-letter query in a huge diff. */
export const FIND_MATCH_LIMIT = 10_000;

const SPECIAL = /[.*+?^${}()|[\]\\]/g;

/**
 * A function giving every match of `query` in a text, left to right, not overlapping; `null` for
 * an empty query. The query is literal text; without `matchCase` letters match in either case
 * (Unicode simple case folding, which keeps the offsets: the `u` flag's `i`).
 */
export function createFinder(query: string, matchCase: boolean): ((text: string) => FindRange[]) | null {
  if (query === "") return null;
  const pattern = new RegExp(query.replace(SPECIAL, "\\$&"), matchCase ? "gu" : "giu");
  return (text) => {
    const ranges: FindRange[] = [];
    for (const match of text.matchAll(pattern)) {
      ranges.push({ start: match.index, end: match.index + match[0].length });
    }
    return ranges;
  };
}

/** Every match of `query` in `text` (`createFinder`). */
export function findInText(text: string, query: string, matchCase: boolean): FindRange[] {
  return createFinder(query, matchCase)?.(text) ?? [];
}

export interface FindStatus {
  query: string;
  count: number;
  /** The current match's index; `null` without one. */
  current: number | null;
  /** More matches than `count` exist (`FIND_MATCH_LIMIT`). */
  capped: boolean;
  /** Lines of a collapsed diff, which aren't searched. */
  notLoadedLines: number;
  /** Files whose diff isn't loaded (collapsed, still loading, too large). */
  notLoadedFiles: number;
}

/**
 * The find bar's status, which a screen reader announces: "3 of 17", and what wasn't searched.
 * Its numbers follow the date format (`formatNumber`).
 */
export function findStatusText(
  { query, count, current, capped, notLoadedLines, notLoadedFiles }: FindStatus,
  format: DateFormat | DateStyle = "Iso",
  locale?: string,
): string {
  if (query === "") return "";
  const number = (n: number) => formatNumber(n, format, undefined, locale);
  const plural = (n: number, one: string, many: string) => `${number(n)} ${n === 1 ? one : many}`;
  const total = capped ? `more than ${number(count)}` : number(count);
  const found = count === 0 || current === null ? "No matches" : `${number(current + 1)} of ${total}`;
  const missing = [
    ...(notLoadedFiles > 0 ? [plural(notLoadedFiles, "file", "files")] : []),
    ...(notLoadedLines > 0 ? [plural(notLoadedLines, "line", "lines")] : []),
  ];
  return missing.length === 0 ? found : `${found}. Not searched: ${missing.join(" and ")} not loaded`;
}
