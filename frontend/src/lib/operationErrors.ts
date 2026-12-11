// What a failed mutation's banner says around git's own text (#1032, after #997): the operation
// and its object first ("Couldn't switch to feature/x: …"), and the next step last. The next step
// here is for an error only git's text explains (kind `Other`); a kind with its own next step
// (`errorMessages.ts`'s hints) uses that one instead (`failureError`). The operation log keeps
// git's full text.

import type { HistoryEditKind, SequenceKind } from "../ipc/RepoClient";
import { mergeTargetName, shortRefName } from "./shortRefName";

/** A mutation that failed: what the banner starts with, and the next step it ends with. */
export interface FailedOperation {
  /** "Couldn't create branch feature/x": the operation and its object, no full stop. */
  failed: string;
  /**
   * What to do for an error only git's text explains: a full sentence; `null` when no guess
   * fits (git's text says it).
   */
  next: string | null;
}

/**
 * A failure the app makes itself (a failed commit hook) with its own next step, which the banner
 * shows in place of the operation's; `null` when the message already says what to do.
 */
export class FailureWithNextStep extends Error {
  readonly next: string | null;
  constructor(message: string, next: string | null) {
    super(message);
    this.name = "FailureWithNextStep";
    this.next = next;
  }
}

/** The next step for a failed hook: its output says what to fix. */
export function hookNextStep(again: string): string {
  return `Fix what the hook reports, then ${again}.`;
}

const short = (id: string) => id.slice(0, 7);

/** The file name at the end of `path`, for messages. */
function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

// The best guess for a write that git refuses without a kind of its own. A lock file another Git
// program holds has its own kind (`LockHeld`, #1033) and next step; this covers what else keeps
// the repository busy, such as a file another program holds open.
const unlocked = (again: string) => `Check that no other Git program is using the repository, then ${again}.`;

const op = (failed: string, next: string | null): FailedOperation => ({ failed, next });

/** One path by name, several by their number ("3 files"). */
const paths = (list: readonly string[], noun = "files") => (list.length === 1 ? list[0] : `${list.length} ${noun}`);
const itOrThem = (list: readonly string[]) => (list.length === 1 ? "it" : "them");

// A hunk or line action fails mostly when the diff it was picked from is stale.
const unchanged = (again: string) => `Check that the file hasn't changed since the diff was shown, then ${again}.`;

const GRAPH_BRANCHES = "Couldn't change which branches the graph shows";

const HISTORY_EDIT: Record<HistoryEditKind, (id: string) => string> = {
  Reword: (id) => `Couldn't reword ${id}`,
  Squash: (id) => `Couldn't squash ${id} into its parent`,
  Fixup: (id) => `Couldn't fix up ${id} into its parent`,
  MoveUp: (id) => `Couldn't move ${id} up`,
  MoveDown: (id) => `Couldn't move ${id} down`,
  Drop: (id) => `Couldn't drop ${id}`,
  Edit: (id) => `Couldn't start editing ${id}`,
  Split: (id) => `Couldn't start splitting ${id}`,
};

