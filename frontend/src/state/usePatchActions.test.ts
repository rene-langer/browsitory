import { renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CommitChangeRequest, PatchPreview } from "../ipc/RepoClient";
import type { AppState } from "./useAppState";
import { applyPatchMessage, commitChangeMessage, commitsPatchName, patchFileName, usePatchActions } from "./usePatchActions";
import { fakeRepoClient } from "../test/fakeRepoClient";

const CONTENT = { base64: "aGk=" };
const PREVIEW: PatchPreview = {
  parts: [
    { mail: { subject: "One", body: "", authorName: "Ada", authorEmail: "ada@x", timestamp: 0 }, files: [] },
    { mail: { subject: "Two", body: "", authorName: "Ada", authorEmail: "ada@x", timestamp: 0 }, files: [] },
  ],
  problem: null,
};

function setup(overrides: Partial<Record<string, unknown>> = {}, ok = true) {
  const client = {
    applyCommitChange: vi.fn(async () => {}),
    getPatch: vi.fn(async () => CONTENT),
    savePatchFile: vi.fn(async () => "/home/me/x.patch"),
    openPatchFile: vi.fn(async () => CONTENT),
    readPatchFile: vi.fn(async () => CONTENT),
    applyPatch: vi.fn(async () => ({ kind: "Applied" as const })),
    previewPatch: vi.fn(async () => PREVIEW),
    ...overrides,
  };
  let state = { patchOutcome: null, error: null, dialog: null } as unknown as AppState;
  const setState = vi.fn((update: (prev: AppState) => AppState) => {
    state = update(state);
  });
  const runMutationWithOutcome = vi.fn(async (mutate: () => Promise<void>) => {
    if (!ok) return false;
    await mutate();
    return true;
  });
  const { result } = renderHook(() =>
    usePatchActions(fakeRepoClient(client), "/repo", runMutationWithOutcome as never, setState),
  );
  return { client, actions: result.current, state: () => state, runMutationWithOutcome };
}

const change: CommitChangeRequest = {
  commitId: "1234567890abcdef",
  path: "a.txt",
  oldPath: null,
  hunk: { oldStart: 3, newStart: 3, contextLines: 3, algorithm: "Patience" },
  reverse: true,
  stage: false,
};

