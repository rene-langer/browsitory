import type { WorkspaceActions } from "../state/useWorkspaceActions";

const noop = () => {};
const notCommitted = async () => false;

/**
 * A complete `WorkspaceActions` for a test (#491): every required action does nothing (commit and
 * amend resolve `false`), every optional one is absent, and `overrides` replace either.
 */
export function testWorkspaceActions(overrides: Partial<WorkspaceActions> = {}): WorkspaceActions {
  return {
    onSelectRow: noop,
    onStageFile: noop,
    onUnstageFile: noop,
    onStageAllFiles: noop,
    onUnstageAllFiles: noop,
    onStageHunk: noop,
    onUnstageHunk: noop,
    onDiscardHunk: noop,
    onStageLines: noop,
    onUnstageLines: noop,
    onDiscardLines: noop,
    onDiscardFile: noop,
    onDiscardAllUnstaged: noop,
    onIgnorePath: noop,
    onResolveConflict: noop,
    onResolveAddDeleteConflict: noop,
    onCommit: notCommitted,
    onAmendCommit: notCommitted,
    onSetAmendMode: noop,
    onSaveStash: noop,
    onOpenStashDialog: noop,
    onRebaseEditMessage: noop,
    onRebaseCommitPart: async () => true,
    splittingCommit: null,
    ...overrides,
  };
}

// Every member's name, so `splitWorkspaceActions` can tell actions from data props. A `Record`
// over the interface's keys: adding a member to `WorkspaceActions` fails to compile until it is
// listed here.
const ACTION_KEYS: Record<keyof WorkspaceActions, true> = {
  onSelectRow: true,
  onEditNote: true,
  onStageFile: true,
  onUnstageFile: true,
  onStageAllFiles: true,
  onUnstageAllFiles: true,
  onStageHunk: true,
  onUnstageHunk: true,
  onDiscardHunk: true,
  onStageLines: true,
  onUnstageLines: true,
  onDiscardLines: true,
  onDiscardFile: true,
  onDiscardAllUnstaged: true,
  onDiscardFiles: true,
  onDeleteUntracked: true,
  onIgnorePath: true,
  stagedEditor: true,
  onIgnorePaths: true,
  onExcludePaths: true,
  onStopTracking: true,
  onSetExecutable: true,
  onResolveConflict: true,
  onResolveAddDeleteConflict: true,
  onMarkResolved: true,
  onForgetResolution: true,
  onResolveWholeFile: true,
  onResolveWholeFiles: true,
  onMarkResolvedPaths: true,
  onCommit: true,
  onAmendCommit: true,
  onSetAmendMode: true,
  commitFlow: true,
  onSaveStash: true,
  onOpenStashDialog: true,
  onOpenStashLines: true,
  onRebaseEditMessage: true,
  onRebaseCommitPart: true,
  splittingCommit: true,
  onCommitDraftChange: true,
  onCommitMessageFocused: true,
  onCommitMessageCleared: true,
  commitRequest: true,
  onCommitRequestHandled: true,
  commitHooks: true,
  onOpenFileHistory: true,
  onOpenLineHistory: true,
  onOpenFolderHistory: true,
  onExportFolder: true,
  externalTools: true,
  onRestoreFileVersion: true,
  patchActions: true,
  stashActions: true,
  onCurrentFileChange: true,
  onSelectionChange: true,
};

/** Splits a test's mixed props into the workspace actions and the component's own props. */
export function splitWorkspaceActions<P extends object>(
  props: P & Partial<WorkspaceActions>,
): [Partial<WorkspaceActions>, Omit<P, keyof WorkspaceActions>] {
  const actions: Record<string, unknown> = {};
  const rest: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(props)) {
    if (key in ACTION_KEYS) actions[key] = value;
    else rest[key] = value;
  }
  return [actions as Partial<WorkspaceActions>, rest as Omit<P, keyof WorkspaceActions>];
}
