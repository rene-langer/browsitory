# Open, clone and create repositories

When no repository is open, Browsitory shows the repository picker. **Open repository…** opens a
repository from your disk, and the list below it reopens one you used recently. The picker also
has **Clone…**, **New repository…** and your [workspaces](workspaces.md).

The first time you start Browsitory, the picker opens with a welcome: the same buttons to open,
clone or create a repository, the key for the [command palette](command-palette.md), and a
**User guide** button that opens this guide in your browser. **Dismiss** closes the welcome; it
also goes away once you open a repository, and doesn't come back.

**Recent repositories.** Up to ten repositories you opened, newest first, each listed once by its
folder on disk, whatever path you opened it by (see
[One tab per repository](tabs.md#one-tab-per-repository)). The pin button at the
end of a row pins the repository: pinned repositories come first, in the order you pinned them,
stay there however many others you open, and don't count against the ten. Click the pin again
to unpin it; it then goes back on top of the recent ones. The **×** takes a repository off the
list, pinned or not (the folder stays where it is); opening the repository again puts it back.
A repository that leaves the list also loses its recent searches, recent commit messages,
recent branches and **Fetch automatically** / **Prune** choices (see [Privacy](privacy.md)).
A repository whose folder is gone (moved, deleted, or on a drive that isn't connected) is marked
**Folder not found** and doesn't open. **Locate…** in place of the pin lets you pick the folder's
new place, which replaces the entry (pinned again if it was) and opens; **×** removes it. If such
a repository is opened another way, the error asks whether to remove it from the list. Type in
**Filter repositories and workspaces** to show only the recent repositories and workspaces whose
name or path contains the text. The keyboard focus starts in that field, so you can type right
away; with nothing to filter it starts on **Open repository…**.

**A folder that isn't a repository.** Opening a folder that holds no repository itself (no
`.git` folder or file in it) says "This folder isn't a Git repository" and lists the repositories
in its direct subfolders, each with **Open**. Hidden folders and `node_modules` are left out.
When Git refuses a folder that does have a `.git` (one owned by another user, a format it doesn't
support, a broken HEAD), the banner shows Git's message with **Retry**. For a folder owned by
another user, see [Folders owned by another user](security.md#folders-owned-by-another-user). **Copy details** copies
Git's message in either case.

Browsitory reopens the tabs you had open last time. To open another repository next to them,
click **+** at the end of the tab bar: the picker opens as the **Open repository** dialog (**×**
or Escape closes it). A repository that is already open in a tab is marked **Open in a tab**,
and clicking it switches to that tab. You can also drag a repository's folder from your file
manager onto the window; in VSCode, drag it from VSCode's Explorer with Shift held instead.

## From the command line or the file manager

Start the desktop app with the folders to open: `browsitory .` opens the repository you are in,
`browsitory ~/src/app ~/src/lib` opens both, each in its tab (or shows its tab, if it is already
open), with the first one in front. A folder inside a repository opens that repository, as a
folder dropped on the window does; one that isn't in a repository shows "This folder isn't a Git
repository", as above. If Browsitory is already running, the folders open there and its window
comes to the front. Without a folder, Browsitory starts as usual.

With the Linux `.deb` or `.rpm`, the file manager's **Open With** menu on a folder offers
Browsitory. On macOS, drop a folder on Browsitory's icon in the Dock. To run `browsitory` from a
terminal, see [Install](install.md#desktop-app) ("Browsitory on the command line").

## Cloning and creating repositories

In VSCode, **Clone…** and **New repository…** (in the picker and the command palette) run
VSCode's own **Git: Clone** and **Git: Initialize Repository**: VSCode asks for the URL or the
folder and offers to open the result. The rest of this section is about the desktop app.

**Clone…** (repository picker, or the palette's "Clone repository…"):

- **URL** — `https://…`, `ssh://…`, `git@host:org/repo.git`, or a local path / `file://` URL.
- **Parent folder** and **Folder name** — the clone goes into *parent/name*. The name follows
  the URL until you edit it. The parent must be an absolute path (use **Browse…** if unsure). The
  folder must not exist yet, or be empty.
- **Branch** — optional; defaults to the remote's default branch.
- **History** — **Full** (the default), or **Only the latest *N* commits** of each branch
  (`git clone --depth N`, 1 to start with): much less to download from a large repository. The
  commit graph then marks where the downloaded history ends, and **Fetch more history** or
  **Fetch full history** gets the rest later (see [the commit graph](history.md#shallow-history)).
  Only a repository on a server (`https://`, `ssh://`, `git@host:…`, `git://`) can be cloned
  this way: a local folder or a `file://` URL is refused with a note to choose **Full**.
- **Only this branch** — fetch only **Branch** (or the remote's default branch), now and in
  later fetches, as `git clone --single-branch`; tags come only for commits on it. Choosing
  **Only the latest** turns it on, as Git does; turn it off to get the latest commits of every
  branch. A remote cloned this way has **Fetch all branches from *remote*** in the command
  palette.
- **Include submodules** — on by default. A submodule that can't be fetched doesn't stop the
  clone; the toast says how many failed and the Submodules panel shows them. A submodule whose
  URL is a folder on your computer is fetched only when your git config allows it, as in git
  (see [Worktrees and submodules](worktrees-and-submodules.md)).
- **HTTPS credentials** — for private repositories with an HTTPS (`https://`) URL, leave them
  empty when git's credential helper (Git Credential Manager, `osxkeychain`, `gh`) signs you in
  there already: the clone asks it (see
  [Signing in to HTTPS remotes](branches-and-remotes.md#signing-in-to-https-remotes)). Otherwise
  enter a username and access token. The token is saved to your system keychain, and the remote set to
  use it, **only after the clone succeeds**. SSH URLs use your SSH agent, or the
  [SSH program](external-tools.md#ssh-program) you set. Don't put the token in
  the URL — Browsitory refuses URLs that contain a password. A user name in an `https://` URL
  (`https://alice@bitbucket.org/…`, as Bitbucket copies it) moves to the **Username** field when
  you click **Clone**, so it never lands in the repository's Git config. A user name that looks
  like an access token (`ghp_…`, `github_pat_…`, `glpat-…`, `ATBB…`, or a long random string) is
  taken out of the URL but not shown: the clone doesn't start, and the dialog asks for your
  username and the token in the **Token** field.
  The token goes only to the host in the URL (and its port): when that server sends the clone
  on to another host, the other host gets no token, and the dialog asks for it again. Clone
  from the address the repository moved to instead.
  If the keychain write fails, the clone still succeeds and a toast says "Cloned *name*, but the
  token couldn't be saved." — enter the token again later from the remote's **Manage
  credentials** action (right-click the remote in the Branches sidebar).

??? note "Details"
    The new remote is named after `clone.defaultRemoteName` in your git config, `origin` when
    it isn't set, as `git clone` names it; a name no remote can have stops the clone before
    anything is made.

    Submodules are cloned with their full history even when **Only the latest** is chosen. A
    clone with **Only this branch** and the full history downloads the other branches' tags
    with it (libgit2 always fetches every tag then) and keeps only the tags on the branch, as
    `git clone --single-branch` does; the rest takes up disk space but no tag points at it.

Progress shows while cloning; **Cancel clone** stops it and removes what was downloaded. A
clone that gets no answer from the server (still connecting, the server still preparing a big
repository, or the network gone) stops within a few seconds too; what it downloaded is removed
once its connection ends.

**New repository…** — pick (or create) a folder; Browsitory runs the equivalent of `git init`
there, on your `init.defaultBranch` (or `main`), and opens it. Picking a folder that already
is a repository offers to open it instead. Until the first commit, the toolbar's branch button
reads "main (no commits yet)".
