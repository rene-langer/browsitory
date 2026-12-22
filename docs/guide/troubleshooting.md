# Troubleshooting

An error says what failed and on what, then Git's reason, then what to do next: "Couldn't
switch to feature/x: your local changes to src/map.js would be overwritten" and below it "Commit
or stash the changes to those files first, or use Stash and switch." It stays at the top of the
window until you dismiss it or start another change (stage, commit, switch branches, …);
refreshing doesn't clear it. **Details** opens the
[operation log](operation-log.md) on the failed operation: what it was given, its full error and
the output of the hooks it ran. When reading the repository failed, there is no operation to
show: the banner has **Copy details** instead, which copies the full error.

The desktop app writes a log file, `browsitory.log`, to your system's log folder, so a bug
report doesn't require a live dev session to reproduce. It starts each session with the app's
version, your operating system and the libgit2 version, and holds errors and warnings: failed
commands, an undo history that couldn't be read or saved, a state file that couldn't be written,
a skipped hook, and a crash of a repository's background thread with its stack. When the file
reaches 2 MB, it is renamed with the date and time (`browsitory_2026-11-06_14-30-00.log`) and a
new one starts; the 5 most recent old files are kept.

**Attach the log to a bug report.** Choose **Help → Open log folder** (or **Open log folder** in
the [command palette](command-palette.md)), then attach `browsitory.log`, and the newest old
file if the problem was earlier. Look through it first if you like: it holds file paths, branch
names and remote addresses, never passwords or tokens. In VSCode, **Help → Show Browsitory
output** opens the "Browsitory" output channel instead; copy its text into the report.

The folder is:

- **Linux:** `~/.local/share/com.browsitory.desktop/logs` (or
  `$XDG_DATA_HOME/com.browsitory.desktop/logs` if you set `XDG_DATA_HOME`)
- **macOS:** `~/Library/Logs/com.browsitory.desktop`
- **Windows:** `%LOCALAPPDATA%\com.browsitory.desktop\logs`

Up to version 0.3.x these folders were named `com.browsitory.app`. The first start of 0.4.0 or
later renames them, and the log file then names each folder it moved. If a folder could not be
moved, the log says why and the old folder is left as it was.

