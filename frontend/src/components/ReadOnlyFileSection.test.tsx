import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { DEFAULT_DIFF_SETTINGS, RepoError, WHOLE_FILE_CONTEXT_LINES, type DiffOptions, type DiffSource } from "../ipc/RepoClient";
import { DiffSettingsContext } from "../state/useDiffSettings";
import type { ExternalToolsApi } from "../state/useExternalTools";
import { ReadOnlyFileSection } from "./ReadOnlyFileSection";
import { DiffOptionsToolbar } from "./DiffOptionsToolbar";
import { DiffViewOptionsProvider } from "../state/DiffViewOptionsProvider";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { blameOf, NO_BLAME } from "../test/blame";
import { UserCommandsContext } from "../state/userCommandsContext";
import { ForgeLinksContext, type ForgeLinks } from "../state/forgeLinksContext";
import { chooseViewOption, viewOptionState } from "../test/viewMenu";

function renderSection(overrides: Partial<Parameters<typeof ReadOnlyFileSection>[0]> = {}) {
  const props: Parameters<typeof ReadOnlyFileSection>[0] = {
    repoPath: "/repo",
    client: fakeRepoClient({ getBlame: vi.fn(async () => NO_BLAME) }),
    path: "a.txt",
    diffKey: "k1",
    fetchDiff: vi.fn(async () => []),
    blameAt: "abc",
    collapsed: false,
    onToggleCollapse: vi.fn(),
    onSelectRow: vi.fn(),
    ...overrides,
  };
  return { ...render(<ReadOnlyFileSection {...props} />), props };
}

