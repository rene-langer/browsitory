import { describe, expect, it, vi, beforeEach } from "vitest";
import {
  type AppCommands,
  buildCommands,
  buildPaletteCommands,
  commitPickerItems,
  type CommandContext,
  type CommandGroup,
  type SidebarCommands,
  type TabCommands,
  type GoToCommands,
  filterAndSortCommands,
  loadRecentCommandIds,
  recordCommandUsed,
  type Command,
  COMMAND_GROUPS,
  type PickerItem,
  SWITCH_BRANCH_PICKER_ID,
} from "./commands";
import type { AppState, UseAppStateResult } from "../state/useAppState";
import { createElement } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { BranchTree } from "../components/BranchTree";
import { CommitGraph } from "../components/CommitGraph";
import { StashPanel } from "../components/StashPanel";
import { WorktreePanel } from "../components/WorktreePanel";
import { stashBlockers } from "./actions/stashActions";
import { operationBlockers } from "./operationStatus";
import type { OpenRepo } from "../state/useOpenRepos";
import type { SidebarPanelId } from "../state/useSidebarPanelVisibility";
import type { RootFileName, StatusEntry } from "../ipc/RepoClient";
import { rootFileItems } from "./rootFiles";
import { describedByText } from "../test/describedBy";
import { globalShortcut } from "./keybindings";
import { writeTagOrder } from "./tagSort";
import { FindScope } from "../components/FindScope";

