# External tools

## Opening files

Every changed file, every file of a commit or a stash and every file in a compare has a "…"
button and a
right-click menu with **Open in editor**, **Reveal in file manager** and **Open in diff tool**
(**Open in merge tool** for a conflicted file). The palette has "Open current file in editor"
and "Open current file in diff tool".

Set your editor in **Preferences → External tools** (the gear button in the header, or
"Preferences…" in the palette). The command is split into words the way a shell would, but never run through a
shell, and these placeholders are replaced inside each word:

- `{file}`: the file's full path (added at the end when the command has no `{file}`)
- `{line}`: the first changed line, or 1
- `{dir}`: the repository's root folder

Examples: `code --goto {file}:{line}`, `subl {file}:{line}`, or on Windows
`"C:\Program Files\Sublime Text\subl.exe" {file}:{line}`.

Without an editor setting, the file opens with your system's default app. Files the system
might run instead of open are refused on every platform (a Windows installer can still run on
Linux or macOS through Wine): programs and installers (`.exe`, `.msi`, …), scripts (`.sh`,
`.py`, `.bat`, `.ps1`, …), shortcuts and launchers (`.lnk`, `.desktop`, `.app`, …), disk images
that mount when opened (`.iso`, `.vhd`, `.dmg`, …), also when the name ends in a dot or space
(`setup.exe.`), files with the execute bit on macOS and Linux, and files whose contents start like
a script, program or installer, or, on Linux, like a desktop launcher (unless the name ends in a
document extension such as `.txt` or `.md`). Set an editor to open those.

Don't wrap an editor or terminal command in `sh -c '…'` or `cmd /c …`: Browsitory deliberately
passes the file path as one plain argument, and a shell would read shell syntax in file names
(a repository can contain a file called `$(rm -rf ~).txt`). A command is saved and checked
when you leave its field or press Enter; one with an unclosed quote is refused and stays in the
field, with the reason below it, for you to fix.

Apps started from the macOS Dock (or a Linux desktop launcher) may not see your shell's `PATH`.
If an editor, terminal or diff tool isn't found, use its absolute path, for example
`/usr/local/bin/code --goto {file}:{line}` or `git config --global difftool.meld.path
/opt/homebrew/bin/meld`.

## Terminal

Right-click a repository tab (or focus it and press Shift+F10 or the Menu key) for **Open
terminal here** and **Reveal repository**; both are also in the palette. The terminal starts
in the repository's root folder. Without a terminal setting Browsitory uses:

- macOS: Terminal.app
- Windows: Windows Terminal (`wt`), else a `cmd` window
- Linux: `$TERMINAL`, else the first of `x-terminal-emulator`, GNOME Terminal, Konsole, Xfce
  Terminal, Alacritty, kitty and xterm that is installed

A terminal command in Preferences can use `{dir}`, for example `kitty --directory {dir}` or
`wezterm start --cwd {dir}`.

## Built-in SSH

Fetch, pull, push and clone reach SSH remotes (`ssh://…` and `git@host:org/repo.git`) through
Browsitory's built-in SSH unless you set an [SSH program](#ssh-program). It signs in the way
OpenSSH does:

1. with your SSH agent, when one runs (`SSH_AUTH_SOCK`; on Windows, OpenSSH's agent service),
2. then with your key files: the ones `IdentityFile` names in `~/.ssh/config` for the host,
   else `~/.ssh/id_rsa`, `~/.ssh/id_ecdsa` and `~/.ssh/id_ed25519`.

For a key protected by a passphrase, a dialog asks for the passphrase. Browsitory uses it for
that one connection and never stores it: the next transfer asks again. To type it once per
session, load the key into your agent (`ssh-add`).

It reads these lines of `~/.ssh/config` for the host the remote names, so an alias such as
`git@work:team/app.git` works as in a terminal: `HostName`, `User`, `Port`, `IdentityFile`
and `IdentitiesOnly`, in `Host` blocks (patterns with `*`, `?` and `!`), and `Include`.

The first time you connect to a server, a dialog shows its host key's fingerprint
(`SHA256:…`). Compare it with the one the server's owner publishes (GitHub, GitLab and
Bitbucket list theirs) before you choose **Trust host**: Browsitory then adds the key to
`~/.ssh/known_hosts`, as `ssh` does, and you try again. If a server shows a different key than
the one recorded, the connection is refused and the dialog says which `known_hosts` line holds
the old key. It offers no way past that: someone could be intercepting the connection. If the
server's owner confirms the new key, delete that line yourself and connect again.

