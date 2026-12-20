# Compatibility and support

Browsitory uses [semantic versioning](https://semver.org/): a version is
`MAJOR.MINOR.PATCH`. From 1.0.0 on, this page says what that promises, which systems Browsitory
runs on, and which versions get fixes.

## What a version number promises

- **Patch** (1.0.0 → 1.0.1): fixes only. Nothing you set up stops working.
- **Minor** (1.0 → 1.1): new features, and deprecations (see below). What you set up keeps
  working, and a deprecated setting or command still works.
- **Major** (1.x → 2.0): may remove what an earlier minor version deprecated, or change the
  things below in ways that need you to act. The changelog says what and how.

The promise covers what you set up or script against:

- **Settings** in `config.toml` (see [Privacy](privacy.md#data-kept-on-your-computer)
  for where it is): the names and meaning of its keys, including your
  [workspaces](workspaces.md), [your own commands](user-commands.md) and
  [changed keyboard shortcuts](command-palette.md#change-the-shortcuts) (the `[keybindings]`
  section and the action ids it uses).
- **The VSCode extension's** setting ids (such as `browsitory.statusBar.enabled`), command ids
  (such as `browsitory.open`), and the menus it adds its commands to, so your
  `settings.json` and `keybindings.json` keep working.
- **The command line**: `browsitory <folder>…` (see
  [Open from the command line](opening-repositories.md#from-the-command-line-or-the-file-manager)).
- **What Browsitory writes into a repository** beyond what git writes, such as a paused
  rebase's state and the [undo history](undo-redo.md): a later 1.x version reads what an earlier
  1.x version wrote.

Not covered, and free to change in any release:

- the layout, wording and look of the app and the extension's panel;
- the messages between Browsitory's parts (the app's window and its backend, the extension and
  its `vscode-sidecar` program): they always come from the same version;
- log files and their format;
- anything the changelog marks as experimental.

### Upgrading and downgrading

The desktop app and the extension share `config.toml` and update on their own, so an older
version regularly reads a file a newer one wrote. A setting value an older version doesn't know
reads as that setting's default, and the older version keeps the keys it doesn't know when it
saves. A downgrade within 1.x may lose:

- settings only the newer version has (they apply again after you update);
- the [undo history](undo-redo.md), when the newer version stored it in a format the older one
  can't read: the older version then starts with an empty history and leaves the file alone.

Downgrading across a major version is not supported.

## Deprecation

A setting, command id, shortcut action or command-line option that is going away is first
deprecated in a minor release: it keeps working, and the changelog lists it under
"Changes in behaviour" with what to use instead. It is removed at the earliest in the next major
release, again listed under "Changes in behaviour".

## Supported versions

Only the latest release is supported, for both the desktop app and the extension: bug fixes
and security fixes ship as a new version, and older versions get no backports.
The desktop app checks for updates by itself (see [Install](install.md)), and the marketplaces
update the extension. Report security problems as
[the security policy](https://github.com/rene-langer/browsitory/blob/main/SECURITY.md) says,
not in a public issue.

## Supported systems

"Tested" below means Browsitory's automated tests run there on every change; "built" means a
release is built for it and its packages are checked, but nothing runs it automatically. The
release checklist also has a manual update test, on Linux and, where possible, on macOS and
Windows.

| System | Minimum | Status |
|---|---|---|
| Linux x64 (desktop app) | glibc 2.39 (Ubuntu 24.04, Debian 13, Fedora 40 or newer) and WebKitGTK 4.1 | Built on Ubuntu 24.04; tested (backend tests and the app's end-to-end tests) on GitHub's current Ubuntu runner |
| macOS, Apple silicon | macOS 13 | Tested (backend tests) on GitHub's `macos-latest` runner |
| macOS, Intel | macOS 13 | Built only (the app as part of the universal `.dmg`), not tested |
| macOS 12 and older | not supported | The app may still start there, but nothing tests it |
| Windows x64 | Windows 10 and 11, with Microsoft Edge WebView2 | Tested (backend tests) on GitHub's `windows-latest` runner (Windows Server) |
| VSCode extension | VSCode 1.134 | End-to-end tests run on Linux in one pinned, recent VSCode release; 1.134 itself is not tested. The macOS and Windows packages are built and checked only |
| VSCode extension on Linux x64 | any distribution VSCode runs on, Alpine Linux excepted | Its helper program starts in Ubuntu 22.04, Debian 12, Rocky Linux 9 and Amazon Linux 2023 containers on every change |

The extension runs on Linux x64, macOS and Windows x64 as the desktop app does, with the macOS
floor above. In a remote window (WSL, Remote - SSH, Dev Containers, GitHub Codespaces) it runs on
the remote machine, which has to be Linux x64; see [Install](install.md#vscode-extension).
Editors that install from Open VSX (VSCodium, Cursor and others) are not tested.

??? note "Details"
    - **Linux:** the Linux packages need at least the glibc of the system they are built on,
      Ubuntu 24.04. That leaves out Ubuntu 22.04, Debian 12 and RHEL, Alma and Rocky Linux 9;
      this is deliberate, so the builds can keep using a supported build image. The extension's
      helper program doesn't have this floor: it is built without a dependency on the system's C
      library.
    - **macOS:** macOS 13 is the oldest supported version. The app doesn't yet declare it, so
      macOS 10.13 to 12 may still install and start it, unsupported and untested. A later
      release will refuse to install below macOS 13; the updater already checks the macOS
      version before it offers an update (see below), so that update never leaves an app that
      won't start. Only the runner's macOS version, on Apple silicon, is tested.
    - **Windows:** the installers download WebView2 when it is missing, so installing on a
      computer without WebView2 needs an internet connection. Windows 11 and current Windows 10
      have it already.

A floor is raised only in a minor or major release, never in a patch, and the changelog says so
under "Changes in behaviour". The VSCode floor follows the extension API the extension needs;
the Linux floor moves when the build image is retired.

### When a new version needs a newer system

Each desktop release says which macOS version, Windows build and, on Linux, which glibc version
it needs. From version 1.0.0 on, the app compares this with your system before it downloads an
update. When your system is older, it doesn't download the update and
shows a notice instead, for example: "Browsitory v1.2.0 needs macOS 13.0 or newer. This Mac has
macOS 12.7.4, so v1.1.0 is the last version of Browsitory for it." **Dismiss** hides the notice
until you check for updates yourself; the version you have keeps working. After you update your
system, the next check offers the update again.

??? note "Details"
    - Versions before 1.0.0 don't check: they offer every new release, whatever your system.
      Floors rise only after 1.0.0, but a version before 1.0.0 that updates straight to such a
      release can still install a version that doesn't start on an older system.
    - When the app can't read your system's version, it offers the update, as before.
    - The VSCode extension is updated by your editor, which applies the VSCode floor itself.

## Git

Browsitory doesn't need git installed: it brings its own Git library (libgit2). It reads and
writes repositories in git's usual format, SHA-1 object ids and files for refs, so the git
command line works on the same repository side by side. Repositories that use SHA-256 object
ids or the reftable ref format aren't supported.

Where Browsitory does run the git command line, git is optional:

- **Automatic maintenance:** after a commit, fetch, fast-forward merge or applied patches,
  Browsitory runs `git maintenance run --auto` as git does, if `git` is on your `PATH`.
  This needs git 2.29 or newer, the first release with `git maintenance`; without git, nothing
  repacks.
- **Hooks on Windows** need the `sh.exe` that comes with Git for Windows (see [Hooks](hooks.md)).

Browsitory's behaviour is compared with the git command line in its tests: the git version on
GitHub's runners, and git 2.56 for the behaviour it copies. Older git versions are not tested
against repositories Browsitory wrote.
