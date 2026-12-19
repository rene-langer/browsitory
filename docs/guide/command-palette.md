# Command palette and shortcuts

## Command palette

Press **Ctrl+K** (**⌘K** on macOS) anywhere to open the command palette, or click
**Commands** in the header. Before you type, it lists every command it can run now: the ones you
used last under **Recent**, then under **Suggested** what the repository calls for (**Continue**
or **Abort** while an operation is paused, **Pull** while your branch is behind its upstream,
**Go to commit message** while changes are staged), then the rest in their groups. Type to
filter the list. The words you type can come in any order and can be shortened: `sw main` finds
**Switch to main**, and `ftch` finds **Fetch origin**. A word matches the start of a word in a
command, any part of it, or its letters in order within one word; letters spread over several
words don't match. The best match comes first, and the letters that matched are marked.

Use ↑/↓ to pick a command and Enter to run it, or click one. PageUp/PageDown move a page at a
time, and Ctrl+Home/Ctrl+End (or Home/End before you type) go to the first or last command.
Pointing at a command with the mouse picks it too.

![The command palette, filtered to "branch"](assets/command-palette.png)

The palette has almost every action in Browsitory, grouped like this:

- **Branches:** switch to a branch, **Switch branch…** (the list the toolbar's branch button
  opens, see [The main window](main-window.md)), **Create branch…** (the New branch form),
  merge a branch into the current one or rebase the current branch onto it.
- **Tags:** **Create tag at HEAD…** and at the selected commit, check out a tag, push all tags
  to a remote, and **Delete tag ⟨name⟩…**, here or on a remote; each delete asks first, as the
  Tags section does.
- **Remotes:** fetch one or all remotes, pull, **Pull with merge**, **Pull with rebase** and
  **Pull, fast-forward only** (each also remembered for the repository), **Push current branch
  to ⟨remote⟩**, **Push current branch to…**, **Force push current branch…**, **Browse branches
  on ⟨remote⟩**, **Add remote…**, edit or remove a remote, manage its credentials, and delete a
  remote branch.
- **Stash:** **Stash all changes**, **Stash…**, stash the current file or the selected files,
  and show, apply, pop or drop a stash (**Drop stash: ⟨name⟩…** asks first).
