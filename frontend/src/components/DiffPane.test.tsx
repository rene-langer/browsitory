import { act, cleanup, fireEvent, render, render as rtlRender, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_DIFF_OPTIONS, RepoError, WHOLE_FILE_CONTEXT_LINES, WHOLE_FILE_LINE_LIMIT } from "../ipc/RepoClient";
import type { ConflictSegment, DiffAlgorithm, DiffHunk, DiffOptions, RepoClient, StatusEntry } from "../ipc/RepoClient";
import { useState, type ReactNode } from "react";
import { DiffSettingsContext } from "../state/useDiffSettings";
import { CommitMessageSettingsContext } from "../state/useCommitMessageSettings";
import type { ExternalToolsApi } from "../state/useExternalTools";
import { DiffPane as WorkspaceDiffPane, type DiscardRequest, type StashActions } from "./DiffPane";
import { WorkspaceActionsContext, type WorkspaceActions } from "../state/useWorkspaceActions";
import { splitWorkspaceActions, testWorkspaceActions } from "../test/workspaceActions";
import styles from "./DiffPane.module.css";
import diffPaneCss from "./DiffPane.module.css?raw";
import { cascadedValue, rulesOf, subjectOf } from "../test/cssCascade";
import { fakeRepoClient, commitFiles } from "../test/fakeRepoClient";
import { describedByText } from "../test/describedBy";
import { chooseCommitMenuItem, commitMenuItems } from "../test/commitMenu";
import { chooseViewOption } from "../test/viewMenu";
import { FILE_EXPAND_LIMIT, FILE_SECTION_STEP } from "../lib/largeDiff";
import { blameOf, NO_BLAME } from "../test/blame";
import { writeCommitAllWhenNothingStaged } from "../lib/commitOptions";

const TEST_REPO_PATH = "/repo";

// Split view and whole file persist in localStorage (#640): no test may leave them on.
afterEach(() => localStorage.clear());

// A working-tree row's "path (Kind)" label (#639): the kind is a visually hidden part of it.
function rowLabel(label: string): HTMLElement {
  return screen.getByText(
    (_, element) =>
      element?.tagName === "SPAN" && element.textContent === label && element.closest('[role="option"]') !== null,
  );
}

type PaneProps = React.ComponentProps<typeof WorkspaceDiffPane>;

// `DiffPane` reads its actions from `WorkspaceActionsContext` (#491). The tests pass them as props
// alongside the data, as before: this wrapper provides them and passes the rest on. It also owns
// the discard confirmation as `RepoWorkspace` does (#493): `discardRequest` is the one open at
// first, and `onDiscardRequestChange` sees every change.
function DiffPane(
  props: Omit<PaneProps, "discardRequest" | "onDiscardRequestChange"> &
    Partial<Pick<PaneProps, "discardRequest" | "onDiscardRequestChange">> &
    Partial<WorkspaceActions>,
) {
  const [actions, { discardRequest: initialDiscardRequest = null, onDiscardRequestChange, ...paneProps }] =
    splitWorkspaceActions(props);
  const [discardRequest, setDiscardRequest] = useState<DiscardRequest | null>(initialDiscardRequest);
  return (
    <WorkspaceActionsContext.Provider value={testWorkspaceActions(actions)}>
      <WorkspaceDiffPane
        {...paneProps}
        discardRequest={discardRequest}
        onDiscardRequestChange={(request) => {
          onDiscardRequestChange?.(request);
          setDiscardRequest(request);
        }}
      />
    </WorkspaceActionsContext.Provider>
  );
}

function fakeClient(overrides: Partial<RepoClient> = {}): RepoClient {
  return fakeRepoClient(overrides, "empty");
}

const noopHandlers = {
  onStageFile: vi.fn(),
  onUnstageFile: vi.fn(),
  onStageAllFiles: vi.fn(),
  onUnstageAllFiles: vi.fn(),
  onStageHunk: vi.fn(),
  onUnstageHunk: vi.fn(),
  onDiscardHunk: vi.fn(),
  onStageLines: vi.fn(),
  onUnstageLines: vi.fn(),
  onDiscardLines: vi.fn(),
  onCommit: vi.fn(async () => true),
  onSaveStash: vi.fn(),
  onOpenStashDialog: vi.fn(),
  onSelectRow: vi.fn(),
  onResolveConflict: vi.fn(),
  onResolveAddDeleteConflict: vi.fn(),
  onDiscardFile: vi.fn(),
  onDiscardAllUnstaged: vi.fn(),
  onIgnorePath: vi.fn(),
};

function renderUncommitted(
  client: RepoClient,
  status: StatusEntry[],
  overrides: Partial<React.ComponentProps<typeof DiffPane>> = {},
) {
  return render(
    <DiffPane
      repoPath={TEST_REPO_PATH}
      client={client}
      selectedRow="uncommitted"
      status={status}
      mergeMessage={null}
      rebaseProgress={null}
      {...noopHandlers}
      {...overrides}
    />,
  );
}

function renderCommit(client: RepoClient, commitId: string, overrides: Partial<React.ComponentProps<typeof DiffPane>> = {}) {
  return render(
    <DiffPane
      repoPath={TEST_REPO_PATH}
      client={client}
      selectedRow={{ commitId }}
      status={[]}
      mergeMessage={null}
      rebaseProgress={null}
      {...noopHandlers}
      {...overrides}
    />,
  );
}

