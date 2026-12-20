# The main window

Once a repository is open, the **repository toolbar** runs across the top, and below it the
window has three columns:

- the **sidebar**, with the sections Branches, Stashes, Worktrees, Submodules, Reflog, Tags and
  Pull requests. Branches is open at first; the others start closed.
- the **commit graph**: your history, newest first, with **Uncommitted changes** at the top.
- the **diff pane** on the right: your working tree, or the commit you selected.

The desktop app opens at 1280×800 pixels, wide enough for the three columns and for the merge
editor's three panes (see [Resolving conflicts](conflicts.md)).

**Repository toolbar.** From the left:

- the sidebar button (**Ctrl+Alt+B**, **⌥⌘B** on macOS) hides or shows the sidebar;
- the current branch and the remote branch it tracks ("main → origin/main"). Click it to
  switch branch: type to filter the list, which starts with the branches you used last, then
  the other local branches, then the remote branches that have no local branch yet
  (`origin/feature`), and press Enter. A remote branch is checked out as a new local branch of
  the same name that tracks it. A name that isn't a branch yet offers **Create branch ⟨name⟩
  from ⟨current⟩**, which creates it at your current commit and switches to it in one step (one
  **Undo** takes it back); with nothing typed, **Create branch…** opens the New branch form. The
  command palette's **Switch branch…** opens the same list;