- **Diff:** the diff options, each named for what it does now (**Ignore whitespace** or **Stop
  ignoring whitespace**, **Show whitespace** or **Hide whitespace**, **More context lines**,
  **Fewer context lines**, **Show syntax highlighting** or **Hide syntax highlighting**, and for
  the current diff **Wrap lines** or **Stop wrapping lines** and **Show whole file** or **Show
  changes only**; see [Diff options](history.md#diff-options)), file history of the current
  file, **Blame of current file** (see [History and diffs](history.md)), stage, unstage or discard the selected files, discard the current file or all unstaged
  changes, in the merge editor **Previous conflict**, **Next conflict** and
  a choice for the current conflict (see [Conflicts](conflicts.md)), open the current file in
  your editor or diff tool, **Find in diff** (see [Find in the
  diff](history.md#diff-options)), **Apply
  patch…** and **Save staged changes as patch…** (see [Patches and partial
  reverts](patches.md)).
- **Go to:** **Go to commit…**, **Go to branch…**, **Go to tag…** and **Go to stash…** (see
  below), open a sidebar section and move to it, for example **Go to Tags**, and **Show
  sidebar** or **Hide sidebar**.
- **Repositories:** switch to another tab (one command per tab, or **Switch to tab…** to pick
  one by name, folder name or path), **Rename tab…**, close the tab, open a terminal, reveal the
  repository in the file manager (see [Multiple repositories](tabs.md)).
- **General:** **Refresh**, undo and redo, search commits, the selected commit's actions
  (cherry-pick, revert, reset, check out, **Rebase current branch onto ⟨commit⟩…**,
  **Interactive rebase from ⟨commit⟩…**, reword, edit, split, squash, fixup, move, drop, fold
  staged changes into it; for a search
  result or file history commit older than the loaded history, all but the history edits),
  worktree and submodule actions, **Preferences…**, **Show keyboard shortcuts**, **Show
  operation log** (see [Operation log](operation-log.md)), **Check for updates** (desktop app),
  **Third-party licences** and **Open user guide**, and your own commands as **Run: ⟨name⟩**
  (see [Your own commands](user-commands.md)).

Before you type, commands that can't run right now are left out. For example, while a rebase is
paused, the list offers only the commands that are safe until it is finished. Once you type, the
matching commands that can't run follow the others under **Unavailable now**, greyed out, each
with the reason, such as "A rebase is in progress." for **Push current branch to origin**.
Choosing one does nothing.

## Go to a commit, branch, tag or stash

**Go to commit…**, **Go to branch…**, **Go to tag…** and **Go to stash…** select something and
scroll the graph to it without checking anything out: the working tree stays as it is. Choose
one, then type to filter its list and press Enter (Backspace in the empty field goes back to the
commands).

- **Go to commit…** lists the loaded commits; type the start of a SHA or words from the commit
  message. **Look up "…" in the whole repository** finds a SHA, branch, tag or any revision git
  understands (for example `v1.0~2`) also outside the loaded history, and **Search all history
  for "…"** opens the commit search with your text.
- **Go to branch…** lists the local branches and the remote branches the graph knows. You can
  also click a branch in the Branches section.
- **Go to tag…** lists every local tag. You can also click a tag in the Tags section.
- **Go to stash…** shows a stash, like clicking it in the Stashes section.

When the commit is further down than the loaded history, the graph loads more until it gets
there. When the graph doesn't show it at all, the commit is still selected (its changes show),
and a note above the graph says why: it is only on a branch the graph hides (**Show ⟨branch⟩**
adds that branch to the graph), it is on a side branch of the one branch the graph shows
(**Show all branches**), or it is on no branch at all. A commit inside a collapsed merge (see
[Collapse merges](history.md#collapse-merges)) is shown by expanding that merge.

## Keyboard shortcuts

Press **?** (outside a text field), or choose **Keyboard shortcuts** in the header's **Help**
menu, for the full list of shortcuts, written for your platform: **Ctrl** on Windows and Linux,
**⌘** and the other Apple symbols (⌥ Option, ⇧ Shift, ⌃ Control) on macOS. The command palette
shows a command's shortcut at the right of its row, and the toolbar's tooltips show theirs
(**Refresh (F5)**). They show your own keys once you change them (see
[Change the shortcuts](#change-the-shortcuts)).

The global shortcuts work anywhere in the window except in an open dialog or menu, which keeps
its keys: Ctrl+Z there undoes nothing behind it, and Ctrl+W closes no tab (in the command
palette, Ctrl+K closes the palette). The list names each as the command palette does:

| Windows and Linux | macOS | What they do |
|---|---|---|
| Ctrl+K | ⌘K | Open the command palette |
| F5 | F5 | **Refresh** the repository |
| Shift+F5 | ⇧F5 | Fetch, as the toolbar's **Fetch** does |
| Ctrl+Shift+L | ⇧⌘L | **Pull** the current branch |
| Ctrl+Shift+K | ⇧⌘K | **Push current branch**, as the toolbar's **Push** does |
| Ctrl+Shift+Y | ⇧⌘Y | **Sync** the current branch: pull, then push |
| Ctrl+Shift+A | ⇧⌘A | Stage all changes (outside a text field) |
| Alt+C | ⌥C | **Go to commit message**: show the working tree and its message (outside a text field) |
| Ctrl+Z | ⌘Z | Undo the last Git operation (outside a text field) |
| Ctrl+Shift+Z or Ctrl+Y | ⇧⌘Z | Redo |
| Ctrl+F | ⌘F | Find in the diff, blame or file (with the focus in the diff pane; see [Find in the diff](history.md#diff-options)) |
| F6, Shift+F6 | F6, ⇧F6 | Move to the next or previous pane: toolbar, sidebar, history, diff |
| Ctrl+Alt+B | ⌥⌘B | Show or hide the sidebar |
| Ctrl+Tab, Ctrl+Shift+Tab | ⌃⇥, ⌃⇧⇥ | Switch to the next or previous tab |
| Ctrl+1 … Ctrl+8, Ctrl+9 | ⌘1 … ⌘8, ⌘9 | Switch to tab 1 to 8, or to the last tab |
| Ctrl+W | ⌘W | **Close tab**: the active one |
| Ctrl+Shift+T | ⇧⌘T | **Reopen closed tab**: the last one closed |
| Alt+← / Alt+→ | ⌘[ / ⌘] | **Back to previous commit**, **Forward to next commit** through the selected commits (outside a text field) |
| ? | ? | Show the keyboard shortcuts (outside a text field) |
| Ctrl+= or Ctrl++, Ctrl+-, Ctrl+0 | ⌘= or ⌘+, ⌘-, ⌘0 | **Zoom in**, **Zoom out**, **Reset zoom** (desktop app; see [Appearance](main-window.md)) |

A shortcut that can't run says why in a notification, for example "Can't pull now. No upstream
set for the current branch." In the desktop app on macOS, the app menu takes ⌘W before
Browsitory sees it; the tab strip and the command palette close a tab too.

In VSCode, every key in the table works while Browsitory has the focus. VSCode binds Ctrl+K,
F5, Shift+F5, Ctrl+F, F6, Shift+F6, Ctrl+Alt+B, the tab keys, Ctrl+W, Ctrl+Shift+T and Alt+← / Alt+→
itself, so the extension contributes keybindings that hand them to Browsitory while it has the
focus; elsewhere they keep doing what VSCode does. To change them, see
[Change the shortcuts](#change-the-shortcuts).

**Moving between panes.** F6 moves the focus to the next pane (the repository toolbar, the
sidebar, the history, the diff) and Shift+F6 to the previous one, wrapping around. A pane gets
the focus back where you left it; the first time, the history and the diff focus their list.
Screen readers announce the sidebar, history and diff as regions.

In lists and diffs (Ctrl means ⌘ on macOS):

| Keys | What they do |
|---|---|
| Ctrl+F | Search commits (with the commit list focused) |
| Enter / Shift+Enter, F3 / Shift+F3 | Next and previous match (in the find bar or the commit search) |
| Ctrl+Enter | Commit (in the commit message) |
| ↑ / ↓ or j / k | Move through commits or changed files |
| Shift+↑ / Shift+↓ | Select several commits or changed files |
| Ctrl+A | Select every file in a change list (with the list focused) |
| Home / End, Page Up / Page Down | Jump in the commit list |
| s | Stage or unstage the selected files, lines or hunk |
| d | Discard the selected lines or hunk |
| [ and ] | Previous and next hunk (in a diff); parent and child commit (in the commit list) |
| Shift+[ | Choose one of a merge commit's parents (in the commit list) |
| → / ← | Expand or collapse a merge with **Collapse merges** on (in the commit list) |
| ← / →, Home / End | Move between tabs, with a tab focused; Enter or Space switches |
| ↑ / ↓, Home / End, ← / → | Move through the Branches tree or a commit's **All files** tree; ← / → close and open a folder (with a row of it focused) |
| Enter or Space | Open or close a folder of either tree, switch to the focused branch, or open the focused file at that commit |
| Delete | Close the focused tab |
| F2 | Rename the focused tab |
| Menu key or Shift+F10 | Open the focused item's menu |
| Esc | Close a dialog or menu, or the search, find bar, compare or sidebar form the focus is in; the focus goes back to where it was |

In the merge editor of the conflict pane (see [Conflicts](conflicts.md)):

| Keys | What they do |
|---|---|
| 1 … 5 | Accept ours, Accept theirs, Ours then theirs, Theirs then ours, Accept base (with a conflict block focused, outside its result field) |
| F7 / Shift+F7 | Next and previous conflict (⇧F7 on macOS); from an unchanged part of the result, the conflict after or before it |
| Esc | Leave a block's result field, back to the block |
| Ctrl+Z, Ctrl+Shift+Z / Ctrl+Y | Undo and redo the merge editor's own changes (⌘Z and ⇧⌘Z on macOS), not a Git operation |

**Context menus from the keyboard.** The Menu key or Shift+F10 (Fn+Shift+F10 on most Mac
keyboards) opens the menu of the focused branch, remote, changed file, commit, tab or folder of a
commit's **All files** tree. In a menu,
↑/↓, Home/End or a letter move between items, also to an item that can't run (its reason is
read out, and Enter does nothing there), Enter or Space runs one, Esc closes the menu, and Tab
closes it and moves on.

**Resizing.** With a divider between the columns focused, ← / → resize the columns.
Double-click a divider to collapse or expand the sidebar.

## Change the shortcuts

In the desktop app, open **Preferences** (the gear in the header) and choose **Keyboard**, or
click **Change shortcuts…** in the shortcut sheet. It lists the global shortcuts and the merge
editor's keys with their keys; type in **Search shortcuts** to find one by name or key.

![Preferences, open on the Keyboard group](assets/preferences-keyboard.png)

- To add a key, click **Add key** next to the command and press the keys you want, for example
  **Ctrl+Alt+R**. Esc cancels; Tab moves on without recording. A command can have several keys.
- To remove a key, click **×** next to it. A command without keys runs only from the palette or
  its button.
- If another command already has the keys, Browsitory names it. **Replace** moves the keys to
  this command, **Cancel** keeps them where they are.
- **Reset** next to a command brings back its built-in keys; **Reset all shortcuts** does that for
  every command.

The new keys work at once, and the shortcut sheet, the palette and the tooltips show them. They
are saved with your other preferences, in the `[keybindings]` section of Browsitory's
`config.toml`.

??? note "Details"

    Some keys can't be used, so text fields, dialogs and the window keep working: Ctrl+C, Ctrl+V,
    Ctrl+X, Ctrl+A, Ctrl+Z and Ctrl+Y (⌘ on macOS), Esc, Tab, Shift+Tab, Enter, Space, the arrow
    keys, Backspace, Delete, Home, End, Page Up and Page Down on their own, F6 and Shift+F6, and
    the keys that quit or close the app (⌘Q and ⌘W on macOS, Alt+F4). A command keeps these keys
    when they are its own built-in ones: Undo keeps Ctrl+Z, and moving between panes keeps F6.
    Ctrl+1 … Ctrl+9 (⌘1 … ⌘9) can't be changed.

    A key without Ctrl, Cmd or Alt, such as a single letter, works only outside text fields, so
    you can still type it. So does Backspace, Delete, Home, End, Page Up or Page Down with a
    modifier (Ctrl+Backspace deletes a word there).

**In VSCode** the keys are VSCode keybindings, so you change them in VSCode itself:
**Preferences → Keyboard** has **Open Keyboard Shortcuts**, which opens VSCode's Keyboard
Shortcuts on Browsitory's commands (`browsitory.shortcut.…`). There you can give a command
other keys or remove them. The shortcut sheet, the palette and the tooltips show the keys you
set there (in a remote window, such as WSL or SSH, they show the built-in keys; see
[Install](install.md#keyboard-shortcuts-in-vscode)). The keys Browsitory handles itself in VSCode
(Ctrl+Shift+L, Ctrl+Shift+K, the merge editor's keys and the others VSCode doesn't bind) keep
their built-in keys.