describe("ReadOnlyFileSection", () => {
  it("fetches through fetchDiff with the diff settings and refetches when diffKey changes", async () => {
    const { props, rerender } = renderSection();
    await waitFor(() => expect(props.fetchDiff).toHaveBeenCalledWith({ ignoreWhitespace: false, contextLines: 3, algorithm: "Default" }));

    rerender(<ReadOnlyFileSection {...props} diffKey="k2" />);
    await waitFor(() => expect(props.fetchDiff).toHaveBeenCalledTimes(2));
  });

  it("Show whole file refetches the commit or compare diff with whole-file context", async () => {
    const hunk = { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ origin: "Add" as const, content: "x\n" }] };
    const fetchDiff = vi.fn(async () => [hunk]);
    // The toggle is the pane's toolbar's (#640); the section reads it.
    render(
      <DiffViewOptionsProvider>
        <DiffOptionsToolbar />
        <ReadOnlyFileSection
          repoPath="/repo"
          client={fakeRepoClient({ getBlame: vi.fn(async () => NO_BLAME) })}
          path="a.txt"
          diffKey="k1"
          fetchDiff={fetchDiff}
          blameAt="abc"
          collapsed={false}
          onToggleCollapse={vi.fn()}
          onSelectRow={vi.fn()}
        />
      </DiffViewOptionsProvider>,
    );
    const props = { fetchDiff };
    await screen.findByRole("button", { name: "View diff options" });
    chooseViewOption("Show whole file");
    await waitFor(() =>
      expect(props.fetchDiff).toHaveBeenLastCalledWith({
        ignoreWhitespace: false,
        contextLines: WHOLE_FILE_CONTEXT_LINES,
        algorithm: "Default",
      }),
    );
    expect(viewOptionState("Show whole file")).toBe("true");
    localStorage.clear();
  });

  it("a commit's hunk header reverts or applies that hunk with the context it was shown with (#448)", async () => {
    const hunk = { oldStart: 4, oldLines: 1, newStart: 5, newLines: 1, lines: [{ origin: "Add" as const, content: "x\n" }] };
    const patch = {
      blockedReason: null,
      onRevertFile: vi.fn(),
      onApplyFile: vi.fn(),
      onSavePatch: vi.fn(),
      onRevertHunk: vi.fn(),
      onApplyHunk: vi.fn(),
    };
    renderSection({ fetchDiff: vi.fn(async () => [hunk]), patch });
    fireEvent.click(await screen.findByRole("button", { name: "Revert hunk in working tree" }));
    expect(patch.onRevertHunk).toHaveBeenCalledWith({ oldStart: 4, newStart: 5, contextLines: 3, algorithm: "Default" }, false);
    fireEvent.click(screen.getByRole("button", { name: "Apply hunk to working tree" }));
    expect(patch.onApplyHunk).toHaveBeenCalledWith({ oldStart: 4, newStart: 5, contextLines: 3, algorithm: "Default" }, false);
    // #536: Shift+click also stages, as the title says.
    expect(screen.getByRole("button", { name: "Apply hunk to working tree" })).toHaveAttribute("title", "Shift+click to stage the result too");
    fireEvent.click(screen.getByRole("button", { name: "Apply hunk to working tree" }), { shiftKey: true });
    expect(patch.onApplyHunk).toHaveBeenLastCalledWith({ oldStart: 4, newStart: 5, contextLines: 3, algorithm: "Default" }, true);

    // The file menu opens without external tools, and holds the file's actions.
    fireEvent.click(screen.getByRole("button", { name: "Actions for a.txt" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Revert file in working tree" }));
    expect(patch.onRevertFile).toHaveBeenCalledWith(false);
    fireEvent.click(screen.getByRole("button", { name: "Actions for a.txt" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Apply file to working tree and stage" }));
    expect(patch.onApplyFile).toHaveBeenCalledWith(true);
    expect(screen.queryByRole("menuitem", { name: "Open in editor" })).toBeNull();
  });

  it("lists the user commands set for files and runs one on the file at the commit (#895)", () => {
    const run = vi.fn();
    const lint = {
      id: "lint",
      name: "Lint file",
      commandLine: "lint ${path}",
      workingDirectory: null,
      targets: ["File" as const],
      confirm: false,
      showOutput: true,
      refresh: false,
      variables: ["path" as const],
      problem: null,
    };
    render(
      <UserCommandsContext.Provider value={{ commands: [lint], run }}>
        <ReadOnlyFileSection
          repoPath="/repo"
          client={fakeRepoClient({ getBlame: vi.fn(async () => NO_BLAME) })}
          path="a.txt"
          diffKey="k1"
          fetchDiff={vi.fn(async () => [])}
          blameAt="abc"
          toolSource={{ kind: "Commit", commitId: "abc", oldPath: null }}
          collapsed={false}
          onToggleCollapse={vi.fn()}
          onSelectRow={vi.fn()}
        />
      </UserCommandsContext.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Actions for a.txt" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Lint file/ }));
    expect(run).toHaveBeenCalledWith(lint, { commitId: "abc", branch: null, refName: null, paths: ["a.txt"] });
  });

  it("a commit's hunk action carries the algorithm the diff was fetched with (#469)", async () => {
    const hunk = { oldStart: 4, oldLines: 1, newStart: 5, newLines: 1, lines: [{ origin: "Add" as const, content: "x\n" }] };
    const patch = {
      blockedReason: null,
      onRevertFile: vi.fn(),
      onApplyFile: vi.fn(),
      onSavePatch: vi.fn(),
      onRevertHunk: vi.fn(),
      onApplyHunk: vi.fn(),
    };
    const fetchDiff = vi.fn(async () => [hunk]);
    const settings = { ...DEFAULT_DIFF_SETTINGS, algorithm: "Patience" as const };
    render(
      <DiffSettingsContext.Provider value={{ settings, update: vi.fn(), error: null, dismissError: vi.fn() }}>
        <ReadOnlyFileSection
          repoPath="/repo"
          client={fakeRepoClient({ getBlame: vi.fn(async () => NO_BLAME) })}
          path="a.txt"
          diffKey="k1"
          fetchDiff={fetchDiff}
          blameAt="abc"
          collapsed={false}
          onToggleCollapse={vi.fn()}
          onSelectRow={vi.fn()}
          patch={patch}
        />
      </DiffSettingsContext.Provider>,
    );
    fireEvent.click(await screen.findByRole("button", { name: "Revert hunk in working tree" }));
    expect(fetchDiff).toHaveBeenCalledWith({ ignoreWhitespace: false, contextLines: 3, algorithm: "Patience" });
    expect(patch.onRevertHunk).toHaveBeenCalledWith({ oldStart: 4, newStart: 5, contextLines: 3, algorithm: "Patience" }, false);
  });

  it("disables a commit's hunk actions with the reason while repository actions are blocked", async () => {
    const hunk = { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ origin: "Add" as const, content: "x\n" }] };
    const patch = {
      blockedReason: "A rebase is in progress.",
      onRevertFile: vi.fn(),
      onApplyFile: vi.fn(),
      onSavePatch: vi.fn(),
      onRevertHunk: vi.fn(),
      onApplyHunk: vi.fn(),
    };
    renderSection({ fetchDiff: vi.fn(async () => [hunk]), patch });
    const revert = await screen.findByRole("button", { name: "Revert hunk in working tree" });
    expect(revert).toBeDisabled();
    expect(revert).toHaveAttribute("title", "A rebase is in progress.");
  });

  it("does not fetch while collapsed", () => {
    const { props } = renderSection({ collapsed: true });
    expect(props.fetchDiff).not.toHaveBeenCalled();
  });

  it("blames at blameAt", async () => {
    const getBlame = vi.fn(async () => NO_BLAME);
    renderSection({ client: fakeRepoClient({ getBlame }), blameAt: "HEAD" });
    fireEvent.click(screen.getByRole("button", { name: "Blame" }));
    await waitFor(() => expect(getBlame).toHaveBeenCalledWith("/repo", "HEAD", "a.txt"));
  });

  it("says why a file too large or binary has no blame, with no Retry (#1158)", async () => {
    const message = "This file is binary, so it has no line-by-line blame.";
    const getBlame = vi.fn(async () => {
      throw new RepoError("BlameUnavailable", message);
    });
    renderSection({ client: fakeRepoClient({ getBlame }) });
    fireEvent.click(screen.getByRole("button", { name: "Blame" }));

    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByText("No blame available for this file at this revision.")).toBeNull();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    expect(screen.queryByRole("table")).toBeNull();
  });

  it("puts Back to diff in the file header while blame shows, once (#986)", async () => {
    const getBlame = vi.fn(async () =>
      blameOf([{ lineNumber: 1, content: "x", commitId: "c1", shortId: "c111111", authorName: "A", timestamp: 1 }]),
    );
    const { props } = renderSection({ client: fakeRepoClient({ getBlame }) });
    fireEvent.click(screen.getByRole("button", { name: "Blame" }));
    const table = (await screen.findByText("c111111")).closest("table")!;

    const back = screen.getAllByRole("button", { name: "Back to diff" });
    expect(back).toHaveLength(1);
    expect(back[0].compareDocumentPosition(table) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    fireEvent.click(back[0]);
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.getByRole("button", { name: "Blame" })).toBeInTheDocument();
    await waitFor(() => expect(props.fetchDiff).toHaveBeenCalledTimes(2));
  });

  it("shows the rename and a History button when given", () => {
    const onOpenFileHistory = vi.fn();
    renderSection({ path: "new.txt", oldPath: "old.txt", onOpenFileHistory });
    expect(screen.getByText("Renamed from old.txt")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "History of new.txt" }));
    expect(onOpenFileHistory).toHaveBeenCalledWith("new.txt");
  });

  describe("line and folder history (#447)", () => {
    const hunk = {
      oldStart: 4,
      oldLines: 1,
      newStart: 4,
      newLines: 3,
      lines: [
        { origin: "Context" as const, content: "four\n" },
        { origin: "Remove" as const, content: "old five\n" },
        { origin: "Add" as const, content: "new five\n" },
        { origin: "Add" as const, content: "six\n" },
      ],
    };

    function select(from: Node, to: Node) {
      const range = document.createRange();
      range.setStart(from, 0);
      range.setEnd(to, to.childNodes.length);
      const selection = window.getSelection()!;
      selection.removeAllRanges();
      selection.addRange(range);
      act(() => {
        document.dispatchEvent(new Event("selectionchange"));
      });
    }

    function lineElement(line: number): HTMLElement {
      return document.querySelector(`[data-line-number="${line}"]`)!;
    }

    it("opens the history of the diff lines selected, at blameAt", async () => {
      const onOpenLineHistory = vi.fn();
      renderSection({ path: "src/a.txt", fetchDiff: vi.fn(async () => [hunk]), onOpenLineHistory });
      await screen.findByText("six");
      // #1023: a ReasonButton, focusable, with the reason as its description.
      const button = screen.getByRole("button", { name: "History of selected lines of src/a.txt" });
      expect(button).toHaveAttribute("aria-disabled", "true");
      expect(button).toHaveAccessibleDescription("Select lines first.");

      select(lineElement(5), lineElement(6));

      fireEvent.click(screen.getByRole("button", { name: "History of lines 5–6 of src/a.txt" }));
      expect(onOpenLineHistory).toHaveBeenCalledWith("src/a.txt", "abc", 5, 6);
    });

    it("counts only new-side lines: a selection of removed lines alone selects nothing", async () => {
      renderSection({ fetchDiff: vi.fn(async () => [hunk]), onOpenLineHistory: vi.fn() });
      await screen.findByText("six");
      const removed = document.querySelector(".diff-line-remove")!;

      select(removed, removed);

      expect(screen.getByRole("button", { name: "History of selected lines of a.txt" })).toHaveAttribute("aria-disabled", "true");
    });

    it("opens the history of lines selected in the blame view", async () => {
      const onOpenLineHistory = vi.fn();
      const blame = blameOf(
        [1, 2, 3].map((n) => ({
          lineNumber: n,
          content: `line ${n}`,
          commitId: "c",
          shortId: "c",
          authorName: "A",
          timestamp: 0,
        })),
      );
      renderSection({ client: fakeRepoClient({ getBlame: vi.fn(async () => blame) }), onOpenLineHistory });
      fireEvent.click(screen.getByRole("button", { name: "Blame" }));
      await screen.findByText("line 3");

      select(lineElement(2), lineElement(2));

      fireEvent.click(screen.getByRole("button", { name: "History of line 2 of a.txt" }));
      expect(onOpenLineHistory).toHaveBeenCalledWith("a.txt", "abc", 2, 2);
    });

    it("has no line history button without the callback", async () => {
      renderSection({ fetchDiff: vi.fn(async () => [hunk]) });
      await screen.findByText("six");
      expect(screen.queryByRole("button", { name: /selected lines/ })).toBeNull();
    });

    // #1023: in the file's "…" menu, not a header button.
    it("opens the history of the file's folder from the file menu, and has none at the root", () => {
      const onOpenFolderHistory = vi.fn();
      const { unmount } = renderSection({ path: "src/ui/a.txt", onOpenFolderHistory });
      expect(screen.queryByRole("button", { name: /History of folder/ })).toBeNull();
      fireEvent.click(screen.getByRole("button", { name: "Actions for src/ui/a.txt" }));
      fireEvent.click(screen.getByRole("menuitem", { name: "History of folder src/ui" }));
      expect(onOpenFolderHistory).toHaveBeenCalledWith("src/ui");
      unmount();

      renderSection({ path: "a.txt", onOpenFolderHistory });
      expect(screen.queryByRole("button", { name: /History of folder/ })).toBeNull();
      expect(screen.queryByRole("button", { name: "Actions for a.txt" })).toBeNull();
    });
  });

  it("opens the file menu with the Menu key from a header button and returns focus to '…' on Escape", () => {
    const externalTools = { openInEditor: vi.fn(), reveal: vi.fn(), openDiffTool: vi.fn() } as unknown as ExternalToolsApi;
    renderSection({ externalTools, toolSource: { kind: "Commit", commitId: "abc" } as unknown as DiffSource });
    const blame = screen.getByRole("button", { name: "Blame" });
    blame.focus();
    const prevented = !fireEvent.keyDown(blame, { key: "F10", shiftKey: true });
    expect(prevented).toBe(true);
    expect(screen.getByRole("menuitem", { name: "Open in editor" })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "Open in editor" }), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(screen.getByRole("button", { name: "Actions for a.txt" })).toHaveFocus();
  });

  it.each([
    ["Escape", (item: HTMLElement) => fireEvent.keyDown(item, { key: "Escape" })],
    ["Tab", (item: HTMLElement) => fireEvent.keyDown(item, { key: "Tab" })],
    ["item activation", (item: HTMLElement) => fireEvent.click(item)],
  ])("a header right-click menu returns focus to '…' on %s", (_label, close) => {
    const externalTools = { openInEditor: vi.fn(), reveal: vi.fn(), openDiffTool: vi.fn() } as unknown as ExternalToolsApi;
    renderSection({ externalTools, toolSource: { kind: "Commit", commitId: "abc" } as unknown as DiffSource });
    fireEvent.contextMenu(screen.getByText("a.txt"), { clientX: 0, clientY: 0 });
    close(screen.getByRole("menuitem", { name: "Open in editor" }));
    expect(screen.queryByRole("menu")).toBeNull();
    expect(screen.getByRole("button", { name: "Actions for a.txt" })).toHaveFocus();
  });

  it("has no menu key handling without external tools", () => {
    renderSection();
    fireEvent.keyDown(screen.getByRole("button", { name: "Blame" }), { key: "ContextMenu" });
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("a second click on '…' closes its menu", () => {
    const externalTools = { openInEditor: vi.fn(), reveal: vi.fn(), openDiffTool: vi.fn() } as unknown as ExternalToolsApi;
    renderSection({ externalTools, toolSource: { kind: "Commit", commitId: "abc" } as unknown as DiffSource });
    const actions = screen.getByRole("button", { name: "Actions for a.txt" });
    fireEvent.click(actions, { detail: 1 });
    expect(actions).toHaveAttribute("aria-expanded", "true");

    fireEvent.mouseDown(actions);
    fireEvent.click(actions, { detail: 1 });

    expect(screen.queryByRole("menu")).toBeNull();
    expect(actions).toHaveAttribute("aria-expanded", "false");
    expect(actions).toHaveFocus();
  });

  it("a menu opened by clicking '…' returns focus to it, even if the click did not focus it", () => {
    const externalTools = { openInEditor: vi.fn(), reveal: vi.fn(), openDiffTool: vi.fn() } as unknown as ExternalToolsApi;
    renderSection({ externalTools, toolSource: { kind: "Commit", commitId: "abc" } as unknown as DiffSource });
    screen.getByRole("button", { name: "Blame" }).focus();
    const actions = screen.getByRole("button", { name: "Actions for a.txt" });
    fireEvent.click(actions, { detail: 1 });
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "Open in editor" }), { key: "Escape" });
    expect(actions).toHaveFocus();
  });

  // #1066: the backend refuses a diff over its size limit; the section says so and loads it on
  // request. Another file (or diff source) asks with the limit again.
  it("shows why a file over the diff size limit isn't loaded, and loads it anyway on request", async () => {
    const message = "This file is 25.3 MB, over the 20 MB diff limit, so its diff isn't loaded.";
    const hunk = { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ origin: "Add" as const, content: "loaded\n" }] };
    const fetchDiff = vi.fn(async (opts: DiffOptions) => {
      if (opts.noSizeLimit !== true) throw new RepoError("DiffTooLarge", message);
      return [hunk];
    });
    const { props, rerender } = renderSection({ fetchDiff });

    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Load diff anyway" }));

    expect(await screen.findByText("loaded")).toBeInTheDocument();
    expect(fetchDiff).toHaveBeenLastCalledWith({ ignoreWhitespace: false, contextLines: 3, algorithm: "Default", noSizeLimit: true });

    rerender(<ReadOnlyFileSection {...props} diffKey="k2" />);
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(fetchDiff).toHaveBeenLastCalledWith({ ignoreWhitespace: false, contextLines: 3, algorithm: "Default" });
  });
});