function makeAppState(overrides: Partial<UseAppStateResult["state"]> = {}): UseAppStateResult {
  return {
    state: {
      repoPath: "/repo",
      selectedRow: "uncommitted",
      navigation: { entries: ["uncommitted"], index: 0, merging: false },
      status: [],
      commits: [],
      graphRows: [],
      collapseMerges: false,
      expandedMerges: {},
      graphLimit: 300,
      hasMoreHistory: false,
      loadingMoreHistory: false,
      graphSelection: { local: null, remote: null },
      branches: [
        { name: "main", isCurrent: true },
        { name: "feature", isCurrent: false },
      ],
      worktrees: [
        { name: "main", path: "/repo", head: "abc", isMain: true, isLocked: false, isPrunable: false },
        { name: "wt1", path: "/repo-wt1", head: "def", isMain: false, isLocked: false, isPrunable: false },
      ],
      submodules: [
        { path: "libs/a", url: "https://example.com/a.git", gitlinkId: "aaa", initialized: false, headId: null, workdir: null },
        { path: "libs/b", url: "https://example.com/b.git", gitlinkId: "bbb", initialized: true, headId: "bbb111", workdir: "/repo/libs/b" },
      ],
      reflogRefs: [],
      selectedReflogReference: null,
      reflog: [
        {
          reference: "HEAD@{0}",
          oldId: "aaa",
          newId: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
          committerName: "Test",
          committerEmail: "test@example.com",
          timestamp: 0,
          message: "commit: test",
          summary: null,
        },
      ],
      reflogHasMore: false,
      remotes: [{ name: "origin", fetchUrl: "https://example.com/repo.git", pushUrl: null, authMode: null, authUsername: null }],
      tags: [{ name: "v1.0", targetId: "aaa", commitId: "aaa", annotated: false, message: null, taggerName: null, timestamp: null, creatorTimestamp: null, versionRank: 0 }],
      upstream: { localBranch: "main", remoteName: "origin", remoteBranch: "main" },
      remoteUpstreams: {},
      forgeRepositories: [],
      pullRequests: {},
      createBranchDraft: null,
      stashes: [{ index: 0, message: "WIP", commitId: "ccc", branch: null, timestamp: 1700000000, fileCount: 1, hasStagedChanges: false }],
      mergeMessage: null,
      preparedMessage: null,
      forcePushOffer: null,
      fetchPrune: null,
      headInfo: { headId: null, detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
      amendMode: false,
      skipHooks: false,
      hookRun: null,
      hookFailure: null,
      clearCommitMessage: null,
      rebaseProgress: null,
      rebaseOnto: null,
      rebasePreset: null,
      historyEditOutcome: null,
      patchOutcome: null,
      pendingPull: null,
      syncNotice: null,
      switchConflict: null,
      editRest: null,
      splitting: null,
      editing: null,
      editMessage: "unchanged",
      stashSwitchOutcome: null,
      identityRequired: null,
      pullOutcome: null,
      mergeOutcome: null,
      stashOutcome: null,
      transfer: null,
      transferSubject: null,
      transferOutcome: null,
      loaded: true,
      error: null,
      errorHint: null,
      pending: false,
      addRemoteDraftOpen: false,
      dialog: null,
      refreshGeneration: 0,
      historyGeneration: 0,
      undoState: { undo: null, redo: null },
      ...overrides,
    },
    selectRow: vi.fn(),
    stageFile: vi.fn(),
    unstageFile: vi.fn(),
    stageAllFiles: vi.fn(),
    unstageAllFiles: vi.fn(),
    stageHunk: vi.fn(),
    unstageHunk: vi.fn(),
    readStagedText: vi.fn(),
    writeStagedText: vi.fn(),
    discardHunk: vi.fn(),
    stageLines: vi.fn(),
    unstageLines: vi.fn(),
    discardLines: vi.fn(),
    discardFile: vi.fn(),
    restoreFileVersion: vi.fn(),
    restoreStashFile: vi.fn(),
    discardAllUnstaged: vi.fn(),
    ignorePath: vi.fn(),
    ignorePaths: vi.fn(),
    excludePaths: vi.fn(),
    stopTracking: vi.fn(),
    setExecutable: vi.fn(),
    commit: vi.fn(),
    createBranch: vi.fn(),
    switchBranch: vi.fn(),
    countCommitsOnlyOnBranch: vi.fn().mockResolvedValue(0),
    branchCleanup: vi.fn().mockResolvedValue({ target: null, targets: [], merged: [], gone: [] }),
    deleteBranches: vi.fn().mockResolvedValue(undefined),
    listBranchTipTimes: vi.fn().mockResolvedValue([]),
    deleteBranch: vi.fn(),
    renameBranch: vi.fn(),
    createWorktree: vi.fn(),
    removeWorktree: vi.fn(),
    pruneWorktrees: vi.fn(),
    initSubmodule: vi.fn(),
    updateSubmodule: vi.fn(),
    addSubmodule: vi.fn(),
    syncSubmodules: vi.fn(),
    initAllSubmodules: vi.fn(),
    updateAllSubmodules: vi.fn(),
    selectReflogReference: vi.fn(),
    clearHistory: vi.fn(),
    loadMoreReflog: vi.fn(),
    restoreReflogEntry: vi.fn(),
    addRemote: vi.fn(),
    renameRemote: vi.fn(),
    updateRemoteUrls: vi.fn(),
    removeRemote: vi.fn(),
    saveHttpsCredential: vi.fn(),
    forgetHttpsCredential: vi.fn(),
    hasHttpsCredential: vi.fn(),
    setRemoteAuthMode: vi.fn(),
    setCurrentUpstream: vi.fn(),
    clearCurrentUpstream: vi.fn(),
    listRemoteBranches: vi.fn(),
    fetchRemote: vi.fn(),
    fetchHistory: vi.fn(),
    createTag: vi.fn(),
    openDialog: vi.fn(),
    closeDialog: vi.fn(),
    deleteTag: vi.fn(),
    pushCurrentBranch: vi.fn(),
    pushTags: vi.fn(),
    pushCommit: vi.fn(),
    pushNotes: vi.fn(),
    syncCurrentBranch: vi.fn(),
    continueSync: vi.fn(),
    pullCurrentUpstream: vi.fn(),
    setPullStrategy: vi.fn(),
    getPullStrategy: vi.fn(),
    rebasePull: vi.fn(),
    setIdentity: vi.fn(),
    dismissIdentity: vi.fn(),
    stashAndSwitch: vi.fn(),
    closeSwitchConflict: vi.fn(),
    clearPendingPull: vi.fn(),
    cancelPendingPull: vi.fn(),
    openCreateBranchDraft: vi.fn(),
    closeCreateBranchDraft: vi.fn(),
    openAddRemoteDraft: vi.fn(),
    closeAddRemoteDraft: vi.fn(),
    cherryPick: vi.fn(),
    revertCommit: vi.fn(),
    cherryPickMany: vi.fn(),
    revertMany: vi.fn(),
    applyWithoutCommit: vi.fn(),
    continueSequence: vi.fn(),
    abortSequence: vi.fn(),
    resetToCommit: vi.fn(),
    setNote: vi.fn(),
    checkoutCommit: vi.fn(),
    bisectStart: vi.fn(),
    bisectMark: vi.fn(),
    bisectReset: vi.fn(),
    amendCommit: vi.fn(),
    rewordHead: vi.fn(),
    setAmendMode: vi.fn(),
    cancelForcePush: vi.fn(),
    forcePushCurrentBranch: vi.fn(),
    getForcePushPreview: vi.fn(),
    fetchAllRemotes: vi.fn(),
    setFetchPrune: vi.fn(),
    pushBranch: vi.fn(),
    deleteRemoteBranch: vi.fn(),
    deleteRemoteTag: vi.fn(),
    saveStash: vi.fn(),
    stashLines: vi.fn(),
    applyStash: vi.fn(),
    popStash: vi.fn(),
    dropStash: vi.fn(),
    branchFromStash: vi.fn(),
    getMergeOptions: vi.fn(),
    getMergePreview: vi.fn(),
    fetchPullRequest: vi.fn(),
    checkoutPullRequestBranch: vi.fn(),
    mergeBranch: vi.fn(),
    mergePull: vi.fn(),
    resolveConflict: vi.fn(),
    resolveAddDeleteConflict: vi.fn(),
    markResolved: vi.fn(),
    forgetResolution: vi.fn(),
    resolveWholeFile: vi.fn(),
    resolveWholeFiles: vi.fn(),
    markResolvedPaths: vi.fn(),
    abortMerge: vi.fn(),
    openRebasePlanner: vi.fn(),
    openRebaseSelection: vi.fn(),
    closeRebasePlanner: vi.fn(),
    startRebase: vi.fn(),
    editHistory: vi.fn(),
    foldStaged: vi.fn(),
    rebaseContinue: vi.fn(),
    setRebaseEditMessage: vi.fn(),
    closeEditRest: vi.fn(),
    rebaseCommitPart: vi.fn(),
    abortRebase: vi.fn(),
    listPullRequests: vi.fn(),
    saveForgeToken: vi.fn(),
    forgetForgeToken: vi.fn(),
    createPullRequest: vi.fn(),
    openExternalUrl: vi.fn(),
    applyCommitChange: vi.fn(),
    savePatch: vi.fn(),
    applyPatchFile: vi.fn(),
    copyPatch: vi.fn(),
    applyPatchFromClipboard: vi.fn(),
    applyPatch: vi.fn(),
    applyPatchFiles: vi.fn(),
    setGraphBranchSelection: vi.fn(),
    setGraphRemoteBranchSelection: vi.fn(),
    clearGraphBranchSelection: vi.fn(),
    showAllGraphBranches: vi.fn(),
    isolateGraphBranch: vi.fn(),
    hideGraphBranchesAt: vi.fn(),
    showOnlyGraphBranchesAt: vi.fn(),
    loadMoreHistory: vi.fn(),
    loadHistoryThrough: vi.fn(),
    setCollapseMerges: vi.fn(),
    expandMerge: vi.fn(),
    collapseMerge: vi.fn(),
    refresh: vi.fn(),
    undo: vi.fn(),
    redo: vi.fn(),
    refreshUndoState: vi.fn(),
    checkForChanges: vi.fn(),
    dismissError: vi.fn(),
    setSkipHooks: vi.fn(),
    cancelHookRun: vi.fn(),
    openHookFailure: vi.fn(),
    closeHookFailure: vi.fn(),
    clearCommitMessageHandled: vi.fn(),
    retryWithoutHooks: vi.fn(),
    stepNavigation: vi.fn(() => null),
  };
}

function sidebar(panelVisibility: Record<SidebarPanelId, boolean> = allPanelsVisible()): SidebarCommands {
  return { panelVisibility, revealSection: vi.fn(), revealRemote: vi.fn() };
}

function allPanelsVisible(): Record<SidebarPanelId, boolean> {
  return { stash: true, worktree: true, submodule: true, reflog: true, tags: true, pullRequests: true };
}

function tabs(overrides: Partial<TabCommands> = {}): TabCommands {
  return { onOpenRepoTab: vi.fn(), otherOpenRepos: [], onSwitchRepoTab: vi.fn(), onCloseActiveRepoTab: vi.fn(), ...overrides };
}

/** The palette's commands with the sidebar and tab handlers every workspace passes, plus `extra`. */
function commandsFor(appState: UseAppStateResult, extra: Partial<Omit<CommandContext, "appState">> = {}): Command[] {
  return buildCommands({ appState, sidebar: sidebar(), tabs: tabs(), ...extra });
}

describe("buildPaletteCommands (#644)", () => {
  const paletteFor = (appState: UseAppStateResult) => buildPaletteCommands({ appState, sidebar: sidebar(), tabs: tabs() });

  it("lists the runnable commands first, as buildCommands does, then the unavailable ones", () => {
    const appState = makeAppState();
    const runnable = commandsFor(appState).map((command) => command.id);
    const all = paletteFor(appState);
    expect(all.slice(0, runnable.length).map((command) => command.id)).toEqual(runnable);
    expect(all.slice(runnable.length).every((command) => command.disabledReason !== undefined)).toBe(true);
  });

  it("keeps a disabled action with its reason: switching to the current branch", () => {
    const current = paletteFor(makeAppState()).find((command) => command.id === "switch-branch:main");
    expect(current?.disabledReason).toEqual(expect.any(String));
    expect(commandsFor(makeAppState()).some((command) => command.id === "switch-branch:main")).toBe(false);
  });

  it("lists what an operation in progress leaves out, with the blocker's reason", () => {
    const all = paletteFor(makeAppState({ pending: true }));
    const push = all.find((command) => command.label === "Push current branch to…");
    expect(push?.disabledReason).toBe("Another action is in progress.");
    const fetchAll = all.find((command) => command.label === "Fetch all remotes");
    expect(fetchAll?.disabledReason).toBe("Another action is in progress.");
    // Each id once, a runnable one never also as unavailable.
    const ids = all.map((command) => command.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("offers the user commands as Run: <name> on the selected commit and current branch (#895)", () => {
    const run = vi.fn();
    const base = {
      workingDirectory: null,
      targets: [],
      confirm: false,
      showOutput: true,
      refresh: false,
      problem: null,
    };
    const show = { ...base, id: "show", name: "Show", commandLine: "x ${commit} ${branch}", variables: ["commit" as const, "branch" as const] };
    const lint = { ...base, id: "lint", name: "Lint", commandLine: "x ${paths}", variables: ["paths" as const] };
    const all = buildPaletteCommands({
      appState: makeAppState({ selectedRow: { commitId: "c1" } }),
      sidebar: sidebar(),
      tabs: tabs(),
      userCommands: { commands: [show, lint], run },
    });
    const runShow = all.find((command) => command.label === "Run: Show");
    expect(runShow?.disabledReason).toBeUndefined();
    runShow?.run();
    expect(run).toHaveBeenCalledWith(show, { commitId: "c1", branch: "main", refName: null, paths: [] });
    expect(all.find((command) => command.label === "Run: Lint")?.disabledReason).toBe("Needs a file");
  });

  it("in an untrusted VSCode workspace lists every user command as unavailable, saying why (#896)", () => {
    const run = vi.fn();
    const show = {
      id: "show",
      name: "Show",
      commandLine: "x",
      workingDirectory: null,
      targets: [],
      confirm: false,
      showOutput: true,
      refresh: false,
      problem: null,
      variables: [],
    };
    const reason = "Your commands don't run in an untrusted workspace. Trust this workspace to run them.";
    const all = buildPaletteCommands({
      appState: makeAppState(),
      sidebar: sidebar(),
      tabs: tabs(),
      userCommands: { commands: [show], run, blockedReason: reason },
    });
    expect(all.find((command) => command.label === "Run: Show")?.disabledReason).toBe(reason);
    expect(commandsFor(makeAppState(), { userCommands: { commands: [show], run, blockedReason: reason } }).some((command) => command.label === "Run: Show")).toBe(false);
  });

  it("runs a user command on the changed files selected, or the current one (#895)", () => {
    const run = vi.fn();
    const lint = {
      id: "lint",
      name: "Lint",
      commandLine: "x ${paths}",
      workingDirectory: null,
      targets: [],
      confirm: false,
      showOutput: true,
      refresh: false,
      problem: null,
      variables: ["paths" as const],
    };
    const diff = (currentFile: string | null, selection: { staged: boolean; paths: string[] } | null) =>
      ({ currentFile, selection, settings: { ignoreWhitespace: false, showWhitespace: false, syntaxHighlight: true } }) as unknown as NonNullable<CommandContext["diff"]>;
    const palette = (d: NonNullable<CommandContext["diff"]>) =>
      buildPaletteCommands({ appState: makeAppState(), sidebar: sidebar(), tabs: tabs(), diff: d, userCommands: { commands: [lint], run } });
    palette(diff("a.txt", null)).find((command) => command.label === "Run: Lint")?.run();
    expect(run).toHaveBeenLastCalledWith(lint, { commitId: null, branch: "main", refName: null, paths: ["a.txt"] });
    palette(diff("a.txt", { staged: false, paths: ["a.txt", "b.txt"] })).find((command) => command.label === "Run: Lint")?.run();
    expect(run).toHaveBeenLastCalledWith(lint, { commitId: null, branch: "main", refName: null, paths: ["a.txt", "b.txt"] });
  });

  it("lists nothing as unavailable twice when nothing blocks", () => {
    const ids = paletteFor(makeAppState()).map((command) => command.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe("buildCommands", () => {
  it("offers to toggle skip hooks only when commit hooks are installed, even while busy", () => {
    const withHooks = makeAppState({
      headInfo: { headId: "abc", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: ["pre-commit"], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
      skipHooks: false,
      pending: true,
    });
    const command = commandsFor(withHooks).find((c) => c.id === "toggle-skip-hooks");
    expect(command?.label).toBe("Skip hooks for the next commit");
    expect(command?.keywords).toEqual(expect.arrayContaining(["no-verify", "pre-commit"]));
    command?.run();
    expect(withHooks.selectRow).toHaveBeenCalledWith("uncommitted");
    expect(withHooks.setSkipHooks).toHaveBeenCalledWith(true);

    const on = makeAppState({
      headInfo: { headId: "abc", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: ["commit-msg"], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
      skipHooks: true,
    });
    const toggleOff = commandsFor(on).find((c) => c.id === "toggle-skip-hooks");
    expect(toggleOff?.label).toBe("Run hooks for the next commit");
    toggleOff?.run();
    expect(on.setSkipHooks).toHaveBeenCalledWith(false);

    expect(commandsFor(makeAppState()).some((c) => c.id === "toggle-skip-hooks")).toBe(false);
  });

  it("offers Fetch all remotes, Push current branch to… and Delete remote branch… when a remote exists", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);
    const fetchAll = commands.find((command) => command.label === "Fetch all remotes")!;
    expect(fetchAll.keywords).toEqual(expect.arrayContaining(["fetch", "all", "remotes", "prune"]));
    fetchAll.run();
    commands.find((command) => command.label === "Push current branch to…")!.run();
    commands.find((command) => command.label === "Delete remote branch…")!.run();
    expect(appState.fetchAllRemotes).toHaveBeenCalled();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "push", localBranch: "main" });
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "deleteRemoteBranch", remoteName: null, branchName: null });
  });

  it("hides the new remote commands without a remote, and Push current branch to… on a detached HEAD", () => {
    const labels = (overrides: Parameters<typeof makeAppState>[0]) =>
      commandsFor(makeAppState(overrides)).map((command) => command.label);
    expect(labels({ remotes: [] })).not.toContain("Fetch all remotes");
    expect(labels({ remotes: [] })).not.toContain("Push current branch to…");
    expect(labels({ remotes: [] })).not.toContain("Delete remote branch…");
    const detached = labels({
      branches: [],
      headInfo: { headId: "abc", detachedAt: "abc1234", headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
    });
    expect(detached).not.toContain("Push current branch to…");
    expect(detached).toContain("Fetch all remotes");
  });

  it("hides the new remote commands while a repository operation runs", () => {
    const labels = commandsFor(makeAppState({ pending: true })).map((command) => command.label);
    expect(labels).not.toContain("Fetch all remotes");
    expect(labels).not.toContain("Push current branch to…");
    expect(labels).not.toContain("Delete remote branch…");
  });

  it("offers Clean up branches…, which opens its dialog, unless an operation runs (#1318)", () => {
    const appState = makeAppState();
    const command = commandsFor(appState).find((candidate) => candidate.label === "Clean up branches…")!;
    expect(command.group).toBe("Branches");
    expect(command.keywords).toEqual(expect.arrayContaining(["clean", "delete", "merged", "gone", "prune", "branches"]));
    command.run();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "cleanUpBranches" });

    const labels = commandsFor(makeAppState({ pending: true })).map((candidate) => candidate.label);
    expect(labels).not.toContain("Clean up branches…");
  });

  it("offers Apply patch… unless an operation runs, and Save staged changes as patch… with staged files (#448)", () => {
    const appState = makeAppState({ status: [{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" }] });
    const commands = commandsFor(appState);
    commands.find((command) => command.id === "apply-patch")!.run();
    expect(appState.applyPatchFile).toHaveBeenCalled();
    commands.find((command) => command.id === "save-staged-patch")!.run();
    expect(appState.savePatch).toHaveBeenCalledWith({ kind: "Staged" }, "staged.patch");

    const ids = (overrides: Parameters<typeof makeAppState>[0]) => commandsFor(makeAppState(overrides)).map((c) => c.id);
    expect(ids({ pending: true })).not.toContain("apply-patch");
    expect(ids({ status: [] })).not.toContain("save-staged-patch");
  });

  it("offers Apply patch from clipboard… unless an operation runs, and Copy staged changes as patch with staged files (#1321)", () => {
    const appState = makeAppState({ status: [{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" }] });
    const commands = commandsFor(appState);
    const fromClipboard = commands.find((command) => command.id === "apply-patch-from-clipboard")!;
    expect(fromClipboard.label).toBe("Apply patch from clipboard…");
    fromClipboard.run();
    expect(appState.applyPatchFromClipboard).toHaveBeenCalled();
    const copyStaged = commands.find((command) => command.id === "copy-staged-patch")!;
    expect(copyStaged.label).toBe("Copy staged changes as patch");
    copyStaged.run();
    expect(appState.copyPatch).toHaveBeenCalledWith({ kind: "Staged" });

    const ids = (overrides: Parameters<typeof makeAppState>[0]) => commandsFor(makeAppState(overrides)).map((c) => c.id);
    expect(ids({ pending: true })).not.toContain("apply-patch-from-clipboard");
    expect(ids({ status: [] })).not.toContain("copy-staged-patch");
  });

  it("includes a shortcuts command only when a handler is supplied", () => {
    const onShow = vi.fn();
    expect(commandsFor(makeAppState()).some((c) => c.id === "show-shortcuts")).toBe(false);
    const cmd = commandsFor(makeAppState(), { onShowShortcuts: onShow }).find(
      (c) => c.id === "show-shortcuts",
    );
    expect(cmd?.label).toBe("Show keyboard shortcuts");
    cmd?.run();
    expect(onShow).toHaveBeenCalled();
  });

  it("offers Search commits when search commands are given", () => {
    const onSearchCommits = vi.fn();
    expect(commandsFor(makeAppState()).some((c) => c.id === "search-commits")).toBe(false);
    const cmd = commandsFor(makeAppState(), { search: { onSearchCommits } }).find((c) => c.id === "search-commits");
    expect(cmd?.label).toBe("Search commits");
    cmd?.run();
    expect(onSearchCommits).toHaveBeenCalled();
  });

  it("toggles Collapse merges, named for what it does next (#617)", () => {
    const off = makeAppState({ collapseMerges: false });
    const on = makeAppState({ collapseMerges: true });
    const offCmd = commandsFor(off).find((c) => c.id === "toggle-collapse-merges");
    const onCmd = commandsFor(on).find((c) => c.id === "toggle-collapse-merges");

    expect(offCmd?.label).toBe("Collapse merges");
    expect(onCmd?.label).toBe("Show every commit of merged branches");
    offCmd?.run();
    expect(off.setCollapseMerges).toHaveBeenCalledWith(true);
    onCmd?.run();
    expect(on.setCollapseMerges).toHaveBeenCalledWith(false);
  });

  it("includes a Close tab command, grouped under Repositories, only with the tab commands", () => {
    const onClose = vi.fn();
    expect(commandsFor(makeAppState(), { tabs: undefined }).some((c) => c.id === "close-tab")).toBe(false);
    const cmd = commandsFor(makeAppState(), { tabs: tabs({ onCloseActiveRepoTab: onClose }) }).find(
      (c) => c.id === "close-tab",
    );
    expect(cmd?.label).toBe("Close tab");
    expect(cmd?.group).toBe("Repositories");
    cmd?.run();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("omits Close tab while a repository operation is in progress", () => {
    const commands = commandsFor(makeAppState({ pending: true }), { tabs: tabs({ onCloseActiveRepoTab: vi.fn() }) });
    expect(commands.some((c) => c.id === "close-tab")).toBe(false);
  });

  it("adds clone and new-repository commands when app commands are given", () => {
    const onCloneRepository = vi.fn();
    const onNewRepository = vi.fn();
    const commands = commandsFor(makeAppState(), { app: {
      onCloneRepository,
      onNewRepository,
    } });
    commands.find((c) => c.label === "Clone repository…")!.run();
    commands.find((c) => c.label === "New repository…")!.run();
    expect(onCloneRepository).toHaveBeenCalled();
    expect(onNewRepository).toHaveBeenCalled();
  });

  it("omits clone and new-repository commands without app commands", () => {
    const labels = commandsFor(makeAppState()).map((c) => c.label);
    expect(labels).not.toContain("Clone repository…");
  });

  it("includes one switch-branch command per non-current branch", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);
    const switchCommands = commands.filter((c) => c.id.startsWith("switch-branch:"));
    expect(switchCommands).toHaveLength(1);
    expect(switchCommands[0].label).toBe("Switch to feature");
    switchCommands[0].run();
    expect(appState.switchBranch).toHaveBeenCalledWith("feature");
  });

  it("includes fetch/push/push-tags commands per remote", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);
    const fetchCmd = commands.find((c) => c.id === "fetch-remote:origin");
    expect(fetchCmd?.label).toBe("Fetch origin");
    fetchCmd?.run();
    expect(appState.fetchRemote).toHaveBeenCalledWith("origin");

    const pushCmd = commands.find((c) => c.id === "push-branch:origin");
    pushCmd?.run();
    expect(appState.pushCurrentBranch).toHaveBeenCalledWith("origin");

    const pushTagsCmd = commands.find((c) => c.id === "push-tags:origin");
    expect(pushTagsCmd?.label).toBe("Push all tags to origin");
    pushTagsCmd?.run();
    expect(appState.pushTags).toHaveBeenCalledWith("origin", []);
  });

  // AUD-2026-09-05-FE-001: remote-tracking branch Checkout/Set-upstream (BranchTree's
  // `remoteBranchItems`) have no keyboard path at all — their rows only exist in the DOM once the
  // remote's folder is expanded. This command expands that folder so the (now keyboard-focusable)
  // branch rows become reachable, mirroring the existing "navigate instead of mutating directly"
  // pattern below.
  describe("browse-remote-branches", () => {
    it("includes one browse-remote-branches command per remote", () => {
      const commands = commandsFor(makeAppState());
      const command = commands.find((c) => c.id === "browse-remote-branches:origin");
      expect(command?.label).toBe("Browse branches on origin");
    });

    it("asks the sidebar to reveal the remote's folder instead of mutating anything (#494)", () => {
      const appState = makeAppState();
      const sidebarCommands = sidebar();
      const commands = commandsFor(appState, { sidebar: sidebarCommands });
      commands.find((c) => c.id === "browse-remote-branches:origin")?.run();
      expect(sidebarCommands.revealRemote).toHaveBeenCalledWith("origin");
      expect(appState.fetchRemote).not.toHaveBeenCalled();
    });

    it("is omitted without the sidebar commands", () => {
      const commands = commandsFor(makeAppState(), { sidebar: undefined });
      expect(commands.some((c) => c.id.startsWith("browse-remote-branches:"))).toBe(false);
    });

    it("is omitted while a repository operation is in progress", () => {
      const commands = commandsFor(makeAppState({ pending: true }));
      expect(commands.some((c) => c.id.startsWith("browse-remote-branches:"))).toBe(false);
    });
  });

  it("offers each pull strategy, which is remembered and then pulls (#652)", async () => {
    const appState = makeAppState();
    const order: string[] = [];
    vi.mocked(appState.setPullStrategy).mockImplementation(async (strategy) => {
      order.push(`remember ${strategy}`);
    });
    vi.mocked(appState.pullCurrentUpstream).mockImplementation(async () => {
      order.push("pull");
    });
    const commands = commandsFor(appState);
    const labels = ["Merge", "Rebase", "FastForwardOnly"].map(
      (strategy) => commands.find((c) => c.id === `pull-strategy:${strategy}`)?.label,
    );
    expect(labels).toEqual(["Pull with merge", "Pull with rebase", "Pull, fast-forward only"]);
    commands.find((c) => c.id === "pull-strategy:Rebase")!.run();
    await vi.waitFor(() => expect(order).toEqual(["remember Rebase", "pull"]));
    expect(commandsFor(makeAppState({ upstream: null })).some((c) => c.id.startsWith("pull-strategy:"))).toBe(false);
  });

  it("only includes pull when an upstream is set", () => {
    const withUpstream = commandsFor(makeAppState());
    expect(withUpstream.some((c) => c.id === "pull")).toBe(true);

    const withoutUpstream = commandsFor(makeAppState({ upstream: null }));
    expect(withoutUpstream.some((c) => c.id === "pull")).toBe(false);
  });

  it("only includes rebase continue/abort while a rebase is in progress", () => {
    const noRebase = commandsFor(makeAppState());
    expect(noRebase.some((c) => c.id === "rebase-continue")).toBe(false);

    const withRebase = commandsFor(makeAppState({ rebaseProgress: { currentStep: 1, totalSteps: 3 } }));
    expect(withRebase.some((c) => c.id === "rebase-continue")).toBe(true);
    expect(withRebase.some((c) => c.id === "rebase-abort")).toBe(true);
  });

  it("omits Continue rebase while the rebase is interrupted but keeps Abort", () => {
    const rebase = { branch: "main", onto: "o", currentStep: 1, totalSteps: 3, editing: null, splitParts: 0, health: { kind: "Diverged" as const, reason: "HeadMoved" as const } };
    const base = makeAppState().state.headInfo;
    const commands = commandsFor(makeAppState({ rebaseProgress: { currentStep: 1, totalSteps: 3 }, headInfo: { ...base, rebase } }));
    expect(commands.some((c) => c.id === "rebase-continue")).toBe(false);
    expect(commands.some((c) => c.id === "rebase-abort")).toBe(true);
  });

  it("only includes abort merge while a merge is in progress", () => {
    const noMerge = commandsFor(makeAppState());
    expect(noMerge.some((c) => c.id === "merge-abort")).toBe(false);

    const withMerge = commandsFor(makeAppState({ mergeMessage: "Merge branch" }));
    expect(withMerge.some((c) => c.id === "merge-abort")).toBe(true);
  });

  it("offers no Abort merge for a rebase started in a terminal, though git wrote MERGE_MSG (#263)", () => {
    const base = makeAppState().state.headInfo;
    const commands = commandsFor(makeAppState({
        headInfo: {
          ...base,
          terminalRebase: { kind: "Rebase", branch: "topic", onto: "abc", currentStep: 1, totalSteps: 2 },
        },
        mergeMessage: "t1",
      }));
    expect(commands.some((c) => c.id === "merge-abort")).toBe(false);
    expect(commands.some((c) => c.id === "rebase-abort" || c.id === "rebase-continue")).toBe(false);
  });

  it("offers Abort (no Continue) for a cherry-pick started in a terminal (#258, #253)", () => {
    const base = makeAppState().state.headInfo;
    const terminalSequence = {
      kind: "Revert" as const,
      pausedOnConflict: false,
      startedAt: "abc",
      startedAtSummary: "X",
      rewinds: true,
      commitsToRemove: 1,
    };
    const appState = makeAppState({ headInfo: { ...base, terminalSequence } });
    const commands = commandsFor(appState);
    const abort = commands.find((c) => c.id === "abort-sequence");
    expect(abort?.label).toBe("Abort revert");
    expect(commands.some((c) => c.id === "continue-sequence")).toBe(false);
    abort?.run();
    expect(appState.abortSequence).toHaveBeenCalled();

    // Its paused step: the same Abort, not "Abort merge" (which would end only the step).
    const paused = commandsFor(makeAppState({
        headInfo: { ...base, operation: "Revert", terminalSequence: { ...terminalSequence, pausedOnConflict: true } },
        mergeMessage: "Revert",
      }));
    expect(paused.find((c) => c.id === "abort-sequence")?.label).toBe("Abort revert");
    expect(paused.some((c) => c.id === "merge-abort")).toBe(false);

    // A merge started during it is a plain merge.
    const merging = commandsFor(makeAppState({ headInfo: { ...base, operation: "Merge", terminalSequence }, mergeMessage: "Merge" }));
    expect(merging.some((c) => c.id === "merge-abort")).toBe(true);
    expect(merging.some((c) => c.id === "abort-sequence")).toBe(false);
  });

  it("offers Continue/Abort for a stopped cherry-pick or revert sequence, and hides other operations", () => {
    const none = commandsFor(makeAppState());
    expect(none.some((c) => c.id === "continue-sequence" || c.id === "abort-sequence")).toBe(false);

    const base = makeAppState();
    const appState = makeAppState({
      headInfo: {
        ...base.state.headInfo,
        operation: "Revert",
        sequence: { kind: "Revert", currentStep: 2, totalSteps: 3, currentCommit: "c" },
      },
      mergeMessage: "Revert \"x\"",
    });
    const commands = commandsFor(appState);
    const cont = commands.find((c) => c.id === "continue-sequence");
    const abort = commands.find((c) => c.id === "abort-sequence");
    expect(cont?.label).toBe("Continue revert");
    expect(abort?.label).toBe("Abort revert");
    // The plain "Abort merge" would abort only the paused step's git state.
    expect(commands.some((c) => c.id === "merge-abort")).toBe(false);
    expect(commands.some((c) => c.id === "pull")).toBe(false);
    cont?.run();
    abort?.run();
    expect(appState.continueSequence).toHaveBeenCalled();
    expect(appState.abortSequence).toHaveBeenCalled();

    const picking = commandsFor(makeAppState({
        headInfo: { ...base.state.headInfo, sequence: { kind: "CherryPick", currentStep: 1, totalSteps: 2, currentCommit: "c" } },
      }));
    expect(picking.find((c) => c.id === "continue-sequence")?.label).toBe("Continue cherry-pick");
    expect(picking.find((c) => c.id === "abort-sequence")?.label).toBe("Abort cherry-pick");
  });

  it("includes apply/drop per stash", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);
    const applyCmd = commands.find((c) => c.id === "apply-stash:0");
    expect(applyCmd?.label).toBe("Apply stash: WIP");
    applyCmd?.run();
    expect(appState.applyStash).toHaveBeenCalledWith(0, true);

    expect(commands.some((c) => c.id === "drop-stash:0")).toBe(true);
    // Only a stash that recorded staged changes has the unstaged variants (#657).
    expect(commands.some((c) => c.id.startsWith("apply-stash-unstaged:"))).toBe(false);
    expect(commands.some((c) => c.id.startsWith("pop-stash-unstaged:"))).toBe(false);
  });

  it("offers Apply and Pop as unstaged for a stash with staged changes", () => {
    const appState = makeAppState({
      stashes: [{ index: 0, message: "On main: wip", commitId: "ccc", branch: "main", timestamp: 1700000000, fileCount: 2, hasStagedChanges: true }],
    });
    const commands = commandsFor(appState);

    const apply = commands.find((c) => c.id === "apply-stash-unstaged:0");
    expect(apply?.label).toBe("Apply stash as unstaged: wip");
    apply?.run();
    expect(appState.applyStash).toHaveBeenCalledWith(0, false);
    const pop = commands.find((c) => c.id === "pop-stash-unstaged:0");
    expect(pop?.label).toBe("Pop stash as unstaged: wip");
    pop?.run();
    expect(appState.popStash).toHaveBeenCalledWith(0, false);
    expect(commands.find((c) => c.id === "show-stash:0")?.label).toBe("Show stash: wip");
  });

  it("offers merge-branch per non-current local branch and omits it while an operation runs", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);
    const merge = commands.find((c) => c.id === "merge-branch:feature");
    expect(merge?.label).toBe("Merge feature into current branch…");
    expect(commands.some((c) => c.id === "merge-branch:main")).toBe(false);
    merge?.run();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "merge", branchName: "feature" });

    const merging = commandsFor(makeAppState({ mergeMessage: "Merge branch" }));
    expect(merging.some((c) => c.id.startsWith("merge-branch:"))).toBe(false);
  });

  // #619
  it("offers rebase-onto per non-current local branch with its full ref, absent when detached or busy", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);
    const rebase = commands.find((c) => c.id === "rebase-onto-branch:feature");
    expect(rebase?.label).toBe("Rebase current branch onto feature…");
    expect(rebase?.group).toBe("Branches");
    expect(commands.some((c) => c.id === "rebase-onto-branch:main")).toBe(false);
    rebase?.run();
    expect(appState.openRebasePlanner).toHaveBeenCalledWith("refs/heads/feature");

    const merging = commandsFor(makeAppState({ mergeMessage: "Merge branch" }));
    expect(merging.some((c) => c.id.startsWith("rebase-onto-branch:"))).toBe(false);

    const detached = commandsFor(
      makeAppState({
        branches: [
          { name: "main", isCurrent: false },
          { name: "feature", isCurrent: false },
        ],
        headInfo: { ...appState.state.headInfo, detachedAt: "abc1234" },
      }),
    );
    expect(detached.some((c) => c.id.startsWith("rebase-onto-branch:"))).toBe(false);
  });

  it("offers stash all and stash with options", () => {
    const appState = makeAppState({ status: [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }] });
    const commands = commandsFor(appState);
    const all = commands.find((c) => c.id === "save-stash");
    expect(all?.label).toBe("Stash all changes");
    all?.run();
    expect(appState.saveStash).toHaveBeenCalledWith();
    const withOptions = commands.find((c) => c.id === "stash-with-options");
    expect(withOptions?.label).toBe("Stash…");
    withOptions?.run();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "stash", paths: [] });
  });

  it("offers show and pop per stash", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);
    const show = commands.find((c) => c.id === "show-stash:0");
    expect(show?.label).toBe("Show stash: WIP");
    show?.run();
    expect(appState.selectRow).toHaveBeenCalledWith({ commitId: "ccc" });
    const pop = commands.find((c) => c.id === "pop-stash:0");
    expect(pop?.label).toBe("Pop stash: WIP");
    pop?.run();
    expect(appState.popStash).toHaveBeenCalledWith(0, true);
  });

  it("groups merge and stash commands", () => {
    expect(groupOf("merge-branch:feature")).toBe("Branches");
    for (const id of ["stash-with-options", "stash-current-file", "show-stash:0", "pop-stash:0"]) {
      expect(groupOf(id)).toBe("Stash");
    }
  });

  // #561: like the Worktrees panel, the palette opens the main worktree too, never removes it.
  it("offers to open the main worktree, not to remove it", () => {
    const appState = makeAppState();
    const onOpenRepoTab = vi.fn();
    const commands = commandsFor(appState, { tabs: tabs({ onOpenRepoTab: onOpenRepoTab }) });
    const openMain = commands.find((c) => c.id === "open-worktree:/repo");
    expect(openMain?.label).toBe("Open main worktree in new tab");
    openMain?.run();
    expect(onOpenRepoTab).toHaveBeenCalledWith("/repo");
    expect(commands.some((c) => c.id === "remove-worktree:main")).toBe(false);

    const openCmd = commands.find((c) => c.id === "open-worktree:/repo-wt1");
    expect(openCmd?.label).toBe("Open worktree wt1 in new tab");
  });

  it("opening a worktree calls onOpenRepoTab instead of a state mutation", () => {
    const appState = makeAppState({
      worktrees: [{ name: "feature", path: "/repos/feature-wt", head: "abc123", isMain: false, isLocked: false, isPrunable: false }],
    });
    const onOpenRepoTab = vi.fn();
    const commands = commandsFor(appState, { tabs: tabs({ onOpenRepoTab: onOpenRepoTab, onSwitchRepoTab: vi.fn() }) });

    const openCommand = commands.find((c) => c.id === "open-worktree:/repos/feature-wt");
    openCommand?.run();
    expect(onOpenRepoTab).toHaveBeenCalledWith("/repos/feature-wt");
  });

  it("includes a Switch to <repo> command for every other open repo", () => {
    const appState = makeAppState();
    const otherRepos = [
      { path: "/repos/widget", displayName: "widget", alias: null, workspaceId: null },
      { path: "/repos/gadget", displayName: "gadget", alias: null, workspaceId: null },
    ];
    const onSwitchRepoTab = vi.fn();
    const commands = commandsFor(appState, { tabs: tabs({ onOpenRepoTab: vi.fn(), otherOpenRepos: otherRepos, onSwitchRepoTab: onSwitchRepoTab }) });

    const widgetCommand = commands.find((c) => c.id === "switch-repo:/repos/widget");
    expect(widgetCommand?.label).toBe("Switch to widget");
    widgetCommand?.run();
    expect(onSwitchRepoTab).toHaveBeenCalledWith("/repos/widget");
  });

  it("splits submodule commands by initialized state", () => {
    const commands = commandsFor(makeAppState());
    const initCmd = commands.find((c) => c.id === "init-submodule:libs/a");
    expect(initCmd?.label).toBe("Initialize submodule libs/a");
    initCmd?.run();

    const updateCmd = commands.find((c) => c.id === "update-submodule:libs/b");
    expect(updateCmd?.label).toBe("Update submodule libs/b");
    updateCmd?.run();

    expect(commands.some((c) => c.id === "init-submodule:libs/b")).toBe(false);
    expect(commands.some((c) => c.id === "update-submodule:libs/a")).toBe(false);
  });

  it("offers Add submodule… and the Submodules section's actions, plain and recursive (#1258, #1262)", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);

    const add = commands.find((c) => c.id === "add-submodule");
    expect(add?.label).toBe("Add submodule…");
    add?.run();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "addSubmodule" });

    const actions = [
      ["sync-submodules", "Sync submodules", appState.syncSubmodules, false],
      ["sync-submodules-recursively", "Sync submodules recursively", appState.syncSubmodules, true],
      ["init-all-submodules", "Initialize all submodules", appState.initAllSubmodules, false],
      ["init-all-submodules-recursively", "Initialize all submodules recursively", appState.initAllSubmodules, true],
      ["update-all-submodules", "Update all submodules", appState.updateAllSubmodules, false],
      ["update-all-submodules-recursively", "Update all submodules recursively", appState.updateAllSubmodules, true],
    ] as const;
    for (const [id, label, action, recursive] of actions) {
      const command = commands.find((c) => c.id === id);
      expect(command?.label).toBe(label);
      expect(command?.keywords).toEqual(expect.arrayContaining(["submodule"]));
      command?.run();
      expect(action).toHaveBeenLastCalledWith(recursive);
    }
  });

  it("offers Add submodule… but no section action while there are no submodules (#1262)", () => {
    const ids = commandsFor(makeAppState({ submodules: [] })).map((c) => c.id);
    expect(ids).toContain("add-submodule");
    expect(ids.some((id) => /^(sync|init-all|update-all)-submodules/.test(id))).toBe(false);
  });

  it.each([
    ["pending", { pending: true }],
    ["merge in progress", { mergeMessage: "Merge branch" }],
  ] as const)("offers no submodule action while %s (#1258, #1262)", (_label, overrides) => {
    const ids = commandsFor(makeAppState(overrides)).map((c) => c.id);
    expect(ids.some((id) => /^(add-submodule|sync-submodules|init-all-submodules|update-all-submodules)/.test(id))).toBe(
      false,
    );
  });

  it("opens a checked-out submodule's folder in a new tab, and offers nothing to open for one that isn't", () => {
    const onOpenRepoTab = vi.fn();
    const commands = commandsFor(makeAppState(), { tabs: tabs({ onOpenRepoTab: onOpenRepoTab, onSwitchRepoTab: vi.fn() }) });

    const openCmd = commands.find((c) => c.id === "open-submodule:libs/b");
    expect(openCmd?.label).toBe("Open submodule libs/b in new tab");
    expect(openCmd?.keywords).toEqual(expect.arrayContaining(["submodule", "open", "tab", "libs/b"]));
    openCmd?.run();
    expect(onOpenRepoTab).toHaveBeenCalledWith("/repo/libs/b");

    // Not checked out: the palette keeps offering "Initialize submodule libs/a" instead.
    expect(commands.some((c) => c.id === "open-submodule:libs/a")).toBe(false);
  });

  it("emits no per-entry restore-reflog commands, regardless of reflog size", () => {
    // state.reflog holds as many entries of the selected reference's reflog as
    // its pages loaded (#1161) — a per-entry command would grow with them. Restoring is
    // reachable only via the single "Go to Reflog" navigate command.
    const manyEntries = Array.from({ length: 500 }, (_, i) => ({
      reference: "HEAD@{0}",
      oldId: "aaa",
      newId: `${i}`.padStart(40, "0"),
      committerName: "Test",
      committerEmail: "test@example.com",
      timestamp: i,
      message: "commit: test",
      summary: null,
    }));
    const commands = commandsFor(makeAppState({ reflog: manyEntries }));
    expect(commands.some((c) => c.id.startsWith("restore-reflog:"))).toBe(false);
    expect(commands.filter((c) => c.id === "go-to:Reflog")).toHaveLength(1);
  });

  describe("destructive commands navigate instead of mutating directly", () => {
    // #494: through the sidebar's reveal requests, which the owning sections handle
    // (`useSidebarReveal`), never by looking up the rendered sidebar.
    function run(id: string) {
      const appState = makeAppState();
      const sidebarCommands = sidebar();
      const command = commandsFor(appState, { sidebar: sidebarCommands }).find((c) => c.id === id);
      expect(command).toBeDefined();
      command?.run();
      return { appState, command, revealSection: sidebarCommands.revealSection };
    }

    // #993, #990: the panel's own confirmation, opened as a workspace dialog.
    it("delete-tag opens the tag's delete confirmation instead of calling deleteTag", () => {
      const { appState, command } = run("delete-tag:v1.0");
      expect(command?.label).toBe("Delete tag v1.0…");
      expect(appState.openDialog).toHaveBeenCalledWith({ kind: "deleteTag", tagName: "v1.0" });
      expect(appState.deleteTag).not.toHaveBeenCalled();
    });

    // #1300: the name comes from the dialog.
    it("branch-from-stash opens the Branch from stash dialog", () => {
      const { appState, command } = run("branch-from-stash:0");
      expect(command?.label).toBe("Branch from stash: WIP…");
      expect(appState.openDialog).toHaveBeenCalledWith({ kind: "branchFromStash", commitId: "ccc" });
    });

    it("drop-stash opens the stash's drop confirmation instead of dropping", () => {
      const { appState, command } = run("drop-stash:0");
      expect(command?.label).toBe("Drop stash: WIP…");
      expect(appState.openDialog).toHaveBeenCalledWith({ kind: "dropStash", commitId: "ccc" });
      expect(appState.dropStash).not.toHaveBeenCalled();
    });

    it("remove-worktree opens the worktree's remove confirmation instead of calling removeWorktree", () => {
      const { appState, command } = run("remove-worktree:wt1");
      expect(command?.label).toBe("Remove worktree wt1…");
      expect(appState.openDialog).toHaveBeenCalledWith({ kind: "removeWorktree", name: "wt1" });
      expect(appState.removeWorktree).not.toHaveBeenCalled();
    });

    it("go-to:Reflog (the only reflog affordance left) reveals the Reflog section instead of calling restoreReflogEntry", () => {
      const { appState, revealSection } = run("go-to:Reflog");
      expect(revealSection).toHaveBeenCalledWith("reflog");
      expect(appState.restoreReflogEntry).not.toHaveBeenCalled();
    });

    it.each([
      ["go-to:Branches", "branches"],
      ["go-to:Stashes", "stash"],
      ["go-to:Worktrees", "worktree"],
      ["go-to:Submodules", "submodule"],
      ["go-to:Tags", "tags"],
      ["go-to:Pull Requests", "pullRequests"],
    ])("%s reveals the %s section", (id, section) => {
      expect(run(id).revealSection).toHaveBeenCalledWith(section);
    });

    it("are omitted without the sidebar commands", () => {
      const ids = commandsFor(makeAppState(), { sidebar: undefined }).map((c) => c.id);
      for (const prefix of ["delete-tag:", "drop-stash:", "remove-worktree:", "go-to:"]) {
        expect(ids.some((id) => id.startsWith(prefix))).toBe(false);
      }
    });
  });

  describe("repositoryOperationDisabled guard", () => {
    const guardedStates: [string, Partial<UseAppStateResult["state"]>][] = [
      ["pending", { pending: true }],
      [
        "transfer in progress",
        {
          transfer: {
            operationId: "op-1",
            operation: "Fetch",
            phase: "Receiving",
            errorKind: null,
            current: 1,
            total: 2,
            receivedBytes: 100,
            message: null,
            hookOutput: null,
          },
        },
      ],
      ["merge in progress", { mergeMessage: "Merge branch" }],
      ["rebase in progress", { rebaseProgress: { currentStep: 1, totalSteps: 3 } }],
    ];

    it.each(guardedStates)(
      "omits mutating command families while %s, but keeps escape hatches, refresh, and go-to navigation",
      (_label, overrides) => {
        const commands = commandsFor(makeAppState(overrides));
        const ids = commands.map((c) => c.id);

        // Mutating families must be entirely absent, not merely disabled.
        expect(ids.some((id) => id.startsWith("switch-branch:"))).toBe(false);
        expect(ids.some((id) => id.startsWith("fetch-remote:"))).toBe(false);
        expect(ids.some((id) => id.startsWith("push-branch:"))).toBe(false);
        expect(ids.some((id) => id.startsWith("push-tags:"))).toBe(false);
        expect(ids).not.toContain("pull");
        expect(ids.some((id) => id.startsWith("delete-tag:"))).toBe(false);
        expect(ids.some((id) => id.startsWith("delete-remote-tag:"))).toBe(false);
        expect(ids.some((id) => /^(edit-remote|manage-credentials|remove-remote|checkout-tag):/.test(id))).toBe(false);
        expect(ids.some((id) => id.startsWith("open-worktree:"))).toBe(false);
        expect(ids.some((id) => id.startsWith("remove-worktree:"))).toBe(false);
        expect(ids).not.toContain("prune-worktrees");
        expect(ids.some((id) => id.startsWith("init-submodule:"))).toBe(false);
        expect(ids.some((id) => id.startsWith("update-submodule:"))).toBe(false);
        expect(ids.some((id) => id.startsWith("open-submodule:"))).toBe(false);
        expect(ids.some((id) => id.startsWith("apply-stash:"))).toBe(false);
        // Dropping a stash is blocked only by an action in flight or a transfer (#521, #509).
        const busy = "pending" in overrides || "transfer" in overrides;
        expect(ids.some((id) => id.startsWith("drop-stash:"))).toBe(!busy);

        // Escape hatches and pure navigation stay available in every guarded state.
        expect(ids).toContain("refresh");
        expect(ids).toContain("show-stash:0");
        expect(ids).toContain("add-remote");
        for (const title of [
          "Branches",
          "Stashes",
          "Worktrees",
          "Submodules",
          "Reflog",
          "Tags",
          "Pull Requests",
        ]) {
          expect(ids).toContain(`go-to:${title}`);
        }
      },
    );

    it("keeps merge-abort available while a merge is in progress, even though it mutates state", () => {
      const commands = commandsFor(makeAppState({ mergeMessage: "Merge branch" }));
      expect(commands.some((c) => c.id === "merge-abort")).toBe(true);
    });

    it("keeps rebase-continue/rebase-abort available while a rebase is in progress", () => {
      const commands = commandsFor(makeAppState({ rebaseProgress: { currentStep: 1, totalSteps: 3 } }));
      expect(commands.some((c) => c.id === "rebase-continue")).toBe(true);
      expect(commands.some((c) => c.id === "rebase-abort")).toBe(true);
    });

    // DiffPane's Stash button and the palette share `stashBlockReason` (#495).
    const modified = [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const }];
    it.each<[string, Partial<UseAppStateResult["state"]>]>([
      ["an action is pending", { pending: true }],
      ["a merge is in progress", { mergeMessage: "Merge branch" }],
    ])("keeps the stash commands while %s, like DiffPane's Stash button", (_label, overrides) => {
      const ids = commandsFor(makeAppState({ status: modified, ...overrides })).map((c) => c.id);
      expect(ids).toContain("save-stash");
      expect(ids).toContain("stash-with-options");
    });

    it.each<[string, Partial<UseAppStateResult["state"]>]>([
      ["there are no changes", { status: [] }],
      ["a rebase is in progress", { status: modified, rebaseProgress: { currentStep: 1, totalSteps: 3 } }],
      [
        "a cherry-pick sequence is paused",
        { status: modified, headInfo: { ...makeAppState().state.headInfo, sequence: { kind: "CherryPick", currentStep: 1, totalSteps: 2, currentCommit: "c1" } } },
      ],
      [
        "a terminal rebase is paused",
        { status: modified, headInfo: { ...makeAppState().state.headInfo, terminalRebase: { kind: "Rebase", branch: "topic", onto: "c1", currentStep: 1, totalSteps: 2 } } },
      ],
    ])("omits the stash commands while %s, like DiffPane's Stash button", (_label, overrides) => {
      const ids = commandsFor(makeAppState(overrides), { diff: {
        settings: { ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto", algorithm: "Default", showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 },
        update: vi.fn(),
        currentFile: "a.txt",
        requestDiscardCurrentFile: vi.fn(),
        requestDiscardAllUnstaged: vi.fn(),
        openCurrentFileHistory: vi.fn(),
      } }).map((c) => c.id);
      expect(ids).not.toContain("save-stash");
      expect(ids).not.toContain("stash-with-options");
      expect(ids).not.toContain("stash-current-file");
    });
  });

  it("always includes exactly one go-to command per sidebar section", () => {
    const commands = commandsFor(makeAppState());
    const goToCommands = commands.filter((c) => c.id.startsWith("go-to:"));
    expect(goToCommands.map((c) => c.label).sort()).toEqual(
      [
        "Go to Branches",
        "Go to Pull requests",
        "Go to Reflog",
        "Go to Stashes",
        "Go to Submodules",
        "Go to Tags",
        "Go to Worktrees",
      ].sort(),
    );
  });

  it("keeps the go-to id of a renamed section, so palette recents survive the rename (#320)", () => {
    const command = commandsFor(makeAppState()).find((c) => c.label === "Go to Pull requests");
    expect(command?.id).toBe("go-to:Pull Requests");
  });

  it("no longer emits a separate 'Go to Remotes' command (folded into Branches)", () => {
    const commands = commandsFor(makeAppState());
    expect(commands.find((c) => c.id === "go-to:Remotes")).toBeUndefined();
    expect(commands.find((c) => c.id === "go-to:Branches")).toBeDefined();
  });

  describe("hidden sidebar panels", () => {
    // The sidebar panel-visibility toggles (a separate, already-merged task) fully unmount a
    // hidden panel rather than just CSS-hiding it. Without this filtering, every command that
    // navigates to or names something in a hidden panel became a dead no-op: the hidden section
    // isn't there to handle the reveal request.
    const allVisible = { stash: true, worktree: true, submodule: true, reflog: true, tags: true, pullRequests: true };

    it("omits 'Go to <Panel>' for a panel whose visibility is false", () => {
      const commands = commandsFor(makeAppState(), { sidebar: sidebar({ ...allVisible, tags: false }), tabs: tabs({ onOpenRepoTab: vi.fn(), onSwitchRepoTab: vi.fn() }) });
      expect(commands.some((c) => c.id === "go-to:Tags")).toBe(false);
      // Unaffected sections keep their command.
      expect(commands.some((c) => c.id === "go-to:Stashes")).toBe(true);
    });

    it("keeps 'Go to Branches' even though Branches has no visibility toggle", () => {
      const commands = commandsFor(makeAppState(), { sidebar: sidebar({ ...allVisible, tags: false }), tabs: tabs({ onOpenRepoTab: vi.fn(), onSwitchRepoTab: vi.fn() }) });
      expect(commands.some((c) => c.id === "go-to:Branches")).toBe(true);
    });

    it("omits per-tag delete commands while the Tags panel is hidden", () => {
      const commands = commandsFor(makeAppState(), { sidebar: sidebar({ ...allVisible, tags: false }), tabs: tabs({ onOpenRepoTab: vi.fn(), onSwitchRepoTab: vi.fn() }) });
      expect(commands.some((c) => c.id.startsWith("delete-tag:"))).toBe(false);
    });

    it("omits per-stash apply/drop commands while the Stashes panel is hidden", () => {
      const commands = commandsFor(makeAppState(), { sidebar: sidebar({ ...allVisible, stash: false }), tabs: tabs({ onOpenRepoTab: vi.fn(), onSwitchRepoTab: vi.fn() }) });
      expect(commands.some((c) => c.id.startsWith("apply-stash:"))).toBe(false);
      expect(commands.some((c) => c.id.startsWith("drop-stash:"))).toBe(false);
    });

    it("omits per-worktree commands while the Worktrees panel is hidden", () => {
      const commands = commandsFor(makeAppState(), { sidebar: sidebar({ ...allVisible, worktree: false }), tabs: tabs({ onOpenRepoTab: vi.fn(), onSwitchRepoTab: vi.fn() }) });
      expect(commands.some((c) => c.id.startsWith("open-worktree:"))).toBe(false);
      expect(commands.some((c) => c.id.startsWith("remove-worktree:"))).toBe(false);
    });

    it("omits per-submodule commands while the Submodules panel is hidden", () => {
      const commands = commandsFor(makeAppState(), { sidebar: sidebar({ ...allVisible, submodule: false }), tabs: tabs({ onOpenRepoTab: vi.fn(), onSwitchRepoTab: vi.fn() }) });
      expect(commands.some((c) => c.id.startsWith("init-submodule:"))).toBe(false);
      expect(commands.some((c) => c.id.startsWith("update-submodule:"))).toBe(false);
      expect(commands.some((c) => c.id.startsWith("open-submodule:"))).toBe(false);
    });

    it("defaults to every panel visible when no panelVisibility argument is passed", () => {
      const commands = commandsFor(makeAppState());
      expect(commands.some((c) => c.id === "go-to:Tags")).toBe(true);
      expect(commands.some((c) => c.id.startsWith("delete-tag:"))).toBe(true);
    });
  });

  it("emits an Add remote command that opens the add-remote draft", () => {
    const appState = makeAppState();
    const commands = commandsFor(appState);
    const addRemote = commands.find((c) => c.id === "add-remote");
    expect(addRemote).toBeDefined();
    addRemote?.run();
    expect(appState.openAddRemoteDraft).toHaveBeenCalledOnce();
  });

  // #509: like "Create tag…", it only opens the form, whose Add remote button carries the busy rule.
  it("offers Add remote while a repository operation is in progress, as the Add menu does", () => {
    const appState = makeAppState({ pending: true });
    const commands = commandsFor(appState);
    expect(commands.find((c) => c.id === "add-remote")).toBeDefined();
  });
});

