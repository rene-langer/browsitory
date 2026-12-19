import { useCallback } from "react";
import {
  errorKind,
  type HunkOptions,
  type RepoClient,
  type StatusEntry,
  type StatusKind,
  type StopTrackingIgnore,
  type Trailer,
} from "../ipc/RepoClient";
import type { AppState, SelectedRow } from "./useAppState";
import { failureError, type RunMutation, type RunMutationWithOutcome, type RunOptimisticMutation } from "./useMutationRunner";
import { hookFailedMessage } from "../lib/hookFailure";
import { failedOperation, FailureWithNextStep, hookNextStep } from "../lib/operationErrors";
import { recordVisit, type VisitKind } from "../lib/navigationHistory";
import { readSignOff } from "../lib/signOff";
import type { CommitMode } from "../lib/commitOptions";

export interface StagingActions {
  // Selects a row and records it for Back/Forward (#618); `kind` `"step"` for a keyboard move
  // through a list, which a following one replaces.
  selectRow(row: SelectedRow, kind?: VisitKind): void;
  stageFile(path: string): Promise<void>;
  unstageFile(path: string): Promise<void>;
  // Bulk variants for "Stage all"/"Unstage all" and a selection's Stage/Unstage: one multi-path
  // backend call, which is one undo step and all or nothing (#528), in a *single* mutation, so a
  // batch costs one `pending`/`refresh()` cycle. `refresh()` alone is ~13 IPC reads plus one per
  // remote, all serialized through the single per-repo worker thread, so looping the per-file
  // action from the UI locked the app up on a large changeset.
  stageAllFiles(paths: string[]): Promise<void>;
  unstageAllFiles(paths: string[]): Promise<void>;
  stageHunk(path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]): Promise<void>;
  unstageHunk(path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]): Promise<void>;
  discardHunk(path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]): Promise<void>;
  /** `path`'s staged text for "Edit staged version…" (#1261); rejects with why it can't be edited. */
  readStagedText(path: string): Promise<string>;
  /** Saves `text` as `path`'s staged version when it is still `expected`, one undo step; `true` once saved. */
  writeStagedText(path: string, expected: string, text: string): Promise<boolean>;
  stageLines(path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]): Promise<void>;
  unstageLines(path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]): Promise<void>;
  discardLines(path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]): Promise<void>;
  discardFile(path: string): Promise<void>;
  // Writes `path` as it is in `commitId` to the work tree, not the index (#446); one undo step.
  restoreFileVersion(commitId: string, path: string): Promise<void>;
  // Writes `path` as the stash `stashId` holds it to the work tree (#1396); one undo step.
  restoreStashFile(stashId: string, path: string, untracked: boolean): Promise<void>;
  discardAllUnstaged(paths: string[]): Promise<void>;
  ignorePath(pattern: string): Promise<void>;
  // A multi-file selection's "Ignore" (#449): every pattern in one backend call, one undo step
  // (#528).
  ignorePaths(patterns: string[]): Promise<void>;
  /** "Ignore on this computer only" (#1394): every pattern into `.git/info/exclude`, one undo step. */
  excludePaths(patterns: string[]): Promise<void>;
  /** "Stop tracking…" (#1394): `paths` leave the index (not the disk), `ignore`'s patterns are added. */
  stopTracking(paths: string[], ignore: StopTrackingIgnore | null): Promise<void>;
  /** "Mark as (not) executable" (#1399): the index mode of `paths`, one undo step. */
  setExecutable(paths: string[], executable: boolean): Promise<void>;
  // Resolves `true` once committed; `false` on any failure (a hook failure also stores
  // `hookFailure`), so CommitBox only clears the message after a commit that landed. `noVerify`
  // skips the `pre-commit` and `commit-msg` hooks. `onCommitted` gets the new commit's id once
  // it landed, before the refresh (the commit toast names it, #651).
  /**
   * Sets the git identity commits are made with (#689): for this repository, or with `global`
   * for every one. `null` once saved (the identity dialog closes), else the failure message.
   */
  setIdentity(name: string, email: string, global: boolean): Promise<string | null>;
  /** Closes the identity dialog without saving. */
  dismissIdentity(): void;
  commit(
    message: string,
    noVerify: boolean,
    trailers?: Trailer[],
    onCommitted?: (commitId: string) => void,
    /** Commit all or a commit with no changes (#1349); absent: what is staged. */
    mode?: CommitMode,
  ): Promise<boolean>;
}

