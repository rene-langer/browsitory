import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FileContent, RepoClient, TreeEntry, TreeListing } from "../ipc/RepoClient";
import { CommitTreeBrowser, FILTER_DEBOUNCE_MS } from "./CommitTreeBrowser";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { describedByText } from "../test/describedBy";
import { NO_BLAME } from "../test/blame";
import { ForgeLinksContext, type ForgeLinks } from "../state/forgeLinksContext";

const COMMIT = "0123456789abcdef0123456789abcdef01234567";

const entry = (path: string, kind: TreeEntry["kind"], size: number | null = null): TreeEntry => ({
  path,
  name: path.split("/").pop()!,
  kind,
  size,
});

const FOLDERS: Record<string, TreeListing> = {
  "": {
    entries: [entry("src", "Folder"), entry("README.txt", "File", 12), entry("logo.png", "File", 8), entry("data.bin", "File", 3)],
    truncated: false,
  },
  src: { entries: [entry("src/main.txt", "File", 20)], truncated: false },
};

const CONTENTS: Record<string, FileContent> = {
  "README.txt": { kind: "Text", size: 12, text: "line one\nline two\n" },
  "src/main.txt": { kind: "Text", size: 20, text: "main\n" },
  "logo.png": { kind: "Image", size: 8, base64: "iVBORw0KGgo=", mime: "image/png" },
  "data.bin": { kind: "Binary", size: 3 },
};

function fakeClient(overrides: Partial<RepoClient> = {}) {
  const client = {
    getCommitTree: vi.fn(async (_repo: string, _commit: string, dir: string, filter: string | null) => {
      if (filter !== null) {
        return { entries: [entry("src/main.txt", "File", 20)], truncated: filter === "a" };
      }
      return FOLDERS[dir] ?? { entries: [], truncated: false };
    }),
    getFileAtCommit: vi.fn(async (_repo: string, _commit: string, path: string) => CONTENTS[path]!),
    saveFileVersion: vi.fn(async (): Promise<string | null> => "/home/me/README.txt"),
    getWorkingTreeCompareDiff: vi.fn(async () => []),
    getBlame: vi.fn(async () => NO_BLAME),
  };
  return fakeRepoClient({ ...client, ...overrides }) as typeof client & RepoClient;
}

