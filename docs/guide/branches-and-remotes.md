# Branches and remotes

**Branches** is a single tree: a **Local** folder holding your local branches, and one folder
per remote holding that remote's branches (fetched lazily the first time you expand it, or when
the repository opens if you left the folder expanded). The branch you are on reads in bold, with
"(current)" after its name.

- **Switch to a branch:** double-click a local branch, or choose **Switch to** from its context
  menu.
- **Look at a branch without switching:** click it, local or remote, to select its latest commit
  and scroll the graph there (as **Go to branch…** in the command palette does).
- **Everything else:** right-click a branch, a remote folder or a remote branch to bring up its
  actions.

![The Branches section with the origin folder open](assets/branches.png)

**Find a branch:** type in **Filter branches** at the top of the section. Only the branches whose
full name holds the text show (any case; a remote branch as `origin/feature/login`), their
folders open, and folders without a match hide. A remote you never expanded is read for the
filter ("Loading origin…"); clearing the field puts every folder back as it was. Escape clears
the field and ↓ moves into the tree.

**Sort by most recent commit** in the section's **+** menu lists the branches newest first, as
`git branch --sort=-committerdate` does, a folder at the date of its newest branch; choose it
again to go back to name order. Each repository remembers its order.

The menus offer:

- a local branch: **Switch to**, **Rename…** (a dialog asks for the new name and says there why
  a name can't be used), delete, merge, **Rebase current branch onto ⟨branch⟩…** (see
  [Rebase](rebase.md)), **Push to…**, **Isolate branch** (the graph then shows only that branch's
  own commits and merges, see
  [Which branches the graph shows](history.md#which-branches-the-graph-shows)), **Show all
  branches** (while the graph leaves some branch out), and for the current branch **Set upstream…**, **Clear upstream…** and **Push to ⟨remote⟩**, **Copy
  branch name**, and **Open branch on GitHub** (or the forge of the upstream's remote, see
  [Opening a commit on GitHub](history.md)) when its upstream is on a forge. Delete goes at once when every commit of the branch is on another branch
  (local or remote-tracking) or a tag too; otherwise it asks first, saying how many commits would
  be on no branch ("feature has 1 commit on no other branch. Delete it anyway?", **Delete
  branch**). While it counts those commits, that branch's **Delete** is unavailable. The
  current branch's **Delete** is unavailable too and says "Switch to another branch first."
  **Undo** brings it back;
- a remote branch: **Switch to** (to a local branch made from it, tracking it unless
  `branch.autoSetupMerge` says otherwise), **Set as upstream for current
  branch**, **Rebase current branch onto ⟨remote⟩/⟨branch⟩…**, **Isolate branch** (as for a
  local branch), **Show all branches** (as for a local branch), **Copy branch name** (as
  `remote/branch`), **Open branch on GitHub** (when the remote is on a forge), or **Delete
  ⟨remote⟩/⟨branch⟩…**;
- a remote: **Fetch**, **Push current branch to ⟨remote⟩**, **Edit remote…**, **Manage
  credentials…**, **Copy fetch URL** (and **Copy push URL** when pushes go to a different URL),
  or **Remove remote…**.

On a detached HEAD there is no current branch: **Set as upstream for current branch** and
**Push current branch to ⟨remote⟩** are unavailable and say "Check out a branch first."

??? note "Details"
    The copy items put plain text on the clipboard and work even while another operation runs;
    a short notification confirms the copy, or an error says why it failed.

    While a merge, rebase, cherry-pick or revert is in progress, or another action, a fetch,
    pull or push runs, the branch and remote actions that change something (switching, rename,
    merge, push, delete, setting or clearing the upstream, and a remote's fetch, edit,
    credentials and remove) are disabled with the reason, and the command palette leaves out
    their commands; an open confirmation or remote dialog says why and doesn't save. **New
    branch…** and **Add remote…** still open their forms, whose **Create** and **Add remote**
    buttons wait.

    **From the keyboard.** The tree is one Tab stop: Tab moves into it, on the row you were on
    last (else **Local**), and Tab again moves on past it. ↑/↓ move between the rows shown,
    Home/End to the first and last, → opens a folder (a remote then lists its branches) or goes to
    its first row, ← closes a folder or goes to the folder around a row, and a letter goes to the
    next row starting with it. Enter or Space opens or closes a folder, and switches to a branch
    like a double-click. The Menu key or Shift+F10 (Fn+Shift+F10 on most Mac keyboards) opens the
    menu of the branch, remote branch or remote you are on; the **…** button opens it with the
    pointer. A branch's dot is for the pointer too: its menu has **Show in graph**, checked while
    the graph shows the branch, which does the same. Screen readers announce the tree, each row's
    level, whether a folder is open, and a branch's ahead/behind counts. In any menu, ↑/↓,
    Home/End or a letter move between items (also to one that can't run, which says why), Enter
    or Space runs one, Esc closes the menu and returns to the row, and Tab closes it and moves on.
    The
    command palette also has **Edit remote ⟨name⟩…**, **Manage credentials for ⟨name⟩…** and
    **Remove remote ⟨name⟩…** for each remote; they open the same dialogs (Remove still asks
    first), even while the Branches section is collapsed.

    **A user name or token in a remote's URL.** Browsitory refuses an `https://` or `http://`
    URL with a user name, token or password in it, but a repository cloned with Git or another
    program can have one (Bitbucket copies its URLs as `https://alice@bitbucket.org/…`). Such a
    remote is listed with `***` in place of the user name and password, everywhere: the remote's
    menu, **Copy fetch URL**, **Edit remote…**. Fetch, pull and push use the URL as saved, as
    Git does. In **Edit remote…**, a note under the URL says it is hidden: leave the URL as it
    is (or only rename the remote) to keep the saved URL. To remove the user name, enter the URL
    without it, save, and set the user name and token in **Manage credentials…**. A URL with
    `***` that isn't the saved one is refused, like any other URL with a user name.

    **A URL written with `url.<base>.insteadOf`.** A remote saved as a shorthand your git config
    expands (`work:group/app.git` with `url.git@gitlab.com:.insteadOf work:`) is listed
    expanded, as `git remote -v` shows it. A URL you leave as listed in **Edit remote…** keeps
    the saved shorthand, so the rule goes on applying to it.

    **Manage credentials….** The dialog sets how the remote signs in: an HTTPS user name and
    token, or SSH (your agent, then your key files; see
    [Built-in SSH](external-tools.md#built-in-ssh)). Without a token, an HTTPS remote uses your
    git credential helpers (see [Signing in to HTTPS remotes](#signing-in-to-https-remotes)).
    With an [SSH program](external-tools.md#ssh-program) set, an SSH remote signs in through
    that program instead. The token goes to your system's credential
    store, never into a file. **Forget HTTPS credential** shows when a token is saved for the remote's HTTPS user
    name, and disappears once it is forgotten. Opening the dialog never makes your system ask to
    unlock its credential store: until Browsitory has read or saved a token in this session (a
    fetch, pull or push you started, or **Save HTTPS credential**), it can't tell whether one is
    saved, and shows **Forget HTTPS credential** for any remote set to sign in with an HTTPS
    token.

## Signing in to HTTPS remotes

An `https://` (or `http://`) remote signs in the way `git push` does in your terminal: when you
have set up a credential helper in git, such as Git Credential Manager (Git for Windows'
default), `osxkeychain`, `libsecret`, or `gh auth setup-git`, Browsitory asks it for the user
name and password. Nothing to set up in Browsitory.

A token saved in Browsitory (**Manage credentials…**, or the Clone dialog) comes first: for a
remote set to sign in with one, the helpers are asked only when that token is missing. When
neither gives a credential, the fetch, pull or push fails with "missing credential" and offers
**Manage credentials…**.

??? note "Details"
    - **Which helpers.** Those your global, XDG or system git config names
      (`credential.helper`, and `credential.<url>.helper` for the remote's address), and those
      git's `GIT_CONFIG_COUNT` variables set, in git's order: an empty `credential.helper` drops
      the ones before it, and they are asked one after another until one gives both a user name
      and a password (`quit=1` stops). `credential.useHttpPath` sends the repository's path too.
      A helper set only in the repository's own config (`.git/config`) never runs, as that
      config arrives with the folder (see [Security](security.md)).
    - **How they run.** As git runs them: `!command` through a shell, an absolute path as
      written, any other name as `git credential-<name>`. Browsitory starts them with `sh`
      (Git for Windows' `sh.exe` on Windows, so git must be installed) from your home folder,
      not the repository.
    - **After the transfer.** When the server takes the credential, every helper is told to
      store it (`store`); when it refuses it, to forget it (`erase`), and the transfer fails as
      a missing credential. A token saved in Browsitory is never handed to a helper, and
      nothing a helper gives is saved by Browsitory.
    - **Sign-in windows.** A helper may open its own window or your browser (Git Credential
      Manager does for GitHub, GitLab, Bitbucket and Azure DevOps); the transfer waits up to 5
      minutes for it. A helper can't ask in a terminal: Browsitory has none.
    - **In the background.** [Fetching automatically](#fetching-automatically) asks only helpers
      that already ran for a fetch, pull or push you started since Browsitory started, with
      `GIT_TERMINAL_PROMPT=0` and `GCM_INTERACTIVE=never`, so none opens a window or asks to
      unlock your keychain.
    - **Not supported.** The server's sign-in challenge (git's `wwwauth[]` lines), `credential.username`
      and the other `credential.*` settings, and helpers' newer `capability[]` and `authtype`
      fields aren't sent.

## Creating a branch

The **+** button in the section header opens **New branch…**, **Add remote…** and **Show all
branches**. The New branch form's **Switch to it after creating** is on at first, as `git switch
-c`, and keeps your last choice; creating and checking out is one step, which one **Undo** takes
back. **Create branch…** in the command palette, or in the toolbar's branch list, opens the same
form, also in a narrow window. Escape closes the New branch and Add remote forms from anywhere
inside them, and the focus goes back to where it was. Creating a branch from a specific commit,
or starting a rebase onto one, is available from that commit's row in the graph.

A new branch gets its upstream as `git branch` and `git switch -c` give it: one made from a
remote branch (such as `origin/main`) tracks it, one made from a local branch or a commit tracks
nothing. Your `branch.autoSetupMerge` setting changes that as in git (`false`: never; `always`: a
local branch is tracked too; `simple`: only a remote branch of the same name; `inherit`: the new
branch gets the start branch's upstream), and with `branch.autoSetupRebase` (`always`, or
`remote`/`local` for that kind of upstream) the new branch also gets `branch.⟨name⟩.rebase =
true`, so **Pull** rebases it.

## Switching with local changes

When your changes to a file, staged or not, or an untracked file would be overwritten by
switching branches, the switch doesn't happen, and a dialog names the files in the way. **Stash and switch** stashes
all your local changes, untracked files included, switches, and with **Re-apply the changes on
⟨branch⟩** (on by default) applies them there and drops the stash.

??? note "Details"
    Changes that conflict on the new branch are left to resolve, and stay in the stash list too;
    without re-applying they wait in the stash list. **Undo** goes back to the branch you were
    on with the changes in your working tree; a stash entry the switch left stays in the list
    (the undo history doesn't cover stashes), and a re-apply with conflicts isn't on the undo
    history.

    A staged change that is exactly what the new branch has doesn't stop the switch, and a file
    you stopped tracking and ignore stays in your folder, as with `git switch`.

    Where the new branch has a file and you have a folder of that name, or the reverse, the
    switch goes ahead only if nothing of yours is lost: new files in such a folder, staged,
    untracked or ignored, stop it. **Stash and switch** doesn't take ignored files along, so move
    or delete those first. A merge, cherry-pick and rebase go by the same rule.

    Changes in a submodule the new branch doesn't have don't stop the switch: its folder stays as
    it is (see [Worktrees and submodules](worktrees-and-submodules.md)).

    A change that is only staged (the file itself is back to what it was) can come back only as
    a staged change. When the new branch has another version of the file, your changes stay in
    the stash list, and a notice says so.

    A changed file under a filter or working-tree-encoding Browsitory can't run (see
    [Troubleshooting](troubleshooting.md#git-lfs-git-crypt-and-other-filter-drivers)) stays out
    of the stash and comes along to the new branch as it is, as `git switch` carries a change
    over; the dialog names it. When the new branch has another version of that file, Stash and
    switch is off, and the dialog says why: switch with git on the command line instead.

## Merging

**Merge into current branch…** opens a dialog naming both branches. Under **How to merge**,
choose **Fast-forward if possible** (move the branch when nothing diverged, else create a merge commit), **Always create
a merge commit** (even when a fast-forward was possible; the commit box is pre-filled and the
commit gets two parents), or **Fast-forward only** (refuse, changing nothing, when the branches
have diverged; the error then suggests merging without it or rebasing first). **Squash** stages the combined changes of the branch without committing and
without recording a merge: HEAD does not move, the commit box is pre-filled with the squashed
commits' messages, and the commit you make has a single parent; the choices above it don't apply
then. **Undo** reverts a squash.

You can merge more than local branches, as `git merge` can: **Merge ⟨remote⟩/⟨branch⟩ into
⟨current⟩…** in a remote branch's menu merges it without a local copy, **Merge ⟨tag⟩ into
⟨current⟩…** in a tag's menu (the graph's tag badge, the Tags panel, the command palette) merges
a release tag, and **Merge into ⟨current⟩…** in a commit's menu (or the palette, for the selected
commit) merges that commit. A commit the current branch already has can't be merged, and its
item says so. All of them open the same dialog.

Above the choices, **What this merge brings in** shows what you would get before you merge: how
many commits come from the branch (or "Up to date, nothing to merge"), whether the current branch
can fast-forward, how many files change with the lines added and removed (**Show files** lists
them), and whether the merge will conflict ("No conflicts expected", or "2 files will conflict:"
and their names). With **Squash** the files are marked "staged, not committed". The check never
changes anything and never holds up **Merge**: it says "Checking…" while it runs.

??? note "Details"
    The preview counts like git: the commits as `git rev-list --count HEAD..branch`, the files
    as `git diff --numstat HEAD...branch` (changes since the two branches split). The conflicts
    come from the same merge the dialog runs, done in memory: content, add/delete and rename
    conflicts all count. A file whose `merge` attribute names a merge driver configured in git
    (`merge.<name>.driver`) is named with its driver: Browsitory doesn't run driver commands, so
    the merge leaves that file for you to resolve. When the merge would be refused before it
    starts (for example because it would write a file under a filter driver), the preview says
    why instead. On a large repository a part that takes too long shows "couldn't check in time".

    The commit box offers the message `git merge` writes: "Merge branch 'feature' into
    develop", "Merge remote-tracking branch 'origin/feature' into develop" ("into …" is left out
    for `main` and `master`, or for the branches your `merge.suppressDest` names), and for a pull
    that merges "Merge branch 'feature' of <url> into develop", as `git pull` writes it. With
    `merge.log` the merged commits' subjects follow. A tag is "Merge tag 'v1'", followed by an
    annotated tag's message (without its signature: git adds the signature and its check as
    comment lines, which the commit drops), and a commit "Merge commit '⟨full id⟩'". After
    conflicts git's `# Conflicts:`
    list (in your `core.commentChar`).

    The dialog remembers your last choice per repository; until then it follows your git
    `merge.ff` (`false` = always a merge commit, `only` = fast-forward only). A pull that merges
    (see [Pulling](#pulling)) always allows a fast-forward and does not ask.

    On a branch without commits yet (a new repository, or one made with
    `git switch --orphan`), a merge moves the branch to the other branch's commit and checks its
    files out, as `git merge` does; a file in the way refuses it, changing nothing. **Always
    create a merge commit** and **Squash** are refused there, as git refuses them.

    With `merge.autoStash = true`, a merge stashes your tracked changes first, as `git merge`
    does, and puts them back (unstaged) when it is over: right away after a fast-forward or a
    squash, else once the merge's commit lands or the merge is aborted (also from a terminal,
    which finds git's own `MERGE_AUTOSTASH`). Changes that no longer fit show as conflicts and
    stay in the stash list as "autostash".

??? note "Details: sparse checkouts"
    In a sparse checkout (`git sparse-checkout`), switching branches, checking out a commit,
    merging, pulling, cherry-picking, reverting and rebasing leave the files outside the chosen
    folders out, as git does: a file there that the other branch or commit changes gets its new
    version in the index without being written to disk, a file it adds there isn't written
    either, and neither is listed as a change. A conflict in such a file is written to disk with
    its conflict markers, so you can resolve it, and stays there like any file of the chosen
    folders. git's merge does the same; its cherry-pick, revert and rebase leave that file off
    the disk. **Abort** puts the earlier versions back the same way, without writing them. A file outside the folders that is on disk anyway and that the operation changes
    is taken off the disk again, as git does; other files keep their state (git would take off
    every unchanged file outside the folders too; `git sparse-checkout reapply` does that).
    Patterns set by `git sparse-checkout set --no-cone` are matched as git matches them.

**Dragging a branch onto a branch.** Drag a branch onto the current branch, or the current
branch onto another branch, to merge or rebase. On release a small menu lets you choose, with
the more likely choice first: a branch dropped on the current branch offers **Merge ⟨branch⟩
into ⟨current⟩…**, then **Rebase ⟨current⟩ onto ⟨branch⟩…**; the current branch dropped on a
branch offers the rebase first. Both open the same dialog or planner as the menu items, so
nothing runs until you confirm there. The menus and the command palette offer the same actions
without dragging.

??? note "Details"
    While you drag, a label beside the pointer says what the drop offers, and the branch under
    the pointer is highlighted. A remote branch offers the merge and the rebase too. Only the current branch
    can be merged into or rebased, so dropping one other branch onto another, or any drop on a
    detached HEAD or while another operation runs, is refused, and the label says why. A
    collapsed folder opens when you hold a branch over it for a moment (only for now; it doesn't
    stay open next time). Escape cancels the drag.

## Pushing and upstreams

**Push** in the repository toolbar pushes the current branch to its upstream, and **Pull** pulls
from it (see [The main window](main-window.md) and [Pulling](#pulling)). In a fork workflow,
where you pull from one remote and push to another, Push goes where `git push` goes:
`branch.<name>.pushRemote`, else `remote.pushDefault`, else the upstream's remote. Its tooltip
names the target ("Push to fork/feat"), and so do the branch menu's **Push to ⟨remote⟩**, the
toast after a fetch, **Commit and push** and Ctrl+Shift+K. Point at the current
branch to see which remote branch it tracks ("Tracks origin/main"). **Clear upstream…** in its
menu removes the setting (after asking); the branches themselves don't change. To set an upstream, use **Set upstream…** in the current branch's menu
(it opens with the only remote, or `origin`, and the branch's own name filled in), or **Set as
upstream for current branch** on a remote branch.

**Pushing up to a commit.** To send only part of the branch (the first commits are ready, the
last ones aren't), choose **Push up to here to ⟨remote⟩/⟨branch⟩** in the menu of one of the
current branch's commits its upstream doesn't have yet (or in the command palette, for the
selected commit). It pushes that commit to where **Push** sends the branch, as
`git push <remote> <commit>:<branch>` does; your branch stays where it is, and ↑n then counts the
commits still to push. **Push to…** offers the same under **What to push** (the branch tip, or
the commit selected in the graph), to push the commit to another remote branch. Like every push
it is never forced: a remote branch with newer commits refuses it.

**Publishing a branch.** **Push to…** pushes any local branch to a remote under any name. The
dialog asks for the remote (the branch's upstream remote, else `origin`), the remote branch name
(the local name by default) and **Set as upstream**, which is on by default for a branch that
has no upstream yet. The toolbar's **Push** opens the same dialog when the current branch has no
upstream, so a new branch is published in one step. With `push.autoSetupRemote = true` in your
git config, Push skips the dialog, as `git push` does: it pushes the branch under its own name
to the push remote (`remote.pushDefault`, else the only remote, else `origin`) and makes that its
upstream.

**Tags with a push.** With `push.followTags = true`, a push of a branch also sends the annotated
tags the remote doesn't have yet that point at commits the branch contains, as
`git push --follow-tags` does. Lightweight tags stay local; push them from the Tags panel.

**Submodules with a push.** A commit that records a new submodule commit is of little use to
others until that submodule commit is on the submodule's remote. With `push.recurseSubmodules`
in your git config, Push, force push, **Push to…** and Sync's push take care of it as
`git push` does: `check` refuses the push while such a submodule commit is on none of the
submodule's remote branches (and names the submodules), `on-demand` pushes those submodules
first and then the branch, and `only` pushes just the submodules. `submodule.recurse = true`
means `on-demand` for pushing.

**Ahead/behind.** A local branch with an upstream shows `↑n` (commits to push) and `↓m` (commits
to pull) next to its name, counted against the last fetch. Nothing is shown when the branch is
in sync. A branch whose upstream's remote-tracking branch is gone (deleted on the remote and
pruned by a fetch, or never fetched) shows **gone** instead, as `git branch -vv` shows `[gone]`;
its tooltip names the upstream ("origin/feature-x was deleted on the remote").

??? note "Details"
    **Where Push goes** follows your git `push.default` (unset means `simple`). With `simple`, a
    branch whose upstream has a different name — say `feat`, created from `origin/main` and so
    tracking it — is not pushed onto `main`: **Push** opens **Push to…** with that remote and
    the branch's own name instead. Set `push.default=upstream` to push to the upstream branch,
    or `current` to push to the same name. With `nothing`, Push always asks. Force push follows
    the same rule. On a push remote other than the upstream's, `simple` pushes to the same name,
    like `current`.

    **Push refspecs.** When the push remote has `remote.<name>.push` entries, they decide
    instead, as for `git push`: with Gerrit's `HEAD:refs/for/main` (or
    `refs/heads/*:refs/for/*`) Push sends the branch to `refs/for/main` for review and leaves
    the remote's `main` alone, and the tooltip says "Push to origin/refs/for/main". An entry
    starting with `+` is pushed even when it isn't a fast-forward. Unlike `git push`, which
    pushes every entry, Push sends only the current branch. When no entry names the current
    branch, Push opens **Push to…** instead of pushing nothing. Force push uses the same
    entries. Ahead/behind still counts against the upstream.

    **Proxy and certificates.** Fetch, pull, push, clone and submodule transfers use the proxy
    git uses: `remote.<name>.proxy`, `http.<url>.proxy`, `http.proxy`, then the `https_proxy`
    and `http_proxy` environment variables (unless `no_proxy` names the host). Unlike git,
    Browsitory reads the proxy and certificate settings only from your global, XDG or system
    git config, never from a repository's own `.git/config` (or a file it includes): set them
    with `git config --global` (see
    [Opening repositories you don't trust](security.md#what-a-repository-can-make-browsitory-run)).
    The environment variables still count. libgit2 tunnels
    `https://` remotes through it. A plain `http://` remote can't go through a proxy (libgit2,
    the Git library Browsitory uses, would connect to it directly), so while a proxy applies to
    it, Browsitory refuses to fetch, pull, push or clone it instead of going around your proxy:
    use the remote's `https://` address, turn the proxy off for it (`remote.<name>.proxy` set
    to an empty value, or `no_proxy`), or run git in a terminal. On Windows the proxy works for
    `http://` remotes too.
    `http.sslVerify = false` (or `GIT_SSL_NO_VERIFY`) accepts any server certificate.
    `http.sslCAInfo` and `http.sslCAPath` (or `GIT_SSL_CAINFO` and `GIT_SSL_CAPATH`) add the
    certificates of an internal CA on Linux, where they are trusted besides the system's ones
    until you quit Browsitory; on macOS and Windows add the CA to the system's certificate store
    instead. The pull request client follows the proxy environment variables, not
    `http.proxy`.

    **Extra HTTP headers.** Fetch, pull, push, clone and submodule transfers over `http://` and
    `https://` send the headers `http.extraHeader` and `http.<url>.extraHeader` set, as git
    does: every value is sent, an empty one clears those before it, and a `http.<url>` entry
    applies to the remotes its URL matches. This is how header-based authentication works
    (an `Authorization: Bearer …` header for Azure DevOps or a CI token). A clone uses the ones
    in your global git config, as `git clone` does. A header libgit2 sets itself
    (`User-Agent`, `Host`, `Accept`, `Content-Type`, `Transfer-Encoding`, `Content-Length`) or
    one without a `name:` isn't sent.

    **Submodules with a push.** Each submodule that needs it gets the same push the branch gets:
    a Push of `main` pushes the submodule's `main` to its `main` on the submodule's remote of
    the same name (`origin` for `origin`), whichever branch the submodule has checked out,
    never forced, with the submodule's own credentials and `pre-push` hook; **Push to…** of
    `main` as `release` pushes its `main` as `release`. A submodule without that remote or that
    branch refuses the push before anything is sent, and one whose push fails, or whose branch
    doesn't hold the recorded commit, stops the branch's push (the other submodules are still
    pushed). A submodule counts as pushed when one of its remote-tracking branches has the
    commit; one without any remote-tracking branches, or that doesn't have the commit, is left
    alone, as git leaves it. When both settings are set, the later one in your git config
    wins, as in git. Inside a submodule its own setting applies, `only` meaning `on-demand`.
    Unlike `git push`, which runs `pre-push` before it refuses with `check`, Browsitory
    refuses without running it.

## Fetching

**Fetch** is in the repository toolbar. The chevron next to it opens **Fetch all remotes** and a
**Prune** toggle. Pruning removes remote-tracking branches whose
branch was deleted on the remote.

While a fetch, pull or push runs, the repository toolbar names it ("Pushing main to
origin/main"), with a progress bar, the objects and bytes sent or received, and **Cancel**. When
it is done, a notification says what happened: "Pushed 2 commits to origin/main", "Fetched from
origin. main is 3 commits behind origin/main." (with **Pull**), "main is 2 commits ahead of
origin/main." (with **Push**), "main and origin/main have diverged: 1 commit ahead, 1 behind."
(with **Pull**, which asks whether to merge or rebase), or "Nothing to push" when the remote
already had everything. A fetch, pull or push that fails names what it worked on and the next
step, such as "Couldn't fetch from origin. Check the remote's URL and your connection, then try
again."; **Details** shows the cause in the operation log.

??? note "Details"
    The **Prune** toggle is remembered per repository; until you set it, your git config
    (`remote.<name>.prune`, then `fetch.prune`) decides per remote. With `fetch.pruneTags`
    (or `remote.<name>.pruneTags`) set, a fetch also fetches every tag of the remote, and a
    pruning fetch deletes your local tags the remote doesn't have, your own unpushed tags
    included, as `git fetch` does; the operation log names the deleted tags, and **Undo**
    doesn't bring them back. If a remote fails during
    Fetch all (unreachable, missing credentials), the others are still fetched and the error
    names the ones that failed. Fetch all and the background fetch leave out a remote with
    `remote.<name>.skipFetchAll` (or `skipDefaultUpdate`) set, as `git fetch --all` does;
    **Fetch** on that remote still fetches it.

    A fetch of a remote (Fetch, Fetch all, the background fetch, a pull's fetch) creates
    `refs/remotes/<remote>/HEAD` when it is missing, pointing at the branch the remote's HEAD
    names, as `git fetch` does since git 2.48; the default branch that **Clean up branches…**
    measures against comes from it. `remote.<name>.followRemoteHEAD` (else
    `fetch.followRemoteHEAD`) changes that as in git: `always` also moves it when the remote's
    HEAD names another branch, `never` leaves it alone, and `warn` (or `warn-if-not-<branch>`)
    puts git's note ("'HEAD' at 'origin' is 'main', but we have 'develop' locally.") in the
    operation log of Fetch and Fetch all.

    While a transfer runs, the window stays usable: you can scroll the history, open the
    sidebar, and open a commit, a diff, blame, file history or a search, which show at once.
    Only while a pull merges and runs its `post-merge` hook do these reads wait until it ends.
    Actions that change the repository wait for the transfer, and their buttons say why.

    **Cancelling a fetch, pull or push.** Click **Cancel** next to its progress. While it is
    still connecting (a server that doesn't answer, a VPN that is down), Cancel stops it at once
    and you can go on working: nothing has been fetched or sent, and the repository is
    unchanged. Once data is flowing, a fetch stops at its next progress step; a pull cancelled
    during its fetch doesn't merge. A fetch or pull that stopped receiving (the Wi-Fi changed,
    the VPN dropped, the laptop slept) stops within about two seconds of Cancel, without
    updating any remote branch. A push can be cancelled until it starts sending; after that
    it finishes and reports how it went, because the remote may already have taken it.

    **Repacking.** Every fetch keeps what it received as a pack file, and commits add loose
    objects. After a commit, a fetch, a pull, a merge that fast-forwards and applying patches as
    commits, Browsitory runs `git maintenance run --auto` in the background, as git does after
    these, so packs and loose objects get repacked once your settings (`gc.auto`,
    `gc.autoPackLimit`, `maintenance.strategy`) say so. Set `maintenance.auto = false` to turn
    it off. This needs git installed; without it nothing repacks (Browsitory's log says so
    once), and an occasional `git gc` in a terminal does the same.

    A fetch, pull, push or clone that receives nothing for two minutes fails on its own, even
    without Cancel. On Windows this doesn't apply to HTTPS remotes: there, Cancel stops a
    stalled fetch or pull, and a stalled push waits until Windows gives up on the connection.

## Fetching automatically

Ahead/behind counts and remote branches are only as fresh as the last fetch. To keep them
current, open **Preferences → Fetch** and choose how often **Fetch automatically** fetches: off
(the default), every 5, 10 or 30 minutes, or every hour. The setting applies to every
repository; **For this repository (<name>)** below it overrides it for the open repository alone (for
example, off for a slow server, or more often for a busy project). Choose **Use the app
setting** to follow the app-wide choice again.

A background fetch fetches all remotes, quietly: no progress in the toolbar, no notification,
nothing to undo, and the window keeps its focus. The toolbar shows when the repository was last
fetched in this session, by you or in the background ("Fetched 3 minutes ago"); hover over it
for the time and the interval.

??? note "Details"
    A background fetch uses the repository's **Prune** choice like **Fetch all remotes**, and
    the history, branches and ahead/behind counts refresh when it is done.

    - It runs only for the open tab, and waits while the window is minimized (in VSCode: while
      the Browsitory panel is behind another tab). Coming back after the interval passed fetches
      at once.
    - It never runs alongside something else: while another action runs (a commit, a push, a
      manual fetch, …) it waits, and an action you start stops a background fetch that is still
      running.
    - It never asks for a password or a token. A remote that would need one (no saved HTTPS
      token and no credential helper that answered before, a locked credential store, no
      usable SSH key, an SSH key that needs its passphrase, a server whose SSH host key isn't
      trusted yet) is skipped, and a short notice
      names it once per session; **Credentials…** in the notice opens that remote's
      credentials. Other failures stay quiet; the next fetch tries again.
    - It never keeps you waiting for a server that doesn't answer (VPN down, captive portal,
      server offline). An action you start goes ahead at once, even while the background fetch
      is still trying to connect, and a remote that hasn't answered within 30 seconds is given
      up on for that fetch; the other remotes are still fetched. A remote that couldn't be
      reached is then fetched less often, quietly: after twice the interval, then four times, up
      to once an hour. Fetching it yourself, or a background fetch that gets through, brings
      back the normal interval.
    - It never makes your system ask to unlock its credential store (keychain, keyring) either.
      A saved HTTPS token is used in the background only after Browsitory has already read or
      saved a token in this session: a fetch, pull or push you started, or saving a token in a
      remote's **Credentials** dialog. Until then an HTTPS remote that uses a saved token is
      skipped as above; fetch once yourself to let the background fetch use it.

## Pulling

**Pull** fetches the upstream's remote and fast-forwards the current branch when it has no
commits of its own. When both the branch and its upstream have new commits, the pull combines
them the way your pull strategy says:

- **Pull with merge**: merges the upstream into the branch (a merge commit, or conflicts to
  resolve);
- **Pull with rebase**: replays the branch's own commits onto the upstream, a plain rebase that
  pauses on a conflict like any other (see [Rebase](rebase.md)); the interactive planner doesn't
  open. Commits that already reached the upstream another way (cherry-picked, rebased or
  squash-merged by a pull request) are left out, as `git pull --rebase` leaves them out. A merge
  commit of your own (a feature branch you merged locally) is dropped and the commits of both
  its sides are replayed in a line, as `git pull --rebase` does;
- **Pull, fast-forward only**: stops and asks, changing nothing.

Choose one from the menu next to **Pull** (or in the command palette): it is remembered for this
repository and pulls at once. Until you choose, a diverged pull asks in a dialog that names both
branches and counts the commits each has: **Pull with merge**, **Pull with rebase** or
**Cancel**, with **Always do this for ⟨repository⟩**, which you can change later in the Pull
menu. A merge, or a rebase that finished, can be undone with **Undo**.

**Sync.** **Sync ⟨branch⟩ with ⟨upstream⟩** in the Pull menu (or the command palette, or
Ctrl+Shift+Y) pulls, then pushes, as VSCode's "Sync Changes" does: it pulls as **Pull** does,
with your pull strategy (or its dialog), and when the pull ended cleanly and the branch still has
commits to push, pushes them to where **Push** goes. The toolbar names each step ("Syncing main:
pulling from origin/main"), and one notification ends it ("Rebased onto origin/main, then pushed
2 commits to origin/main."). A pull that stops doesn't push, and a notice says so: one that
failed or that you cancelled, conflicts, a paused rebase, or a merge, which Browsitory leaves for
you to commit (commit it, then push).

Your local changes don't stop a pull unless it would overwrite them, as with `git pull`: a
fast-forward keeps your edits, staged changes and untracked files in the files it doesn't
change. When a file the pull changes has edits of yours, or an untracked file stands where it
writes one, it stops after fetching, names the files ("the pull would overwrite your local
changes to notes.txt") and changes nothing: commit or stash them, then pull again. A pull that
merges or rebases leaves that check to the merge or the rebase (which, like `git rebase`, doesn't
start while tracked files have changes). **Undo** of a pull keeps your local changes. With
`merge.autoStash` (or `rebase.autoStash` for a pull that rebases) the pull stashes your tracked
changes first and puts them back afterwards, as `git pull` does, so they no longer stop it.

On a branch without commits yet that has an upstream (a new repository whose branch you set to
track a remote branch, or one made with `git switch --orphan`), **Pull** creates the branch at the
upstream's commit and checks its files out, as `git pull` does; a file in the way stops it,
changing nothing. With a rebase configured, it refuses while changes are staged, as git does.

??? note "Details"
    Until you choose a strategy, Browsitory follows your git config like `git pull`:
    `branch.<name>.rebase`, else `pull.rebase` (`true` or `interactive` rebase, `merges`
    rebases keeping your merge commits, `false` merges), else `pull.ff` (`only` is fast-forward
    only, `true` or `false` merges). Only with none of them set does a diverged pull ask.

    A branch whose upstream is another local branch (`git branch --track feature main`, git's
    `branch.<name>.remote = .`) is named as `git branch -vv` names it: "Tracks main", "Pull from
    main". So is an upstream your remote's fetch refspec stores elsewhere ("mirror/feature").
    **Fetch** on such a branch fetches the first remote: a local upstream has nothing to fetch.
    An upstream no fetch refspec of its remote stores at all is pulled as `git pull` pulls it:
    the pull fetches that branch into `FETCH_HEAD` only, and fast-forwards to, merges or rebases
    onto `FETCH_HEAD` (named so in the pull's dialog), with git's merge message
    ("Merge branch 'feature' of …").

    With `pull.rebase=merges` the pull keeps your merge commits, as `git pull --rebase=merges`
    does: each side of a merge is replayed onto the upstream and merged again, with the merge's
    own message. Such a pull can't pause on a conflict: when a commit or a merge doesn't replay
    cleanly, it changes nothing and says so; pull with merge instead, or run `git pull` in a
    terminal. Choosing **Pull with rebase** in the app rebases without keeping merges.

    If your git config asks for a merge commit instead of a fast-forward, like `git pull` reads
    it (`pull.ff=false`, else `--no-ff` in `branch.<name>.mergeoptions`, else
    `merge.ff=false`), the pull merges the upstream with a merge commit: the commit box is
    filled with the merge message, and you commit it as any merge (the commit gets two parents;
    **Undo** takes the merge back). A rebase set in git config, or **Pull with rebase** or
    **Pull, fast-forward only** chosen in the app, fast-forwards instead, as `git pull` does
    with `pull.rebase`.

## Cleaning up branches

**Clean up branches…** in the Branches section's **+** menu (or the command palette) lists the
local branches you may no longer need, in two groups, each with a checkbox:

- **Merged into ⟨default branch⟩**: branches whose latest commit the default branch already
  has, as `git branch --merged` lists them. The default branch is the branch the remote's HEAD
  points at (`origin/main`, say), else `init.defaultBranch`, `main` or `master`. **Merged into**
  picks another branch to compare with.
- **Upstream gone**: branches whose upstream was deleted on the remote, often the branch of a
  merged pull request. One whose commits no other branch or tag has (a squash-merged pull
  request, say) says how many ("3 commits on no other branch") and starts unchecked.

The current branch, branches checked out (or being rebased) in another worktree, the default
branch and the branch picked in **Merged into** are never listed. **Delete N branches** deletes
the checked ones in one step: **Undo** brings them all back. While another operation runs, the
menu item is disabled with the reason and the palette leaves it out.

## Deleting a remote branch

**Delete ⟨remote⟩/⟨branch⟩…** deletes the branch on the remote and removes its remote-tracking
branch. Like every network operation, it can't be undone with **Undo**. Local branches that
tracked it keep their upstream setting (git shows such an upstream as "gone").
