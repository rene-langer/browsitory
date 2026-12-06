// Files whose names aren't valid UTF-8 (#1354): the backend lists them under git's quoting of the
// name (`caf\351.txt`), which no command can act on, so the Changes pane names them in a notice
// instead of giving them rows.

import type { StatusEntry } from "../ipc/RepoClient";

/** At most this many names are spelled out in the notice. */
const MAX_NAMED = 3;

export const hasNonUtf8Path = (entry: StatusEntry) => entry.nonUtf8Path === true;

/** The Changes pane's notice for `entries` (those with `nonUtf8Path`), or `null` for none. */
export function nonUtf8Notice(entries: readonly StatusEntry[]): string | null {
  // A file staged and changed again has two entries; it is one file.
  const paths = [...new Set(entries.filter(hasNonUtf8Path).map((entry) => entry.path))];
  if (paths.length === 0) return null;
  if (paths.length === 1) {
    return (
      `${paths[0]} has a name that isn't valid UTF-8, so Browsitory can't stage, discard or delete it. ` +
      "Use git on the command line for it."
    );
  }
  const named = paths.slice(0, MAX_NAMED);
  const rest = paths.length - named.length;
  const list =
    rest > 0
      ? `${named.join(", ")} and ${rest} more`
      : `${named.slice(0, -1).join(", ")} and ${named[named.length - 1]}`;
  return (
    `${paths.length} files have names that aren't valid UTF-8, so Browsitory can't stage, discard or delete ` +
    `them: ${list}. Use git on the command line for them.`
  );
}
