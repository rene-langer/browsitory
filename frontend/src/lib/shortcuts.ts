import {
  GLOBAL_SHORTCUTS,
  MERGE_EDITOR_SHORTCUTS,
  chordsFor,
  formatChords,
  mergeEditorChordsFor,
  shortcutLabel,
  type GlobalShortcut,
  type KeyChord,
} from "./keybindings";
import { isApplePlatform, isVscodeHost } from "./platform";

/** One row of the shortcut sheet: its keys and what they do, written for the platform (#683). */
export interface ShortcutEntry {
  keys: string;
  description: string;
}

export interface ShortcutGroup {
  title: string;
  shortcuts: ShortcutEntry[];
}

const k = (key: string, modifiers: Omit<KeyChord, "key"> = {}): KeyChord => ({ key, ...modifiers });
const UP = k("ArrowUp");
const DOWN = k("ArrowDown");
const LEFT = k("ArrowLeft");
const RIGHT = k("ArrowRight");
const SHIFT_UP = k("ArrowUp", { shift: true });
const SHIFT_DOWN = k("ArrowDown", { shift: true });
const MENU_KEYS = [k("ContextMenu"), k("F10", { shift: true })];

function globalEntry(shortcut: GlobalShortcut, apple: boolean, vscode: boolean): ShortcutEntry | null {
  // A shortcut the user took every key from (#898) has no row.
  if (chordsFor(shortcut.id, apple).length === 0) return null;
  if (vscode && shortcut.desktopOnly === true) return null;
  // In VSCode the extension contributes these keys for the Browsitory panel (#679), so they work.
  const claimed = shortcut.hostMayClaim === true && !(vscode && shortcut.vscodeKeybinding === true);
  const description = claimed ? `${shortcut.description} (where the host doesn't claim it)` : shortcut.description;
  return { keys: shortcutLabel(shortcut.id, apple), description };
}

/**
 * Every keyboard shortcut the app implements, for the help sheet, written for the platform. The
 * global ones come from `GLOBAL_SHORTCUTS`; keep the others in sync with their handlers.
 */
