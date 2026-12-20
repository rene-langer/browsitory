# Opening repositories you don't trust

A repository brings more than its files. A clone holds only what was committed, but a
repository you got as a folder (an archive, a shared drive, a USB stick, a colleague's copy)
also brings its `.git` folder: its git config (`.git/config`) and its hooks (`.git/hooks`). Some
of those settings name programs that git runs. This page says which of them Browsitory runs,
which it ignores, and how that compares to git.

The short version: Browsitory runs a repository's hooks, as git does, so **only open
repositories you trust**, above all folders you didn't clone yourself. Apart from hooks and git's
own maintenance (see below), it never runs a program that only the repository's own config names: tools, signing programs, SSH
commands, filters and drivers come from your own git config (global, XDG or system) or from
Browsitory's Preferences, or don't run at all. Your proxy and certificate settings come from
your own config too. A clone, in Browsitory as in git, copies neither
the remote's config nor its hooks.

## What a repository can make Browsitory run

"Repository config" below means `.git/config`, plus any file it includes. "Your config" is your
global, XDG and system git config.

| What the repository sets | What Browsitory does | What git does |
|---|---|---|
| Hooks in `.git/hooks`, a `core.hooksPath`, a `hook.<name>.command` | Runs them on the actions listed in [Hooks](hooks.md), also when only the repository's config sets them. Opening the repository or looking at it runs none. | The same. |
| `core.fsmonitor` | Never runs it: libgit2, the Git library Browsitory uses, has no file system monitor support. | Runs it on `git status` and most commands that read the work tree. |
| Filter drivers (`filter.<name>.clean`, `.smudge`, `.process`: Git LFS, git-crypt) | Never runs them, from any config, and refuses to store or write the files they apply to (see [Troubleshooting](troubleshooting.md#git-lfs-git-crypt-and-other-filter-drivers)). | Runs them. |
| `textconv`, `diff.<driver>.command`, `diff.external` | Never runs them: diffs show the stored content. | Runs them for diffs. |
| Merge drivers (`merge.<name>.driver`) | Never runs them, from any config: the file is left conflicted for you (see [Resolving conflicts](conflicts.md)). | Runs them. |
| Diff and merge tools (`diff.tool`, `merge.tool`, `difftool.<name>.*`, `mergetool.<name>.*`) | Reads them from your config only; a tool only the repository sets is ignored, and the error says so (see [Diff and merge tools](external-tools.md#diff-and-merge-tools)). | Reads the repository's config too. |
| Signing programs (`gpg.program`, `gpg.openpgp.program`, `gpg.ssh.program`) and `gpg.ssh.allowedSignersFile` | Reads them from your config only. Selecting a signed commit runs your gpg or ssh-keygen to check it (see [Signing](signing.md)). | Reads the repository's config too. |
| `core.sshCommand`, `GIT_SSH_COMMAND`, `GIT_SSH` | Never reads them: SSH remotes use the built-in SSH or the **SSH program** from Preferences (see [SSH program](external-tools.md#ssh-program)). | Runs them through a shell. |
| SSH host keys | The built-in SSH connects only to a server whose host key your `known_hosts` files list. An unknown key is added only after you compare its fingerprint and choose **Trust host**; a key that differs from the recorded one is refused, with no way past it in Browsitory (see [Built-in SSH](external-tools.md#built-in-ssh)). Nothing in a repository changes which files are read. | `ssh` asks about an unknown key and refuses a changed one, the same way. |
| Credential helpers (`credential.helper`) | Never runs them, from any config. HTTPS remotes use the token you saved in Browsitory, and a token goes only to the host it was saved for. | Runs them, also from the repository's config. |
| `include.path`, `includeIf` | Reads them as git does, `includeIf "hasconfig:remote.*.url:…"` included. A file the repository's config includes counts as repository config for every rule on this page. | The same. |
| Submodule URLs (`.gitmodules`) | Clones and fetches from them. A local folder or a `file://` URL only with `protocol.file.allow` set to `always` in your config (see [Worktrees and submodules](worktrees-and-submodules.md)). A submodule path that leaves the work tree is refused. | The same (git 2.38.1 and later). |
| A submodule update command (`update = !⟨command⟩`) | Never runs it, from `.gitmodules` or from the repository's config. | Runs it from the repository's config. |
| Proxy and TLS settings (`http.proxy`, `remote.<name>.proxy`, `http.<url>.proxy`, `http.sslVerify`, `http.sslCAInfo`, `http.sslCAPath`) | Reads them from your config and git's environment variables (`https_proxy`, `GIT_SSL_NO_VERIFY`, `GIT_SSL_CAINFO` …) only; the repository's config can't set or change them. A CA certificate Browsitory trusts stays trusted for every repository until you quit it (see [Troubleshooting](troubleshooting.md#a-remote-cant-be-reached-behind-a-proxy-or-an-internal-ca)). | Reads the repository's config too. |
| Remotes and other transfer settings (`remote.<name>.url`, `url.<base>.insteadOf`, `http.extraHeader` …) | Uses them from the repository's config, as git does: they decide where that repository's fetches and pushes go and what they send. **Fetch automatically** is off unless you turn it on. | The same. |

After a commit, a fetch, a pull, a merge that fast-forwards and applying patches as commits,
Browsitory runs `git maintenance run --auto`, as git does after these (see
[Repacking](branches-and-remotes.md#fetching)). That is git itself, so it reads the repository's
config as git always does, and its automatic gc can run the repository's `pre-auto-gc` hook.
Without git installed nothing runs.

??? note "Details"
    - **Files in the work tree.** A repository can hold a symbolic link where a tracked file or
      folder used to be. Before Browsitory overwrites or deletes tracked files (a hard reset,
      discarding changes, an abort, undo), it removes such a link (only the link, never what it
      points to) instead of writing through it to a place outside the repository.
    - **Opening files.** Without an editor set in Preferences, **Open in editor** opens a file
      with your system's default app, and refuses files the system might run instead of open
      (programs, scripts, launchers, disk images; see [Opening files](external-tools.md#opening-files)).
      Your editor, terminal and your own commands get file and branch names as plain arguments,
      never through a shell.
    - **Your own commands** are kept in Browsitory's settings, never in a repository, so a
      repository can't add or change one (see [Your own commands](user-commands.md#safety)).
    - **`protocol.<name>.allow`** counts only for the `file` transport of submodules. libgit2
      has no transport that runs a command (such as git's `ext::`), so the other values don't
      matter for safety.

## Folders owned by another user

Like git, Browsitory refuses a repository whose folder or `.git` folder is owned by another
user, with "repository path '…' is not owned by current user". A shared folder, a drive from
another computer or a folder an administrator created can be such a case. If you trust it, add
it to `safe.directory` in your global git config, as git asks you to:

```sh
git config --global --add safe.directory /srv/shared/project
```

The path is the repository's top folder (for a bare repository, the repository folder itself).
`*` trusts every folder. Only your global and system config count: a repository can't mark
itself safe. A value ending in `/*`, which git 2.46 and later accept for every folder below a
path, isn't understood: list each repository, or use `*`.

## In VSCode

The VSCode extension follows the same rules: it is the same Browsitory behind the panel. **Open
in editor**, **Open in diff tool**, **Open in merge tool** and **Open terminal here** open in
VSCode itself, so your editor, terminal and git diff and merge tool settings aren't used there.

The extension doesn't declare support for VSCode's Restricted Mode, so VSCode keeps it disabled
in a window whose folder you haven't trusted; trust the folder (**Manage Workspace Trust**) to
use it. Should it run in Restricted Mode, your own commands still don't run there, and the menus
and the command palette say why.