describe("filterAndSortCommands", () => {
  const commands: PickerItem[] = [
    { id: "a", label: "Switch to main", keywords: ["branch", "switch", "main"], run: vi.fn() },
    { id: "b", label: "Switch to feature", keywords: ["branch", "switch", "feature"], run: vi.fn() },
    { id: "c", label: "Fetch origin", keywords: ["fetch", "remote", "origin"], run: vi.fn() },
  ];

  it("returns everything, unranked-but-stable, for an empty query", () => {
    expect(filterAndSortCommands(commands, "")).toHaveLength(3);
  });

  it("ranks a label-prefix match above a substring-only match", () => {
    const withPrefixAndSubstring: PickerItem[] = [
      { id: "x", label: "Fetch origin", keywords: [], run: vi.fn() },
      { id: "y", label: "Switch to origin-backup", keywords: [], run: vi.fn() },
    ];
    const results = filterAndSortCommands(withPrefixAndSubstring, "fetch");
    expect(results[0].id).toBe("x");
  });

  it("matches on keywords, not just the label", () => {
    const results = filterAndSortCommands(commands, "checkout");
    expect(results).toHaveLength(0); // "checkout" isn't a keyword here — sanity check the negative case
    const results2 = filterAndSortCommands(commands, "origin");
    expect(results2.map((c) => c.id)).toContain("c");
  });

  it("excludes commands with no match at all", () => {
    const results = filterAndSortCommands(commands, "zzz-no-match");
    expect(results).toHaveLength(0);
  });

  it("matches the words in any order, and letters in order (#644)", () => {
    expect(filterAndSortCommands(commands, "main sw").map((c) => c.id)).toEqual(["a"]);
    expect(filterAndSortCommands(commands, "ftch").map((c) => c.id)).toEqual(["c"]);
  });

  it("caps a filtered list but not the empty query's full list (#644)", () => {
    const many: PickerItem[] = Array.from({ length: 80 }, (_, i) => ({
      id: `cmd-${i}`,
      label: `Command ${i}`,
      keywords: [],
      run: vi.fn(),
    }));
    expect(filterAndSortCommands(many, "")).toHaveLength(80);
    expect(filterAndSortCommands(many, "command")).toHaveLength(50);
  });
});

describe("recordCommandUsed / loadRecentCommandIds", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("persists used command ids, most recent first, deduplicated", () => {
    recordCommandUsed("a");
    recordCommandUsed("b");
    recordCommandUsed("a");
    expect(loadRecentCommandIds()).toEqual(["a", "b"]);
  });

  it("returns an empty array when nothing is stored", () => {
    expect(loadRecentCommandIds()).toEqual([]);
  });
});

