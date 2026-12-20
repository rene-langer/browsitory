# Browsitory for VSCode

A full Git client in a VSCode editor tab. Browsitory shows your history as a commit graph and
lets you stage, commit, branch, merge, rebase, stash and tag without leaving the editor, with
undo for most of it. It is the same app as the
[Browsitory desktop client](https://github.com/rene-langer/browsitory), running inside VSCode.

> Browsitory is new. Please report problems on
> [GitHub](https://github.com/rene-langer/browsitory/issues).

![Browsitory: sidebar, commit graph and working tree changes](https://raw.githubusercontent.com/rene-langer/browsitory/main/docs/guide/assets/overview.png)

## Features

- **Commit graph.** Browse history newest first, with branches and tags on their commits.
  Choose which branches the graph shows, search commits, compare two commits or branches, and
  follow one file's history.
- **Staging and committing.** Stage whole files, single hunks or single lines. Discard or
  ignore files. Amend, add co-authors, sign commits, and run your commit hooks.
- **Branches and remotes.** Create, check out, rename, merge and delete branches. Fetch,
  pull and push. Set upstreams and manage remotes.
- **Rebase and history rewriting.** An interactive rebase planner, cherry-pick, revert, reset,
  squash and reorder commits. Resolve conflicts in Browsitory or in VSCode's merge editor.
- **Undo and redo** for most Git actions, discards included, and a reflog view.
- **Stashes, tags, worktrees and submodules**, each in its own sidebar section.
- **Pull requests** for GitHub and Bitbucket remotes: list them and open new ones.
- **Command palette** (Ctrl+K, or Cmd+K on macOS) with almost every action, and keyboard
  shortcuts for the rest.
- **Your own commands** in the menus and the palette, run on the selected commit, branch or
  files (in trusted workspaces), and an **operation log** of what Browsitory ran, with its
  hooks' output.
- **VSCode integration.** Files open in VSCode's editor, diffs in its diff view, conflicts in
  its merge editor, and terminals in its integrated terminal. **Open in Browsitory**, **Show
  File History in Browsitory** and **Show Line History in Browsitory** in the Explorer, editor
  and Source Control menus, and Browsitory's shortcuts as VSCode keybindings you can change.

![Staging a change, with the diff and the commit message](https://raw.githubusercontent.com/rene-langer/browsitory/main/docs/guide/assets/staging.png)

![A merge stopped on a conflict, with the resolve controls](https://raw.githubusercontent.com/rene-langer/browsitory/main/docs/guide/assets/conflict.png)

## Getting started

1. Install Browsitory from the Extensions view.
2. Run **Browsitory: Open** from the Command Palette (Ctrl+Shift+P, or Cmd+Shift+P on macOS).
   It opens the repository of the file you are editing, or your workspace folders'
   repositories.
3. Without one, pick a repository folder.

To clone or create a repository, use VSCode's own **Git: Clone** and **Git: Initialize
Repository**, then open it in Browsitory.

The [user guide](https://rene-langer.github.io/browsitory/) describes every feature. Inside
Browsitory, run **Open user guide** from its command palette.

## Requirements

- VSCode 1.134 or newer, on desktop.
- One of these platforms: Linux x64, macOS (Intel or Apple silicon), Windows x64. Each
  platform gets its own package with a matching native helper program, so you don't need Git
  or any other tool installed.
- On Linux, any distribution VSCode runs on: the helper program doesn't depend on the system's
  C library (Alpine Linux, a platform of its own for VSCode, isn't supported).
- Remote windows (WSL, Remote - SSH, Dev Containers, GitHub Codespaces in desktop VSCode or in
  the browser) work: Browsitory runs on the remote machine, which needs to be Linux x64 (for
  example Ubuntu 22.04, Debian 12 or RHEL 9 and newer). There Browsitory shows its built-in
  shortcut keys, even for keys you changed in VSCode (they still work).
- Browsitory does not run in vscode.dev, or in virtual workspaces such as GitHub Repositories,
  whose files aren't on a disk.
- In Restricted Mode (a folder you haven't trusted) it works, but runs none of the repository's
  programs: an action that would run one of its git hooks is refused, saying so, and your user
  commands don't run.

## Install from a VSIX file

Each [GitHub release](https://github.com/rene-langer/browsitory/releases) also has one
`.vsix` file per platform. Download the one for your platform and run:

```sh
code --install-extension browsitory-<version>-<platform>.vsix
```

A `.vsix` install doesn't update itself.

## Links

- [User guide](https://rene-langer.github.io/browsitory/)
- [Release notes](https://github.com/rene-langer/browsitory/blob/main/CHANGELOG.md)
- [Report a problem](https://github.com/rene-langer/browsitory/issues)
- [Privacy notice](https://rene-langer.github.io/browsitory/privacy/): the extension collects
  no data and sends no telemetry
- [Source code](https://github.com/rene-langer/browsitory)

## Licence

Browsitory is MIT-licensed. The native helper program links libgit2 (GPL-2.0 with a linking
exception) and other libraries; see `THIRD_PARTY_NOTICES.md` in the package.
