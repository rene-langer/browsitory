import { useCallback } from "react";
import type { CommitChangeRequest, DroppedFile, GraphCommit, PatchApply, PatchApplyOutcome, PatchContent, PatchPreview, PatchSource, RepoClient } from "../ipc/RepoClient";
import type { AppState } from "./useAppState";
import { failedOperation, hookNextStep } from "../lib/operationErrors";
import { failureError, type RunMutationWithOutcome } from "./useMutationRunner";
import { withoutDialog } from "./workspaceDialog";
import { copyText, readText } from "../lib/clipboard";
import { copiedPatchMessage, looksLikePatch, patchContentOf, patchStats, patchTextOf } from "../lib/patchText";

/**
 * A commit's file or hunk reverted or applied in the working tree, "Save as patch…" and "Apply
 * patch…" (#448). Reverting and applying never commit; a change that doesn't apply leaves the
 * working tree as it was and shows the reason in the error banner. Each finished action sets
 * `patchOutcome` for its toast.
 */
export interface PatchActions {
  applyCommitChange(change: CommitChangeRequest): Promise<void>;
  /** Asks where to save `source`'s patch, offering `suggestedName`. */
  savePatch(source: PatchSource, suggestedName: string): Promise<void>;
  /**
   * "Copy as patch" (#1321): `source`'s patch text on the clipboard, counted in the toast. A patch
   * over 10 MB, or one that isn't UTF-8 text, is refused with a pointer to "Save as patch…".
   */
  copyPatch(source: PatchSource): Promise<void>;
  /** Asks for a patch file and opens its preview (#658), which applies it with `applyPatch`. */
  applyPatchFile(): Promise<void>;
  /** "Apply patch from clipboard…" (#1321): opens the clipboard's patch in the same preview. */
  applyPatchFromClipboard(): Promise<void>;
  /**
   * Applies the previewed patch `how` the preview's buttons say, closing the preview. A hook that
   * rejects a mail (#747) opens the hook dialog with its output instead of a toast.
   */
  applyPatch(content: PatchContent, preview: PatchPreview, how: PatchApply): Promise<void>;
  /**
   * Applies the patch files at `paths` (dropped on the window, #649) in order, each its own undo
   * step; the first that can't be read or doesn't apply stops the rest.
   */
  applyPatchFiles(paths: string[], files?: DroppedFile[]): Promise<void>;
}

/** The file name at the end of `path`, for messages. */
function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

const short = (id: string) => id.slice(0, 7);

const NO_PATCH_HINT = "Copy a patch (a diff or a format-patch mail), then apply it from the clipboard again.";

/** The toast after `change` landed: "Reverted hunk in a.txt from 1234567". */
export function commitChangeMessage(change: CommitChangeRequest): string {
  const verb = change.reverse ? "Reverted" : "Applied";
  const what = change.hunk === null ? change.path : `hunk in ${change.path}`;
  const where = change.stage ? " (staged)" : " in the working tree";
  return `${verb} ${what} from ${short(change.commitId)}${where}`;
}

/** The toast after a patch file was applied `how` (#658). */
export function applyPatchMessage(preview: PatchPreview, how: PatchApply): string {
  if (how === "Commits") {
    const n = preview.parts.length;
    return n === 1 ? "Committed the patch" : `Committed the patch as ${n} commits`;
  }
  return how === "Stage" ? "Applied and staged the patch" : "Applied the patch to the working tree";
}

/** A file name for a patch: `0001-fix-the-thing.patch`, like `git format-patch`. */
export function patchFileName(subject: string, number = 1): string {
  const slug = subject
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 52)
    .replace(/-+$/, "");
  return `${String(number).padStart(4, "0")}-${slug || "patch"}.patch`;
}

/** "Save as patch…" for commits (oldest first): `0001-subject.patch`, or `3-commits.patch`. */
export function commitsPatchName(commitIds: string[], commits: GraphCommit[] | undefined): string {
  if (commitIds.length !== 1) return `${commitIds.length}-commits.patch`;
  const summary = commits?.find((commit) => commit.id === commitIds[0])?.summary ?? commitIds[0].slice(0, 7);
  return patchFileName(summary);
}