describe("history commands", () => {
  const HISTORY_IDS = [
    "cherry-pick-selected",
    "revert-selected",
    "checkout-selected",
    "create-tag-selected",
    "create-tag-head",
    "reset-selected",
    "amend-last-commit",
    "force-push",
  ];
  const graphCommit = (id: string, parentIds: string[]) => ({
    id,
    shortId: id,
    summary: `commit ${id}`,
    authorName: "Test",
    authorEmail: "test@example.com",
    timestamp: 0,
    parentIds,
    branchRefs: [],
    remoteBranchRefs: [],
  });
  const historyState: Partial<AppState> = {
    selectedRow: { commitId: "c2" },
    commits: [graphCommit("c1", ["c2"]), graphCommit("c2", [])],
    headInfo: { headId: "c1", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
  };
  // RepoWorkspace's commit actions: the menu's own (#507).
  const makeCommitCommands = () => ({ onCherryPick: vi.fn(), onRevert: vi.fn(), onChooseParent: vi.fn(), onReset: vi.fn() });
  const buildWithCommitCommands = (
    appState: UseAppStateResult,
    commitCommands: ReturnType<typeof makeCommitCommands> = makeCommitCommands(),
    onCloseActiveRepoTab?: () => void,
  ) =>
    commandsFor(appState, { tabs: tabs({ onCloseActiveRepoTab: onCloseActiveRepoTab }), commit: commitCommands });

  // #1260: the commit menu's "Hide branches at this commit" / "Show only branches at this commit".
  it("hides or shows only the selected commit's branches, and shows all again", () => {
    const tip = { ...graphCommit("c2", []), branchRefs: ["topic"], remoteBranchRefs: ["origin/topic"] };
    const other = { ...graphCommit("c1", ["c2"]), remoteBranchRefs: ["origin/main"] };
    const appState = makeAppState({ ...historyState, commits: [other, tip] });
    const commands = commandsFor(appState);
    const find = (id: string) => commands.find((command) => command.id === id);

    expect(find("hide-branches-selected")?.label).toBe("Hide branches at this commit");
    expect(find("show-only-branches-selected")?.label).toBe("Show only branches at this commit");
    expect(find("show-all-branches")).toBeUndefined();
    find("hide-branches-selected")!.run();
    expect(appState.hideGraphBranchesAt).toHaveBeenCalledWith(
      { local: ["topic"], remote: ["origin/topic"] },
      ["origin/main", "origin/topic"],
    );
    find("show-only-branches-selected")!.run();
    expect(appState.showOnlyGraphBranchesAt).toHaveBeenCalledWith({ local: ["topic"], remote: ["origin/topic"] });

    const filtered = makeAppState({ ...historyState, graphSelection: { local: ["main"], remote: null } });
    const showAll = commandsFor(filtered).find((command) => command.id === "show-all-branches");
    expect(showAll?.label).toBe("Show all branches");
    showAll!.run();
    expect(filtered.showAllGraphBranches).toHaveBeenCalled();
  });

  it("exports the selected commit as an archive, also while an operation runs (#1303)", () => {
    for (const overrides of [{}, { mergeMessage: "Merge x" }]) {
      const appState = makeAppState({ ...historyState, ...overrides });
      const command = commandsFor(appState).find((c) => c.id === "export-archive-selected");
      expect(command?.label).toBe("Export c2 as archive…");
      command!.run();
      expect(appState.openDialog).toHaveBeenCalledWith({ kind: "exportArchive", commitId: "c2", label: null, folder: null });
    }
    const nothingSelected = makeAppState({ ...historyState, selectedRow: "uncommitted" });
    expect(commandsFor(nothingSelected).map((c) => c.id)).not.toContain("export-archive-selected");
  });

  it("opens the selected commit on its forge and copies its link, also while an operation runs (#1347)", () => {
    const forgeLinks = {
      remotes: [],
      web: { provider: "GitLab" as const, url: "https://gitlab.com/g/app" },
      name: "GitLab",
      open: vi.fn(),
      copy: vi.fn(),
    };
    for (const overrides of [{}, { mergeMessage: "Merge x" }]) {
      const commands = commandsFor(makeAppState({ ...historyState, ...overrides }), { forgeLinks });
      const open = commands.find((c) => c.id === "open-commit-on-forge");
      expect(open?.label).toBe("Open commit c2 on GitLab");
      open!.run();
      expect(forgeLinks.open).toHaveBeenLastCalledWith("https://gitlab.com/g/app/-/commit/c2");
      const copy = commands.find((c) => c.id === "copy-commit-link");
      expect(copy?.label).toBe("Copy link to commit c2");
      copy!.run();
      expect(forgeLinks.copy).toHaveBeenLastCalledWith("https://gitlab.com/g/app/-/commit/c2", "link to commit");
    }
    const ids = commandsFor(makeAppState(historyState)).map((c) => c.id);
    expect(ids).not.toContain("open-commit-on-forge");
    expect(ids).not.toContain("copy-commit-link");
  });

  // Like "Create tag…", it only opens the dialog, whose Save button carries the busy rule.
  it("adds or edits the selected commit's note, also while an operation runs (#1352)", () => {
    const onEditNote = vi.fn();
    const commit = { ...makeCommitCommands(), onEditNote };
    for (const overrides of [{}, { mergeMessage: "Merge x" }]) {
      const command = commandsFor(makeAppState({ ...historyState, ...overrides }), { commit }).find(
        (c) => c.id === "edit-note-selected",
      );
      expect(command?.label).toBe("Add or edit note on c2…");
      command!.run();
      expect(onEditNote).toHaveBeenLastCalledWith("c2");
    }
    expect(commandsFor(makeAppState(historyState), { commit: makeCommitCommands() }).map((c) => c.id)).not.toContain(
      "edit-note-selected",
    );
  });

  it("offers no branch filter for a selected commit without branches", () => {
    const ids = commandsFor(makeAppState(historyState)).map((command) => command.id);
    expect(ids).not.toContain("hide-branches-selected");
    expect(ids).not.toContain("show-only-branches-selected");
  });

  it("offers the history commands when a commit is selected and nothing is running", () => {
    const ids = buildWithCommitCommands(makeAppState(historyState)).map((command) => command.id);
    expect(ids).toEqual(expect.arrayContaining(HISTORY_IDS));
  });

  it("omits them while a merge is in progress, except Create tag, whose dialog says why it waits", () => {
    const ids = buildWithCommitCommands(makeAppState({ ...historyState, mergeMessage: "Merge x" })).map((c) => c.id);
    for (const id of HISTORY_IDS) {
      if (id.startsWith("create-tag-")) expect(ids).toContain(id);
      else expect(ids).not.toContain(id);
    }
  });

  it("offers cherry-pick and revert of a merge commit through the parent picker (#495, #507)", () => {
    const merge = { ...graphCommit("m1", ["c1", "c2"]), shortId: "m1" };
    const appState = makeAppState({ ...historyState, selectedRow: { commitId: "m1" }, commits: [merge, ...historyState.commits!] });
    const commitCommands = makeCommitCommands();
    const commands = buildWithCommitCommands(appState, commitCommands);
    expect(commands.find((c) => c.id === "cherry-pick-selected")?.label).toBe("Cherry-pick m1 onto main…");
    expect(commands.find((c) => c.id === "revert-selected")?.label).toBe("Revert m1 (new commit on main)…");
    commands.find((c) => c.id === "cherry-pick-selected")!.run();
    expect(commitCommands.onChooseParent).toHaveBeenLastCalledWith("Cherry-pick", "m1");
    commands.find((c) => c.id === "revert-selected")!.run();
    expect(commitCommands.onChooseParent).toHaveBeenLastCalledWith("Revert", "m1");
    expect(commitCommands.onCherryPick).not.toHaveBeenCalled();
    expect(commitCommands.onRevert).not.toHaveBeenCalled();
    expect(appState.cherryPick).not.toHaveBeenCalled();
    expect(appState.revertCommit).not.toHaveBeenCalled();
  });

  // #507: the palette runs the commit menu's own actions (toast, outcome handling) and opens the
  // reset dialog itself, so it works without the graph row (search results, file history).
  it("runs cherry-pick, revert and reset through the commit menu's actions (#507)", () => {
    const appState = makeAppState(historyState);
    const commitCommands = makeCommitCommands();
    const commands = buildWithCommitCommands(appState, commitCommands);
    commands.find((c) => c.id === "cherry-pick-selected")!.run();
    commands.find((c) => c.id === "revert-selected")!.run();
    commands.find((c) => c.id === "reset-selected")!.run();
    expect(commitCommands.onCherryPick).toHaveBeenCalledWith("c2");
    expect(commitCommands.onRevert).toHaveBeenCalledWith("c2");
    expect(commitCommands.onReset).toHaveBeenCalledWith("c2");
    expect(appState.cherryPick).not.toHaveBeenCalled();
    expect(appState.revertCommit).not.toHaveBeenCalled();
    expect(appState.resetToCommit).not.toHaveBeenCalled();
  });

  // #515: a commit the search results or file history list, beyond the loaded graph.
  describe("a listed commit outside the loaded graph (#515)", () => {
    const listed = { ...graphCommit("old", []), shortId: "old1234" };
    const listedState: Partial<AppState> = { ...historyState, selectedRow: { commitId: "old" } };
    const withListed = (appState: UseAppStateResult, commitCommands = makeCommitCommands()) =>
      commandsFor(appState, { commit: { ...commitCommands, listedCommits: [listed] } });

    it("offers the commit menu's actions from the listed commit's own data, and runs them", () => {
      const commitCommands = makeCommitCommands();
      const commands = withListed(makeAppState(listedState), commitCommands);
      const label = (id: string) => commands.find((c) => c.id === id)?.label;
      expect(label("cherry-pick-selected")).toBe("Cherry-pick old1234 onto main");
      expect(label("revert-selected")).toBe("Revert old1234 (new commit on main)");
      expect(label("reset-selected")).toBe("Reset main to old1234…");
      expect(label("checkout-selected")).toBe("Switch to old1234 (detached)");
      expect(label("create-tag-selected")).toBe("Create tag at old1234…");
      commands.find((c) => c.id === "cherry-pick-selected")!.run();
      commands.find((c) => c.id === "revert-selected")!.run();
      commands.find((c) => c.id === "reset-selected")!.run();
      expect(commitCommands.onCherryPick).toHaveBeenCalledWith("old");
      expect(commitCommands.onRevert).toHaveBeenCalledWith("old");
      expect(commitCommands.onReset).toHaveBeenCalledWith("old");
    });

    it("asks for the parent of a listed merge commit", () => {
      const merge = { ...graphCommit("m9", ["p1", "p2"]), shortId: "m9" };
      const commitCommands = makeCommitCommands();
      const commands = commandsFor(makeAppState({ ...historyState, selectedRow: { commitId: "m9" } }), {
        commit: { ...commitCommands, listedCommits: [merge] },
      });
      expect(commands.find((c) => c.id === "revert-selected")?.label).toBe("Revert m9 (new commit on main)…");
      commands.find((c) => c.id === "revert-selected")!.run();
      expect(commitCommands.onChooseParent).toHaveBeenCalledWith("Revert", "m9");
    });

    it("follows the commit menu's availability: none while blocked, no reset on a detached HEAD", () => {
      const blockedIds = withListed(makeAppState({ ...listedState, mergeMessage: "Merge x" })).map((c) => c.id);
      for (const id of ["cherry-pick-selected", "revert-selected", "reset-selected", "checkout-selected"]) {
        expect(blockedIds).not.toContain(id);
      }
      const detached = withListed(makeAppState({ ...listedState, branches: [] })).map((c) => c.id);
      expect(detached).toContain("cherry-pick-selected");
      expect(detached).not.toContain("reset-selected");
    });

    it("leaves out the history edits, which need the commit's ancestry in the graph", () => {
      const ids = withListed(makeAppState(listedState)).map((c) => c.id);
      for (const id of ["reword-selected", "squash-selected", "fixup-selected", "drop-selected", "move-up-selected"]) {
        expect(ids).not.toContain(id);
      }
    });

    it("offers nothing for a selected commit neither the graph nor a list has", () => {
      const ids = commandsFor(makeAppState({ ...historyState, selectedRow: { commitId: "gone" } }), {
        commit: { ...makeCommitCommands(), listedCommits: [listed] },
      }).map((c) => c.id);
      for (const id of ["cherry-pick-selected", "revert-selected", "reset-selected", "checkout-selected"]) {
        expect(ids).not.toContain(id);
      }
    });
  });

  it("leaves out cherry-pick, revert and reset without the commit actions to run them", () => {
    const ids = commandsFor(makeAppState(historyState)).map((c) => c.id);
    for (const id of ["cherry-pick-selected", "revert-selected", "reset-selected"]) expect(ids).not.toContain(id);
    expect(ids).toContain("checkout-selected");
  });

  // #503: paused between steps, a terminal rebase writes no MERGE_MSG, so only
  // `headInfo.terminalRebase` says the repository is busy.
  it.each([
    ["rebase", { kind: "Rebase" as const, branch: "topic", onto: "c2", currentStep: 1, totalSteps: 2 }],
    ["git am", { kind: "Am" as const, branch: "", onto: "", currentStep: 1, totalSteps: 2 }],
  ])("omits cherry-pick, revert, checkout and other mutations during a %s started in a terminal (#503)", (_label, terminalRebase) => {
    const ids = buildWithCommitCommands(
      makeAppState({ ...historyState, headInfo: { ...historyState.headInfo!, terminalRebase } }),
      makeCommitCommands(),
      () => {},
    ).map((c) => c.id);
    for (const id of ["cherry-pick-selected", "revert-selected", "checkout-selected", "reset-selected", "pull", "close-tab"]) {
      expect(ids).not.toContain(id);
    }
    expect(ids.some((id) => id.startsWith("switch-branch:"))).toBe(false);
    expect(ids).toContain("refresh");
  });

  // #495: the commit menu and the palette decide with the same rule, in every blocked state.
  describe("agree with the commit menu", () => {
    const head = historyState.headInfo!;
    const states: [string, Partial<AppState>][] = [
      ["nothing runs", {}],
      ["an action is pending", { pending: true }],
      ["a merge is in progress", { mergeMessage: "Merge x" }],
      ["a rebase is in progress", { rebaseProgress: { currentStep: 1, totalSteps: 2 } }],
      ["a sequence is stored", { headInfo: { ...head, sequence: { kind: "CherryPick", currentStep: 1, totalSteps: 2, currentCommit: "c2" } } }],
      ["a terminal rebase is paused", { headInfo: { ...head, terminalRebase: { kind: "Rebase", branch: "topic", onto: "c2", currentStep: 1, totalSteps: 2 } } }],
      ["a terminal git am is paused", { headInfo: { ...head, terminalRebase: { kind: "Am", branch: "", onto: "", currentStep: 1, totalSteps: 2 } } }],
      ["HEAD is selected on a detached HEAD", { selectedRow: { commitId: "c1" }, branches: [{ name: "main", isCurrent: false }], headInfo: { ...head, detachedAt: "c1" } }],
    ];
    const pairs: [RegExp, string][] = [
      [/^Cherry-pick onto \S+$/, "cherry-pick-selected"],
      [/^Revert \(new commit on \S+\)$/, "revert-selected"],
      [/^Switch to \(detached\)$/, "checkout-selected"],
      [/^Create tag…$/, "create-tag-selected"],
      [/^Rebase current branch onto here…$/, "rebase-onto-selected"],
      [/^Interactive rebase from here…$/, "interactive-rebase-selected"],
    ];

    it.each(states)("while %s", (_label, overrides) => {
      const appState = makeAppState({ ...historyState, ...overrides });
      const { state } = appState;
      const blockers = operationBlockers(state);
      const selectedId = (state.selectedRow as { commitId: string }).commitId;
      const currentBranch = state.branches.find((branch) => branch.isCurrent)?.name ?? null;
      render(
        createElement(CommitGraph, {
          status: state.status,
          commits: state.commits,
          selectedRow: state.selectedRow,
          operationsBlocked: blockers.blocked,
          operationsBlockedReason: blockers.reason,
          headInfo: state.headInfo,
          currentBranch,
          onSelectRow: vi.fn(),
          onBranchFromCommit: vi.fn(),
          onRebaseFromCommit: vi.fn(),
          onCherryPick: vi.fn(),
          onRevert: vi.fn(),
          onCheckoutCommit: vi.fn(),
          onChooseParent: vi.fn(),
          onRequestReset: vi.fn(),
          onEditHeadMessage: vi.fn(),
          onCreateTag: vi.fn(),
        }),
      );
      try {
        const row = screen.getAllByRole("option").find((option) => option.textContent?.includes(`commit ${selectedId}`));
        fireEvent.contextMenu(row!);
        const ids = buildWithCommitCommands(appState).map((command) => command.id);
        const resetItem = screen.getByRole("menuitem", { name: /^Reset .* to here…$/ });
        for (const [label, id] of [...pairs, [new RegExp(`^${resetItem.textContent!}$`), "reset-selected"] as [RegExp, string]]) {
          const item = screen.getByRole("menuitem", { name: label });
          expect({ label, offered: ids.includes(id) }).toEqual({ label, offered: item.getAttribute("aria-disabled") !== "true" });
          if (item.getAttribute("aria-disabled") === "true" && blockers.blocked) expect(item).toHaveAttribute("title", blockers.reason);
        }
      } finally {
        cleanup();
      }
    });
  });

  it("omits cherry-pick for HEAD and force push on a detached HEAD", () => {
    const ids = buildWithCommitCommands(
      makeAppState({
        ...historyState,
        selectedRow: { commitId: "c1" },
        headInfo: { headId: "c1", detachedAt: "c1", headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
      }),
    ).map((c) => c.id);
    expect(ids).not.toContain("cherry-pick-selected");
    expect(ids).not.toContain("force-push");
  });

  it("runs cherry-pick on the selected commit and force push through the confirm", () => {
    const appState = makeAppState(historyState);
    const commitCommands = makeCommitCommands();
    const commands = buildWithCommitCommands(appState, commitCommands);
    commands.find((command) => command.id === "cherry-pick-selected")!.run();
    commands.find((command) => command.id === "force-push")!.run();
    expect(commitCommands.onCherryPick).toHaveBeenCalledWith("c2");
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "forcePush", remoteName: "origin" });
  });

  it("opens the create-tag dialog at the selected commit or at HEAD", () => {
    const appState = makeAppState(historyState);
    const commands = commandsFor(appState);
    const selected = commands.find((command) => command.id === "create-tag-selected")!;
    expect(selected.label).toBe("Create tag at c2…");
    selected.run();
    expect(appState.openDialog).toHaveBeenLastCalledWith({ kind: "createTag", commitId: "c2" });
    const head = commands.find((command) => command.id === "create-tag-head")!;
    expect(head.label).toBe("Create tag at HEAD…");
    head.run();
    expect(appState.openDialog).toHaveBeenLastCalledWith({ kind: "createTag", commitId: "c1" });
  });

  it("offers Create tag at HEAD… only once HEAD has a commit", () => {
    const ids = commandsFor(makeAppState({
        headInfo: { headId: null, detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
      })).map((c) => c.id);
    expect(ids).not.toContain("create-tag-head");
  });

  it("omits reset when there is no current branch (detached HEAD)", () => {
    const ids = buildWithCommitCommands(
      makeAppState({
        ...historyState,
        branches: [{ name: "main", isCurrent: false }],
        headInfo: { headId: "c1", detachedAt: "c1", headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
      }),
    ).map((c) => c.id);
    expect(ids).not.toContain("reset-selected");
    expect(ids).toContain("checkout-selected");
  });

  it("groups force push under Remotes", () => {
    expect(groupOf("force-push")).toBe("Remotes");
  });

  describe("one-click history edits (#442)", () => {
    // c1 (HEAD) -> c2 -> c3 -> c4 (root)
    const editState: Partial<AppState> = {
      ...historyState,
      selectedRow: { commitId: "c2" },
      commits: [graphCommit("c1", ["c2"]), graphCommit("c2", ["c3"]), graphCommit("c3", ["c4"]), graphCommit("c4", [])],
    };
    const EDIT_IDS = ["reword-selected", "squash-selected", "fixup-selected", "move-up-selected", "move-down-selected", "drop-selected"];

    it("offers every edit the commit menu enables, and runs it from the same base", () => {
      const appState = makeAppState(editState);
      const commands = commandsFor(appState);
      const byId = (id: string) => commands.find((command) => command.id === id)!;
      expect(EDIT_IDS.map((id) => byId(id).label)).toEqual([
        "Reword c2…",
        "Squash c2 with parent",
        "Fixup c2 into parent",
        "Move c2 up",
        "Move c2 down",
        "Drop c2",
      ]);
      byId("squash-selected").run();
      expect(appState.editHistory).toHaveBeenLastCalledWith("c2", "c4", { kind: "Squash" });
      byId("move-up-selected").run();
      expect(appState.editHistory).toHaveBeenLastCalledWith("c2", "c3", { kind: "MoveUp" });
      byId("drop-selected").run();
      expect(appState.editHistory).toHaveBeenLastCalledWith("c2", "c3", { kind: "Drop" });
      byId("reword-selected").run();
      expect(appState.openDialog).toHaveBeenCalledWith({ kind: "reword", commitId: "c2", onto: "c3" });
    });

    it("offers Edit commit… for a commit, HEAD included, from its parent (#882)", () => {
      const appState = makeAppState(editState);
      const edit = commandsFor(appState).find((command) => command.id === "edit-selected")!;
      expect(edit.label).toBe("Edit c2…");
      edit.run();
      expect(appState.editHistory).toHaveBeenLastCalledWith("c2", "c3", { kind: "Edit" });
      const head = makeAppState({ ...editState, selectedRow: { commitId: "c1" } });
      commandsFor(head).find((command) => command.id === "edit-selected")!.run();
      expect(head.editHistory).toHaveBeenLastCalledWith("c1", "c2", { kind: "Edit" });
      const dirty = commandsFor(makeAppState({ ...editState, status: [{ path: "a", oldPath: null, staged: false, kind: "Modified" }] }));
      expect(dirty.map((c) => c.id)).not.toContain("edit-selected");
    });

    it("offers Split commit… for a commit, from its parent (#884)", () => {
      const appState = makeAppState(editState);
      const split = commandsFor(appState).find((command) => command.id === "split-selected")!;
      expect(split.label).toBe("Split c2…");
      split.run();
      expect(appState.editHistory).toHaveBeenLastCalledWith("c2", "c3", { kind: "Split" });
    });

    it("offers folding staged changes into the selected commit (#883)", () => {
      const staged = { path: "a", oldPath: null, staged: true, kind: "Modified" as const };
      const appState = makeAppState({ ...editState, status: [staged] });
      const fold = commandsFor(appState).find((command) => command.id === "fold-staged-selected")!;
      expect(fold.label).toBe("Fold staged changes into c2");
      fold.run();
      expect(appState.foldStaged).toHaveBeenCalledWith("c2");
      const nothingStaged = commandsFor(makeAppState(editState)).map((c) => c.id);
      expect(nothingStaged).not.toContain("fold-staged-selected");
    });

    // #981: HEAD's Reword… is the Reword dialog too, which changes its message only.
    it("offers Reword for HEAD, opening the Reword dialog without a base", () => {
      const appState = makeAppState({ ...editState, selectedRow: { commitId: "c1" } });
      const reword = commandsFor(appState).find((command) => command.id === "reword-selected")!;
      expect(reword.label).toBe("Reword c1…");
      reword.run();
      expect(appState.openDialog).toHaveBeenCalledWith({ kind: "reword", commitId: "c1", onto: null });
    });

    it("leaves out edits the menu disables", () => {
      const head = commandsFor(makeAppState({ ...editState, selectedRow: { commitId: "c1" } })).map((c) => c.id);
      // HEAD: no Move up.
      expect(head).not.toContain("move-up-selected");
      expect(head).toContain("drop-selected");
      const dirty = commandsFor(makeAppState({ ...editState, status: [{ path: "a", oldPath: null, staged: false, kind: "Modified" }] })).map((c) => c.id);
      for (const id of EDIT_IDS) expect(dirty).not.toContain(id);
      const busy = commandsFor(makeAppState({ ...editState, pending: true })).map((c) => c.id);
      for (const id of EDIT_IDS) expect(busy).not.toContain(id);
    });
  });
});

describe("diff option and discard commands", () => {
  const settings = { ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto" as const, algorithm: "Default" as const, showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 };
  const build = (state: ReturnType<typeof makeAppState>, extra: Record<string, unknown> = {}) => {
    const diffCommands = {
      settings,
      update: vi.fn(),
      currentFile: null as string | null,
      requestDiscardCurrentFile: vi.fn(),
      requestDiscardAllUnstaged: vi.fn(),
      openCurrentFileHistory: vi.fn(),
      ...extra,
    };
    return { diffCommands, commands: commandsFor(state, { diff: diffCommands }) };
  };

  it("offers stashing the current file only when there is one", () => {
    const state = makeAppState({ status: [{ path: "src/a.ts", oldPath: null, staged: false, kind: "Modified" }] });
    expect(build(state).commands.some((c) => c.id === "stash-current-file")).toBe(false);
    const { commands } = build(state, { currentFile: "src/a.ts" });
    const command = commands.find((c) => c.id === "stash-current-file");
    expect(command?.label).toBe("Stash src/a.ts…");
    command!.run();
    expect(state.openDialog).toHaveBeenCalledWith({ kind: "stash", paths: ["src/a.ts"] });
  });

  it("offers file history of the current file, even while an operation is running", () => {
    const state = makeAppState({ pending: true, status: [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }] });
    const { commands, diffCommands } = build(state, { currentFile: "a.txt" });

    const command = commands.find((c) => c.id === "file-history-current-file");
    expect(command?.label).toBe("File history of current file");
    command!.run();
    expect(diffCommands.openCurrentFileHistory).toHaveBeenCalled();
  });

  it("offers the blame of the current file, even while an operation is running (#1340)", () => {
    const state = makeAppState({ pending: true });
    const openCurrentFileBlame = vi.fn();
    const { commands } = build(state, { blameFile: "src/a.ts", openCurrentFileBlame });

    const command = commands.find((c) => c.id === "blame-current-file");
    expect(command?.label).toBe("Blame of current file");
    expect(command?.keywords).toEqual(expect.arrayContaining(["blame", "src/a.ts"]));
    command!.run();
    expect(openCurrentFileBlame).toHaveBeenCalledOnce();
  });

  it("omits the blame when no diff shows a file (#1340)", () => {
    const { commands } = build(makeAppState(), { blameFile: null, openCurrentFileBlame: vi.fn() });

    expect(commands.some((c) => c.id === "blame-current-file")).toBe(false);
  });

  it("omits file history when there is no current file", () => {
    const { commands } = build(makeAppState());

    expect(commands.some((c) => c.id === "file-history-current-file")).toBe(false);
  });

  it("adds diff option commands that update settings", () => {
    const { commands, diffCommands } = build(makeAppState());
    commands.find((c) => c.id === "toggle-ignore-whitespace")!.run();
    expect(diffCommands.update).toHaveBeenCalledWith({ ignoreWhitespace: true });
    commands.find((c) => c.id === "toggle-show-whitespace")!.run();
    expect(diffCommands.update).toHaveBeenCalledWith({ showWhitespace: true });
    commands.find((c) => c.id === "increase-context-lines")!.run();
    expect(diffCommands.update).toHaveBeenCalledWith({ contextLines: 4 });
    commands.find((c) => c.id === "decrease-context-lines")!.run();
    expect(diffCommands.update).toHaveBeenCalledWith({ contextLines: 2 });
    commands.find((c) => c.id === "toggle-syntax-highlighting")!.run();
    expect(diffCommands.update).toHaveBeenCalledWith({ syntaxHighlight: false });
    expect(commands.some((c) => c.id === "discard-current-file")).toBe(false);
    expect(commands.some((c) => c.id === "discard-all-unstaged")).toBe(false);
  });

  it("offers wrap lines and show whole file for the current diff (#469)", () => {
    const currentDiff = { path: "src/a.ts", canShowWholeFile: true, toggleWrap: vi.fn(), toggleWholeFile: vi.fn() };
    const { commands } = build(makeAppState(), { currentDiff });
    const wrap = commands.find((c) => c.id === "toggle-wrap-lines")!;
    expect(wrap.label).toBe("Wrap lines (src/a.ts)");
    wrap.run();
    expect(currentDiff.toggleWrap).toHaveBeenCalled();
    const whole = commands.find((c) => c.id === "toggle-show-whole-file")!;
    expect(whole.label).toBe("Show whole file (src/a.ts)");
    whole.run();
    expect(currentDiff.toggleWholeFile).toHaveBeenCalled();
  });

  it("omits show whole file where the current diff has none, and both without a current diff", () => {
    const currentDiff = { path: null, canShowWholeFile: false, toggleWrap: vi.fn(), toggleWholeFile: vi.fn() };
    const ids = build(makeAppState(), { currentDiff }).commands.map((c) => c.id);
    expect(ids).toContain("toggle-wrap-lines");
    expect(ids).not.toContain("toggle-show-whole-file");
    const none = build(makeAppState()).commands.map((c) => c.id);
    expect(none).not.toContain("toggle-wrap-lines");
    expect(none).not.toContain("toggle-show-whole-file");
  });

  // #764: the merge editor's moves and choices, with the keys the pane binds.
  it("offers the merge editor's conflict moves and choices", () => {
    const mergeEditor = {
      path: "src/a.ts",
      canGoPrevious: false,
      canGoNext: true,
      previous: vi.fn(),
      next: vi.fn(),
      choose: vi.fn(),
    };
    const { commands } = build(makeAppState(), { mergeEditor });
    const next = commands.find((c) => c.id === "next-conflict")!;
    expect(next.label).toBe("Next conflict (src/a.ts)");
    expect(next.keys).toBe("F7");
    next.run();
    expect(mergeEditor.next).toHaveBeenCalled();
    expect(commands.some((c) => c.id === "previous-conflict")).toBe(false);
    const theirs = commands.find((c) => c.id === "conflict-theirs")!;
    expect(theirs.label).toBe("Accept theirs (current conflict)");
    expect(theirs.keys).toBe("2");
    theirs.run();
    expect(mergeEditor.choose).toHaveBeenCalledWith("theirs");
    const both = commands.find((c) => c.id === "conflict-theirs-then-ours")!;
    both.run();
    expect(mergeEditor.choose).toHaveBeenCalledWith("theirsThenOurs");
    expect(build(makeAppState()).commands.some((c) => c.id === "next-conflict")).toBe(false);
  });

  it("offers discard commands that only request a confirmation", () => {
    const state = makeAppState({ status: [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }] });
    const { commands, diffCommands } = build(state, { currentFile: "a.txt" });
    commands.find((c) => c.id === "discard-current-file")!.run();
    expect(diffCommands.requestDiscardCurrentFile).toHaveBeenCalled();
    commands.find((c) => c.id === "discard-all-unstaged")!.run();
    expect(diffCommands.requestDiscardAllUnstaged).toHaveBeenCalled();
  });

  it("offers deleting the untracked files, which only requests a confirmation (#622)", () => {
    const status = [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const },
      { path: "new.txt", oldPath: null, staged: false, kind: "New" as const },
    ];
    const requestDeleteUntracked = vi.fn();
    const { commands } = build(makeAppState({ status }), { requestDeleteUntracked });
    const command = commands.find((c) => c.id === "delete-untracked-files");
    expect(command?.label).toBe("Delete untracked files…");
    command!.run();
    expect(requestDeleteUntracked).toHaveBeenCalled();
    expect(command?.group).toBe("Diff");
    // Next to "Discard all unstaged changes" in the palette's list.
    const ids = commands.map((c) => c.id);
    expect(ids.indexOf("delete-untracked-files")).toBe(ids.indexOf("discard-all-unstaged") + 1);
  });

  it("omits deleting the untracked files without any, or while busy (#622)", () => {
    const extra = { requestDeleteUntracked: vi.fn() };
    const tracked = [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const },
      { path: "staged.txt", oldPath: null, staged: true, kind: "New" as const },
    ];
    expect(build(makeAppState({ status: tracked }), extra).commands.some((c) => c.id === "delete-untracked-files")).toBe(
      false,
    );
    const untracked = [{ path: "new.txt", oldPath: null, staged: false, kind: "New" as const }];
    const busy = build(makeAppState({ pending: true, status: untracked }), extra).commands;
    expect(busy.some((c) => c.id === "delete-untracked-files")).toBe(false);
  });

  it("omits discard-all when only conflicted entries are unstaged", () => {
    const state = makeAppState({ status: [{ path: "a.txt", oldPath: null, staged: false, kind: "Conflicted" }] });
    const { commands } = build(state);
    expect(commands.some((c) => c.id === "discard-all-unstaged")).toBe(false);
  });

  it("omits discard commands while an operation is running", () => {
    const state = makeAppState({ pending: true, status: [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }] });
    const { commands } = build(state, { currentFile: "a.txt" });
    expect(commands.some((c) => c.id === "discard-current-file")).toBe(false);
    expect(commands.some((c) => c.id === "discard-all-unstaged")).toBe(false);
    expect(commands.some((c) => c.id === "toggle-ignore-whitespace")).toBe(true);
  });

  it("keeps discard commands during a merge, blocking them only while busy (#521)", () => {
    const status = [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const }];
    const merging = build(makeAppState({ mergeMessage: "Merge branch 'x'", status }), { currentFile: "a.txt" }).commands;
    expect(merging.some((c) => c.id === "discard-current-file")).toBe(true);
    expect(merging.some((c) => c.id === "discard-all-unstaged")).toBe(true);
    const busy = build(makeAppState({ pending: true, mergeMessage: "Merge branch 'x'", status }), { currentFile: "a.txt" }).commands;
    expect(busy.some((c) => c.id === "discard-all-unstaged")).toBe(false);
  });

  it("offers the selected files' actions while two or more are selected (#449)", () => {
    const status = [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const },
      { path: "b.txt", oldPath: null, staged: false, kind: "New" as const },
    ];
    const state = makeAppState({ status });
    const selection = { staged: false, paths: ["a.txt", "b.txt"] };
    const requestDiscardSelection = vi.fn();
    const { commands } = build(state, { selection, requestDiscardSelection });

    const stage = commands.find((c) => c.id === "stage-selected-files");
    expect(stage?.label).toBe("Stage 2 selected files");
    stage!.run();
    expect(state.stageAllFiles).toHaveBeenCalledWith(["a.txt", "b.txt"]);
    expect(commands.some((c) => c.id === "unstage-selected-files")).toBe(false);
    commands.find((c) => c.id === "discard-selected-files")!.run();
    expect(requestDiscardSelection).toHaveBeenCalled();
    commands.find((c) => c.id === "stash-selected-files")!.run();
    expect(state.openDialog).toHaveBeenCalledWith({ kind: "stash", paths: ["a.txt", "b.txt"] });

    expect(build(state).commands.some((c) => c.id.endsWith("-selected-files"))).toBe(false);
  });

  it("offers unstaging, not discarding, a staged selection", () => {
    const state = makeAppState({ status: [{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" }] });
    const { commands } = build(state, { selection: { staged: true, paths: ["a.txt", "b.txt"] }, requestDiscardSelection: vi.fn() });

    commands.find((c) => c.id === "unstage-selected-files")!.run();
    expect(state.unstageAllFiles).toHaveBeenCalledWith(["a.txt", "b.txt"]);
    expect(commands.some((c) => c.id === "discard-selected-files")).toBe(false);
  });

  it("omits staging and discarding a selection while an operation is running", () => {
    const state = makeAppState({ pending: true, status: [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }] });
    const { commands } = build(state, { selection: { staged: false, paths: ["a.txt", "b.txt"] }, requestDiscardSelection: vi.fn() });

    expect(commands.some((c) => c.id === "stage-selected-files")).toBe(false);
    expect(commands.some((c) => c.id === "discard-selected-files")).toBe(false);
  });

  it("offers staging the tracked files' changes only (#621)", () => {
    const status = [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const },
      { path: "gone.txt", oldPath: null, staged: false, kind: "Deleted" as const },
      { path: "new.txt", oldPath: null, staged: false, kind: "New" as const },
      { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" as const },
      { path: "b.txt", oldPath: null, staged: true, kind: "Modified" as const },
    ];
    const state = makeAppState({ status });
    const command = build(state).commands.find((c) => c.id === "stage-modified-files");
    expect(command?.label).toBe("Stage modified files (tracked only)");
    command!.run();
    expect(state.stageAllFiles).toHaveBeenCalledWith(["a.txt", "gone.txt"]);
    expect(command?.group).toBe("Diff");
  });

  it("offers staging all changes but conflicts, with its shortcut (#646)", () => {
    const status = [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const },
      { path: "new.txt", oldPath: null, staged: false, kind: "New" as const },
      { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" as const },
      { path: "b.txt", oldPath: null, staged: true, kind: "Modified" as const },
    ];
    const state = makeAppState({ status });
    const command = build(state).commands.find((c) => c.id === "stage-all-files");
    expect(command?.label).toBe("Stage all changes");
    expect(command?.shortcut).toBe("stage-all");
    command!.run();
    expect(state.stageAllFiles).toHaveBeenCalledWith(["a.txt", "new.txt"]);
    expect(build(makeAppState({ status: [status[2]] })).commands.some((c) => c.id === "stage-all-files")).toBe(false);
    expect(build(makeAppState({ pending: true, status })).commands.some((c) => c.id === "stage-all-files")).toBe(false);
  });

  it("omits staging the tracked files' changes when there are none, or while busy (#621)", () => {
    const untrackedAndConflict = [
      { path: "new.txt", oldPath: null, staged: false, kind: "New" as const },
      { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" as const },
    ];
    const none = build(makeAppState({ status: untrackedAndConflict })).commands;
    expect(none.some((c) => c.id === "stage-modified-files")).toBe(false);
    const modified = [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const }];
    const busy = build(makeAppState({ pending: true, status: modified })).commands;
    expect(busy.some((c) => c.id === "stage-modified-files")).toBe(false);
  });

  it("groups the new commands", () => {
    expect(groupOf("toggle-ignore-whitespace")).toBe("Diff");
    expect(groupOf("discard-all-unstaged")).toBe("Diff");
    expect(groupOf("stage-selected-files")).toBe("Diff");
    expect(groupOf("discard-selected-files")).toBe("Diff");
    expect(groupOf("stash-selected-files")).toBe("Stash");
  });
});

describe("undo commands", () => {
  it("lists undo and redo with their labels when available", () => {
    const onUndo = vi.fn();
    const commands = commandsFor(makeAppState(), { undo: {
      undoLabel: "Stage a.txt",
      redoLabel: null,
      onUndo,
      onRedo: vi.fn(),
      onClearHistory: vi.fn(),
    } });
    const undo = commands.find((c) => c.id === "undo");
    expect(undo?.label).toBe("Undo Stage a.txt");
    expect(commands.find((c) => c.id === "redo")).toBeUndefined();
    undo?.run();
    expect(onUndo).toHaveBeenCalledOnce();
  });

  it("omits undo while a repository operation is running", () => {
    const commands = commandsFor(makeAppState({ pending: true }), { undo: {
      undoLabel: "Stage a.txt",
      redoLabel: "x",
      onUndo: vi.fn(),
      onRedo: vi.fn(),
      onClearHistory: vi.fn(),
    } });
    expect(commands.find((c) => c.id === "undo")).toBeUndefined();
  });

  // #1123: the undo refs keep snapshots of uncommitted and untracked files.
  it("offers to clear the undo history, which asks first, with or without steps to undo", () => {
    const onClearHistory = vi.fn();
    const commands = commandsFor(makeAppState(), { undo: {
      undoLabel: null,
      redoLabel: null,
      onUndo: vi.fn(),
      onRedo: vi.fn(),
      onClearHistory,
    } });
    const clear = commands.find((c) => c.id === "clear-undo-history");
    expect(clear?.label).toBe("Clear undo history…");
    expect(clear?.group).toBe("General");
    clear?.run();
    expect(onClearHistory).toHaveBeenCalledOnce();
  });

  it("omits clearing the undo history while a repository operation is running", () => {
    const commands = commandsFor(makeAppState({ pending: true }), { undo: {
      undoLabel: "Stage a.txt",
      redoLabel: null,
      onUndo: vi.fn(),
      onRedo: vi.fn(),
      onClearHistory: vi.fn(),
    } });
    expect(commands.find((c) => c.id === "clear-undo-history")).toBeUndefined();
  });
});

describe("preferences and external tool commands", () => {
  const tools = () => ({
    onOpenTerminal: vi.fn(),
    onRevealRepository: vi.fn(),
    onOpenCurrentFileInEditor: vi.fn(),
    onOpenCurrentFileInDiffTool: vi.fn(),
  });
  const diffCommands = (currentFile: string | null) => ({
    settings: { ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto" as const, algorithm: "Default" as const, showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 },
    update: vi.fn(),
    currentFile,
    requestDiscardCurrentFile: vi.fn(),
    requestDiscardAllUnstaged: vi.fn(),
    openCurrentFileHistory: vi.fn(),
  });
  const build = (state: ReturnType<typeof makeAppState>, currentFile: string | null, toolCommands: ReturnType<typeof tools>) =>
    commandsFor(state, { diff: diffCommands(currentFile), tools: toolCommands });

  it("adds Preferences… with the app commands", () => {
    const onOpenPreferences = vi.fn();
    const commands = commandsFor(makeAppState(), { app: {
      onCloneRepository: vi.fn(),
      onNewRepository: vi.fn(),
      onOpenPreferences,
    } });
    const preferences = commands.find((c) => c.label === "Preferences…");
    expect(preferences?.keywords).toEqual(expect.arrayContaining(["settings", "editor", "terminal"]));
    preferences!.run();
    expect(onOpenPreferences).toHaveBeenCalled();
  });

  it("adds Third-party licences with the app commands", () => {
    const onOpenThirdPartyLicences = vi.fn();
    const commands = commandsFor(makeAppState(), { app: {
      onOpenThirdPartyLicences,
    } });
    const licences = commands.find((c) => c.label === "Third-party licences");
    expect(licences?.keywords).toEqual(expect.arrayContaining(["licenses", "about", "open source"]));
    licences!.run();
    expect(onOpenThirdPartyLicences).toHaveBeenCalled();
  });

  it("adds Check for updates with the app commands, only where the host has an updater (#630)", () => {
    const onCheckForUpdates = vi.fn();
    expect(commandsFor(makeAppState(), { app: {} }).map((c) => c.id)).not.toContain("check-for-updates");
    const commands = commandsFor(makeAppState(), { app: { onCheckForUpdates } });
    const check = commands.find((c) => c.label === "Check for updates");
    expect(check?.id).toBe("check-for-updates");
    expect(check?.keywords).toEqual(expect.arrayContaining(["update", "new version"]));
    expect(groupOf("check-for-updates")).toBe("General");
    check!.run();
    expect(onCheckForUpdates).toHaveBeenCalled();
  });

  it("adds the host's log command with the app commands (#1491)", () => {
    const onOpenLogs = vi.fn();
    expect(commandsFor(makeAppState(), { app: {} }).map((c) => c.id)).not.toContain("open-logs");
    const folder = commandsFor(makeAppState(), { app: { logs: { label: "Open log folder", run: onOpenLogs } } });
    const open = folder.find((c) => c.id === "open-logs");
    expect(open?.label).toBe("Open log folder");
    expect(open?.group).toBe("General");
    expect(open?.keywords).toEqual(expect.arrayContaining(["log", "bug report", "diagnostics"]));
    open!.run();
    expect(onOpenLogs).toHaveBeenCalled();
    const output = commandsFor(makeAppState(), { app: { logs: { label: "Show Browsitory output", run: onOpenLogs } } });
    expect(output.find((c) => c.id === "open-logs")?.label).toBe("Show Browsitory output");
  });

  it("adds Zoom in, Zoom out and Reset zoom with their shortcuts, only where the host zooms (#1459)", () => {
    const zoom = { level: 125, onZoomIn: vi.fn(), onZoomOut: vi.fn(), onResetZoom: vi.fn() };
    const ids = ["zoom-in", "zoom-out", "reset-zoom"];
    expect(commandsFor(makeAppState(), { app: {} }).filter((c) => ids.includes(c.id))).toEqual([]);
    const commands = commandsFor(makeAppState(), { app: { zoom } }).filter((c) => ids.includes(c.id));
    expect(commands.map((c) => [c.id, c.label, c.group, c.shortcut])).toEqual([
      ["zoom-in", "Zoom in", "General", "zoom-in"],
      ["zoom-out", "Zoom out", "General", "zoom-out"],
      ["reset-zoom", "Reset zoom (now 125%)", "General", "zoom-reset"],
    ]);
    for (const command of commands) command.run();
    expect(zoom.onZoomIn).toHaveBeenCalledOnce();
    expect(zoom.onZoomOut).toHaveBeenCalledOnce();
    expect(zoom.onResetZoom).toHaveBeenCalledOnce();
    const atDefault = commandsFor(makeAppState(), { app: { zoom: { ...zoom, level: 100 } } });
    expect(atDefault.find((c) => c.id === "reset-zoom")?.label).toBe("Reset zoom");
  });

  it("adds Open user guide with the app commands (#320)", () => {
    const onOpenUserGuide = vi.fn();
    const commands = commandsFor(makeAppState(), { app: {
      onOpenUserGuide,
    } });
    const guide = commands.find((c) => c.label === "Open user guide");
    expect(guide?.id).toBe("open-user-guide");
    expect(guide?.keywords).toEqual(expect.arrayContaining(["help", "documentation", "manual"]));
    expect(groupOf("open-user-guide")).toBe("General");
    guide!.run();
    expect(onOpenUserGuide).toHaveBeenCalled();
  });

  it("adds Reopen closed tab, grouped under Repositories, only when a closed tab can be reopened (#613)", () => {
    const onReopenClosedTab = vi.fn();
    const build = (appCommands: AppCommands) => buildCommands({ appState: makeAppState({ pending: true }), app: appCommands });
    expect(build({}).some((c) => c.id === "reopen-closed-tab")).toBe(false);
    // Offered while an operation runs: it opens another tab, it doesn't touch this one.
    const reopen = build({ onReopenClosedTab }).find((c) => c.id === "reopen-closed-tab");
    expect(reopen?.label).toBe("Reopen closed tab");
    expect(reopen?.group).toBe("Repositories");
    reopen!.run();
    expect(onReopenClosedTab).toHaveBeenCalledOnce();
  });

  it("adds Rename tab…, grouped under Repositories, also while an operation runs (#625)", () => {
    const onRenameTab = vi.fn();
    const build = (appCommands: AppCommands) => buildCommands({ appState: makeAppState({ pending: true }), app: appCommands });
    expect(build({}).some((c) => c.id === "rename-tab")).toBe(false);
    const rename = build({ onRenameTab }).find((c) => c.id === "rename-tab");
    expect(rename?.label).toBe("Rename tab…");
    expect(rename?.keywords).toEqual(expect.arrayContaining(["rename", "alias", "tab"]));
    expect(rename?.group).toBe("Repositories");
    rename!.run();
    expect(onRenameTab).toHaveBeenCalledOnce();
  });

  it("adds Switch to tab…, a picker of the other open tabs by name, folder name and path (#625)", () => {
    const onSwitchRepoTab = vi.fn();
    const otherRepos = [
      { path: "/work/one/app", displayName: "app (main)", alias: "app (main)", workspaceId: null },
      { path: "/work/two/app", displayName: "app", alias: null, workspaceId: null },
      { path: "/libs/core", displayName: "core", alias: null, workspaceId: "ws-1" },
    ];
    expect(commandsFor(makeAppState(), { tabs: tabs({ onSwitchRepoTab }) }).some((c) => c.id === "switch-to-tab")).toBe(false);

    const commands = commandsFor(makeAppState(), { tabs: tabs({ otherOpenRepos: otherRepos, onSwitchRepoTab }) });
    const switchTo = commands.find((c) => c.id === "switch-to-tab");
    expect(switchTo?.label).toBe("Switch to tab…");
    expect(switchTo?.group).toBe("Repositories");
    const items = (query: string) => switchTo!.picker!.items(query).map((item) => item.label);
    expect(items("")).toEqual(["app (main)", "app", "core"]);
    expect(items("main")).toEqual(["app (main)"]);
    // The renamed tab's folder name and the path find it too; an exact name comes first.
    expect(items("app")).toEqual(["app", "app (main)"]);
    expect(items("/work/two")).toEqual(["app"]);
    expect(items("libs")).toEqual(["core"]);

    switchTo!.picker!.items("core")[0].run();
    expect(onSwitchRepoTab).toHaveBeenCalledWith("/libs/core");
    // The one-step commands find a tab by its folder name and path as well.
    const renamed = commands.find((c) => c.id === "switch-repo:/work/one/app");
    expect(renamed?.label).toBe("Switch to app (main)");
    expect(renamed?.keywords).toEqual(expect.arrayContaining(["app", "/work/one/app"]));
  });

  it("adds tool commands, with current-file ones only when there is a current file", () => {
    const toolCommands = tools();
    const without = build(makeAppState(), null, toolCommands).map((c) => c.label);
    expect(without).toEqual(expect.arrayContaining(["Open terminal here", "Reveal repository"]));
    expect(without).not.toContain("Open current file in editor");
    expect(without).not.toContain("Open current file in diff tool");

    const commands = build(makeAppState(), "a.ts", toolCommands);
    for (const label of ["Open terminal here", "Reveal repository", "Open current file in editor", "Open current file in diff tool"]) {
      commands.find((c) => c.label === label)!.run();
    }
    expect(toolCommands.onOpenTerminal).toHaveBeenCalled();
    expect(toolCommands.onRevealRepository).toHaveBeenCalled();
    expect(toolCommands.onOpenCurrentFileInEditor).toHaveBeenCalled();
    expect(toolCommands.onOpenCurrentFileInDiffTool).toHaveBeenCalled();
    expect(groupOf("open-terminal")).toBe("Repositories");
    expect(groupOf("open-current-file-in-diff-tool")).toBe("Diff");
  });

  it("keeps tool commands while an operation is running", () => {
    const labels = build(makeAppState({ pending: true }), "a.ts", tools()).map((c) => c.label);
    expect(labels).toEqual(
      expect.arrayContaining(["Open terminal here", "Reveal repository", "Open current file in editor"]),
    );
  });

  it("offers Open or Create for .gitignore and .gitattributes, none when bare (#624)", () => {
    const onOpenRootFile = vi.fn();
    const withFiles = (existing: RootFileName[] | null) =>
      commandsFor(makeAppState({ pending: true }), {
        diff: diffCommands(null),
        tools: { ...tools(), rootFiles: rootFileItems(existing), onOpenRootFile },
      });
    const commands = withFiles([".gitattributes"]);
    const gitignore = commands.find((c) => c.id === "open-root-file:.gitignore");
    const gitattributes = commands.find((c) => c.id === "open-root-file:.gitattributes");
    expect(gitignore).toMatchObject({ label: "Create .gitignore", group: "Repositories" });
    expect(gitattributes).toMatchObject({ label: "Open .gitattributes", group: "Repositories" });
    expect(filterAndSortCommands(commands, "gitignore")[0]).toBe(gitignore);
    gitignore!.run();
    expect(onOpenRootFile).toHaveBeenCalledWith({ name: ".gitignore", exists: false, label: "Create .gitignore" });
    gitattributes!.run();
    expect(onOpenRootFile).toHaveBeenLastCalledWith({ name: ".gitattributes", exists: true, label: "Open .gitattributes" });

    expect(withFiles([".gitignore", ".gitattributes"]).map((c) => c.label)).toEqual(
      expect.arrayContaining(["Open .gitignore", "Open .gitattributes"]),
    );
    expect(withFiles(null).filter((c) => c.id.startsWith("open-root-file:"))).toEqual([]);
  });
});

describe("remote and tag palette entries", () => {
  const remotes = [
    { name: "origin", fetchUrl: "a", pushUrl: null, authMode: null, authUsername: null },
    { name: "fork", fetchUrl: "b", pushUrl: null, authMode: null, authUsername: null },
  ];
  const allVisible = { stash: true, worktree: true, submodule: true, reflog: true, tags: true, pullRequests: true };

  it.each([
    ["edit-remote:fork", "Edit remote fork…", "edit"],
    ["manage-credentials:fork", "Manage credentials for fork…", "credentials"],
    ["remove-remote:fork", "Remove remote fork…", "remove"],
  ] as const)("%s (%s) opens the dialog for that remote", (id, label, kind) => {
    const appState = makeAppState({ remotes });
    const command = commandsFor(appState).find((c) => c.id === id);
    expect(command?.label).toBe(label);
    command?.run();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "remote", action: kind, remoteName: "fork" });
    expect(command?.group).toBe("Remotes");
  });

  it("emits one entry per remote", () => {
    const ids = commandsFor(makeAppState({ remotes })).map((c) => c.id);
    expect(ids.filter((id) => id.startsWith("edit-remote:"))).toEqual(["edit-remote:origin", "edit-remote:fork"]);
    expect(ids.filter((id) => id.startsWith("manage-credentials:"))).toHaveLength(2);
    expect(ids.filter((id) => id.startsWith("remove-remote:"))).toHaveLength(2);
  });

  it("checks out the commit a tag peels to, even with the Tags panel hidden", () => {
    // An annotated tag of a tag targets the inner tag object; `commitId` is the peeled commit.
    const tags = [
      { name: "v1", targetId: "tagobj", commitId: "c1", annotated: true, message: "m", taggerName: "t", timestamp: 1, creatorTimestamp: null, versionRank: 0 },
    ];
    const appState = makeAppState({ tags });
    const command = commandsFor(appState, { sidebar: sidebar({ ...allVisible, tags: false }), tabs: tabs({ onOpenRepoTab: vi.fn(), onSwitchRepoTab: vi.fn() }) }).find(
      (c) => c.id === "checkout-tag:v1",
    );
    expect(command?.label).toBe("Switch to tag v1 (detached)");
    command?.run();
    expect(appState.checkoutCommit).toHaveBeenCalledWith("c1");
    expect(command?.group).toBe("Tags");
  });

  it("opens Delete from remote… for each tag while a remote exists", () => {
    const tags = [
      { name: "v1", targetId: "c1", commitId: "c1", annotated: false, message: null, taggerName: null, timestamp: null, creatorTimestamp: null, versionRank: 0 },
    ];
    const appState = makeAppState({ tags });
    const command = commandsFor(appState).find((c) => c.id === "delete-remote-tag:v1");
    expect(command?.label).toBe("Delete tag v1 from remote…");
    command?.run();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "deleteRemoteTag", tagName: "v1" });

    const ids = commandsFor(makeAppState({ tags, remotes: [] })).map((c) => c.id);
    expect(ids).not.toContain("delete-remote-tag:v1");
    const busy = commandsFor(makeAppState({ tags, pending: true })).map((c) => c.id);
    expect(busy).not.toContain("delete-remote-tag:v1");
  });

  it("offers no checkout for a tag that doesn't peel to a commit", () => {
    const tags = [
      { name: "tree", targetId: "t1", commitId: null, annotated: true, message: "m", taggerName: "t", timestamp: 1, creatorTimestamp: null, versionRank: 0 },
    ];
    const ids = commandsFor(makeAppState({ tags })).map((c) => c.id);
    expect(ids).not.toContain("checkout-tag:tree");
  });
});