describe("usePatchActions", () => {
  it("reverts a commit's hunk through the mutation runner and names it in the toast", async () => {
    const { client, actions, state } = setup();
    await actions.applyCommitChange(change);
    expect(client.applyCommitChange).toHaveBeenCalledWith("/repo", change);
    expect(state().patchOutcome).toEqual({ message: "Reverted hunk in a.txt from 1234567 in the working tree", undoable: true });
  });

  it("sets no toast when the change doesn't apply (the runner shows the error)", async () => {
    const { actions, state } = setup({}, false);
    await actions.applyCommitChange(change);
    expect(state().patchOutcome).toBeNull();
  });

  it("saves the patch text where the user picks", async () => {
    const { client, actions, state, runMutationWithOutcome } = setup();
    await actions.savePatch({ kind: "Staged" }, "staged.patch");
    expect(client.getPatch).toHaveBeenCalledWith("/repo", { kind: "Staged" });
    expect(client.savePatchFile).toHaveBeenCalledWith("staged.patch", CONTENT);
    expect(state().patchOutcome).toEqual({ message: "Saved patch to /home/me/x.patch", undoable: false });
    // Reading needs no refresh.
    expect(runMutationWithOutcome).not.toHaveBeenCalled();
  });

  it("shows a failed save in the error banner and says nothing when the dialog is cancelled", async () => {
    const failing = setup({ getPatch: vi.fn(async () => Promise.reject(new Error("There are no staged changes."))) });
    await failing.actions.savePatch({ kind: "Staged" }, "staged.patch");
    expect(failing.state().error).toBe("Couldn't save the patch: There are no staged changes.");

    const cancelled = setup({ savePatchFile: vi.fn(async () => null) });
    await cancelled.actions.savePatch({ kind: "Staged" }, "staged.patch");
    expect(cancelled.state().patchOutcome).toBeNull();
  });

  it("previews a picked patch file without applying it, and nothing when the dialog is cancelled (#658)", async () => {
    const { client, actions, state, runMutationWithOutcome } = setup();
    await actions.applyPatchFile();
    expect(client.previewPatch).toHaveBeenCalledWith("/repo", CONTENT);
    expect(client.applyPatch).not.toHaveBeenCalled();
    expect(runMutationWithOutcome).not.toHaveBeenCalled();
    expect(state().dialog).toEqual({ kind: "applyPatch", content: CONTENT, preview: PREVIEW });

    const cancelled = setup({ openPatchFile: vi.fn(async () => null) });
    await cancelled.actions.applyPatchFile();
    expect(cancelled.client.previewPatch).not.toHaveBeenCalled();
    expect(cancelled.state().dialog).toBeNull();
  });

  it("shows an unreadable patch file in the error banner instead of a preview", async () => {
    const failing = setup({ previewPatch: vi.fn(async () => Promise.reject(new Error("The file holds no patch."))) });
    await failing.actions.applyPatchFile();
    expect(failing.state().error).toBe("Couldn't read the patch file: The file holds no patch.");
    expect(failing.state().dialog).toBeNull();
  });

  it("applies the previewed patch the chosen way, closing the preview", async () => {
    const { client, actions, state } = setup();
    await actions.applyPatchFile();
    await actions.applyPatch(CONTENT, PREVIEW, "Commits");
    expect(client.applyPatch).toHaveBeenCalledWith("/repo", CONTENT, "Commits");
    expect(state().dialog).toBeNull();
    expect(state().patchOutcome).toEqual({ message: "Committed the patch as 2 commits", undoable: true });
  });

  it("opens the hook dialog when a hook rejects a mail, with no toast (#747)", async () => {
    const applyPatch = vi.fn(async () => ({
      kind: "HookFailed" as const,
      hook: "applypatch-msg",
      output: "no Two here\n",
      subject: "Two",
    }));
    const { actions, state } = setup({ applyPatch });
    await actions.applyPatch(CONTENT, PREVIEW, "Commits");
    expect(state().patchOutcome).toBeNull();
    expect(state().dialog).toBeNull();
    expect(state().error).toBe("The applypatch-msg hook failed on “Two”. Nothing was applied.");
    expect(state().hookFailure).toEqual({
      hook: "applypatch-msg",
      output: "no Two here\n",
      retry: { kind: "applyPatch" },
      dialogOpen: true,
    });
  });

  it("keeps no toast when the previewed patch doesn't apply", async () => {
    const { actions, state } = setup({}, false);
    await actions.applyPatch(CONTENT, PREVIEW, "Stage");
    expect(state().patchOutcome).toBeNull();
  });
});