export function usePatchActions(
  client: RepoClient,
  repoPath: string,
  runMutationWithOutcome: RunMutationWithOutcome,
  setState: (updater: (prev: AppState) => AppState) => void,
): PatchActions {
  const applyCommitChange = useCallback(
    async (change: CommitChangeRequest) => {
      setState((prev) => ({ ...prev, patchOutcome: null }));
      const ok = await runMutationWithOutcome(
        () => client.applyCommitChange(repoPath, change),
        failedOperation.commitChange(change),
      );
      if (ok) setState((prev) => ({ ...prev, patchOutcome: { message: commitChangeMessage(change), undoable: true } }));
    },
    [client, repoPath, runMutationWithOutcome, setState],
  );

  // Reads only (the dialog and the file are the host's), so no `pending` and no refresh.
  const savePatch = useCallback(
    async (source: PatchSource, suggestedName: string) => {
      setState((prev) => ({ ...prev, patchOutcome: null, error: null }));
      try {
        const content = await client.getPatch(repoPath, source);
        const saved = await client.savePatchFile(suggestedName, content);
        if (saved !== null) setState((prev) => ({ ...prev, patchOutcome: { message: `Saved patch to ${saved}`, undoable: false } }));
      } catch (err) {
        setState((prev) => ({ ...prev, ...failureError(err, failedOperation.savePatch()) }));
      }
    },
    [client, repoPath, setState],
  );

  // Reads only, like saving: no `pending`, no refresh.
  const copyPatch = useCallback(
    async (source: PatchSource) => {
      setState((prev) => ({ ...prev, patchOutcome: null, error: null }));
      try {
        const text = patchTextOf(await client.getPatch(repoPath, source));
        await copyText(text);
        const message = copiedPatchMessage(patchStats(text));
        setState((prev) => ({ ...prev, patchOutcome: { message, undoable: false } }));
      } catch (err) {
        setState((prev) => ({ ...prev, ...failureError(err, failedOperation.copyPatch()) }));
      }
    },
    [client, repoPath, setState],
  );

  const applyPatchFromClipboard = useCallback(async () => {
    setState((prev) => ({ ...prev, patchOutcome: null, error: null }));
    let text;
    try {
      text = await readText();
    } catch (err) {
      setState((prev) => ({ ...prev, ...failureError(err, failedOperation.readClipboard()) }));
      return;
    }
    if (!looksLikePatch(text)) {
      setState((prev) => ({ ...prev, error: "The clipboard holds no patch.", errorHint: NO_PATCH_HINT }));
      return;
    }
    const content = patchContentOf(text);
    try {
      const preview = await client.previewPatch(repoPath, content);
      setState((prev) => ({ ...prev, dialog: { kind: "applyPatch", content, preview } }));
    } catch (err) {
      setState((prev) => ({ ...prev, ...failureError(err, failedOperation.readClipboardPatch()) }));
    }
  }, [client, repoPath, setState]);

  const applyPatchFile = useCallback(async () => {
    setState((prev) => ({ ...prev, patchOutcome: null, error: null }));
    let content;
    try {
      content = await client.openPatchFile();
    } catch (err) {
      setState((prev) => ({ ...prev, ...failureError(err, failedOperation.readPatch(null)) }));
      return;
    }
    if (content === null) return;
    // The preview only reads, like the file dialog: no `pending`, no refresh.
    try {
      const preview = await client.previewPatch(repoPath, content);
      setState((prev) => ({ ...prev, dialog: { kind: "applyPatch", content, preview } }));
    } catch (err) {
      setState((prev) => ({ ...prev, ...failureError(err, failedOperation.readPatch(null)) }));
    }
  }, [client, repoPath, setState]);

  const applyPatch = useCallback(
    async (content: PatchContent, preview: PatchPreview, how: PatchApply) => {
      setState((prev) => ({ ...prev, patchOutcome: null, dialog: withoutDialog(prev.dialog, "applyPatch") }));
      let outcome: PatchApplyOutcome | null = null;
      const ok = await runMutationWithOutcome(async () => {
        outcome = await client.applyPatch(repoPath, content, how);
      }, failedOperation.applyPatch(null));
      const settled = outcome as PatchApplyOutcome | null;
      if (settled?.kind === "HookFailed") {
        const { hook, output, subject } = settled;
        setState((prev) => ({
          ...prev,
          error: `The ${hook} hook failed on “${subject}”. Nothing was applied.`,
          errorHint: hookNextStep("apply the patch again"),
          hookFailure: { hook, output, retry: { kind: "applyPatch" }, dialogOpen: true },
        }));
        return;
      }
      if (ok) setState((prev) => ({ ...prev, patchOutcome: { message: applyPatchMessage(preview, how), undoable: true } }));
    },
    [client, repoPath, runMutationWithOutcome, setState],
  );

  const applyPatchFiles = useCallback(
    async (paths: string[], files: DroppedFile[] = []) => {
      setState((prev) => ({ ...prev, patchOutcome: null, error: null }));
      // A file dropped without a path (#818) is named by its name instead.
      const sources = [
        ...paths.map((path) => ({ path, read: () => client.readPatchFile(path) })),
        ...files.map((file) => ({ path: file.name, read: () => file.read() })),
      ];
      for (const { path, read } of sources) {
        let content;
        try {
          content = await read();
        } catch (err) {
          // The backend's message names the file already ("Couldn't read /tmp/a.patch: …").
          const { error, errorHint } = failureError(err);
          setState((prev) => ({ ...prev, error, errorHint: errorHint ?? failedOperation.readPatch(path).next }));
          return;
        }
        // Applied to the working tree only, so no hook runs.
        const ok = await runMutationWithOutcome(async () => {
          await client.applyPatch(repoPath, content, "WorkTree");
        }, failedOperation.applyPatch(path));
        if (!ok) return;
        const message = `Applied ${fileName(path)} to the working tree`;
        setState((prev) => ({ ...prev, patchOutcome: { message, undoable: true } }));
      }
    },
    [client, repoPath, runMutationWithOutcome, setState],
  );

  return { applyCommitChange, savePatch, copyPatch, applyPatchFile, applyPatchFromClipboard, applyPatch, applyPatchFiles };
}
