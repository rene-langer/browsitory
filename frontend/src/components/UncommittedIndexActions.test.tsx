import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useState } from "react";
import type { RepoClient, StatusEntry } from "../ipc/RepoClient";
import { WorkspaceActionsContext, type WorkspaceActions } from "../state/useWorkspaceActions";
import { testWorkspaceActions } from "../test/workspaceActions";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { DiffPane, type DiscardRequest } from "./DiffPane";

// The working tree's index actions (#1394, #1399) and its conflicts' batch resolution (#1395).

function Pane({
  status,
  actions = {},
  selectionBusyReason = null,
}: {
  status: StatusEntry[];
  actions?: Partial<WorkspaceActions>;
  selectionBusyReason?: string | null;
}) {
  const [discardRequest, setDiscardRequest] = useState<DiscardRequest | null>(null);
  const client: RepoClient = fakeRepoClient(
    { getWorkingDiff: async () => [], getConflictHunks: async () => [] },
    "empty",
  );
  return (
    <WorkspaceActionsContext.Provider value={testWorkspaceActions(actions)}>
      <DiffPane
        repoPath="/repo"
        client={client}
        selectedRow="uncommitted"
        status={status}
        mergeMessage={null}
        rebaseProgress={null}
        discardRequest={discardRequest}
        onDiscardRequestChange={setDiscardRequest}
        selectionBusyReason={selectionBusyReason}
      />
    </WorkspaceActionsContext.Provider>
  );
}

const file = (path: string, more: Partial<StatusEntry> = {}): StatusEntry => ({
  path,
  oldPath: null,
  staged: false,
  kind: "Modified",
  ...more,
});

// A file's row label (`path (Kind)`, #639); the first match is the unstaged row.
const header = (path: string) =>
  screen.getAllByText(
    (_, element) =>
      element?.tagName === "SPAN" &&
      element.closest('[role="option"]') !== null &&
      (element.textContent ?? "").startsWith(`${path} (`),
  )[0];
const selectionBar = (name = "Selected unstaged files") => screen.getByRole("group", { name });
const openMenu = (path: string) => {
  fireEvent.click(screen.getByRole("button", { name: `Actions for ${path}` }));
  return screen.getByRole("menu");
};

