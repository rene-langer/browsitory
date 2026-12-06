// Patch text on the clipboard (#1321): "Copy as patch" turns a patch's bytes into text, "Apply
// patch from clipboard…" the clipboard's text back into a patch's content.
import type { PatchContent } from "../ipc/RepoClient";
import { FailureWithNextStep } from "./operationErrors";

/** The largest patch "Copy as patch" puts on the clipboard; a larger one is saved instead. */
export const COPY_PATCH_LIMIT = 10 * 1024 * 1024;

const SAVE_INSTEAD = "Use Save as patch… instead.";

export interface PatchStats {
  files: number;
  additions: number;
  deletions: number;
}

/**
 * The files and changed lines of `text`, a diff or a mailbox of `git format-patch` mails. A hunk's
 * lines are counted from its header's line counts, so a mail's message, diffstat and signature
 * (which start with `-` too) are never taken for changes.
 */
export function patchStats(text: string): PatchStats {
  const stats: PatchStats = { files: 0, additions: 0, deletions: 0 };
  let oldLeft = 0;
  let newLeft = 0;
  for (const line of text.split("\n")) {
    if (oldLeft > 0 || newLeft > 0) {
      if (line.startsWith("+")) {
        stats.additions += 1;
        newLeft -= 1;
        continue;
      }
      if (line.startsWith("-")) {
        stats.deletions += 1;
        oldLeft -= 1;
        continue;
      }
      if (line.startsWith(" ") || line === "") {
        oldLeft -= 1;
        newLeft -= 1;
        continue;
      }
      if (line.startsWith("\\")) continue;
      oldLeft = 0;
      newLeft = 0;
    }
    if (line.startsWith("diff --git ")) {
      stats.files += 1;
      continue;
    }
    const header = /^@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@/.exec(line);
    if (header !== null && stats.files > 0) {
      oldLeft = header[1] === undefined ? 1 : Number(header[1]);
      newLeft = header[2] === undefined ? 1 : Number(header[2]);
    }
  }
  return stats;
}

/** The toast after a copy: "Copied patch (3 files, +12 −4)". */
export function copiedPatchMessage({ files, additions, deletions }: PatchStats): string {
  return `Copied patch (${files} ${files === 1 ? "file" : "files"}, +${additions} −${deletions})`;
}

/**
 * The patch `content` as text for the clipboard. Refuses one over `COPY_PATCH_LIMIT`, and one that
 * isn't UTF-8 (a file in another encoding): the clipboard would get it changed.
 */
export function patchTextOf(content: PatchContent): string {
  if (Math.floor((content.base64.length * 3) / 4) > COPY_PATCH_LIMIT) {
    throw new FailureWithNextStep("The patch is larger than 10 MB, too large to copy.", SAVE_INSTEAD);
  }
  const binary = atob(content.base64);
  const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new FailureWithNextStep("The patch isn't UTF-8 text, so it can't be copied.", SAVE_INSTEAD);
  }
}

/** `text` as a patch's content: its UTF-8 bytes, base64. */
export function patchContentOf(text: string): PatchContent {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let start = 0; start < bytes.length; start += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(start, start + 0x8000));
  }
  return { base64: btoa(binary) };
}

/** Whether `text` holds a git diff (a `diff --git` line), as a patch file or mail does. */
export function looksLikePatch(text: string): boolean {
  return /^diff --git /m.test(text);
}
