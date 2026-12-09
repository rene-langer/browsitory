import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ComponentProps } from "react";
import { describe, expect, it, vi } from "vitest";
import type { CommitComparison, ComparedCommit, GraphCommit, RepoClient } from "../ipc/RepoClient";
import type { CompareState } from "../state/useCompare";
import { CompareDiffPane } from "./CompareDiffPane";
import { fakeRepoClient } from "../test/fakeRepoClient";

// #1397: the compare's Commits view, the commits on each side.

const A = "a".repeat(40);
const B = "b".repeat(40);
const commit = (id: string, summary: string, parentIds: string[] = ["p".repeat(40)]): GraphCommit => ({
  id,
  shortId: id.slice(0, 7),
  summary,
  authorName: "Ada",
  authorEmail: "ada@example.com",
  timestamp: 1_700_000_000,
  parentIds,
  branchRefs: [],
  remoteBranchRefs: [],
  tags: [],
});
const F1 = "1".repeat(40);
const F2 = "2".repeat(40);
const F3 = "3".repeat(40);
const M1 = "9".repeat(40);
const compared = (c: GraphCommit, equivalent: string | null = null): ComparedCommit => ({ commit: c, equivalent });

/** HEAD (main) has m1, cherry-picked from feature's f2; feature has f3 (a merge), f2, f1. */
const comparison: CommitComparison = {
  left: { commits: [compared(commit(M1, "main work"), F2)], total: 1 },
  right: {
    commits: [compared(commit(F3, "merge side", [F2, "s".repeat(40)])), compared(commit(F2, "feature two"), M1), compared(commit(F1, "feature one"))],
    total: 3,
  },
};

const branch: CompareState = {
  target: { kind: "branch", refName: "refs/heads/feature", label: "feature" },
  range: { fromId: A, toId: B },
  error: null,
};

function renderCommits(props: Partial<ComponentProps<typeof CompareDiffPane>> = {}, result: CommitComparison = comparison) {
  const getCompareCommits = vi.fn<RepoClient["getCompareCommits"]>(async () => result);
  const all: ComponentProps<typeof CompareDiffPane> = {
    repoPath: "/repo",
    client: fakeRepoClient({ getCompareCommits, getRangeFiles: vi.fn(async () => []) }),
    compare: branch,
    commits: [],
    refreshGeneration: 0,
    onSwap: vi.fn(),
    onClose: vi.fn(),
    onRetry: vi.fn(),
    onSelectRow: vi.fn(),
    view: "commits",
    onViewChange: vi.fn(),
    sidesSwapped: false,
    currentLabel: "main",
    onRevealCommit: vi.fn(),
    onCherryPickMany: vi.fn(),
    operationBlockedReason: null,
    ...props,
  };
  return { ...render(<CompareDiffPane {...all} />), props: all, getCompareCommits };
}

const group = (name: RegExp) => screen.getByRole("group", { name });

