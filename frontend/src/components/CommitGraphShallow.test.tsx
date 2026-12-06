import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { GraphCommit } from "../ipc/RepoClient";
import { CommitGraph } from "./CommitGraph";

const commits: GraphCommit[] = [
  {
    id: "aaa111...",
    shortId: "aaa1111",
    summary: "second commit",
    authorName: "Rene",
    authorEmail: "rene@example.com",
    timestamp: 2,
    parentIds: [],
    branchRefs: [],
    remoteBranchRefs: [],
  },
];

const HEAD = {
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
};

function renderGraph(overrides: Partial<React.ComponentProps<typeof CommitGraph>> = {}) {
  const props: React.ComponentProps<typeof CommitGraph> = {
    headInfo: HEAD,
    currentBranch: "main",
    status: [],
    commits,
    selectedRow: "uncommitted",
    operationsBlocked: false,
    onSelectRow: vi.fn(),
    onCherryPick: vi.fn(),
    onRevert: vi.fn(),
    onCheckoutCommit: vi.fn(),
    onChooseParent: vi.fn(),
    onRequestReset: vi.fn(),
    onEditHeadMessage: vi.fn(),
    onBranchFromCommit: vi.fn(),
    onRebaseFromCommit: vi.fn(),
    ...overrides,
  };
  return render(<CommitGraph {...props} />);
}

const row = () => screen.getByText(/second commit/).closest("li")!;

describe("CommitGraph in a shallow repository (#1319)", () => {
  it("marks the shallow boundary's row", () => {
    renderGraph({ commits: [{ ...commits[0], shallow: true }], headInfo: { ...HEAD, shallow: true } });
    expect(within(row()).getByText("Shallow")).toHaveAttribute("title", "History is shallow here: older commits aren't downloaded.");
  });

  it("marks no row of a complete history", () => {
    renderGraph();
    expect(within(row()).queryByText("Shallow")).toBeNull();
    expect(screen.queryByRole("button", { name: "Fetch more history" })).toBeNull();
  });

  it("offers Fetch more history and Fetch full history below the last row", () => {
    const onFetchMoreHistory = vi.fn();
    const onFetchFullHistory = vi.fn();
    renderGraph({
      commits: [{ ...commits[0], shallow: true }],
      headInfo: { ...HEAD, shallow: true },
      onFetchMoreHistory,
      onFetchFullHistory,
    });

    expect(screen.getByText("History is shallow here: older commits aren't downloaded.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Fetch more history" }));
    expect(onFetchMoreHistory).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Fetch full history" }));
    expect(onFetchFullHistory).toHaveBeenCalledTimes(1);
  });

  it("waits for the last page before offering more history", () => {
    renderGraph({
      commits: [{ ...commits[0] }],
      headInfo: { ...HEAD, shallow: true },
      hasMore: true,
      onFetchMoreHistory: vi.fn(),
      onFetchFullHistory: vi.fn(),
    });
    expect(screen.queryByRole("button", { name: "Fetch more history" })).toBeNull();
  });

  it("disables both while another operation runs", () => {
    renderGraph({
      commits: [{ ...commits[0], shallow: true }],
      headInfo: { ...HEAD, shallow: true },
      operationsBlocked: true,
      operationsBlockedReason: "A transfer is in progress.",
      onFetchMoreHistory: vi.fn(),
      onFetchFullHistory: vi.fn(),
    });
    expect(screen.getByRole("button", { name: "Fetch more history" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Fetch full history" })).toBeDisabled();
  });

  it("puts both in the boundary row's menu", () => {
    const onFetchMoreHistory = vi.fn();
    renderGraph({
      commits: [{ ...commits[0], shallow: true }],
      headInfo: { ...HEAD, shallow: true },
      onFetchMoreHistory,
      onFetchFullHistory: vi.fn(),
    });
    fireEvent.contextMenu(row());
    const menu = screen.getByRole("menu");
    expect(within(menu).getByRole("menuitem", { name: "Fetch full history" })).toBeInTheDocument();
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Fetch more history" }));
    expect(onFetchMoreHistory).toHaveBeenCalledTimes(1);
  });
});

describe("CommitGraph Copy describe (#1323)", () => {
  it("adds Copy describe to the Copy submenu", () => {
    const onCopyDescribe = vi.fn();
    renderGraph({ onCopyDescribe });
    fireEvent.contextMenu(row());
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy" }));
    const submenu = screen.getByRole("menu", { name: "Copy" });
    const names = within(submenu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent);
    expect(names).toEqual(["Copy SHA", "Copy short SHA", "Copy describe", "Copy subject", "Copy author", "Copy date"]);
    fireEvent.click(within(submenu).getByRole("menuitem", { name: "Copy describe" }));
    expect(onCopyDescribe).toHaveBeenCalledWith("aaa111...");
  });
});
