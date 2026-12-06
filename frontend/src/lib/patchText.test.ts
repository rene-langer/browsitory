import { describe, expect, it } from "vitest";
import { COPY_PATCH_LIMIT, copiedPatchMessage, looksLikePatch, patchContentOf, patchStats, patchTextOf } from "./patchText";

const base64 = (bytes: number[]) => ({ base64: btoa(String.fromCharCode(...bytes)) });
const utf8 = (text: string) => base64([...new TextEncoder().encode(text)]);

const TWO_FILES = [
  "diff --git a/a.txt b/a.txt",
  "index 1111111..2222222 100644",
  "--- a/a.txt",
  "+++ b/a.txt",
  "@@ -1,3 +1,3 @@",
  " one",
  "-two",
  "+TWO",
  " three",
  "@@ -10,2 +10,3 @@ fn ten",
  " ten",
  "+ten and a half",
  " eleven",
  "diff --git a/b.txt b/b.txt",
  "new file mode 100644",
  "--- /dev/null",
  "+++ b/b.txt",
  "@@ -0,0 +1 @@",
  "+new",
  "\\ No newline at end of file",
  "",
].join("\n");

// One `git format-patch` mail: its message and signature lines start with `-` too.
const MAIL = [
  "From 0123456789012345678901234567890123456789 Mon Sep 17 00:00:00 2001",
  "From: Ada <ada@example.com>",
  "Subject: [PATCH] Drop a line",
  "",
  "- a bullet in the message",
  "---",
  " a.txt | 1 -",
  " 1 file changed, 1 deletion(-)",
  "",
  "diff --git a/a.txt b/a.txt",
  "index 1111111..2222222 100644",
  "--- a/a.txt",
  "+++ b/a.txt",
  "@@ -1,2 +1 @@",
  " one",
  "-two",
  "-- ",
  "libgit2 1.9.1",
  "",
].join("\n");

describe("patchStats (#1321)", () => {
  it("counts the files and the added and removed lines of every hunk", () => {
    expect(patchStats(TWO_FILES)).toEqual({ files: 2, additions: 3, deletions: 1 });
  });

  it("counts only hunk lines in a mail, not its message, diffstat or signature", () => {
    expect(patchStats(MAIL)).toEqual({ files: 1, additions: 0, deletions: 1 });
  });

  it("counts a binary file without lines", () => {
    const binary = "diff --git a/b.bin b/b.bin\nindex 1111111..2222222 100644\nGIT binary patch\nliteral 4\nLcmZ?d00001\n\n";
    expect(patchStats(binary)).toEqual({ files: 1, additions: 0, deletions: 0 });
  });
});

describe("copiedPatchMessage (#1321)", () => {
  it("names the files and lines the patch holds", () => {
    expect(copiedPatchMessage({ files: 3, additions: 12, deletions: 4 })).toBe("Copied patch (3 files, +12 −4)");
    expect(copiedPatchMessage({ files: 1, additions: 0, deletions: 1 })).toBe("Copied patch (1 file, +0 −1)");
  });
});

describe("patchTextOf (#1321)", () => {
  it("reads the patch as UTF-8 text", () => {
    expect(patchTextOf(utf8("diff --git a/ä b/ä\n"))).toBe("diff --git a/ä b/ä\n");
  });

  it("refuses a patch that isn't UTF-8 text, pointing to Save as patch", () => {
    expect(() => patchTextOf(base64([0x64, 0x69, 0xff, 0xfe, 0x0a]))).toThrow(
      "The patch isn't UTF-8 text, so it can't be copied.",
    );
  });

  it("refuses a patch over the copy limit, pointing to Save as patch", () => {
    const big = { base64: "A".repeat(Math.ceil(((COPY_PATCH_LIMIT + 3) * 4) / 3)) };
    expect(() => patchTextOf(big)).toThrow("The patch is larger than 10 MB, too large to copy.");
  });

  it("allows 10 MB", () => {
    expect(COPY_PATCH_LIMIT).toBe(10 * 1024 * 1024);
  });
});

describe("patchContentOf (#1321)", () => {
  it("encodes text as UTF-8 base64, the way a patch file's content travels", () => {
    expect(patchContentOf("a\n")).toEqual({ base64: "YQo=" });
    expect(patchTextOf(patchContentOf("diff --git a/ü b/ü\n"))).toBe("diff --git a/ü b/ü\n");
  });
});

describe("looksLikePatch (#1321)", () => {
  it("takes text holding a git diff or format-patch mail for a patch", () => {
    expect(looksLikePatch(TWO_FILES)).toBe(true);
    expect(looksLikePatch(MAIL)).toBe(true);
    expect(looksLikePatch("  \r\ndiff --git a/x b/x\r\n")).toBe(true);
  });

  it("takes anything else for no patch", () => {
    expect(looksLikePatch("")).toBe(false);
    expect(looksLikePatch("hello\n")).toBe(false);
    expect(looksLikePatch("see diff --git a/x b/x")).toBe(false);
  });
});
