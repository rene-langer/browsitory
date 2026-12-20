import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import type { ConflictSegment, DiffHunk, GraphCommit, RepoClient } from "./ipc/RepoClient";
import { ConflictResolutionPane } from "./components/ConflictResolutionPane";
import { OperationLogDialog } from "./components/OperationLogDialog";
import { ResetDialog } from "./components/ResetDialog";
import { ConfirmDialog } from "./components/primitives/ConfirmDialog";
import { seriousViolations } from "./test/axe";
import { commitFiles, fakeRepoClient, graphPage } from "./test/fakeRepoClient";

// #1458: axe-core over the main panes and dialogs, as a net under the hand-built ARIA (trees,
// listboxes with an active descendant, rows with buttons). Serious and critical violations fail.
vi.setConfig({ testTimeout: 30_000 });
beforeEach(() => localStorage.clear());

const id = (i: number) => i.toString(16).padStart(40, "0");

function commits(count: number): GraphCommit[] {
  return Array.from({ length: count }, (_, i) => ({
    id: id(i + 1),
    shortId: id(i + 1).slice(0, 7),
    summary: `Commit ${i}`,
    authorName: "Ada",
    authorEmail: "ada@example.com",
    timestamp: 1_700_000_000 - i * 3600,
    parentIds: i + 1 < count ? [id(i + 2)] : [],
    branchRefs: i === 0 ? ["main"] : i === 2 ? ["topic"] : [],
    remoteBranchRefs: i === 0 ? ["origin/main"] : [],
    tags: i === 1 ? ["v1.0"] : [],
  }));
}

const hunks: DiffHunk[] = [
  {
    oldStart: 1,
    oldLines: 2,
    newStart: 1,
    newLines: 2,
    lines: [
      { origin: "Context", content: "unchanged\n" },
      { origin: "Remove", content: "old line\n" },
      { origin: "Add", content: "new line\n" },
    ],
  },
];

function client(overrides: Partial<RepoClient> = {}): RepoClient {
  return fakeRepoClient(
    {
      listOpenRepos: async () => ({ entries: [{ path: "/repos/a", workspaceId: null }], activePath: "/repos/a" }),
      openRepo: async (path: string) => path,
      persistOpenRepos: async () => {},
      getStatus: async () => [
        { path: "src/work.ts", oldPath: null, staged: false, kind: "Modified" },
        { path: "notes.md", oldPath: null, staged: true, kind: "New" },
      ],
      getCommitGraph: async () => graphPage(commits(5)),
      listBranches: async () => [
        { name: "main", isCurrent: true, upstream: "origin/main", ahead: 0, behind: 0 },
        { name: "topic", isCurrent: false, upstream: null, ahead: null, behind: null },
      ],
      listStashes: async () => [],
      listRemotes: async () => [
        { name: "origin", fetchUrl: "https://example.com/r.git", pushUrl: null, authMode: null, authUsername: null },
      ],
      listRemoteBranches: async () => ["main"],
      getWorkingDiff: async () => hunks,
      getCommitDiff: async () => hunks,
      getCommitFiles: async () => commitFiles("src/work.ts", "README.md"),
      ...overrides,
    },
    "empty",
  );
}

async function expectNoSeriousViolations() {
  expect(await seriousViolations()).toEqual([]);
}

async function openWorkspace() {
  const view = render(<App client={client()} />);
  await screen.findByRole("tab", { name: "a" });
  await waitFor(() => expect(view.container.querySelector(`[data-commit-id="${id(1)}"]`)).not.toBeNull());
  await screen.findByRole("treeitem", { name: /origin/ });
  return view;
}

function history() {
  return screen.getByRole("listbox", { name: "Commit history" });
}