function renderBrowser(props: Partial<Parameters<typeof CommitTreeBrowser>[0]> = {}) {
  const client = (props.client as ReturnType<typeof fakeClient> | undefined) ?? fakeClient();
  const onRestoreFileVersion = vi.fn();
  const onOpenFileHistory = vi.fn();
  const browser = (more: Partial<Parameters<typeof CommitTreeBrowser>[0]> = {}) => (
    <CommitTreeBrowser
      repoPath="/repo"
      client={client}
      commitId={COMMIT}
      onSelectRow={vi.fn()}
      onOpenFileHistory={onOpenFileHistory}
      onRestoreFileVersion={onRestoreFileVersion}
      {...props}
      {...more}
    />
  );
  const { rerender } = render(browser());
  const rerenderWith = (more: Partial<Parameters<typeof CommitTreeBrowser>[0]>) => rerender(browser(more));
  return { client, onRestoreFileVersion, onOpenFileHistory, rerenderWith };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("CommitTreeBrowser", () => {
  it("lists the root and loads a folder only when it is opened", async () => {
    const { client } = renderBrowser();
    const tree = await screen.findByRole("tree", { name: "Files at 0123456" });
    expect(within(tree).getByRole("treeitem", { name: /README\.txt/ })).toBeInTheDocument();
    expect(client.getCommitTree).toHaveBeenCalledWith("/repo", COMMIT, "", null);
    expect(client.getCommitTree).not.toHaveBeenCalledWith("/repo", COMMIT, "src", null);

    fireEvent.click(within(tree).getByRole("treeitem", { name: "src" }));
    expect(await screen.findByRole("treeitem", { name: /main\.txt/ })).toBeInTheDocument();
    expect(client.getCommitTree).toHaveBeenCalledWith("/repo", COMMIT, "src", null);
    expect(screen.getByRole("treeitem", { name: /^src/ })).toHaveAttribute("aria-expanded", "true");

    // Closing and reopening doesn't load it again.
    fireEvent.click(within(tree).getByRole("treeitem", { name: "src" }));
    fireEvent.click(within(tree).getByRole("treeitem", { name: "src" }));
    expect(client.getCommitTree.mock.calls.filter((call) => call[2] === "src")).toHaveLength(1);
  });

  it("shows each file's size in the same format as the rest of the app (#1060)", async () => {
    const client = fakeClient({
      getCommitTree: vi.fn(async () => ({ entries: [entry("big.bin", "File", 2048), entry("tiny.txt", "File", 1)], truncated: false })),
    });
    renderBrowser({ client });
    expect(await screen.findByRole("treeitem", { name: /^big\.bin\s*2\.0 KB$/ })).toBeInTheDocument();
    expect(screen.getByRole("treeitem", { name: /^tiny\.txt\s*1 B$/ })).toBeInTheDocument();
  });

  it("searches the whole tree after typing stops, and says when matches were cut off", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { client } = renderBrowser();
    await screen.findByRole("tree");
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter files" }), { target: { value: "ma" } });
    expect(client.getCommitTree).not.toHaveBeenCalledWith("/repo", COMMIT, "", "ma");
    await act(async () => {
      vi.advanceTimersByTime(FILTER_DEBOUNCE_MS);
    });
    await waitFor(() => expect(client.getCommitTree).toHaveBeenCalledWith("/repo", COMMIT, "", "ma"));
    expect(await screen.findByRole("treeitem", { name: /src\/main\.txt/ })).toBeInTheDocument();
    expect(screen.queryByText(/Showing the first/)).not.toBeInTheDocument();

    fireEvent.change(screen.getByRole("searchbox", { name: "Filter files" }), { target: { value: "a" } });
    await act(async () => {
      vi.advanceTimersByTime(FILTER_DEBOUNCE_MS);
    });
    expect(await screen.findByText(/Showing the first 1 matches/)).toBeInTheDocument();
  });

  it("shows a text file's lines read-only", async () => {
    const { client } = renderBrowser();
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    const content = await screen.findByRole("region", { name: "Content of README.txt" });
    expect(client.getFileAtCommit).toHaveBeenCalledWith("/repo", COMMIT, "README.txt");
    expect(within(content).getByText("line one")).toBeInTheDocument();
    expect(within(content).getByText("line two")).toBeInTheDocument();
    expect(within(content).queryByRole("textbox")).not.toBeInTheDocument();
  });

  it("shows an image, and a notice instead of a binary or too large file", async () => {
    const client = fakeClient();
    renderBrowser({ client });
    fireEvent.click(await screen.findByRole("treeitem", { name: /logo\.png/ }));
    expect(await screen.findByRole("img", { name: "logo.png at 0123456" })).toHaveAttribute(
      "src",
      "data:image/png;base64,iVBORw0KGgo=",
    );

    fireEvent.click(screen.getByRole("treeitem", { name: /data\.bin/ }));
    expect(await screen.findByText(/Binary file \(3 B\), not shown/)).toBeInTheDocument();

    client.getFileAtCommit.mockResolvedValueOnce({ kind: "TooLarge", size: 5 * 1024 * 1024 });
    fireEvent.click(screen.getByRole("treeitem", { name: /README\.txt/ }));
    expect(await screen.findByText(/too large to show here \(5\.0 MB\)/)).toBeInTheDocument();
  });

  it("restores a version after confirming, and not while the repository is busy", async () => {
    const { onRestoreFileVersion } = renderBrowser();
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Restore…" }));
    const dialog = screen.getByRole("dialog", { name: "Restore README.txt" });
    expect(dialog).toHaveTextContent("Replace README.txt in the working tree with its version from 0123456?");
    fireEvent.click(within(dialog).getByRole("button", { name: "Restore" }));
    expect(onRestoreFileVersion).toHaveBeenCalledWith(COMMIT, "README.txt");
  });

  it("disables Restore with the reason while repository actions are blocked", async () => {
    const { onRestoreFileVersion } = renderBrowser({ restoreBlockedReason: "A merge is in progress." });
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    const restore = await screen.findByRole("button", { name: "Restore…" });
    expect(restore).toHaveAttribute("aria-disabled", "true");
    expect(restore).toHaveAccessibleDescription("A merge is in progress.");
    fireEvent.click(restore);
    expect(onRestoreFileVersion).not.toHaveBeenCalled();
  });

  it("says why the open Restore confirmation can't restore once the repository is busy (#748)", async () => {
    const { onRestoreFileVersion, rerenderWith } = renderBrowser();
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Restore…" }));
    rerenderWith({ restoreBlockedReason: "A merge is in progress." });
    const dialog = screen.getByRole("dialog", { name: "Restore README.txt" });
    const confirm = within(dialog).getByRole("button", { name: "Restore" });
    expect(confirm).toBeDisabled();
    expect(describedByText(confirm)).toBe("A merge is in progress.");
    fireEvent.click(confirm);
    expect(onRestoreFileVersion).not.toHaveBeenCalled();
  });

  it("saves a version and says where; a cancelled dialog says nothing", async () => {
    const { client } = renderBrowser();
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Save as…" }));
    expect(await screen.findByText("Saved to /home/me/README.txt")).toBeInTheDocument();
    expect(client.saveFileVersion).toHaveBeenCalledWith("/repo", COMMIT, "README.txt");

    client.saveFileVersion.mockResolvedValueOnce(null);
    fireEvent.click(screen.getByRole("button", { name: "Save as…" }));
    await waitFor(() => expect(client.saveFileVersion).toHaveBeenCalledTimes(2));
    expect(screen.queryByText(/Saved to/)).not.toBeInTheDocument();
  });

  it("shows a failed save next to the file, which stays, with no Retry that reloads it (#1280)", async () => {
    const saveFileVersion = vi.fn().mockRejectedValue(new Error("Permission denied"));
    const { client } = renderBrowser({ client: fakeClient({ saveFileVersion }) });
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    await screen.findByText("line two");
    fireEvent.click(screen.getByRole("button", { name: "Save as…" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Couldn't save README.txt: Permission denied");
    expect(within(alert).queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();
    expect(screen.getByText("line two")).toBeInTheDocument();

    fireEvent.click(within(alert).getByRole("button", { name: "Dismiss error" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByText("line two")).toBeInTheDocument();
    expect(client.getFileAtCommit).toHaveBeenCalledTimes(1);
  });

  it("shows a failed save while comparing, and never in place of the file afterwards (#1280)", async () => {
    const saveFileVersion = vi.fn().mockRejectedValue(new Error("Permission denied"));
    renderBrowser({ client: fakeClient({ saveFileVersion }) });
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    await screen.findByText("line two");
    fireEvent.click(screen.getByRole("button", { name: "Compare with working tree" }));
    fireEvent.click(screen.getByRole("button", { name: "Save as…" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't save README.txt: Permission denied");

    fireEvent.click(screen.getByRole("button", { name: "Compare with working tree" }));
    expect(await screen.findByText("line two")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();
  });

  it("compares the file with the working tree and opens its history", async () => {
    const { client, onOpenFileHistory } = renderBrowser();
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Compare with working tree" }));
    await waitFor(() =>
      expect(client.getWorkingTreeCompareDiff).toHaveBeenCalledWith("/repo", COMMIT, "README.txt", null, {
        ignoreWhitespace: false,
        contextLines: 3,
        algorithm: "Default",
      }),
    );
    expect(screen.getByRole("button", { name: "Compare with working tree" })).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByRole("button", { name: "History" }));
    expect(onOpenFileHistory).toHaveBeenCalledWith("README.txt");
  });

  it("opens a folder's history from its row and from a file's header (#447)", async () => {
    const onOpenFolderHistory = vi.fn();
    renderBrowser({ onOpenFolderHistory });
    const tree = await screen.findByRole("tree");

    fireEvent.click(within(tree).getByRole("button", { name: "History of folder src" }));
    expect(onOpenFolderHistory).toHaveBeenCalledWith("src");
    // The folder stays closed: the history button is not the row's toggle.
    expect(screen.getByRole("treeitem", { name: /^src/ })).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(within(tree).getByRole("treeitem", { name: "src" }));
    fireEvent.click(await screen.findByRole("treeitem", { name: /main\.txt/ }));
    await screen.findByText("main");
    const header = screen.getByRole("region", { name: `src/main.txt at 0123456` });
    fireEvent.click(within(header).getByRole("button", { name: "History of folder src" }));
    expect(onOpenFolderHistory).toHaveBeenCalledTimes(2);
  });

  it("opens the history of lines selected in a text file at this commit (#447)", async () => {
    const onOpenLineHistory = vi.fn();
    renderBrowser({ onOpenLineHistory });
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    await screen.findByText("line two");
    expect(screen.getByRole("button", { name: "History of selected lines of README.txt" })).toHaveAttribute("aria-disabled", "true");

    const range = document.createRange();
    range.selectNodeContents(document.querySelector('[data-line-number="2"]')!);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    act(() => {
      document.dispatchEvent(new Event("selectionchange"));
    });

    // The button mounts with the file's lines, but the effect that subscribes it to
    // `selectionchange` can still be pending when `findByText` resolves (#712). It reads the
    // selection when it runs, so wait for the label instead of reading it at once.
    fireEvent.click(await screen.findByRole("button", { name: "History of line 2 of README.txt" }));
    expect(onOpenLineHistory).toHaveBeenCalledWith("README.txt", COMMIT, 2, 2);
  });

  it("offers Retry when a folder fails to load", async () => {
    const getCommitTree = vi.fn().mockRejectedValueOnce(new Error("boom")).mockResolvedValue(FOLDERS[""]);
    renderBrowser({ client: fakeClient({ getCommitTree }) });
    fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
    expect(await screen.findByRole("treeitem", { name: /README\.txt/ })).toBeInTheDocument();
  });
});

// #1240: the Files tab is a WAI-ARIA tree like the Branches section (#143): one Tab stop, arrow
// keys between the rows, Left/Right to close and open folders, typeahead, and its rows' own
// buttons out of the Tab order, with a menu equivalent.
describe("CommitTreeBrowser as an ARIA tree (#1240)", () => {
  /** Fires `key` on the focused element, as a key press does. */
  function press(key: string, init: Partial<KeyboardEventInit> = {}) {
    const target = document.activeElement;
    if (target === null) throw new Error("nothing focused");
    fireEvent.keyDown(target, { key, ...init });
  }

  const row = (name: string | RegExp) => screen.getByRole("treeitem", { name });
  const focusRow = (name: string | RegExp) => act(() => row(name).focus());
  const tabStops = () =>
    within(screen.getByRole("tree"))
      .getAllByRole("treeitem")
      .filter((element) => element.getAttribute("tabindex") === "0");

  const README = /^README\.txt/;
  const LOGO = /^logo\.png/;
  const DATA = /^data\.bin/;
  const MAIN = /^main\.txt/;

  async function renderLoaded(props: Partial<Parameters<typeof CommitTreeBrowser>[0]> = {}) {
    const rendered = renderBrowser(props);
    await screen.findByRole("treeitem", { name: README });
    return rendered;
  }

  it("is one Tab stop: a single treeitem is tabbable, the rows' buttons are not", async () => {
    await renderLoaded({ onOpenFolderHistory: vi.fn() });
    expect(tabStops()).toEqual([row("src")]);
    const buttons = within(screen.getByRole("tree")).getAllByRole("button");
    expect(buttons.length).toBeGreaterThan(0);
    for (const button of buttons) expect(button).toHaveAttribute("tabindex", "-1");
  });

  it("moves the focus and the Tab stop with ArrowDown, ArrowUp, Home and End", async () => {
    await renderLoaded();
    focusRow("src");
    press("ArrowDown");
    expect(row(README)).toHaveFocus();
    expect(tabStops()).toEqual([row(README)]);
    press("ArrowDown");
    expect(row(LOGO)).toHaveFocus();
    press("ArrowDown");
    expect(row(DATA)).toHaveFocus();
    press("ArrowDown");
    expect(row(DATA)).toHaveFocus();
    press("ArrowUp");
    expect(row(LOGO)).toHaveFocus();
    press("Home");
    expect(row("src")).toHaveFocus();
    press("End");
    expect(row(DATA)).toHaveFocus();
    expect(tabStops()).toEqual([row(DATA)]);
  });

  it("opens and closes a folder with ArrowRight and ArrowLeft, and moves between it and its rows", async () => {
    const { client } = await renderLoaded();
    focusRow("src");
    press("ArrowRight");
    expect(row("src")).toHaveAttribute("aria-expanded", "true");
    expect(row("src")).toHaveFocus();
    expect(client.getCommitTree).toHaveBeenCalledWith("/repo", COMMIT, "src", null);
    const main = await screen.findByRole("treeitem", { name: MAIN });
    expect(main).toHaveAttribute("aria-level", "2");

    press("ArrowRight");
    expect(main).toHaveFocus();
    press("ArrowRight");
    expect(main).toHaveFocus();
    press("ArrowDown");
    expect(row(README)).toHaveFocus();
    press("ArrowUp");
    expect(main).toHaveFocus();
    press("ArrowLeft");
    expect(row("src")).toHaveFocus();
    press("ArrowLeft");
    expect(row("src")).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("treeitem", { name: MAIN })).toBeNull();
    expect(row("src")).toHaveFocus();
    press("ArrowLeft");
    expect(row("src")).toHaveFocus();
  });

  it("opens a file with Enter or Space and marks it selected, and toggles a folder", async () => {
    await renderLoaded();
    focusRow(README);
    press("Enter");
    expect(await screen.findByRole("region", { name: "Content of README.txt" })).toBeInTheDocument();
    expect(row(README)).toHaveAttribute("aria-selected", "true");
    expect(row(README)).toHaveFocus();

    focusRow(LOGO);
    press(" ");
    expect(await screen.findByRole("img", { name: "logo.png at 0123456" })).toBeInTheDocument();
    expect(row(LOGO)).toHaveAttribute("aria-selected", "true");
    expect(row(README)).toHaveAttribute("aria-selected", "false");

    focusRow("src");
    press("Enter");
    expect(row("src")).toHaveAttribute("aria-expanded", "true");
    press(" ");
    expect(row("src")).toHaveAttribute("aria-expanded", "false");
  });

  it("jumps to the next row starting with a typed letter", async () => {
    await renderLoaded();
    focusRow("src");
    press("l");
    expect(row(LOGO)).toHaveFocus();
    press("d");
    expect(row(DATA)).toHaveFocus();
    press("S");
    expect(row("src")).toHaveFocus();
    press("r");
    expect(row(README)).toHaveFocus();
  });

  it("opens a folder's menu with Shift+F10, the Menu key or a right-click; it holds the folder history", async () => {
    const onOpenFolderHistory = vi.fn();
    await renderLoaded({ onOpenFolderHistory });
    focusRow("src");
    press("F10", { shiftKey: true });
    expect(screen.getByRole("menuitem", { name: "History of folder src" })).toBeInTheDocument();
    press("Escape");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(row("src")).toHaveFocus();

    press("ContextMenu");
    fireEvent.click(screen.getByRole("menuitem", { name: "History of folder src" }));
    expect(onOpenFolderHistory).toHaveBeenCalledWith("src");
    expect(screen.queryByRole("menu")).toBeNull();
    // The menu item doesn't open the folder either.
    expect(row("src")).toHaveAttribute("aria-expanded", "false");

    fireEvent.contextMenu(row("src"));
    expect(screen.getByRole("menuitem", { name: "History of folder src" })).toBeInTheDocument();
  });

  it("exports a folder as an archive from its menu, with or without the folder history (#1303)", async () => {
    const onExportFolder = vi.fn();
    const { rerenderWith } = await renderLoaded({ onExportFolder });
    focusRow("src");
    press("F10", { shiftKey: true });
    expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Export folder as archive…"]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Export folder as archive…" }));
    expect(onExportFolder).toHaveBeenCalledWith("src");
    expect(row("src")).toHaveAttribute("aria-expanded", "false");

    rerenderWith({ onOpenFolderHistory: vi.fn() });
    fireEvent.contextMenu(row("src"));
    expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
      "History of folder src",
      "Export folder as archive…",
    ]);
  });

  it("opens no menu on a file, nor on a folder without a folder history", async () => {
    await renderLoaded();
    focusRow("src");
    press("F10", { shiftKey: true });
    expect(screen.queryByRole("menu")).toBeNull();
    focusRow(README);
    press("ContextMenu");
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("opens a file inside a folder with a click without closing the folder", async () => {
    await renderLoaded();
    fireEvent.click(row("src"));
    fireEvent.click(await screen.findByRole("treeitem", { name: MAIN }));
    expect(await screen.findByText("main")).toBeInTheDocument();
    expect(row("src")).toHaveAttribute("aria-expanded", "true");
  });

  it("makes a row the Tab stop when it gets the focus, and keeps one when that row goes", async () => {
    await renderLoaded();
    fireEvent.click(row("src"));
    await screen.findByRole("treeitem", { name: MAIN });
    focusRow(MAIN);
    expect(tabStops()).toEqual([row(MAIN)]);
    fireEvent.click(row("src"));
    expect(screen.queryByRole("treeitem", { name: MAIN })).toBeNull();
    expect(tabStops()).toEqual([row("src")]);
  });

  it("moves through the filter's matches as rows of one level", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await renderLoaded();
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter files" }), { target: { value: "ma" } });
    await act(async () => {
      vi.advanceTimersByTime(FILTER_DEBOUNCE_MS);
    });
    const match = await screen.findByRole("treeitem", { name: /^src\/main\.txt/ });
    expect(match).toHaveAttribute("aria-level", "1");
    expect(tabStops()).toEqual([match]);
    focusRow(/^src\/main\.txt/);
    press("Enter");
    expect(await screen.findByRole("region", { name: "Content of src/main.txt" })).toBeInTheDocument();
  });
});

describe("CommitTreeBrowser forge links (#1347)", () => {
  it("opens the selected file at the commit on the forge and copies its link", async () => {
    const forge: ForgeLinks = {
      remotes: [],
      web: { provider: "Gitea", url: "https://codeberg.org/ada/app" },
      name: "Codeberg",
      open: vi.fn(),
      copy: vi.fn(),
    };
    render(
      <ForgeLinksContext.Provider value={forge}>
        <CommitTreeBrowser repoPath="/repo" client={fakeClient()} commitId={COMMIT} onSelectRow={vi.fn()} />
      </ForgeLinksContext.Provider>,
    );
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Open on Codeberg" }));
    const url = `https://codeberg.org/ada/app/src/commit/${COMMIT}/README.txt`;
    expect(forge.open).toHaveBeenCalledWith(url);
    fireEvent.click(screen.getByRole("button", { name: "Copy link" }));
    expect(forge.copy).toHaveBeenCalledWith(url, "link to file");
  });

  it("has no link buttons without a forge remote", async () => {
    renderBrowser();
    fireEvent.click(await screen.findByRole("treeitem", { name: /README\.txt/ }));
    await screen.findByRole("button", { name: "Save as…" });
    expect(screen.queryByRole("button", { name: /^Open on/ })).toBeNull();
    expect(screen.queryByRole("button", { name: "Copy link" })).toBeNull();
  });
});
