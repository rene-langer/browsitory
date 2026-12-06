import type { PatchContent } from "../ipc/RepoClient";

export const COPY_PATCH_LIMIT = 10 * 1024 * 1024;

export interface PatchStats {
  files: number;
  additions: number;
  deletions: number;
}

export function patchStats(_text: string): PatchStats {
  throw new Error("not implemented");
}

export function copiedPatchMessage(_stats: PatchStats): string {
  throw new Error("not implemented");
}

export function patchTextOf(_content: PatchContent): string {
  throw new Error("not implemented");
}

export function patchContentOf(_text: string): PatchContent {
  throw new Error("not implemented");
}

export function looksLikePatch(_text: string): boolean {
  throw new Error("not implemented");
}
