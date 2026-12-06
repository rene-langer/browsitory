import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderTree } from "../test/branchTreeProps";
import { describedByText } from "../test/describedBy";

// #1317: the Branches section's Filter branches field and its sort by most recent commit;
// #1318: the gone marker and Clean up branches… in the "+" menu.

const origin = [{ name: "origin", fetchUrl: "x", pushUrl: null, authMode: null, authUsername: null }];
const branches = [
  { name: "main", isCurrent: true },
  { name: "feat/foo", isCurrent: false },
  { name: "feat/bar", isCurrent: false },
  { name: "fix/crash", isCurrent: false },
];

function rows(): string[] {
  const tree = screen.queryByRole("tree", { name: "Branches" });
  if (tree === null) return [];
  return within(tree)
    .getAllByRole("treeitem")
    .map((element) => element.getAttribute("aria-label") ?? element.textContent ?? "");
}

function field() {
  return screen.getByRole("searchbox", { name: "Filter branches" });
}

function type(text: string) {
  fireEvent.change(field(), { target: { value: text } });
}

function openAddMenu() {
  fireEvent.click(screen.getByRole("button", { name: "Add" }));
}

describe("Branches filter (#1317)", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("shows only the branches whose full name holds the text, ignoring case, folders opened", () => {
    renderTree({ branches });
    // A closed folder holding a match opens while filtering.
    fireEvent.click(screen.getByRole("treeitem", { name: "feat" }));
    expect(rows()).toEqual(["Local", "feat", "fix", "crash", "main (current)"]);

    type("FOO");

    expect(rows()).toEqual(["Local", "feat", "foo"]);
    type("t/b");
    expect(rows()).toEqual(["Local", "feat", "bar"]);
  });

  it("puts the folders back as they were once the field is cleared", () => {
    renderTree({ branches });
    fireEvent.click(screen.getByRole("treeitem", { name: "feat" }));
    type("foo");
    type("");
    expect(rows()).toEqual(["Local", "feat", "fix", "crash", "main (current)"]);
  });

  it("says when nothing matches", () => {
    renderTree({ branches });
    type("  zzz ");
    expect(screen.getByText("No branches match “zzz”.")).toBeInTheDocument();
    expect(rows()).toEqual([]);
  });

  it("clears on Escape and goes into the tree on ArrowDown", () => {
    renderTree({ branches });
    type("foo");
    fireEvent.keyDown(field(), { key: "Escape" });
    expect(field()).toHaveValue("");
    expect(rows()).toHaveLength(5);

    type("foo");
    act(() => field().focus());
    fireEvent.keyDown(field(), { key: "ArrowDown" });
    expect(screen.getByRole("treeitem", { name: "Local" })).toHaveFocus();
  });

  it("loads a remote that was never expanded and shows its matching branches", async () => {
    let resolve: (names: string[]) => void = () => {};
    const onListRemoteBranches = vi.fn(() => new Promise<string[]>((done) => (resolve = done)));
    renderTree({ branches, remotes: origin, onListRemoteBranches });
    expect(screen.getByRole("treeitem", { name: "origin" })).toHaveAttribute("aria-expanded", "false");
    expect(onListRemoteBranches).not.toHaveBeenCalled();

    type("foo");

    expect(onListRemoteBranches).toHaveBeenCalledWith("origin");
    expect(screen.getByText("Loading origin…")).toBeInTheDocument();
    await act(async () => resolve(["main", "feat/foo", "other"]));
    expect(rows()).toEqual(["Local", "feat", "foo", "origin", "feat", "foo"]);
    expect(screen.getByRole("treeitem", { name: "origin" })).toHaveAttribute("aria-expanded", "true");

    // The remote's own open state is left as it was.
    type("");
    expect(screen.getByRole("treeitem", { name: "origin" })).toHaveAttribute("aria-expanded", "false");
  });

  it("matches a remote branch by its remote's name too and hides folders without a match", async () => {
    renderTree({ branches, remotes: origin, onListRemoteBranches: vi.fn().mockResolvedValue(["main", "feat/foo"]) });

    type("origin/fe");

    await waitFor(() => expect(rows()).toEqual(["origin", "feat", "foo"]));
  });

  it("closes a folder while filtering with a click, until the filter changes", () => {
    renderTree({ branches });
    type("f");
    expect(rows()).toEqual(["Local", "feat", "bar", "foo", "fix", "crash"]);

    fireEvent.click(screen.getByRole("treeitem", { name: "feat" }));

    expect(rows()).toEqual(["Local", "feat", "fix", "crash"]);
  });
});