/** One per mutation the user starts. */
export const failedOperation = {
  switchBranch: (name: string) =>
    op(
      `Couldn't switch to ${name}`,
      "Check that the branch still exists and no other Git program is using the repository, then switch again.",
    ),
  switchDetached: (commitId: string) => op(`Couldn't switch to ${short(commitId)} (detached)`, unlocked("switch again")),
  stashAndSwitch: (name: string) =>
    op(`Couldn't stash and switch to ${name}`, "Check the stash list for your changes, then switch again."),
  createBranch: (name: string) =>
    op(`Couldn't create branch ${name}`, "Check the name and the start point, then create it again."),
  fetchPullRequest: (number: number) =>
    op(`Couldn't fetch pull request #${number}`, "Check the remote and your connection, then try again."),
  pullRequestBranch: (number: number) =>
    op(
      `Couldn't make the branch for pull request #${number}`,
      "Check that no other Git program is using the repository, then check it out again.",
    ),
  deleteBranch: (name: string) =>
    op(
      `Couldn't delete branch ${name}`,
      "If another worktree is on it, switch that worktree to another branch, then delete it again.",
    ),
  deleteBranches: (count: number) =>
    op(
      count === 1 ? "Couldn't delete the branch" : `Couldn't delete the ${count} branches`,
      "Open Clean up branches again to see which are left, then delete them again.",
    ),
  renameBranch: (oldName: string, newName: string) =>
    op(`Couldn't rename branch ${oldName} to ${newName}`, "Pick another name, then rename it again."),
  createTag: (name: string) => op(`Couldn't create tag ${name}`, "Check the name and the commit, then create it again."),
  deleteTag: (name: string) => op(`Couldn't delete tag ${name}`, "Check that the tag still exists, then delete it again."),
  saveStash: () => op("Couldn't stash your changes", "Check that there are changes to stash, then stash again."),
  stashLines: (path: string) => op(`Couldn't stash the selected lines in ${path}`, unchanged("stash them again")),
  applyStash: (index: number) =>
    op(`Couldn't apply stash@{${index}}`, "Commit or stash your changes, then apply it again."),
  popStash: (index: number) => op(`Couldn't pop stash@{${index}}`, "Commit or stash your changes, then pop it again."),
  branchFromStash: (name: string) =>
    op(`Couldn't create ${name} from the stash`, "Commit or stash your changes, then try again."),
  dropStash: (index: number) =>
    op(`Couldn't drop stash@{${index}}`, "Check that the stash still exists, then drop it again."),
  reset: (commitId: string) => op(`Couldn't reset to ${short(commitId)}`, unlocked("reset again")),
  // A note (#1352): its refusals say why (no note to remove, core.notesRef outside refs/notes/).
  setNote: (commitId: string) => op(`Couldn't change the note on ${short(commitId)}`, null),
  // Bisect (#1278): its refusals say what to do (reset first, commit or stash, …).
  bisectStart: (commitId: string) => op(`Couldn't start a bisect at ${short(commitId)}`, null),
  bisectMark: (commitId: string) => op(`Couldn't mark ${short(commitId)} in the bisect`, null),
  bisectReset: () => op("Couldn't reset the bisect", null),
  commit: () => op("Couldn't commit", "Check the message and the staged changes, then commit again."),
  amend: () => op("Couldn't amend the last commit", "Check the message, then amend again."),
  /** A fast-forward-only merge of a diverged branch has its own kind (`NotFastForward`, #1033). */
  merge: (ref: string) => op(`Couldn't merge ${mergeTargetName(ref)}`, unlocked("merge again")),
  rebaseOnto: (ref: string) => op(`Couldn't rebase onto ${shortRefName(ref)}`, unlocked("rebase again")),
  historyEdit: (kind: HistoryEditKind, commitId: string) => op(HISTORY_EDIT[kind](short(commitId)), unlocked("try again")),
  foldStaged: (commitId: string) =>
    op(`Couldn't fold the staged changes into ${short(commitId)}`, unlocked("try again")),
  continueRebase: () =>
    op("Couldn't continue the rebase", "Check that every conflict is resolved, then continue again."),
  commitPart: () => op("Couldn't commit this part", "Check the message and the staged changes, then commit again."),
  abortRebase: () => op("Couldn't abort the rebase", unlocked("abort again")),
  abortMerge: () => op("Couldn't abort the merge", unlocked("abort again")),
  /** A stored or terminal cherry-pick/revert sequence (#1205); `null` when its kind isn't known. */
  abortSequence: (kind: SequenceKind | null) =>
    op(`Couldn't abort the ${kind === null ? "cherry-pick or revert" : kind === "CherryPick" ? "cherry-pick" : "revert"}`, unlocked("abort again")),
  /** A cherry-pick or revert that was refused before it started ("Cherry-pick of 4c5beaf", #997). */
  pick: (kind: SequenceKind, commitIds: readonly string[]) => {
    const noun = kind === "CherryPick" ? "Cherry-pick" : "Revert";
    const what = commitIds.length === 1 ? short(commitIds[0]) : `${commitIds.length} commits`;
    return op(`${noun} of ${what} didn't start`, unlocked("try again"));
  },
  /** A cherry-pick or revert that failed after it started: some steps or the paused one stay. */
  pickStopped: (kind: SequenceKind, commitIds: readonly string[]) => {
    const noun = kind === "CherryPick" ? "cherry-pick" : "revert";
    const what = commitIds.length === 1 ? short(commitIds[0]) : `${commitIds.length} commits`;
    return op(`Couldn't finish the ${noun} of ${what}`, `Fix what stopped it, then continue or abort the ${noun}.`);
  },
  createWorktree: (name: string) =>
    op(
      `Couldn't create worktree ${name}`,
      "Check that its folder doesn't exist yet and no other worktree is on its branch, then create it again.",
    ),
  removeWorktree: (name: string) =>
    op(`Couldn't remove worktree ${name}`, "Check that it has no uncommitted changes and isn't locked, then remove it again."),
  pruneWorktrees: () => op("Couldn't prune worktrees", unlocked("prune again")),
  initSubmodule: (path: string) =>
    op(`Couldn't initialize submodule ${path}`, "Check the submodule's entry in .gitmodules, then initialize it again."),
  updateSubmodule: (path: string) =>
    op(`Couldn't update submodule ${path}`, "Check the submodule's URL and your connection, then update it again."),
  addSubmodule: (path: string) =>
    op(`Couldn't add submodule ${path}`, "Check the URL, the folder and your connection, then add it again."),
  syncSubmodules: () =>
    op("Couldn't sync submodules", "Check the URLs in .gitmodules, then sync again."),
  initAllSubmodules: () =>
    op("Couldn't initialize submodules", "Check the submodules' entries in .gitmodules, then initialize them again."),
  updateAllSubmodules: () =>
    op("Couldn't update submodules", "Check the submodules' URLs and your connection, then update them again."),
  /** A commit's file or hunk applied or reverted in the working tree (#448). */
  commitChange: (change: { commitId: string; path: string; hunk: unknown; reverse: boolean }) => {
    const what = change.hunk === null ? change.path : `the hunk in ${change.path}`;
    return op(
      `Couldn't ${change.reverse ? "revert" : "apply"} ${what} from ${short(change.commitId)}`,
      "Commit or stash the changes it touches, then try again.",
    );
  },
  savePatch: () => op("Couldn't save the patch", "Check that you can write to that folder, then save it again."),
  copyPatch: () => op("Couldn't copy the patch", "Use Save as patch… instead."),
  readClipboard: () => op("Couldn't read the clipboard", "Save the patch to a file and use Apply patch… instead."),
  readClipboardPatch: () =>
    op("Couldn't read the patch on the clipboard", "Check that the clipboard holds the whole patch, then apply it again."),
  /** `path`: the patch file, when known (a dropped file); `null` for the one "Apply patch…" picks. */
  readPatch: (path: string | null) =>
    op(
      path === null ? "Couldn't read the patch file" : `Couldn't read ${fileName(path)}`,
      "Check that the file exists and is a patch, then open it again.",
    ),
  applyPatch: (path: string | null) =>
    op(
      path === null ? "Couldn't apply the patch" : `Couldn't apply ${fileName(path)}`,
      "Commit or stash the changes it touches, then apply it again.",
    ),
  restoreReflog: (reference: string, newId: string) =>
    op(`Couldn't restore ${shortRefName(reference)} to ${short(newId)}`, unlocked("restore it again")),
  // Staging and discarding (#1122).
  stage: (files: readonly string[]) => op(`Couldn't stage ${paths(files)}`, unlocked("stage again")),
  unstage: (files: readonly string[]) => op(`Couldn't unstage ${paths(files)}`, unlocked("unstage again")),
  stageHunk: (path: string) => op(`Couldn't stage the hunk in ${path}`, unchanged("stage it again")),
  unstageHunk: (path: string) => op(`Couldn't unstage the hunk in ${path}`, unchanged("unstage it again")),
  discardHunk: (path: string) => op(`Couldn't discard the hunk in ${path}`, unchanged("discard it again")),
  editStaged: (path: string) =>
    op(`Couldn't save the staged version of ${path}`, "Close the editor, open the staged version again, then redo the edit."),
  stageLines: (path: string) => op(`Couldn't stage the selected lines in ${path}`, unchanged("stage them again")),
  unstageLines: (path: string) => op(`Couldn't unstage the selected lines in ${path}`, unchanged("unstage them again")),
  discardLines: (path: string) => op(`Couldn't discard the selected lines in ${path}`, unchanged("discard them again")),
  discard: (files: readonly string[]) => op(`Couldn't discard the changes to ${paths(files)}`, unlocked("discard again")),
  restoreFile: (commitId: string, path: string) =>
    op(`Couldn't restore ${path} as of ${short(commitId)}`, unlocked("restore it again")),
  restoreStashFile: (path: string) => op(`Couldn't restore ${path} from the stash`, unlocked("restore it again")),
  ignore: (patterns: readonly string[]) =>
    op(
      `Couldn't ignore ${paths(patterns, "paths")}`,
      `Check that you can write to .gitignore, then ignore ${patterns.length === 1 ? "it" : "them"} again.`,
    ),
  // The index (#1394, #1399).
  exclude: (patterns: readonly string[]) =>
    op(
      `Couldn't ignore ${paths(patterns, "paths")} on this computer`,
      `Check that you can write to .git/info/exclude, then ignore ${itOrThem(patterns)} again.`,
    ),
  // Its refusals (untracked, changed in the index, outside the sparse checkout) say why
  // themselves; no one next step fits them all.
  stopTracking: (files: readonly string[]) => op(`Couldn't stop tracking ${paths(files)}`, null),
  setExecutable: (files: readonly string[], executable: boolean) =>
    op(
      `Couldn't mark ${paths(files)} as ${executable ? "executable" : "not executable"}`,
      unlocked(`mark ${itOrThem(files)} again`),
    ),
  // Conflicts (#1122).
  resolveConflict: (path: string) => op(`Couldn't resolve ${path}`, unlocked("resolve it again")),
  markResolved: (path: string) => op(`Couldn't mark ${path} as resolved`, unlocked("mark it again")),
  // Its refusals (no resolution, rerere off) say why themselves.
  forgetResolution: (path: string) => op(`Couldn't forget the recorded resolution of ${path}`, null),
  resolveConflicts: (files: readonly string[]) =>
    op(`Couldn't resolve ${paths(files)}`, unlocked(`resolve ${itOrThem(files)} again`)),
  markResolvedPaths: (files: readonly string[]) =>
    op(`Couldn't mark ${paths(files)} as resolved`, unlocked(`mark ${itOrThem(files)} again`)),
  // Remotes and the upstream (#1122).
  addRemote: (name: string) => op(`Couldn't add remote ${name}`, "Check the name and the URL, then add it again."),
  renameRemote: (oldName: string, newName: string) =>
    op(`Couldn't rename remote ${oldName} to ${newName}`, "Check the name, then rename it again."),
  editRemote: (name: string) => op(`Couldn't change the URLs of remote ${name}`, "Check the URLs, then save them again."),
  removeRemote: (name: string) => op(`Couldn't remove remote ${name}`, unlocked("remove it again")),
  saveCredential: (remoteName: string) =>
    op(`Couldn't save the credential for ${remoteName}`, "Check the user name and the token, then save them again."),
  forgetCredential: (remoteName: string) => op(`Couldn't forget the credential for ${remoteName}`, null),
  remoteAuthMode: (remoteName: string) => op(`Couldn't save how to sign in to ${remoteName}`, unlocked("save it again")),
  setUpstream: (remoteName: string, branchName: string) =>
    op(`Couldn't set ${remoteName}/${branchName} as upstream`, "Check that the remote branch exists, then set it again."),
  clearUpstream: () => op("Couldn't clear the upstream", unlocked("clear it again")),
  // The commit graph's settings (#1122).
  graphBranches: () => op(GRAPH_BRANCHES, unlocked("try again")),
  isolateBranch: (name: string) => op(`Couldn't isolate ${name}`, unlocked("try again")),
  collapseMerges: (collapse: boolean) => op(`Couldn't ${collapse ? "collapse" : "expand"} merges`, unlocked("try again")),
  // The forge account and pull requests (#1122).
  connectForge: (provider: string, account: string) =>
    op(`Couldn't connect to ${provider} as ${account}`, "Check the account and the token, then connect again."),
  disconnectForge: (provider: string, account: string) => op(`Couldn't disconnect ${account} from ${provider}`, null),
  createPullRequest: (sourceBranch: string, targetBranch: string) =>
    op(
      `Couldn't create the pull request from ${sourceBranch} into ${targetBranch}`,
      "Check the branches and the title, then create it again.",
    ),
};