describe("Switch branch… (#638)", () => {
  const branches = [
    { name: "main", isCurrent: true },
    { name: "feature", isCurrent: false },
    { name: "fix/login", isCurrent: false },
    { name: "old", isCurrent: false },
  ];
  function switcher(
    state: Parameters<typeof makeAppState>[0] = {},
    recentBranches: string[] = [],
    remoteBranches: { remoteName: string; branchName: string }[] = [],
  ) {
    const handlers = {
      recentBranches,
      onSwitchBranch: vi.fn(),
      onCreateAndSwitch: vi.fn(),
      remoteBranches,
      onCheckoutRemoteBranch: vi.fn(),
    };
    const command = commandsFor(makeAppState({ branches, ...state }), { branchSwitch: handlers }).find(
      (c) => c.id === SWITCH_BRANCH_PICKER_ID,
    );
    return { command: command!, handlers, labels: (query: string) => command!.picker!.items(query).map((i) => i.label) };
  }

  it("is offered only with the switcher's handlers", () => {
    expect(commandsFor(makeAppState()).some((c) => c.id === SWITCH_BRANCH_PICKER_ID)).toBe(false);
    const { command } = switcher();
    expect(command.label).toBe("Switch branch…");
    expect(command.group).toBe("Branches");
  });

  it("is in the palette's full list and found by fuzzy words (#644)", () => {
    const handlers = {
      recentBranches: [],
      onSwitchBranch: vi.fn(),
      onCreateAndSwitch: vi.fn(),
      remoteBranches: [],
      onCheckoutRemoteBranch: vi.fn(),
    };
    const commands = commandsFor(makeAppState({ branches }), { branchSwitch: handlers });
    expect(filterAndSortCommands(commands, "").some((c) => c.id === SWITCH_BRANCH_PICKER_ID)).toBe(true);
    expect(filterAndSortCommands(commands, "br sw")[0]?.id).toBe(SWITCH_BRANCH_PICKER_ID);
  });

  it("lists the recent branches first, then the other local ones, never the current one", () => {
    const { labels } = switcher({}, ["old", "gone", "main"]);
    expect(labels("")).toEqual(["old", "feature", "fix/login", "Create branch…"]);
  });

  it("lists the remote branches without a local one after the local ones (#726)", () => {
    const remote = [
      { remoteName: "origin", branchName: "HEAD" },
      { remoteName: "origin", branchName: "feature" },
      { remoteName: "origin", branchName: "release" },
      { remoteName: "fork", branchName: "spike" },
    ];
    const { command, handlers, labels } = switcher({}, [], remote);
    expect(labels("")).toEqual(["feature", "fix/login", "old", "origin/release", "fork/spike", "Create branch…"]);
    command.picker!.items("release")[0].run();
    expect(handlers.onCheckoutRemoteBranch).toHaveBeenCalledWith("origin", "release");
  });

  it("opens the New branch form from its Create branch… item (#656)", () => {
    const appState = makeAppState({ branches });
    const handlers = {
      recentBranches: [],
      onSwitchBranch: vi.fn(),
      onCreateAndSwitch: vi.fn(),
      remoteBranches: [],
      onCheckoutRemoteBranch: vi.fn(),
    };
    const command = commandsFor(appState, { branchSwitch: handlers }).find((c) => c.id === SWITCH_BRANCH_PICKER_ID)!;
    command.picker!.items("").at(-1)!.run();
    expect(appState.openCreateBranchDraft).toHaveBeenCalledWith("HEAD");
    commandsFor(appState).find((c) => c.id === "create-branch")!.run();
    expect(appState.openCreateBranchDraft).toHaveBeenCalledTimes(2);
  });

  it("switches to the chosen branch", () => {
    const { command, handlers } = switcher();
    command.picker!.items("login")[0].run();
    expect(handlers.onSwitchBranch).toHaveBeenCalledWith("fix/login");
  });

  it("offers to create a new, valid name from the current branch", () => {
    const { command, handlers, labels } = switcher();
    expect(labels("feat")).toEqual(["feature", "Create branch feat from main"]);
    expect(labels("feature")).toEqual(["feature"]);
    expect(labels("bad..name")).toEqual([]);
    command.picker!.items("topic").at(-1)!.run();
    expect(handlers.onCreateAndSwitch).toHaveBeenCalledWith("topic");
  });

  it("lists nothing and says why while the repository is busy", () => {
    const { command } = switcher({ pending: true });
    expect(command.picker!.items("")).toEqual([]);
    expect(command.picker!.emptyText).not.toBe("No other branches");
  });
});

