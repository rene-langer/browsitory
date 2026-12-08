import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { RepoClient, TreeEntry, TreeListing } from "../ipc/RepoClient";
import { CommitTreeBrowser } from "./CommitTreeBrowser";
import { DiffPane } from "./DiffPane";
import { NO_HEAD_INFO } from "./diffPaneShared";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { WorkspaceActionsContext, type WorkspaceActions } from "../state/useWorkspaceActions";
import { testWorkspaceActions } from "../test/workspaceActions";

// "All files" at HEAD: Stop tracking… and the executable mark (#1394, #1399).

const HEAD = "0123456789abcdef0123456789abcdef01234567";
const OLDER = "89abcdef0123456789abcdef0123456789abcdef";

const entry = (path: string, kind: TreeEntry["kind"]): TreeEntry => ({
  path,
  name: path.split("/").pop()!,
  kind,
  size: kind === "Folder" ? null : 1,
});

const ROOT: TreeListing = {
  entries: [
    entry("build", "Folder"),
    entry("README.txt", "File"),
    entry("run.sh", "Executable"),
    entry("latest", "Symlink"),
    entry("vendor", "Submodule"),
  ],
  truncated: false,
};

function client(): RepoClient {
  return fakeRepoClient(
    {
      getCommitTree: async (_repo: string, _commit: string, dir: string) => (dir === "" ? ROOT : { entries: [], truncated: false }),
      getFileAtCommit: async () => ({ kind: "Text", size: 1, text: "x" }),
      getCommitFiles: async () => ({ files: [], renamesSkipped: false }),
    },
    "empty",
  );
}

const row = (name: RegExp) => screen.getByRole("treeitem", { name });
function menuOf(name: RegExp): string[] {
  act(() => row(name).focus());
  fireEvent.keyDown(row(name), { key: "F10", shiftKey: true });
  const menu = screen.queryByRole("menu");
  return menu === null ? [] : within(menu).getAllByRole("menuitem").map((item) => item.textContent ?? "");
}
const closeMenu = () => {
  const menu = screen.queryByRole("menu");
  if (menu !== null) fireEvent.keyDown(menu, { key: "Escape" });
};

describe("CommitTreeBrowser index actions (#1394, #1399)", () => {
  const indexActions = () => ({ onStopTracking: vi.fn(), onSetExecutable: vi.fn(), blockedReason: null as string | null });

  async function renderTree(actions: ReturnType<typeof indexActions> | undefined) {
    render(
      <CommitTreeBrowser repoPath="/repo" client={client()} commitId={HEAD} onSelectRow={vi.fn()} indexActions={actions} />,
    );
    await screen.findByRole("treeitem", { name: /^README\.txt/ });
  }

  it("offers Stop tracking… and the mark that applies on a file row's menu", async () => {
    const actions = indexActions();
    await renderTree(actions);

    expect(menuOf(/^README\.txt/)).toEqual(["Stop tracking…", "Mark as executable"]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as executable" }));
    expect(actions.onSetExecutable).toHaveBeenCalledWith(["README.txt"], true);

    expect(menuOf(/^run\.sh/)).toEqual(["Stop tracking…", "Mark as not executable"]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as not executable" }));
    expect(actions.onSetExecutable).toHaveBeenLastCalledWith(["run.sh"], false);
  });

  it("offers no mark on a symbolic link, and nothing on a submodule", async () => {
    await renderTree(indexActions());
    expect(menuOf(/^latest/)).toEqual(["Stop tracking…"]);
    closeMenu();
    expect(menuOf(/^vendor/)).toEqual([]);
  });

  it("stops tracking a file after the dialog", async () => {
    const actions = indexActions();
    await renderTree(actions);
    menuOf(/^README\.txt/);
    fireEvent.click(screen.getByRole("menuitem", { name: "Stop tracking…" }));

    const dialog = screen.getByRole("dialog", { name: "Stop tracking README.txt" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop tracking" }));

    expect(actions.onStopTracking).toHaveBeenCalledWith(["README.txt"], { file: "Shared", patterns: ["/README.txt"] });
  });

  it("stops tracking a folder and everything in it from the folder's menu", async () => {
    const actions = indexActions();
    await renderTree(actions);

    expect(menuOf(/^build/)).toEqual(["Stop tracking…"]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Stop tracking…" }));
    const dialog = screen.getByRole("dialog", { name: "Stop tracking build/" });
    fireEvent.click(within(dialog).getByRole("checkbox", { name: "Also ignore them" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop tracking" }));

    expect(actions.onStopTracking).toHaveBeenCalledWith(["build"], null);
  });

  it("disables them while repository actions are blocked", async () => {
    await renderTree({ ...indexActions(), blockedReason: "A rebase is in progress." });
    menuOf(/^README\.txt/);
    const item = screen.getByRole("menuitem", { name: "Mark as executable" });
    expect(item).toHaveAttribute("aria-disabled", "true");
  });

  it("offers nothing without them", async () => {
    await renderTree(undefined);
    expect(menuOf(/^README\.txt/)).toEqual([]);
    expect(menuOf(/^build/)).toEqual([]);
  });
});

describe("All files offers the index actions at HEAD only (#1394, #1399)", () => {
  function renderCommit(commitId: string, actions: Partial<WorkspaceActions>) {
    return render(
      <WorkspaceActionsContext.Provider value={testWorkspaceActions(actions)}>
        <DiffPane
          repoPath="/repo"
          client={client()}
          selectedRow={{ commitId }}
          status={[]}
          mergeMessage={null}
          rebaseProgress={null}
          headInfo={{ ...NO_HEAD_INFO, headId: HEAD }}
          discardRequest={null}
          onDiscardRequestChange={() => {}}
        />
      </WorkspaceActionsContext.Provider>,
    );
  }

  it("offers them on HEAD's files", async () => {
    const onSetExecutable = vi.fn();
    renderCommit(HEAD, { onSetExecutable, onStopTracking: vi.fn() });
    fireEvent.click(await screen.findByRole("button", { name: "All files" }));
    await screen.findByRole("treeitem", { name: /^README\.txt/ });

    expect(menuOf(/^README\.txt/)).toEqual(["Stop tracking…", "Mark as executable"]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as executable" }));
    expect(onSetExecutable).toHaveBeenCalledWith(["README.txt"], true);
  });

  it("offers none of them on an older commit's files", async () => {
    renderCommit(OLDER, { onSetExecutable: vi.fn(), onStopTracking: vi.fn() });
    fireEvent.click(await screen.findByRole("button", { name: "All files" }));
    await screen.findByRole("treeitem", { name: /^README\.txt/ });

    expect(menuOf(/^README\.txt/)).toEqual([]);
    expect(menuOf(/^build/)).toEqual([]);
  });
});