describe("usePatchActions — dropped patch files (#649)", () => {
  it("applies each dropped patch in order and names the last in the toast", async () => {
    const { client, actions, state } = setup();
    await actions.applyPatchFiles(["/tmp/0001-a.patch", "C:\\work\\0002-b.diff"]);
    expect(client.readPatchFile.mock.calls).toEqual([["/tmp/0001-a.patch"], ["C:\\work\\0002-b.diff"]]);
    expect(client.applyPatch).toHaveBeenCalledTimes(2);
    // The same apply as the preview's Apply, with the same checks (#658).
    expect(client.applyPatch).toHaveBeenLastCalledWith("/repo", CONTENT, "WorkTree");
    expect(state().patchOutcome).toEqual({ message: "Applied 0002-b.diff to the working tree", undoable: true });
  });

  it("stops at a patch that can't be read, with the reason in the error banner", async () => {
    const readPatchFile = vi.fn(async () => Promise.reject(new Error("Couldn't read /tmp/a.patch: gone")));
    const { client, actions, state } = setup({ readPatchFile });
    await actions.applyPatchFiles(["/tmp/a.patch", "/tmp/b.patch"]);
    expect(readPatchFile).toHaveBeenCalledOnce();
    expect(client.applyPatch).not.toHaveBeenCalled();
    expect(state().error).toBe("Couldn't read /tmp/a.patch: gone");
  });

  it("stops at a patch that doesn't apply", async () => {
    const { client, actions, state } = setup({}, false);
    await actions.applyPatchFiles(["/tmp/a.patch", "/tmp/b.patch"]);
    expect(client.readPatchFile).toHaveBeenCalledOnce();
    expect(state().patchOutcome).toBeNull();
  });

  // Files the VSCode webview got from the file manager, without a path (#818).
  it("applies patch files dropped without a path from their content", async () => {
    const { client, actions, state } = setup();
    const other = { base64: "b3RoZXI=" };
    const files = [
      { name: "0001-a.patch", read: vi.fn(async () => CONTENT) },
      { name: "0002-b.diff", read: vi.fn(async () => other) },
    ];
    await actions.applyPatchFiles([], files);
    expect(client.readPatchFile).not.toHaveBeenCalled();
    expect(client.applyPatch.mock.calls).toEqual([
      ["/repo", CONTENT, "WorkTree"],
      ["/repo", other, "WorkTree"],
    ]);
    expect(state().patchOutcome).toEqual({ message: "Applied 0002-b.diff to the working tree", undoable: true });
  });

  it("stops at a patch dropped without a path that can't be read", async () => {
    const { client, actions, state } = setup();
    const files = [
      { name: "big.patch", read: vi.fn(async () => Promise.reject(new Error("Couldn't read big.patch: the file is larger than 64 MB"))) },
      { name: "b.patch", read: vi.fn(async () => CONTENT) },
    ];
    await actions.applyPatchFiles([], files);
    expect(files[1]!.read).not.toHaveBeenCalled();
    expect(client.applyPatch).not.toHaveBeenCalled();
    expect(state().error).toBe("Couldn't read big.patch: the file is larger than 64 MB");
  });
});

