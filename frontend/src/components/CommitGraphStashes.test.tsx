import { useState, type ComponentProps } from "react";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_APPEARANCE_SETTINGS, type GraphCommit, type StashEntry } from "../ipc/RepoClient";
import type { SelectedRow } from "../state/useAppState";
import { AppearanceSettingsContext } from "../state/useAppearanceSettings";
import { formatAbsoluteDate } from "../lib/formatDate";
import { writeGraphDateColumn } from "../lib/graphPreferences";
import { withStashRows } from "../lib/graphStashRows";
import { CommitGraph } from "./CommitGraph";

afterEach(() => {
  cleanup();
  localStorage.clear();
});

function commit(id: string, parentIds: string[], extra: Partial<GraphCommit> = {}): GraphCommit {
  return {
    id,
    shortId: id.slice(0, 7),
    summary: `subject ${id}`,
    authorName: "Ada",
    authorEmail: "ada@example.com",
    timestamp: 1_700_000_000,
    authorTimestamp: 1_600_000_000,
    parentIds,
    branchRefs: [],
    remoteBranchRefs: [],
    tags: [],
    ...extra,
  };
}

const stash: StashEntry = {
  index: 0,
  message: "On main: halfway there",
  commitId: "stash000",
  baseId: "bbb2222",
  branch: "main",
  timestamp: 1_700_000_500,
  fileCount: 2,
  hasStagedChanges: true,
};

const history = [commit("ccc3333", ["bbb2222"]), commit("bbb2222", ["aaa1111"]), commit("aaa1111", [])];
const rows = withStashRows(history, [stash]);

const NO_HEAD = {
  headId: null,
  detachedAt: null,
  headPushed: false,
  operation: null,
  operationLeftover: false,
  squashMessage: null,
  commitHooks: [] as string[],
  sequence: null,
  rebase: null,
  bisect: null,
  terminalSequence: null,
  terminalRebase: null,
} as const;

type Props = ComponentProps<typeof CommitGraph>;

function Host(props: Props) {
  const [selectedRow, setSelectedRow] = useState<SelectedRow>(props.selectedRow);
  return (
    <CommitGraph
      {...props}
      selectedRow={selectedRow}
      onSelectRow={(next, kind) => {
        setSelectedRow(next);
        if (kind === undefined) props.onSelectRow(next);
        else props.onSelectRow(next, kind);
      }}
    />
  );
}

function renderGraph(overrides: Partial<Props> = {}) {
  const handlers = {
    onSelectRow: vi.fn(),
    onApplyStash: vi.fn(),
    onPopStash: vi.fn(),
    onDropStash: vi.fn(),
    onBranchFromCommit: vi.fn(),
  };
  render(
    <Host
      status={[]}
      commits={rows.commits}
      stashRows={rows.stashes}
      stashBlockers={{ apply: null, drop: null }}
      selectedRow="uncommitted"
      operationsBlocked={false}
      onRebaseFromCommit={vi.fn()}
      headInfo={NO_HEAD}
      currentBranch="main"
      onCherryPick={vi.fn()}
      onRevert={vi.fn()}
      onCherryPickMany={vi.fn()}
      onRevertMany={vi.fn()}
      onCheckoutCommit={vi.fn()}
      onChooseParent={vi.fn()}
      onRequestReset={vi.fn()}
      onEditHeadMessage={vi.fn()}
      {...handlers}
      {...overrides}
    />,
  );
  return handlers;
}

const stashRow = () => screen.getByText("halfway there").closest("li")!;
const commitRow = (id: string) => screen.getByText(new RegExp(`subject ${id}`)).closest("li")!;
const list = () => screen.getByRole("listbox", { name: "Commit history" });