Before you report a problem, check [Known limitations](limitations.md): it lists what Browsitory
does differently from git, or not at all. Report problems on
[GitHub](https://github.com/rene-langer/browsitory/issues). Report a security problem privately,
as [the security policy](https://github.com/rene-langer/browsitory/blob/main/SECURITY.md) says,
not in a public issue.

## A remote can't be reached behind a proxy or an internal CA

When `git fetch` works but Browsitory's Fetch fails with a connection or certificate error, check
the proxy and certificate settings git uses: Browsitory reads `http.proxy`,
`remote.<name>.proxy`, the `https_proxy` environment variable, `http.sslVerify`,
`http.sslCAInfo` and `http.sslCAPath` the same way (see
[Branches and remotes](branches-and-remotes.md#pushing-and-upstreams), under Details, for
the limits), but only from your global, XDG or system git config: a setting in the
repository's own `.git/config` is ignored. Move it to your global config, for example:

```sh
git config --unset http.proxy
git config --global http.proxy http://proxy.example.com:8080
```

For a proxy that only some hosts need, use the `http.<url>.proxy` form (for example
`git config --global http.https://git.example.com/.proxy …`) or `remote.<name>.proxy`.
Browsitory started from a desktop menu doesn't see variables set only in your shell's
startup files; set `http.proxy` in your global git config instead.

## Another Git program is using the repository

git writes the index, a branch or the config by first creating a lock file next to it
(`.git/index.lock`, `.git/refs/heads/main.lock`, `.git/config.lock`) and removing it when done.
While another Git program (a terminal command, your editor's Git integration, another Git GUI)
holds one, Browsitory can't write that file, and the error says "Another Git program is using the
repository". Wait until the other program finishes, then try again. A program that crashed can
leave its lock file behind: if no Git program is running, delete the file the error names (for
the index, `index.lock` in the `.git` folder), then try again. A fetch, pull or push that stopped
on a lock says the same; **Details** shows the file.

A switch, a checkout, a fast-forward or a reset that such a lock stops changes nothing: your files,
staged changes and untracked files are as they were. Should putting them back fail as well, the
message gives both reasons and names a folder with copies of anything of yours that isn't back.

A rebase (also a one-click history edit, **Fold staged changes** or a pull with rebase) that
runs into such a lock as it finishes, after the branch already moved, isn't rolled back: like
`git rebase`, it stays paused, and the status strip shows it with **Continue** and **Abort**.
Once the other program is done, **Continue** finishes the rebase; **Abort** puts the branch
back where the rebase found it.

A rebase that fails earlier normally goes back to the branch as if it had never started. If the
lock (or a file that can't be written) prevents that too, the message gives both reasons, and
the rebase stays paused before the step that failed. Once the cause is gone, **Continue** applies
that step again, or **Abort** goes back to the branch. Continue refuses while tracked files have
uncommitted changes there, since they would end up in the step's commit: discard them first, or
abort (which discards them too).

If aborting **Fold staged changes** runs into a lock, abort again once the other program is done:
that finishes it, with your changes staged as before.

## "Couldn't show …"

If a bug stops Browsitory from drawing a repository's tab, the tab shows "Couldn't show" with the
repository's name and the error instead of going blank. The other tabs and the rest of the window
keep working. **Reload tab** reads the repository again (your commit message draft stays),
**Close tab** closes it, and **Copy details** copies the version and the error for a bug report.
If the window itself can't be drawn, it shows "Browsitory couldn't show this window" with
**Reload**, which opens your repositories again (your commit message drafts stay too). Either way the error also goes to the log.

## A repository that doesn't open: reftable, SHA-256, an unknown extension

A repository in a format libgit2 can't read is refused with a message that names it: reftable
refs (convert them with `git refs migrate --ref-format=files`), SHA-256 object names, a newer
repository format version, or an extension. See
[Repository formats Browsitory can't open](opening-repositories.md#repository-formats-browsitory-cant-open).

## "This partial clone hasn't downloaded an object this needs"

The repository is a partial clone (`git clone --filter`), and the action needs a file or folder
the clone hasn't downloaded, which Browsitory can't download. Run the action with git in a
terminal, or download the missing files with `git backfill`. See
[Partial clones](opening-repositories.md#partial-clones).

## An invalid `core.ignorecase`

If the repository's `core.ignorecase` setting holds something other than true or false,
Browsitory can't tell whether names that differ only in case are the same file. Actions that
write files from a commit then stop before they change anything: switching branches, merging,
pulling, cherry-picking, rebasing, saving, applying or popping a stash, resetting, discarding
changes, Abort, undo/redo, cloning, adding a worktree and updating a submodule. Dropping a
stash still works. The error names the setting, for example "Can't read core.ignorecase from
the Git config: failed to parse 'maybe' as a boolean." Set it to true or false, or remove it
(`git config --unset core.ignorecase`),
then try again.

## Files whose names differ only in case

On Linux, with `core.ignorecase` on, Git keeps only one of two files whose names differ only in
case, such as `A` and `a`. Browsitory therefore refuses, before it changes anything, the actions
that would lose one of them: switching to a branch or checking out a commit, tag or remote branch
that has such a pair the current commit doesn't, adding such a worktree, a merge, pull, rebase
step, cherry-pick, revert or stash apply that brings one in, a hard reset, starting a rebase and
discarding one file of the pair. The error names both files. Rename one of them in a commit, then
try again. Aborting a rebase, cherry-pick or revert always works, even with such a pair.

## Git LFS, git-crypt and other filter drivers

A `.gitattributes` line such as `*.psd filter=lfs` or `secrets/** filter=git-crypt` hands those
files to a program that git runs when it stores or writes them: Git LFS stores a small pointer
instead of the file, git-crypt stores it encrypted. Browsitory runs that program too when your
own Git config sets it up (your global or system config, where `git lfs install` puts it;
`git-crypt unlock` writes its `filter.git-crypt.*` lines into the repository's config, so copy
them to your global config): staging, switching branches, checking out a commit, resetting, discarding,
merging, pulling, cherry-picking, reverting, rebasing and stashing then store and write such
files as Git does, and the **Changes** list compares them the way `git status` does.

Git LFS files are checked out from the copies on your computer (in `.git/lfs`), and a file
whose copy isn't there yet is downloaded from the remote's Git LFS server first, as Git LFS
does. A push uploads the LFS files of the commits it sends before it sends them; if one of them
isn't on your computer, the push is refused and nothing is sent. Signing in works as for the
remote: a token saved in Browsitory, your credential helpers, or for an SSH remote the SSH key
(Browsitory runs `git-lfs-authenticate` on the server, as Git LFS does). If a download fails,
the file is checked out as its small pointer file, as `GIT_LFS_SKIP_SMUDGE=1 git checkout`
leaves it, and the reason goes to the log; run `git lfs pull` there.

Browsitory doesn't run a filter program that only the repository's own config (`.git/config`)
names, or whose command that config changes: that config comes with the folder, so a
downloaded repository could choose a program to run. Nor does it run any in VSCode's Restricted
Mode. For such a filter, so that it never commits a secret in plain text or writes an LFS pointer
over your file, it refuses, before it changes anything, every action that would store or write
a file under it: staging it (also with **Stage all**), discarding its changes, stashing it or
applying a stash that holds it, marking its conflict resolved or taking a side, and switching
branches, checking out a commit, resetting, merging, pulling, cherry-picking, reverting,
rebasing, applying a patch or undoing when that would write it. The error names the file and the
filter, for example "'secrets/prod.env' uses the 'git-crypt' filter (for example Git LFS or
git-crypt), which Browsitory doesn't run here, so it refused this change. Browsitory runs a
filter driver only from your own git config, never from the repository's, and none in VS Code's
Restricted Mode. Use git on the command line for it instead." Set the filter up in your global
config (`git config --global filter.<name>.clean …`) to have Browsitory run it.

Some actions handle part of a file or write text Browsitory made, and those refuse a file under
any filter, one Browsitory runs too: staging, unstaging-to-discard or stashing hunks and lines,
saving a resolution from the merge editor, resolving a conflict where one side deleted the file,
aborting a merge, stashing chosen files (or **Stash all** while files are left out), and
applying a patch.

When the repository uses a filter Browsitory doesn't run, the **Changes** list says so at the top
("This repository uses the 'lfs' filter, which Browsitory can't run.") until you dismiss it with
✕. A changed file under it is marked with the filter's name ("'git-crypt' filter"), its Stage
button is off, and **Stage all** and **Stage modified** leave it out. **Discard all…**,
**Stash**, **Stash and switch** and the actions on several selected files leave it out too and
act on the other files; their confirmation, the stash dialog or the message after stashing names
the files left out ("secret.env is left out: Browsitory can't run its 'git-crypt' filter.").
Stash and switch takes it along to the other branch, unless that branch has another version of
it. Its diff compares the file on disk with the version Git stored (the encrypted bytes, the LFS
pointer), so the difference may be only the filter's; a note above the diff says so.

??? note "Details"

    A filter counts when the Git config (of the repository, or your global one: `git lfs install`
    writes there) sets a command for it (`filter.<name>.clean`, `.smudge` or `.process`) or
    marks it `required`. A `filter=` attribute without such a setting is ignored, as Git ignores
    it, and a symbolic link is never filtered. Browsitory runs it when your global, XDG or system
    config sets its commands, the repository's config sets none of them, and, for Git LFS, the
    repository's config sets no `lfs.extension.*` (an extension is a program Git LFS would run).
    A filter set up with only `required` and no command isn't run either. As in Git, `process`
    wins over `clean` and `smudge` (one program serves every file of an action), `%f` in a
    `clean` or `smudge` command is the file's path, and the program runs in the work tree's top
    folder. If the program fails, the file is stored or written as it is and the failure goes to
    the log, as Git does; with `filter.<name>.required` set the action fails instead, with the
    program's last lines of error output.

    Git LFS cleans through `git-lfs` itself (it computes the pointer and keeps the file's copy in
    `.git/lfs/objects`), but Browsitory writes the files out of `.git/lfs/objects` itself: a copy
    whose size or SHA-256 doesn't match its pointer is not used, a pointer with extensions is
    written as it is, and `lfs.storage` isn't read.

    Downloads and uploads use Git LFS's batch API with its `basic` transfer. The server is the
    first of `lfs.url`, `remote.<name>.lfsurl` (for uploads `lfs.pushurl` and
    `remote.<name>.lfspushurl` come first) from the Git config, then from the work tree's
    `.lfsconfig`, else the remote's address with `.git/info/lfs` added (`/info/lfs` after a
    `.git`). Downloads come from `remote.lfsdefault`, else the current branch's remote, else
    `origin`, else the only remote. For an SSH remote, `git-lfs-authenticate <path> download`
    (or `upload`) runs on its server, through your SSH program if you set one, and its answer
    names the server and how to sign in; if it fails, `https://<host>/<path>` is used. Only your
    global, XDG or system config's proxy (`http.proxy`, `http.<url>.proxy`, the `https_proxy`
    variables) and certificate settings (`http.sslVerify`, `http.sslCAInfo`, `http.sslCAPath`)
    apply, never the repository's; `http.extraHeader` is sent to the batch API. A server that
    asks for a password gets the remote's token (during a clone, first the token typed in the
    clone dialog, when the server is on the clone address's host), else your credential
    helpers' answer, which is kept for 5 minutes. A downloaded file is kept only if its size and SHA-256 match its pointer.
    A server that sends nothing for 30 seconds fails the request, as in Git LFS; set
    `lfs.activitytimeout` (or `lfs.<url>.activitytimeout`) in your global config to another
    number of seconds, or to 0 for no limit. An upload has no such limit.
    A clone, pull, switch or other checkout first writes the files it lacks as their pointers,
    then asks the server for all of them in one request (per hundred files, as Git LFS does) and
    writes them; they download one after the other, not in parallel. Locking, `lfs.storage`,
    other transfer adapters and `git lfs fetch --all` aren't supported.

    For a filter Browsitory doesn't run, it can't tell whether a file changed, so an encrypted
    file can show as changed although it isn't (after a `touch`, or a checkout by another tool).
    Git LFS is the exception: the stored pointer names the file's size and SHA-256, so a Git LFS
    file whose content matches it isn't listed (only for a filter whose command is `git-lfs`, as
    `git lfs install` sets it up). The notice lists such filters named in the repository's
    `.gitattributes` files, `.git/info/attributes` and the file `core.attributesFile` names, when
    the Git config sets them up: a global `git lfs install` alone shows no notice. A fresh clone
    or a new worktree writes such files as they are stored (the LFS pointer, the encrypted bytes),
    as Git does without the program installed; run `git lfs pull` or `git-crypt unlock` there.
    With Git LFS set up in your own config, Browsitory's clones and worktrees download them.
    Side files for external tools show the stored text too.

## Files with a working-tree-encoding (UTF-16 and others)

A `.gitattributes` line such as `*.ps1 text working-tree-encoding=UTF-16LE-BOM` tells Git to keep
those files as UTF-8 in the repository and to convert them to the named encoding on disk (usual
for PowerShell scripts, `.rc` and `.reg` files and SQL Server scripts). Browsitory can't convert
them: it would commit the raw UTF-16 bytes (Git then sees a binary file) and write UTF-8 where
your tools expect UTF-16. So it treats such a file like one under a filter driver (see above): it
refuses every action that would store or write it, with an error such as "'setup.ps1' uses
working-tree-encoding=UTF-16LE-BOM, which Browsitory can't convert, so it refused this change. Use
git on the command line for it instead." The notice at the top of **Changes** names the encodings
too, a changed file is marked with its encoding ("UTF-16LE-BOM encoding") and its Stage button is
off, and **Stage all**, **Stage modified**, **Discard all…**, **Stash** and the actions on several
selected files leave it out, naming it. Its diff compares the file on disk with the UTF-8 version
Git stored, so the difference may be only the encoding's.

??? note "Details"

    `working-tree-encoding=UTF-8` (or `utf8`, any case) converts nothing, so such files work as
    usual. A `working-tree-encoding` without a value makes Git itself fail on the file; Browsitory
    doesn't refuse it. The notice reads the same attribute files as for filters.
