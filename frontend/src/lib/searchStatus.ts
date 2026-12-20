import type { DateFormat } from "../ipc/RepoClient";
import type { CommitSearchResultsState } from "../state/useCommitSearch";
import type { DateStyle } from "./formatDate";
import { formatNumber } from "./formatNumber";

/** The status line above the search results; its numbers follow the date format (`formatNumber`). */
export function searchStatusText(
  results: CommitSearchResultsState,
  format: DateFormat | DateStyle = "Iso",
  locale?: string,
): string {
  const count = (n: number) => formatNumber(n, format, undefined, locale);
  if (results.queryError !== null) return "Fix the search above to see results.";
  if (results.loading) {
    return results.scanned === 0 ? "Searching…" : `Scanned ${count(results.scanned)} commits…`;
  }
  const matches = results.commits.length;
  if (matches === 0) return "No commits match this search.";
  const label = matches === 1 ? "1 match" : `${count(matches)} matches`;
  return results.nextCursor === null ? label : `${label} in the first ${count(results.scanned)} commits`;
}
