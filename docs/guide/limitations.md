# Known limitations

Browsitory works on your repositories through libgit2, a Git library, not through the `git`
command line. It follows git's behaviour wherever it can, but some things git does aren't
possible or are deliberately left out. This page lists them, so you can check before you rely on
Browsitory whether your repository and setup are covered. Each row links to the page with the
details. Where Browsitory can't do something, git on the command line still works on the same
repository.

## Repository formats

| Git | Browsitory | Details |
|---|---|---|
| Reftable refs (`git init --ref-format=reftable`, the default planned for Git 3.0) | Can't open them: the error says to convert the repository with `git refs migrate --ref-format=files`. | [Repository formats](opening-repositories.md#repository-formats-browsitory-cant-open) |
| SHA-256 object names (`git init --object-format=sha256`), a repository format version above 1, or another extension libgit2 doesn't know | Can't open them: the error names the format or the extension. | [Repository formats](opening-repositories.md#repository-formats-browsitory-cant-open) |
| Partial clones (`git clone --filter=blob:none`) download missing objects when needed | Opens them with a notice, but can't download a missing object: anything that needs one (an older diff, blame, a switch) fails, saying to run it with git or to download the files with `git backfill`. **Clone…** has no filter option. | [Partial clones](opening-repositories.md#partial-clones) |
| `git clone --depth` from a local folder or `file://` URL | Refused: clone such a repository with **Full** history. | [Cloning](opening-repositories.md#cloning-and-creating-repositories) |
| File names that aren't valid UTF-8 | Listed in a note, but Browsitory can't stage, discard or delete them. | [The file list](staging-and-committing.md#the-file-list) |
| With `core.ignorecase` on Linux, two files whose names differ only in case lose one of them | Refuses the action that would lose one, before it changes anything. | [Troubleshooting](troubleshooting.md#files-whose-names-differ-only-in-case) |

## Git config

| Git | Browsitory | Details |
|---|---|---|
| Reads diff and merge tools and signing programs from the repository's own config too | Reads them from your global, XDG or system config only. | [Security](security.md#what-a-repository-can-make-browsitory-run) |
| Reads the proxy and TLS settings (`http.proxy`, `remote.<name>.proxy`, `http.<url>.proxy`, `http.sslVerify`, `http.sslCAInfo`, `http.sslCAPath`) from the repository's own config too | Reads them from your global, XDG or system config and git's environment variables only. | [Troubleshooting](troubleshooting.md#a-remote-cant-be-reached-behind-a-proxy-or-an-internal-ca) |
| Runs `core.sshCommand`, `GIT_SSH_COMMAND` and `GIT_SSH` | Ignores them: set **SSH program** in Preferences and options in `~/.ssh/config`. | [SSH program](external-tools.md#ssh-program) |
| Applies `core.autocrlf`, `core.excludesFile` and similar settings from an `includeIf "hasconfig:remote.*.url:…"` file wherever it is included | Applies those from such a file only when your user or system config includes it, not the repository's own config. | [Writing the commit message](staging-and-committing.md#writing-the-commit-message) |
| `safe.directory` accepts a path ending in `/*` (git 2.46 and later) | Accepts only exact paths and `*`. | [Folders owned by another user](security.md#folders-owned-by-another-user) |
| `protocol.<name>.allow` applies to every transfer | Counts only for local and `file://` submodule URLs. | [Worktrees and submodules](worktrees-and-submodules.md) |

## Transfers and sign-in

| Git | Browsitory | Details |
|---|---|---|
| Asks credential helpers (Git Credential Manager, `osxkeychain`, `gh`) for HTTPS passwords, also those the repository's own config names | Asks the helpers of your global, XDG or system config only, and doesn't pass them the server's sign-in challenge (`wwwauth[]`). When none answers, save a personal access token in Browsitory; there is no browser sign-in of Browsitory's own. | [Signing in to HTTPS remotes](branches-and-remotes.md#signing-in-to-https-remotes) |
| Asks for a user name and password in the terminal when no helper answers | Asks for nothing during a transfer: the error offers **Manage credentials…**. | [Signing in to HTTPS remotes](branches-and-remotes.md#signing-in-to-https-remotes) |
| Asks for SSH passphrases in the terminal | Asks in a dialog, for that one connection: the passphrase is never stored, so the next transfer asks again (your SSH agent keeps keys unlocked). The background fetch never asks. | [Built-in SSH](external-tools.md#built-in-ssh) |
| `ssh` reads all of `~/.ssh/config` | The built-in SSH reads `HostName`, `User`, `Port`, `IdentityFile`, `IdentitiesOnly` and `Include` only; `Match`, `ProxyJump`, `ProxyCommand` and the rest need `ssh` as the **SSH program**. | [Built-in SSH](external-tools.md#built-in-ssh) |
| Sends a plain `http://` remote through a proxy | Refuses such a remote while a proxy applies to it (except on Windows). | [Proxy and certificates](branches-and-remotes.md#pushing-and-upstreams) |
| `http.sslCAInfo` and `http.sslCAPath` trust only the CAs named | Trusts them besides the system's CAs, on Linux only; on macOS and Windows add the CA to the system's store. | [Proxy and certificates](branches-and-remotes.md#pushing-and-upstreams) |
| With a `push` refspec, `git push` pushes every entry | Push sends only the current branch. | [Pushing and upstreams](branches-and-remotes.md#pushing-and-upstreams) |
| Repacks with `git maintenance run --auto` | Runs git's maintenance when git is installed; without it nothing repacks. | [Repacking](branches-and-remotes.md#fetching) |

## Filters and attributes

| Git | Browsitory | Details |
|---|---|---|
| Runs filter drivers (Git LFS, git-crypt) from any config | Runs them only from your global or system config, and none in VSCode's Restricted Mode; refuses to store or write a file under any other. Staging or discarding hunks and lines, merge-editor resolutions and patches refuse a filtered file. | [Troubleshooting](troubleshooting.md#git-lfs-git-crypt-and-other-filter-drivers) |
| Git LFS downloads and uploads files (`git lfs pull`, `git push`) | Downloads the files a checkout needs and uploads those of a push, over the `basic` transfer only, one file at a time; no file locking, no `lfs.storage`, no `git lfs fetch --all`. | [Troubleshooting](troubleshooting.md#git-lfs-git-crypt-and-other-filter-drivers) |
| Converts files with a `working-tree-encoding` (UTF-16) | Can't convert them, and refuses to store or write them. | [Troubleshooting](troubleshooting.md#files-with-a-working-tree-encoding-utf-16-and-others) |
| Runs merge drivers (`merge.<name>.driver`) | Leaves the file conflicted for you to resolve. | [Resolving conflicts](conflicts.md) |
| Runs `textconv` and external diff commands | Shows the stored content. | [Security](security.md#what-a-repository-can-make-browsitory-run) |
| `git archive` converts line endings, runs filters and expands `export-subst` | Writes every file exactly as stored; attribute macros and the system attributes file aren't read for `export-ignore`. | [Exporting as an archive](files-at-a-commit.md#exporting-as-an-archive) |

## Hooks

| Git | Browsitory | Details |
|---|---|---|
| A rebase runs `prepare-commit-msg` for each commit, and `pre-commit` and `commit-msg` for a reworded one | Its rebase doesn't run these; at an **Edit** stop `post-commit` runs once, when you continue. | [Hooks](hooks.md) |
| A hook can ask you questions in the terminal | Hooks run without a terminal and with empty input, and are stopped after 10 minutes. | [Hooks](hooks.md) |

## Submodules

| Git | Browsitory | Details |
|---|---|---|
| Runs an update command (`update = !⟨command⟩`) from the repository's config | Never runs it. | [Worktrees and submodules](worktrees-and-submodules.md) |
| `update = rebase` or `merge` rebases or merges the submodule's own commits | Moves the submodule's branch forward only; refuses when it has commits of its own. | [Worktrees and submodules](worktrees-and-submodules.md) |
| With `submodule.recurse`, switching to a branch without a submodule removes its files, and switching back restores them | Leaves its folder as it is, untracked, as git does without the setting. | [Worktrees and submodules](worktrees-and-submodules.md) |

## Other tools and operations

| Git | Browsitory | Details |
|---|---|---|
| Terminal diff and merge tools (`vimdiff`) | Not supported: Browsitory has no terminal to run them in. | [Diff and merge tools](external-tools.md#diff-and-merge-tools) |
| `git mergetool` keeps a `.orig` backup | Writes none. | [Resolving with a merge tool](external-tools.md#resolving-with-a-merge-tool) |
| Signs with OpenPGP, SSH or X.509 (`gpg.format = x509`) | Signs with OpenPGP and SSH only. | [Signing](signing.md) |
| Guesses a missing name or email from your system | Asks you for them instead. | [Writing the commit message](staging-and-committing.md#writing-the-commit-message) |
| `git rebase --continue` goes on from wherever HEAD is | Refuses when something else moved HEAD while its own rebase was paused; you can only abort, which leaves HEAD there. | [Rebase](rebase.md) |
| A switch, fast-forward or reset stopped by a locked branch or HEAD leaves the target's files | Leaves your files and staged changes as they were. | [Troubleshooting](troubleshooting.md#another-git-program-is-using-the-repository) |
| Where a file and a folder want one name, a switch drops your staged files in the way without asking, or leaves them staged beside the target's file | Refuses, as for any staged change the target would overwrite. | [Switching with local changes](branches-and-remotes.md#switching-with-local-changes) |
| A switch, merge, cherry-pick or rebase that makes a file of a folder deletes the ignored files in it | Refuses while there are any: move or delete them first. The same goes for ignored files in a folder you put in place of a file, when the target has a folder there too. | [Switching with local changes](branches-and-remotes.md#switching-with-local-changes) |
| A switch or merge leaves a checked-out submodule's files where the target has an ordinary folder | Removes them when the submodule has no changes and its repository (and those of its own submodules) is in `.git/modules`; else refuses. | [Submodules](worktrees-and-submodules.md) |
| A switch restores a file you deleted without staging it, when the target changes that file | Refuses: restore the file, or stash the deletion. | [Switching with local changes](branches-and-remotes.md#switching-with-local-changes) |
| A rebase started in a terminal is continued with `git rebase --continue` | Shows it, but you continue or abort it in the terminal. | [Rebase](rebase.md) |

## Pull requests and platforms

| Where | Browsitory | Details |
|---|---|---|
| Pull requests | Only for remotes on `github.com` and `bitbucket.org`: not GitHub Enterprise, GitLab or Bitbucket Server. | [Pull requests](pull-requests.md) |
| Linux | The desktop app needs glibc 2.39 or newer. The VSCode extension runs on any Linux x64 that VSCode runs on, also on the remote machine of a VSCode remote window. | [Install](install.md) |
| VSCode Restricted Mode | In a window whose folder you haven't trusted, an action that would run one of the repository's hooks is refused, git's automatic maintenance doesn't run, and your own commands don't run. | [Security](security.md#in-vscode) |