// #1254: a stash is a row of the graph, right above the commit it was made from.
describe("CommitGraph stash rows", () => {
  it("draws the stash as its own row above its commit, named as a stash", () => {
    renderGraph();

    const options = within(list()).getAllByRole("option");
    expect(options.map((option) => option.textContent)).toEqual([
      expect.stringContaining("Uncommitted changes"),
      expect.stringContaining("subject ccc3333"),
      expect.stringContaining("halfway there"),
      expect.stringContaining("subject bbb2222"),
      expect.stringContaining("subject aaa1111"),
    ]);
    expect(stashRow()).toHaveAccessibleName(/^Stash: halfway there/);
    expect(stashRow()).not.toHaveAttribute("data-commit-id");
  });

  it("selects the stash, which shows its changes, on a click or from the keyboard", () => {
    const { onSelectRow } = renderGraph();

    fireEvent.click(stashRow());
    expect(onSelectRow).toHaveBeenLastCalledWith({ commitId: "stash000" });
    expect(stashRow()).toHaveAttribute("aria-selected", "true");

    fireEvent.keyDown(list(), { key: "ArrowDown" });
    expect(onSelectRow).toHaveBeenLastCalledWith({ commitId: "bbb2222" }, "step");
    fireEvent.keyDown(list(), { key: "ArrowUp" });
    expect(onSelectRow).toHaveBeenLastCalledWith({ commitId: "stash000" }, "step");
  });

  it("opens the stash's actions, not a commit's, with Enter or a right-click", () => {
    const { onApplyStash, onPopStash, onSelectRow } = renderGraph({ selectedRow: { commitId: "stash000" } });

    fireEvent.keyDown(list(), { key: "Enter" });

    const menu = screen.getByRole("menu");
    expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
      "Show changes",
      "Apply",
      "Apply as unstaged",
      "Pop",
      "Pop as unstaged",
      "Drop…",
    ]);
    expect(within(menu).queryByRole("menuitem", { name: "Branch from here" })).toBeNull();
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Apply" }));
    expect(onApplyStash).toHaveBeenCalledWith(0, true);

    fireEvent.contextMenu(stashRow());
    fireEvent.click(screen.getByRole("menuitem", { name: "Pop as unstaged" }));
    expect(onPopStash).toHaveBeenCalledWith(0, false);

    onSelectRow.mockClear();
    fireEvent.contextMenu(stashRow());
    fireEvent.click(screen.getByRole("menuitem", { name: "Show changes" }));
    expect(onSelectRow).toHaveBeenCalledWith({ commitId: "stash000" });
  });

  // #1300.
  it("offers Branch from stash… with the other ways to apply it", () => {
    const onBranchFromStash = vi.fn();
    renderGraph({ onBranchFromStash });

    fireEvent.contextMenu(stashRow());
    fireEvent.click(screen.getByRole("menuitem", { name: "Branch from stash…" }));

    expect(onBranchFromStash).toHaveBeenCalledWith(expect.objectContaining({ commitId: "stash000", index: 0 }));
  });

  it("asks before dropping the stash", () => {
    const { onDropStash } = renderGraph();

    fireEvent.contextMenu(stashRow());
    fireEvent.click(screen.getByRole("menuitem", { name: "Drop…" }));
    expect(onDropStash).not.toHaveBeenCalled();
    const dialog = screen.getByRole("dialog", { name: "Drop stash halfway there" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Drop stash" }));

    expect(onDropStash).toHaveBeenCalledWith(0);
  });

  it("disables the stash's actions with the reason they can't run", () => {
    renderGraph({ stashBlockers: { apply: "Unstage or commit staged changes first.", drop: null } });

    fireEvent.contextMenu(stashRow());

    const apply = screen.getByRole("menuitem", { name: "Apply" });
    expect(apply).toHaveAttribute("aria-disabled", "true");
    expect(apply).toHaveAttribute("title", "Unstage or commit staged changes first.");
    expect(screen.getByRole("menuitem", { name: "Drop…" })).not.toHaveAttribute("aria-disabled");
  });

  it("goes from the stash to its commit with [, and never from the commit to the stash with ]", () => {
    const { onSelectRow } = renderGraph({ selectedRow: { commitId: "stash000" } });

    fireEvent.keyDown(list(), { key: "[" });
    expect(onSelectRow).toHaveBeenLastCalledWith({ commitId: "bbb2222" });

    fireEvent.keyDown(list(), { key: "]" });
    expect(onSelectRow).toHaveBeenLastCalledWith({ commitId: "ccc3333" });
  });

  it("keeps the stash out of a multi-selection", () => {
    renderGraph();

    fireEvent.click(stashRow());
    fireEvent.click(commitRow("ccc3333"), { ctrlKey: true });
    expect(screen.queryByRole("toolbar", { name: "Selected commits" })).toBeNull();
    expect(stashRow()).toHaveAttribute("aria-selected", "false");

    fireEvent.click(commitRow("aaa1111"), { shiftKey: true });
    expect(screen.getByRole("toolbar", { name: "Selected commits" })).toHaveTextContent("3 commits selected");
    expect(stashRow()).toHaveAttribute("aria-selected", "false");
  });
});

// #1255: the date column shows the commit date or, by choice, the author date; its tooltip
// follows the time format.
describe("CommitGraph date column", () => {
  const dates = () => within(list()).getAllByTestId("commit-date");

  it("shows the commit date by default", () => {
    renderGraph({ commits: history, stashRows: undefined });

    expect(dates()[0]).toHaveAttribute("title", formatAbsoluteDate(1_700_000_000));
  });

  it("shows the author date when the preference says so", () => {
    renderGraph({ commits: history, stashRows: undefined });

    act(() => writeGraphDateColumn("Author"));

    expect(dates()[0]).toHaveAttribute("title", formatAbsoluteDate(1_600_000_000));
  });

  it("writes the tooltip's time with the chosen clock", () => {
    render(
      <AppearanceSettingsContext.Provider
        value={{
          settings: { ...DEFAULT_APPEARANCE_SETTINGS, timeFormat: "H12" },
          update: vi.fn(),
          error: null,
          dismissError: vi.fn(),
          listFontFamilies: async () => [],
        }}
      >
        <CommitGraph
          status={[]}
          commits={history}
          selectedRow="uncommitted"
          operationsBlocked={false}
          onSelectRow={vi.fn()}
          onBranchFromCommit={vi.fn()}
          onRebaseFromCommit={vi.fn()}
          headInfo={NO_HEAD}
          currentBranch="main"
          onCherryPick={vi.fn()}
          onRevert={vi.fn()}
          onCheckoutCommit={vi.fn()}
          onChooseParent={vi.fn()}
          onRequestReset={vi.fn()}
          onEditHeadMessage={vi.fn()}
        />
      </AppearanceSettingsContext.Provider>,
    );

    expect(dates()[0]).toHaveAttribute("title", formatAbsoluteDate(1_700_000_000, { date: "Iso", time: "H12" }));
    expect(dates()[0].getAttribute("title")).toMatch(/[AP]M$/);
  });
});
