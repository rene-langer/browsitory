import type { TagInfo } from "../ipc/RepoClient";

export type TagOrder = "name" | "version" | "date";

export function sortTags(tags: readonly TagInfo[], _order: TagOrder | null): TagInfo[] {
  return [...tags];
}

export function readTagOrder(_repoPath: string): TagOrder | null {
  return null;
}

export function writeTagOrder(_repoPath: string, _order: TagOrder | null): void {}