describe("usePatchActions: the clipboard (#1321)", () => {
  const original = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  const stubClipboard = (value: unknown) => Object.defineProperty(navigator, "clipboard", { value, configurable: true });
  afterEach(() => {
    if (original !== undefined) Object.defineProperty(navigator, "clipboard", original);
    else stubClipboard(undefined);
  });
  const PATCH = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n one\n-two\n+TWO\n";
  const encoded = { base64: btoa(PATCH) };

  it("copies the patch text and counts it in the toast, without a refresh", async () => {
    const writeText = vi.fn(async () => {});
    stubClipboard({ writeText });
    const { client, actions, state, runMutationWithOutcome } = setup({ getPatch: vi.fn(async () => encoded) });
    await actions.copyPatch({ kind: "Unstaged", paths: ["a.txt"] });
    expect(client.getPatch).toHaveBeenCalledWith("/repo", { kind: "Unstaged", paths: ["a.txt"] });
    expect(writeText).toHaveBeenCalledWith(PATCH);
    expect(state().patchOutcome).toEqual({ message: "Copied patch (1 file, +1 −1)", undoable: false });
    expect(runMutationWithOutcome).not.toHaveBeenCalled();
  });

  it("copies nothing and says to save a patch over 10 MB", async () => {
    const writeText = vi.fn(async () => {});
    stubClipboard({ writeText });
    const big = { base64: "A".repeat(14 * 1024 * 1024) };
    const { actions, state } = setup({ getPatch: vi.fn(async () => big) });
    await actions.copyPatch({ kind: "Staged" });
    expect(writeText).not.toHaveBeenCalled();
    expect(state().patchOutcome).toBeNull();
    expect(state().error).toBe("Couldn't copy the patch: The patch is larger than 10 MB, too large to copy.");
    expect(state().errorHint).toBe("Use Save as patch… instead.");
  });

  it("shows why the patch couldn't be read or copied", async () => {
    stubClipboard({ writeText: vi.fn(async () => {}) });
    const failing = setup({ getPatch: vi.fn(async () => Promise.reject(new Error("There are no unstaged changes in those files."))) });
    await failing.actions.copyPatch({ kind: "Unstaged", paths: ["a.txt"] });
    expect(failing.state().error).toBe("Couldn't copy the patch: There are no unstaged changes in those files.");

    stubClipboard({ writeText: vi.fn(async () => Promise.reject(new Error("Write permission denied."))) });
    const refused = setup({ getPatch: vi.fn(async () => encoded) });
    await refused.actions.copyPatch({ kind: "Staged" });
    expect(refused.state().error).toBe("Couldn't copy the patch: Write permission denied.");
    expect(refused.state().patchOutcome).toBeNull();
  });

  it("opens the clipboard's patch in the Apply patch preview", async () => {
    stubClipboard({ readText: vi.fn(async () => PATCH) });
    const { client, actions, state, runMutationWithOutcome } = setup();
    await actions.applyPatchFromClipboard();
    expect(client.previewPatch).toHaveBeenCalledWith("/repo", encoded);
    expect(client.applyPatch).not.toHaveBeenCalled();
    expect(runMutationWithOutcome).not.toHaveBeenCalled();
    expect(state().dialog).toEqual({ kind: "applyPatch", content: encoded, preview: PREVIEW });
  });

  it("says the clipboard holds no patch, and previews nothing", async () => {
    stubClipboard({ readText: vi.fn(async () => "just some words\n") });
    const { client, actions, state } = setup();
    await actions.applyPatchFromClipboard();
    expect(client.previewPatch).not.toHaveBeenCalled();
    expect(state().dialog).toBeNull();
    expect(state().error).toBe("The clipboard holds no patch.");
  });

  it("shows a clipboard that can't be read, and a patch the preview can't read", async () => {
    stubClipboard({ readText: vi.fn(async () => Promise.reject(new Error("Read permission denied."))) });
    const unreadable = setup();
    await unreadable.actions.applyPatchFromClipboard();
    expect(unreadable.state().error).toBe("Couldn't read the clipboard: Read permission denied.");
    expect(unreadable.client.previewPatch).not.toHaveBeenCalled();

    stubClipboard({ readText: vi.fn(async () => PATCH) });
    const broken = setup({ previewPatch: vi.fn(async () => Promise.reject(new Error("That file isn't a patch Browsitory can read: bad"))) });
    await broken.actions.applyPatchFromClipboard();
    expect(broken.state().error).toBe("Couldn't read the patch on the clipboard: That file isn't a patch Browsitory can read: bad");
    expect(broken.state().dialog).toBeNull();
  });
});

describe("patch names and messages", () => {
  it("names a file like git format-patch", () => {
    expect(patchFileName("Fix the parser: handle CRLF!")).toBe("0001-fix-the-parser-handle-crlf.patch");
    expect(patchFileName("???")).toBe("0001-patch.patch");
  });

  it("names one commit by its summary and several by their count", () => {
    const commits = [{ id: "c1", summary: "Add tests" }] as never;
    expect(commitsPatchName(["c1"], commits)).toBe("0001-add-tests.patch");
    expect(commitsPatchName(["c1", "c2", "c3"], commits)).toBe("3-commits.patch");
  });

  it("says how a patch file landed", () => {
    expect(applyPatchMessage(PREVIEW, "WorkTree")).toBe("Applied the patch to the working tree");
    expect(applyPatchMessage(PREVIEW, "Stage")).toBe("Applied and staged the patch");
    expect(applyPatchMessage({ ...PREVIEW, parts: PREVIEW.parts.slice(1) }, "Commits")).toBe("Committed the patch");
  });

  it("says what landed where", () => {
    expect(commitChangeMessage({ ...change, hunk: null, reverse: false, stage: true })).toBe(
      "Applied a.txt from 1234567 (staged)",
    );
  });
});