describe("Show/Hide sidebar (#635)", () => {
  it("is named after the sidebar's state and runs the toggle", () => {
    const run = vi.fn();
    const shown = commandsFor(makeAppState(), { sidebar: { ...sidebar(), toggle: { shown: true, run } } });
    const command = shown.find((c) => c.id === "toggle-sidebar")!;
    expect(command.label).toBe("Hide sidebar");
    command.run();
    expect(run).toHaveBeenCalledOnce();
    const hidden = commandsFor(makeAppState(), { sidebar: { ...sidebar(), toggle: { shown: false, run } } });
    expect(hidden.find((c) => c.id === "toggle-sidebar")!.label).toBe("Show sidebar");
  });
});

describe("Go to pickers (#441)", () => {
  const commit = (id: string, summary: string, extra: Record<string, unknown> = {}) => ({
    id,
    shortId: id.slice(0, 7),
    summary,
    authorName: "a",
    authorEmail: "a@b",
    timestamp: 0,
    parentIds: [],
    branchRefs: [],
    remoteBranchRefs: [],
    ...extra,
  });
  const commits = [
    commit("abc1234000000000000000000000000000000000", "Fix the parser", { remoteBranchRefs: ["origin/main"] }),
    commit("def5678000000000000000000000000000000000", "Add a feature"),
  ];
  function goTo(): GoToCommands {
    return {
      onGoToCommit: vi.fn(),
      onSearchHistory: vi.fn(),
      onGoToBranch: vi.fn(),
      onGoToTag: vi.fn(),
      onGoToStash: vi.fn(),
    };
  }
  function pickers(state: Parameters<typeof makeAppState>[0] = {}, handlers = goTo()) {
    const commands = commandsFor(makeAppState({ commits, ...state }), { goTo: handlers });
    return { commands, handlers, picker: (id: string) => commands.find((c) => c.id === id) };
  }

  it("are offered under Go to, even while an operation runs, and only with something to go to", () => {
    const { picker } = pickers({ pending: true });
    for (const id of ["go-to-commit", "go-to-branch", "go-to-tag", "go-to-stash"]) {
      expect(picker(id)?.picker).toBeDefined();
      expect(groupOf(id)).toBe("Go to");
    }
    expect(picker("go-to-commit")?.label).toBe("Go to commit…");

    const empty = pickers({ tags: [], stashes: [] });
    expect(empty.picker("go-to-tag")).toBeUndefined();
    expect(empty.picker("go-to-stash")).toBeUndefined();
    expect(commandsFor(makeAppState()).some((c) => c.id === "go-to-commit")).toBe(false);
  });

  it("lists local branches, then remote ones the graph knows, and goes to the chosen one", () => {
    const { picker, handlers } = pickers({ graphSelection: { local: null, remote: ["upstream/dev"] } });
    const items = picker("go-to-branch")!.picker!.items("");
    expect(items.map((i) => i.label)).toEqual(["main (current)", "feature", "origin/main", "upstream/dev"]);

    const filtered = picker("go-to-branch")!.picker!.items("dev");
    expect(filtered.map((i) => i.label)).toEqual(["upstream/dev"]);
    filtered[0].run();
    items[1].run();
    expect(handlers.onGoToBranch).toHaveBeenCalledWith("remote", "upstream/dev");
    expect(handlers.onGoToBranch).toHaveBeenCalledWith("local", "feature");
  });

  it("offers Back and Forward only while there is somewhere to go (#618)", () => {
    expect(pickers().picker("go-back")).toBeUndefined();
    expect(pickers().picker("go-forward")).toBeUndefined();
    const handlers = { ...goTo(), onGoBack: vi.fn(), onGoForward: vi.fn() };
    const { picker } = pickers({ pending: true }, handlers);
    expect(picker("go-back")?.label).toBe("Back to previous commit");
    expect(picker("go-back")?.group).toBe("Go to");
    expect(picker("go-forward")?.group).toBe("Go to");
    picker("go-back")!.run();
    picker("go-forward")!.run();
    expect(handlers.onGoBack).toHaveBeenCalledOnce();
    expect(handlers.onGoForward).toHaveBeenCalledOnce();
  });

  it("goes to a tag's commit and to a stash", () => {
    const { picker, handlers } = pickers();
    picker("go-to-tag")!.picker!.items("v1")[0].run();
    expect(handlers.onGoToTag).toHaveBeenCalledWith("v1.0", "aaa");
    picker("go-to-stash")!.picker!.items("wip")[0].run();
    expect(handlers.onGoToStash).toHaveBeenCalledWith("ccc");
  });

  it("lists the tags in the Tags panel's order (#1351)", () => {
    const ranked = (name: string, versionRank: number) => ({
      name, targetId: "aaa", commitId: "aaa", annotated: false, message: null, taggerName: null,
      timestamp: null, creatorTimestamp: null, versionRank,
    });
    const tags = [ranked("v1.10", 1), ranked("v1.9", 0), ranked("v2.0", 2)];
    writeTagOrder("/repo", null);
    const labels = () => pickers({ tags }).picker("go-to-tag")!.picker!.items("").map((i) => i.label);
    expect(labels()).toEqual(["v1.10", "v1.9", "v2.0"]);
    writeTagOrder("/repo", "version");
    expect(labels()).toEqual(["v2.0", "v1.10", "v1.9"]);
    writeTagOrder("/repo", null);
  });

  it("ranks a fully typed label first, ahead of a longer one that starts with it", () => {
    const { commands } = pickers();
    const labels = (query: string) => filterAndSortCommands(commands, query).map((c) => c.label);
    expect(labels("go to branch").slice(0, 2)).toEqual(["Go to branch…", "Go to Branches"]);
    expect(labels("Go to branches")[0]).toBe("Go to Branches");
    expect(labels("go to tag")[0]).toBe("Go to tag…");
  });

  describe("commitPickerItems", () => {
    it("lists the loaded commits newest first for an empty query", () => {
      const items = commitPickerItems(commits, "", goTo());
      expect(items.map((i) => i.label)).toEqual(["abc1234 Fix the parser", "def5678 Add a feature"]);
    });

    it("matches a SHA prefix or message text, then offers the commit search", () => {
      const handlers = goTo();
      const bySha = commitPickerItems(commits, "DEF56", handlers);
      expect(bySha.map((i) => i.label)).toEqual(["def5678 Add a feature", "Search all history for “DEF56”"]);
      bySha[0].run();
      expect(handlers.onGoToCommit).toHaveBeenCalledWith("def5678000000000000000000000000000000000");

      const byText = commitPickerItems(commits, "parser", handlers);
      expect(byText.map((i) => i.label)).toEqual([
        "abc1234 Fix the parser",
        "Look up “parser” in the whole repository",
        "Search all history for “parser”",
      ]);
      byText[2].run();
      expect(handlers.onSearchHistory).toHaveBeenCalledWith("parser");
    });

    it("offers a lookup first for a SHA or revision that isn't loaded, none for text with spaces", () => {
      const handlers = goTo();
      const items = commitPickerItems(commits, "v2.0~3", handlers);
      expect(items.map((i) => i.label)).toEqual([
        "Look up “v2.0~3” in the whole repository",
        "Search all history for “v2.0~3”",
      ]);
      items[0].run();
      expect(handlers.onGoToCommit).toHaveBeenCalledWith("v2.0~3");

      expect(commitPickerItems(commits, "two words", handlers).map((i) => i.id)).toEqual(["search-history"]);
    });
  });
});