??? note "Details"
    **`~/.ssh/config`.** The first value found for a setting wins, as in OpenSSH, and a port
    in the remote's URL beats `Port`. `IdentityFile` takes `~`, `%d`, `%h`, `%r`, `%u` and
    `%%`. `IdentitiesOnly yes` skips the agent. `Match` blocks are skipped, and every other
    keyword (`ProxyJump`, `ProxyCommand`, `UserKnownHostsFile`, `HostKeyAlias`,
    `CertificateFile`, …) is ignored: for those, set `ssh` as the
    [SSH program](#ssh-program). Only your own file is read, not the system's
    (`/etc/ssh/ssh_config`).

    **Known hosts.** Browsitory checks `~/.ssh/known_hosts`, `~/.ssh/known_hosts2` and the
    system's `ssh_known_hosts` files (`/etc/ssh/`, on Windows `%PROGRAMDATA%\ssh\`), with
    plain and hashed host names, `[host]:port` entries, patterns and `@revoked`.
    `@cert-authority` lines don't count: the built-in SSH has no host certificates. A key of
    another type recorded for the host leaves the server's key unknown, as in OpenSSH. A
    trusted key is written as `host keytype key` (`[host]:port …` for a port other than 22),
    never hashed; a missing `~/.ssh` folder is made readable by you only.

    **Key formats.** The built-in SSH reads OpenSSH and PEM keys of every type (Ed25519,
    ECDSA, RSA), with or without a passphrase, on Linux, macOS and Windows alike. DSA keys
    (`ssh-dss`, `-----BEGIN DSA PRIVATE KEY-----`) don't work: its SSH library is built without
    DSA, which OpenSSH also turned off by default in version 9.8; make an Ed25519 key instead
    (`ssh-keygen -t ed25519`). A key file it can't read is skipped. A wrong passphrase reads, to the built-in SSH, like a
    key the server refuses, so the dialog asks again after either.

    **The background fetch** never asks: a remote whose key needs a passphrase, or whose server
    shows a key `known_hosts` doesn't list, is skipped with a notice. Fetch it once yourself.

    **Failures.** With no agent and no key file the server accepts, the transfer fails as
    "SSH agent unavailable or has no matching key". Add your key to the agent (`ssh-add`), put
    it in `~/.ssh` or name it with `IdentityFile`, or set an SSH program.

## SSH program

Fetch, pull, push and clone reach SSH remotes (`ssh://…` and `git@host:org/repo.git`) through
Browsitory's [built-in SSH](#built-in-ssh). To use your own SSH setup instead (your `~/.ssh/config`, `ProxyJump`, hardware keys, your known hosts), set **SSH
program** in **Preferences → External tools**, in the desktop app and in VSCode:

- `ssh` (OpenSSH, also on Windows 10 and later), or its absolute path such as `/usr/bin/ssh` or
  `C:\Windows\System32\OpenSSH\ssh.exe`
- `plink` or `C:\Program Files\PuTTY\plink.exe` (PuTTY), which then uses your saved PuTTY
  sessions and Pageant

Enter only the program, without options: Browsitory starts it directly, never through a shell,
with the options Git would use. Put options in `~/.ssh/config` (or a PuTTY session) instead. A
program that can't be found is refused when you leave the field. Empty the field to go back to
the built-in SSH.

The program can't ask you anything in a terminal. OpenSSH asks for a passphrase through
`SSH_ASKPASS` if you set one up, else signs in only with your agent or a key without a
passphrase; an unknown host key fails the connection (connect once with `ssh` in a terminal to
accept it). plink never asks. The automatic background fetch never lets the program ask.

??? note "Details"
    **`core.sshCommand`, `GIT_SSH_COMMAND` and `GIT_SSH` are ignored**, with the SSH program
    and with the built-in SSH. Git runs them through a shell, and `core.sshCommand` can come
    from a repository's own `.git/config`, which arrives with the folder (an archive, a shared
    drive), so honouring it would let a repository run commands when you fetch. Set the
    program here and the options in `~/.ssh/config`.

    **Program names.** `plink` and `tortoiseplink` (with or without `.exe`) get PuTTY's options
    (`-P` for a port, always `-batch`); every other program gets OpenSSH's (`-p` for a port).
    The background fetch adds `-o BatchMode=yes` for OpenSSH-style programs.

    **Errors.** When the program fails, the transfer fails with its exit code and the last lines
    it printed. When it sends or takes nothing for two minutes, Browsitory stops it, as it does
    a stalled connection of the built-in SSH. A remote whose user, host or path starts with `-`
    is refused before the program runs. If the program set here is gone (uninstalled, moved),
    SSH transfers fail with a message that says so until you change the setting; they never
    switch to the built-in SSH on their own.

    **Credentials.** A remote's **SSH agent** choice in **Manage credentials…** applies to the
    built-in SSH only; with an SSH program, the program signs in.

## .gitignore and .gitattributes

