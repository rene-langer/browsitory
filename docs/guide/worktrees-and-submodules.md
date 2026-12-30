# Worktrees and submodules

**Worktrees** lists the repository's worktrees: each row shows the worktree's name ("Main
worktree" for the main one), its branch and its folder. **+** in the section header opens **New
worktree**, which asks for:

- **Branch**: an existing branch, or the name of a new one;
- **Start point**: where a new branch starts, such as `HEAD` or `main` (an existing branch
  doesn't need one);
- **Worktree path**: the folder the worktree's files go in (a relative path starts at the
  repository's folder);
- **Worktree name**: git's name for the worktree, usually the folder's name.

If creating it fails, the dialog says why and keeps what you typed. If the worktree's folder is inside folders that don't exist
yet, Browsitory creates them, as `git worktree add` does. On Windows, the
worktree's name and the folders in its path, as you type it, can't end in a
dot or a space,
and can't be a name Windows reserves for devices, such as `con`, `aux` or
`nul`: Browsitory refuses them before it creates anything. If creating the
worktree fails (for example, a folder can't be created, the disk is full, or
on Windows a file in the branch has a name such as `aux` or a path that's too
long), Browsitory removes what it created: the files it checked out, the
folders, the worktree entry and the new branch. The message says why it
failed, so you can fix the problem and try again with the same name. If
something else is in the new folder, Browsitory keeps the folder and names
it; delete it by hand. A half-made worktree left by an older version of
Browsitory can't be removed with Remove: delete its folder by hand, click
**Prune worktrees**, then delete the branch if you don't need it.

Each worktree's menu (its **…** button, a right-click, or the Menu key or Shift+F10 on the row)
has **Open in new tab** and, for a linked worktree, **Remove…**; the main worktree can't be
removed. Open the main worktree to get back to it from a linked worktree's tab. The command
palette has the same: **Open worktree ⟨name⟩ in new tab** for a linked worktree and **Open main worktree
in new tab**,
and **Remove worktree ⟨name⟩…** for a linked one, which asks first as the menu item does. While a merge, rebase, cherry-pick or
revert is in progress, or another action or a transfer runs, opening, removing and pruning are
disabled with the reason and left out of the palette; an open Remove confirmation says why.

Remove refuses a worktree with uncommitted changes, and one with initialized submodules: a
linked worktree keeps its submodules' repositories in its own part of the `.git` folder, so
removing it would delete them, with any local branches and stashes in them. `git worktree
remove` refuses too. The message names the submodules; run `git worktree remove --force` if
you no longer need them.

??? note "Details"
    Untracked files count as uncommitted changes even when `status.showUntrackedFiles` is `no`,
    and so do files whose names aren't valid UTF-8. `git worktree remove` follows that setting
    and would delete the untracked files; Browsitory refuses instead.

    Browsitory also refuses when a submodule was deinitialized but its repository is still
    stored, and when the worktree's folder is gone but its submodule repositories are still in
    `.git/worktrees/⟨name⟩/modules` (`git worktree remove` deletes them there). **Prune
    worktrees** removes such an entry as `git worktree prune` does.

**Submodules** lists the repository's submodules. Initialize or update one from its row. Tick
**Update recursively** to also update the submodules inside it; it shows once the repository
has a submodule.

A submodule whose URL is a folder on your computer is cloned or fetched only when your git
config allows it, as git does since version 2.38.1. That covers a path (`/srv/git/lib`,
`C:\repos\lib`), a `file://` URL, and a relative URL such as `../lib` when this repository's
remote is itself a folder. Update, Add submodule and a clone with submodules then fail with
"transport 'file' not allowed". To allow it, set `protocol.file.allow` to `always` in your own
git config (`git config --global protocol.file.allow always`). Do that only if you trust the
repositories whose submodules you update: their `.gitmodules` decides which folders are read.

??? note "Details"
    - Browsitory reads the setting where git does. For a clone (Add submodule, Update of a
      submodule that isn't checked out yet, a clone with submodules) that is your own and the
      system's git config; the repository's own settings don't count, as git doesn't read them
      for the clone. For a fetch into a checked-out submodule (its recorded commit is missing)
      that is the submodule's own settings, which include yours. `protocol.allow` counts when
      `protocol.file.allow` isn't set, as in git; `user` (git's default) refuses here.
    - An Update that finds the recorded commit already in the submodule fetches nothing, so a
      local URL doesn't stop it.
    - With `submodule.recurse`, a pull fetches a missing commit into a checked-out submodule as
      `git pull` does: as your own fetch, which git's default `user` allows; `never` refuses
      it. A pull clones no submodule from a local URL without `always`, as `git pull` doesn't.
    - Sync copies a local or `file://` URL into the settings as `git submodule sync` does.

Update follows the submodule's `update` setting (`submodule.⟨name⟩.update` in the repository's
settings, else in `.gitmodules`), as `git submodule update` does: `none` skips the submodule
(it is never cloned, also not by a clone with submodules), `checkout` (the default) checks out
the commit the repository records. With `rebase` or `merge`, a submodule whose branch is behind
that commit moves its branch forward to it and stays on the branch. A submodule already at the
recorded commit is left alone, on its branch.

??? note "Details"
    Browsitory doesn't rebase or merge a submodule's own commits: with `rebase` or `merge`, a
    branch with commits the recorded commit lacks (or, for `rebase`, merges it would flatten) is
    refused with a message naming the setting; do it in the submodule. A command as the update
    setting (`!⟨command⟩`) is refused and never run, from `.gitmodules` (where git refuses it
    too) and from the repository's settings (where git would run it). A command in `.gitmodules`
    also keeps the Submodules section from listing any submodule, and every Update is refused,
    as `git submodule status` and `git submodule update` refuse then.

When you go to a branch or commit without a submodule, its folder stays where it is with
everything in it and shows as untracked, as with git; only an empty folder goes. The same holds
for a merge, rebase, cherry-pick, revert, pull or reset that takes the submodule away. When you
go back, the submodule takes the folder up again. If you don't need the folder, delete it
yourself: it may hold the submodule's repository, with commits that are nowhere else.

??? note "Details"
    Where the branch has a file in the submodule's place, the operation stops and names the
    submodule. Where it has an ordinary folder, the submodule's files make way for it only if
    nothing is lost: no changed, untracked or ignored files, and the repository in
    `.git/modules`, not in the folder.

With `submodule.recurse` set to `true` (git config), Browsitory moves submodules along as git
does: switching branches, checking out a commit and a hard reset check out each initialized
submodule whose recorded commit changes at that commit (detached, whatever its `update`
setting says), and the same inside it; a pull checks out every initialized submodule at its
recorded commit, also when the branch was up to date. A pull that rebases (with `pull.rebase`, or
**Rebase** in the "Pull has diverged" dialog) moves each submodule's branch to the recorded
commit instead, as `git pull --rebase` does. After **Merge** in that dialog, the submodules move
once you commit the merge. A merge that isn't a pull's doesn't, as `git merge` doesn't. A
switch or checkout is refused before anything changes when such a submodule has staged changes
or changed files the move would overwrite; commit or stash them in the submodule first. A pull
that rebases is refused, as git refuses it, when your own commits record a submodule change;
pull with merge instead. `submodule.recurse` also makes a push send unpushed submodule commits
first (see [Submodules with a push](branches-and-remotes.md#pushing-and-upstreams)).

??? note "Details"
    A submodule that can't be moved after the switch, checkout, reset or pull is named in the
    message; the rest is done. Unlike `git reset --hard`, which drops a submodule's local
    changes, Browsitory keeps them and says that submodule wasn't moved. A submodule that isn't
    checked out stays as it is (git checks out one that was deinitialized if its repository is
    still stored and `submodule.active` still matches it). A pull's merge or rebase that stopped
    at a conflict moves no submodule once you commit or continue it, as git's doesn't, nor does
    the commit of a pull's merge after Browsitory was restarted. A submodule branch with commits
    of its own isn't rebased: it is named as not moved, as Update does with its `rebase` setting.

To add a submodule, choose **+** in the section's header (or **Add submodule…** in the command
palette). Enter the repository's URL and the folder to put it in, from the repository's root;
the folder starts as the repository's name. Give a branch to check out that branch and record
it in `.gitmodules`; leave it empty for the remote's default branch. Browsitory clones it, adds
it to `.gitmodules` and stages `.gitmodules` and the submodule, as `git submodule add` does;
commit them to record the submodule. The URL can be relative to this repository's remote, such
as `../lib.git`. For a private HTTPS repository, open **HTTPS credentials (optional)** and enter
your username and a token, as in Clone; the dialog opens them when the repository asks for one.
The token is saved to your system's credential store once the submodule is added.

The section header's **…** acts on every submodule:

- **Sync** copies each initialized submodule's URL from `.gitmodules` into the repository's
  settings and into the checked-out submodule's remote, after `.gitmodules` changed the URL.
- **Initialize all** initializes every submodule (one already initialized keeps its URL).
- **Update all** updates every initialized submodule, as the row's **Update** does.

Each has a **recursively** version that also does the same inside the checked-out submodules.
The command palette has them too (**Sync submodules**, **Initialize all submodules**, **Update
all submodules**, each also **… recursively**). A submodule that fails is named in the message,
and the others are still done.

??? note "Details"

    - Add submodule refuses a local path or `file://` URL unless your git config allows it
      (see above), a URL holding a password or token (it would be
      written to `.gitmodules`), a folder outside the repository or named `.git`, a folder that
      is already in the index or holds files, and a folder beneath a symbolic link. A folder
      that exists and is empty is used. It also refuses when `.git/modules` still holds a
      folder of that name from an earlier submodule.
    - Like a clone, the new submodule's commit is checked before anything is checked out: a
      case collision, or a link where the commit has a folder, refuses it. A refused or failed
      add puts `.gitmodules`, the repository's settings, the index and the folder back as they
      were and removes the clone.
    - Signing in: an SSH URL uses your SSH agent and key files, as Clone does. An HTTPS URL uses the token
      typed in the dialog, offered only to that URL's server; without one, a token saved for a
      remote on the same server (**Manage credentials…**) is used. A typed token is saved, and
      the submodule's remote set to sign in with it, only when the server asked for it and the
      submodule was added; if saving fails, the submodule is still added and Browsitory says so.
    - Update, Update all and their recursive versions sign in the same way: an HTTPS submodule
      gets the token saved for its server under the username of a remote there (the checked-out
      submodule's own remote first, then this repository's remotes); an SSH one uses your SSH
      agent and key files. Without a saved token the update fails and says the repository needs a username and
      token: save one with **Manage credentials…** on a remote on that server, or, once the
      submodule is checked out, on its remote in its own tab.
    - A relative URL resolves against this repository's remote also when the remote is a local
      Windows path written with backslashes (`C:\Users\…\upstream`), in Add submodule,
      Initialize, Initialize all and Sync.
    - Add submodule, Sync, Initialize all and Update all record no undo entry, like Initialize
      and Update. **Undo** then applies to the action before them, and refuses it when the
      submodule changed what that undo would put back. To take an added submodule out again,
      unstage it and `.gitmodules`, and delete its folder and `.git/modules/⟨folder⟩`.
    - Sync and Initialize all skip what git skips: Sync leaves a submodule that isn't
      initialized alone. Update all, recursively, refuses a submodule whose own submodules
      aren't initialized, as the row's recursive Update does. For a fresh clone with nested
      submodules: **Initialize all**, **Update all**, then **Initialize all recursively** and
      **Update all recursively**.

To work in a submodule, open it in its own tab: choose **Open in new tab** in its menu (the
**…** button, right-click, or the Menu key or Shift+F10 on the row's buttons), or run **Open
submodule ⟨path⟩ in new tab** from the command palette. This works once the submodule is
checked out. Until then the menu item is disabled and says why: initialize the submodule, then
update it, which checks it out. In a linked worktree, it opens that worktree's copy of the
submodule.