describe("Branches sort by most recent commit (#1317)", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  const times = [
    { refName: "refs/heads/main", time: 100 },
    { refName: "refs/heads/feat/foo", time: 300 },
    { refName: "refs/heads/feat/bar", time: 200 },
    { refName: "refs/heads/fix/crash", time: 400 },
  ];

  it("orders the branches by their tip's date, newest first, from the + menu, and back by name", async () => {
    const onListBranchTipTimes = vi.fn().mockResolvedValue(times);
    renderTree({ branches, onListBranchTipTimes, repoPath: "/repos/a" });
    openAddMenu();
    const item = screen.getByRole("menuitemcheckbox", { name: "Sort by most recent commit" });
    expect(item).toHaveAttribute("aria-checked", "false");

    fireEvent.click(item);

    // Folders by their newest branch: fix (400) before feat (300).
    await waitFor(() => expect(rows()).toEqual(["Local", "fix", "crash", "feat", "foo", "bar", "main (current)"]));
    expect(onListBranchTipTimes).toHaveBeenCalled();

    openAddMenu();
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Sort by most recent commit" }));
    expect(rows()).toEqual(["Local", "feat", "bar", "foo", "fix", "crash", "main (current)"]);
  });

  it("is remembered per repository", async () => {
    const onListBranchTipTimes = vi.fn().mockResolvedValue(times);
    const first = renderTree({ branches, onListBranchTipTimes, repoPath: "/repos/a" });
    openAddMenu();
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Sort by most recent commit" }));
    await waitFor(() => expect(rows()[1]).toBe("fix"));
    first.unmount();

    const again = renderTree({ branches, onListBranchTipTimes, repoPath: "/repos/a" });
    await waitFor(() => expect(rows()[1]).toBe("fix"));
    again.unmount();

    renderTree({ branches, onListBranchTipTimes, repoPath: "/repos/b" });
    expect(rows()[1]).toBe("feat");
  });

  it("orders a remote's branches by date too", async () => {
    const onListBranchTipTimes = vi.fn().mockResolvedValue([
      { refName: "refs/remotes/origin/aaa-old", time: 1 },
      { refName: "refs/remotes/origin/zzz-new", time: 9 },
    ]);
    localStorage.setItem("branchtree.remote.origin", "open");
    renderTree({
      branches: [{ name: "main", isCurrent: true }],
      remotes: origin,
      onListRemoteBranches: vi.fn().mockResolvedValue(["aaa-old", "zzz-new"]),
      onListBranchTipTimes,
      repoPath: "/repos/a",
    });
    await waitFor(() => expect(rows()).toEqual(["Local", "main (current)", "origin", "aaa-old", "zzz-new"]));
    openAddMenu();
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Sort by most recent commit" }));
    await waitFor(() => expect(rows()).toEqual(["Local", "main (current)", "origin", "zzz-new", "aaa-old"]));
  });
});

describe("Gone upstream and Clean up branches (#1318)", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("marks a branch whose upstream was deleted on the remote", () => {
    renderTree({
      branches: [
        { name: "main", isCurrent: true, upstream: "origin/main", ahead: 0, behind: 0, upstreamGone: false },
        { name: "merged-pr", isCurrent: false, upstream: "origin/merged-pr", ahead: null, behind: null, upstreamGone: true },
      ],
    });

    const row = screen.getByRole("treeitem", { name: "merged-pr" });
    expect(within(row).getByText("gone")).toBeInTheDocument();
    expect(describedByText(row)).toBe("origin/merged-pr was deleted on the remote");
    expect(describedByText(screen.getByRole("treeitem", { name: "main (current)" }))).toBe("");
  });

  it("opens Clean up branches from the + menu, disabled with the reason while an operation runs", () => {
    const onOpenCleanUpBranches = vi.fn();
    const { unmount } = renderTree({ branches, onOpenCleanUpBranches });
    openAddMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "Clean up branches…" }));
    expect(onOpenCleanUpBranches).toHaveBeenCalledOnce();
    unmount();

    renderTree({ branches, onOpenCleanUpBranches, operationDisabled: true, operationDisabledReason: "A rebase is in progress." });
    openAddMenu();
    const item = screen.getByRole("menuitem", { name: /^Clean up branches…/ });
    expect(item).toHaveAttribute("aria-disabled", "true");
    expect(item).toHaveAttribute("title", "A rebase is in progress.");
  });
});