// A path can have two StatusEntry rows simultaneously (staged + unstaged, for a partially-staged
// file — see crates/git-core/src/status.rs). stageFile/unstageFile/stageAllFiles/unstageAllFiles
// are whole-file operations, so the predicted result replaces every existing row for each target
// path with exactly one row at the new `staged` value, preserving `kind`.
function withFilesStaged(status: StatusEntry[], paths: string[], staged: boolean): StatusEntry[] {
  const targets = new Set(paths);
  const kindByPath = new Map<string, StatusKind>();
  // Only a staged rename has an old path; the refresh after the mutation has the real rows.
  const oldPathByPath = new Map<string, string | null>();
  for (const entry of status) {
    if (targets.has(entry.path)) kindByPath.set(entry.path, entry.kind);
    if (targets.has(entry.path) && entry.oldPath !== null) oldPathByPath.set(entry.path, entry.oldPath);
  }
  const untouched = status.filter((entry) => !targets.has(entry.path));
  const updated = paths
    .filter((path) => kindByPath.has(path))
    .map((path) => ({
      path,
      oldPath: staged ? (oldPathByPath.get(path) ?? null) : null,
      staged,
      kind: kindByPath.get(path) as StatusKind,
    }));
  return [...untouched, ...updated];
}

export function useStagingActions(
  client: RepoClient,
  repoPath: string,
  runMutation: RunMutation,
  runMutationWithOutcome: RunMutationWithOutcome,
  runOptimisticMutation: RunOptimisticMutation,
  setState: (updater: (prev: AppState) => AppState) => void,
): StagingActions {
  const selectRow = useCallback(
    (row: SelectedRow, kind: VisitKind = "jump") => {
      setState((prev) => ({ ...prev, selectedRow: row, navigation: recordVisit(prev.navigation, row, kind) }));
    },
    [setState],
  );

  const stageFile = useCallback(
    (path: string) =>
      runOptimisticMutation(
        (prev) => ({ ...prev, status: withFilesStaged(prev.status, [path], true) }),
        () => client.stageFile(repoPath, path),
        failedOperation.stage([path]),
      ),
    [client, runOptimisticMutation, repoPath],
  );
  const unstageFile = useCallback(
    (path: string) =>
      runOptimisticMutation(
        (prev) => ({ ...prev, status: withFilesStaged(prev.status, [path], false) }),
        () => client.unstageFile(repoPath, path),
        failedOperation.unstage([path]),
      ),
    [client, runOptimisticMutation, repoPath],
  );
  // See the `stageAllFiles`/`unstageAllFiles` note above: one call and one `runMutation` for
  // the whole batch.
  const stageAllFiles = useCallback(
    (paths: string[]) =>
      runOptimisticMutation(
        (prev) => ({ ...prev, status: withFilesStaged(prev.status, paths, true) }),
        () => client.stagePaths(repoPath, paths),
        failedOperation.stage(paths),
      ),
    [client, runOptimisticMutation, repoPath],
  );
  const unstageAllFiles = useCallback(
    (paths: string[]) =>
      runOptimisticMutation(
        (prev) => ({ ...prev, status: withFilesStaged(prev.status, paths, false) }),
        () => client.unstagePaths(repoPath, paths),
        failedOperation.unstage(paths),
      ),
    [client, runOptimisticMutation, repoPath],
  );
  const stageHunk = useCallback(
    (path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]) =>
      runMutation(() => client.stageHunk(repoPath, path, oldStart, newStart, hunk, expectedLines), failedOperation.stageHunk(path)),
    [client, runMutation, repoPath],
  );
  const unstageHunk = useCallback(
    (path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]) =>
      runMutation(() => client.unstageHunk(repoPath, path, oldStart, newStart, hunk, expectedLines), failedOperation.unstageHunk(path)),
    [client, runMutation, repoPath],
  );
  const readStagedText = useCallback((path: string) => client.readStagedText(repoPath, path), [client, repoPath]);
  const writeStagedText = useCallback(
    (path: string, expected: string, text: string) =>
      runMutationWithOutcome(() => client.writeStagedText(repoPath, path, expected, text), failedOperation.editStaged(path)),
    [client, runMutationWithOutcome, repoPath],
  );
  const discardHunk = useCallback(
    (path: string, oldStart: number, newStart: number, hunk: HunkOptions, expectedLines: string[]) =>
      runMutation(() => client.discardHunk(repoPath, path, oldStart, newStart, hunk, expectedLines), failedOperation.discardHunk(path)),
    [client, runMutation, repoPath],
  );
  const stageLines = useCallback(
    (path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]) =>
      runMutation(
        () => client.stageLines(repoPath, path, oldStart, newStart, hunk, lineIndices, expectedLines),
        failedOperation.stageLines(path),
      ),
    [client, runMutation, repoPath],
  );
  const unstageLines = useCallback(
    (path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]) =>
      runMutation(
        () => client.unstageLines(repoPath, path, oldStart, newStart, hunk, lineIndices, expectedLines),
        failedOperation.unstageLines(path),
      ),
    [client, runMutation, repoPath],
  );
  const discardLines = useCallback(
    (path: string, oldStart: number, newStart: number, hunk: HunkOptions, lineIndices: number[], expectedLines: string[]) =>
      runMutation(
        () => client.discardLines(repoPath, path, oldStart, newStart, hunk, lineIndices, expectedLines),
        failedOperation.discardLines(path),
      ),
    [client, runMutation, repoPath],
  );
  const discardFile = useCallback(
    (path: string) => runMutation(() => client.discardFile(repoPath, path), failedOperation.discard([path])),
    [client, runMutation, repoPath],
  );
  const restoreFileVersion = useCallback(
    (commitId: string, path: string) =>
      runMutation(() => client.restoreFileVersion(repoPath, commitId, path), failedOperation.restoreFile(commitId, path)),
    [client, runMutation, repoPath],
  );
  const restoreStashFile = useCallback(
    (stashId: string, path: string, untracked: boolean) =>
      runMutation(() => client.restoreStashFile(repoPath, stashId, path, untracked), failedOperation.restoreStashFile(path)),
    [client, runMutation, repoPath],
  );
  const discardAllUnstaged = useCallback(
    (paths: string[]) => runMutation(() => client.discardAllUnstaged(repoPath, paths), failedOperation.discard(paths)),
    [client, runMutation, repoPath],
  );
  const ignorePath = useCallback(
    (pattern: string) => runMutation(() => client.ignorePath(repoPath, pattern), failedOperation.ignore([pattern])),
    [client, runMutation, repoPath],
  );
  const ignorePaths = useCallback(
    (patterns: string[]) => runMutation(() => client.ignorePaths(repoPath, patterns), failedOperation.ignore(patterns)),
    [client, runMutation, repoPath],
  );
  const excludePaths = useCallback(
    (patterns: string[]) => runMutation(() => client.excludePaths(repoPath, patterns), failedOperation.exclude(patterns)),
    [client, runMutation, repoPath],
  );
  const stopTracking = useCallback(
    (paths: string[], ignore: StopTrackingIgnore | null) =>
      runMutation(() => client.stopTracking(repoPath, paths, ignore), failedOperation.stopTracking(paths)),
    [client, runMutation, repoPath],
  );
  const setExecutable = useCallback(
    (paths: string[], executable: boolean) =>
      runMutation(() => client.setExecutable(repoPath, paths, executable), failedOperation.setExecutable(paths, executable)),
    [client, runMutation, repoPath],
  );
  const commit = useCallback(
    async (
      message: string,
      noVerify: boolean,
      trailers: Trailer[] = [],
      onCommitted?: (commitId: string) => void,
      mode?: CommitMode,
    ) => {
      const ok = await runMutationWithOutcome(async () => {
        // The repository's Sign off choice (#1299), read now: every way to commit honours it.
        const signOff = readSignOff(repoPath);
        const request =
          mode !== undefined
            ? client.commit(repoPath, message, noVerify, trailers, signOff, mode === "all" ? { all: true } : { allowEmpty: true })
            : signOff
              ? client.commit(repoPath, message, noVerify, trailers, true)
              : client.commit(repoPath, message, noVerify, trailers);
        const outcome = await request.catch((error: unknown) => {
          // No `user.name`/`user.email`: the identity dialog offers to set them (#689).
          if (errorKind(error) === "MissingIdentity") setState((prev) => ({ ...prev, identityRequired: "commit" }));
          throw error;
        });
        if (outcome.kind === "HookFailed") {
          setState((prev) => ({
            ...prev,
            hookFailure: {
              hook: outcome.hook,
              output: outcome.output,
              retry: { kind: "commit", message, trailers, ...(mode === undefined ? {} : { mode }) },
              dialogOpen: true,
            },
          }));
          throw new FailureWithNextStep(hookFailedMessage(outcome.hook), hookNextStep("commit again"));
        }
        setState((prev) => ({ ...prev, skipHooks: false, hookFailure: null }));
        onCommitted?.(outcome.commitId);
      }, failedOperation.commit());
      setState((prev) => ({ ...prev, hookRun: null }));
      return ok;
    },
    [client, runMutationWithOutcome, repoPath, setState],
  );

  const setIdentity = useCallback(
    async (name: string, email: string, global: boolean): Promise<string | null> => {
      try {
        await client.setIdentity(repoPath, name, email, global);
      } catch (error) {
        return failureError(error).error;
      }
      // The dialog handled the error, so no banner is left behind (#996).
      setState((prev) => ({ ...prev, identityRequired: null, error: null }));
      return null;
    },
    [client, repoPath, setState],
  );
  const dismissIdentity = useCallback(
    () => setState((prev) => ({ ...prev, identityRequired: null, error: null })),
    [setState],
  );

  return {
    setIdentity,
    dismissIdentity,
    selectRow,
    stageFile,
    unstageFile,
    stageAllFiles,
    unstageAllFiles,
    stageHunk,
    unstageHunk,
    readStagedText,
    writeStagedText,
    discardHunk,
    stageLines,
    unstageLines,
    discardLines,
    discardFile,
    restoreFileVersion,
    restoreStashFile,
    discardAllUnstaged,
    ignorePath,
    ignorePaths,
    excludePaths,
    stopTracking,
    setExecutable,
    commit,
  };
}
