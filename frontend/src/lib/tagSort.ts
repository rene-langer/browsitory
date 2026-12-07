import { useCallback, useState, useSyncExternalStore } from "react";
import type { TagInfo } from "../ipc/RepoClient";

/**
 * The Tags panel's order (#1351): `name` as `git tag --sort=refname`, `version` as
 * `--sort=-v:refname` and `date` as `--sort=-creatordate`. No choice (`null`) keeps the order
 * `listTags` returns, which follows the repository's `tag.sort`. The backend computes the
 * version rank and the creator date, so `versionsort.suffix` counts as git counts it.
 */
export type TagOrder = "name" | "version" | "date";

const ORDERS: readonly TagOrder[] = ["name", "version", "date"];

/** git compares refnames as bytes, which for UTF-8 is code point order. */
function byCodePoint(a: string, b: string): number {
  const left = Array.from(a);
  const right = Array.from(b);
  const length = Math.min(left.length, right.length);
  for (let i = 0; i < length; i++) {
    const difference = left[i].codePointAt(0)! - right[i].codePointAt(0)!;
    if (difference !== 0) return difference;
  }
  return left.length - right.length;
}

/** A new list of `tags` in `order`; ties on the date go by name, as in git. */
export function sortTags(tags: readonly TagInfo[], order: TagOrder | null): TagInfo[] {
  const sorted = [...tags];
  switch (order) {
    case null:
      return sorted;
    case "name":
      return sorted.sort((a, b) => byCodePoint(a.name, b.name));
    case "version":
      return sorted.sort((a, b) => b.versionRank - a.versionRank);
    case "date":
      return sorted.sort(
        (a, b) => (b.creatorTimestamp ?? 0) - (a.creatorTimestamp ?? 0) || byCodePoint(a.name, b.name),
      );
  }
}

// Per repository and machine, a UI preference like the branch order. Kept in memory as well, so
// the choice holds for the session when web storage is blocked.
const storageKey = (repoPath: string) => `tag-order:${repoPath}`;
const memory = new Map<string, TagOrder | null>();
const listeners = new Set<() => void>();

function parse(value: string | null | undefined): TagOrder | null {
  return ORDERS.find((order) => order === value) ?? null;
}

export function readTagOrder(repoPath: string): TagOrder | null {
  try {
    return parse(localStorage.getItem(storageKey(repoPath)));
  } catch {
    return memory.get(repoPath) ?? null;
  }
}

export function writeTagOrder(repoPath: string, order: TagOrder | null): void {
  memory.set(repoPath, order);
  try {
    if (order === null) localStorage.removeItem(storageKey(repoPath));
    else localStorage.setItem(storageKey(repoPath), order);
  } catch {
    // Blocked storage: `memory` keeps it for this session.
  }
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The repository's tag order and its setter; without a repository, only this component's. */
export function useTagOrder(repoPath: string | undefined): [TagOrder | null, (order: TagOrder | null) => void] {
  const stored = useSyncExternalStore(subscribe, () => (repoPath === undefined ? null : readTagOrder(repoPath)));
  const [local, setLocal] = useState<TagOrder | null>(null);
  const setOrder = useCallback(
    (next: TagOrder | null) => {
      if (repoPath === undefined) setLocal(next);
      else writeTagOrder(repoPath, next);
    },
    [repoPath],
  );
  return [repoPath === undefined ? local : stored, setOrder];
}
