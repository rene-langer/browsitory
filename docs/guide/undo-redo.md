# Undo and redo

**Ctrl+Z** (**⌘Z** on macOS) undoes the last Git operation in the active repository and
**Ctrl+Shift+Z** or Ctrl+Y (**⇧⌘Z**) redoes it. The undo/redo buttons next to Fetch/Pull/Push, the
command palette, and the toast's Undo/Redo button do the same; each names the operation it
will act on. Undo covers staging, commits, amend, reset, branch and tag changes, checkout,
cherry-pick, revert, merge, rebase, pull, every discard and restoring a file from a commit
(see [Files at a commit](files-at-a-commit.md)), so discarded or replaced changes are
recoverable. Up to 50 steps are kept, across restarts. An operation that stopped on a conflict
or an edit step (merge, cherry-pick, revert, a multi-commit sequence, rebase) becomes one undo
step when it finishes, even if you restarted the app in between; one aborted, or replaced by
another operation outside Browsitory, leaves nothing to undo. A discard made while such an
operation is paused (or after a stash pop that conflicted) is an undo step of its own, which
Undo and Redo run during the pause too, and which stays when the operation is aborted. **Reset
hard** and applying and staging a patch can't be undone then, so they are refused until you
finish or abort the operation, or resolve the conflicts. A rebase started in a terminal
is one operation through all its steps; it is continued and finished in the terminal, so it
leaves nothing to undo either. A `git bisect` started in a
terminal doesn't count as an operation in progress: operations are recorded and Undo and Redo
work during it, and they don't end it.

The notification of an operation Undo covers has an **Undo** button: a commit, a discard,
staging lines, a reset, a checkout, a fast-forward pull or merge, a cherry-pick or revert, a
history edit, a restored file and so on. It undoes that operation only: if another operation
was recorded since (also in another window), it changes nothing and says "Not undone: newer
changes came after this one", and the toolbar's Undo steps back through them one by one. The
toolbar's **Undo ⟨operation⟩** likewise undoes the operation it names, or nothing. Operations
Undo can't reverse, such as a fetch, push or stash, offer no Undo.

Confirmations follow the same rule. Discarding a file's changes, **Discard all…**, **Delete
untracked…**, **Reset hard** and force-deleting a branch still ask first, because they drop work
in one go, and say that Undo can bring it back. Discarding a hunk or lines doesn't ask. What
Undo can't restore, such as dropping a stash or deleting a branch or tag on a remote, asks and
says it can't be undone. So does aborting a paused merge, cherry-pick, revert or rebase, or
cancelling an **Edit commit…** or **Split commit…** stop, when it would throw away work: conflict
resolutions, unsaved edits in the merge editor, files changed at an edit stop, a new commit
message or a split's committed parts ("Abort the merge? Your resolutions in 1 file are lost, and
Undo can't bring them back."). **Cancel** has the focus. When nothing was touched yet it aborts
at once.

Undo refuses, instead of overwriting, when the repository changed since the operation. It also
refuses when it would delete, move or switch to a branch that a worktree holds, and names it:
checked out in another worktree, being rebased (in a terminal, or paused in Browsitory in
another worktree), being bisected, or used by a cherry-pick or revert paused in Browsitory in
another worktree ("Can't undo Commit: branch 'topic' is checked out in another worktree at
'/work/topic'.", or "… has a paused cherry-pick in another worktree at …"). The step stays on
the Undo stack, so you can try again once that worktree lets go of the branch. A missing
worktree folder gets the same `git worktree prune` hint as Reflog restore. The reflog stays available for all of these cases.

**Files over 50 MB.** To keep switching, pulling, merging and the like quick next to a big
file that isn't ignored (a database dump, a disk image, a dataset), Undo doesn't save a copy of
a changed or untracked file over 50 MB for those operations; it only notes the file's size and
time. They never change such a file, so Undo works as usual and leaves it as it is. If the
file is no longer as Undo noted it and Undo would have to bring back its old contents, it
refuses and changes nothing: "Can't undo Switch to main: dump.sql is larger than 50 MB, so its
contents weren't saved for undo, and it has changed since." Discards, **Reset hard**, restoring
a file, and applying a patch or a commit's change still save every file they replace, however
big, so Undo brings it back; for a big file they take longer. They save only the files they
can change that way; other big files are noted as above.

Undo and Redo of renaming or deleting a branch bring back its settings too: its upstream, its
pull and push settings and its description. In a sparse checkout, and with files marked
skip-worktree or added with intent to add (`git add -N`), Undo and Redo keep those marks; a
file they put back outside the sparse checkout is marked as such, as with Reset.

If what an operation would change can't be saved for Undo (a file that can't be read, for
example), the operation isn't run, and the message names the file: "Couldn't save the state for
undo, so nothing was changed: …" (for a discard, "Couldn't save the files for undo…"). If an
operation ran but its result couldn't be saved, a warning says so ("⟨operation⟩ was done, but
couldn't be saved for undo, so Undo can't take it back: …"); its notification's Undo then
changes nothing and says "Not undone: this change wasn't recorded for undo", rather than taking
back the operation before it.

