# Install Browsitory

Browsitory comes in two forms with the same features: a desktop app, and an extension that
runs inside VSCode. Neither needs Git installed: Browsitory brings its own Git library. (On
Windows, [hooks](hooks.md) need the shell that comes with Git for Windows.)

## Desktop app

Download the installer for your system from the
[releases page](https://github.com/rene-langer/browsitory/releases/latest):

| System | File |
|---|---|
| Windows (x64) | `Browsitory_<version>_x64-setup.exe` or `Browsitory_<version>_x64_en-US.msi` |
| macOS 13 or newer (Intel and Apple silicon) | `Browsitory_<version>_universal.dmg` |
| Linux (x64) | `.AppImage`, `.deb` (Debian, Ubuntu) or `.rpm` (Fedora, openSUSE) |

On Linux, the app needs glibc 2.39 or newer (for example Ubuntu 24.04, Debian 13, Fedora 40 or
newer) and WebKitGTK 4.1. [Compatibility and support](compatibility.md) lists every supported
system and what is tested on it. On macOS 12 and older the app may still start, but it isn't
supported or tested there, and a later release will refuse to install on them.

The installers are not signed with an Apple or Microsoft certificate yet, so your system may
warn you the first time:

- **macOS:** if macOS says it can't check the app, open **System Settings → Privacy &
  Security** and choose **Open Anyway** next to the message about Browsitory.
- **Windows:** if SmartScreen stops the installer, choose **More info**, then **Run anyway**.

**One window.** The desktop app runs once per user: starting it again (from the Start menu, a
desktop entry or the Dock) brings the window that is already open to the front, also when it is
minimized or on another desktop, instead of starting a second copy on the same tabs and
settings. Folders named on the second start (`browsitory <folder>`, **Open With**) open there.

**Browsitory on the command line.** `browsitory <folder>…` opens repositories from a terminal
(see [Open from the command line](opening-repositories.md#from-the-command-line-or-the-file-manager)).
The `.deb` and `.rpm` install the command as `/usr/bin/browsitory`, already on your `PATH`. For
the others, put it there yourself:

- **AppImage:** make the file executable and link it as `browsitory` into a folder on your
  `PATH`, for example `ln -s ~/Applications/Browsitory_<version>_amd64.AppImage
  ~/.local/bin/browsitory`.
- **macOS:** add `alias browsitory=/Applications/Browsitory.app/Contents/MacOS/browsitory` to
  your `~/.zshrc`.
- **Windows:** the folder Browsitory is installed in (`%LOCALAPPDATA%\Browsitory` for the `.exe`
  installer, `C:\Program Files\Browsitory` for the `.msi`) holds the app's program,
  `browsitory.exe`. Add that folder to your `PATH` (search the Start menu for "Edit environment
  variables for your account", select **Path**, **Edit…**, **New**), and `browsitory <folder>`
  works in a new Command Prompt or PowerShell window.

??? note "Details: the program was called `tauri-app` up to 0.25.0"

    Up to 0.25.0 the app's program was `tauri-app` (`tauri-app.exe` on Windows, with a
    `browsitory.cmd` beside it). An update replaces it with `browsitory`: the Windows installers
    remove `tauri-app.exe` and `browsitory.cmd` and move the Start-menu and desktop shortcuts to
    the new program. A taskbar pin may need to be made again, and an alias or script of your
    own that names `tauri-app` needs the new name. On Linux, a `.deb` or `.rpm` update straight
    from 0.25.0 closes the app instead of restarting it: start it again from the menu.

**Updates.** The desktop app checks for new versions by itself and offers to restart when one
is ready (see [The main window](main-window.md)). To check only when you ask, clear **Check for
updates automatically** in **Preferences → Updates**. This works for every installer, including
the Linux `.AppImage`, `.deb` and `.rpm`. A `.deb` or `.rpm` update installs the new package for
the whole system, so Linux asks for your password when you restart to update.
When a new version needs a newer system than yours (a newer macOS, Windows build or, on Linux,
glibc), the app doesn't download it: the update notice says which system the new version needs
and that the version you have is the last one for your system (see
[Compatibility](compatibility.md#supported-systems)).

**`.rpm` signing key.** The `.rpm` is signed, and Fedora 45 and newer refuse an update whose
signing key isn't imported. Import Browsitory's key once, before installing or updating:

```bash
sudo rpm --import https://github.com/rene-langer/browsitory/releases/latest/download/browsitory-rpm-signing-key.asc
```

??? note "Details"
    Without the key, updating from inside the app fails on Fedora 45 and newer: the notice says
    "Couldn't install update v…: Failed to install package". Import the key as above, then click
    **Restart to update** again. Browsitory 0.16.0 and older `.rpm` packages are not signed, so
    updating to them failed there whatever you imported; to install one of those by hand anyway,
    use `sudo dnf install --nogpgcheck ./Browsitory-<version>-1.x86_64.rpm`. Updating from them
    to a signed version works from inside the app once the key is imported.

## VSCode extension

The extension needs VSCode 1.134 or newer on Linux x64, macOS (Intel or Apple silicon) or
Windows x64. On Linux its helper program is built without a dependency on the system's C
library, so it runs on any distribution VSCode does (Alpine Linux excepted, which VSCode
counts as a platform of its own).

It also works in remote windows (WSL, Remote - SSH, Dev Containers, and GitHub Codespaces in
desktop VSCode or in the browser): it runs on the remote machine, which then has to be Linux
x64, such as Ubuntu 22.04, Debian 12 or RHEL 9 and newer. It doesn't run in vscode.dev, which
has no machine to run it on, or in a virtual workspace such as GitHub Repositories (Remote
Repositories), whose files aren't on a disk.

- **Visual Studio Marketplace** (VSCode): open the Extensions view and search for
  "Browsitory" and choose **Install**, or run
  `code --install-extension browsitory.browsitory`.
- **Open VSX** (VSCodium, Cursor, Gitpod and other editors that use it): search for
  "Browsitory" in the editor's Extensions view, or see
  <https://open-vsx.org/extension/browsitory/browsitory>.
- **From a `.vsix` file:** each [GitHub release](https://github.com/rene-langer/browsitory/releases)
  has one package per platform. Download the one for your platform and run
  `code --install-extension browsitory-<version>-<platform>.vsix` (or use **Extensions: Install
  from VSIX…**). A `.vsix` install doesn't update itself.

Then run **Browsitory: Open** from VSCode's Command Palette, press Ctrl+K Ctrl+G (Cmd+K Cmd+G
on macOS), or click **Browsitory** in the status bar. It opens the repository of the file in the
active editor. Without one, the first time, it opens your workspace's repositories, each in a
tab, next to the tabs you had open in this window last time: the workspace folders' repositories and those
directly inside a workspace folder (one folder down, also inside another repository). When there
are several, a list asks which ones to open, all ticked. With none of those, pick a repository
folder. Browsitory opens in the active editor group and comes back after you reload the window,
with that window's tabs (each window keeps its own, see [Tabs](tabs.md)).

On macOS, Cmd+K clears the terminal while the terminal has the focus, so Cmd+K Cmd+G doesn't
work there. To change the key, open VSCode's **Keyboard Shortcuts** and search for
"Browsitory: Open". To hide the status bar button, turn off the **Browsitory › Status Bar:
Enabled** setting (`browsitory.statusBar.enabled`).

In a folder you haven't trusted (VSCode's Restricted Mode), Browsitory works as usual, except
that it runs none of the repository's programs: an action that would run one of its git
[hooks](hooks.md) (a commit with a `pre-commit` hook, a push with a `pre-push` hook) is refused,
saying so, git's automatic maintenance doesn't run, and your
[user commands](user-commands.md#safety) don't run. Trust the folder to lift this (see
[Opening repositories you don't trust](security.md#in-vscode)).

If Browsitory's helper program can't start on a machine, the panel says "Browsitory sidecar
couldn't start" with the reason it gave (the **Browsitory** output channel has all of it).
Close and reopen the panel to try again.

### Browsitory in the VSCode menus

- **Open in Browsitory**: right-click a folder in the Explorer, or choose it in the **…** menu of a
  Git repository in the Source Control view, to open that repository's tab.
- **Show File History in Browsitory**: right-click a file in the Explorer, an editor's tab, or
  inside an editor (also in the Command Palette) to see the file's [history](file-history.md).
- **Show Line History in Browsitory**: select lines in an editor and right-click them to see
  the [history of those lines](file-history.md#history-of-lines). The line numbers count in the
  last commit (HEAD), so in a file with uncommitted changes above the selection the history may
  be of other lines.
- **Show Blame in Browsitory**: right-click a file in the Explorer, an editor's tab, or inside
  an editor (also in the Command Palette) to see the file's [blame](history.md) as of
  the last commit (HEAD), scrolled to the line the cursor is on and marking it. As with line
  history, in a file with uncommitted changes above the cursor that may be another line. **×**
  or Escape closes the blame; picking a commit does too. A binary file, a file too large to
  blame and a file not committed yet have no blame; Browsitory says so.
- **Show Folder History in Browsitory**: right-click a folder in the Explorer to see the
  [history of that folder](file-history.md#folder-history). On a repository's top folder it
  opens the repository, whose history is the whole graph.
- On a change in the Source Control view (under **Changes** or **Staged Changes**), right-click
  for **Show Changes in Browsitory**, which opens the repository's uncommitted changes with that
  file selected in the same list (staged or unstaged), where you can stage single lines; and for
  **Show File History in Browsitory** and **Show Blame in Browsitory**. With several changes
  selected, they take the first.
- **Show Commit in Browsitory**: right-click a commit in the **Timeline** view (in the Explorer)
  to select that commit in Browsitory's graph. Browsitory loads as much history as it needs, as
  [Go to commit…](history.md) does.
- **Show in Browsitory** in the hover of a commit in VSCode's inline blame, the **Timeline** view
  or the Source Control **Graph** does the same.

??? note "Details: when the hover has no Show in Browsitory"
    VSCode shows the hover links of only one extension. For a repository with a GitHub remote
    that is VSCode's own GitHub extension (**Open on GitHub**), and an extension that adds hover
    links and started before Browsitory keeps its links too. VSCode also adds no extension links
    for commits you haven't pushed yet. If Browsitory's link hides another extension's links you
    want, turn off the **Browsitory › Git Hover: Enabled** setting (`browsitory.gitHover.enabled`).

### Keyboard shortcuts in VSCode

VSCode uses some of Browsitory's keys itself (F5 starts debugging, Ctrl+W closes the editor,
Ctrl+K starts a key chord). While Browsitory has the focus, the extension's own keybindings run
those keys in Browsitory instead: the command palette, Refresh, Fetch, F6 between panes, the
sidebar, the tab keys and Back/Forward (see [Keyboard shortcuts](command-palette.md#keyboard-shortcuts)).
Everywhere else they keep doing what VSCode does. To change them, open VSCode's **Keyboard
Shortcuts** and search for "Browsitory".

In a remote window (WSL, Remote - SSH, Dev Containers), the keys you change there still work,
but Browsitory's shortcut sheet, command palette and tooltips show the built-in keys: your
`keybindings.json` is on your own computer, where the extension can't read it.

In VSCode, a few things work the VSCode way: files open in VSCode's editor, diffs in its diff
view, conflicts in its merge editor and terminals in its integrated terminal (see
[External tools](external-tools.md#in-vscode)). To clone or create a repository, use VSCode's
own **Git: Clone** and **Git: Initialize Repository**.