export function shortcutGroups(apple: boolean = isApplePlatform(), vscode: boolean = isVscodeHost()): ShortcutGroup[] {
  // Chords, or words such as "A letter".
  const row = (keys: readonly KeyChord[] | string, description: string): ShortcutEntry => ({
    keys: typeof keys === "string" ? keys : formatChords(keys, apple),
    description,
  });
  return [
    {
      title: "Global",
      shortcuts: [
        ...GLOBAL_SHORTCUTS.flatMap((shortcut) => globalEntry(shortcut, apple, vscode) ?? []),
        row("Mouse back / forward buttons", "Back / forward through the selected commits"),
      ],
    },
    {
      title: "Repository tabs",
      shortcuts: [
        row([LEFT, RIGHT], "Move to the previous / next tab"),
        row([k("Home"), k("End")], "Move to the first / last tab"),
        row([k("Enter"), k(" ")], "Switch to the focused tab"),
        row([k("Delete")], apple ? "Close the focused tab (Fn+⌫ on a laptop)" : "Close the focused tab"),
        row([k("F2")], "Rename the focused tab"),
      ],
    },
    {
      title: "Commit history",
      shortcuts: [
        row([DOWN, k("j")], "Select next commit"),
        row([UP, k("k")], "Select previous commit"),
        row([SHIFT_DOWN, SHIFT_UP], "Extend the selection"),
        row([k("Home"), k("End")], "Jump to first / last commit"),
        row([k("PageUp"), k("PageDown")], "Move by a page"),
        row([k("["), k("]")], "Go to the parent / child commit"),
        row([k("[", { shift: true })], "Choose one of a merge commit's parents"),
        row([RIGHT, LEFT], "Expand / collapse a collapsed merge (← on its commits: go to the merge)"),
        row([k("Enter"), ...MENU_KEYS], "Open the commit context menu"),
        row([k("f", { mod: true })], "Search commits"),
        row([k("F3"), k("F3", { shift: true })], "Next / previous search match (Enter / Shift+Enter in the search field)"),
      ],
    },
    {
      title: "Command palette",
      shortcuts: [
        row([UP, DOWN], "Move the highlight"),
        row([k("PageUp"), k("PageDown")], "Move the highlight by a page"),
        row([k("Home", { mod: true }), k("End", { mod: true })], "First / last command (Home / End before you type)"),
        row([k("Enter")], "Run the highlighted command"),
        row([k("Backspace")], "Back from a list such as Go to branch… (with nothing typed)"),
      ],
    },
    {
      title: "Context menus",
      shortcuts: [
        row(MENU_KEYS, "Open the focused item's menu"),
        row([UP, DOWN], "Move between menu items"),
        row([k("Home"), k("End")], "First / last menu item"),
        row("A letter", "Jump to the next item starting with it"),
        row([k("Enter"), k(" ")], "Run the focused menu item"),
        row([k("Escape")], "Close the menu and return to where it opened"),
        row([k("Tab")], "Close the menu and move on"),
      ],
    },
    {
      title: "Changed files",
      shortcuts: [
        row([DOWN, k("j")], "Select next file (on into the other group at the end)"),
        row([UP, k("k")], "Select previous file (on into the other group at the start)"),
        row([SHIFT_DOWN, SHIFT_UP], "Extend the selection"),
        row([k("a", { mod: true })], "Select every file in the list"),
        row([k("Escape")], "Keep only the current file selected"),
        row([k("s")], "Stage or unstage the selected files"),
        row([k("Enter")], "Move into the selected file's diff"),
        row(MENU_KEYS, "Open the selected file's menu"),
      ],
    },
    {
      title: "Diff",
      shortcuts: [
        row([UP, DOWN], "Move line cursor"),
        row([SHIFT_UP, SHIFT_DOWN], "Extend line selection"),
        row([k("s")], "Stage or unstage the selected lines or hunk"),
        row([k("d")], "Discard the selected lines or hunk (Undo brings them back)"),
        row([k("["), k("]")], "Previous / next hunk"),
        row([k("j"), k("k")], "Next / previous changed file (working tree)"),
      ],
    },
    {
      // #1345: `FindBar`'s field and `FindScope` bind these.
      title: "Find bar",
      shortcuts: [
        row([k("Enter"), k("Enter", { shift: true }), k("F3"), k("F3", { shift: true })], "Next / previous match"),
        row([k("Escape")], "Close the find bar and return to where it opened"),
      ],
    },
    {
      // #764: the pane binds these itself (`MERGE_EDITOR_SHORTCUTS`).
      title: "Merge editor",
      shortcuts: [
        ...MERGE_EDITOR_SHORTCUTS.flatMap((shortcut) => {
          // The user's keys (#898); none, no row.
          const chords = mergeEditorChordsFor(shortcut.id, apple);
          if (chords.length === 0) return [];
          const anywhere = shortcut.id === "next-conflict" || shortcut.id === "previous-conflict";
          return [
            row(chords, anywhere ? shortcut.description : `${shortcut.description} (in a conflict block, outside its result)`),
          ];
        }),
        row([k("Escape")], "Leave a conflict's result field, back to its block"),
        // #878: inside the merge editor these keys undo its own changes, not a Git operation.
        row(
          [...chordsFor("undo", apple), ...chordsFor("redo", apple)],
          "Undo / redo the last change in the merge editor (with the focus in it)",
        ),
      ],
    },
    {
      title: "Commit message",
      shortcuts: [row([k("Enter", { mod: true })], "Commit")],
    },
    {
      title: "Layout",
      shortcuts: [
        row([LEFT, RIGHT], "Resize a pane (on a divider)"),
        row("Double-click a divider", "Collapse or expand the sidebar"),
        row([k("Escape")], "Close a dialog, menu, search, compare or sidebar form"),
      ],
    },
  ];
}