// #509: the branch, remote, stash and worktree menus and the palette decide with the same rules
// (`lib/actions`), in every blocked state: a command is offered exactly where its item is enabled.
describe("agree with the branch, remote, stash and worktree menus (#509)", () => {
  const head = makeAppState().state.headInfo;
  const staged = [{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" as const }];
  const conflicted = [{ path: "a.txt", oldPath: null, staged: false, kind: "Conflicted" as const }];
  const states: [string, Partial<AppState>][] = [
    ["nothing runs", {}],
    ["an action is pending", { pending: true }],
    ["a transfer runs", { transfer: { operationId: "op", operation: "Fetch", phase: "Receiving", errorKind: null, current: 1, total: 2, receivedBytes: 1, message: null, hookOutput: null } }],
    ["a merge is in progress", { mergeMessage: "Merge x", status: conflicted }],
    ["a rebase is in progress", { rebaseProgress: { currentStep: 1, totalSteps: 2 } }],
    ["a sequence is stored", { headInfo: { ...head, sequence: { kind: "CherryPick", currentStep: 1, totalSteps: 2, currentCommit: "c2" } } }],
    ["a terminal rebase is paused", { headInfo: { ...head, terminalRebase: { kind: "Rebase", branch: "topic", onto: "c2", currentStep: 1, totalSteps: 2 } } }],
    ["changes are staged", { status: staged }],
    ["no remote is configured", { remotes: [], upstream: null }],
  ];

  /** Opens a menu with `button` and returns its items' label → enabled, with each reason. */
  function menu(element: ReturnType<typeof createElement>, button: string, sectionTitle?: string) {
    localStorage.clear();
    render(element);
    try {
      if (sectionTitle !== undefined) fireEvent.click(screen.getByRole("button", { name: sectionTitle }));
      fireEvent.click(screen.getByRole("button", { name: button }));
      return new Map(
        screen.getAllByRole("menuitem").map((item) => [item.textContent!, { enabled: item.getAttribute("aria-disabled") !== "true", title: item.getAttribute("title") }]),
      );
    } finally {
      cleanup();
    }
  }

  function branchTree(state: AppState) {
    const blockers = operationBlockers(state);
    const fn = () => vi.fn();
    return createElement(BranchTree, {
      branches: state.branches,
      createBranchDraft: null,
      onSwitchBranch: fn(),
      onCreateBranch: vi.fn().mockResolvedValue(null),
      onDeleteBranch: vi.fn().mockResolvedValue(undefined),
      onCountCommitsOnlyOnBranch: vi.fn().mockResolvedValue(0),
      onRenameBranch: fn(),
      onOpenCreateBranchDraft: fn(),
      onCloseCreateBranchDraft: fn(),
      onMergeBranch: fn(),
      onRebaseOnto: fn(),
      operationDisabled: blockers.blocked,
      operationDisabledReason: blockers.reason,
      graphBranchSelection: null,
      onSetGraphBranchSelection: fn(),
      onClearGraphBranchSelection: fn(),
      onShowAllGraphBranches: fn(),
      graphRemoteBranchSelection: null,
      onSetGraphRemoteBranchSelection: fn(),
      onIsolateGraphBranch: fn(),
      remoteBranchesInGraph: [],
      remotes: state.remotes,
      upstream: state.upstream,
      onAddRemote: vi.fn().mockResolvedValue(null),
      onSetUpstream: vi.fn().mockResolvedValue(undefined),
      onClearUpstream: vi.fn().mockResolvedValue(undefined),
      onListRemoteBranches: vi.fn().mockResolvedValue([]),
      onFetchRemote: vi.fn().mockResolvedValue(undefined),
      onPushCurrentBranch: vi.fn().mockResolvedValue(undefined),
      addRemoteDraftOpen: false,
      onOpenAddRemoteDraft: fn(),
      onCloseAddRemoteDraft: fn(),
      onOpenPushDialog: fn(),
      onOpenDeleteRemoteBranch: fn(),
      refreshGeneration: 0,
      onOpenRemoteDialog: fn(),
    });
  }

  /**
   * Each menu item agrees with its command, and a disabled one says why: `busy` (the rule that
   * blocks it, `operationBlockers`' reason by default) when that blocks, else some refusal.
   */
  function expectAgreement(
    items: Map<string, { enabled: boolean; title: string | null }>,
    ids: string[],
    pairs: [label: string, id: string, busy?: string | null][],
    state: AppState,
  ) {
    for (const [label, id, busy = operationBlockers(state).reason] of pairs) {
      const item = items.get(label);
      expect({ label, offered: ids.includes(id) }).toEqual({ label, offered: item?.enabled ?? false });
      if (item === undefined || item.enabled) continue;
      expect({ label, title: item.title }).toEqual({ label, title: busy ?? expect.any(String) });
    }
  }

  it.each(states)("while %s", (_label, overrides) => {
    const appState = makeAppState(overrides);
    const { state } = appState;
    const ids = commandsFor(appState, { tabs: tabs({ onOpenRepoTab: vi.fn() }) }).map((command) => command.id);

    expectAgreement(menu(branchTree(state), "Actions for feature"), ids, [
      ["Switch to", "switch-branch:feature"],
      ["Merge into current branch…", "merge-branch:feature"],
      ["Rebase current branch onto feature…", "rebase-onto-branch:feature"],
    ], state);
    expectAgreement(menu(branchTree(state), "Actions for main"), ids, [
      ["Switch to", "switch-branch:main"],
      ["Merge into current branch…", "merge-branch:main"],
      ["Push to…", "push-branch-to"],
    ], state);
    expectAgreement(menu(branchTree(state), "Add"), ids, [["Add remote…", "add-remote"]], state);
    if (state.remotes.length > 0) {
      expectAgreement(menu(branchTree(state), "Actions for remote origin"), ids, [
        ["Fetch", "fetch-remote:origin"],
        ["Push current branch to origin", "push-branch:origin"],
        ["Edit remote…", "edit-remote:origin"],
        ["Manage credentials…", "manage-credentials:origin"],
        ["Remove remote…", "remove-remote:origin"],
      ], state);
    }

    const stashPanel = createElement(StashPanel, {
      stashes: state.stashes,
      onSelectRow: vi.fn(),
      onApplyStash: vi.fn(),
      onPopStash: vi.fn(),
      onDropStash: vi.fn(),
      blockers: stashBlockers(state),
    });
    const stashRules = stashBlockers(state);
    expectAgreement(menu(stashPanel, "Actions for WIP", "Stashes"), ids, [
      ["Apply", "apply-stash:0", stashRules.apply],
      ["Pop", "pop-stash:0", stashRules.apply],
      ["Drop…", "drop-stash:0", stashRules.drop],
    ], state);

    // The worktree panel's row menus, for both worktrees (the main one has no Remove, #561,
    // #1011), and its Prune button.
    const blockers = operationBlockers(state);
    const worktreePanel = createElement(WorktreePanel, {
      worktrees: state.worktrees,
      branches: state.branches,
      onOpenWorktree: vi.fn(),
      onCreateWorktree: vi.fn(),
      onRemoveWorktree: vi.fn(),
      onPruneWorktrees: vi.fn(),
      operationDisabled: blockers.blocked,
      operationDisabledReason: blockers.reason,
    });
    expectAgreement(menu(worktreePanel, "Actions for /repo", "Worktrees"), ids, [
      ["Open in new tab", "open-worktree:/repo"],
      ["Remove…", "remove-worktree:main"],
    ], state);
    expectAgreement(menu(worktreePanel, "Actions for /repo-wt1", "Worktrees"), ids, [
      ["Open in new tab", "open-worktree:/repo-wt1"],
      ["Remove…", "remove-worktree:wt1"],
    ], state);
    localStorage.clear();
    render(worktreePanel);
    try {
      fireEvent.click(screen.getByRole("button", { name: "Worktrees" }));
      // A ReasonButton (#748): aria-disabled, the reason in visible text as its description.
      const prune = screen.getByRole("button", { name: "Prune worktrees" });
      const unavailable = prune.getAttribute("aria-disabled") === "true";
      expect({ offered: ids.includes("prune-worktrees") }).toEqual({ offered: !unavailable });
      if (unavailable) expect(describedByText(prune)).toBe(blockers.reason);
    } finally {
      cleanup();
    }
  });
});

// #494: a state for each kind of command (an operation in progress, a clean working tree, ...),
// and the palette's commands for it with every family's handlers, as RepoWorkspace passes them.
const noop = () => {};
const REPRESENTATIVE_HEAD = { headId: "c1", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: ["pre-commit"], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null };
const representativeCommit = (id: string, parentIds: string[]) => ({ id, shortId: id, summary: `commit ${id}`, authorName: "T", authorEmail: "t@example.com", timestamp: 0, parentIds, branchRefs: [], remoteBranchRefs: [] });
const representativeState = (overrides: Partial<AppState> = {}) =>
  makeAppState({
    selectedRow: { commitId: "c2" },
    commits: [representativeCommit("c1", ["c2"]), representativeCommit("c2", ["c3"]), representativeCommit("c3", [])],
    headInfo: REPRESENTATIVE_HEAD,
    status: [
      { path: "a.txt", oldPath: null, staged: true, kind: "Modified" },
      { path: "b.txt", oldPath: null, staged: false, kind: "Modified" },
    ],
    undoState: { undo: "commit", redo: "checkout" },
    ...overrides,
  });
const STATES = {
  normal: () => representativeState(),
  rebase: () => representativeState({ rebaseProgress: { currentStep: 1, totalSteps: 2 } }),
  sequence: () => representativeState({ headInfo: { ...REPRESENTATIVE_HEAD, sequence: { kind: "CherryPick", currentStep: 1, totalSteps: 1 } } as AppState["headInfo"] }),
  merge: () => representativeState({ mergeMessage: "Merge x" }),
  clean: () => representativeState({ status: [], selectedRow: "uncommitted" }),
};
// Every family, as RepoWorkspace passes them.
const allFamilies = (appState: UseAppStateResult) =>
  buildCommands({
    appState,
    onShowShortcuts: noop,
    app: { onCloneRepository: noop, onNewRepository: noop, onOpenPreferences: noop, onOpenThirdPartyLicences: noop, onOpenUserGuide: noop, onCheckForUpdates: noop },
    tabs: tabs({ otherOpenRepos: [{ path: "/other", displayName: "other" } as OpenRepo] }),
    sidebar: sidebar(),
    diff: {
      settings: { ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto", algorithm: "Default", showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 },
      update: noop,
      currentFile: "b.txt",
      requestDiscardCurrentFile: noop,
      requestDiscardAllUnstaged: noop,
      requestDeleteUntracked: noop,
      openCurrentFileHistory: noop,
      selection: { staged: false, paths: ["b.txt", "c.txt"] },
      requestDiscardSelection: noop,
      currentDiff: { path: "b.txt", canShowWholeFile: true, toggleWrap: noop, toggleWholeFile: noop },
    },
    undo: { undoLabel: "commit", redoLabel: "checkout", onUndo: noop, onRedo: noop, onClearHistory: noop },
    search: { onSearchCommits: noop },
    tools: { onOpenTerminal: noop, onRevealRepository: noop, onOpenCurrentFileInEditor: noop, onOpenCurrentFileInDiffTool: noop },
    goTo: { onGoToCommit: noop, onSearchHistory: noop, onGoToBranch: noop, onGoToTag: noop, onGoToStash: noop },
    commit: { onCherryPick: noop, onRevert: noop, onChooseParent: noop, onReset: noop },
  });

/** The group of a command offered in one of the representative states. */
function groupOf(id: string): CommandGroup {
  for (const state of Object.values(STATES)) {
    const command = allFamilies(state()).find((candidate) => candidate.id === id);
    if (command !== undefined) return command.group;
  }
  throw new Error(`no representative state offers ${id}`);
}

// #494: the commands, ids and groups before the builders were split by family. Recents are stored
// by id, so a builder must keep the ids, and each group is now declared by the builder instead of
// derived from the id. #583 and #592 moved the remote, diff and tag commands that had fallen
// under "General" into their family's group. #621 added "stage-modified-files" since, #619
// "rebase-onto-branch:<name>", #1123 "clear-undo-history", #1321 "apply-patch-from-clipboard" and
// "copy-staged-patch".
describe("command ids and groups", () => {
  const EXPECTED: Record<keyof typeof STATES, [string, CommandGroup][]> = {
    normal: [
      ["create-branch", "Branches"],
      ["clean-up-branches", "Branches"],
      ["add-remote", "Remotes"],
      ["amend-last-commit", "General"],
      ["apply-patch", "Diff"],
      ["apply-patch-from-clipboard", "Diff"],
      ["browse-remote-branches:origin", "Remotes"],
      ["checkout-selected", "General"],
      ["checkout-tag:v1.0", "Tags"],
      ["cherry-pick-selected", "General"],
      ["clone-repository", "General"],
      ["interactive-rebase-selected", "General"],
      ["rebase-onto-selected", "General"],
      ["close-tab", "Repositories"],
      ["create-tag-head", "Tags"],
      ["create-tag-selected", "Tags"],
      ["export-archive-selected", "General"],
      ["decrease-context-lines", "Diff"],
      ["delete-remote-branch", "Remotes"],
      ["delete-remote-tag:v1.0", "Tags"],
      ["delete-tag:v1.0", "Tags"],
      ["discard-all-unstaged", "Diff"],
      ["discard-current-file", "Diff"],
      ["discard-selected-files", "Diff"],
      ["drop-stash:0", "Stash"],
      ["edit-remote:origin", "Remotes"],
      ["fetch-all-remotes", "Remotes"],
      ["fetch-remote:origin", "Remotes"],
      ["file-history-current-file", "Diff"],
      ["force-push", "Remotes"],
      ["go-to-branch", "Go to"],
      ["go-to-commit", "Go to"],
      ["go-to-stash", "Go to"],
      ["go-to-tag", "Go to"],
      ["go-to:Branches", "Go to"],
      ["go-to:Pull Requests", "Go to"],
      ["go-to:Reflog", "Go to"],
      ["go-to:Stashes", "Go to"],
      ["go-to:Submodules", "Go to"],
      ["go-to:Tags", "Go to"],
      ["go-to:Worktrees", "Go to"],
      ["increase-context-lines", "Diff"],
      ["init-submodule:libs/a", "General"],
      ["add-submodule", "General"],
      ["sync-submodules", "General"],
      ["sync-submodules-recursively", "General"],
      ["init-all-submodules", "General"],
      ["init-all-submodules-recursively", "General"],
      ["update-all-submodules", "General"],
      ["update-all-submodules-recursively", "General"],
      ["manage-credentials:origin", "Remotes"],
      ["merge-branch:feature", "Branches"],
      ["rebase-onto-branch:feature", "Branches"],
      ["new-repository", "General"],
      ["open-current-file-in-diff-tool", "Diff"],
      ["open-current-file-in-editor", "Diff"],
      ["open-submodule:libs/b", "General"],
      ["open-terminal", "Repositories"],
      ["open-user-guide", "General"],
      ["check-for-updates", "General"],
      ["open-worktree:/repo", "General"],
      ["open-worktree:/repo-wt1", "General"],
      ["preferences", "General"],
      ["prune-worktrees", "General"],
      ["pull", "Remotes"],
      ["pull-strategy:Merge", "Remotes"],
      ["pull-strategy:Rebase", "Remotes"],
      ["pull-strategy:FastForwardOnly", "Remotes"],
      ["push-branch-to", "Remotes"],
      ["push-branch:origin", "Remotes"],
      ["push-tags:origin", "Tags"],
      ["push-notes:origin", "Remotes"],
      ["sync", "Remotes"],
      ["merge-tag:v1.0", "Tags"],
      ["redo", "General"],
      ["clear-undo-history", "General"],
      ["refresh", "General"],
      ["toggle-collapse-merges", "General"],
      ["remove-remote:origin", "Remotes"],
      ["remove-worktree:wt1", "General"],
      ["reset-selected", "General"],
      ["reveal-repository", "Repositories"],
      ["revert-selected", "General"],
      ["save-staged-patch", "Diff"],
      ["copy-staged-patch", "Diff"],
      ["save-stash", "Stash"],
      ["search-commits", "General"],
      ["show-shortcuts", "General"],
      ["show-stash:0", "Stash"],
      ["stage-all-files", "Diff"],
      ["stage-modified-files", "Diff"],
      ["stage-selected-files", "Diff"],
      ["stash-current-file", "Stash"],
      ["stash-selected-files", "Stash"],
      ["stash-with-options", "Stash"],
      ["switch-branch:feature", "Branches"],
      ["switch-repo:/other", "Repositories"],
      ["switch-to-tab", "Repositories"],
      ["third-party-licences", "General"],
      ["toggle-ignore-whitespace", "Diff"],
      ["toggle-show-whitespace", "Diff"],
      ["toggle-show-whole-file", "Diff"],
      ["toggle-skip-hooks", "General"],
      ["toggle-syntax-highlighting", "Diff"],
      ["toggle-wrap-lines", "Diff"],
      ["undo", "General"],
      ["update-submodule:libs/b", "General"],
    ],
    rebase: [
      ["create-branch", "Branches"],
      ["add-remote", "Remotes"],
      ["clone-repository", "General"],
      ["create-tag-head", "Tags"],
      ["create-tag-selected", "Tags"],
      ["export-archive-selected", "General"],
      ["decrease-context-lines", "Diff"],
      ["discard-all-unstaged", "Diff"],
      ["discard-current-file", "Diff"],
      ["discard-selected-files", "Diff"],
      ["drop-stash:0", "Stash"],
      ["file-history-current-file", "Diff"],
      ["go-to-branch", "Go to"],
      ["go-to-commit", "Go to"],
      ["go-to-stash", "Go to"],
      ["go-to-tag", "Go to"],
      ["go-to:Branches", "Go to"],
      ["go-to:Pull Requests", "Go to"],
      ["go-to:Reflog", "Go to"],
      ["go-to:Stashes", "Go to"],
      ["go-to:Submodules", "Go to"],
      ["go-to:Tags", "Go to"],
      ["go-to:Worktrees", "Go to"],
      ["increase-context-lines", "Diff"],
      ["new-repository", "General"],
      ["open-current-file-in-diff-tool", "Diff"],
      ["open-current-file-in-editor", "Diff"],
      ["open-terminal", "Repositories"],
      ["open-user-guide", "General"],
      ["check-for-updates", "General"],
      ["preferences", "General"],
      ["rebase-abort", "General"],
      ["rebase-continue", "General"],
      ["refresh", "General"],
      ["toggle-collapse-merges", "General"],
      ["reveal-repository", "Repositories"],
      ["save-staged-patch", "Diff"],
      ["copy-staged-patch", "Diff"],
      ["search-commits", "General"],
      ["show-shortcuts", "General"],
      ["show-stash:0", "Stash"],
      ["stage-all-files", "Diff"],
      ["stage-modified-files", "Diff"],
      ["stage-selected-files", "Diff"],
      ["switch-repo:/other", "Repositories"],
      ["switch-to-tab", "Repositories"],
      ["third-party-licences", "General"],
      ["toggle-ignore-whitespace", "Diff"],
      ["toggle-show-whitespace", "Diff"],
      ["toggle-show-whole-file", "Diff"],
      ["toggle-skip-hooks", "General"],
      ["toggle-syntax-highlighting", "Diff"],
      ["toggle-wrap-lines", "Diff"],
    ],
    sequence: [
      ["create-branch", "Branches"],
      ["abort-sequence", "General"],
      ["add-remote", "Remotes"],
      ["clone-repository", "General"],
      ["continue-sequence", "General"],
      ["create-tag-head", "Tags"],
      ["create-tag-selected", "Tags"],
      ["export-archive-selected", "General"],
      ["decrease-context-lines", "Diff"],
      ["discard-all-unstaged", "Diff"],
      ["discard-current-file", "Diff"],
      ["discard-selected-files", "Diff"],
      ["drop-stash:0", "Stash"],
      ["file-history-current-file", "Diff"],
      ["go-to-branch", "Go to"],
      ["go-to-commit", "Go to"],
      ["go-to-stash", "Go to"],
      ["go-to-tag", "Go to"],
      ["go-to:Branches", "Go to"],
      ["go-to:Pull Requests", "Go to"],
      ["go-to:Reflog", "Go to"],
      ["go-to:Stashes", "Go to"],
      ["go-to:Submodules", "Go to"],
      ["go-to:Tags", "Go to"],
      ["go-to:Worktrees", "Go to"],
      ["increase-context-lines", "Diff"],
      ["new-repository", "General"],
      ["open-current-file-in-diff-tool", "Diff"],
      ["open-current-file-in-editor", "Diff"],
      ["open-terminal", "Repositories"],
      ["open-user-guide", "General"],
      ["check-for-updates", "General"],
      ["preferences", "General"],
      ["refresh", "General"],
      ["toggle-collapse-merges", "General"],
      ["reveal-repository", "Repositories"],
      ["save-staged-patch", "Diff"],
      ["copy-staged-patch", "Diff"],
      ["search-commits", "General"],
      ["show-shortcuts", "General"],
      ["show-stash:0", "Stash"],
      ["stage-all-files", "Diff"],
      ["stage-modified-files", "Diff"],
      ["stage-selected-files", "Diff"],
      ["switch-repo:/other", "Repositories"],
      ["switch-to-tab", "Repositories"],
      ["third-party-licences", "General"],
      ["toggle-ignore-whitespace", "Diff"],
      ["toggle-show-whitespace", "Diff"],
      ["toggle-show-whole-file", "Diff"],
      ["toggle-skip-hooks", "General"],
      ["toggle-syntax-highlighting", "Diff"],
      ["toggle-wrap-lines", "Diff"],
    ],
    merge: [
      ["create-branch", "Branches"],
      ["add-remote", "Remotes"],
      ["clone-repository", "General"],
      ["create-tag-head", "Tags"],
      ["create-tag-selected", "Tags"],
      ["export-archive-selected", "General"],
      ["decrease-context-lines", "Diff"],
      ["discard-all-unstaged", "Diff"],
      ["discard-current-file", "Diff"],
      ["discard-selected-files", "Diff"],
      ["drop-stash:0", "Stash"],
      ["file-history-current-file", "Diff"],
      ["go-to-branch", "Go to"],
      ["go-to-commit", "Go to"],
      ["go-to-stash", "Go to"],
      ["go-to-tag", "Go to"],
      ["go-to:Branches", "Go to"],
      ["go-to:Pull Requests", "Go to"],
      ["go-to:Reflog", "Go to"],
      ["go-to:Stashes", "Go to"],
      ["go-to:Submodules", "Go to"],
      ["go-to:Tags", "Go to"],
      ["go-to:Worktrees", "Go to"],
      ["increase-context-lines", "Diff"],
      ["merge-abort", "General"],
      ["new-repository", "General"],
      ["open-current-file-in-diff-tool", "Diff"],
      ["open-current-file-in-editor", "Diff"],
      ["open-terminal", "Repositories"],
      ["open-user-guide", "General"],
      ["check-for-updates", "General"],
      ["preferences", "General"],
      ["refresh", "General"],
      ["toggle-collapse-merges", "General"],
      ["reveal-repository", "Repositories"],
      ["save-staged-patch", "Diff"],
      ["copy-staged-patch", "Diff"],
      ["save-stash", "Stash"],
      ["search-commits", "General"],
      ["show-shortcuts", "General"],
      ["show-stash:0", "Stash"],
      ["stage-all-files", "Diff"],
      ["stage-modified-files", "Diff"],
      ["stage-selected-files", "Diff"],
      ["stash-current-file", "Stash"],
      ["stash-selected-files", "Stash"],
      ["stash-with-options", "Stash"],
      ["switch-repo:/other", "Repositories"],
      ["switch-to-tab", "Repositories"],
      ["third-party-licences", "General"],
      ["toggle-ignore-whitespace", "Diff"],
      ["toggle-show-whitespace", "Diff"],
      ["toggle-show-whole-file", "Diff"],
      ["toggle-skip-hooks", "General"],
      ["toggle-syntax-highlighting", "Diff"],
      ["toggle-wrap-lines", "Diff"],
    ],
    clean: [
      ["create-branch", "Branches"],
      ["clean-up-branches", "Branches"],
      ["add-remote", "Remotes"],
      ["amend-last-commit", "General"],
      ["apply-patch", "Diff"],
      ["apply-patch-from-clipboard", "Diff"],
      ["apply-stash:0", "Stash"],
      ["browse-remote-branches:origin", "Remotes"],
      ["checkout-tag:v1.0", "Tags"],
      ["clone-repository", "General"],
      ["close-tab", "Repositories"],
      ["create-tag-head", "Tags"],
      ["decrease-context-lines", "Diff"],
      ["delete-remote-branch", "Remotes"],
      ["delete-remote-tag:v1.0", "Tags"],
      ["delete-tag:v1.0", "Tags"],
      ["discard-current-file", "Diff"],
      ["discard-selected-files", "Diff"],
      ["drop-stash:0", "Stash"],
      ["edit-remote:origin", "Remotes"],
      ["fetch-all-remotes", "Remotes"],
      ["fetch-remote:origin", "Remotes"],
      ["file-history-current-file", "Diff"],
      ["force-push", "Remotes"],
      ["go-to-branch", "Go to"],
      ["go-to-commit", "Go to"],
      ["go-to-stash", "Go to"],
      ["go-to-tag", "Go to"],
      ["go-to:Branches", "Go to"],
      ["go-to:Pull Requests", "Go to"],
      ["go-to:Reflog", "Go to"],
      ["go-to:Stashes", "Go to"],
      ["go-to:Submodules", "Go to"],
      ["go-to:Tags", "Go to"],
      ["go-to:Worktrees", "Go to"],
      ["increase-context-lines", "Diff"],
      ["init-submodule:libs/a", "General"],
      ["add-submodule", "General"],
      ["sync-submodules", "General"],
      ["sync-submodules-recursively", "General"],
      ["init-all-submodules", "General"],
      ["init-all-submodules-recursively", "General"],
      ["update-all-submodules", "General"],
      ["update-all-submodules-recursively", "General"],
      ["manage-credentials:origin", "Remotes"],
      ["merge-branch:feature", "Branches"],
      ["rebase-onto-branch:feature", "Branches"],
      ["new-repository", "General"],
      ["open-current-file-in-diff-tool", "Diff"],
      ["open-current-file-in-editor", "Diff"],
      ["open-submodule:libs/b", "General"],
      ["open-terminal", "Repositories"],
      ["open-user-guide", "General"],
      ["check-for-updates", "General"],
      ["open-worktree:/repo", "General"],
      ["open-worktree:/repo-wt1", "General"],
      ["pop-stash:0", "Stash"],
      ["preferences", "General"],
      ["prune-worktrees", "General"],
      ["pull", "Remotes"],
      ["pull-strategy:Merge", "Remotes"],
      ["pull-strategy:Rebase", "Remotes"],
      ["pull-strategy:FastForwardOnly", "Remotes"],
      ["push-branch-to", "Remotes"],
      ["push-branch:origin", "Remotes"],
      ["push-tags:origin", "Tags"],
      ["push-notes:origin", "Remotes"],
      ["sync", "Remotes"],
      ["merge-tag:v1.0", "Tags"],
      ["redo", "General"],
      ["clear-undo-history", "General"],
      ["refresh", "General"],
      ["toggle-collapse-merges", "General"],
      ["remove-remote:origin", "Remotes"],
      ["remove-worktree:wt1", "General"],
      ["reveal-repository", "Repositories"],
      ["search-commits", "General"],
      ["show-shortcuts", "General"],
      ["show-stash:0", "Stash"],
      ["branch-from-stash:0", "Stash"],
      ["stage-selected-files", "Diff"],
      ["switch-branch:feature", "Branches"],
      ["switch-repo:/other", "Repositories"],
      ["switch-to-tab", "Repositories"],
      ["third-party-licences", "General"],
      ["toggle-ignore-whitespace", "Diff"],
      ["toggle-show-whitespace", "Diff"],
      ["toggle-show-whole-file", "Diff"],
      ["toggle-skip-hooks", "General"],
      ["toggle-syntax-highlighting", "Diff"],
      ["toggle-wrap-lines", "Diff"],
      ["undo", "General"],
      ["update-submodule:libs/b", "General"],
    ],
  };

  it.each(Object.keys(STATES) as (keyof typeof STATES)[])("keeps every id and group (%s)", (name) => {
    const commands = allFamilies(STATES[name]());
    const actual = commands.map((command): [string, CommandGroup] => [command.id, command.group]);
    expect(actual.sort(([a], [b]) => a.localeCompare(b))).toEqual(EXPECTED[name].sort(([a], [b]) => a.localeCompare(b)));
    expect(new Set(commands.map((command) => command.id)).size).toBe(commands.length);
  });
});

describe("global shortcuts on palette commands (#646)", () => {
  const shortcutOf = (commands: Command[], id: string) => commands.find((command) => command.id === id)?.shortcut;

  // #990: the shortcut list reuses the palette's names.
  it("names each shortcut in the shortcut list as the palette names its command", () => {
    const status = [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const }];
    const goTo: GoToCommands = {
      onGoToCommit: vi.fn(),
      onSearchHistory: vi.fn(),
      onGoToBranch: vi.fn(),
      onGoToTag: vi.fn(),
      onGoToStash: vi.fn(),
      onGoBack: vi.fn(),
      onGoForward: vi.fn(),
    };
    const commands = buildPaletteCommands({
      appState: makeAppState({ status }),
      onShowShortcuts: vi.fn(),
      onFocusCommitMessage: vi.fn(),
      tabs: tabs(),
      app: { onReopenClosedTab: vi.fn() },
      goTo,
      // "Stage all changes" is one of the diff commands.
      diff: {
        settings: { ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto", algorithm: "Default", showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 },
        update: vi.fn(),
        currentFile: null,
        requestDiscardCurrentFile: vi.fn(),
        requestDiscardAllUnstaged: vi.fn(),
        openCurrentFileHistory: vi.fn(),
      },
    });
    const ids = ["show-shortcuts", "refresh", "pull", "stage-all", "focus-commit-message", "close-tab", "reopen-closed-tab", "go-back", "go-forward"] as const;
    for (const id of ids) {
      const command = commands.find((candidate) => candidate.shortcut === id);
      expect({ id, label: command?.label }).toEqual({ id, label: globalShortcut(id).description });
    }
  });

  it("marks the toolbar's Fetch, Pull and Push, Refresh and the commit message", () => {
    const onFocusCommitMessage = vi.fn();
    const commands = buildPaletteCommands({ appState: makeAppState(), onFocusCommitMessage });
    expect(shortcutOf(commands, "refresh")).toBe("refresh");
    expect(shortcutOf(commands, "pull")).toBe("pull");
    expect(shortcutOf(commands, "fetch-remote:origin")).toBe("fetch");
    expect(shortcutOf(commands, "push-branch:origin")).toBe("push");
    expect(shortcutOf(commands, "push-branch-to")).toBeUndefined();
    const focus = commands.find((command) => command.id === "focus-commit-message");
    expect(focus?.shortcut).toBe("focus-commit-message");
    expect(focus?.label).toBe("Go to commit message");
    focus!.run();
    expect(onFocusCommitMessage).toHaveBeenCalled();
    // One command per shortcut.
    const marked = commands.flatMap((command) => (command.shortcut === undefined ? [] : [command.shortcut]));
    expect(new Set(marked).size).toBe(marked.length);
  });

  it("fetches from the upstream's remote, and publishes a branch without one", () => {
    const remotes = [
      { name: "backup", fetchUrl: "https://example.com/b.git", pushUrl: null, authMode: null, authUsername: null },
      { name: "origin", fetchUrl: "https://example.com/o.git", pushUrl: null, authMode: null, authUsername: null },
    ];
    const tracking = buildPaletteCommands({
      appState: makeAppState({ remotes, upstream: { localBranch: "main", remoteName: "origin", remoteBranch: "main" } }),
    });
    expect(shortcutOf(tracking, "fetch-remote:origin")).toBe("fetch");
    expect(shortcutOf(tracking, "fetch-remote:backup")).toBeUndefined();

    const untracked = buildPaletteCommands({ appState: makeAppState({ remotes, upstream: null }) });
    expect(shortcutOf(untracked, "fetch-remote:backup")).toBe("fetch");
    expect(shortcutOf(untracked, "push-branch-to")).toBe("push");
    expect(untracked.some((command) => command.shortcut === "pull")).toBe(false);
  });

  it("pushes to the push remote, and publishes where push.autoSetupRemote sends a branch (#1295, #1296)", () => {
    const remotes = [
      { name: "fork", fetchUrl: "https://example.com/f.git", pushUrl: null, authMode: null, authUsername: null },
      { name: "origin", fetchUrl: "https://example.com/o.git", pushUrl: null, authMode: null, authUsername: null },
    ];
    const triangular = buildPaletteCommands({
      appState: makeAppState({
        remotes,
        upstream: { localBranch: "main", remoteName: "origin", remoteBranch: "main", pushRemote: "fork", pushBranch: "main" },
      }),
    });
    expect(shortcutOf(triangular, "push-branch:fork")).toBe("push");
    expect(shortcutOf(triangular, "push-branch:origin")).toBeUndefined();

    const base = makeAppState().state.headInfo;
    const auto = buildPaletteCommands({
      appState: makeAppState({ remotes, upstream: null, headInfo: { ...base, autoPushRemote: "fork" } }),
    });
    expect(shortcutOf(auto, "push-branch:fork")).toBe("push");
    expect(shortcutOf(auto, "push-branch-to")).toBeUndefined();
  });

  it("keeps the shortcut on a command that can't run now, with its reason", () => {
    const commands = buildPaletteCommands({ appState: makeAppState({ pending: true }) });
    const push = commands.find((command) => command.shortcut === "push");
    expect(push?.disabledReason).toBeDefined();
  });
});

// #990: one name per action; toggles name the state they set; "…" when a confirmation follows.
describe("command names (#990)", () => {
  const settings = { ignoreWhitespace: false, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto" as const, algorithm: "Default" as const, showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 };
  const diff = (extra: Record<string, unknown> = {}) => ({
    settings,
    update: vi.fn(),
    currentFile: "a.txt" as string | null,
    requestDiscardCurrentFile: vi.fn(),
    requestDiscardAllUnstaged: vi.fn(),
    openCurrentFileHistory: vi.fn(),
    ...extra,
  });
  const labelOf = (commands: Command[], id: string) => commands.find((command) => command.id === id)?.label;
  const unstaged = { status: [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const }] };

  it("names the state each diff toggle sets, and the context steps as the toolbar does", () => {
    const off = commandsFor(makeAppState(unstaged), {
      diff: diff({ currentDiff: { path: "src/a.ts", canShowWholeFile: true, wrapped: false, wholeFile: false, toggleWrap: vi.fn(), toggleWholeFile: vi.fn() } }),
    });
    expect(labelOf(off, "toggle-ignore-whitespace")).toBe("Ignore whitespace");
    expect(labelOf(off, "toggle-show-whitespace")).toBe("Show whitespace");
    expect(labelOf(off, "toggle-syntax-highlighting")).toBe("Hide syntax highlighting");
    expect(labelOf(off, "toggle-wrap-lines")).toBe("Wrap lines (src/a.ts)");
    expect(labelOf(off, "toggle-show-whole-file")).toBe("Show whole file (src/a.ts)");
    expect(labelOf(off, "increase-context-lines")).toBe("More context lines");
    expect(labelOf(off, "decrease-context-lines")).toBe("Fewer context lines");

    const on = commandsFor(makeAppState(unstaged), {
      diff: diff({
        settings: { ...settings, ignoreWhitespace: true, showWhitespace: true, syntaxHighlight: false },
        currentDiff: { path: "src/a.ts", canShowWholeFile: true, wrapped: true, wholeFile: true, toggleWrap: vi.fn(), toggleWholeFile: vi.fn() },
      }),
    });
    expect(labelOf(on, "toggle-ignore-whitespace")).toBe("Stop ignoring whitespace");
    expect(labelOf(on, "toggle-show-whitespace")).toBe("Hide whitespace");
    expect(labelOf(on, "toggle-syntax-highlighting")).toBe("Show syntax highlighting");
    expect(labelOf(on, "toggle-wrap-lines")).toBe("Stop wrapping lines (src/a.ts)");
    expect(labelOf(on, "toggle-show-whole-file")).toBe("Show changes only (src/a.ts)");
  });

  it("ends the commands that open a confirmation or a form in …", () => {
    const commands = commandsFor(makeAppState(unstaged), { diff: diff() });
    expect(labelOf(commands, "discard-current-file")).toBe("Discard changes in current file…");
    expect(labelOf(commands, "discard-all-unstaged")).toBe("Discard all unstaged changes…");
    expect(labelOf(commands, "add-remote")).toBe("Add remote…");
    expect(labelOf(commands, "push-branch-to")).toBe("Push current branch to…");
    expect(labelOf(commands, "push-branch:origin")).toBe("Push current branch to origin");
  });

  // #993: tags have their own group, before the remotes.
  it("lists every tag command under Tags", () => {
    const tags = [{ name: "v1", targetId: "c1", commitId: "c1", annotated: false, message: null, taggerName: null, timestamp: null, creatorTimestamp: null, versionRank: 0 }];
    // A HEAD commit, for "Create tag at HEAD…".
    const headInfo = { ...makeAppState().state.headInfo, headId: "c1" };
    const commands = commandsFor(makeAppState({ tags, headInfo }));
    for (const id of ["create-tag-head", "checkout-tag:v1", "delete-tag:v1", "delete-remote-tag:v1", "push-tags:origin"]) {
      expect({ id, group: commands.find((command) => command.id === id)?.group }).toEqual({ id, group: "Tags" });
    }
    expect(COMMAND_GROUPS.indexOf("Tags")).toBe(COMMAND_GROUPS.indexOf("Branches") + 1);
  });
});

// #991: the commit menu's rebase entries in the palette.
describe("rebase from the selected commit (#991)", () => {
  const commit = (id: string, parentIds: string[]) => ({ id, shortId: id, summary: `commit ${id}`, authorName: "T", authorEmail: "t@example.com", timestamp: 0, parentIds, branchRefs: [], remoteBranchRefs: [] });
  const head = { headId: "c1", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null };
  const state = (selected: string) => ({ selectedRow: { commitId: selected }, commits: [commit("c1", ["c2"]), commit("c2", ["c3"]), commit("c3", [])], headInfo: head });

  it("offers Rebase current branch onto and Interactive rebase from the selected commit, opening the planner", () => {
    const appState = makeAppState(state("c2"));
    const commands = commandsFor(appState);
    const onto = commands.find((command) => command.id === "rebase-onto-selected");
    expect(onto?.label).toBe("Rebase current branch onto c2…");
    onto!.run();
    expect(appState.openRebasePlanner).toHaveBeenCalledWith("c2");
    const interactive = commands.find((command) => command.id === "interactive-rebase-selected");
    expect(interactive?.label).toBe("Interactive rebase from c2…");
    interactive!.run();
    expect(appState.openRebaseSelection).toHaveBeenCalledWith("c3", new Map([["c2", "Pick"]]));
  });

  it("lists an interactive rebase from a root commit as unavailable, saying why", () => {
    const commands = buildPaletteCommands({ appState: makeAppState(state("c3")), sidebar: sidebar(), tabs: tabs() });
    expect(commands.find((command) => command.id === "interactive-rebase-selected")?.disabledReason).toBe(
      "Merge and root commits can't be rebased.",
    );
  });
});

// #1021: what the empty palette suggests first.
describe("suggested commands (#1021)", () => {
  const suggested = (overrides: Partial<AppState>, extra: Partial<Omit<CommandContext, "appState">> = {}) =>
    commandsFor(makeAppState(overrides), extra)
      .filter((command) => command.suggested === true)
      .map((command) => command.id);
  const upstream = { localBranch: "main", remoteName: "origin", remoteBranch: "main" };

  it("suggests nothing in a quiet state", () => {
    expect(suggested({}, { onFocusCommitMessage: vi.fn() })).toEqual([]);
  });

  it("suggests Pull while the branch is behind its upstream", () => {
    expect(suggested({ upstream: { ...upstream, ahead: 0, behind: 2 } })).toEqual(["pull"]);
  });

  it("suggests writing the commit message while changes are staged", () => {
    const status = [{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" as const }];
    expect(suggested({ status }, { onFocusCommitMessage: vi.fn() })).toEqual(["focus-commit-message"]);
  });

  it("suggests continuing or aborting what is paused", () => {
    expect(suggested({ rebaseProgress: { currentStep: 1, totalSteps: 2 } }).sort()).toEqual(["rebase-abort", "rebase-continue"]);
    expect(suggested({ mergeMessage: "Merge x" })).toEqual(["merge-abort"]);
  });
});

describe("history commands (#1319)", () => {
  const headInfo = makeAppState().state.headInfo;

  it("offers Fetch more history and Fetch full history from the upstream's remote in a shallow repository", () => {
    const appState = makeAppState({ headInfo: { ...headInfo, shallow: true } });
    const commands = commandsFor(appState);
    const more = commands.find((command) => command.id === "fetch-more-history")!;
    const full = commands.find((command) => command.id === "fetch-full-history")!;
    expect(more.label).toBe("Fetch more history");
    expect(full.label).toBe("Fetch full history");
    expect(more.keywords).toEqual(expect.arrayContaining(["shallow", "deepen", "history"]));
    expect(full.keywords).toEqual(expect.arrayContaining(["shallow", "unshallow", "history"]));
    more.run();
    expect(appState.fetchHistory).toHaveBeenCalledWith("origin", { kind: "Deepen", commits: 100 });
    full.run();
    expect(appState.fetchHistory).toHaveBeenCalledWith("origin", { kind: "Unshallow" });
  });

  it("has neither in a complete repository", () => {
    const ids = commandsFor(makeAppState()).map((command) => command.id);
    expect(ids).not.toContain("fetch-more-history");
    expect(ids).not.toContain("fetch-full-history");
  });

  it("lists them as unavailable while another action runs", () => {
    const all = buildPaletteCommands({
      appState: makeAppState({ headInfo: { ...headInfo, shallow: true }, pending: true }),
      sidebar: sidebar(),
      tabs: tabs(),
    });
    expect(all.find((command) => command.id === "fetch-more-history")?.disabledReason).toBe("Another action is in progress.");
  });

  it("offers Fetch all branches for a remote that fetches one branch", () => {
    const origin = makeAppState().state.remotes[0];
    const appState = makeAppState({
      remotes: [{ ...origin, singleBranch: true }, { ...origin, name: "fork" }],
    });
    const commands = commandsFor(appState);
    const all = commands.find((command) => command.id === "fetch-all-branches:origin")!;
    expect(all.label).toBe("Fetch all branches from origin");
    expect(commands.some((command) => command.id === "fetch-all-branches:fork")).toBe(false);
    all.run();
    expect(appState.fetchHistory).toHaveBeenCalledWith("origin", { kind: "AllBranches" });
  });
});

describe("Find in diff (#1345)", () => {
  it("is offered while a pane can show the find bar, and opens it", () => {
    expect(commandsFor(makeAppState()).some((c) => c.id === "find-in-diff")).toBe(false);
    const { unmount } = render(createElement(FindScope, null, createElement("p", null, "diff")));
    const find = commandsFor(makeAppState()).find((c) => c.id === "find-in-diff");
    expect(find?.label).toBe("Find in diff");
    expect(find?.group).toBe("Diff");
    act(() => find!.run());
    expect(screen.getByRole("searchbox", { name: "Find" })).toHaveFocus();
    unmount();
  });
});

describe("Commit all and Commit with no changes (#1349)", () => {
  const modified = { path: "a.txt", oldPath: null, staged: false, kind: "Modified" as const };
  const untracked = { path: "n.txt", oldPath: null, staged: false, kind: "New" as const };
  const staged = { path: "s.txt", oldPath: null, staged: true, kind: "Modified" as const };

  it("asks the commit box to commit every tracked change, or to make a commit with no changes", () => {
    const onCommitWith = vi.fn();
    const commands = commandsFor(makeAppState({ status: [modified, untracked] }), { onCommitWith });
    const all = commands.find((c) => c.id === "commit-all")!;
    const empty = commands.find((c) => c.id === "commit-empty")!;
    expect(all.label).toBe("Commit all changes");
    expect(empty.label).toBe("Commit with no changes");

    all.run();
    expect(onCommitWith).toHaveBeenLastCalledWith("all");
    empty.run();
    expect(onCommitWith).toHaveBeenLastCalledWith("empty");
  });

  it("offers Commit all only with a tracked change, and an empty commit only with nothing staged", () => {
    const onCommitWith = vi.fn();
    const ids = (status: StatusEntry[]) => commandsFor(makeAppState({ status }), { onCommitWith }).map((c) => c.id);
    expect(ids([untracked])).not.toContain("commit-all");
    expect(ids([untracked])).toContain("commit-empty");
    expect(ids([staged, modified])).toContain("commit-all");
    expect(ids([staged])).not.toContain("commit-empty");
  });

  it("isn't offered while the repository is busy", () => {
    const onCommitWith = vi.fn();
    const ids = commandsFor(makeAppState({ status: [modified], pending: true }), { onCommitWith }).map((c) => c.id);
    expect(ids).not.toContain("commit-all");
    expect(ids).not.toContain("commit-empty");
  });
});

describe("Cherry-pick and Revert without committing (#1350)", () => {
  const graphCommit = (id: string, parentIds: string[]) => ({
    id,
    shortId: id,
    summary: `commit ${id}`,
    authorName: "Test",
    authorEmail: "test@example.com",
    timestamp: 0,
    parentIds,
    branchRefs: [],
    remoteBranchRefs: [],
  });
  const headInfo = { ...makeAppState().state.headInfo, headId: "c1" };
  const commitCommands = () => ({
    onCherryPick: vi.fn(),
    onRevert: vi.fn(),
    onChooseParent: vi.fn(),
    onReset: vi.fn(),
    onApplyWithoutCommit: vi.fn(),
  });

  it("runs the commit menu's own actions for the selected commit", () => {
    const appState = makeAppState({
      selectedRow: { commitId: "c2" },
      commits: [graphCommit("c1", ["c2"]), graphCommit("c2", ["c3"])],
      headInfo,
    });
    const commit = commitCommands();
    const commands = commandsFor(appState, { commit });
    const pick = commands.find((c) => c.id === "cherry-pick-selected-without-committing")!;
    const revert = commands.find((c) => c.id === "revert-selected-without-committing")!;
    expect(pick.label).toBe("Cherry-pick c2 onto main without committing");
    expect(revert.label).toBe("Revert c2 without committing");

    pick.run();
    expect(commit.onApplyWithoutCommit).toHaveBeenLastCalledWith("CherryPick", "c2");
    revert.run();
    expect(commit.onApplyWithoutCommit).toHaveBeenLastCalledWith("Revert", "c2");
  });

  it("asks for a merge commit's parent first", () => {
    const appState = makeAppState({
      selectedRow: { commitId: "m1" },
      commits: [graphCommit("c1", ["m1"]), graphCommit("m1", ["c2", "c3"])],
      headInfo,
    });
    const commit = commitCommands();
    const commands = commandsFor(appState, { commit });

    commands.find((c) => c.id === "revert-selected-without-committing")!.run();

    expect(commit.onChooseParent).toHaveBeenLastCalledWith("Revert", "m1", true);
    expect(commit.onApplyWithoutCommit).not.toHaveBeenCalled();
  });
});

// #1348
describe("Check out pull request…", () => {
  const repository = { provider: "GitHub" as const, host: "github.com", owner: "acme", name: "widget", remoteName: "origin" };
  const pullRequest = {
    id: "101",
    number: 7,
    title: "Add login",
    url: "https://github.com/acme/widget/pull/7",
    author: "rene",
    sourceBranch: "login",
    targetBranch: "main",
    state: "open",
    headRepository: "ada/widget",
    sameRepository: false,
  };
  const head = { commitId: "c".repeat(40), refName: "refs/remotes/origin/pr/7", upstream: null };

  function picker(overrides: Partial<UseAppStateResult> = {}) {
    const appState = {
      ...makeAppState({
        forgeRepositories: [repository],
        pullRequests: { origin: { pullRequests: [pullRequest], truncated: false } },
      }),
      ...overrides,
    };
    const command = commandsFor(appState).find((c) => c.id === "checkout-pull-request");
    return { appState, command };
  }

  it("is offered once pull requests are listed, and picks one by number or title", () => {
    expect(commandsFor(makeAppState()).some((c) => c.id === "checkout-pull-request")).toBe(false);
    const { command } = picker();
    expect(command?.label).toBe("Check out pull request…");
    expect(command?.group).toBe("Remotes");
    expect(command!.picker!.items("7").map((item) => item.label)).toEqual(["#7 Add login"]);
    expect(command!.picker!.items("login").map((item) => item.label)).toEqual(["#7 Add login"]);
  });

  it("fetches the chosen pull request and checks out its branch", async () => {
    const fetchPullRequest = vi.fn().mockResolvedValue(head);
    const checkoutPullRequestBranch = vi.fn().mockResolvedValue({ name: "pr/7-login", outcome: "Created" });
    const { command } = picker({ fetchPullRequest, checkoutPullRequestBranch });

    command!.picker!.items("")[0].run();

    await vi.waitFor(() => expect(checkoutPullRequestBranch).toHaveBeenCalledWith(7, "login", head, false));
    expect(fetchPullRequest).toHaveBeenCalledWith("origin", {
      provider: "GitHub",
      number: 7,
      sourceBranch: "login",
      sameRepository: false,
      headRepository: "ada/widget",
    });
  });

  it("asks about a branch that diverged from the pull request", async () => {
    const openDialog = vi.fn();
    const fetchPullRequest = vi.fn().mockResolvedValue(head);
    const checkoutPullRequestBranch = vi.fn().mockResolvedValue({ name: "pr/7-login", outcome: "Diverged" });
    const { command } = picker({ fetchPullRequest, checkoutPullRequestBranch, openDialog });

    command!.picker!.items("")[0].run();

    await vi.waitFor(() =>
      expect(openDialog).toHaveBeenCalledWith({
        kind: "pullRequestDiverged",
        number: 7,
        sourceBranch: "login",
        name: "pr/7-login",
        head,
      }),
    );
  });

  it("isn't offered while the repository is busy", () => {
    const appState = makeAppState({
      forgeRepositories: [repository],
      pullRequests: { origin: { pullRequests: [pullRequest], truncated: false } },
      rebaseProgress: { currentStep: 1, totalSteps: 2 },
    });
    expect(commandsFor(appState).some((c) => c.id === "checkout-pull-request")).toBe(false);
  });
});

// #1392, #1393, #1398, #1377: Sync, merging the selected commit or a tag, pushing up to the
// selected commit, and pushing notes.
describe("sync, merge and push commands (#1392, #1393, #1398, #1377)", () => {
  const commit = (id: string, parentIds: string[], refs: { branchRefs?: string[]; remoteBranchRefs?: string[] } = {}) => ({
    id,
    shortId: id.slice(0, 7),
    summary: `commit ${id}`,
    authorName: "T",
    authorEmail: "t@example.com",
    timestamp: 0,
    parentIds,
    branchRefs: refs.branchRefs ?? [],
    remoteBranchRefs: refs.remoteBranchRefs ?? [],
  });
  const ids = {
    c1: "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1",
    c2: "c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2",
    c3: "c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3",
    s1: "5151515151515151515151515151515151515151",
  };
  const upstream = {
    localBranch: "main",
    remoteName: "origin",
    remoteBranch: "main",
    ahead: 1,
    behind: 0,
    pushRemote: "origin",
    pushBranch: "main",
    trackingName: "origin/main",
  };
  // c1 (HEAD) → c2 (origin/main) → c3; s1 (side) → c3.
  const graph = [
    commit(ids.c1, [ids.c2], { branchRefs: ["main"] }),
    commit(ids.s1, [ids.c3], { branchRefs: ["side"] }),
    commit(ids.c2, [ids.c3], { remoteBranchRefs: ["origin/main"] }),
    commit(ids.c3, []),
  ];
  const state = (selected: string | null) => ({
    upstream,
    commits: graph,
    selectedRow: selected === null ? ("uncommitted" as const) : { commitId: selected },
    headInfo: { ...makeAppState().state.headInfo, headId: ids.c1 },
  });

  it("offers Sync with the branch and its upstream, on its own shortcut", () => {
    const appState = makeAppState(state(null));
    const sync = commandsFor(appState).find((command) => command.id === "sync");
    expect(sync).toMatchObject({ label: "Sync main with origin/main", group: "Remotes", shortcut: "sync" });
    sync!.run();
    expect(appState.syncCurrentBranch).toHaveBeenCalled();
  });

  it("leaves Sync out without an upstream", () => {
    const commands = commandsFor(makeAppState({ ...state(null), upstream: null }));
    expect(commands.some((command) => command.id === "sync")).toBe(false);
  });

  it("offers Push notes to each remote", () => {
    const appState = makeAppState(state(null));
    const push = commandsFor(appState).find((command) => command.id === "push-notes:origin");
    expect(push?.label).toBe("Push notes to origin");
    push!.run();
    expect(appState.pushNotes).toHaveBeenCalledWith("origin");
  });

  it("merges the selected commit through the merge dialog", () => {
    const appState = makeAppState(state(ids.s1));
    const merge = commandsFor(appState).find((command) => command.id === "merge-selected");
    expect(merge?.label).toBe("Merge 5151515 into main…");
    merge!.run();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "merge", branchName: ids.s1 });
  });

  it("lists merging a commit the branch already has as unavailable, saying why", () => {
    // The palette lists it as unavailable; `buildCommands` (`commandsFor`) leaves it out.
    const palette = buildPaletteCommands({ appState: makeAppState(state(ids.c2)), sidebar: sidebar(), tabs: tabs() });
    const merge = palette.find((command) => command.id === "merge-selected");
    expect(merge?.disabledReason).toBe("Already part of main.");
  });

  it("pushes up to the selected unpushed commit, and only that", () => {
    const appState = makeAppState(state(ids.c1));
    const push = commandsFor(appState).find((command) => command.id === "push-selected");
    expect(push?.label).toBe("Push up to c1c1c1c to origin/main");
    push!.run();
    expect(appState.pushCommit).toHaveBeenCalledWith("origin", ids.c1, null);
    expect(commandsFor(makeAppState(state(ids.c2))).some((command) => command.id === "push-selected")).toBe(false);
    expect(commandsFor(makeAppState(state(ids.s1))).some((command) => command.id === "push-selected")).toBe(false);
  });

  it("merges a tag through the merge dialog, by its ref", () => {
    const appState = makeAppState(state(null));
    const merge = commandsFor(appState).find((command) => command.id === "merge-tag:v1.0");
    expect(merge).toMatchObject({ label: "Merge tag v1.0 into main…", group: "Tags" });
    merge!.run();
    expect(appState.openDialog).toHaveBeenCalledWith({ kind: "merge", branchName: "refs/tags/v1.0" });
  });

  it("fetches the first remote for a local upstream's Fetch shortcut (#1412)", () => {
    const local = { ...upstream, remoteName: ".", remoteBranch: "base", trackingName: "base" };
    const commands = commandsFor(makeAppState({ ...state(null), upstream: local }));
    expect(commands.find((command) => command.shortcut === "fetch")?.id).toBe("fetch-remote:origin");
    expect(commands.find((command) => command.id === "sync")?.label).toBe("Sync main with base");
  });
});