**More than 10,000 untracked files.** The same goes for a folder of many small files that isn't
ignored (build output, a downloaded dataset): when there are more than 10,000 untracked files,
those operations save none of them for Undo and only note each file's size and time. Undo
leaves them as they are, and refuses if it would have to bring back the old contents of one
that changed since: "Can't undo Ignore build/: build/a.o is one of more than 10,000 untracked
files, so its contents weren't saved for undo, and it has changed since." Discards and the
other operations above still save every file they can change, however many. Ignoring such a folder (its row's
**Ignore folder**, see [Staging and committing](staging-and-committing.md#the-file-list)) keeps
those operations quickest.

Undo and Redo write each restored file next to the old one and swap it in only when it is
complete. If writing fails (for example a full disk), that file stays as it was. Files restored
before the failure keep their restored content. Fix the problem and run Undo or Redo again: it
finishes the restore. If you changed a file in the meantime, it refuses as usual. On Windows, a file another program keeps open can't be swapped: Undo and
Redo then say "'f.txt' is open in another program. Close it, then try again."

With one repository open in two places (the desktop app and a VSCode window, or two VSCode
windows), they share one undo history, and a change you make in one waits while the other runs
one of its own, so the two never mix. If the other window stays busy for more than about 10
seconds (a pull, a commit hook, a signing prompt, a stash of many changed files; adding a
worktree writes the new worktree's files only after it lets go), your change is refused and
changes nothing:

- Undo and Redo say "Another Browsitory window is changing this repository's undo history. Try
  again in a moment."
- Discards, restoring a file and **Reset hard** say "…Try again in a moment, so this change can
  be undone."
- Everything else that changes the repository (staging, committing, branches and tags, merges,
  rebases, conflict resolution, stashes, worktrees and submodules) says "Another Browsitory
  window (VSCode or the desktop app) is busy with this repository. Try again when it finishes."

After that, while the other window stays busy, each change waits about a second for it instead
of 10 before it says so. Reading (the file list, history, diffs) never waits, and neither do
fetch, push and remote settings.

??? note "Details"
    Before Browsitory 0.21, a change that waited the full 10 seconds ran anyway, without an undo
    step. It then ran in the middle of the other window's operation and became part of that
    operation's undo step: undoing a commit made in the other window during a long commit hook
    also took away the commit made here meanwhile. Conflict resolution and stash apply, pop and
    drop didn't wait at all, so a resolution could be lost, or a pop in both windows at once
    could pop the next stash. A fetch that meets the other window's fetch fails with "Another
    Git program held a lock file"; fetch again.

Typing in a text field keeps that field's own undo. With the focus in the merge editor, the same
keys undo and redo the merge editor's own changes, not a Git operation (see
[Resolving conflicts](conflicts.md)). In the VSCode extension, use the toolbar
buttons or the command palette if Ctrl+Z is taken by VSCode.

Tools that show all refs (`git log --all`, gitk) show a "browsitory undo anchor" commit; it
keeps undoable objects from being garbage-collected.

## What the undo history keeps, and clearing it

To bring back what an operation replaced, the undo history keeps snapshots inside the
repository, under the Git references `refs/browsitory/undo/…` and `refs/browsitory/undo-keep/…`:
for each of the up to 50 steps, the staged changes and the work tree as they were before and
after it. That includes every modified and every untracked file that isn't ignored (an
untracked `notes.env` too), the full content of changes you discarded, and the commits of
deleted branches and of amended or reset history. Browsitory's own fetches and pushes never
send these references. Anything that copies **every** reference of the repository does:
`git push --mirror` (or a push of `refs/*`), `git bundle create … --all`, `git clone --mirror`
of the folder, and backup or migration tools built on them. Whoever can read the copy can read
those files, although they were never committed.

**Clear undo history…** in the command palette removes the undo history of the open
repository: after you confirm, Undo and Redo have nothing left to go back to, and the
references above are deleted, so a mirror push, a bundle or a mirror clone made afterwards no
longer copies the snapshots. It can't be undone. An operation paused at the time (a merge or
rebase with conflicts) leaves nothing to undo when it finishes. Git deletes the snapshot
objects themselves later, when it collects garbage (`git gc`); until then they stay in the
`.git` folder but no reference reaches them, so a push or bundle doesn't send them.

??? note "Details"
    Each worktree of a repository has its own undo history (`refs/browsitory/undo/main` for
    the main one, `refs/browsitory/undo/wt/<name>` for a linked one). **Clear undo history…**
    clears the one of the worktree open in the tab; run it in each worktree's tab before a
    mirror push, or delete all of them at once with
    `git for-each-ref --format="delete %(refname)" refs/browsitory/ | git update-ref --stdin`
    with Browsitory closed, then delete `.git/browsitory/undo.json` (and
    `.git/worktrees/*/browsitory/undo.json`) too. While another Browsitory window is changing the undo history, the command says
    so and changes nothing; try again in a moment.
