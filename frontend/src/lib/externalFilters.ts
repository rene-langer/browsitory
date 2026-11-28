// Filter drivers Browsitory can't run (git-crypt, Git LFS; #1063, #1087) and working-tree-encodings
// it can't convert (UTF-16 and the like; #1156): the backend refuses to stage or write files under
// them, and the Changes pane says so.

import type { StatusEntry } from "../ipc/RepoClient";

const quoted = (name: string) => `'${name}'`;

/** "'a'", "'a' and 'b'", "'a', 'b' and 'c'". */
function listNames(names: readonly string[]): string {
  const all = names.map(quoted);
  return all.length === 1 ? all[0] : `${all.slice(0, -1).join(", ")} and ${all[all.length - 1]}`;
}

/**
 * The Changes pane's notice for a repository whose attributes use the filter `drivers` or the
 * working-tree-`encodings` (at least one of them not empty).
 */
export function externalFiltersNotice(drivers: readonly string[], encodings: readonly string[] = []): string {
  const oneDriver = drivers.length === 1;
  const oneEncoding = encodings.length === 1;
  const filters = `the ${listNames(drivers)} ${oneDriver ? "filter" : "filters"}, which Browsitory can't run`;
  const converted =
    `the ${listNames(encodings)} working-tree-${oneEncoding ? "encoding" : "encodings"}, ` +
    "which Browsitory can't convert";
  const usage =
    drivers.length === 0
      ? `This repository uses ${converted}.`
      : encodings.length === 0
        ? `This repository uses ${filters}.`
        : `This repository uses ${filters}. It also uses ${converted}.`;
  const under = drivers.length + encodings.length === 1 ? "it" : "them";
  return `${usage} It won't stage, discard or check out files under ${under}: use git on the command line for those.`;
}

/** Why a file under `driver` has no Stage button, and what its row's note means. */
export function filteredFileReason(driver: string): string {
  return (
    `Browsitory can't run the ${quoted(driver)} filter, so it can't tell whether this file really changed ` +
    "and won't stage it. Use git on the command line."
  );
}

/** Why a file with the working-tree-encoding `encoding` has no Stage button (#1156). */
export function encodedFileReason(encoding: string): string {
  return (
    `Browsitory can't convert the ${quoted(encoding)} encoding (working-tree-encoding), so it can't tell ` +
    "whether this file really changed and won't stage it. Use git on the command line."
  );
}

/**
 * What keeps Browsitory from staging `entry`'s file, if anything: a filter it can't run or an
 * encoding it can't convert, with its row's note and the reason.
 */
export function unconvertible(entry: StatusEntry): { note: string; reason: string } | undefined {
  if (entry.externalFilter !== undefined) {
    return { note: `${quoted(entry.externalFilter)} filter`, reason: filteredFileReason(entry.externalFilter) };
  }
  if (entry.workingTreeEncoding !== undefined) {
    return { note: `${entry.workingTreeEncoding} encoding`, reason: encodedFileReason(entry.workingTreeEncoding) };
  }
  return undefined;
}

/**
 * Whether bulk actions leave `entry` out (#1107): an unstaged change Browsitory can't filter or
 * convert, which the backend would refuse, refusing the whole action with it.
 */
export function isLeftOut(entry: Partial<Pick<StatusEntry, "staged" | "externalFilter" | "workingTreeEncoding">>): boolean {
  return !entry.staged && (entry.externalFilter !== undefined || entry.workingTreeEncoding !== undefined);
}

/** The unstaged entries Browsitory can't filter or convert, which bulk actions leave out (#1107). */
export function leftOut(entries: readonly StatusEntry[]): StatusEntry[] {
  return entries.filter(isLeftOut);
}

/** What Browsitory can't do with `entry`'s file: "run its 'crypt' filter", "convert its … encoding". */
function cantDoWithOne(entry: StatusEntry): string {
  return entry.externalFilter !== undefined
    ? `run its ${quoted(entry.externalFilter)} filter`
    : `convert its ${quoted(entry.workingTreeEncoding ?? "")} encoding`;
}

/** What Browsitory can't do with several files, and the files with their filter or encoding. */
function cantDoWithSeveral(entries: readonly StatusEntry[]): { what: string; files: string } {
  const filters = entries.some((entry) => entry.externalFilter !== undefined);
  const encodings = entries.some((entry) => entry.externalFilter === undefined);
  const what = [filters ? "run their filters" : null, encodings ? "convert their encodings" : null]
    .filter((part) => part !== null)
    .join(" or ");
  const files = entries.map((entry) => `${entry.path} (${unconvertible(entry)?.note ?? ""})`).join(", ");
  return { what, files };
}

/** The notice naming the files a bulk action leaves out (`leftOut`, at least one, #1107). */
export function leftOutNotice(entries: readonly StatusEntry[]): string {
  if (entries.length === 1) {
    const [entry] = entries;
    return `${entry.path} is left out: Browsitory can't ${cantDoWithOne(entry)}. Use git on the command line for it.`;
  }
  const { what, files } = cantDoWithSeveral(entries);
  return (
    `${entries.length} files are left out because Browsitory can't ${what}: ${files}. ` +
    "Use git on the command line for them."
  );
}

/** The toast after stashing everything in `status`, naming the files left out (#1107). */
export function stashedMessage(status: readonly StatusEntry[]): string {
  const left = leftOut(status);
  return left.length === 0 ? "Changes stashed" : `Changes stashed. ${leftOutNotice(left)}`;
}

/**
 * The Stash and switch dialog's note on the files it leaves out (`leftOut`, at least one, #1232):
 * the switch carries them over as they are.
 */
export function switchLeftOutNotice(branchName: string, entries: readonly StatusEntry[]): string {
  const along =
    entries.length === 1
      ? `It stays as it is and comes along to ${branchName}.`
      : `They stay as they are and come along to ${branchName}.`;
  return `${leftOutNotice(entries)} ${along}`;
}

/**
 * Why Stash and switch can't run when switching to `branchName` would overwrite files it leaves
 * out (`leftOut`, at least one, #1232).
 */
export function switchOverwritesLeftOut(branchName: string, entries: readonly StatusEntry[]): string {
  if (entries.length === 1) {
    const [entry] = entries;
    return (
      `Switching to ${branchName} would overwrite ${entry.path}, which Browsitory can't stash: it can't ` +
      `${cantDoWithOne(entry)}. Use git on the command line for it.`
    );
  }
  const { what, files } = cantDoWithSeveral(entries);
  return (
    `Switching to ${branchName} would overwrite ${entries.length} files Browsitory can't stash because it ` +
    `can't ${what}: ${files}. Use git on the command line for them.`
  );
}