describe("accessibility (axe)", () => {
  it("the workspace with the changes, their diff and the commit box", async () => {
    await openWorkspace();
    fireEvent.click(within(history()).getByRole("option", { name: /Uncommitted changes/ }));
    await screen.findByRole("listbox", { name: "Unstaged changes" });
    await screen.findByRole("textbox", { name: "Commit message" });
    await screen.findAllByText(/unchanged/);
    await expectNoSeriousViolations();
  });

  it("the workspace with a commit and its diff", async () => {
    await openWorkspace();
    fireEvent.click(within(history()).getByRole("option", { name: /Commit 1/ }));
    await screen.findByText("README.md");
    await screen.findAllByText(/unchanged/);
    await expectNoSeriousViolations();
  });

  it("the command palette and a branch's menu", async () => {
    await openWorkspace();
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    await screen.findByRole("combobox", { name: "Command palette" });
    await expectNoSeriousViolations();
    fireEvent(screen.getByRole("combobox", { name: "Command palette" }).closest("dialog")!, new Event("close"));
    await waitFor(() => expect(screen.queryByRole("combobox", { name: "Command palette" })).toBeNull());

    fireEvent.contextMenu(await screen.findByRole("treeitem", { name: "topic" }));
    await screen.findByRole("menu");
    await expectNoSeriousViolations();
  });

  it("every page of Preferences", async () => {
    await openWorkspace();
    fireEvent.click(screen.getByRole("button", { name: "Preferences" }));
    const dialog = screen.getByRole("dialog", { name: "Preferences" });
    for (const tab of within(dialog).getAllByRole("tab")) {
      fireEvent.click(tab);
      await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
      expect(await seriousViolations(), tab.textContent ?? "").toEqual([]);
    }
  });

  it("a form dialog: Reset", async () => {
    render(<ResetDialog branch="main" shortId="abc1234" onReset={vi.fn()} onCancel={vi.fn()} />);
    await screen.findByRole("dialog", { name: /Reset/ });
    await expectNoSeriousViolations();
  });

  it("a confirmation dialog", async () => {
    render(
      <ConfirmDialog
        title="Delete branch topic?"
        message={<p>The branch isn't merged into main.</p>}
        confirmLabel="Delete"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    );
    await screen.findByRole("dialog", { name: "Delete branch topic?" });
    await expectNoSeriousViolations();
  });

  it("the operation log", async () => {
    const entry = {
      id: 1,
      name: "Push",
      target: "origin",
      params: [{ name: "Force", value: "no" }],
      startedAt: Date.UTC(2026, 10, 13, 12, 0, 0),
      durationMs: 1500,
      outcome: "Failed" as const,
      message: "rejected",
      errorKind: null,
      transferError: "NonFastForward" as const,
      remoteFailures: [],
      runs: [{ program: "/repo/.git/hooks/pre-push", args: [], output: "ok\n", status: "Succeeded" as const }],
      rerun: null,
    };
    const repoClient = fakeRepoClient({
      listOperations: async () => ({ repo: "/key/repo", entries: [entry], hasMore: false }),
      subscribeOperationLog: () => () => {},
    });
    render(<OperationLogDialog client={repoClient} repoPath="/repo" focus="latest" onClose={vi.fn()} />);
    await screen.findByRole("region", { name: "Operation details" });
    await expectNoSeriousViolations();
  });

  describe("the merge editor", () => {
    const segments: ConflictSegment[] = [
      { kind: "Clean", content: "line one\n" },
      { kind: "Conflict", ours: "main two\n", base: "line two\n", theirs: "feature two\n" },
      { kind: "Clean", content: "line three\n" },
    ];

    it.each([["panes"], ["blocks"]])("in its %s view", async (view) => {
      localStorage.setItem("mergeEditor.view", view);
      const repoClient = fakeRepoClient({ getConflictHunks: async () => segments }, "empty");
      render(
        <ConflictResolutionPane
          repoPath="/repo"
          client={repoClient}
          path="shared.txt"
          onResolve={vi.fn()}
          onResolveAddDelete={vi.fn()}
        />,
      );
      await screen.findByRole("button", { name: "Save resolution" });
      await screen.findAllByText(/line three/);
      await expectNoSeriousViolations();
    });
  });
});
