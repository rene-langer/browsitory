import { render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { removeShortcutChord, resetAllShortcuts, setShortcutChords } from "../lib/keymap";
import { OpenPreferencesContext } from "../state/openPreferences";
import { ShortcutSheet } from "./ShortcutSheet";

describe("ShortcutSheet", () => {
  it("lists the existing shortcuts", () => {
    render(<ShortcutSheet onClose={vi.fn()} />);
    expect(screen.getByRole("heading", { name: "Keyboard shortcuts" })).toBeInTheDocument();
    expect(screen.getByText("Open the command palette")).toBeInTheDocument();
    expect(screen.getByText("Stage or unstage the selected files")).toBeInTheDocument();
    expect(screen.getByText("Ctrl+Enter")).toBeInTheDocument();
  });

  it("lists the line-selection shortcuts", () => {
    render(<ShortcutSheet onClose={vi.fn()} />);
    expect(screen.getByText("Move line cursor")).toBeInTheDocument();
    expect(screen.getByText("Extend line selection")).toBeInTheDocument();
    expect(screen.getAllByText("↑ / ↓").length).toBeGreaterThan(0);
    expect(screen.getByText("Shift+↑ / Shift+↓")).toBeInTheDocument();
    expect(screen.getByText(/Stage or unstage the selected lines or hunk/)).toBeInTheDocument();
    expect(screen.getByText(/Discard the selected lines or hunk/)).toBeInTheDocument();
  });

  it("says the tab strip's arrows, Home and End move the focus, and Enter or Space switches (#1282)", () => {
    render(<ShortcutSheet onClose={vi.fn()} apple={false} />);
    const tabs = screen.getByRole("heading", { name: "Repository tabs" }).closest("section")!;
    expect(within(tabs).getByText("Move to the previous / next tab")).toBeInTheDocument();
    expect(within(tabs).getByText("Move to the first / last tab")).toBeInTheDocument();
    expect(within(tabs).getByText("Switch to the focused tab")).toBeInTheDocument();
    expect(within(tabs).getByText("Enter / Space")).toBeInTheDocument();
    expect(within(tabs).queryByText(/^Switch to the (previous|first)/)).toBeNull();
  });

  it("writes the keys for the platform in one notation (#683)", () => {
    const { unmount } = render(<ShortcutSheet onClose={vi.fn()} apple={false} />);
    expect(screen.getByText("Ctrl+Shift+Z / Ctrl+Y")).toBeInTheDocument();
    expect(screen.getByText("Alt+←")).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/Cmd|⌘|(?<!Page )\bUp\b|(?<!Page )\bDown\b/);
    unmount();

    render(<ShortcutSheet onClose={vi.fn()} apple />);
    expect(screen.getByText("⇧⌘Z")).toBeInTheDocument();
    expect(screen.getByText("⌘[")).toBeInTheDocument();
    expect(screen.getByText("⌘↩")).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/Ctrl\/Cmd|Cmd\+/);
  });

  it("lists the core loop's shortcuts and F6 (#646, #670)", () => {
    render(<ShortcutSheet onClose={vi.fn()} apple={false} />);
    for (const [keys, description] of [
      ["F5", "Refresh"],
      ["Shift+F5", "Fetch"],
      ["Ctrl+Shift+L", "Pull"],
      ["Ctrl+Shift+K", "Push current branch"],
      ["Ctrl+Shift+A", "Stage all changes"],
      ["F6", "Move to the next pane"],
      ["Shift+F6", "Move to the previous pane"],
      ["Ctrl+1 … Ctrl+9", "Switch to tab 1 to 8, or the last tab (where the host doesn't claim it)"],
    ]) {
      const row = screen.getByText(description).closest("div")!;
      expect(row).toHaveTextContent(keys);
    }
  });

  it("in VSCode, drops the host caveat from the keys the extension binds, and says where to change them (#679)", () => {
    const { unmount } = render(<ShortcutSheet onClose={vi.fn()} apple={false} vscode={false} />);
    expect(screen.getByText("Close tab (where the host doesn't claim it)")).toBeInTheDocument();
    expect(screen.queryByText(/Keyboard Shortcuts/)).toBeNull();
    unmount();

    render(<ShortcutSheet onClose={vi.fn()} apple={false} vscode />);
    expect(screen.getByText("Close tab").closest("div")).toHaveTextContent("Ctrl+W");
    expect(document.body.textContent).not.toMatch(/where the host/);
    expect(screen.getByText(/search for "Browsitory" in VSCode's Keyboard Shortcuts/)).toBeInTheDocument();
  });

  it("Close calls onClose", () => {
    const onClose = vi.fn();
    render(<ShortcutSheet onClose={onClose} />);
    screen.getByRole("button", { name: "Close" }).click();
    expect(onClose).toHaveBeenCalled();
  });

  it("lists the context menu keys", () => {
    render(<ShortcutSheet onClose={vi.fn()} />);
    expect(screen.getByRole("heading", { name: "Context menus" })).toBeInTheDocument();
    expect(screen.getByText("Open the focused item's menu")).toBeInTheDocument();
    expect(screen.getByText("Jump to the next item starting with it")).toBeInTheDocument();
    expect(screen.getByText("Close the menu and return to where it opened")).toBeInTheDocument();
    expect(screen.getByText("Open the selected file's menu")).toBeInTheDocument();
  });

  it("lists the command palette keys (#643)", () => {
    render(<ShortcutSheet onClose={vi.fn()} />);
    expect(screen.getByRole("heading", { name: "Command palette" })).toBeInTheDocument();
    expect(screen.getByText("Move the highlight by a page")).toBeInTheDocument();
    expect(screen.getByText(/^First \/ last command/)).toBeInTheDocument();
  });

  it("lists the merge editor keys (#764)", () => {
    render(<ShortcutSheet onClose={vi.fn()} apple={false} />);
    const heading = screen.getByRole("heading", { name: "Merge editor" });
    const group = heading.closest("section") ?? heading.parentElement!;
    for (const text of ["Accept ours", "Accept theirs", "Ours then theirs", "Theirs then ours", "Accept base"]) {
      expect(within(group).getByText(new RegExp(`^${text}`))).toBeInTheDocument();
    }
    expect(within(group).getByText("F7")).toBeInTheDocument();
    expect(within(group).getByText("Shift+F7")).toBeInTheDocument();
    expect(within(group).getByText(/back to its block/)).toBeInTheDocument();
  });

  // #880: the merge editor's own Undo and Redo (#878).
  it("lists the merge editor's undo and redo", () => {
    render(<ShortcutSheet onClose={vi.fn()} apple={false} />);
    const heading = screen.getByRole("heading", { name: "Merge editor" });
    const group = heading.closest("section") ?? heading.parentElement!;
    // One row: the global sheet already lists Redo's keys on their own, for the Git undo.
    expect(within(group).getByText(/^Undo \/ redo the last change in the merge editor/)).toBeInTheDocument();
    expect(within(group).getByText("Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y")).toBeInTheDocument();
  });

  describe("the user's keys (#898)", () => {
    afterEach(() => {
      resetAllShortcuts();
      localStorage.clear();
    });

    it("shows rebound keys and leaves out a shortcut without keys", () => {
      setShortcutChords("refresh", [{ key: "F4" }]);
      setShortcutChords("next-conflict", [{ key: "F8" }]);
      setShortcutChords("conflict-ours", [{ key: "q" }]);
      removeShortcutChord("push", { mod: true, shift: true, key: "k" });
      render(<ShortcutSheet onClose={vi.fn()} apple={false} />);
      expect(screen.getByText("Refresh").closest("div")).toHaveTextContent("F4");
      expect(screen.getByText("Next conflict").closest("div")).toHaveTextContent("F8");
      expect(screen.getByText("Accept ours (in a conflict block, outside its result)").closest("div")).toHaveTextContent("q");
      expect(screen.queryByText("Push current branch")).toBeNull();
    });
  });

  it("opens Preferences on the Keyboard group to change the shortcuts (#899)", () => {
    const onClose = vi.fn();
    const openPreferences = vi.fn();
    render(
      <OpenPreferencesContext.Provider value={openPreferences}>
        <ShortcutSheet onClose={onClose} vscode={false} />
      </OpenPreferencesContext.Provider>,
    );
    screen.getByRole("button", { name: "Change shortcuts…" }).click();
    expect(onClose).toHaveBeenCalledOnce();
    expect(openPreferences).toHaveBeenCalledWith("keyboard");
  });

  it("offers no Change shortcuts button without Preferences to open (#899)", () => {
    render(<ShortcutSheet onClose={vi.fn()} vscode={false} />);
    expect(screen.queryByRole("button", { name: "Change shortcuts…" })).toBeNull();
  });

  it("in VSCode, also opens Preferences on the Keyboard group, which links to VSCode's Keyboard Shortcuts (#900)", () => {
    const openPreferences = vi.fn();
    render(
      <OpenPreferencesContext.Provider value={openPreferences}>
        <ShortcutSheet onClose={vi.fn()} vscode />
      </OpenPreferencesContext.Provider>,
    );
    screen.getByRole("button", { name: "Change shortcuts…" }).click();
    expect(openPreferences).toHaveBeenCalledWith("keyboard");
  });
});

describe("ShortcutSheet and the find bar (#1345)", () => {
  it("lists Find in the diff beside the commit search, and the find bar's keys", () => {
    render(<ShortcutSheet onClose={vi.fn()} apple={false} />);
    const global = screen.getByRole("heading", { name: "Global" }).closest("section")!;
    const findRow = within(global).getByText("Find in the diff, blame or file").closest("tr, li, div")!;
    expect(findRow).toHaveTextContent("Ctrl+F");
    const history = screen.getByRole("heading", { name: "Commit history" }).closest("section")!;
    expect(within(history).getByText("Search commits")).toBeInTheDocument();
    const bar = screen.getByRole("heading", { name: "Find bar" }).closest("section")!;
    expect(within(bar).getByText("Next / previous match")).toBeInTheDocument();
    expect(within(bar).getByText("Enter / Shift+Enter / F3 / Shift+F3")).toBeInTheDocument();
    expect(within(bar).getByText("Close the find bar and return to where it opened")).toBeInTheDocument();
  });
});