describe("a file's index actions (#1394, #1399)", () => {
  it("ignores an untracked file on this computer only, with the Ignore items' patterns", () => {
    const onExcludePaths = vi.fn();
    const onIgnorePath = vi.fn();
    render(<Pane status={[file("logs/run.log", { kind: "New" })]} actions={{ onExcludePaths, onIgnorePath }} />);

    const menu = openMenu("logs/run.log");
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Ignore on this computer only" }));
    const submenu = screen.getByRole("menu", { name: "Ignore on this computer only" });
    fireEvent.click(within(submenu).getByRole("menuitem", { name: "Ignore all *.log" }));

    expect(onExcludePaths).toHaveBeenCalledWith(["*.log"]);
    expect(onIgnorePath).not.toHaveBeenCalled();
  });

  it("stops tracking a file after the dialog, ignoring it in .gitignore", () => {
    const onStopTracking = vi.fn();
    render(<Pane status={[file(".env")]} actions={{ onStopTracking }} />);

    fireEvent.click(within(openMenu(".env")).getByRole("menuitem", { name: "Stop tracking…" }));
    expect(onStopTracking).not.toHaveBeenCalled();
    const dialog = screen.getByRole("dialog", { name: "Stop tracking .env" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop tracking" }));

    expect(onStopTracking).toHaveBeenCalledWith([".env"], { file: "Shared", patterns: ["/.env"] });
    expect(screen.queryByRole("dialog", { name: "Stop tracking .env" })).toBeNull();
  });

  it("marks a file executable or not executable, by its index mode", () => {
    const onSetExecutable = vi.fn();
    render(
      <Pane
        status={[file("run.sh", { indexExecutable: false }), file("tool", { staged: true, indexExecutable: true })]}
        actions={{ onSetExecutable }}
      />,
    );

    fireEvent.click(within(openMenu("run.sh")).getByRole("menuitem", { name: "Mark as executable" }));
    expect(onSetExecutable).toHaveBeenLastCalledWith(["run.sh"], true);
    fireEvent.click(within(openMenu("tool")).getByRole("menuitem", { name: "Mark as not executable" }));
    expect(onSetExecutable).toHaveBeenLastCalledWith(["tool"], false);
  });

  it("offers none of them without their actions", () => {
    render(<Pane status={[file("run.sh", { indexExecutable: false }), file("new.log", { kind: "New" })]} />);
    const names = within(openMenu("run.sh"))
      .getAllByRole("menuitem")
      .map((item) => item.textContent);
    expect(names).not.toContain("Stop tracking…");
    expect(names).not.toContain("Mark as executable");
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    const untrackedNames = within(openMenu("new.log"))
      .getAllByRole("menuitem")
      .map((item) => item.textContent);
    expect(untrackedNames).not.toContain("Ignore on this computer only");
  });
});

describe("a selection's index actions (#1394, #1399)", () => {
  const files = [
    file("a.txt", { indexExecutable: false }),
    file("b.log", { kind: "New" }),
    file("c.sh", { indexExecutable: true }),
  ];
  const selectAll = () => fireEvent.keyDown(screen.getByRole("listbox", { name: "Unstaged changes" }), { key: "a", ctrlKey: true });

  it("ignores the untracked files on this computer only", () => {
    const onExcludePaths = vi.fn();
    const onIgnorePaths = vi.fn();
    render(<Pane status={files} actions={{ onExcludePaths, onIgnorePaths }} />);
    selectAll();

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Ignore 1 untracked file on this computer only" }));

    expect(onExcludePaths).toHaveBeenCalledWith(["/b.log"]);
    expect(onIgnorePaths).not.toHaveBeenCalled();
  });

  it("stops tracking the tracked files after one dialog listing them", () => {
    const onStopTracking = vi.fn();
    render(<Pane status={files} actions={{ onStopTracking }} />);
    selectAll();

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Stop tracking 2 files…" }));
    const dialog = screen.getByRole("dialog", { name: "Stop tracking 2 files" });
    const list = within(dialog).getByRole("list", { name: "Files to stop tracking" });
    expect(within(list).getAllByRole("listitem").map((item) => item.textContent)).toEqual(["a.txt", "c.sh"]);
    fireEvent.click(within(dialog).getByRole("radio", { name: "This computer only (.git/info/exclude)" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop tracking" }));

    expect(onStopTracking).toHaveBeenCalledWith(["a.txt", "c.sh"], { file: "Local", patterns: ["/a.txt", "/c.sh"] });
  });

  it("marks the files that aren't executable as executable, and the others not", () => {
    const onSetExecutable = vi.fn();
    render(<Pane status={files} actions={{ onSetExecutable }} />);
    selectAll();

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Mark 1 file as executable" }));
    expect(onSetExecutable).toHaveBeenLastCalledWith(["a.txt"], true);
    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Mark 1 file as not executable" }));
    expect(onSetExecutable).toHaveBeenLastCalledWith(["c.sh"], false);
  });

  it("offers them in a selected row's menu too", () => {
    const onSetExecutable = vi.fn();
    render(<Pane status={files} actions={{ onSetExecutable, onStopTracking: vi.fn() }} />);
    selectAll();

    const menu = openMenu("c.sh");
    expect(within(menu).getByRole("menuitem", { name: "Stop tracking 2 files…" })).toBeInTheDocument();
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Mark 1 file as executable" }));
    expect(onSetExecutable).toHaveBeenCalledWith(["a.txt"], true);
  });
});

describe("a selection of conflicted files (#1395)", () => {
  const files = [
    file("lock.json", { kind: "Conflicted" }),
    file("gen.ts", { kind: "Conflicted" }),
    file("link", { kind: "Conflicted" }),
    file("other.txt"),
  ];
  const selectConflicts = () => {
    fireEvent.click(header("lock.json"));
    fireEvent.click(header("link"), { shiftKey: true });
  };

  it("uses ours for every selected conflicted file after one confirmation", async () => {
    const onResolveWholeFiles = vi.fn(async () => ({ leftOut: [] }));
    render(<Pane status={files} actions={{ onResolveWholeFiles }} />);
    selectConflicts();

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Use ours for 3 files" }));
    expect(onResolveWholeFiles).not.toHaveBeenCalled();
    const dialog = screen.getByRole("dialog", { name: "Use ours for 3 files" });
    const list = within(dialog).getByRole("list", { name: "Conflicted files" });
    expect(within(list).getAllByRole("listitem").map((item) => item.textContent)).toEqual(["lock.json", "gen.ts", "link"]);
    expect(dialog).toHaveTextContent("Undo can't bring them back");
    expect(dialog).toHaveTextContent("Abort");
    fireEvent.click(within(dialog).getByRole("button", { name: "Use ours for 3 files" }));

    expect(onResolveWholeFiles).toHaveBeenCalledWith(["lock.json", "gen.ts", "link"], "Ours");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Use ours for 3 files" })).toBeNull());
    expect(screen.queryByText(/left out/)).toBeNull();
  });

  it("names the files it left out because their conflict needs git", async () => {
    const onResolveWholeFiles = vi.fn(async () => ({ leftOut: ["link"] }));
    render(<Pane status={files} actions={{ onResolveWholeFiles }} />);
    selectConflicts();

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Use theirs for 3 files" }));
    const dialog = screen.getByRole("dialog", { name: "Use theirs for 3 files" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Use theirs for 3 files" }));

    expect(onResolveWholeFiles).toHaveBeenCalledWith(["lock.json", "gen.ts", "link"], "Theirs");
    expect(
      await screen.findByText(
        "link was left out: a symbolic link or submodule conflict needs git. Resolve it on the command line.",
      ),
    ).toBeInTheDocument();
  });

  it("names several left-out files", async () => {
    const onResolveWholeFiles = vi.fn(async () => ({ leftOut: ["gen.ts", "link"] }));
    render(<Pane status={files} actions={{ onResolveWholeFiles }} />);
    selectConflicts();
    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Use ours for 3 files" }));
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Use ours for 3 files" }));

    expect(
      await screen.findByText(
        "2 files were left out because a symbolic link or submodule conflict needs git: gen.ts, link. " +
          "Resolve them on the command line.",
      ),
    ).toBeInTheDocument();
  });

  it("marks the selected files resolved, and asks once about the ones that still hold markers", async () => {
    const onMarkResolvedPaths = vi.fn(async (paths: string[], force: boolean) => (force ? [] : paths.slice(1)));
    render(<Pane status={files} actions={{ onMarkResolvedPaths }} />);
    selectConflicts();

    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Mark 3 files resolved" }));
    expect(onMarkResolvedPaths).toHaveBeenCalledWith(["lock.json", "gen.ts", "link"], false);
    const dialog = await screen.findByRole("dialog", { name: "Mark resolved" });
    expect(dialog).toHaveTextContent("2 files still contain conflict markers: gen.ts, link. Mark them resolved anyway?");
    fireEvent.click(within(dialog).getByRole("button", { name: "Mark resolved" }));

    expect(onMarkResolvedPaths).toHaveBeenLastCalledWith(["gen.ts", "link"], true);
    expect(onMarkResolvedPaths).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Mark resolved" })).toBeNull());
  });

  it("asks nothing when no markers remain, and nothing more on Cancel", async () => {
    const onMarkResolvedPaths = vi.fn(async (paths: string[]) => (paths.length === 1 ? paths : []));
    render(<Pane status={files} actions={{ onMarkResolvedPaths }} />);
    selectConflicts();
    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Mark 3 files resolved" }));
    await waitFor(() => expect(onMarkResolvedPaths).toHaveBeenCalledTimes(1));
    expect(screen.queryByRole("dialog", { name: "Mark resolved" })).toBeNull();

    fireEvent.click(header("gen.ts"));
    fireEvent.click(header("link"), { ctrlKey: true });
    fireEvent.click(within(selectionBar()).getByRole("button", { name: "Mark 2 files resolved" }));
    await waitFor(() => expect(onMarkResolvedPaths).toHaveBeenCalledTimes(2));
    expect(screen.queryByRole("dialog", { name: "Mark resolved" })).toBeNull();
  });

  it("offers them in a selected conflicted row's menu", () => {
    const onResolveWholeFiles = vi.fn(async () => ({ leftOut: [] }));
    render(<Pane status={files} actions={{ onResolveWholeFiles, onMarkResolvedPaths: vi.fn(async () => []) }} />);
    selectConflicts();

    const menu = openMenu("gen.ts");
    expect(within(menu).getByRole("menuitem", { name: "Mark 3 files resolved" })).toBeInTheDocument();
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Use theirs for 3 files" }));
    expect(screen.getByRole("dialog", { name: "Use theirs for 3 files" })).toBeInTheDocument();
  });

  it("counts only the conflicted files of a mixed selection, and disables them while busy", () => {
    render(
      <Pane
        status={files}
        actions={{ onResolveWholeFiles: vi.fn(), onMarkResolvedPaths: vi.fn() }}
        selectionBusyReason="Another action is in progress."
      />,
    );
    fireEvent.keyDown(screen.getByRole("listbox", { name: "Unstaged changes" }), { key: "a", ctrlKey: true });

    const ours = within(selectionBar()).getByRole("button", { name: "Use ours for 3 files" });
    expect(ours).toBeDisabled();
    expect(ours).toHaveAttribute("title", "Another action is in progress.");
    expect(within(selectionBar()).getByRole("button", { name: "Mark 3 files resolved" })).toBeDisabled();
  });

  it("offers no conflict actions without their workspace actions", () => {
    render(<Pane status={files} />);
    selectConflicts();
    expect(within(selectionBar()).queryByRole("button", { name: /^Use ours/ })).toBeNull();
    expect(within(selectionBar()).queryByRole("button", { name: /resolved$/ })).toBeNull();
    expect(screen.queryByRole("button", { name: "Resolve all…" })).toBeNull();
  });
});

describe("Resolve all… on the conflicts (#1395)", () => {
  const files = [file("lock.json", { kind: "Conflicted" }), file("gen.ts", { kind: "Conflicted" }), file("other.txt")];

  it("opens a dialog listing every conflict, with one side for all of them", async () => {
    const onResolveWholeFiles = vi.fn(async () => ({ leftOut: [] }));
    render(<Pane status={files} actions={{ onResolveWholeFiles }} />);

    const conflicts = screen.getByRole("group", { name: /^Conflicts \(2\)/ });
    fireEvent.click(within(conflicts).getByRole("button", { name: "Resolve all…" }));
    const dialog = screen.getByRole("dialog", { name: "Resolve all conflicts" });
    const list = within(dialog).getByRole("list", { name: "Conflicted files" });
    expect(within(list).getAllByRole("listitem").map((item) => item.textContent)).toEqual(["lock.json", "gen.ts"]);
    expect(dialog).toHaveTextContent("Undo can't bring them back");
    expect(within(dialog).getByRole("button", { name: "Use ours for all 2 files" })).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Use theirs for all 2 files" }));

    expect(onResolveWholeFiles).toHaveBeenCalledWith(["lock.json", "gen.ts"], "Theirs");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Resolve all conflicts" })).toBeNull());
  });

  it("cancels without resolving, and is disabled while busy", () => {
    const onResolveWholeFiles = vi.fn();
    const { unmount } = render(<Pane status={files} actions={{ onResolveWholeFiles }} />);
    fireEvent.click(screen.getByRole("button", { name: "Resolve all…" }));
    fireEvent.click(within(screen.getByRole("dialog", { name: "Resolve all conflicts" })).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog", { name: "Resolve all conflicts" })).toBeNull();
    expect(onResolveWholeFiles).not.toHaveBeenCalled();
    unmount();

    render(<Pane status={files} actions={{ onResolveWholeFiles }} selectionBusyReason="Another action is in progress." />);
    const button = screen.getByRole("button", { name: "Resolve all…" });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute("title", "Another action is in progress.");
  });
});