// #1302: a commit's file's blame goes back past a line's commit.
describe("ReadOnlyFileSection Blame before this change (#1302)", () => {
  it("blames the line commit's parent in place, and Back returns to the commit's blame", async () => {
    const atCommit = blameOf([
      {
        content: "changed line",
        commitId: "bbb222",
        shortId: "bbb2222",
        authorName: "Someone",
        timestamp: 2,
        previous: { commitId: "aaa111", path: "old.txt" },
      },
    ]);
    const older = blameOf([{ content: "original line", commitId: "aaa111", shortId: "aaa1111", authorName: "Rene", timestamp: 1 }]);
    const getBlame = vi.fn(async (_repo: string, revision: string) => (revision === "abc" ? atCommit : older));
    renderSection({ client: fakeRepoClient({ getBlame }) });

    fireEvent.click(screen.getByRole("button", { name: "Blame" }));
    fireEvent.click(await screen.findByRole("button", { name: "Blame before bbb2222" }));

    expect(await screen.findByText("original line")).toBeInTheDocument();
    expect(getBlame).toHaveBeenLastCalledWith("/repo", "aaa111", "old.txt");
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.getByText("changed line")).toBeInTheDocument();
  });
});

describe("ReadOnlyFileSection forge links (#1347)", () => {
  const AT = "0123456789abcdef0123456789abcdef01234567";
  const PARENT = "89abcdef0123456789abcdef0123456789abcdef";
  const links = (): ForgeLinks => ({
    remotes: [],
    web: { provider: "GitHub", url: "https://github.com/acme/app" },
    name: "GitHub",
    open: vi.fn(),
    copy: vi.fn(),
  });
  function renderWithLinks(forge: ForgeLinks, overrides: Partial<Parameters<typeof ReadOnlyFileSection>[0]> = {}) {
    const props: Parameters<typeof ReadOnlyFileSection>[0] = {
      repoPath: "/repo",
      client: fakeRepoClient({ getBlame: vi.fn(async () => NO_BLAME) }),
      path: "src/read me.md",
      diffKey: "k1",
      fetchDiff: vi.fn(async () => []),
      blameAt: AT,
      collapsed: false,
      onToggleCollapse: vi.fn(),
      onSelectRow: vi.fn(),
      ...overrides,
    };
    render(
      <ForgeLinksContext.Provider value={forge}>
        <ReadOnlyFileSection {...props} />
      </ForgeLinksContext.Provider>,
    );
  }

  it("opens the file at the commit on the forge and copies its link from the file menu", () => {
    const forge = links();
    renderWithLinks(forge);
    fireEvent.click(screen.getByRole("button", { name: "Actions for src/read me.md" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Open file on GitHub" }));
    expect(forge.open).toHaveBeenCalledWith(`https://github.com/acme/app/blob/${AT}/src/read%20me.md`);
    fireEvent.click(screen.getByRole("button", { name: "Actions for src/read me.md" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy link to file" }));
    expect(forge.copy).toHaveBeenCalledWith(`https://github.com/acme/app/blob/${AT}/src/read%20me.md`, "link to file");
  });

  it("has no file links when the file isn't at a commit, or without a forge remote", () => {
    renderWithLinks(links(), { blameAt: "HEAD" });
    expect(screen.queryByRole("button", { name: "Actions for src/read me.md" })).toBeNull();
    cleanup();
    render(
      <ReadOnlyFileSection
        repoPath="/repo"
        client={fakeRepoClient({ getBlame: vi.fn(async () => NO_BLAME) })}
        path="a.txt"
        diffKey="k1"
        fetchDiff={vi.fn(async () => [])}
        blameAt={AT}
        collapsed={false}
        onToggleCollapse={vi.fn()}
        onSelectRow={vi.fn()}
      />,
    );
    expect(screen.queryByRole("button", { name: "Actions for a.txt" })).toBeNull();
  });

  it("copies a blamed line's permalink at the commit the blame is at, also after Blame before", async () => {
    const forge = links();
    const atCommit = blameOf([
      { content: "one", commitId: PARENT, shortId: "89abcde", authorName: "A", timestamp: 1 },
      {
        content: "two",
        commitId: AT,
        shortId: "0123456",
        authorName: "B",
        timestamp: 2,
        previous: { commitId: PARENT, path: "src/old.md" },
      },
    ]);
    const older = blameOf([{ content: "first", commitId: PARENT, shortId: "89abcde", authorName: "A", timestamp: 1 }]);
    const getBlame = vi.fn(async (_repo: string, revision: string) => (revision === AT ? atCommit : older));
    renderWithLinks(forge, { client: fakeRepoClient({ getBlame }) });
    fireEvent.click(screen.getByRole("button", { name: "Blame" }));

    fireEvent.contextMenu((await screen.findByText("two")).closest("tr")!);
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy link to line" }));
    expect(forge.copy).toHaveBeenLastCalledWith(`https://github.com/acme/app/blob/${AT}/src/read%20me.md#L2`, "link to line");
    fireEvent.contextMenu(screen.getByText("two").closest("tr")!);
    fireEvent.click(screen.getByRole("menuitem", { name: "Open line on GitHub" }));
    expect(forge.open).toHaveBeenLastCalledWith(`https://github.com/acme/app/blob/${AT}/src/read%20me.md#L2`);

    fireEvent.click(screen.getByRole("button", { name: "Blame before 0123456" }));
    fireEvent.contextMenu((await screen.findByText("first")).closest("tr")!);
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy link to line" }));
    expect(forge.copy).toHaveBeenLastCalledWith(`https://github.com/acme/app/blob/${PARENT}/src/old.md#L1`, "link to line");
  });
});