describe("DiffPane", () => {
  describe("uncommitted", () => {
    const status: StatusEntry[] = [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
      { path: "b.txt", oldPath: null, staged: true, kind: "New" },
    ];

    it("focuses the commit message once the amend prefill is in and reports it", async () => {
      const onCommitMessageFocused = vi.fn();
      renderUncommitted(fakeClient({ getCommitMessage: async () => "head message" }), status, {
        amendMode: true,
        headInfo: { headId: "abc", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
        focusCommitMessage: true,
        onCommitMessageFocused,
      });

      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("head message"));
      // Focus runs in a passive effect after the prefill commit, so under load it can land a tick
      // after the value is visible.
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveFocus());
      expect(onCommitMessageFocused).toHaveBeenCalled();
    });

    it("renders an icon-only Stage control for unstaged entries and Unstage for staged ones", () => {
      renderUncommitted(fakeClient({}), status);

      expect(screen.getByRole("button", { name: "Stage a.txt" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Unstage b.txt" })).toBeInTheDocument();
    });

    it("renders the first file's diff with no click needed, and fetches no other (#639)", async () => {
      const hunks: DiffHunk[] = [
        { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ origin: "Add", content: "changed line" }] },
      ];
      const getWorkingDiff = vi.fn(async () => hunks);
      renderUncommitted(fakeClient({ getWorkingDiff }), status);

      expect(await screen.findAllByText(/changed line/)).toHaveLength(1);
      expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "a.txt", false, DEFAULT_DIFF_OPTIONS);
      expect(getWorkingDiff).not.toHaveBeenCalledWith(TEST_REPO_PATH, "b.txt", true, DEFAULT_DIFF_OPTIONS);
    });

    it("shows Stage Hunk (not Unstage Hunk) and Discard Hunk for an unstaged file's diff", async () => {
      const hunks: DiffHunk[] = [
        { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ origin: "Add", content: "x" }] },
      ];
      // Only a.txt (unstaged) gets hunks — b.txt (staged) stays empty, so the assertions below
      // are unambiguous now that both sections render at once.
      const getWorkingDiff = vi.fn(async (_repoPath: string, path: string) => (path === "a.txt" ? hunks : []));
      renderUncommitted(fakeClient({ getWorkingDiff }), status);

      expect(await screen.findByText("Stage hunk")).toBeInTheDocument();
      expect(screen.queryByText("Unstage hunk")).not.toBeInTheDocument();
      expect(screen.getByText("Discard hunk")).toBeInTheDocument();
    });

    it("shows Unstage Hunk (not Stage Hunk) for a staged file's diff", async () => {
      const hunks: DiffHunk[] = [
        { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ origin: "Add", content: "x" }] },
      ];
      // Only b.txt (staged) gets hunks this time — a.txt stays empty.
      const getWorkingDiff = vi.fn(async (_repoPath: string, path: string) => (path === "b.txt" ? hunks : []));
      renderUncommitted(fakeClient({ getWorkingDiff }), status);
      fireEvent.click(screen.getByRole("option", { name: /^b\.txt/ }));

      expect(await screen.findByText("Unstage hunk")).toBeInTheDocument();
      expect(screen.queryByText("Stage hunk")).not.toBeInTheDocument();
    });

    it("clicking Stage Hunk calls onStageHunk with that section's path and the hunk's start lines", async () => {
      const hunks: DiffHunk[] = [
        { oldStart: 3, oldLines: 1, newStart: 4, newLines: 1, lines: [{ origin: "Add", content: "x" }] },
      ];
      const onStageHunk = vi.fn();
      renderUncommitted(fakeClient({ getWorkingDiff: async () => hunks }), status, { onStageHunk });

      fireEvent.click(await screen.findByText("Stage hunk"));

      expect(onStageHunk).toHaveBeenCalledWith("a.txt", 3, 4, { contextLines: 3, algorithm: "Default" }, ["x"]);
    });

    it("refetches the shown file after its hunk was staged, not on a status that is merely new (PERF-001)", async () => {
      const hunks: DiffHunk[] = [
        { oldStart: 3, oldLines: 1, newStart: 4, newLines: 1, lines: [{ origin: "Add", content: "x" }] },
      ];
      // Only a.txt (unstaged) gets a hunk — b.txt stays empty, so there's exactly one "Stage
      // hunk" button to click.
      const getWorkingDiff = vi.fn(async (_repoPath: string, path: string) => (path === "a.txt" ? hunks : []));
      const client = fakeClient({ getWorkingDiff });
      const { rerender } = renderUncommitted(client, status);

      await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledTimes(1));
      fireEvent.click(await screen.findByText("Stage hunk"));
      await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledTimes(2));
      getWorkingDiff.mockClear();

      // A status array that is new by reference but didn't come from a refresh (same content,
      // different identity, and no `refreshGeneration` change) must not refetch every open
      // section on its own — only the path the hunk action touched is invalidated. (A real
      // refresh *does* invalidate every open section; see the `refreshGeneration` test below.)
      rerender(
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={client}
          selectedRow="uncommitted"
          status={[...status]}
          mergeMessage={null}
          rebaseProgress={null}
          {...noopHandlers}
        />,
      );

      await act(async () => {});
      expect(getWorkingDiff).not.toHaveBeenCalled();
    });

    it("refetches both sides of a partially-staged file, only after the hunk action settles", async () => {
      const partial: StatusEntry[] = [
        { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
        { path: "a.txt", oldPath: null, staged: true, kind: "Modified" },
      ];
      const hunk: DiffHunk = { oldStart: 3, oldLines: 1, newStart: 4, newLines: 1, lines: [{ origin: "Add", content: "x" }] };
      // Only the unstaged side has a hunk to stage, so there's exactly one "Stage hunk" button.
      const getWorkingDiff = vi.fn(async (_repoPath: string, _path: string, staged: boolean) => (staged ? [] : [hunk]));
      let settle: () => void = () => {};
      const onStageHunk = vi.fn(
        () =>
          new Promise<void>((resolve) => {
            settle = resolve;
          }),
      );
      renderUncommitted(fakeClient({ getWorkingDiff }), partial, { onStageHunk });

      await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledTimes(1));
      getWorkingDiff.mockClear();

      fireEvent.click(await screen.findByText("Stage hunk"));
      expect(onStageHunk).toHaveBeenCalledWith("a.txt", 3, 4, { contextLines: 3, algorithm: "Default" }, ["x"]);
      // Nothing refetches while the mutation is still in flight — a refetch now could read the
      // index before the backend applied the change, with nothing to correct it afterward.
      await act(async () => {});
      expect(getWorkingDiff).not.toHaveBeenCalled();

      await act(async () => settle());

      await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledTimes(1));
      expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "a.txt", false, DEFAULT_DIFF_OPTIONS);
      // The staged side's version moved too, so it shows the new index once opened.
      fireEvent.click(screen.getByRole("option", { name: /^a\.txt/, selected: false }));
      await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "a.txt", true, DEFAULT_DIFF_OPTIONS));
    });

    it("refetches the shown diff when refreshGeneration advances, with no hunk action involved", async () => {
      const getWorkingDiff = vi.fn(async () => []);
      const client = fakeClient({ getWorkingDiff });
      const { rerender } = renderUncommitted(client, status, { refreshGeneration: 0 });

      await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledTimes(1));
      getWorkingDiff.mockClear();

      // What a palette Refresh, stash apply or pull looks like from here: `useAppState.refresh()`
      // advances `refreshGeneration`, while `status` may well be content-identical.
      rerender(
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={client}
          selectedRow="uncommitted"
          status={status}
          refreshGeneration={1}
          mergeMessage={null}
          rebaseProgress={null}
          {...noopHandlers}
        />,
      );

      await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledTimes(1));
      expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "a.txt", false, DEFAULT_DIFF_OPTIONS);
    });

    it("clicking the Stage control calls onStageFile with that path", () => {
      const onStageFile = vi.fn();
      renderUncommitted(fakeClient({}), status, { onStageFile });

      fireEvent.click(screen.getByRole("button", { name: "Stage a.txt" }));

      expect(onStageFile).toHaveBeenCalledWith("a.txt");
    });

    describe("file actions", () => {
      const fileStatus: StatusEntry[] = [
        { path: "src/a.ts", oldPath: null, staged: false, kind: "Modified" },
        { path: "logs/run.log", oldPath: null, staged: false, kind: "New" },
        { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" },
      ];
      const render = (overrides: Partial<React.ComponentProps<typeof DiffPane>> = {}) =>
        renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), fileStatus, overrides);

      it("discards a tracked file after confirming from the actions button", () => {
        const onDiscardFile = vi.fn();
        render({ onDiscardFile });

        fireEvent.click(screen.getByRole("button", { name: "Actions for src/a.ts" }));
        fireEvent.click(screen.getByRole("menuitem", { name: "Discard changes…" }));
        const dialog = screen.getByRole("dialog", { name: "Discard changes", hidden: true });
        expect(within(dialog).getByText("Discard changes to src/a.ts? Undo can bring them back.")).toBeInTheDocument();
        expect(onDiscardFile).not.toHaveBeenCalled();
        fireEvent.click(within(dialog).getByRole("button", { name: "Discard changes", hidden: true }));

        expect(onDiscardFile).toHaveBeenCalledWith("src/a.ts");
      });

      it("does not discard when the dialog is cancelled", () => {
        const onDiscardFile = vi.fn();
        render({ onDiscardFile });

        fireEvent.click(screen.getByRole("button", { name: "Actions for src/a.ts" }));
        fireEvent.click(screen.getByRole("menuitem", { name: "Discard changes…" }));
        fireEvent.click(screen.getByText("Cancel"));

        expect(onDiscardFile).not.toHaveBeenCalled();
      });

      it("opens the same menu on right-click of the file header", () => {
        render();

        fireEvent.contextMenu(rowLabel("src/a.ts (Modified)"));

        expect(screen.getByRole("menuitem", { name: "Discard changes…" })).toBeInTheDocument();
      });

      it.each([
        ["Escape", (item: HTMLElement) => fireEvent.keyDown(item, { key: "Escape" })],
        ["Tab", (item: HTMLElement) => fireEvent.keyDown(item, { key: "Tab" })],
        ["item activation", (item: HTMLElement) => fireEvent.click(item)],
      ])("a file header right-click menu returns focus to its '…' on %s", (label, close) => {
        render();
        fireEvent.contextMenu(rowLabel("src/a.ts (Modified)"));
        close(screen.getByRole("menuitem", { name: label === "item activation" ? "Stash file…" : "Discard changes…" }));
        expect(screen.queryByRole("menu")).toBeNull();
        expect(screen.getByRole("button", { name: "Actions for src/a.ts" })).toHaveFocus();
      });

      it("a contextmenu from a header control (keyboard) returns focus to '…'", () => {
        render();
        const stage = screen.getByRole("button", { name: "Stage src/a.ts" });
        stage.focus();
        fireEvent.contextMenu(stage, { clientX: 0, clientY: 0 });
        fireEvent.keyDown(screen.getByRole("menuitem", { name: "Discard changes…" }), { key: "Escape" });
        expect(screen.getByRole("button", { name: "Actions for src/a.ts" })).toHaveFocus();
      });

      it("opens the menu for the selected row with Shift+F10", () => {
        render();
        fireEvent.click(rowLabel("src/a.ts (Modified)"));

        fireEvent.keyDown(screen.getByRole("listbox", { name: "Unstaged changes" }), { key: "F10", shiftKey: true });

        expect(screen.getByRole("menuitem", { name: "Discard changes…" })).toBeInTheDocument();
      });

      it("a mouse click on '…' closes the menu the Menu key opened", () => {
        render();
        fireEvent.click(rowLabel("src/a.ts (Modified)"));
        fireEvent.keyDown(screen.getByRole("listbox", { name: "Unstaged changes" }), { key: "ContextMenu" });
        expect(screen.getByRole("menu")).toBeInTheDocument();
        const actions = screen.getByRole("button", { name: "Actions for src/a.ts" });

        fireEvent.mouseDown(actions);
        fireEvent.click(actions, { detail: 1 });

        expect(screen.queryByRole("menu")).toBeNull();
      });

      it("opens the menu of the row holding focus, not the selected row", () => {
        render();
        fireEvent.click(rowLabel("src/a.ts (Modified)"));
        const other = screen.getByRole("button", { name: "Stage logs/run.log" });
        other.focus();

        const prevented = !fireEvent.keyDown(other, { key: "ContextMenu" });

        expect(prevented).toBe(true);
        expect(screen.getByRole("menuitem", { name: "Ignore all *.log" })).toBeInTheDocument();
        fireEvent.keyDown(screen.getByRole("menuitem", { name: "Discard changes…" }), { key: "Escape" });
        expect(other).toHaveFocus();
      });

      it("a second click on '…' closes its menu", () => {
        render();
        const actions = screen.getByRole("button", { name: "Actions for src/a.ts" });
        fireEvent.click(actions, { detail: 1 });
        expect(actions).toHaveAttribute("aria-expanded", "true");

        fireEvent.mouseDown(actions);
        fireEvent.click(actions, { detail: 1 });

        expect(screen.queryByRole("menu")).toBeNull();
        expect(actions).toHaveAttribute("aria-expanded", "false");
        expect(actions).toHaveFocus();
      });

      it("a menu opened by clicking '…' returns focus to it, even if the click did not focus it", () => {
        render();
        screen.getByRole("button", { name: "Stage logs/run.log" }).focus();
        const actions = screen.getByRole("button", { name: "Actions for src/a.ts" });
        fireEvent.click(actions, { detail: 1 });
        fireEvent.keyDown(screen.getByRole("menuitem", { name: "Discard changes…" }), { key: "Escape" });
        expect(actions).toHaveFocus();
      });

      it("keeps list key bindings out of an open menu", () => {
        const onStageFile = vi.fn();
        const onUnstageFile = vi.fn();
        render({ onStageFile, onUnstageFile });
        fireEvent.click(rowLabel("src/a.ts (Modified)"));
        fireEvent.click(screen.getByRole("button", { name: "Actions for src/a.ts" }));
        const item = screen.getByRole("menuitem", { name: "Discard changes…" });

        fireEvent.keyDown(item, { key: "ArrowDown" });
        fireEvent.keyDown(item, { key: "s" });

        expect(screen.getByRole("option", { name: /src\/a\.ts/, selected: true })).toBeInTheDocument();
        expect(screen.getByRole("menuitem", { name: "Discard changes…" })).toBeInTheDocument();
        expect(onStageFile).not.toHaveBeenCalled();
        expect(onUnstageFile).not.toHaveBeenCalled();
      });

      it("keeps list key bindings out of the discard dialog", () => {
        const onStageFile = vi.fn();
        const onUnstageFile = vi.fn();
        render({ onStageFile, onUnstageFile });
        fireEvent.click(screen.getByRole("button", { name: "Actions for src/a.ts" }));
        fireEvent.click(screen.getByRole("menuitem", { name: "Discard changes…" }));

        fireEvent.keyDown(screen.getByText("Cancel"), { key: "s" });

        expect(onStageFile).not.toHaveBeenCalled();
        expect(onUnstageFile).not.toHaveBeenCalled();
      });

      it("opens the file menu only from the header, not the diff body", async () => {
        const hunks: DiffHunk[] = [
          { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ origin: "Add", content: "body line" }] },
        ];
        renderUncommitted(fakeClient({ getWorkingDiff: async () => hunks }), [fileStatus[0]]);

        fireEvent.contextMenu(await screen.findByText(/body line/));
        expect(screen.queryByRole("menuitem")).not.toBeInTheDocument();

        fireEvent.contextMenu(rowLabel("src/a.ts (Modified)"));
        expect(screen.getByRole("menuitem", { name: "Discard changes…" })).toBeInTheDocument();
      });

      it("words the untracked delete dialog and ignores without confirming", () => {
        const onIgnorePath = vi.fn();
        const onDiscardFile = vi.fn();
        render({ onIgnorePath, onDiscardFile });

        fireEvent.click(screen.getByRole("button", { name: "Actions for logs/run.log" }));
        fireEvent.click(screen.getByRole("menuitem", { name: "Ignore all *.log" }));

        expect(onIgnorePath).toHaveBeenCalledWith("*.log");
        expect(screen.queryByRole("dialog", { hidden: true })).not.toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Actions for logs/run.log" }));
        fireEvent.click(screen.getByRole("menuitem", { name: "Discard changes…" }));
        expect(screen.getByText("Delete untracked file logs/run.log? Undo can bring it back.")).toBeInTheDocument();
        expect(screen.getByText("Delete file")).toBeInTheDocument();
      });

      it("stashes an unstaged file from its actions menu", () => {
        const onOpenStashDialog = vi.fn();
        render({ onOpenStashDialog });

        fireEvent.click(screen.getByRole("button", { name: "Actions for src/a.ts" }));
        fireEvent.click(screen.getByRole("menuitem", { name: "Stash file…" }));

        expect(onOpenStashDialog).toHaveBeenCalledWith(["src/a.ts"]);
      });

      it("gives conflicted files no actions button", () => {
        render();

        expect(screen.queryByRole("button", { name: "Actions for shared.txt" })).not.toBeInTheDocument();
      });

      it("marks Discard all… and its confirmation as a danger (#988)", () => {
        render();
        const discardAll = screen.getByRole("button", { name: "Discard all…" });
        expect(discardAll).toHaveAttribute("data-tone", "danger");
        fireEvent.click(discardAll);
        expect(screen.getByRole("button", { name: "Discard all" })).toHaveAttribute("data-tone", "danger");
      });

      it("Discard all confirms then calls onDiscardAllUnstaged", () => {
        const onDiscardAllUnstaged = vi.fn();
        render({ onDiscardAllUnstaged });

        fireEvent.click(screen.getByRole("button", { name: "Discard all…" }));
        expect(
          screen.getByText(
            "Discard changes to 2 files (1 untracked will be deleted)? Undo can bring them back. To delete only " +
              'the untracked files and keep the other changes, use "Delete untracked…".',
          ),
        ).toBeInTheDocument();
        expect(onDiscardAllUnstaged).not.toHaveBeenCalled();
        fireEvent.click(screen.getByText("Discard all"));

        expect(onDiscardAllUnstaged).toHaveBeenCalledTimes(1);
        // Exactly what the dialog counted: the unstaged, non-conflicted entries.
        expect(onDiscardAllUnstaged).toHaveBeenCalledWith(["src/a.ts", "logs/run.log"]);
      });

      it("blocks the discard confirmations, saying why, while an action is in progress (#521)", () => {
        const onDiscardFile = vi.fn();
        const onDiscardAllUnstaged = vi.fn();
        const reason = "Another action is in progress.";
        render({ onDiscardFile, onDiscardAllUnstaged, discardBlockedReason: reason });

        fireEvent.click(screen.getByRole("button", { name: "Actions for src/a.ts" }));
        fireEvent.click(screen.getByRole("menuitem", { name: "Discard changes…" }));
        let dialog = screen.getByRole("dialog", { name: "Discard changes", hidden: true });
        expect(dialog).toHaveTextContent(reason);
        let confirm = within(dialog).getByRole("button", { name: "Discard changes", hidden: true });
        expect(confirm).toBeDisabled();
        expect(confirm).toHaveAttribute("title", reason);
        expect(describedByText(confirm)).toBe(reason);
        fireEvent.click(confirm);
        fireEvent.click(within(dialog).getByRole("button", { name: "Cancel", hidden: true }));

        fireEvent.click(screen.getByRole("button", { name: "Discard all…" }));
        dialog = screen.getByRole("dialog", { name: "Discard all changes", hidden: true });
        expect(dialog).toHaveTextContent(reason);
        confirm = within(dialog).getByRole("button", { name: "Discard all", hidden: true });
        expect(confirm).toBeDisabled();
        fireEvent.click(confirm);

        expect(onDiscardFile).not.toHaveBeenCalled();
        expect(onDiscardAllUnstaged).not.toHaveBeenCalled();
      });

      it("opens the file confirm from a lifted request and reports the current file", () => {
        const onDiscardFile = vi.fn();
        const onDiscardRequestChange = vi.fn();
        const onCurrentFileChange = vi.fn();
        render({
          onDiscardFile,
          discardRequest: { kind: "file", path: "src/a.ts" },
          onDiscardRequestChange,
          onCurrentFileChange,
        });

        fireEvent.click(screen.getByRole("button", { name: "Discard changes" }));

        expect(onDiscardFile).toHaveBeenCalledWith("src/a.ts");
        expect(onDiscardRequestChange).toHaveBeenCalledWith(null);
        // The first file is current from the start (#639): the conflict, which heads Changes
        // (#665) and can't be discarded; then the one clicked.
        expect(onCurrentFileChange).toHaveBeenLastCalledWith(null);
        fireEvent.click(screen.getByText("src/a.ts"));
        expect(onCurrentFileChange).toHaveBeenLastCalledWith("src/a.ts");
      });

      it("clears a file request whose path disappears, and does not reopen when it returns", () => {
        // The wrapper `DiffPane` holds the request, as `RepoWorkspace` does.
        function Harness({ status }: { status: StatusEntry[] }) {
          return (
            <DiffPane
              repoPath={TEST_REPO_PATH}
              client={fakeClient({ getConflictHunks: async () => [] })}
              selectedRow="uncommitted"
              status={status}
              mergeMessage={null}
              rebaseProgress={null}
              {...noopHandlers}
              discardRequest={{ kind: "file", path: "src/a.ts" }}
            />
          );
        }
        const { rerender } = rtlRender(<Harness status={fileStatus} />);
        expect(screen.getByRole("button", { name: "Discard changes" })).toBeInTheDocument();

        rerender(<Harness status={[fileStatus[1]]} />);
        expect(screen.queryByRole("button", { name: "Discard changes" })).not.toBeInTheDocument();

        rerender(<Harness status={fileStatus} />);
        expect(screen.queryByRole("button", { name: "Discard changes" })).not.toBeInTheDocument();
      });

      it("clears an all request when nothing is discardable and shows no dialog", () => {
        const onDiscardRequestChange = vi.fn();
        renderUncommitted(fakeClient({}), [], { discardRequest: { kind: "all" }, onDiscardRequestChange });

        expect(onDiscardRequestChange).toHaveBeenCalledWith(null);
        expect(screen.queryByRole("button", { name: "Discard all" })).not.toBeInTheDocument();
      });

      it("disables Discard all when every unstaged entry is conflicted", () => {
        renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), [fileStatus[2]]);

        expect(screen.getByRole("button", { name: "Discard all…" })).toBeDisabled();
      });

      describe("Delete untracked (#622)", () => {
        const mixed: StatusEntry[] = [
          { path: "src/a.ts", oldPath: null, staged: false, kind: "Modified" },
          { path: "gone.txt", oldPath: null, staged: false, kind: "Deleted" },
          { path: "logs/run.log", oldPath: null, staged: false, kind: "New" },
          { path: "notes/todo.md", oldPath: null, staged: false, kind: "New" },
          { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" },
          { path: "staged-new.txt", oldPath: null, staged: true, kind: "New" },
        ];

        it("opens its confirmation through the lifted request, as the palette does", () => {
          const onDiscardRequestChange = vi.fn();
          renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), mixed, { onDiscardRequestChange });

          fireEvent.click(screen.getByRole("button", { name: "Delete untracked…" }));
          expect(onDiscardRequestChange).toHaveBeenCalledWith({ kind: "untracked" });
        });

        it("deletes exactly the untracked files the dialog listed, keeping tracked changes", () => {
          const onDiscardAllUnstaged = vi.fn();
          const onDeleteUntracked = vi.fn();
          renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), mixed, {
            onDiscardAllUnstaged,
            onDeleteUntracked,
          });

          fireEvent.click(screen.getByRole("button", { name: "Delete untracked…" }));
          const dialog = screen.getByRole("dialog", { name: "Delete untracked files", hidden: true });
          expect(within(dialog).getByText("Delete 2 untracked files? Undo can bring them back.")).toBeInTheDocument();
          const list = within(dialog).getByRole("list", { name: "Untracked files to delete", hidden: true });
          expect(within(list).getAllByRole("listitem", { hidden: true }).map((item) => item.textContent)).toEqual([
            "logs/run.log",
            "notes/todo.md",
          ]);
          expect(onDeleteUntracked).not.toHaveBeenCalled();
          fireEvent.click(within(dialog).getByRole("button", { name: "Delete 2 files", hidden: true }));

          expect(onDeleteUntracked).toHaveBeenCalledTimes(1);
          expect(onDeleteUntracked).toHaveBeenCalledWith(["logs/run.log", "notes/todo.md"]);
          expect(onDiscardAllUnstaged).not.toHaveBeenCalled();
        });

        it("lists the first five paths and counts the rest", () => {
          const many: StatusEntry[] = Array.from({ length: 7 }, (_, i) => ({
            path: `new-${i}.txt`,
            oldPath: null,
            staged: false,
            kind: "New" as const,
          }));
          renderUncommitted(fakeClient({}), many, { discardRequest: { kind: "untracked" } });

          const list = screen.getByRole("list", { name: "Untracked files to delete", hidden: true });
          const items = within(list).getAllByRole("listitem", { hidden: true }).map((item) => item.textContent);
          expect(items).toEqual(["new-0.txt", "new-1.txt", "new-2.txt", "new-3.txt", "new-4.txt", "and 2 more"]);
        });

        it("blocks the confirmation, saying why, while an action is in progress", () => {
          const onDeleteUntracked = vi.fn();
          const reason = "Another action is in progress.";
          renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), mixed, {
            onDeleteUntracked,
            discardBlockedReason: reason,
          });

          fireEvent.click(screen.getByRole("button", { name: "Delete untracked…" }));
          const dialog = screen.getByRole("dialog", { name: "Delete untracked files", hidden: true });
          expect(dialog).toHaveTextContent(reason);
          const confirm = within(dialog).getByRole("button", { name: "Delete 2 files", hidden: true });
          expect(confirm).toBeDisabled();
          expect(confirm).toHaveAttribute("title", reason);
          expect(describedByText(confirm)).toBe(reason);
          fireEvent.click(confirm);

          expect(onDeleteUntracked).not.toHaveBeenCalled();
        });

        it("is not shown, and clears a request, when the group holds no untracked file", () => {
          const onDiscardRequestChange = vi.fn();
          renderUncommitted(fakeClient({}), [mixed[0]], {
            discardRequest: { kind: "untracked" },
            onDiscardRequestChange,
          });

          expect(screen.queryByRole("button", { name: "Delete untracked…" })).not.toBeInTheDocument();
          expect(onDiscardRequestChange).toHaveBeenCalledWith(null);
          expect(screen.queryByRole("dialog", { name: "Delete untracked files", hidden: true })).not.toBeInTheDocument();
        });
      });
    });

    // One bulk call, not one per file: each per-file call is a separate `runMutation` in
    // `useAppState`, and every `runMutation` ends in a full `refresh()` (~13 IPC reads plus one
    // per remote), all serialized through the single per-repo worker thread.
    it("Stage all makes a single bulk call with every unstaged path", () => {
      const threeStatus: StatusEntry[] = [
        { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
        { path: "c.txt", oldPath: null, staged: false, kind: "New" },
        { path: "b.txt", oldPath: null, staged: true, kind: "New" },
      ];
      const onStageFile = vi.fn();
      const onStageAllFiles = vi.fn();
      renderUncommitted(fakeClient({}), threeStatus, { onStageFile, onStageAllFiles });

      fireEvent.click(screen.getByRole("button", { name: "Stage all" }));

      expect(onStageAllFiles).toHaveBeenCalledWith(["a.txt", "c.txt"]);
      expect(onStageAllFiles).toHaveBeenCalledTimes(1);
      expect(onStageFile).not.toHaveBeenCalled();
    });

    // Staging a conflicted path is what marks the conflict resolved (with whatever is in the
    // working tree). One "Stage all" click must not silently resolve an outstanding merge.
    it("Stage all omits Conflicted entries from the bulk call", () => {
      const conflictedMix: StatusEntry[] = [
        { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
        { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" },
      ];
      const onStageAllFiles = vi.fn();
      renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), conflictedMix, { onStageAllFiles });

      fireEvent.click(screen.getByRole("button", { name: "Stage all" }));

      expect(onStageAllFiles).toHaveBeenCalledWith(["a.txt"]);
      // The conflicted file keeps its own per-row Stage control — only the bulk action skips it.
      expect(screen.getByRole("button", { name: "Stage shared.txt" })).toBeInTheDocument();
    });

    it("disables Stage all when every unstaged entry is Conflicted", () => {
      const conflictsOnly: StatusEntry[] = [{ path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" }];
      renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), conflictsOnly);

      expect(screen.getByRole("button", { name: "Stage all" })).toBeDisabled();
    });

    describe("Stage modified (#621)", () => {
      it("stages only the tracked files' changes, leaving untracked files and conflicts alone", () => {
        const mixed: StatusEntry[] = [
          { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
          { path: "gone.txt", oldPath: null, staged: false, kind: "Deleted" },
          { path: "new.txt", oldPath: null, staged: false, kind: "New" },
          { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" },
          { path: "b.txt", oldPath: null, staged: true, kind: "Modified" },
        ];
        const onStageAllFiles = vi.fn();
        renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), mixed, { onStageAllFiles });

        const button = screen.getByRole("button", { name: "Stage modified" });
        expect(button).toBeEnabled();
        expect(button).toHaveAttribute("title", expect.stringContaining("1 untracked file"));
        expect(screen.getByRole("button", { name: "Stage all" })).toHaveAttribute(
          "title",
          expect.stringContaining("untracked files included"),
        );
        fireEvent.click(button);

        expect(onStageAllFiles).toHaveBeenCalledTimes(1);
        expect(onStageAllFiles).toHaveBeenCalledWith(["a.txt", "gone.txt"]);
      });

      it("is not shown when the group holds no untracked file", () => {
        const trackedOnly: StatusEntry[] = [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }];
        renderUncommitted(fakeClient({}), trackedOnly);

        expect(screen.queryByRole("button", { name: "Stage modified" })).not.toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Stage all" })).not.toHaveAttribute("title");
      });

      it("is not shown when the group holds only untracked files", () => {
        const untrackedOnly: StatusEntry[] = [{ path: "new.txt", oldPath: null, staged: false, kind: "New" }];
        renderUncommitted(fakeClient({}), untrackedOnly);

        expect(screen.queryByRole("button", { name: "Stage modified" })).not.toBeInTheDocument();
      });

      it("is disabled, with a reason, when the only tracked changes are conflicts", () => {
        const conflictAndUntracked: StatusEntry[] = [
          { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" },
          { path: "new.txt", oldPath: null, staged: false, kind: "New" },
        ];
        renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), conflictAndUntracked);

        const button = screen.getByRole("button", { name: "Stage modified" });
        expect(button).toBeDisabled();
        expect(button).toHaveAttribute("title", expect.stringContaining("No tracked file has changes to stage"));
      });
    });

    it("Unstage all makes a single bulk call with every staged path", () => {
      const onUnstageFile = vi.fn();
      const onUnstageAllFiles = vi.fn();
      renderUncommitted(fakeClient({}), status, { onUnstageFile, onUnstageAllFiles });

      fireEvent.click(screen.getByRole("button", { name: "Unstage all" }));

      expect(onUnstageAllFiles).toHaveBeenCalledWith(["b.txt"]);
      expect(onUnstageAllFiles).toHaveBeenCalledTimes(1);
      expect(onUnstageFile).not.toHaveBeenCalled();
    });

    it("keeps the Changes group, empty and with Stage all disabled, when there are no unstaged entries (#639)", () => {
      const stagedOnly: StatusEntry[] = [{ path: "b.txt", oldPath: null, staged: true, kind: "New" }];
      renderUncommitted(fakeClient({}), stagedOnly);

      expect(screen.getByText("Changes (0)")).toBeInTheDocument();
      expect(screen.getByText("No unstaged changes.")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Stage all" })).toBeDisabled();
    });

    it("CommitBox is disabled when nothing is staged", () => {
      // Commit all would commit the tracked change (#1349).
      writeCommitAllWhenNothingStaged(false);
      const unstagedOnly: StatusEntry[] = [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }];
      renderUncommitted(fakeClient({}), unstagedOnly);

      expect(screen.getByText("Commit")).toBeDisabled();
    });

    it("CommitBox is enabled when something is staged", () => {
      const stagedOnly: StatusEntry[] = [{ path: "b.txt", oldPath: null, staged: true, kind: "New" }];
      renderUncommitted(fakeClient({}), stagedOnly);

      // CommitBox itself still requires a non-empty message before it will enable
      // (covered by CommitBox.test.tsx); typing one here isolates DiffPane's own
      // concern, which is correctly threading disabled={stagedCount === 0}.
      fireEvent.change(screen.getByPlaceholderText("Commit message"), {
        target: { value: "a message" },
      });

      expect(screen.getByText("Commit 1 file")).not.toBeDisabled();
    });

    it("has no Stash button of its own: Stash is in the repository toolbar (#637)", () => {
      renderUncommitted(fakeClient({}), status);

      const dock = screen.getByRole("group", { name: "Commit actions" });
      expect(within(dock).queryByRole("button", { name: "Stash" })).toBeNull();
      expect(screen.queryByRole("button", { name: "More stash options" })).toBeNull();
    });

    it("offers Stash file… on a staged row's actions menu", () => {
      const onOpenStashDialog = vi.fn();
      renderUncommitted(fakeClient({}), [{ path: "src/s.ts", oldPath: null, staged: true, kind: "Modified" }], {
        onOpenStashDialog,
      });

      fireEvent.click(screen.getByRole("button", { name: "Actions for src/s.ts" }));
      expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Stash file…"]);
      fireEvent.click(screen.getByRole("menuitem", { name: "Stash file…" }));

      expect(onOpenStashDialog).toHaveBeenCalledWith(["src/s.ts"]);
    });

    it("pre-fills a pending squash message without offering Abort merge", () => {
      renderUncommitted(fakeClient({}), status, {
        mergeMessage: null,
        headInfo: {
          headId: "abc",
          detachedAt: null,
          headPushed: false,
          operation: null,
          operationLeftover: false,
          squashMessage: "Squashed commit of the following:\n",
          commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null,
        },
      });

      expect(screen.getByPlaceholderText("Commit message")).toHaveValue("Squashed commit of the following:\n");
      expect(screen.queryByRole("button", { name: "Abort merge" })).toBeNull();
    });

    // #142 (owner decision): co-authors for a squash message; a merge or a paused cherry-pick or
    // revert keeps git's message as it is.
    it("offers co-authors for a pending squash message only (#142)", () => {
      const headInfo = {
        headId: "abc",
        detachedAt: null,
        headPushed: false,
        operation: null,
        operationLeftover: false,
        squashMessage: null,
        commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null,
      };
      const squash = renderUncommitted(fakeClient({}), status, {
        mergeMessage: null,
        headInfo: { ...headInfo, squashMessage: "Squashed commit of the following:\n" },
      });
      expect(commitMenuItems()).toContain("Add co-author…");
      squash.unmount();

      for (const operation of [null, "CherryPick", "Revert"] as const) {
        const paused = renderUncommitted(fakeClient({}), status, {
          mergeMessage: "git's message\n",
          headInfo: { ...headInfo, operation },
        });
        expect(screen.getByPlaceholderText("Commit message")).toHaveValue("git's message\n");
        expect(commitMenuItems(), String(operation)).not.toContain("Add co-author…");
        paused.unmount();
      }

      // Without anything pre-filled the user's own commit offers them too.
      renderUncommitted(fakeClient({}), status, { mergeMessage: null, headInfo });
      expect(commitMenuItems()).toContain("Add co-author…");
    });

    it("says Nothing to commit on a clean tree and Stage changes only with unstaged changes (#1005)", () => {
      // Commit all would take the tracked change instead (#1349).
      writeCommitAllWhenNothingStaged(false);
      const clean = renderUncommitted(fakeClient({}), []);
      expect(screen.getByText("Nothing to commit.")).toBeInTheDocument();
      expect(screen.queryByText(/Stage changes to commit/)).toBeNull();
      clean.unmount();

      renderUncommitted(fakeClient({}), [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }]);
      expect(screen.getByText("Stage changes to commit.")).toBeInTheDocument();
      expect(screen.queryByText("Nothing to commit.")).toBeNull();
    });

    // #1349: with nothing staged, a change to a tracked file is committed by Commit all; an
    // untracked file alone still needs staging, as `git commit -a` leaves it out.
    it("commits all tracked changes when nothing is staged, unless that is turned off", () => {
      const onCommit = vi.fn(async () => true);
      const tracked = renderUncommitted(fakeClient({}), [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }], {
        onCommit,
      });
      fireEvent.change(screen.getByPlaceholderText("Commit message"), { target: { value: "fix" } });
      fireEvent.click(screen.getByRole("button", { name: "Commit all" }));
      expect(onCommit).toHaveBeenCalledWith("fix", [], "all");
      expect(screen.queryByText("Stage changes to commit.")).toBeNull();
      tracked.unmount();

      const untracked = renderUncommitted(fakeClient({}), [{ path: "n.txt", oldPath: null, staged: false, kind: "New" }]);
      expect(screen.getByText("Stage changes to commit.")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Commit all" })).toBeNull();
      untracked.unmount();

      writeCommitAllWhenNothingStaged(false);
      renderUncommitted(fakeClient({}), [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }]);
      expect(screen.queryByRole("button", { name: "Commit all" })).toBeNull();
      expect(screen.getByText("Stage changes to commit.")).toBeInTheDocument();
    });

    it("offers amend and an empty message box after a leftover cherry-pick (#240, #232)", () => {
      const headInfo = {
        headId: "abc", detachedAt: null, headPushed: false, operation: "CherryPick" as const, operationLeftover: true,
        squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null,
      };
      const { unmount } = renderUncommitted(fakeClient({}), status, { mergeMessage: "picked message\n", headInfo });

      expect(screen.getByPlaceholderText("Commit message")).toHaveValue("");
      expect(commitMenuItems()).toContain("Amend last commit");
      unmount();

      // A cherry-pick still in progress keeps its message and blocks amend.
      renderUncommitted(fakeClient({}), status, { mergeMessage: "picked message\n", headInfo: { ...headInfo, operationLeftover: false } });
      expect(screen.getByPlaceholderText("Commit message")).toHaveValue("picked message\n");
      expect(commitMenuItems()).not.toContain("Amend last commit");
    });

    it("offers no Abort merge or amend during a rebase started in a terminal (#263)", () => {
      // git wrote MERGE_MSG for the rebase's step; committing it stays possible, as with git commit.
      renderUncommitted(fakeClient({}), status, {
        mergeMessage: "M\n",
        headInfo: {
          headId: "abc",
          detachedAt: "abc",
          headPushed: false,
          operation: null,
          operationLeftover: false,
          squashMessage: null,
          commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null,
          terminalRebase: { kind: "Rebase", branch: "topic", onto: "o", currentStep: 3, totalSteps: 3 },
        },
      });

      const dock = screen.getByRole("group", { name: "Commit actions" });
      expect(screen.getByPlaceholderText("Commit message")).toHaveValue("M\n");
      expect(within(dock).queryByRole("button", { name: "Abort merge" })).toBeNull();
      expect(within(dock).queryByText(/amend/i)).toBeNull();
    });

    it("keeps the rebase's Continue and Abort out of the commit-actions group: the strip has them (#995)", () => {
      renderUncommitted(fakeClient({}), status, { rebaseProgress: { currentStep: 1, totalSteps: 3 } });

      const dock = screen.getByRole("group", { name: "Commit actions" });
      expect(within(dock).queryByRole("button", { name: /abort rebase|continue rebase/i })).toBeNull();
    });

    it("leaves an interrupted rebase's reason and Abort to the strip (#995)", () => {
      renderUncommitted(fakeClient({}), status, {
        rebaseProgress: { currentStep: 1, totalSteps: 3 },
        headInfo: {
          headId: "abc", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null,
          rebase: { branch: "topic", onto: "o", currentStep: 1, totalSteps: 3, editing: null, splitParts: 0, health: { kind: "Diverged", reason: "BranchMoved" } },
          bisect: null, terminalSequence: null, terminalRebase: null,
        },
      });

      const dock = screen.getByRole("group", { name: "Commit actions" });
      expect(within(dock).queryByRole("button", { name: /continue rebase|abort rebase/i })).toBeNull();
      expect(within(dock).queryByText("topic was changed outside Browsitory.")).toBeNull();
    });

    it("shows a sequence Continue's running hook with Cancel in the dock", () => {
      const onCancel = vi.fn();
      const sequence = { kind: "CherryPick" as const, currentStep: 1, totalSteps: 2, currentCommit: "c" };
      renderUncommitted(fakeClient({}), status, {
        headInfo: { headId: "abc", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
        commitHooks: { skip: false, onToggleSkip: () => {}, running: { operationId: "continue-1", hook: "pre-commit" }, onCancel },
      });
      const dock = screen.getByRole("group", { name: "Commit actions" });
      expect(within(dock).getByRole("status")).toHaveTextContent("Running pre-commit hook…");
      fireEvent.click(within(dock).getByRole("button", { name: "Cancel" }));
      expect(onCancel).toHaveBeenCalledTimes(1);
    });

    it("names the pre-hook the merge commit will run in the Skip hooks tooltip", () => {
      const commitHooks = { skip: false, onToggleSkip: () => {}, running: null, onCancel: () => {} };
      const headInfo = { headId: "abc", detachedAt: null, headPushed: false, operation: "Merge" as const, operationLeftover: false, squashMessage: null, commitHooks: ["pre-merge-commit"], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null };
      const { unmount } = renderUncommitted(fakeClient({}), status, { headInfo, commitHooks });
      expect(screen.getByText("Skip hooks").closest("label")).toHaveAttribute(
        "title",
        "Skip the pre-merge-commit and commit-msg hooks for the next commit (--no-verify)",
      );
      unmount();

      renderUncommitted(fakeClient({}), status, { headInfo: { ...headInfo, commitHooks: ["pre-commit"] }, commitHooks });
      expect(screen.getByText("Skip hooks").closest("label")).toHaveAttribute(
        "title",
        "Skip the pre-commit and commit-msg hooks for the next commit (--no-verify)",
      );
    });

    it("keeps a paused cherry-pick sequence's status and controls out of the dock: the strip has them (#995)", () => {
      const sequence = { kind: "CherryPick" as const, currentStep: 2, totalSteps: 5, currentCommit: "c" };
      const headInfo = { headId: "abc", detachedAt: null, headPushed: false, operation: "CherryPick" as const, operationLeftover: false, squashMessage: null, commitHooks: [], sequence, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null };
      const { unmount } = renderUncommitted(
        fakeClient({ getConflictHunks: async () => [] }),
        [...status, { path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" }],
        { headInfo },
      );

      const dock = screen.getByRole("group", { name: "Commit actions" });
      expect(within(dock).queryByText("Cherry-pick in progress")).toBeNull();
      expect(within(dock).queryByText("Step 2 of 5")).toBeNull();
      expect(within(dock).queryByRole("button", { name: /cherry-pick/ })).toBeNull();
      expect(within(dock).queryByRole("textbox", { name: "Commit message" })).toBeNull();
      unmount();

      // Stopped by an error: the same.
      renderUncommitted(fakeClient({}), status, {
        headInfo: { ...headInfo, operation: null, sequence: { ...sequence, kind: "Revert" }, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null },
      });
      const revertDock = screen.getByRole("group", { name: "Commit actions" });
      expect(within(revertDock).queryByText("Revert in progress")).toBeNull();
      expect(within(revertDock).queryByRole("button", { name: /revert/ })).toBeNull();
    });

    it("keeps the commit box in the pinned commit-actions group", () => {
      renderUncommitted(fakeClient({}), status);

      const dock = screen.getByRole("group", { name: "Commit actions" });
      expect(within(dock).getByRole("textbox", { name: "Commit message" })).toBeInTheDocument();
    });

    it("renders one Blame button, in the viewer's header (#639)", () => {
      renderUncommitted(fakeClient({}), status);

      expect(screen.getAllByText("Blame")).toHaveLength(1);
      expect(within(screen.getByRole("region", { name: "Changes in a.txt (unstaged)" })).getByText("Blame")).toBeInTheDocument();
    });

    it("puts Back to diff in the viewer's header while blame shows, once (#986)", async () => {
      const blameLines = blameOf([
        { lineNumber: 1, content: "hello", commitId: "abc123", shortId: "abc1234", authorName: "Rene", timestamp: 1 },
      ]);
      renderUncommitted(fakeClient({ getBlame: vi.fn(async () => blameLines), getWorkingDiff: async () => [] }), status);

      fireEvent.click(screen.getAllByText("Blame")[0]);
      const table = (await screen.findByText("hello")).closest("table")!;

      const back = screen.getAllByRole("button", { name: "Back to diff" });
      expect(back).toHaveLength(1);
      expect(back[0].compareDocumentPosition(table) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      fireEvent.click(back[0]);
      expect(screen.queryByRole("table")).toBeNull();
    });

    it("clicking Blame fetches and renders blame for that file", async () => {
      const blameLines = blameOf([
        { lineNumber: 1, content: "hello", commitId: "abc123", shortId: "abc1234", authorName: "Rene", timestamp: 1 },
      ]);
      const getBlame = vi.fn(async () => blameLines);
      renderUncommitted(fakeClient({ getBlame, getWorkingDiff: async () => [] }), status);

      fireEvent.click(screen.getAllByText("Blame")[0]);

      expect(await screen.findByText("hello")).toBeInTheDocument();
      expect(getBlame).toHaveBeenCalledWith(TEST_REPO_PATH, "HEAD", "a.txt");
    });

    it("clicking a blame line's commit id calls onSelectRow with that commit", async () => {
      const blameLines = blameOf([
        { lineNumber: 1, content: "hello", commitId: "abc123", shortId: "abc1234", authorName: "Rene", timestamp: 1 },
      ]);
      const getBlame = vi.fn(async () => blameLines);
      const onSelectRow = vi.fn();
      renderUncommitted(fakeClient({ getBlame, getWorkingDiff: async () => [] }), status, { onSelectRow });

      fireEvent.click(screen.getAllByText("Blame")[0]);
      fireEvent.click(await screen.findByRole("button", { name: "abc1234" }));

      expect(onSelectRow).toHaveBeenCalledWith({ commitId: "abc123" });
    });

    it("shows a friendly message, not the raw error, when blame fetch rejects", async () => {
      const getBlame = vi.fn(async () => {
        throw new Error("git operation failed: the path 'a.txt' does not exist in the given tree");
      });
      renderUncommitted(fakeClient({ getBlame, getWorkingDiff: async () => [] }), status);

      fireEvent.click(screen.getAllByText("Blame")[0]);

      expect(await screen.findByText("No blame available for this file at this revision.")).toBeInTheDocument();
      expect(screen.queryByText(/does not exist in the given tree/)).not.toBeInTheDocument();
    });

    it("says why a file too large or binary has no blame, with no Retry (#1158)", async () => {
      const message = "This file is 25.3 MB, over the 20 MB blame limit, so it isn't blamed.";
      const getBlame = vi.fn(async () => {
        throw new RepoError("BlameUnavailable", message);
      });
      renderUncommitted(fakeClient({ getBlame, getWorkingDiff: async () => [] }), status);

      fireEvent.click(screen.getAllByText("Blame")[0]);

      expect(await screen.findByText(message)).toBeInTheDocument();
      expect(screen.queryByText("No blame available for this file at this revision.")).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();
    });

    it("shows the raw error and a plain-language hint, plus a Retry that re-fetches, when the working diff fails", async () => {
      const singleFile: StatusEntry[] = [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }];
      const getWorkingDiff = vi.fn<RepoClient["getWorkingDiff"]>().mockResolvedValue([]);
      getWorkingDiff.mockRejectedValueOnce(new RepoError("TransportLost", "Browsitory sidecar exited with code 1"));
      renderUncommitted(fakeClient({ getWorkingDiff }), singleFile);

      expect(
        await screen.findByText("Browsitory sidecar exited with code 1"),
      ).toBeInTheDocument();
      expect(
        screen.getByText("The connection to the backend was lost. Retry, or reopen the repository."),
      ).toBeInTheDocument();
      expect(getWorkingDiff).toHaveBeenCalledTimes(1);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));

      await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledTimes(2));
      expect(
        screen.queryByText("Browsitory sidecar exited with code 1"),
      ).not.toBeInTheDocument();
    });

    it("shows a Retry that re-fetches blame when the blame fetch fails", async () => {
      const getBlame = vi
        .fn<RepoClient["getBlame"]>()
        .mockRejectedValueOnce(new Error("git operation failed: no such revision"))
        .mockResolvedValueOnce(NO_BLAME);
      renderUncommitted(fakeClient({ getBlame, getWorkingDiff: async () => [] }), status);

      fireEvent.click(screen.getAllByText("Blame")[0]);
      await screen.findByText("No blame available for this file at this revision.");
      expect(getBlame).toHaveBeenCalledTimes(1);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));

      await waitFor(() => expect(getBlame).toHaveBeenCalledTimes(2));
      expect(screen.queryByText("No blame available for this file at this revision.")).not.toBeInTheDocument();
    });

    it("Back to diff switches that section back to the diff view", async () => {
      const blameLines = blameOf([
        { lineNumber: 1, content: "hello", commitId: "abc123", shortId: "abc1234", authorName: "Rene", timestamp: 1 },
      ]);
      const getBlame = vi.fn(async () => blameLines);
      const getWorkingDiff = vi.fn(async () => []);
      renderUncommitted(fakeClient({ getBlame, getWorkingDiff }), status);

      fireEvent.click(screen.getAllByText("Blame")[0]);
      await screen.findByText("hello");
      fireEvent.click(screen.getByText("Back to diff"));

      expect(screen.queryByText("Back to diff")).not.toBeInTheDocument();
      expect(screen.queryByText("hello")).not.toBeInTheDocument();
    });

    it("shows the conflict resolution pane instead of a diff for a Conflicted file", async () => {
      const conflictedStatus: StatusEntry[] = [{ path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" }];
      const client = fakeClient({ getConflictHunks: async () => [{ kind: "Clean", content: "resolved already" }] });
      renderUncommitted(client, conflictedStatus);

      await waitFor(() => screen.getByText("Save resolution"));
    });

    it("falls back to the real diff (fetched fresh) once a status refresh no longer lists the path as Conflicted", async () => {
      const conflictedStatus: StatusEntry[] = [{ path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" }];
      const client = fakeClient({
        getConflictHunks: async () => [{ kind: "Clean", content: "resolved already" }],
        getWorkingDiff: vi.fn(async () => []),
      });

      const { rerender } = renderUncommitted(client, conflictedStatus, { mergeMessage: "Merge branch 'feature'" });
      await waitFor(() => screen.getByText("Save resolution"));

      // Simulate a status refresh after an abort (or after the conflict was already resolved
      // through this same pane): the conflicted entry is gone, replaced by its resolved form.
      const resolvedStatus: StatusEntry[] = [{ path: "shared.txt", oldPath: null, staged: false, kind: "Modified" }];
      rerender(
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={client}
          selectedRow="uncommitted"
          status={resolvedStatus}
          {...noopHandlers}
          mergeMessage={null}
          rebaseProgress={null}
        />,
      );

      expect(screen.queryByText("Save resolution")).not.toBeInTheDocument();
      await waitFor(() => expect(client.getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "shared.txt", false, DEFAULT_DIFF_OPTIONS));
    });

    it("keeps each conflicted file's resolution state independent of the others", async () => {
      const twoConflicts: StatusEntry[] = [
        { path: "binary.dat", oldPath: null, staged: false, kind: "Conflicted" },
        { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" },
      ];
      const getConflictHunks = vi.fn((_repoPath: string, path: string): Promise<ConflictSegment[]> => {
        if (path === "binary.dat") {
          return Promise.reject(new RepoError("AddDeleteConflict", "'binary.dat' is an add/delete conflict, not a text conflict"));
        }
        return Promise.resolve([{ kind: "Clean", content: "shared content" }]);
      });
      renderUncommitted(fakeClient({ getConflictHunks }), twoConflicts);

      await waitFor(() => screen.getByText("Keep our version"));
      expect(screen.queryByText("Save resolution")).not.toBeInTheDocument();

      // One file's add/delete fallback state must not carry over to the other file.
      fireEvent.click(rowLabel("shared.txt (Conflicted)"));
      await waitFor(() => screen.getByText("Save resolution"));
      expect(screen.queryByText("Keep our version")).not.toBeInTheDocument();
    });

    it("shrinks the commit box to one line while a Conflicted entry exists, even with staged files (#980)", () => {
      const mixedStatus: StatusEntry[] = [
        { path: "a.txt", oldPath: null, staged: true, kind: "New" },
        { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" },
      ];
      renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), mixedStatus);

      const dock = screen.getByRole("group", { name: "Commit actions" });
      expect(within(dock).queryByRole("button", { name: /^Commit/ })).toBeNull();
      expect(within(dock).queryByRole("textbox", { name: "Commit message" })).toBeNull();
      expect(dock).toHaveTextContent("Commit once every conflict is resolved.");
    });

    it("groups unstaged and staged entries under labelled headings with counts", () => {
      renderUncommitted(fakeClient({}), status);

      expect(screen.getByText("Changes (1)")).toBeInTheDocument();
      expect(screen.getByText("Staged (1)")).toBeInTheDocument();
    });

    it("tints a conflicted file row and shows a conflict count badge", () => {
      const statusWithConflict: StatusEntry[] = [
        { path: "crates/git-core/src/merge.rs", oldPath: null, staged: false, kind: "Conflicted" },
        { path: "README.md", oldPath: null, staged: false, kind: "Modified" },
      ];
      renderUncommitted(fakeClient({ getConflictHunks: async () => [] }), statusWithConflict);

      const conflictedRow = rowLabel("crates/git-core/src/merge.rs (Conflicted)").closest("li");
      expect(conflictedRow).toHaveClass(styles.conflicted);
      expect(screen.getByText("Changes (2)")).toBeInTheDocument();
      expect(screen.getByText("1 conflict")).toBeInTheDocument();
    });

    it("selects the first file at first and marks a clicked file's row as aria-selected", async () => {
      renderUncommitted(fakeClient({ getWorkingDiff: async () => [] }), status);

      const first = rowLabel("a.txt (Modified)").closest('[role="option"]');
      const row = rowLabel("b.txt (New)").closest('[role="option"]');
      await waitFor(() => expect(first).toHaveAttribute("aria-selected", "true"));
      expect(row).toHaveAttribute("aria-selected", "false");

      fireEvent.click(rowLabel("b.txt (New)"));

      await waitFor(() => expect(row).toHaveAttribute("aria-selected", "true"));
      expect(first).toHaveAttribute("aria-selected", "false");
    });

    it("renders a status letter for each file row", () => {
      const { container } = render(
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={fakeClient({})}
          selectedRow="uncommitted"
          status={status}
          {...noopHandlers}
          mergeMessage={null}
          rebaseProgress={null}
        />,
      );

      // One status letter per file row (#639), its kind spelled out in the row's name.
      const letters = [...container.querySelectorAll('li[role="option"] [data-kind]')].map((el) => el.textContent);
      expect(letters).toEqual(["M", "A"]);
    });

    it("navigates the unstaged group with ArrowDown/ArrowUp", async () => {
      const twoUnstaged: StatusEntry[] = [
        { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
        { path: "c.txt", oldPath: null, staged: false, kind: "New" },
      ];
      renderUncommitted(fakeClient({ getWorkingDiff: async () => [] }), twoUnstaged);

      const group = screen.getByRole("listbox", { name: "Unstaged changes" });
      fireEvent.keyDown(group, { key: "ArrowDown" });

      await waitFor(() =>
        expect(rowLabel("c.txt (New)").closest('[role="option"]')).toHaveAttribute("aria-selected", "true"),
      );
      fireEvent.keyDown(group, { key: "ArrowUp" });
      await waitFor(() =>
        expect(rowLabel("a.txt (Modified)").closest('[role="option"]')).toHaveAttribute("aria-selected", "true"),
      );
    });

    // The per-row Stage/Unstage buttons live inside a `role="option"` row, where ARIA's
    // listbox pattern doesn't reliably expose them to assistive tech during arrow-key
    // navigation (see `primitives/ListRow.tsx`'s doc comment). `s` on the group container —
    // the listbox's single tab stop, which already owns `j`/`k`/arrow navigation — is the
    // keyboard-only path to the same action.
    it("stages the current unstaged row when 's' is pressed on the group", async () => {
      const onStageFile = vi.fn();
      renderUncommitted(fakeClient({ getWorkingDiff: async () => [] }), status, { onStageFile });

      // The first file is current from the start.
      const group = screen.getByRole("listbox", { name: "Unstaged changes" });
      await waitFor(() =>
        expect(rowLabel("a.txt (Modified)").closest('[role="option"]')).toHaveAttribute(
          "aria-selected",
          "true",
        ),
      );

      fireEvent.keyDown(group, { key: "s" });

      expect(onStageFile).toHaveBeenCalledWith("a.txt");
    });

    it("unstages the current staged row when 's' is pressed on the staged group", async () => {
      const onUnstageFile = vi.fn();
      renderUncommitted(fakeClient({ getWorkingDiff: async () => [] }), status, { onUnstageFile });

      const group = screen.getByRole("listbox", { name: "Staged changes" });
      fireEvent.keyDown(group, { key: "ArrowDown" });
      await waitFor(() =>
        expect(rowLabel("b.txt (New)").closest('[role="option"]')).toHaveAttribute("aria-selected", "true"),
      );

      fireEvent.keyDown(group, { key: "s" });

      expect(onUnstageFile).toHaveBeenCalledWith("b.txt");
    });

    describe("an edit stop's dock: the message, without the strip's controls (#995, #994)", () => {
      const editHead = (splitParts: number) => ({
        headId: "c1",
        detachedAt: "c1",
        headPushed: false,
        operation: null,
        operationLeftover: false,
        squashMessage: null,
        commitHooks: [],
        sequence: null,
        rebase: { branch: "main", onto: "c0", currentStep: 1, totalSteps: 1, health: { kind: "Paused" as const }, editing: "c2c2c2c2c2", splitParts },
        bisect: null,
        terminalSequence: null,
        terminalRebase: null,
      });

      it("keeps the message field, with no step, Continue or Abort", async () => {
        renderUncommitted(fakeClient({ getCommitMessage: async () => "two\n" }), status, {
          headInfo: editHead(0),
          rebaseProgress: { currentStep: 1, totalSteps: 1 },
        });
        const dock = screen.getByRole("group", { name: "Commit actions" });
        expect(await within(dock).findByRole("textbox", { name: "Commit message" })).toHaveValue("two\n");
        expect(within(dock).queryByText(/Step 1 of 1/)).toBeNull();
        expect(within(dock).queryByRole("button", { name: /Continue|Abort/ })).toBeNull();
        // Commit part stays at any edit stop (#884): a part makes the edit a split.
        expect(within(dock).getByRole("button", { name: "Commit part" })).toBeInTheDocument();
      });

      it("tells a split what to do, with Commit part", async () => {
        renderUncommitted(fakeClient({ getCommitMessage: async () => "two\n" }), status, {
          headInfo: editHead(0),
          rebaseProgress: { currentStep: 1, totalSteps: 1 },
          splittingCommit: "c2c2c2c2c2",
          onRebaseCommitPart: vi.fn(async () => true),
        });
        const dock = screen.getByRole("group", { name: "Commit actions" });
        await within(dock).findByRole("textbox", { name: "Commit message" });
        expect(
          within(dock).getByText("Unstage what belongs in a later part, write its message, then Commit part. Finish split commits the rest."),
        ).toBeInTheDocument();
        expect(within(dock).getByRole("button", { name: "Commit part" })).toBeInTheDocument();
        expect(within(dock).queryByRole("button", { name: /Continue|Abort/ })).toBeNull();
      });
    });

    describe("a conflicted file gives the merge editor the space (#980)", () => {
      const mixed: StatusEntry[] = [
        { path: "shared.txt", oldPath: null, staged: false, kind: "Conflicted" },
        { path: "README.md", oldPath: null, staged: false, kind: "Modified" },
        { path: "b.txt", oldPath: null, staged: true, kind: "New" },
      ];

      it("collapses the file list to the conflict and hides the diff options, until asked for all files", async () => {
        renderUncommitted(fakeClient({ getConflictHunks: async () => [], getWorkingDiff: async () => [] }), mixed, {
          mergeMessage: "Merge branch 'feature'\n",
        });
        await screen.findByText("Save resolution");
        const showAll = screen.getByRole("button", { name: "Show all changes" });
        expect(showAll).toHaveAttribute("aria-expanded", "false");
        const groups = rowLabel("shared.txt (Conflicted)").closest("[data-collapsed]");
        expect(groups).toHaveAttribute("data-collapsed", "true");
        expect(screen.queryByRole("group", { name: "Diff view options" })).toBeNull();

        fireEvent.click(showAll);
        expect(screen.getByRole("button", { name: "Show all changes" })).toHaveAttribute("aria-expanded", "true");
        expect(rowLabel("README.md (Modified)").closest("[data-collapsed]")).toHaveAttribute("data-collapsed", "false");

        // Another file: the list and the diff options as always.
        fireEvent.click(rowLabel("README.md (Modified)"));
        expect(await screen.findByRole("group", { name: "Diff view options" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Show all changes" })).toBeNull();
      });

      const conflictClient = () => fakeClient({ getConflictHunks: async () => [], getWorkingDiff: async () => [] });

      it("tells the workspace while a conflicted file is open, and when another file is selected", async () => {
        const onConflictFileOpenChange = vi.fn();
        renderUncommitted(conflictClient(), mixed, { mergeMessage: "Merge branch 'feature'\n", onConflictFileOpenChange });
        await screen.findByText("Save resolution");
        expect(onConflictFileOpenChange).toHaveBeenLastCalledWith(true);

        fireEvent.click(rowLabel("README.md (Modified)"));
        await waitFor(() => expect(onConflictFileOpenChange).toHaveBeenLastCalledWith(false));
      });

      it("tells the workspace when the conflict is resolved and when the pane goes", async () => {
        const onConflictFileOpenChange = vi.fn();
        const client = conflictClient();
        const props = { mergeMessage: "Merge branch 'feature'\n", onConflictFileOpenChange };
        const { rerender, unmount } = renderUncommitted(client, mixed, props);
        await screen.findByText("Save resolution");
        expect(onConflictFileOpenChange).toHaveBeenLastCalledWith(true);

        // Resolved: the file is a plain change now.
        const resolved: StatusEntry[] = [
          { path: "shared.txt", oldPath: null, staged: true, kind: "Modified" },
          ...mixed.slice(1),
        ];
        rerender(
          <DiffPane
            repoPath={TEST_REPO_PATH}
            client={client}
            selectedRow="uncommitted"
            status={resolved}
            rebaseProgress={null}
            {...noopHandlers}
            {...props}
          />,
        );
        await waitFor(() => expect(onConflictFileOpenChange).toHaveBeenLastCalledWith(false));

        // Open again, then the pane unmounts (a commit selected, the operation over).
        rerender(
          <DiffPane
            repoPath={TEST_REPO_PATH}
            client={client}
            selectedRow="uncommitted"
            status={mixed}
            rebaseProgress={null}
            {...noopHandlers}
            {...props}
          />,
        );
        fireEvent.click(rowLabel("shared.txt (Conflicted)"));
        await waitFor(() => expect(onConflictFileOpenChange).toHaveBeenLastCalledWith(true));
        unmount();
        expect(onConflictFileOpenChange).toHaveBeenLastCalledWith(false);
      });

      describe("the collapsed list starts at the top, the current row in view", () => {
        const original = Element.prototype.scrollIntoView;
        afterEach(() => {
          Element.prototype.scrollIntoView = original;
        });

        // Records each scrollIntoView: its element, options and the list's scrollTop at the time.
        function spyScrolls(list: () => Element | null) {
          const calls: { element: Element; options: unknown; listTop: number | undefined }[] = [];
          Element.prototype.scrollIntoView = function (this: Element, options?: unknown) {
            calls.push({ element: this, options, listTop: list()?.scrollTop });
          } as Element["scrollIntoView"];
          return calls;
        }

        it("when the list collapses", async () => {
          renderUncommitted(conflictClient(), mixed, { mergeMessage: "Merge branch 'feature'\n" });
          await screen.findByText("Save resolution");
          fireEvent.click(screen.getByRole("button", { name: "Show all changes" }));
          const groups = rowLabel("shared.txt (Conflicted)").closest("[data-collapsed]") as HTMLElement;
          expect(groups).toHaveAttribute("data-collapsed", "false");
          groups.scrollTop = 90;
          const calls = spyScrolls(() => groups);

          fireEvent.click(screen.getByRole("button", { name: "Show all changes" }));
          expect(groups).toHaveAttribute("data-collapsed", "true");
          expect(groups.scrollTop).toBe(0);
          // The row's own element, inside its list item.
          const row = rowLabel("shared.txt (Conflicted)").closest("li");
          expect(calls.filter((call) => row?.contains(call.element) === true).at(-1)).toMatchObject({
            options: { block: "nearest" },
            listTop: 0,
          });
        });

        it("when another conflicted file becomes current", async () => {
          const twoConflicts: StatusEntry[] = [
            { path: "one.txt", oldPath: null, staged: false, kind: "Conflicted" },
            { path: "two.txt", oldPath: null, staged: false, kind: "Conflicted" },
            { path: "README.md", oldPath: null, staged: false, kind: "Modified" },
          ];
          renderUncommitted(conflictClient(), twoConflicts, { mergeMessage: "Merge branch 'feature'\n" });
          await screen.findByText("Save resolution");
          const groups = rowLabel("one.txt (Conflicted)").closest("[data-collapsed]") as HTMLElement;
          expect(groups).toHaveAttribute("data-collapsed", "true");
          groups.scrollTop = 90;
          const calls = spyScrolls(() => groups);

          fireEvent.click(rowLabel("two.txt (Conflicted)"));
          await waitFor(() => expect(groups.scrollTop).toBe(0));
          const row = rowLabel("two.txt (Conflicted)").closest("li");
          expect(calls.filter((call) => row?.contains(call.element) === true).at(-1)).toMatchObject({
            options: { block: "nearest" },
            listTop: 0,
          });
        });

        it("and the browser doesn't move it by itself (no scroll anchoring)", () => {
          const collapsed = rulesOf(diffPaneCss).filter(({ selector }) => selector === '.fileGroups[data-collapsed="true"]');
          expect(cascadedValue(collapsed, "overflow-anchor")).toBe("none");
        });
      });
    });

    it("shows neither the commit box nor the rebase's step while a rebase is in progress: the strip has it (#995)", () => {
      renderUncommitted(fakeClient({}), status, { rebaseProgress: { currentStep: 1, totalSteps: 3 } });

      expect(screen.queryByText(/Step 1 of 3/)).toBeNull();
      expect(screen.queryByPlaceholderText("Commit message")).not.toBeInTheDocument();
    });

    describe("diff loading", () => {
      it("shows a loading placeholder, not 'No text differences', while the diff is pending", async () => {
        const getWorkingDiff = vi.fn(() => new Promise<DiffHunk[]>(() => {}));
        renderUncommitted(fakeClient({ getWorkingDiff }), status);

        expect((await screen.findAllByText(/Loading diff/)).length).toBeGreaterThan(0);
        expect(screen.queryByText(/No text differences/)).not.toBeInTheDocument();
      });
    });
  });

  describe("commit", () => {
    const getCommitFiles = vi.fn(async () => commitFiles("src/main.rs"));
    const hunks: DiffHunk[] = [
      { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ origin: "Add", content: "fn main() {}" }] },
    ];
    const getCommitDiff = vi.fn(async () => hunks);

    it("renders every changed file's diff expanded by default, with no click needed", async () => {
      renderCommit(fakeClient({ getCommitFiles, getCommitDiff }), "abc123");

      expect(await screen.findByText("src/main.rs")).toBeInTheDocument();
      expect(await screen.findByText(/fn main/)).toBeInTheDocument();
      expect(getCommitDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "abc123", "src/main.rs", DEFAULT_DIFF_OPTIONS);
    });

    it("shows the commit's totals and each file's lines added and removed (#620)", async () => {
      const getCommitStats = vi.fn(async () => [
        {
          commitId: "abc123",
          stats: {
            filesChanged: 2,
            insertions: 5,
            deletions: 2,
            files: [
              { path: "src/main.rs", oldPath: null, insertions: 5, deletions: 2, binary: false },
              { path: "logo.png", oldPath: null, insertions: 0, deletions: 0, binary: true },
            ],
          },
        },
      ]);
      const getTwoFiles = vi.fn(async () => commitFiles("src/main.rs", "logo.png"));
      renderCommit(fakeClient({ getCommitFiles: getTwoFiles, getCommitDiff, getCommitStats }), "abc123");

      const totals = (await screen.findByText("Size")).nextElementSibling as HTMLElement;
      expect(totals).toHaveTextContent("2 files changed, 5 lines added, 2 removed");
      expect(getCommitStats).toHaveBeenCalledWith(TEST_REPO_PATH, ["abc123"], true);
      const mainHeader = screen.getByText("src/main.rs").parentElement as HTMLElement;
      expect(within(mainHeader).getByTestId("line-stats")).toHaveTextContent("+5−2");
      const imageHeader = screen.getByText("logo.png").parentElement as HTMLElement;
      expect(within(imageHeader).getByText("Binary")).toBeInTheDocument();
    });

    it("switches to All files, which lists the commit's tree and stays on for the next commit (#446)", async () => {
      const getCommitTree = vi.fn(async () => ({
        entries: [{ path: "README.md", name: "README.md", kind: "File" as const, size: 3 }],
        truncated: false,
      }));
      const client = fakeClient({ getCommitFiles, getCommitDiff, getCommitTree });
      const { rerender } = renderCommit(client, "abc123");
      expect(await screen.findByText("src/main.rs")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Changes" })).toHaveAttribute("aria-pressed", "true");

      fireEvent.click(screen.getByRole("button", { name: "All files" }));
      expect(await screen.findByRole("treeitem", { name: /README\.md/ })).toBeInTheDocument();
      expect(getCommitTree).toHaveBeenCalledWith(TEST_REPO_PATH, "abc123", "", null);
      expect(screen.queryByText(/fn main/)).toBeNull();

      rerender(
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={client}
          selectedRow={{ commitId: "def456" }}
          status={[]}
          mergeMessage={null}
          rebaseProgress={null}
          {...noopHandlers}
        />,
      );
      await waitFor(() => expect(getCommitTree).toHaveBeenCalledWith(TEST_REPO_PATH, "def456", "", null));
      expect(screen.getByRole("button", { name: "All files" })).toHaveAttribute("aria-pressed", "true");

      fireEvent.click(screen.getByRole("button", { name: "Changes" }));
      expect(await screen.findByText("src/main.rs")).toBeInTheDocument();
    });

    it("no CommitBox or stage/unstage buttons render", async () => {
      renderCommit(fakeClient({ getCommitFiles, getCommitDiff }), "abc123");

      expect(await screen.findByText("src/main.rs")).toBeInTheDocument();
      expect(screen.queryByText("Commit")).toBeNull();
      expect(screen.queryByText("Stage")).toBeNull();
    });

    it("no Stash button renders for a commit's diff", async () => {
      renderCommit(fakeClient({ getCommitFiles, getCommitDiff }), "abc123");

      expect(await screen.findByText("src/main.rs")).toBeInTheDocument();
      expect(screen.queryByText("Stash")).toBeNull();
    });

    it("renders a Blame button per file", async () => {
      renderCommit(fakeClient({ getCommitFiles, getCommitDiff }), "abc123");

      expect(await screen.findByText("src/main.rs")).toBeInTheDocument();
      expect(screen.getByText("Blame")).toBeInTheDocument();
    });

    it("clicking Blame fetches and renders blame for that commit's file", async () => {
      const blameLines = blameOf([
        { lineNumber: 1, content: "fn main() {}", commitId: "abc123", shortId: "abc1234", authorName: "Rene", timestamp: 1 },
      ]);
      const getBlame = vi.fn(async () => blameLines);
      renderCommit(fakeClient({ getCommitFiles, getCommitDiff, getBlame }), "abc123");

      await screen.findByText("src/main.rs");
      fireEvent.click(screen.getByText("Blame"));

      expect(await screen.findByText("fn main() {}")).toBeInTheDocument();
      expect(getBlame).toHaveBeenCalledWith(TEST_REPO_PATH, "abc123", "src/main.rs");
    });

    it("clicking a blame line's commit id calls onSelectRow with that commit", async () => {
      const blameLines = blameOf([
        { lineNumber: 1, content: "fn main() {}", commitId: "abc123", shortId: "abc1234", authorName: "Rene", timestamp: 1 },
      ]);
      const getBlame = vi.fn(async () => blameLines);
      const onSelectRow = vi.fn();
      renderCommit(fakeClient({ getCommitFiles, getCommitDiff, getBlame }), "abc123", { onSelectRow });

      await screen.findByText("src/main.rs");
      fireEvent.click(screen.getByText("Blame"));
      fireEvent.click(await screen.findByRole("button", { name: "abc1234" }));

      expect(onSelectRow).toHaveBeenCalledWith({ commitId: "abc123" });
    });

    it("shows a friendly message, not the raw error, when blame fetch rejects", async () => {
      const getBlame = vi.fn(async () => {
        throw new Error("git operation failed: the path 'src/main.rs' does not exist in the given tree");
      });
      renderCommit(fakeClient({ getCommitFiles, getCommitDiff, getBlame }), "abc123");

      await screen.findByText("src/main.rs");
      fireEvent.click(screen.getByText("Blame"));

      expect(await screen.findByText("No blame available for this file at this revision.")).toBeInTheDocument();
      expect(screen.queryByText(/does not exist in the given tree/)).not.toBeInTheDocument();
    });

    it("shows the raw error and a Retry that re-fetches when a commit file's diff fails", async () => {
      const getCommitDiffOnce = vi.fn<RepoClient["getCommitDiff"]>().mockResolvedValue([]);
      getCommitDiffOnce.mockRejectedValueOnce(new RepoError("Other", "failed to compute diff: object not found"));
      renderCommit(fakeClient({ getCommitFiles, getCommitDiff: getCommitDiffOnce }), "abc123");

      expect(
        await screen.findByText("failed to compute diff: object not found"),
      ).toBeInTheDocument();
      expect(getCommitDiffOnce).toHaveBeenCalledTimes(1);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));

      await waitFor(() => expect(getCommitDiffOnce).toHaveBeenCalledTimes(2));
      expect(
        screen.queryByText("failed to compute diff: object not found"),
      ).not.toBeInTheDocument();
    });

    it("shows a Retry that re-fetches when a commit's file list fails to load", async () => {
      const getCommitFilesOnce = vi.fn<RepoClient["getCommitFiles"]>().mockResolvedValue(commitFiles("src/main.rs"));
      getCommitFilesOnce.mockRejectedValueOnce(new Error("something unusual"));
      renderCommit(fakeClient({ getCommitFiles: getCommitFilesOnce, getCommitDiff }), "abc123");

      expect(await screen.findByText("something unusual")).toBeInTheDocument();
      expect(getCommitFilesOnce).toHaveBeenCalledTimes(1);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));

      await waitFor(() => expect(getCommitFilesOnce).toHaveBeenCalledTimes(2));
      expect(await screen.findByText("src/main.rs")).toBeInTheDocument();
    });

    it("Collapse all / Expand all toggles every file's section", async () => {
      const getTwoCommitFiles = vi.fn(async () => commitFiles("src/main.rs", "src/lib.rs"));
      renderCommit(fakeClient({ getCommitFiles: getTwoCommitFiles, getCommitDiff }), "abc123");

      await screen.findByRole("button", { name: "Collapse src/main.rs" });
      fireEvent.click(screen.getByRole("button", { name: "Collapse all" }));

      expect(screen.getByRole("button", { name: "Expand src/main.rs" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Expand src/lib.rs" })).toBeInTheDocument();

      fireEvent.click(screen.getByRole("button", { name: "Expand all" }));

      expect(screen.getByRole("button", { name: "Collapse src/main.rs" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Collapse src/lib.rs" })).toBeInTheDocument();
    });

    // #1153: a commit with many files neither fetches nor renders every file's diff at once.
    describe("many files (#1153)", () => {
      const paths = (n: number) => Array.from({ length: n }, (_, i) => `f${String(i).padStart(4, "0")}.txt`);
      const expandButtons = () => screen.queryAllByRole("button", { name: /^Expand f\d+\.txt$/ });

      it("expands every section up to the limit", async () => {
        const getDiff = vi.fn(async () => hunks);
        renderCommit(fakeClient({ getCommitFiles: vi.fn(async () => commitFiles(...paths(FILE_EXPAND_LIMIT))), getCommitDiff: getDiff }), "abc123");

        expect(await screen.findByText("f0049.txt")).toBeInTheDocument();
        await waitFor(() => expect(getDiff).toHaveBeenCalledTimes(FILE_EXPAND_LIMIT));
        expect(expandButtons()).toHaveLength(0);
      });

      it("starts every section collapsed above the limit, and fetches a diff only when one is expanded", async () => {
        const getDiff = vi.fn(async () => hunks);
        renderCommit(
          fakeClient({ getCommitFiles: vi.fn(async () => commitFiles(...paths(FILE_EXPAND_LIMIT + 1))), getCommitDiff: getDiff }),
          "abc123",
        );

        expect(await screen.findByText("f0050.txt")).toBeInTheDocument();
        expect(expandButtons()).toHaveLength(FILE_EXPAND_LIMIT + 1);
        expect(getDiff).not.toHaveBeenCalled();

        fireEvent.click(screen.getByRole("button", { name: "Expand f0007.txt" }));
        await waitFor(() => expect(getDiff).toHaveBeenCalledTimes(1));
        expect(getDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "abc123", "f0007.txt", DEFAULT_DIFF_OPTIONS);
      });

      it("renders the sections in steps, with buttons for more", async () => {
        const total = FILE_SECTION_STEP * 2 + 50;
        const getDiff = vi.fn(async () => hunks);
        renderCommit(fakeClient({ getCommitFiles: vi.fn(async () => commitFiles(...paths(total))), getCommitDiff: getDiff }), "abc123");

        expect(await screen.findByText(`${total - FILE_SECTION_STEP} more files not shown.`)).toBeInTheDocument();
        expect(expandButtons()).toHaveLength(FILE_SECTION_STEP);
        expect(screen.queryByText(`f${String(FILE_SECTION_STEP).padStart(4, "0")}.txt`)).toBeNull();

        fireEvent.click(screen.getByRole("button", { name: `Show ${FILE_SECTION_STEP} more` }));
        expect(expandButtons()).toHaveLength(FILE_SECTION_STEP * 2);
        expect(screen.getByText("50 more files not shown.")).toBeInTheDocument();
        // With no more than a step left, there is no "Show all".
        expect(screen.queryByRole("button", { name: "Show all" })).toBeNull();

        fireEvent.click(screen.getByRole("button", { name: "Show 50 more" }));
        expect(expandButtons()).toHaveLength(total);
        expect(screen.queryByText(/more files? not shown/)).toBeNull();
        expect(getDiff).not.toHaveBeenCalled();
      });

      it("Show all renders every section", async () => {
        const total = FILE_SECTION_STEP * 3;
        renderCommit(fakeClient({ getCommitFiles: vi.fn(async () => commitFiles(...paths(total))), getCommitDiff }), "abc123");

        fireEvent.click(await screen.findByRole("button", { name: "Show all" }));
        expect(expandButtons()).toHaveLength(total);
      });

      it("says one more file in the singular", async () => {
        renderCommit(
          fakeClient({ getCommitFiles: vi.fn(async () => commitFiles(...paths(FILE_SECTION_STEP + 1))), getCommitDiff }),
          "abc123",
        );

        expect(await screen.findByText("1 more file not shown.")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Show 1 more" })).toBeInTheDocument();
      });
    });

    describe("merge commit parent (#1009)", () => {
      const first = "1".repeat(40);
      const second = "2".repeat(40);
      const merge = "3".repeat(40);
      const graphCommit = (id: string, parentIds: string[]) => ({
        id,
        shortId: id.slice(0, 7),
        summary: `commit ${id.slice(0, 1)}`,
        authorName: "Me",
        authorEmail: "me@x.org",
        timestamp: 0,
        parentIds,
        branchRefs: [],
        remoteBranchRefs: [],
      });
      const commits = [graphCommit(merge, [first, second]), graphCommit(first, []), graphCommit(second, [])];
      const picker = () => screen.findByRole("combobox", { name: "Changes compared with" });

      it("names the first parent it compares with", async () => {
        renderCommit(fakeClient({ getCommitFiles, getCommitDiff }), merge, { commits });

        const select = await picker();
        expect(select).toHaveValue(first);
        expect(within(select).getByRole("option", { name: "1111111 (first parent)" })).toBeInTheDocument();
        expect(within(select).getByRole("option", { name: "2222222 (second parent)" })).toBeInTheDocument();
        await waitFor(() => expect(getCommitDiff).toHaveBeenCalledWith(TEST_REPO_PATH, merge, "src/main.rs", DEFAULT_DIFF_OPTIONS));
      });

      it("diffs against the parent picked", async () => {
        const getRangeFiles = vi.fn(async () => [{ path: "src/other.rs", oldPath: null }]);
        const getRangeDiff = vi.fn(async () => hunks);
        renderCommit(fakeClient({ getCommitFiles, getCommitDiff, getRangeFiles, getRangeDiff }), merge, { commits });

        fireEvent.change(await picker(), { target: { value: second } });

        await waitFor(() => expect(getRangeFiles).toHaveBeenCalledWith(TEST_REPO_PATH, second, merge));
        expect(await screen.findByText("src/other.rs")).toBeInTheDocument();
        await waitFor(() =>
          expect(getRangeDiff).toHaveBeenCalledWith(TEST_REPO_PATH, second, merge, "src/other.rs", null, DEFAULT_DIFF_OPTIONS),
        );
      });

      it("shows no picker for a commit with one parent", async () => {
        renderCommit(fakeClient({ getCommitFiles, getCommitDiff }), first, {
          commits: [graphCommit(first, [second]), graphCommit(second, [])],
        });

        expect(await screen.findByText("src/main.rs")).toBeInTheDocument();
        expect(screen.queryByRole("combobox", { name: "Changes compared with" })).toBeNull();
      });
    });
  });
});

describe("DiffPane line staging", () => {
  const lineHunk: DiffHunk = {
    oldStart: 1, oldLines: 3, newStart: 1, newLines: 4,
    lines: [
      { origin: "Context", content: "a\n" },
      { origin: "Remove", content: "b\n" },
      { origin: "Add", content: "B\n" },
      { origin: "Context", content: "c\n" },
      { origin: "Add", content: "d\n" },
    ],
  };

  const TestDiffSettings = ({ ignoreWhitespace, children }: { ignoreWhitespace: boolean; children: ReactNode }) => (
    <DiffSettingsContext.Provider
      value={{
        settings: { ignoreWhitespace, contextLines: 3, syntaxHighlight: true, wordWrap: "Auto", algorithm: "Default", showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 },
        update: () => {},
        error: null,
        dismissError: () => {},
      }}
    >
      {children}
    </DiffSettingsContext.Provider>
  );

  it("stages a clicked line with the path, hunk starts, context lines and line index", async () => {
    const onStageLines = vi.fn();
    const { container } = renderUncommitted(
      fakeClient({ getWorkingDiff: async () => [lineHunk] }),
      [{ path: "f.txt", oldPath: null, staged: false, kind: "Modified" }],
      { onStageLines },
    );
    await screen.findByText("Stage hunk");
    fireEvent.click(container.querySelector<HTMLElement>('[data-hunk-index="0"][data-line-index="2"]')!);
    fireEvent.click(screen.getByRole("button", { name: "Stage lines (1)" }));
    await waitFor(() => expect(onStageLines).toHaveBeenCalledWith("f.txt", 1, 1, { contextLines: 3, algorithm: "Default" }, [2], ["a\n", "b\n", "B\n", "c\n", "d\n"]));
  });

  it("a staged section never discards, with or without a line selection", async () => {
    const onDiscardHunk = vi.fn();
    const onDiscardLines = vi.fn();
    const { container } = renderUncommitted(
      fakeClient({ getWorkingDiff: async () => [lineHunk] }),
      [{ path: "f.txt", oldPath: null, staged: true, kind: "Modified" }],
      { onDiscardHunk, onDiscardLines },
    );
    await screen.findByText("Unstage hunk");
    expect(screen.queryByRole("button", { name: "Discard hunk" })).toBeNull();
    const group = screen.getByRole("group", { name: "Diff hunks" });
    fireEvent.keyDown(group, { key: "d" });
    fireEvent.keyDown(group, { key: "d" });
    fireEvent.click(container.querySelector<HTMLElement>('[data-hunk-index="0"][data-line-index="2"]')!);
    fireEvent.keyDown(group, { key: "d" });
    fireEvent.keyDown(group, { key: "d" });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(onDiscardHunk).not.toHaveBeenCalled();
    expect(onDiscardLines).not.toHaveBeenCalled();
  });

  it("ignore whitespace hides hunk actions on either side but keeps file-level staging", async () => {
    render(
      <TestDiffSettings ignoreWhitespace>
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={fakeClient({ getWorkingDiff: async () => [lineHunk] })}
          selectedRow="uncommitted"
          status={[
            { path: "f.txt", oldPath: null, staged: false, kind: "Modified" },
            { path: "f.txt", oldPath: null, staged: true, kind: "Modified" },
          ]}
          mergeMessage={null}
          rebaseProgress={null}
          {...noopHandlers}
        />
      </TestDiffSettings>,
    );
    expect(await screen.findAllByText("Turn off Ignore whitespace to stage partially.")).toHaveLength(1);
    await waitFor(() => expect(screen.getAllByText("B")).toHaveLength(1));
    expect(screen.queryByRole("button", { name: "Stage hunk" })).toBeNull();
    expect(screen.getByRole("button", { name: "Stage f.txt" })).toBeInTheDocument();

    fireEvent.click(screen.getAllByRole("option", { name: /^f\.txt/ })[1]);
    expect(await screen.findAllByText("Turn off Ignore whitespace to stage partially.")).toHaveLength(1);
    await waitFor(() => expect(screen.getAllByText("B")).toHaveLength(1));
    expect(screen.queryByRole("button", { name: "Unstage hunk" })).toBeNull();
    expect(screen.getByRole("button", { name: "Unstage f.txt" })).toBeInTheDocument();
  });

  it("commit diffs show lines and no partial-staging hint", async () => {
    render(
      <TestDiffSettings ignoreWhitespace>
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={fakeClient({ getCommitFiles: async () => commitFiles("f.txt"), getCommitDiff: async () => [lineHunk], getCommitMessage: async () => "" })}
          selectedRow={{ commitId: "abc123" }}
          status={[]}
          mergeMessage={null}
          rebaseProgress={null}
          {...noopHandlers}
        />
      </TestDiffSettings>,
    );
    expect(await screen.findByText("B")).toBeInTheDocument();
    expect(screen.queryByText("Turn off Ignore whitespace to stage partially.")).toBeNull();
  });
});

describe("DiffPane patch actions (#448)", () => {
  const hunk: DiffHunk = {
    oldStart: 7,
    oldLines: 1,
    newStart: 7,
    newLines: 1,
    lines: [
      { origin: "Remove", content: "old\n" },
      { origin: "Add", content: "new\n" },
    ],
  };

  it("reverts a commit's hunk and file, and saves the file as a patch", async () => {
    const patchActions = { blockedReason: null, onApplyCommitChange: vi.fn(), onSavePatch: vi.fn() };
    const client = fakeClient({
      getCommitFiles: async () => commitFiles("src/f.txt"),
      getCommitDiff: async () => [hunk],
      getCommitMessage: async () => "",
    });
    renderCommit(client, "abcdef1234567890", { patchActions });
    fireEvent.click(await screen.findByRole("button", { name: "Revert hunk in working tree" }));
    expect(patchActions.onApplyCommitChange).toHaveBeenLastCalledWith({
      commitId: "abcdef1234567890",
      path: "src/f.txt",
      oldPath: null,
      hunk: { oldStart: 7, newStart: 7, contextLines: 3, algorithm: "Default" },
      reverse: true,
      stage: false,
    });
    fireEvent.click(screen.getByRole("button", { name: "Actions for src/f.txt" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Apply file to working tree" }));
    expect(patchActions.onApplyCommitChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ hunk: null, reverse: false }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Actions for src/f.txt" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Save file as patch…" }));
    expect(patchActions.onSavePatch).toHaveBeenCalledWith(
      { kind: "CommitFile", commitId: "abcdef1234567890", path: "src/f.txt", oldPath: null },
      "abcdef1-f.txt.patch",
    );
  });

  it("saves the staged changes as a patch from the Staged heading", async () => {
    const patchActions = { blockedReason: null, onApplyCommitChange: vi.fn(), onSavePatch: vi.fn() };
    renderUncommitted(fakeClient({}), [{ path: "b.txt", oldPath: null, staged: true, kind: "New" }], { patchActions });
    fireEvent.click(await screen.findByRole("button", { name: "Save as patch…" }));
    expect(patchActions.onSavePatch).toHaveBeenCalledWith({ kind: "Staged" }, "staged.patch");
  });

  const copying = () => ({ blockedReason: null, onApplyCommitChange: vi.fn(), onSavePatch: vi.fn(), onCopyPatch: vi.fn() });

  it("copies a commit's file as a patch from its menu (#1321)", async () => {
    const patchActions = copying();
    const client = fakeClient({
      getCommitFiles: async () => commitFiles("src/f.txt"),
      getCommitDiff: async () => [hunk],
      getCommitMessage: async () => "",
    });
    renderCommit(client, "abcdef1234567890", { patchActions });
    fireEvent.click(await screen.findByRole("button", { name: "Actions for src/f.txt" }));
    const labels = screen.getAllByRole("menuitem").map((item) => item.textContent);
    expect(labels.indexOf("Copy file as patch")).toBe(labels.indexOf("Save file as patch…") + 1);
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy file as patch" }));
    expect(patchActions.onCopyPatch).toHaveBeenCalledWith({
      kind: "CommitFile",
      commitId: "abcdef1234567890",
      path: "src/f.txt",
      oldPath: null,
    });
  });

  it("copies the staged changes as a patch from the Staged heading (#1321)", async () => {
    const patchActions = copying();
    renderUncommitted(fakeClient({}), [{ path: "b.txt", oldPath: null, staged: true, kind: "New" }], { patchActions });
    fireEvent.click(await screen.findByRole("button", { name: "Copy as patch" }));
    expect(patchActions.onCopyPatch).toHaveBeenCalledWith({ kind: "Staged" });
  });

  it("copies a working-tree file's diff from its menu (#1321)", async () => {
    const patchActions = copying();
    renderUncommitted(fakeClient({ getWorkingDiff: async () => [hunk] }), [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
    ], { patchActions });
    fireEvent.click(await screen.findByRole("button", { name: "Actions for a.txt" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy diff" }));
    expect(patchActions.onCopyPatch).toHaveBeenCalledWith({ kind: "Unstaged", paths: ["a.txt"] });
  });

  it("copies one hunk of a working-tree diff, staged or unstaged, as the pane read it (#1321)", async () => {
    const patchActions = copying();
    renderUncommitted(fakeClient({ getWorkingDiff: async () => [hunk] }), [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
      { path: "s.txt", oldPath: null, staged: true, kind: "Modified" },
    ], { patchActions });
    // The pane shows the current file's diff: a.txt's first, then s.txt's.
    fireEvent.click(await screen.findByRole("button", { name: "Copy hunk" }));
    fireEvent.click(screen.getByRole("option", { name: /^s\.txt/ }));
    await waitFor(() => expect(screen.getByRole("region", { name: "Changes in s.txt (staged)" })).toBeInTheDocument());
    fireEvent.click(await screen.findByRole("button", { name: "Copy hunk" }));
    const calls = patchActions.onCopyPatch.mock.calls.map(([source]) => source);
    expect(calls).toContainEqual({
      kind: "WorkingHunk",
      path: "a.txt",
      staged: false,
      oldStart: 7,
      newStart: 7,
      contextLines: 3,
      algorithm: "Default",
    });
    expect(calls).toContainEqual({
      kind: "WorkingHunk",
      path: "s.txt",
      staged: true,
      oldStart: 7,
      newStart: 7,
      contextLines: 3,
      algorithm: "Default",
    });
  });

  it("stashes an unstaged hunk through the stash dialog (#1320)", async () => {
    const onOpenStashLines = vi.fn();
    renderUncommitted(fakeClient({ getWorkingDiff: async () => [hunk] }), [
      { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
      { path: "s.txt", oldPath: null, staged: true, kind: "Modified" },
    ], { onOpenStashLines });
    fireEvent.click(await screen.findByRole("button", { name: "Stash hunk" }));
    expect(onOpenStashLines).toHaveBeenCalledWith({
      path: "a.txt",
      oldStart: 7,
      newStart: 7,
      hunk: { contextLines: 3, algorithm: "Default" },
      lineIndices: [0, 1],
      expectedLines: ["old\n", "new\n"],
    });
    // Only the unstaged side stashes lines.
    fireEvent.click(screen.getByRole("option", { name: /^s\.txt/ }));
    await waitFor(() => expect(screen.getByRole("region", { name: "Changes in s.txt (staged)" })).toBeInTheDocument());
    expect(await screen.findByRole("button", { name: "Unstage hunk" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Stash hunk" })).toBeNull();
  });

  it("disables Stash hunk for an untracked file, with the reason (#1320)", async () => {
    const onOpenStashLines = vi.fn();
    renderUncommitted(fakeClient({ getWorkingDiff: async () => [hunk] }), [
      { path: "n.txt", oldPath: null, staged: false, kind: "New" },
    ], { onOpenStashLines });
    const button = await screen.findByRole("button", { name: "Stash hunk" });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute("title", "Only changes to tracked files can be stashed by line. Use Stash file… for a new file.");
  });
});

describe("DiffPane diff options contract", () => {
  const lineHunk: DiffHunk = {
    oldStart: 1, oldLines: 3, newStart: 1, newLines: 4,
    lines: [
      { origin: "Context", content: "a\n" },
      { origin: "Remove", content: "b\n" },
      { origin: "Add", content: "B\n" },
      { origin: "Context", content: "c\n" },
      { origin: "Add", content: "d\n" },
    ],
  };
  const shown = lineHunk.lines.map((l) => l.content);
  const status: StatusEntry[] = [{ path: "f.txt", oldPath: null, staged: false, kind: "Modified" }];

  function pane(
    client: RepoClient,
    settings: { ignoreWhitespace: boolean; contextLines: number; algorithm?: DiffAlgorithm },
    handlers: Partial<React.ComponentProps<typeof DiffPane>>,
  ) {
    return (
      <DiffSettingsContext.Provider
        value={{ settings: { algorithm: "Default", ...settings, syntaxHighlight: false, wordWrap: "Auto", showWhitespace: false, expandUntracked: true, autoSplitWidth: 1000 }, update: () => {}, error: null, dismissError: () => {} }}
      >
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={client}
          selectedRow="uncommitted"
          status={status}
          mergeMessage={null}
          rebaseProgress={null}
          {...noopHandlers}
          {...handlers}
        />
      </DiffSettingsContext.Provider>
    );
  }

  // A hunk or line action bumps the path's diff version once it settles, which refetches the
  // diff; the refetched hunks reset the line selection. Wait for that refetch (the `calls`-th
  // fetch) to land before selecting a line, or the selection can be cleared under the test (#596).
  async function settleRefetch(fetch: ReturnType<typeof vi.fn>, calls: number) {
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(calls));
    await act(async () => {
      await fetch.mock.results[calls - 1].value;
    });
  }

  function deferred<T>() {
    let resolve!: (value: T) => void;
    const promise = new Promise<T>((r) => {
      resolve = r;
    });
    return { promise, resolve };
  }

  it("fetches with non-default options and forwards their context lines to hunk and line actions", async () => {
    const getWorkingDiff = vi.fn(async () => [lineHunk]);
    const onStageHunk = vi.fn();
    const onStageLines = vi.fn();
    const { container } = render(
      pane(fakeClient({ getWorkingDiff }), { ignoreWhitespace: false, contextLines: 7 }, { onStageHunk, onStageLines }),
    );
    fireEvent.click(await screen.findByRole("button", { name: "Stage hunk" }));
    expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "f.txt", false, { ignoreWhitespace: false, contextLines: 7, algorithm: "Default" });
    await waitFor(() => expect(onStageHunk).toHaveBeenCalledWith("f.txt", 1, 1, { contextLines: 7, algorithm: "Default" }, shown));
    await settleRefetch(getWorkingDiff, 2);

    fireEvent.click(container.querySelector<HTMLElement>('[data-hunk-index="0"][data-line-index="2"]')!);
    fireEvent.click(await screen.findByRole("button", { name: "Stage lines (1)" }));
    await waitFor(() => expect(onStageLines).toHaveBeenCalledWith("f.txt", 1, 1, { contextLines: 7, algorithm: "Default" }, [2], shown));
  });

  it("Show whole file refetches with whole-file context and forwards it to hunk and line actions", async () => {
    const getWorkingDiff = vi.fn(async () => [lineHunk]);
    const onStageHunk = vi.fn();
    const onStageLines = vi.fn();
    const { container } = render(
      pane(fakeClient({ getWorkingDiff }), { ignoreWhitespace: false, contextLines: 3 }, { onStageHunk, onStageLines }),
    );
    await screen.findByRole("button", { name: "Stage hunk" });
    chooseViewOption("Show whole file");
    await waitFor(() =>
      expect(getWorkingDiff).toHaveBeenLastCalledWith(TEST_REPO_PATH, "f.txt", false, {
        ignoreWhitespace: false,
        contextLines: WHOLE_FILE_CONTEXT_LINES,
        algorithm: "Default",
      }),
    );
    fireEvent.click(await screen.findByRole("button", { name: "Stage hunk" }));
    await waitFor(() => expect(onStageHunk).toHaveBeenCalledWith("f.txt", 1, 1, { contextLines: WHOLE_FILE_CONTEXT_LINES, algorithm: "Default" }, shown));
    await settleRefetch(getWorkingDiff, 3);
    fireEvent.click(container.querySelector<HTMLElement>('[data-hunk-index="0"][data-line-index="2"]')!);
    fireEvent.click(await screen.findByRole("button", { name: "Stage lines (1)" }));
    await waitFor(() => expect(onStageLines).toHaveBeenCalledWith("f.txt", 1, 1, { contextLines: WHOLE_FILE_CONTEXT_LINES, algorithm: "Default" }, [2], shown));

    chooseViewOption("Show whole file");
    await waitFor(() =>
      expect(getWorkingDiff).toHaveBeenLastCalledWith(TEST_REPO_PATH, "f.txt", false, { ignoreWhitespace: false, contextLines: 3, algorithm: "Default" }),
    );
  });

  it("falls back to the normal context when the whole file is too long to show", async () => {
    const huge: DiffHunk = {
      oldStart: 1,
      oldLines: WHOLE_FILE_LINE_LIMIT + 1,
      newStart: 1,
      newLines: WHOLE_FILE_LINE_LIMIT + 1,
      lines: Array.from({ length: WHOLE_FILE_LINE_LIMIT + 1 }, (_, i) => ({ origin: "Context" as const, content: `l${i}\n` })),
    };
    const getWorkingDiff = vi.fn(async (_repo: string, _path: string, _staged: boolean, opts: DiffOptions) =>
      opts.contextLines === WHOLE_FILE_CONTEXT_LINES ? [huge] : [lineHunk],
    );
    render(pane(fakeClient({ getWorkingDiff }), { ignoreWhitespace: false, contextLines: 3 }, {}));
    await screen.findByRole("button", { name: "Stage hunk" });
    chooseViewOption("Show whole file");
    expect(await screen.findByText(/too long to show whole \(10,001 lines\)/)).toBeInTheDocument();
    await waitFor(() =>
      expect(getWorkingDiff).toHaveBeenLastCalledWith(TEST_REPO_PATH, "f.txt", false, { ignoreWhitespace: false, contextLines: 3, algorithm: "Default" }),
    );
    expect(screen.queryByText("l5000")).toBeNull();
    expect(screen.getByRole("button", { name: "Stage hunk" })).toBeInTheDocument();
  });

  it("offers no hunk or line action while a context-lines change is refetching, then uses the new value", async () => {
    const pending = deferred<DiffHunk[]>();
    const getWorkingDiff = vi
      .fn<RepoClient["getWorkingDiff"]>()
      .mockResolvedValue([lineHunk])
      .mockResolvedValueOnce([lineHunk])
      .mockReturnValueOnce(pending.promise);
    const onStageHunk = vi.fn();
    const client = fakeClient({ getWorkingDiff });
    const { rerender, container } = render(pane(client, { ignoreWhitespace: false, contextLines: 3 }, { onStageHunk }));
    await screen.findByRole("button", { name: "Stage hunk" });

    rerender(pane(client, { ignoreWhitespace: false, contextLines: 7 }, { onStageHunk }));

    expect(getWorkingDiff).toHaveBeenLastCalledWith(TEST_REPO_PATH, "f.txt", false, { ignoreWhitespace: false, contextLines: 7, algorithm: "Default" });
    expect(screen.queryByRole("button", { name: "Stage hunk" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Discard hunk" })).toBeNull();
    expect(screen.queryByRole("group", { name: "Diff hunks" })).toBeNull();
    fireEvent.click(container.querySelector<HTMLElement>('[data-hunk-index="0"][data-line-index="2"]')!);
    expect(screen.queryByRole("button", { name: /^(Stage|Unstage|Discard) lines/ })).toBeNull();

    await act(async () => pending.resolve([lineHunk]));
    fireEvent.click(await screen.findByRole("button", { name: "Stage hunk" }));
    await waitFor(() => expect(onStageHunk).toHaveBeenCalledWith("f.txt", 1, 1, { contextLines: 7, algorithm: "Default" }, shown));
    expect(onStageHunk).toHaveBeenCalledTimes(1);
  });

  it("fetches with the diff algorithm and passes the shown diff's algorithm to every hunk and line action (#469)", async () => {
    const getWorkingDiff = vi.fn(async () => [lineHunk]);
    const onStageHunk = vi.fn();
    const onDiscardHunk = vi.fn();
    const onStageLines = vi.fn();
    const onDiscardLines = vi.fn();
    const { container } = render(
      pane(
        fakeClient({ getWorkingDiff }),
        { ignoreWhitespace: false, contextLines: 5, algorithm: "Patience" },
        { onStageHunk, onDiscardHunk, onStageLines, onDiscardLines },
      ),
    );
    fireEvent.click(await screen.findByRole("button", { name: "Stage hunk" }));
    expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "f.txt", false, {
      ignoreWhitespace: false,
      contextLines: 5,
      algorithm: "Patience",
    });
    const hunk = { contextLines: 5, algorithm: "Patience" };
    await waitFor(() => expect(onStageHunk).toHaveBeenCalledWith("f.txt", 1, 1, hunk, shown));
    await settleRefetch(getWorkingDiff, 2);
    fireEvent.click(screen.getByText("Discard hunk"));
    await waitFor(() => expect(onDiscardHunk).toHaveBeenCalledWith("f.txt", 1, 1, hunk, shown));
    await settleRefetch(getWorkingDiff, 3);

    fireEvent.click(container.querySelector<HTMLElement>('[data-hunk-index="0"][data-line-index="2"]')!);
    fireEvent.click(await screen.findByRole("button", { name: "Stage lines (1)" }));
    await waitFor(() => expect(onStageLines).toHaveBeenCalledWith("f.txt", 1, 1, hunk, [2], shown));
  });

  it("offers no hunk action while an algorithm change is refetching, then uses the new algorithm", async () => {
    const pending = deferred<DiffHunk[]>();
    const getWorkingDiff = vi
      .fn<RepoClient["getWorkingDiff"]>()
      .mockResolvedValue([lineHunk])
      .mockResolvedValueOnce([lineHunk])
      .mockReturnValueOnce(pending.promise);
    const onStageHunk = vi.fn();
    const client = fakeClient({ getWorkingDiff });
    const { rerender } = render(pane(client, { ignoreWhitespace: false, contextLines: 3 }, { onStageHunk }));
    await screen.findByRole("button", { name: "Stage hunk" });

    rerender(pane(client, { ignoreWhitespace: false, contextLines: 3, algorithm: "Minimal" }, { onStageHunk }));
    expect(getWorkingDiff).toHaveBeenLastCalledWith(TEST_REPO_PATH, "f.txt", false, {
      ignoreWhitespace: false,
      contextLines: 3,
      algorithm: "Minimal",
    });
    // The shown hunks are Myers hunks: staging one under Minimal could pick other lines.
    expect(screen.queryByRole("button", { name: "Stage hunk" })).toBeNull();

    await act(async () => pending.resolve([lineHunk]));
    fireEvent.click(await screen.findByRole("button", { name: "Stage hunk" }));
    await waitFor(() =>
      expect(onStageHunk).toHaveBeenCalledWith("f.txt", 1, 1, { contextLines: 3, algorithm: "Minimal" }, shown),
    );
  });

  it("keeps partial actions off until hunks fetched without ignore-whitespace arrive", async () => {
    const pending = deferred<DiffHunk[]>();
    const getWorkingDiff = vi
      .fn<RepoClient["getWorkingDiff"]>()
      .mockResolvedValue([lineHunk])
      .mockResolvedValueOnce([lineHunk])
      .mockReturnValueOnce(pending.promise);
    const client = fakeClient({ getWorkingDiff });
    const { rerender } = render(pane(client, { ignoreWhitespace: true, contextLines: 3 }, {}));
    expect(await screen.findByText("Turn off Ignore whitespace to stage partially.")).toBeInTheDocument();

    rerender(pane(client, { ignoreWhitespace: false, contextLines: 3 }, {}));
    expect(screen.queryByRole("button", { name: "Stage hunk" })).toBeNull();

    await act(async () => pending.resolve([lineHunk]));
    expect(await screen.findByRole("button", { name: "Stage hunk" })).toBeInTheDocument();
    expect(screen.queryByText("Turn off Ignore whitespace to stage partially.")).toBeNull();
  });

  it("hides partial actions as soon as ignore-whitespace is turned on, before the refetch lands", async () => {
    const pending = deferred<DiffHunk[]>();
    const getWorkingDiff = vi
      .fn<RepoClient["getWorkingDiff"]>()
      .mockResolvedValue([lineHunk])
      .mockResolvedValueOnce([lineHunk])
      .mockReturnValueOnce(pending.promise);
    const client = fakeClient({ getWorkingDiff });
    const { rerender } = render(pane(client, { ignoreWhitespace: false, contextLines: 3 }, {}));
    await screen.findByRole("button", { name: "Stage hunk" });

    rerender(pane(client, { ignoreWhitespace: true, contextLines: 3 }, {}));
    expect(screen.queryByRole("button", { name: "Stage hunk" })).toBeNull();

    await act(async () => pending.resolve([lineHunk]));
    expect(await screen.findByText("Turn off Ignore whitespace to stage partially.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Stage hunk" })).toBeNull();
  });

  describe("file history", () => {
    it("offers History on tracked working-tree files only", () => {
      const onOpenFileHistory = vi.fn();
      renderUncommitted(
        fakeClient({}),
        [
          { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
          { path: "new.txt", oldPath: null, staged: false, kind: "New" },
        ],
        { onOpenFileHistory },
      );

      fireEvent.click(screen.getByRole("button", { name: "History of a.txt" }));
      expect(onOpenFileHistory).toHaveBeenCalledWith("a.txt");
      expect(screen.queryByRole("button", { name: "History of new.txt" })).toBeNull();
    });

    it("offers History on commit files", async () => {
      const onOpenFileHistory = vi.fn();
      renderCommit(
        fakeClient({ getCommitFiles: async () => commitFiles("f.txt"), getCommitMessage: async () => "" }),
        "abc123",
        { onOpenFileHistory },
      );

      fireEvent.click(await screen.findByRole("button", { name: "History of f.txt" }));
      expect(onOpenFileHistory).toHaveBeenCalledWith("f.txt");
    });

    it("shows only the history file in focus mode, with a way to show all files", async () => {
      renderCommit(
        fakeClient({ getCommitFiles: async () => commitFiles("f.txt", "g.txt", "h.txt"), getCommitMessage: async () => "" }),
        "abc123",
        { fileHistoryFocus: { path: "g.txt", oldPath: null } },
      );

      expect(await screen.findByText("g.txt")).toBeInTheDocument();
      expect(screen.queryByText("f.txt")).toBeNull();
      fireEvent.click(screen.getByRole("button", { name: "Show all 3 files" }));
      expect(await screen.findByText("f.txt")).toBeInTheDocument();
    });

    it("offers no History button on the focused file, since its history is already open", async () => {
      renderCommit(
        fakeClient({ getCommitFiles: async () => commitFiles("f.txt", "g.txt"), getCommitMessage: async () => "" }),
        "abc123",
        { fileHistoryFocus: { path: "g.txt", oldPath: null }, onOpenFileHistory: vi.fn() },
      );

      expect(await screen.findByText("g.txt")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "History of g.txt" })).toBeNull();
    });

    it("collapses only the focused file from its toggle, without revealing other files", async () => {
      renderCommit(
        fakeClient({ getCommitFiles: async () => commitFiles("f.txt", "g.txt"), getCommitMessage: async () => "" }),
        "abc123",
        { fileHistoryFocus: { path: "g.txt", oldPath: null } },
      );

      fireEvent.click(await screen.findByRole("button", { name: "Collapse g.txt" }));

      expect(screen.getByRole("button", { name: "Expand g.txt" })).toBeInTheDocument();
      expect(screen.queryByText("f.txt")).toBeNull();
    });

    it("uses the rename diff and labels the old path for a rename entry", async () => {
      const getCommitRenameDiff = vi.fn(async () => []);
      const getCommitDiff = vi.fn(async () => []);
      renderCommit(
        fakeClient({
          getCommitFiles: async () => commitFiles("old.txt", "new.txt"),
          getCommitMessage: async () => "",
          getCommitRenameDiff,
          getCommitDiff,
        }),
        "abc123",
        { fileHistoryFocus: { path: "new.txt", oldPath: "old.txt" } },
      );

      expect(await screen.findByText("Renamed from old.txt")).toBeInTheDocument();
      await waitFor(() =>
        expect(getCommitRenameDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "abc123", "old.txt", "new.txt", expect.anything()),
      );
      expect(getCommitDiff).not.toHaveBeenCalled();
    });

    it("lists a file the commit renamed once, under its new name, with the rename's diff and lines (#709)", async () => {
      const getCommitRenameDiff = vi.fn(async () => []);
      const getCommitDiff = vi.fn(async () => []);
      const getCommitStats = vi.fn(async () => [
        {
          commitId: "abc123",
          stats: {
            filesChanged: 1,
            insertions: 1,
            deletions: 0,
            files: [{ path: "src/new.rs", oldPath: "src/old.rs", insertions: 1, deletions: 0, binary: false }],
          },
        },
      ]);
      renderCommit(
        fakeClient({
          getCommitFiles: async () => ({ files: [{ path: "src/new.rs", oldPath: "src/old.rs" }], renamesSkipped: false }),
          getCommitMessage: async () => "",
          getCommitRenameDiff,
          getCommitDiff,
          getCommitStats,
        }),
        "abc123",
      );

      expect(await screen.findByText("Renamed from src/old.rs")).toBeInTheDocument();
      expect(screen.getAllByText("src/new.rs")).toHaveLength(1);
      await waitFor(() =>
        expect(getCommitRenameDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "abc123", "src/old.rs", "src/new.rs", DEFAULT_DIFF_OPTIONS),
      );
      expect(getCommitDiff).not.toHaveBeenCalled();
      const header = screen.getByText("src/new.rs").parentElement as HTMLElement;
      expect(await within(header).findByTestId("line-stats")).toHaveTextContent("+1−0");
      expect(screen.queryByText(/Renames weren't detected/)).toBeNull();
    });

    it("says when the commit has too many files for rename detection (#709)", async () => {
      renderCommit(
        fakeClient({
          getCommitFiles: async () => ({ ...commitFiles("a.txt", "b.txt"), renamesSkipped: true }),
          getCommitMessage: async () => "",
          getCommitDiff: async () => [],
        }),
        "abc123",
      );

      expect(await screen.findByText(/Renames weren't detected/)).toHaveTextContent(
        "Renames weren't detected: this commit adds and removes too many files. A moved file shows as removed and added.",
      );
    });
  });
  describe("commit header signature state", () => {
    it("resets to checking on commit switch and drops a late result for the old commit", async () => {
      const sig = (status: "good" | "bad") => ({ status, format: "ssh" as const, signer: null, key: null, detail: null });
      let resolveA: (value: ReturnType<typeof sig>) => void = () => {};
      const client = fakeClient({
        getCommitFiles: async () => commitFiles(),
        getCommitMessage: async () => "",
        getCommitSignature: (_repo: string, id: string) =>
          id === "aaa111" ? new Promise((resolve) => (resolveA = resolve)) : id === "bbb222" ? Promise.resolve(sig("good")) : new Promise(() => {}),
      });
      const element = (commitId: string) => (
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={client}
          selectedRow={{ commitId }}
          status={[]}
          mergeMessage={null}
          rebaseProgress={null}
          {...noopHandlers}
        />
      );
      const view = rtlRender(element("aaa111"));
      expect(await screen.findByText("Checking signature…")).toBeInTheDocument();

      view.rerender(element("bbb222"));
      expect(await screen.findByText("Good signature")).toBeInTheDocument();

      view.rerender(element("ccc333"));
      // Synchronously after the switch: the previous commit's status must already be gone.
      expect(screen.queryByText("Good signature")).not.toBeInTheDocument();
      expect(screen.getByText("Checking signature…")).toBeInTheDocument();

      await act(async () => resolveA(sig("bad")));
      expect(screen.queryByText("Bad signature")).not.toBeInTheDocument();
      expect(screen.getByText("Checking signature…")).toBeInTheDocument();
    });
  });
});

describe("DiffPane stash view", () => {
  const stash = { index: 0, message: "On main: wip", commitId: "s0", branch: "main", timestamp: 1700000000, fileCount: 1, hasStagedChanges: false };
  const stashActions = (overrides: Partial<NonNullable<React.ComponentProps<typeof DiffPane>["stashActions"]>> = {}) => ({
    onApply: vi.fn(),
    onPop: vi.fn(),
    onDrop: vi.fn(),
    blockers: { apply: null, drop: null },
    ...overrides,
  });

  function renderStash(
    files: { tracked: string[]; untracked: string[]; untrackedCommitId: string | null },
    actions = stashActions(),
  ) {
    const getCommitDiff = vi.fn(async () => []);
    const client = fakeClient({
      getStashFiles: vi.fn(async () => files),
      getCommitDiff,
      getBlame: async () => NO_BLAME,
    });
    renderCommit(client, "s0", { stashes: [stash], stashActions: actions });
    return { getCommitDiff, client, actions };
  }

  it("shows the stash's changes and untracked files, each diffed against its own commit", async () => {
    const { getCommitDiff, client } = renderStash({ tracked: ["a.txt"], untracked: ["new.txt"], untrackedCommitId: "u1" });

    const section = await screen.findByRole("region", { name: "Stash details" });
    expect(within(section).getByRole("heading", { name: "wip" })).toBeInTheDocument();
    expect(section).toHaveTextContent("stash@{0}");
    expect(section).toHaveTextContent(/On main · .+ · 1 file/);
    expect(await within(section).findByText("Changes (1)")).toBeInTheDocument();
    expect(within(section).getByText("Untracked (1)")).toBeInTheDocument();
    await waitFor(() => {
      expect(getCommitDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "s0", "a.txt", expect.anything());
      expect(getCommitDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "u1", "new.txt", expect.anything());
    });
    expect(client.getStashFiles).toHaveBeenCalledWith(TEST_REPO_PATH, "s0");
    expect(within(section).queryByRole("button", { name: /History of/ })).toBeNull();
  });

  it("starts every file collapsed above the limit and lists each group in steps (#1153)", async () => {
    const tracked = Array.from({ length: FILE_SECTION_STEP + 10 }, (_, i) => `t${String(i).padStart(4, "0")}.txt`);
    const { getCommitDiff } = renderStash({ tracked, untracked: ["new.txt"], untrackedCommitId: "u1" });

    expect(await screen.findByText(`Changes (${FILE_SECTION_STEP + 10})`)).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /^Expand t\d+\.txt$/ })).toHaveLength(FILE_SECTION_STEP);
    expect(screen.getByRole("button", { name: "Expand new.txt" })).toBeInTheDocument();
    expect(screen.getByText("10 more files not shown.")).toBeInTheDocument();
    expect(getCommitDiff).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Show 10 more" }));
    expect(screen.getAllByRole("button", { name: /^Expand t\d+\.txt$/ })).toHaveLength(FILE_SECTION_STEP + 10);
  });

  describe("a stash's file and hunk actions (#1396)", () => {
    const stashHunk: DiffHunk = {
      oldStart: 4,
      oldLines: 1,
      newStart: 4,
      newLines: 1,
      lines: [
        { origin: "Remove", content: "old\n" },
        { origin: "Add", content: "new\n" },
      ],
    };
    function renderStashWithPatch(blockedReason: string | null = null) {
      const patchActions = { blockedReason, onApplyCommitChange: vi.fn(), onSavePatch: vi.fn() };
      const actions = stashActions({ onRestoreFile: vi.fn() });
      const client = fakeClient({
        getStashFiles: vi.fn(async () => ({ tracked: ["a.txt"], untracked: ["new.txt"], untrackedCommitId: "u1" })),
        getCommitDiff: vi.fn(async () => [stashHunk]),
        getBlame: async () => NO_BLAME,
      });
      renderCommit(client, "s0", { stashes: [stash], stashActions: actions, patchActions });
      return { patchActions, actions };
    }

    it("applies a stashed hunk, or the whole file, to the working tree from the stash commit", async () => {
      const { patchActions } = renderStashWithPatch();
      const section = await screen.findByRole("region", { name: "Stash details" });
      const apply = await within(section).findAllByRole("button", { name: "Apply hunk to working tree" });
      // The untracked file's whole-file add has no hunk actions; only a.txt's hunk has one.
      expect(apply).toHaveLength(1);
      expect(within(section).queryByRole("button", { name: "Revert hunk in working tree" })).toBeNull();
      fireEvent.click(apply[0]);
      expect(patchActions.onApplyCommitChange).toHaveBeenLastCalledWith({
        commitId: "s0",
        path: "a.txt",
        oldPath: null,
        hunk: { oldStart: 4, newStart: 4, contextLines: 3, algorithm: "Default" },
        reverse: false,
        stage: false,
      });

      fireEvent.click(screen.getByRole("button", { name: "Actions for a.txt" }));
      expect(screen.queryByRole("menuitem", { name: "Revert file in working tree" })).toBeNull();
      expect(screen.queryByRole("menuitem", { name: "Save file as patch…" })).toBeNull();
      fireEvent.click(screen.getByRole("menuitem", { name: "Apply file to working tree and stage" }));
      expect(patchActions.onApplyCommitChange).toHaveBeenLastCalledWith({
        commitId: "s0",
        path: "a.txt",
        oldPath: null,
        hunk: null,
        reverse: false,
        stage: true,
      });
    });

    it("restores a stashed file after asking, leaving the stash in the list", async () => {
      const { actions } = renderStashWithPatch();
      fireEvent.click(await screen.findByRole("button", { name: "Actions for a.txt" }));
      fireEvent.click(screen.getByRole("menuitem", { name: "Restore file from stash…" }));
      const dialog = screen.getByRole("dialog", { name: "Restore a.txt from stash", hidden: true });
      expect(dialog).toHaveTextContent("Replace a.txt in the working tree with its version in this stash?");
      expect(actions.onRestoreFile).not.toHaveBeenCalled();
      fireEvent.click(within(dialog).getByRole("button", { name: "Restore", hidden: true }));
      expect(actions.onRestoreFile).toHaveBeenCalledWith("s0", "a.txt", false);
      expect(actions.onDrop).not.toHaveBeenCalled();
    });

    it("restores an untracked file of the stash without asking, and offers nothing else", async () => {
      const { actions, patchActions } = renderStashWithPatch();
      fireEvent.click(await screen.findByRole("button", { name: "Actions for new.txt" }));
      expect(screen.queryByRole("menuitem", { name: "Apply file to working tree" })).toBeNull();
      fireEvent.click(screen.getByRole("menuitem", { name: "Restore file from stash" }));
      expect(screen.queryByRole("dialog", { hidden: true })).toBeNull();
      expect(actions.onRestoreFile).toHaveBeenCalledWith("s0", "new.txt", true);
      expect(patchActions.onApplyCommitChange).not.toHaveBeenCalled();
    });

    it("disables the file and hunk actions while the repository is busy", async () => {
      renderStashWithPatch("Another action is running.");
      const section = await screen.findByRole("region", { name: "Stash details" });
      expect(await within(section).findByRole("button", { name: "Apply hunk to working tree" })).toBeDisabled();
      fireEvent.click(screen.getByRole("button", { name: "Actions for a.txt" }));
      expect(screen.getByRole("menuitem", { name: "Apply file to working tree" })).toHaveAttribute("aria-disabled", "true");
      expect(screen.getByRole("menuitem", { name: "Restore file from stash…" })).toHaveAttribute("aria-disabled", "true");
    });
  });

  it("expands every file of a stash up to the limit (#1153)", async () => {
    const tracked = Array.from({ length: FILE_EXPAND_LIMIT - 1 }, (_, i) => `t${i}.txt`);
    const { getCommitDiff } = renderStash({ tracked, untracked: ["new.txt"], untrackedCommitId: "u1" });

    await waitFor(() => expect(getCommitDiff).toHaveBeenCalledTimes(FILE_EXPAND_LIMIT));
    expect(screen.queryByRole("button", { name: /^Expand / })).toBeNull();
  });

  it("hides the Untracked group when the stash has none", async () => {
    renderStash({ tracked: ["a.txt"], untracked: [], untrackedCommitId: null });

    expect(await screen.findByText("Changes (1)")).toBeInTheDocument();
    expect(screen.queryByText(/Untracked \(/)).toBeNull();
  });

  it("says when a stash has no file changes", async () => {
    renderStash({ tracked: [], untracked: [], untrackedCommitId: null });

    expect(await screen.findByText("This stash has no file changes.")).toBeInTheDocument();
  });

  it("marks Drop… and its confirmation as a danger (#988)", async () => {
    renderStash({ tracked: ["a.txt"], untracked: [], untrackedCommitId: null });
    const section = await screen.findByRole("region", { name: "Stash details" });
    const drop = within(section).getByRole("button", { name: "Drop…" });
    expect(drop).toHaveAttribute("data-tone", "danger");
    fireEvent.click(drop);
    const dialog = screen.getByRole("dialog", { name: "Drop stash wip", hidden: true });
    expect(within(dialog).getByRole("button", { name: "Drop stash", hidden: true })).toHaveAttribute("data-tone", "danger");
  });

  it("applies, pops and drops (after confirming) from the toolbar", async () => {
    const { actions } = renderStash({ tracked: ["a.txt"], untracked: [], untrackedCommitId: null });
    const section = await screen.findByRole("region", { name: "Stash details" });

    fireEvent.click(within(section).getByRole("button", { name: "Apply" }));
    expect(actions.onApply).toHaveBeenCalledWith(0, true);
    fireEvent.click(within(section).getByRole("button", { name: "Pop" }));
    expect(actions.onPop).toHaveBeenCalledWith(0, true);

    fireEvent.click(within(section).getByRole("button", { name: "Drop…" }));
    expect(actions.onDrop).not.toHaveBeenCalled();
    const dialog = screen.getByRole("dialog", { name: "Drop stash wip", hidden: true });
    expect(dialog).toHaveTextContent("Undo can't bring it back.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Drop stash", hidden: true }));
    expect(actions.onDrop).toHaveBeenCalledWith(0);
  });

  it("offers Apply and Pop as unstaged only for a stash with staged changes (#657)", async () => {
    const { actions } = renderStash({ tracked: ["a.txt"], untracked: [], untrackedCommitId: null });
    const section = await screen.findByRole("region", { name: "Stash details" });
    expect(within(section).queryByRole("button", { name: "Apply as unstaged" })).toBeNull();
    expect(within(section).queryByRole("checkbox")).toBeNull();
    cleanup();

    const staged = { ...stash, hasStagedChanges: true };
    const client = fakeClient({
      getStashFiles: vi.fn(async () => ({ tracked: ["a.txt"], untracked: [], untrackedCommitId: null })),
      getCommitDiff: vi.fn(async () => []),
      getBlame: async () => NO_BLAME,
    });
    renderCommit(client, "s0", { stashes: [staged], stashActions: actions });
    const view = await screen.findByRole("region", { name: "Stash details" });
    fireEvent.click(within(view).getByRole("button", { name: "Apply as unstaged" }));
    expect(actions.onApply).toHaveBeenCalledWith(0, false);
    fireEvent.click(within(view).getByRole("button", { name: "Pop as unstaged" }));
    expect(actions.onPop).toHaveBeenCalledWith(0, false);
  });

  it("disables Apply and Pop with the reason, keeping Drop", async () => {
    renderStash(
      { tracked: ["a.txt"], untracked: [], untrackedCommitId: null },
      stashActions({ blockers: { apply: "Unstage or commit staged changes first.", drop: null } }),
    );
    const section = await screen.findByRole("region", { name: "Stash details" });

    for (const name of ["Apply", "Pop"]) {
      expect(within(section).getByRole("button", { name })).toHaveAttribute("aria-disabled", "true");
      expect(describedByText(within(section).getByRole("button", { name }))).toBe("Unstage or commit staged changes first.");
    }
    expect(within(section).getByRole("button", { name: "Drop…" })).toBeEnabled();
    expect(within(section).getByRole("button", { name: "Drop…" })).not.toHaveAttribute("aria-disabled");
  });

  it("disables Drop… and its open confirmation, saying why, while an action is in progress (#521)", async () => {
    const reason = "Another action is in progress.";
    const client = fakeClient({
      getStashFiles: vi.fn(async () => ({ tracked: ["a.txt"], untracked: [], untrackedCommitId: null })),
      getCommitDiff: vi.fn(async () => []),
      getBlame: async () => NO_BLAME,
    });
    const actions = stashActions();
    const props = (current: StashActions) => ({
      repoPath: TEST_REPO_PATH,
      client,
      selectedRow: { commitId: "s0" },
      status: [],
      mergeMessage: null,
      rebaseProgress: null,
      ...noopHandlers,
      stashes: [stash],
      stashActions: current,
    });
    const { rerender } = render(<DiffPane {...props(actions)} />);
    const section = await screen.findByRole("region", { name: "Stash details" });
    fireEvent.click(within(section).getByRole("button", { name: "Drop…" }));

    rerender(<DiffPane {...props({ ...actions, blockers: { apply: null, drop: reason } })} />);
    const drop = within(section).getByRole("button", { name: "Drop…" });
    expect(drop).toHaveAttribute("aria-disabled", "true");
    expect(describedByText(drop)).toBe(reason);
    const dialog = screen.getByRole("dialog", { name: "Drop stash wip", hidden: true });
    expect(dialog).toHaveTextContent(reason);
    const confirm = within(dialog).getByRole("button", { name: "Drop stash", hidden: true });
    expect(confirm).toBeDisabled();
    fireEvent.click(confirm);
    expect(actions.onDrop).not.toHaveBeenCalled();
  });

  // #772: the confirmation's reason is tied to its button, and shown once.
  it("ties the open Drop confirmation's reason to its button (#772)", async () => {
    const reason = "Another action is in progress.";
    const client = fakeClient({
      getStashFiles: vi.fn(async () => ({ tracked: ["a.txt"], untracked: [], untrackedCommitId: null })),
      getCommitDiff: vi.fn(async () => []),
      getBlame: async () => NO_BLAME,
    });
    const actions = stashActions();
    const props = (current: StashActions) => ({
      repoPath: TEST_REPO_PATH,
      client,
      selectedRow: { commitId: "s0" },
      status: [],
      mergeMessage: null,
      rebaseProgress: null,
      ...noopHandlers,
      stashes: [stash],
      stashActions: current,
    });
    const { rerender } = render(<DiffPane {...props(actions)} />);
    const section = await screen.findByRole("region", { name: "Stash details" });
    fireEvent.click(within(section).getByRole("button", { name: "Drop…" }));
    rerender(<DiffPane {...props({ ...actions, blockers: { apply: null, drop: reason } })} />);
    const dialog = screen.getByRole("dialog", { name: "Drop stash wip", hidden: true });
    const confirm = within(dialog).getByRole("button", { name: "Drop stash", hidden: true });
    expect(describedByText(confirm)).toBe(reason);
    expect(within(dialog).getAllByText(reason)).toHaveLength(1);
  });

  it("shows a load failure with Retry", async () => {
    let fail = true;
    const client = fakeClient({
      getStashFiles: async () => {
        if (fail) throw new Error("No stash with id s0.");
        return { tracked: ["a.txt"], untracked: [], untrackedCommitId: null };
      },
      getCommitDiff: async () => [],
    });
    renderCommit(client, "s0", { stashes: [stash], stashActions: stashActions() });

    expect(await screen.findByText(/No stash with id s0\./)).toBeInTheDocument();
    fail = false;
    fireEvent.click(screen.getByRole("button", { name: /Retry/ }));
    expect(await screen.findByText("Changes (1)")).toBeInTheDocument();
  });
});

describe("DiffPane external tools", () => {
  function tools(overrides: Partial<ExternalToolsApi> = {}): ExternalToolsApi {
    return {
      openInEditor: vi.fn(),
      reveal: vi.fn(),
      openTerminal: vi.fn(),
      openRootFile: vi.fn(),
      openDiffTool: vi.fn(),
      openMergeTool: vi.fn(),
      mergeToolRunning: new Set(),
      mergeToolResults: new Map(),
      dismissMergeToolResult: vi.fn(),
      error: null,
      dismissError: vi.fn(),
      ...overrides,
    };
  }
  const pick = (path: string, label: string) => {
    fireEvent.click(screen.getByRole("button", { name: `Actions for ${path}` }));
    fireEvent.click(screen.getByRole("menuitem", { name: label }));
  };
  const conflictClient = () => fakeClient({ getConflictHunks: async () => [] });

  it("opens a modified file in the editor at its first hunk line and in the diff tool", async () => {
    const hunks: DiffHunk[] = [
      { oldStart: 12, oldLines: 1, newStart: 14, newLines: 1, lines: [{ origin: "Add", content: "x" }] },
    ];
    const externalTools = tools();
    renderUncommitted(fakeClient({ getWorkingDiff: async () => hunks }), [{ path: "a.ts", oldPath: null, staged: false, kind: "Modified" }], {
      externalTools,
    });
    await screen.findByText(/^x$/);

    pick("a.ts", "Open in editor");
    expect(externalTools.openInEditor).toHaveBeenCalledWith("a.ts", 14);
    pick("a.ts", "Reveal in file manager");
    expect(externalTools.reveal).toHaveBeenCalledWith("a.ts");
    pick("a.ts", "Open in diff tool");
    expect(externalTools.openDiffTool).toHaveBeenCalledWith("a.ts", { kind: "Unstaged" });
  });

  it("opens at no particular line when the first hunk starts at line 0 (the file was emptied)", async () => {
    const hunks: DiffHunk[] = [
      { oldStart: 1, oldLines: 1, newStart: 0, newLines: 0, lines: [{ origin: "Remove", content: "gone" }] },
    ];
    const externalTools = tools();
    renderUncommitted(fakeClient({ getWorkingDiff: async () => hunks }), [{ path: "a.ts", oldPath: null, staged: false, kind: "Modified" }], {
      externalTools,
    });
    await screen.findByText(/^gone$/);
    pick("a.ts", "Open in editor");
    expect(externalTools.openInEditor).toHaveBeenCalledWith("a.ts", null);
  });

  it("a staged entry opens the staged diff", () => {
    const externalTools = tools();
    renderUncommitted(fakeClient({}), [{ path: "a.ts", oldPath: null, staged: true, kind: "Modified" }], { externalTools });
    pick("a.ts", "Open in diff tool");
    expect(externalTools.openDiffTool).toHaveBeenCalledWith("a.ts", { kind: "Staged", oldPath: null });
  });

  it("a staged rename opens the diff tool against its old path", () => {
    const externalTools = tools();
    renderUncommitted(fakeClient({}), [{ path: "b.ts", oldPath: "a.ts", staged: true, kind: "Renamed" }], { externalTools });
    pick("b.ts", "Open in diff tool");
    expect(externalTools.openDiffTool).toHaveBeenCalledWith("b.ts", { kind: "Staged", oldPath: "a.ts" });
  });

  it("a conflicted entry has a menu with the merge tool, disabled while it runs", () => {
    const externalTools = tools();
    const { unmount } = renderUncommitted(conflictClient(), [{ path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" }], {
      externalTools,
    });
    pick("c.txt", "Open in merge tool");
    expect(externalTools.openMergeTool).toHaveBeenCalledWith("c.txt");
    unmount();

    renderUncommitted(conflictClient(), [{ path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" }], {
      externalTools: tools({ mergeToolRunning: new Set(["c.txt"]) }),
    });
    fireEvent.click(screen.getByRole("button", { name: "Actions for c.txt" }));
    expect(screen.getByRole("menuitem", { name: "Open in merge tool" })).toHaveAttribute("aria-disabled", "true");
  });

  it("a stash's file rows open in the editor and the diff tool, each against its own commit (#129)", async () => {
    const externalTools = tools();
    const stash = { index: 0, message: "On main: wip", commitId: "s0", branch: "main", timestamp: 1700000000, fileCount: 2, hasStagedChanges: false };
    const client = fakeClient({
      getStashFiles: vi.fn(async () => ({ tracked: ["a.txt"], untracked: ["new.txt"], untrackedCommitId: "u1" })),
      getCommitDiff: vi.fn(async () => []),
      getBlame: async () => NO_BLAME,
    });
    renderCommit(client, "s0", {
      stashes: [stash],
      stashActions: { onApply: vi.fn(), onPop: vi.fn(), onDrop: vi.fn(), blockers: { apply: null, drop: null } },
      externalTools,
    });
    await screen.findByText("Changes (1)");

    pick("a.txt", "Open in editor");
    expect(externalTools.openInEditor).toHaveBeenCalledWith("a.txt", null);
    pick("a.txt", "Reveal in file manager");
    expect(externalTools.reveal).toHaveBeenCalledWith("a.txt");
    pick("a.txt", "Open in diff tool");
    expect(externalTools.openDiffTool).toHaveBeenCalledWith("a.txt", { kind: "Commit", commitId: "s0", oldPath: null });
    pick("new.txt", "Open in diff tool");
    expect(externalTools.openDiffTool).toHaveBeenCalledWith("new.txt", { kind: "Commit", commitId: "u1", oldPath: null });
  });

  it("shows the merge tool result and marks the file resolved", async () => {
    const externalTools = tools({ mergeToolResults: new Map([["c.txt", "Resolved"]]) });
    const onMarkResolved = vi.fn(async () => "Resolved" as const);
    renderUncommitted(conflictClient(), [{ path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" }], {
      externalTools,
      onMarkResolved,
    });

    expect(screen.getByRole("status")).toHaveTextContent("The merge tool finished.");
    fireEvent.click(within(screen.getByRole("status")).getByRole("button", { name: "Mark resolved" }));
    await waitFor(() => expect(externalTools.dismissMergeToolResult).toHaveBeenCalledWith("c.txt"));
    expect(onMarkResolved).toHaveBeenCalledWith("c.txt", false);
  });

  it("asks before marking a file with conflict markers resolved", async () => {
    const externalTools = tools({ mergeToolResults: new Map([["c.txt", "Resolved"]]) });
    const onMarkResolved = vi
      .fn<(path: string, force: boolean) => Promise<"Resolved" | "MarkersRemain" | null>>()
      .mockResolvedValueOnce("MarkersRemain")
      .mockResolvedValueOnce("Resolved");
    renderUncommitted(conflictClient(), [{ path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" }], {
      externalTools,
      onMarkResolved,
    });

    fireEvent.click(within(screen.getByRole("status")).getByRole("button", { name: "Mark resolved" }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Conflict markers remain in c.txt. Mark it resolved anyway?");
    fireEvent.click(within(dialog).getByRole("button", { name: "Mark resolved" }));
    await waitFor(() => expect(onMarkResolved).toHaveBeenLastCalledWith("c.txt", true));
    await waitFor(() => expect(externalTools.dismissMergeToolResult).toHaveBeenCalledWith("c.txt"));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("an unresolved merge tool result still offers Mark resolved, guarded by the markers check", async () => {
    const externalTools = tools({ mergeToolResults: new Map([["c.txt", "Unresolved"]]) });
    const onMarkResolved = vi.fn(async () => "MarkersRemain" as const);
    renderUncommitted(conflictClient(), [{ path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" }], {
      externalTools,
      onMarkResolved,
    });

    const notice = screen.getByRole("status");
    expect(notice).toHaveTextContent("The merge tool closed without resolving the conflict.");
    fireEvent.click(within(notice).getByRole("button", { name: "Mark resolved" }));
    expect(onMarkResolved).toHaveBeenCalledWith("c.txt", false);
    expect(await screen.findByText("Conflict markers remain in c.txt. Mark it resolved anyway?")).toBeInTheDocument();
    fireEvent.click(within(notice).getByRole("button", { name: "Dismiss" }));
    expect(externalTools.dismissMergeToolResult).toHaveBeenCalledWith("c.txt");
  });

  it("the conflict pane's whole-file buttons and Mark resolved go through the section", async () => {
    const onMarkResolved = vi
      .fn<(path: string, force: boolean) => Promise<"Resolved" | "MarkersRemain" | null>>()
      .mockResolvedValueOnce("MarkersRemain")
      .mockResolvedValueOnce("Resolved");
    const onResolveWholeFile = vi.fn();
    renderUncommitted(conflictClient(), [{ path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" }], {
      onMarkResolved,
      onResolveWholeFile,
    });

    const header = await screen.findByRole("group", { name: "Whole file" });
    await waitFor(() => expect(within(header).getByRole("button", { name: "Use theirs (whole file)" })).toBeEnabled());
    fireEvent.click(within(header).getByRole("button", { name: "Use theirs (whole file)" }));
    expect(onResolveWholeFile).toHaveBeenCalledWith("c.txt", "Theirs");

    fireEvent.click(within(header).getByRole("button", { name: "Mark resolved" }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Conflict markers remain in c.txt. Mark it resolved anyway?");
    fireEvent.click(within(dialog).getByRole("button", { name: "Mark resolved" }));
    await waitFor(() => expect(onMarkResolved).toHaveBeenLastCalledWith("c.txt", true));
  });

  it("commit file sections have an actions menu with a commit diff source", async () => {
    const externalTools = tools();
    renderCommit(fakeClient({ getCommitFiles: async () => commitFiles("b.ts"), getCommitDiff: async () => [] }), "abc123", {
      externalTools,
    });
    await screen.findByText("b.ts");

    pick("b.ts", "Open in diff tool");
    expect(externalTools.openDiffTool).toHaveBeenCalledWith("b.ts", { kind: "Commit", commitId: "abc123", oldPath: null });
    pick("b.ts", "Open in editor");
    expect(externalTools.openInEditor).toHaveBeenCalledWith("b.ts", null);

    fireEvent.contextMenu(screen.getByText("b.ts"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Reveal in file manager" }));
    expect(externalTools.reveal).toHaveBeenCalledWith("b.ts");
  });

  it("without externalTools the menus stay as before", async () => {
    renderUncommitted(conflictClient(), [{ path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" }]);
    expect(screen.queryByRole("button", { name: "Actions for c.txt" })).toBeNull();
    cleanup();
    renderCommit(fakeClient({ getCommitFiles: async () => commitFiles("b.ts"), getCommitDiff: async () => [] }), "abc123");
    await screen.findByText("b.ts");
    expect(screen.queryByRole("button", { name: "Actions for b.ts" })).toBeNull();
  });
});

describe("DiffPane image preview", () => {
  const pngSide = (base64: string) => ({ kind: "Loaded" as const, size: 3, base64, mime: "image/png" });
  const svgSide = { kind: "Loaded" as const, size: 8, base64: "PHN2Zy8+", mime: "image/svg+xml" };

  it("previews an unstaged image instead of fetching hunks", async () => {
    const getFileSides = vi.fn(async () => ({ old: pngSide("Zm9v"), new: pngSide("YmFy") }));
    const getWorkingDiff = vi.fn(async () => []);
    renderUncommitted(fakeClient({ getFileSides, getWorkingDiff }), [{ path: "logo.png", oldPath: null, staged: false, kind: "Modified" }]);

    expect(await screen.findByRole("img", { name: "After: logo.png" })).toHaveAttribute("src", "data:image/png;base64,YmFy");
    expect(getFileSides).toHaveBeenCalledWith(TEST_REPO_PATH, "logo.png", { kind: "Unstaged" });
    expect(getWorkingDiff).not.toHaveBeenCalled();
    expect(screen.queryByRole("button", { name: "Show text diff" })).toBeNull();
  });

  it("previews a staged image against HEAD", async () => {
    const getFileSides = vi.fn(async () => ({ old: { kind: "Missing" as const }, new: pngSide("YmFy") }));
    renderUncommitted(fakeClient({ getFileSides, getWorkingDiff: vi.fn(async () => []) }), [
      { path: "logo.png", oldPath: null, staged: true, kind: "New" },
    ]);
    expect(await screen.findByText("Added")).toBeInTheDocument();
    expect(getFileSides).toHaveBeenCalledWith(TEST_REPO_PATH, "logo.png", { kind: "Staged", oldPath: null });
  });

  it("previews a staged rename of an image old against new and names the old path", async () => {
    const getFileSides = vi.fn(async () => ({ old: pngSide("YmFy"), new: pngSide("YmFy") }));
    renderUncommitted(fakeClient({ getFileSides, getWorkingDiff: vi.fn(async () => []) }), [
      { path: "new.png", oldPath: "old.png", staged: true, kind: "Renamed" },
    ]);
    expect(await screen.findByText("Renamed from old.png")).toBeInTheDocument();
    await waitFor(() =>
      expect(getFileSides).toHaveBeenCalledWith(TEST_REPO_PATH, "new.png", { kind: "Staged", oldPath: "old.png" }),
    );
  });

  it("diffs a staged rename of a text file against its old path", async () => {
    const getWorkingDiff = vi.fn(async (): Promise<DiffHunk[]> => []);
    renderUncommitted(fakeClient({ getWorkingDiff }), [
      { path: "new.txt", oldPath: "old.txt", staged: true, kind: "Renamed" },
    ]);
    expect(await screen.findByText("Renamed from old.txt")).toBeInTheDocument();
    await waitFor(() =>
      expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "new.txt", true, expect.anything(), "old.txt"),
    );
  });

  it("asks for the plain working diff when the entry has no old path", async () => {
    const getWorkingDiff = vi.fn(async (): Promise<DiffHunk[]> => []);
    renderUncommitted(fakeClient({ getWorkingDiff }), [{ path: "a.txt", oldPath: null, staged: false, kind: "Modified" }]);
    await waitFor(() =>
      expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "a.txt", false, expect.anything()),
    );
  });

  it("lets an SVG switch between the image and its text diff", async () => {
    const getFileSides = vi.fn(async () => ({ old: { kind: "Missing" as const }, new: svgSide }));
    const getWorkingDiff = vi.fn(async (): Promise<DiffHunk[]> => [
      { oldStart: 0, oldLines: 0, newStart: 1, newLines: 1, lines: [{ origin: "Add", content: "<svg/>" }] },
    ]);
    renderUncommitted(fakeClient({ getFileSides, getWorkingDiff }), [{ path: "icon.svg", oldPath: null, staged: false, kind: "New" }]);

    expect(await screen.findByRole("img", { name: "After: icon.svg" })).toBeInTheDocument();
    expect(getWorkingDiff).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Show text diff" }));
    await waitFor(() => expect(getWorkingDiff).toHaveBeenCalledWith(TEST_REPO_PATH, "icon.svg", false, DEFAULT_DIFF_OPTIONS));
    expect(await screen.findByText("<svg/>")).toBeInTheDocument();
    expect(screen.queryByRole("img")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show image" }));
    expect(await screen.findByRole("img", { name: "After: icon.svg" })).toBeInTheDocument();
  });

  it("sends a conflicted image to the conflict pane, not the preview", async () => {
    const getFileSides = vi.fn();
    renderUncommitted(
      fakeClient({ getFileSides, getConflictHunks: vi.fn(async () => []), getWorkingDiff: vi.fn(async () => []) }),
      [{ path: "logo.png", oldPath: null, staged: false, kind: "Conflicted" }],
    );
    await screen.findByRole("region", { name: "Changes in logo.png (unstaged)" });
    expect(getFileSides).not.toHaveBeenCalled();
  });

  it("previews a committed image with the commit and its rename", async () => {
    const getFileSides = vi.fn(async () => ({ old: pngSide("Zm9v"), new: pngSide("YmFy") }));
    const getCommitDiff = vi.fn(async () => []);
    renderCommit(
      fakeClient({
        getFileSides,
        getCommitDiff,
        getCommitFiles: vi.fn(async () => commitFiles("logo.png")),
        getCommitMessage: async () => "m",
        getCommitSignature: async () => ({ status: "unsigned", format: null, signer: null, key: null, detail: null }),
      }),
      "abc123",
    );
    expect(await screen.findByRole("img", { name: "Before: logo.png" })).toBeInTheDocument();
    expect(getFileSides).toHaveBeenCalledWith(TEST_REPO_PATH, "logo.png", { kind: "Commit", commitId: "abc123", oldPath: null });
    expect(getCommitDiff).not.toHaveBeenCalled();
  });

  it("previews an image in a stash, against the stash's base", async () => {
    const getFileSides = vi.fn(async () => ({ old: pngSide("Zm9v"), new: pngSide("YmFy") }));
    renderCommit(
      fakeClient({
        getFileSides,
        getStashFiles: vi.fn(async () => ({ tracked: ["logo.png"], untracked: [], untrackedCommitId: null })),
        getCommitDiff: vi.fn(async () => []),
        getBlame: async () => NO_BLAME,
      }),
      "s0",
      {
        stashes: [{ index: 0, message: "On main: wip", commitId: "s0", branch: "main", timestamp: 1700000000, fileCount: 1, hasStagedChanges: false }],
        stashActions: {
          onApply: vi.fn(),
          onPop: vi.fn(),
          onDrop: vi.fn(),
          blockers: { apply: null, drop: null },
        },
      },
    );
    expect(await screen.findByRole("img", { name: "After: logo.png" })).toBeInTheDocument();
    expect(getFileSides).toHaveBeenCalledWith(TEST_REPO_PATH, "logo.png", { kind: "Commit", commitId: "s0", oldPath: null });
  });
});

describe("DiffPane commit message settings", () => {
  it("hands the Preferences counter limit and ruler to the commit box", () => {
    rtlRender(
      <CommitMessageSettingsContext.Provider
        value={{ settings: { summaryLimit: 60, bodyRulers: [80], showRuler: true, spellCheck: true }, update: vi.fn(), error: null, dismissError: vi.fn() }}
      >
        <DiffPane
          repoPath={TEST_REPO_PATH}
          client={fakeClient({})}
          selectedRow="uncommitted"
          status={[]}
          mergeMessage={null}
          rebaseProgress={null}
          {...noopHandlers}
        />
      </CommitMessageSettingsContext.Provider>,
    );
    fireEvent.focus(screen.getByLabelText("Commit message"));
    expect(screen.getByLabelText("Summary length")).toHaveTextContent("Summary 0/60");
    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveAttribute("data-ruler-columns", "80");
  });
});

describe("DiffPane co-authors and amend author", () => {
  const headInfo = { headId: "h1", detachedAt: null, headPushed: false, operation: null, operationLeftover: false, squashMessage: null, commitHooks: [], sequence: null, rebase: null, bisect: null, terminalSequence: null, terminalRebase: null };
  const head = {
    id: "h1",
    shortId: "h1",
    summary: "head",
    authorName: "Me",
    authorEmail: "me@x.org",
    timestamp: 0,
    parentIds: [],
    branchRefs: [],
    remoteBranchRefs: [],
  };

  it("prefills the amend Author from the graph and amends with the options", async () => {
    const onAmendCommit = vi.fn(async () => true);
    renderUncommitted(fakeClient({ getCommitMessage: async () => "head message" }), [], {
      amendMode: true,
      headInfo,
      commits: [head],
      onAmendCommit,
    });
    const author = await screen.findByRole("textbox", { name: "Author" });
    expect(author).toHaveValue("Me <me@x.org>");
    await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("head message"));
    fireEvent.click(screen.getByRole("button", { name: "Amend" }));
    expect(onAmendCommit).toHaveBeenCalledWith("head message", { author: null, trailers: [] });
  });

  it("prefills the amend Author from the graph while a file history is shown (#464)", async () => {
    // In file-history mode `commits` holds the file's history, which doesn't include HEAD here;
    // `branchCommits` is the graph's.
    const older = { ...head, id: "f1", shortId: "f1", summary: "touches g.txt", authorName: "Other", authorEmail: "o@x.org" };
    renderUncommitted(fakeClient({ getCommitMessage: async () => "head message" }), [], {
      amendMode: true,
      headInfo,
      commits: [older],
      branchCommits: [head, older],
      fileHistoryFocus: { path: "g.txt", oldPath: null },
    });
    expect(await screen.findByRole("textbox", { name: "Author" })).toHaveValue("Me <me@x.org>");
  });

  it("leaves the Author empty when HEAD is not in the graph", async () => {
    renderUncommitted(fakeClient({ getCommitMessage: async () => "head message" }), [], {
      amendMode: true,
      headInfo,
      commits: [],
    });
    expect(await screen.findByRole("textbox", { name: "Author" })).toHaveValue("");
  });

  it("offers the repository's recent authors and commits them as trailers", async () => {
    const listRecentAuthors = vi.fn(async () => [{ name: "Ada", email: "ada@x.org" }]);
    const onCommit = vi.fn(async () => true);
    renderUncommitted(fakeClient({ listRecentAuthors }), [{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" }], {
      onCommit,
    });
    fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: "Fix" } });
    chooseCommitMenuItem("Add co-author…");
    fireEvent.click(await screen.findByRole("option", { name: "Ada <ada@x.org>" }));
    fireEvent.click(screen.getByRole("button", { name: "Commit 1 file" }));
    expect(listRecentAuthors).toHaveBeenCalledWith(TEST_REPO_PATH);
    expect(onCommit).toHaveBeenCalledWith("Fix", [{ key: "Co-authored-by", value: "Ada <ada@x.org>" }]);
  });
});

describe("DiffPane multi-select (#449)", () => {
  const files: StatusEntry[] = [
    { path: "a.txt", oldPath: null, staged: false, kind: "Modified" },
    { path: "b.txt", oldPath: null, staged: false, kind: "New" },
    { path: "c.txt", oldPath: null, staged: false, kind: "Modified" },
    { path: "d.txt", oldPath: null, staged: false, kind: "Conflicted" },
    { path: "s1.txt", oldPath: null, staged: true, kind: "Modified" },
    { path: "s2.txt", oldPath: null, staged: true, kind: "New" },
  ];
  const client = () => fakeClient({ getWorkingDiff: async () => [], getConflictHunks: async () => [] });
  // A file's row label (`path (Kind)`, #639), unique per group; the first match is the unstaged row.
  const header = (path: string) =>
    screen.getAllByText(
      (_, element) =>
        element?.tagName === "SPAN" &&
        element.closest('[role="option"]') !== null &&
        (element.textContent ?? "").startsWith(`${path} (`),
    )[0];
  const row = (path: string) => header(path).closest('[role="option"]');
  const selectionBar = (name = "Selected unstaged files") => screen.getByRole("group", { name });

  it("marks both lists multi-selectable and Ctrl/Cmd+click adds and removes files", () => {
    renderUncommitted(client(), files);
    for (const list of screen.getAllByRole("listbox")) expect(list).toHaveAttribute("aria-multiselectable", "true");

    fireEvent.click(header("a.txt"));
    fireEvent.click(header("c.txt"), { ctrlKey: true });

    expect(row("a.txt")).toHaveAttribute("aria-selected", "true");
    expect(row("b.txt")).toHaveAttribute("aria-selected", "false");
    expect(row("c.txt")).toHaveAttribute("aria-selected", "true");
    // The last clicked file is the current one (its diff is the one scrolled to).
    expect(row("c.txt")).toHaveClass(styles.current);
    expect(row("a.txt")).not.toHaveClass(styles.current);
    expect(within(selectionBar()).getByText("2 selected")).toBeInTheDocument();
    expect(screen.getByTestId("file-selection-announcement")).toHaveTextContent("2 files selected in Changes");

    fireEvent.click(header("c.txt"), { metaKey: true });
    expect(row("c.txt")).toHaveAttribute("aria-selected", "false");
    expect(row("a.txt")).toHaveClass(styles.current);
    expect(screen.queryByRole("group", { name: "Selected unstaged files" })).toBeNull();
    expect(screen.getByTestId("file-selection-announcement")).toHaveTextContent("a.txt selected");
  });

  it("Shift+click selects the range from the anchor", () => {
    renderUncommitted(client(), files);
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("c.txt"), { shiftKey: true });

    for (const path of ["a.txt", "b.txt", "c.txt"]) expect(row(path)).toHaveAttribute("aria-selected", "true");
    expect(row("d.txt")).toHaveAttribute("aria-selected", "false");
  });

  it("keeps a selection to one group: clicking the other group starts a new one", () => {
    renderUncommitted(client(), files);
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("b.txt"), { ctrlKey: true });
    fireEvent.click(header("s1.txt"), { ctrlKey: true });

    expect(row("a.txt")).toHaveAttribute("aria-selected", "false");
    expect(row("b.txt")).toHaveAttribute("aria-selected", "false");
    expect(row("s1.txt")).toHaveAttribute("aria-selected", "true");
  });

  it("Shift+arrows extend, Ctrl/Cmd+A selects the group and Escape keeps only the current file", () => {
    renderUncommitted(client(), files);
    const list = screen.getByRole("listbox", { name: "Unstaged changes" });
    // d.txt, the conflict, heads Changes (#665); start from a.txt, the file after it.
    fireEvent.click(header("a.txt"));
    fireEvent.keyDown(list, { key: "ArrowDown", shiftKey: true });
    fireEvent.keyDown(list, { key: "ArrowDown", shiftKey: true });

    for (const path of ["a.txt", "b.txt", "c.txt"]) expect(row(path)).toHaveAttribute("aria-selected", "true");
    expect(row("c.txt")).toHaveClass(styles.current);

    fireEvent.keyDown(list, { key: "ArrowUp", shiftKey: true });
    expect(row("c.txt")).toHaveAttribute("aria-selected", "false");
    expect(row("b.txt")).toHaveClass(styles.current);

    fireEvent.keyDown(list, { key: "a", ctrlKey: true });
    for (const path of ["a.txt", "b.txt", "c.txt", "d.txt"]) expect(row(path)).toHaveAttribute("aria-selected", "true");
    expect(row("s1.txt")).toHaveAttribute("aria-selected", "false");

    fireEvent.keyDown(list, { key: "Escape" });
    expect(row("b.txt")).toHaveAttribute("aria-selected", "true");
    expect(row("a.txt")).toHaveAttribute("aria-selected", "false");

    // A plain arrow moves the current file and drops the rest of the selection.
    fireEvent.keyDown(list, { key: "a", metaKey: true });
    fireEvent.keyDown(list, { key: "ArrowDown" });
    expect(row("c.txt")).toHaveAttribute("aria-selected", "true");
    expect(row("a.txt")).toHaveAttribute("aria-selected", "false");
  });

  it("stages the selection without its conflicted files, from the bar and with 's'", () => {
    const onStageAllFiles = vi.fn();
    const onStageFile = vi.fn();
    renderUncommitted(client(), files, { onStageAllFiles, onStageFile });
    const list = screen.getByRole("listbox", { name: "Unstaged changes" });
    fireEvent.keyDown(list, { key: "a", ctrlKey: true });

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Stage 3 files" }));
    expect(onStageAllFiles).toHaveBeenLastCalledWith(["a.txt", "b.txt", "c.txt"]);
    // The selection is used up.
    expect(screen.queryByRole("group", { name: "Selected unstaged files" })).toBeNull();

    fireEvent.keyDown(list, { key: "a", ctrlKey: true });
    fireEvent.keyDown(list, { key: "s" });
    expect(onStageAllFiles).toHaveBeenCalledTimes(2);
    expect(onStageFile).not.toHaveBeenCalled();
  });

  it("unstages a staged selection", () => {
    const onUnstageAllFiles = vi.fn();
    renderUncommitted(client(), files, { onUnstageAllFiles });
    fireEvent.click(header("s1.txt"));
    fireEvent.click(header("s2.txt"), { shiftKey: true });

    fireEvent.click(within(selectionBar("Selected staged files")).getByRole("button", { name: "Unstage 2 files" }));

    expect(onUnstageAllFiles).toHaveBeenCalledWith(["s1.txt", "s2.txt"]);
  });

  it("discards the selection after one confirmation, as one call", () => {
    const onDiscardFiles = vi.fn();
    const onDiscardAllUnstaged = vi.fn();
    renderUncommitted(client(), files, { onDiscardFiles, onDiscardAllUnstaged });
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("b.txt"), { ctrlKey: true });

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Discard 2 files…" }));
    expect(onDiscardFiles).not.toHaveBeenCalled();
    const dialog = screen.getByRole("dialog", { name: "Discard selected changes" });
    expect(dialog).toHaveTextContent("Discard changes to 2 files (1 untracked will be deleted)? Undo can bring them back.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Discard 2 files" }));

    expect(onDiscardFiles).toHaveBeenCalledWith(["a.txt", "b.txt"]);
    expect(onDiscardAllUnstaged).not.toHaveBeenCalled();
  });

  it("ignores only the selection's untracked files", () => {
    const onIgnorePaths = vi.fn();
    renderUncommitted(client(), files, { onIgnorePaths });
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("b.txt"), { ctrlKey: true });

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Ignore 1 untracked file" }));

    expect(onIgnorePaths).toHaveBeenCalledWith(["/b.txt"]);
  });

  it("escapes glob characters in the selection's ignore patterns (#1168)", () => {
    const onIgnorePaths = vi.fn();
    const named: StatusEntry[] = [
      { path: "pages/[id].tsx", oldPath: null, staged: false, kind: "New" },
      { path: "pages/i.tsx", oldPath: null, staged: false, kind: "New" },
    ];
    renderUncommitted(client(), named, { onIgnorePaths });
    fireEvent.click(header("pages/[id].tsx"));
    fireEvent.click(header("pages/i.tsx"), { ctrlKey: true });

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Ignore 2 untracked files" }));

    expect(onIgnorePaths).toHaveBeenCalledWith(["/pages/\\[id].tsx", "/pages/i.tsx"]);
  });

  it("stashes the selection through the stash dialog, unless stashing is blocked", () => {
    const onOpenStashDialog = vi.fn();
    const { unmount } = renderUncommitted(client(), files, { onOpenStashDialog });
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("c.txt"), { shiftKey: true });

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Stash 3 files…" }));
    expect(onOpenStashDialog).toHaveBeenCalledWith(["a.txt", "b.txt", "c.txt"]);
    unmount();

    renderUncommitted(client(), files, { onOpenStashDialog, rebaseProgress: { currentStep: 1, totalSteps: 2 } });
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("b.txt"), { ctrlKey: true });
    const stash = within(selectionBar()).getByRole("button", { name: "Stash 2 files…" });
    expect(stash).toBeDisabled();
    expect(stash).toHaveAttribute("title", "A rebase is in progress.");
  });

  it("copies the unstaged selection's diff (#1321)", () => {
    const patchActions = { blockedReason: null, onApplyCommitChange: vi.fn(), onSavePatch: vi.fn(), onCopyPatch: vi.fn() };
    renderUncommitted(client(), files, { patchActions });
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("b.txt"), { ctrlKey: true });

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Copy diff" }));

    expect(patchActions.onCopyPatch).toHaveBeenCalledWith({ kind: "Unstaged", paths: ["a.txt", "b.txt"] });
  });

  it("disables the selection's actions while another action is running", () => {
    const onStageAllFiles = vi.fn();
    renderUncommitted(client(), files, { onStageAllFiles, selectionBusyReason: "Another action is in progress." });
    const list = screen.getByRole("listbox", { name: "Unstaged changes" });
    fireEvent.keyDown(list, { key: "a", ctrlKey: true });

    const stage = within(selectionBar()).getByRole("button", { name: "Stage 3 files" });
    expect(stage).toBeDisabled();
    expect(stage).toHaveAttribute("title", "Another action is in progress.");
    expect(within(selectionBar()).getByRole("button", { name: "Discard 3 files…" })).toBeDisabled();
    fireEvent.keyDown(list, { key: "s" });
    expect(onStageAllFiles).not.toHaveBeenCalled();
  });

  it("a selected row's menu offers the selection's actions", () => {
    const onStageAllFiles = vi.fn();
    renderUncommitted(client(), files, { onStageAllFiles });
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("b.txt"), { ctrlKey: true });

    fireEvent.click(screen.getByRole("button", { name: "Actions for b.txt" }));
    const menu = screen.getByRole("menu");
    expect(within(menu).queryByRole("menuitem", { name: "Discard changes…" })).toBeNull();
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Stage 2 files" }));

    expect(onStageAllFiles).toHaveBeenCalledWith(["a.txt", "b.txt"]);
  });

  it("modifier clicks inside a file's diff don't change the file selection", async () => {
    renderUncommitted(client(), files);
    fireEvent.click(header("a.txt"));
    fireEvent.click(header("b.txt"), { ctrlKey: true });
    // The diff is in the viewer, outside the list (#639): its clicks select lines, never files.
    const body = (await screen.findByRole("region", { name: /^Changes in b\.txt/ })).querySelector("[data-file-body]") as HTMLElement;

    fireEvent.click(body, { shiftKey: true });
    fireEvent.click(body, { ctrlKey: true });

    expect(row("a.txt")).toHaveAttribute("aria-selected", "true");
    expect(row("b.txt")).toHaveAttribute("aria-selected", "true");
    expect(row("b.txt")).toHaveClass(styles.current);
  });

  it("reports a selection of two or more files, without conflicted ones", async () => {
    const onSelectionChange = vi.fn();
    renderUncommitted(client(), files, { onSelectionChange });
    fireEvent.click(header("c.txt"));
    await waitFor(() => expect(onSelectionChange).toHaveBeenLastCalledWith(null));

    // The conflict d.txt heads Changes (#665): the range from c.txt up to it holds a, b and c.
    fireEvent.click(header("d.txt"), { shiftKey: true });
    fireEvent.click(header("a.txt"), { ctrlKey: true });

    await waitFor(() => expect(onSelectionChange).toHaveBeenLastCalledWith({ staged: false, paths: ["b.txt", "c.txt"] }));
  });
});

describe("commit dock height (#1003)", () => {
  it("never takes more than half the column's height, scrolling its own content beyond that", () => {
    const dock = rulesOf(diffPaneCss).filter(({ selector }) => subjectOf(selector) === ".commitDock");
    expect(cascadedValue(dock, "max-height")).toBe("50vh");
    expect(cascadedValue(dock, "overflow-y")).toBe("auto");
  });
});

// #1276: the commit dock reads `commit.template` and hands it to the commit box.
describe("DiffPane commit template", () => {
  it("starts the commit box with the repository's commit template", async () => {
    const getCommitTemplate = vi.fn(async () => "Ticket:");
    renderUncommitted(fakeClient({ getCommitTemplate }), [{ path: "a.txt", oldPath: null, staged: true, kind: "Modified" }]);

    await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("Ticket:"));
    expect(getCommitTemplate).toHaveBeenCalledWith(TEST_REPO_PATH);
    expect(screen.getByRole("button", { name: "Commit 1 file" })).toBeDisabled();
  });

  it("leaves the box empty without a template or when it can't be read", async () => {
    const getCommitTemplate = vi.fn(async () => {
      throw new Error("unreadable");
    });
    renderUncommitted(fakeClient({ getCommitTemplate }), []);
    await waitFor(() => expect(getCommitTemplate).toHaveBeenCalled());
    expect(screen.getByLabelText("Commit message")).toHaveValue("");
  });
});
