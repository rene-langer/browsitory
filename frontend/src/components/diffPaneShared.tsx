// Types and helpers shared by `DiffPane` and its views (`UncommittedDiffPane`, `CommitDiffPane`,
// `StashDiffPane`, `UncommittedFileSection`).
import type { CommitChangeRequest, PatchSource, HeadInfo } from "../ipc/RepoClient";
import { type StashBlockers } from "../lib/actions/stashActions";

/** The hook controls `DiffPane` hands to `CommitBox` (whether hooks are installed is derived). */
export interface CommitHooksControls {
  skip: boolean;
  onToggleSkip: (on: boolean) => void;
  running: { operationId: string; hook: string } | null;
  onCancel: () => void;
}

export const NO_HEAD_INFO: HeadInfo = { headId: null, detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null };

/** What a commit's view lists: the files it changed, or its whole tree (#446). */
export type CommitView = "changes" | "tree";
/** What `DiffPane` needs for #448's revert/apply and "Save as patch…". */
export interface DiffPanePatchActions {
  /** Why reverting or applying can't run now (`operationBlockers`), else `null`. */
  blockedReason: string | null;
  onApplyCommitChange: (change: CommitChangeRequest) => void;
  onSavePatch: (source: PatchSource, suggestedName: string) => void;
  /** "Copy as patch", "Copy diff" and "Copy hunk" (#1321); absent, those items don't show. */
  onCopyPatch?: (source: PatchSource) => void;
}

/** The stash view's actions; `restoreIndex` false is "Apply/Pop as unstaged" (#657). */
export interface StashActions {
  onApply: (index: number, restoreIndex: boolean) => void;
  onPop: (index: number, restoreIndex: boolean) => void;
  onDrop: (index: number) => void;
  /** "Restore file from stash" (#1396): `untracked` for one of its untracked files. */
  onRestoreFile?: (stashId: string, path: string, untracked: boolean) => void;
  // Why Apply/Pop and Drop can't run now (`stashBlockers`, shared with the stash list and the
  // palette, #509). A paused merge, rebase or sequence step allows Drop (#521).
  blockers: StashBlockers;
}

/** What the discard confirm dialogs are currently asking about; null when none is open. */
// `untracked`: the Changes heading's "Delete untracked…" (#622), every untracked file.
/**
 * An open discard confirmation. "all" and "untracked" carry `paths` when the path filter hides
 * files (#729): they then act on those shown files only, and the dialog lists them.
 */
export type DiscardRequest =
  | { kind: "file"; path: string }
  | { kind: "all"; paths?: string[] }
  | { kind: "files"; paths: string[] }
  | { kind: "untracked"; paths?: string[] };

/** The multi-file selection DiffPane reports to the command palette (two or more files). */
export interface ReportedFileSelection {
  staged: boolean;
  paths: string[];
}

export type SelectionActionKind =
  | "stageSelection"
  | "unstageSelection"
  | "discardSelection"
  | "ignoreSelection"
  | "stashSelection"
  | "copyDiffSelection"
  | "excludeSelection"
  | "stopTrackingSelection"
  | "markExecutableSelection"
  | "markNotExecutableSelection"
  | "useOursSelection"
  | "useTheirsSelection"
  | "markResolvedSelection";

/** The file whose history the graph is showing, at the selected commit. */
export type FileHistoryFocus = { path: string; oldPath: string | null };