- **Back** and **Forward** through the commits you selected (see [History](history.md));
- **Fetch**, **Pull** and **Push**, with `↓m` on **Pull** (commits to pull) and `↑n` on **Push**
  (commits to push) for the current branch when they aren't zero (see
  [Branches and remotes](branches-and-remotes.md)). Pull's menu chooses
  how a pull combines diverged branches: **Pull with merge**, **Pull with rebase** or **Pull,
  fast-forward only** (see [Pulling](branches-and-remotes.md#pulling));
- what is running: a fetch, pull or push by name ("Pushing main to origin/main") with a progress
  bar and **Cancel**, or, when another action takes more than a moment, "Working…";
- **Stash** (see [Stashes](stashes.md)), with **Apply patch…** in its menu (see
  [Patches](patches.md#apply-a-patch-file)), **Undo** and **Redo** (see
  [Undo and redo](undo-redo.md); hover them for the step they undo or redo), and **Refresh**, which reloads the
  repository's state (changes made outside Browsitory also show by themselves, see
  [Changes made outside Browsitory](tabs.md#changes-made-outside-browsitory));
- when the repository was last fetched, in a place kept for it, so the buttons don't move when
  it appears.

While a repository opens, or when you switch to a tab you haven't looked at for a while (see
[Multiple repositories](tabs.md)), the graph and the Branches section show grey placeholder rows
until the repository has been read.

**When a button can't run.** A toolbar, sidebar panel or status strip button that can't run
now, such as **Push** while a merge is in progress, is dimmed; point at it or move the keyboard
focus to it and a note under it says why. A menu item that can't run shows the reason under its
label; the arrow keys stop on it too, so a screen reader reads the reason, but choosing it does
nothing. A dialog or form shows the reason above its buttons.

**Errors.** When something fails, a red banner appears between the toolbar and the columns,
pushing them down rather than covering them. It says what failed and, where there is one, what
to do next, for example "Cherry-pick of 4c5beaf didn't start: Commit or unstage your staged
changes first." Its buttons sit in the same row: the next steps, if any (a rejected push offers
**Pull** first, then **Force push…**), then **Details**, which opens the
[operation log](operation-log.md) on the failed operation with its full error and **Copy
details** for a bug report. An error with no operation behind it (reading the repository failed)
has **Copy details** in the banner instead, with the full error. An error you didn't dismiss isn't lost when a later action fails: the
banner lists it under **1 earlier error** (up to five). The ✕ dismisses the banner with them.
While a dialog deals with the error (setting your git identity, a hook's output, the force push
confirm), the banner waits; closing the identity dialog clears it. A dialog that shows why it
failed (Rename branch, Connect to GitHub, New pull request) keeps the error to itself, also when
you cancel it.

**Menus.** A menu (right-click, the **⋯** button, or the Menu key or Shift+F10) is split into
groups by thin lines: in a commit's menu, for example, new branches and tags, applying the commit
elsewhere, moving HEAD, history edits, **Drop**, exports and copying. Destructive items are red
and in a group of their own. Where a key does the same outside the menu, it is shown at the
right of the item, such as `s` for **Stage 3 files** in the file list or **F2** for **Rename
tab…**.

**Dropping files.** Drag a folder from your file manager onto the window to open it
as a repository in a new tab, or a `.patch`, `.diff` or `.mbox` file to apply it to the current
repository's working tree, as **Apply patch…** does. While you drag, the window says what a drop
will do. Several items can be dropped at once; patches are applied in order and stop at the
first one that doesn't apply.

In VSCode, hold Shift while you drag a folder or patch file from VSCode's Explorer onto the
Browsitory panel; without Shift, VSCode opens it in an editor. From your file manager you can
drop patch files, but not folders: VSCode doesn't tell Browsitory where a folder dropped from
there is, so Browsitory asks you to drag it from the Explorer instead.

Drag the dividers between the columns to resize them. Double-click a divider to collapse the
sidebar, and again to bring it back at its width. With a divider focused, the arrow keys resize
too. The commit graph starts at about 40% of the window's width. The sidebar and the commit graph
keep their width when you resize the window; only the diff pane grows or shrinks.

**Layout.** Under **Preferences → Appearance → Layout**, **Commit details** puts the diff pane
**Beside the graph** (three columns, the default) or **Below the graph** (two columns: the
sidebar, and the graph above the diff pane, each with the whole width; useful in a narrow window
or VSCode panel). Below the graph, drag the divider between them, or focus it and use the up
and down arrow keys, to change the graph's height; it starts at about 40% of the window's
height. **Commit box** puts the commit message and **Commit** below the working-tree changes
(the default) or above them. Both are kept on this computer, so the desktop app and VSCode can
each have their own.

**From the keyboard.** **F6** moves the focus from pane to pane (the repository toolbar, the
sidebar, the commit graph, the diff pane) and **Shift+F6** back, returning to where the focus
last was in each. The toolbar's **Refresh**, **Fetch**, **Pull** and **Push** have shortcuts
too (F5, Shift+F5, Ctrl+Shift+L, Ctrl+Shift+K; see
[Keyboard shortcuts](command-palette.md#keyboard-shortcuts)), which their tooltips show. When
you delete a branch, tag, worktree or stash from its menu, the focus moves to the row now in
its place (or the section's header once the list is empty), and a notification's own button
(**Undo**, **Dismiss**) returns the focus to where it was before.

**Narrow windows.** When the window (or, in VSCode, the editor group) is narrower than 900
pixels, or too narrow for all three columns, the sidebar hides by itself and comes back once
there is room. While it is hidden, the sidebar button, its shortcut, **Show sidebar** in the
command palette, or a double-click on the divider open it as a drawer over the graph. Escape,
the sidebar button again, or a click beside the drawer closes it. Commands that lead to the
sidebar (**Go to Tags**, **New branch…** and the like) open the drawer by themselves.

**Sidebar sections.** Click a section's header to open or close it. The buttons at the top of
the sidebar open every section (**Expand all sections**) or close them all (**Collapse all
sections**). The gear button there lists every section except Branches with a switch, so you can
hide the ones a project doesn't use. An open section keeps room for what it holds, up to about
fifteen lines; a longer list scrolls inside its section, with the cut edge faded, and when the
open sections don't fit at all, the sidebar scrolls. A form that opens in a section, such as **New
branch…** or **Add remote…**, scrolls into view with its buttons.

**Header.** The top row holds the repository tabs (see [Multiple repositories](tabs.md)) and, on
the right:

- **Commands** (with **Ctrl+K**, **⌘K** on macOS, beside it) opens the
  [command palette](command-palette.md), the same as its shortcut. It shows once a repository is
  open.
- The moon or sun button switches between the light and dark theme (**Switch to dark theme** /
  **Switch to light theme**). Browsitory remembers your choice. Until you pick one, it follows
  your system's setting; **Theme** under **Appearance** in **Preferences** goes back to that. In
  VSCode the button isn't there: the panel takes the colours and fonts of VSCode's own theme
  (light, dark or high contrast) and changes with it.
- The gear button opens **Preferences** (see below).
- The sparkle button (**What's new**) opens what changed in each version (see below).
- The question mark button (**Help**) opens a menu: **User guide** opens this guide in your
  browser, **Keyboard shortcuts** shows the list of shortcuts and **Operation log** what the app
  ran in the repository (both while a repository is open, see [Operation log](operation-log.md)),
  **What's new** opens the same dialog, and **Check for updates** (desktop app) checks for a new
  version now (see below).

**Preferences.** The settings are grouped, and the dialog shows one group at a time: pick it
in the list on the left (above the settings in a narrow window), or move through the list with
the arrow keys. The groups are:

- **Appearance**: the theme, fonts and sizes (see below), and the layout (see **Layout** above).
- **Graph**: the order of the commit graph, the date its rows show, and whether it shows the
  stashes (see [Order and dates](history.md#order-and-dates) and
  [Stashes in the graph](history.md#stashes-in-the-graph)).
- **Diff**: word wrap, the diff algorithm, **Expand untracked files**, **Auto split width** (see
  [Diff options](history.md#diff-options)), **Show changed files as a tree** and **Show all
  diffs stacked** (see [Staging and committing](staging-and-committing.md)).
- **Commit message**: the summary length limit, the ruler columns and spell checking (see
  [Staging and committing](staging-and-committing.md)).
- **Fetch**: **Fetch automatically** (see
  [Branches and remotes](branches-and-remotes.md#fetching-automatically)).
- **Keyboard**: the keyboard shortcuts and their keys (see
  [Change the shortcuts](command-palette.md#change-the-shortcuts)).
- **External tools**: your editor, terminal and diff tools (see
  [External tools](external-tools.md)).
- **Commands**: your own commands for the menus and the palette (see
  [Your own commands](user-commands.md)).
- **Updates**, in the desktop app (see below).

Type in **Filter settings** above the list to keep only the groups with a setting whose name
contains the text, for example "font", with those settings highlighted; Escape clears the
filter. Every setting is saved as soon as you change it: a choice at once, a text field when
you leave it or press Enter. Preferences opens on the group
you looked at last, and the **Diff preferences** button next to an untracked file's **Show
contents** opens it on **Diff**.

![Preferences, open on the Appearance group](assets/preferences.png)

**Appearance.** The Appearance group of Preferences changes how the window and its text look.
Each change shows at once, without a restart:

- **Theme** (desktop app): **System** (the default) follows your system's light or dark setting,
  also when it changes while Browsitory runs; **Light** and **Dark** keep that theme. Both themes
  meet the WCAG 2.2 AA contrast levels. With a high-contrast or forced-colours setting in your
  system (such as a Windows contrast theme), Browsitory uses the system's colours, and the focus
  and the selection stay marked.
- **Code font**: the font for file content and commit IDs: diffs, blame, the file viewer,
  conflicts, and the commit message field while its ruler is shown. Type a font family name, or
  several separated by commas. While you type, the field suggests the installed fonts whose name
  contains your text, monospaced ones first and marked "monospace", each shown in its own font;
  pick one with the arrow keys and Enter, or click it (Escape hides the list). In a list of
  fonts, the suggestions are for the last one. Browsitory reads the installed fonts from your
  computer when you first click into the field; the list stays on your computer and isn't
  saved. A font that isn't installed falls back to the default monospace font; leave the field
  empty to use the default.
- **Code font size (px)**: the size of file content in diffs, blame, the file viewer and
  conflicts, from 10 to 24 pixels. Empty keeps each view's built-in size.
- **Interface size**: Small, Normal or Large text for the rest of the window.
- **Zoom** (desktop app): the whole window, icons and the graph included, from 50 % to 300 %.
  **Ctrl+=** (or **Ctrl++**) zooms in, **Ctrl+-** zooms out and **Ctrl+0** goes back to 100 %
  (**⌘=**, **⌘-** and **⌘0** on macOS), anywhere in the window; so do **Zoom in**, **Zoom out**
  and **Reset zoom** in the [command palette](command-palette.md). The zoom is kept on this
  computer. In VSCode, use VSCode's own zoom (**View → Appearance → Zoom In**), which scales the
  Browsitory panel too.
- **Date format**: **ISO** (2026-11-11 14:05, the default) or **System**, your operating
  system's short date and time. Every date follows it: the history's date tooltips, search
  results, file history, the Reflog, stashes, commit details and the operation log. Numbers
  follow it too: with ISO they are written the English way (1,234 lines, 1.5 s), with System as
  your operating system writes them (1.234 lines, 1,5 s on a German system). Browsitory itself
  is in English only, so the words, "3 days ago" labels included, stay in English.
- **Time**: **12-hour** (2:05 PM) or **24-hour** (14:05) for every time shown, with either date
  format. **System** (the default) uses your operating system's clock with the **System** date
  format, and 24 hours with **ISO** dates.
- **Tab size**: how many columns a tab character takes in file content, from 1 to 16 (4 at
  first).

**What's new.** The sparkle button (**What's new**) opens the **What's new** dialog: what
changed in each version. It also opens by itself the first time you start a new version (in
VSCode, a notice says Browsitory was updated, and its **What’s new** button opens it). The very
first start shows a welcome in the repository picker instead (see
[Open, clone and create repositories](opening-repositories.md)). The buttons at the bottom stay
in view while you scroll: **Close** (or Escape, or a click outside the dialog) closes it, and
**User guide** opens this guide in your browser.

**Updates (desktop app).** Browsitory checks for a new version when it starts and every six
hours, and downloads it in the background. If a check or download fails (for example while the
download server is down), it tries again after 10 minutes, then waits twice as long each time, up
to 3 hours, until a check succeeds. A failed automatic check or download shows no message; each
one writes its reason to the [log file](troubleshooting.md). When it is ready, a notice with the notifications says
"Update v… ready" and stays until you restart.
Click **Restart to update** to install it, or keep working: nothing changes until you restart.
A change that is still running in a repository (a checkout, a commit, a fetch) finishes first,
for up to 5 seconds, so it leaves no Git lock file behind.
If installing fails (for example when you cancel the password prompt on Linux), the notice turns
red and says "Couldn't install update v…" with the reason, which also goes to the
[log file](troubleshooting.md); click **Restart to update** to try again.
On Windows, when the installer itself can't start (for example when you answer **No** to the
Windows permission prompt), the notice says "Couldn't start the installer for update v…"
instead: Browsitory had already stopped its repositories to make way for the installer. Click
**Restart Browsitory**, then install the update again once the notice is back.

To stop the automatic checks, clear **Check for updates automatically** under **Updates** in
**Preferences** (it is `check_automatically = false` under `[updates]` in `config.toml`).
Browsitory then contacts the update server only when you ask: choose **Check for updates** in
the **Help** menu, click **Check for updates** in that section, or run **Check for updates** from
the command palette. It tells you whether you are up to date; a new version downloads and shows
the same banner.
The VSCode extension updates through VSCode instead and has neither setting, menu item nor
command.

**Notifications.** A finished action shows a short notification in the bottom-left corner, away
from the commit box:
green for done, blue for information, amber for a warning, red for an error, each with its own
icon. It closes by itself after 5 to 15 seconds, depending on its length; one with a button
(such as **Undo**) stays at least 10 seconds, and an error stays until you close it. While the
pointer is over a notification or focus is on one of its buttons, none of them close. They never
take focus: reach their buttons with Tab. Screen readers announce them without interrupting.
A notification from a tab that isn't shown starts with that tab's name ("widget: Fetched from
origin."), and its buttons first show that tab, then act there. A fetch, pull or push that fails
in a tab that isn't shown says so in a notification too; its banner waits in its tab. Closing a
tab closes its notifications that have buttons.

![The main window: sidebar, commit graph and diff pane](assets/overview.png)

The dark theme:

![The dark theme, during a merge with a conflict](assets/dark-theme.png)