The same tab menu has **Open .gitignore** and **Open .gitattributes**, which open the file at
the repository's root folder in your editor; both are also in the palette. When the file doesn't
exist yet, the item reads **Create .gitignore** (or **Create .gitattributes**): Browsitory
creates an empty file at the root and opens it; it never overwrites an existing file. A bare
repository has no work tree, so neither item is offered there. In VSCode the file opens in
VSCode.

**Open .git/info/exclude** opens the file git reads for ignore patterns that apply on this
computer only (where **Ignore on this computer only** writes them). Browsitory creates it,
empty, when it is missing. In a linked worktree it is the main repository's file, shared by all
its worktrees, as `git rev-parse --git-path info/exclude` names it.

## Diff and merge tools

Browsitory uses the diff and merge tools from your git config, like `git difftool` and `git
mergetool`:

```sh
git config --global diff.tool meld
git config --global merge.tool meld
```

Without `diff.tool`, the diff tool falls back to `merge.tool`. These work without more setup:
`meld`, `kdiff3`, `bc` / `bc3` / `bc4` (Beyond Compare), `p4merge`, `vscode` and `winmerge`.
Point one at a program that is not on your `PATH` with `difftool.<name>.path` (or
`mergetool.<name>.path`). Any other tool needs a command, which runs through `sh` with the
`$LOCAL`, `$REMOTE`, `$MERGED` and `$BASE` variables, exactly as in git:

```sh
git config --global difftool.mytool.cmd 'mytool "$LOCAL" "$REMOTE"'
```

The command must wait until its window closes (for example `code --wait`), as with `git
difftool`. Terminal tools such as `vimdiff` are not supported, since Browsitory has no terminal
to run them in; give them a `cmd` that opens a terminal window if you want them anyway.
**Preferences → External tools** shows which tools Browsitory found and where they were set, or
"Not configured" with the key to set and a link to this section.

Browsitory only reads tool settings from your own git config (global, XDG or system), never
from a repository's `.git/config`: a repository you downloaded or share with others can't make
Browsitory run a command when you click a menu item. If a repository sets one, Preferences and
the error message say so. Hooks are different: they keep git's behaviour, including a
`core.hooksPath` set in the repository's own config (see [Hooks](hooks.md)), because running a
repository's hooks is what git itself does on every commit and push.

What the tool compares:

- an unstaged change: the staged (index) version against the file in your working tree, which
  you can edit in the tool
- a staged change: the last commit against the staged version (the old name for a staged
  rename)
- a commit's file: the commit's first parent against the commit (the old name for a rename)
- a stash's file: the commit the stash was made on against the stash (an untracked file is new)
- a compare: the left side against the right side (or the working tree file)

A missing side (a new or deleted file) is an empty file. The other sides are temporary copies,
removed when the tool closes. They hold the file as `git checkout` would write it: with the
line-ending conversion of `core.autocrlf` and the `text`/`eol` attributes, and `ident`
expanded, so a side matches the working tree file line for line. A filter driver Browsitory runs
(see [Troubleshooting](troubleshooting.md#git-lfs-git-crypt-and-other-filter-drivers)) runs
too; under any other, and for an LFS file not downloaded yet, a side shows the stored text (the
LFS pointer). The VSCode diff and merge editors show the
same contents.

## Resolving with a merge tool

**Open in merge tool** on a conflicted file opens your tool with your version (`LOCAL`), the
incoming version (`REMOTE`), their common ancestor (`BASE`) and the working tree file
(`MERGED`) to save the result to. When both sides added the file (there is no ancestor),
`BASE` is empty, as with `git mergetool`, except for two kinds of tools: `kdiff3` and Beyond
Compare (`bc`, `bc3`, `bc4`) get no `BASE` file at all (a two-way merge), and `p4merge` gets
git's virtual base: your version without the lines the incoming version doesn't share (empty
when less than half of it is shared). Other actions keep working while the tool is open. When it
closes, the file shows "The merge tool finished." or, when the tool reported no resolution, "The
merge tool closed without resolving the conflict." With `mergetool.<name>.trustExitCode` set,
the tool's exit code decides; otherwise any change to the file counts as finished. Both notices
offer **Mark resolved**. **Mark resolved**
stages the file; if it still contains `<<<<<<<` or `>>>>>>>` lines, Browsitory asks first.
No `.orig` backup is written.

## In VSCode

In the VSCode extension, everything opens in VSCode itself: **Open in editor** opens the file
at the line, **Open in diff tool** opens VSCode's diff view, **Open in merge tool** opens
VSCode's merge editor (Browsitory can't tell when you are done there, so it shows no
**Mark resolved** notice: save the result, then stage the file from VSCode's merge editor or
Source Control view; Browsitory picks the change up by itself within a few seconds), **Open terminal here** opens an integrated terminal, and
**Reveal** uses "Reveal in File Explorer/Finder". The editor and terminal settings and your git
tools are not used there.