describe("CompareDiffPane commits (#1397)", () => {
  it("lists the branch's commits, then the current branch's, newest first with counts", async () => {
    const { getCompareCommits } = renderCommits();
    expect(await screen.findByRole("group", { name: "On feature, not on main (3)" })).toBeInTheDocument();
    expect(getCompareCommits).toHaveBeenCalledWith("/repo", "HEAD", "refs/heads/feature", true, 100);
    const groups = screen.getAllByRole("group");
    expect(groups.map((g) => g.getAttribute("aria-label"))).toEqual(["On feature, not on main (3)", "On main, not on feature (1)"]);
    const rows = within(groups[0]).getAllByRole("button", { name: /^Show commit/ });
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining("3333333 merge side"),
      expect.stringContaining("2222222 feature two"),
      expect.stringContaining("1111111 feature one"),
    ]);
    expect(groups[0]).toHaveTextContent("Ada");
  });

  it("marks a commit whose change the other side has, naming its twin there", async () => {
    renderCommits();
    const feature = await screen.findByRole("group", { name: /^On feature/ });
    const twoRow = within(feature).getByRole("listitem", { name: /2222222/ });
    expect(twoRow).toHaveTextContent("also on main as 9999999");
    const oneRow = within(feature).getByRole("listitem", { name: /1111111/ });
    expect(oneRow).not.toHaveTextContent("also on");
    expect(group(/^On main/)).toHaveTextContent("also on feature as 2222222");
  });

  it("asks without the cherry mark when it is turned off", async () => {
    const { getCompareCommits } = renderCommits();
    const mark = await screen.findByRole("checkbox", { name: "Mark equivalent commits" });
    expect(mark).toBeChecked();
    fireEvent.click(mark);
    await waitFor(() => expect(getCompareCommits).toHaveBeenLastCalledWith("/repo", "HEAD", "refs/heads/feature", false, 100));
  });

  it("swapped, lists the current branch's commits first", async () => {
    renderCommits({ sidesSwapped: true });
    await screen.findByRole("group", { name: /^On feature/ });
    expect(screen.getAllByRole("group").map((g) => g.getAttribute("aria-label"))).toEqual([
      "On main, not on feature (1)",
      "On feature, not on main (3)",
    ]);
  });

  it("Swap is offered for a branch compare in the Commits view", async () => {
    const { props } = renderCommits();
    fireEvent.click(await screen.findByRole("button", { name: "Swap sides" }));
    expect(props.onSwap).toHaveBeenCalled();
  });

  it("loads 100 more commits of a long side", async () => {
    const long: CommitComparison = { left: { commits: [], total: 0 }, right: { commits: comparison.right.commits, total: 250 } };
    const { getCompareCommits } = renderCommits({}, long);
    expect(await screen.findByRole("group", { name: "On feature, not on main (250)" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Show 100 more commits" }));
    await waitFor(() => expect(getCompareCommits).toHaveBeenLastCalledWith("/repo", "HEAD", "refs/heads/feature", true, 200));
  });

  it("clicking a commit shows it in the graph", async () => {
    const { props } = renderCommits();
    fireEvent.click(await screen.findByRole("button", { name: "Show commit 1111111 feature one" }));
    expect(props.onRevealCommit).toHaveBeenCalledWith(F1);
  });

  it("cherry-picks the checked commits of the branch onto the current one, oldest first", async () => {
    const { props } = renderCommits();
    const feature = await screen.findByRole("group", { name: /^On feature/ });
    // A merge commit can't be picked here; the current branch's commits have no checkbox.
    expect(within(feature).getByRole("checkbox", { name: "Select 3333333" })).toBeDisabled();
    expect(within(group(/^On main/)).queryByRole("checkbox")).toBeNull();
    expect(screen.queryByRole("button", { name: /^Cherry-pick/ })).toBeNull();
    fireEvent.click(within(feature).getByRole("checkbox", { name: "Select 2222222" }));
    fireEvent.click(within(feature).getByRole("checkbox", { name: "Select 1111111" }));
    fireEvent.click(screen.getByRole("button", { name: "Cherry-pick 2 commits onto main" }));
    expect(props.onCherryPickMany).toHaveBeenCalledWith([F1, F2]);
  });

  it("disables the cherry-pick while the repository is busy", async () => {
    renderCommits({ operationBlockedReason: "Another action is running." });
    const feature = await screen.findByRole("group", { name: /^On feature/ });
    fireEvent.click(within(feature).getByRole("checkbox", { name: "Select 1111111" }));
    const pick = screen.getByRole("button", { name: "Cherry-pick 1 commit onto main" });
    expect(pick).toHaveAttribute("aria-disabled", "true");
  });

  it("a two-commit compare lists to's commits, then from's, by id, without cherry-picking", async () => {
    const { getCompareCommits } = renderCommits({
      compare: { target: { kind: "commits", fromId: A, toId: B }, range: { fromId: A, toId: B }, error: null },
    });
    expect(await screen.findByRole("group", { name: "On bbbbbbb, not on aaaaaaa (3)" })).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "On aaaaaaa, not on bbbbbbb (1)" })).toBeInTheDocument();
    expect(getCompareCommits).toHaveBeenCalledWith("/repo", A, B, true, 100);
    expect(screen.queryByRole("checkbox", { name: /^Select/ })).toBeNull();
  });

  it("switches between Commits and Files", async () => {
    const { props, unmount } = renderCommits();
    const commitsButton = await screen.findByRole("button", { name: "Commits" });
    expect(commitsButton).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(screen.getByRole("button", { name: "Files" }));
    expect(props.onViewChange).toHaveBeenCalledWith("files");
    unmount();

    const files = renderCommits({ view: "files" });
    expect(await screen.findByText("No differences.")).toBeInTheDocument();
    expect(files.getCompareCommits).not.toHaveBeenCalled();
  });

  it("a working-tree compare has no Commits view", () => {
    renderCommits({ compare: { target: { kind: "workingTree", commitId: A }, range: { fromId: A, toId: null }, error: null } });
    expect(screen.queryByRole("button", { name: "Commits" })).toBeNull();
  });

  it("says when neither side has commits of its own", async () => {
    renderCommits({}, { left: { commits: [], total: 0 }, right: { commits: [], total: 0 } });
    expect(await screen.findByText("Both sides have the same commits.")).toBeInTheDocument();
  });

  it("shows a failed read with Retry", async () => {
    const getCompareCommits = vi
      .fn<RepoClient["getCompareCommits"]>()
      .mockRejectedValueOnce(new Error("revspec 'x' not found"))
      .mockResolvedValueOnce(comparison);
    renderCommits({ client: fakeRepoClient({ getCompareCommits }) });
    expect(await screen.findByText(/revspec 'x' not found/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByRole("group", { name: /^On feature/ })).toBeInTheDocument();
  });
});
