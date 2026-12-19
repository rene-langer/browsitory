# Rewriting and moving commits

Right-click a commit in the graph:

- **Cherry-pick onto ⟨branch⟩** applies that commit on top of your current branch (not
  available on the current HEAD commit). If it conflicts, the status strip shows **Cherry-picking**,
  conflicts resolve exactly like a merge, and **Commit** finishes it. **Abort cherry-pick** undoes
  it and keeps unrelated unstaged edits.
- **Revert (new commit on ⟨branch⟩)** commits the inverse of that commit on your current
  branch, with the same conflict flow (**Reverting**, **Abort revert**). With `revert.reference`
  set in your git config, the message names the commit as `git revert --no-edit` then writes
  it: "This reverts commit 1a2b3c4 (*subject*, *date*)." under git's title line
  `# *** SAY WHY WE ARE REVERTING ON THE TITLE LINE ***`, which you replace with
  **Reword…**.
- **Cherry-pick onto ⟨branch⟩ without committing** and **Revert without committing** apply
  that commit's change (or its reverse) to your files and stage it, without making a commit, as
  `git cherry-pick -n` / `git revert -n` do: HEAD stays where it is and no cherry-pick or revert
  is in progress. The commit box is filled with the commit's message (or "Revert …"); edit the
  change or the message, add more, then commit. It is one **Undo** step, which also clears the
  message.
- **Switch to (detached)** checks the commit out without a branch. The toolbar shows **HEAD
  detached at …** and push and pull are disabled until you check out a branch. The commit's row
  in the graph has a **HEAD** badge.
- **Reset ⟨branch⟩ to here…** moves your branch to that commit. Under **What happens to your
  changes**, **Soft** keeps your changes staged, **Mixed** (the default) keeps them unstaged,
  **Hard** discards changes to tracked files; untracked files are kept. The button names the
  mode (**Reset mixed**); **Reset hard** is marked as a danger and asks for a second
  confirmation. Not available on a detached HEAD.
- **Reword…** opens a dialog with the commit's full message. On the latest commit it changes
  only the message: staged changes stay staged and out of the commit (to fold them in, use
  [Amend last commit](#amending-the-last-commit)). It is one **Undo** step, and the toast says
  **Reworded 1a2b3c4**. On an older commit see [Editing older commits](#editing-older-commits)
  below.

The command palette also has commands to cherry-pick, revert, check out and reset to the
selected commit (**Cherry-pick 1a2b3c4 onto main**, **Revert 1a2b3c4 without committing**, **Reset
main to 1a2b3c4…**), to reword, edit,
split, squash, fixup, move or drop it (**Reword 1a2b3c4…**, **Drop 1a2b3c4** and so on), to fold
staged changes into it (**Fold staged changes into 1a2b3c4**), and to amend the last commit (where
the commit menu offers them), plus **Continue cherry-pick** / **Abort cherry-pick** (or revert)
while a sequence is paused. On screen, a paused cherry-pick or revert has the same **Continue
cherry-pick** and **Abort cherry-pick** (or revert) in the status strip.

??? note "Details"
    A pick is refused if it would overwrite unstaged edits or if changes are staged. Picking a
    commit whose changes are already on the branch reports "Nothing to apply — those changes are
    already on this branch." On a merge commit the item reads **Cherry-pick onto ⟨branch⟩…** and
    asks which parent to apply it against: parent 1 is usually the branch that was merged into, so
    picking against it applies what the merge brought in. On a merge commit, **Revert (new commit on
    ⟨branch⟩)…** asks for the parent to keep (parent 1 undoes what the merge brought in), and the
    message names it like `git revert -m` does.

    **Record where a cherry-pick came from**: turn on **Add "(cherry picked from commit …)"**
    under **Preferences → Commit message** (per repository, on this computer). Every cherry-pick
    in that repository, from the menu, the palette, a drag onto a branch or a multi-selection,
    then ends its message with `(cherry picked from commit <full id>)`, as `git cherry-pick -x`
    does: on a line of its own after a blank line, or in the block of trailers when the message
    ends with one (`Signed-off-by:` and the like). A paused pick keeps it in the message the
    commit box offers, and a paused sequence keeps the choice for **Continue**. Reverts never get
    it (git's `-x` is for cherry-picks; a revert already says "This reverts commit …"). As with
    git, a root commit picked onto a branch gets it too.

    Without committing, the same refusals apply as for a pick (staged changes, unstaged edits in
    the way), and a merge commit asks for its parent first. Picking without committing doesn't
    leave git's REVERT_HEAD behind as `git revert -n` does, so no revert shows as in progress. A
    conflict is written to your files like any other and listed in the working tree, with no
    cherry-pick or revert in progress (nothing to abort; **Undo** or discarding puts the files
    back). After a commit the message is gone, as after `git commit`.

    As in git, a reset, a merge, a pull and a rebase record the commit HEAD was on in
    `ORIG_HEAD`, so `git reset --hard ORIG_HEAD` in a terminal goes back to it.

    Reset and the aborts keep the files git hides: those outside a sparse checkout and those
    marked with `git update-index --skip-worktree` stay marked. **Reset hard** leaves such a file
    as it is when the commit you reset to has the same version of it, and doesn't bring back the
    files outside a sparse checkout. When that commit changes a marked file that has local
    edits, the reset is refused and names the file, as `git reset --hard` refuses it ("not
    uptodate"), because Undo couldn't bring those edits back; nothing is changed. A file added
    with `git add -N` stays on disk as an untracked file.

    Files that the commit you reset to adds outside a sparse checkout's folders are marked too,
    as `git reset` marks them: they aren't written to disk and aren't listed as deleted. The
    same for the files **Abort** of a merge, cherry-pick, revert or rebase, and **Undo**, put
    back. Patterns set by `git sparse-checkout set --no-cone` are matched as git matches them.
    **Reset** with **Hard**, and **Abort** of a rebase, also apply the sparse checkout to every
    other file, as git does: a file outside it that is on disk is marked and taken off the disk,
    and a marked file inside it is written again. A marked file with local edits stays as it is.
    Cherry-pick, revert and rebase leave the files outside
    a sparse checkout out too, as merging does (see
    [Branches and remotes](branches-and-remotes.md#merging)).

    Cherry-pick, revert, check out, reset and **Create tag at…** also work for a commit selected
    in the search results or a file history that is older than the history loaded in the graph;
    the history edits need the commit in the graph, so load more history (or use **Go to
    commit…**) first.

## Amending the last commit

Choose **Amend last commit** from the arrow next to **Commit**. The message fills with the last
commit's, and the **Commit** button becomes **Amend**: anything staged is folded into that commit
(or just reword it). If that commit is already on the upstream, a warning reads "Already pushed —
you'll need to force push." **Cancel amend** next to **Amend** goes back to a normal commit.
Whatever you had half-typed is kept and comes back when you cancel amend or after a successful
amend.

An **Author** field shows the commit's author as `Name <email>`. Leave it as it is (or empty) to
keep the author, or change it to give the commit a different author; the original author date is
kept and you stay the committer. It must have the form `Name <email>`. Co-authors work here too
(**Add co-author…** in the arrow next to **Amend**); amend starts without the chips you added for
your next commit and gives them back afterwards.

## Editing older commits

The commit menu has eight one-click edits for commits of the current branch:

- **Reword…** changes the commit's message.
- **Edit commit…** stops at the commit with its changes staged on its parent. The status strip
  says "Editing 1a2b3c4: change the files, then Finish editing". Change, stage or unstage files,
  edit the message in the commit area if you like, then **Finish editing** in the strip: the
  staged result is committed with that message (and the commit's author), the commits after it
  are replayed, and a toast says **Edited 1a2b3c4**. **Cancel edit** puts the branch back as it
  was ("Cancelled the edit of 1a2b3c4"); when you changed files or the message, it asks first.
- **Split commit…** stops the same way, to commit the changes as several commits. The commit
  area says what to do: "Unstage what belongs in a later part, write its message, then Commit
  part. Finish split commits the rest." Write the first part's message (the box offers the
  original one) and click **Commit part**; the box is then empty for the next part. Stage the
  next part, write its message, and so on. **Finish split** in the status strip commits what is
  still staged as the last part, or nothing more when every change went into a part, then
  replays the commits after it ("Split 1a2b3c4"). Every part keeps the original commit's author.
  The status strip says "Splitting 1a2b3c4: commit each part, then Finish split"; **Cancel
  split** asks first once a part is committed. Edit commit… has **Commit part** too: a part
  turns the edit into a split.
- **Squash with parent** combines the commit with the one below it. The result keeps the
  parent's author and has both messages, the parent's first.
- **Fixup into parent** combines them too, but keeps only the parent's message.
- **Move up** and **Move down** swap the commit with the newer or the older neighbour.
- **Drop** removes the commit and its changes from the branch.

![Edit commit… stopped at a commit: the status strip, the staged change and the commit area with
Commit part](assets/edit-commit.png)

Each one is a small interactive rebase (see [Rebase](rebase.md)): the commits after the edited
one are rewritten, so they get new ids. A conflict pauses it like any rebase: the status strip
shows **Continue rebase** and **Abort rebase**, the paused rebase survives a restart, and Abort puts the
branch back as it was. While it is paused the toolbar names the rebase ("Rebasing main") instead
of the detached HEAD. A finished edit is one **Undo** step named after the edit
("Drop 1a2b3c4", "Squash 1a2b3c4 into its parent", "Move 1a2b3c4 up", "Edit 1a2b3c4",
"Split 1a2b3c4").

**Changes left over when you continue.** At an edit stop, **Finish editing** (**Continue rebase**
at a rebase's Edit step) commits only what is
staged. When a tracked file still has changes that aren't staged, or a file the commit added is
no longer staged, Continue asks what to do with them: **Commit the rest** stages them and
commits them with the commit (the last part of a split), **Discard the rest** throws them away
(the history then doesn't have them; Undo of the whole edit brings them back), or **Cancel** to
go back and stage what belongs where. Untracked files of your own don't count. When nothing
of the commit is left (nothing staged, and nothing unstaged either), Continue drops the commit,
as **Drop** would; **Undo** brings it back.

**Fold staged changes into this commit.** While you have changes staged, the commit menu (and
the palette) also offers to fold them into a commit of the current branch, like `git commit
--fixup` followed by `git rebase --autosquash`. The commit keeps its message and author, and the
commits after it are replayed; on the latest commit this simply amends it. A conflict with a
later commit pauses it like any rebase, and **Abort rebase** puts the branch back with your
changes staged again. It is one **Undo** step ("Fold staged changes into 1a2b3c4"). Like the
other edits it needs a clean tree apart from the staged changes: unstaged changes to tracked
files have to be staged or stashed first (untracked files are fine). It runs no commit hooks.

??? note "Details"
    An edit is disabled, with the reason as its tooltip, when:

    - the commit isn't on the current branch (or HEAD is detached);
    - it is a merge commit, or a merge commit comes after it ("Can't edit: a merge commit comes
      after this one."): the edits replay the branch's first-parent history, which can't
      replay a merge;
    - it is the first commit of the history; Squash, Fixup and Move down also need a parent
      that isn't the first commit or a merge commit;
    - Move up is on the latest commit;
    - you have staged changes or changes to tracked files (untracked files are fine), as for any
      rebase: commit or stash them first (Fold staged changes needs staged changes, and no
      unstaged changes to tracked files);
    - a merge, cherry-pick, revert or rebase is in progress, here or in a terminal.

## Force push

When a push is rejected because the remote has commits you don't, the error offers **Pull** first,
then **Force push…** (with lease). The command palette has it too, as **Force push current branch…** in the
Remotes group; it is hidden on a detached HEAD or when the branch has no upstream. It always
asks for confirmation, which lists the commits the remote branch loses, in two groups: earlier
versions of your own commits (the ones you rewrote, for example by a rebase or an amend), and
commits you never had locally, with their authors. It also says that Undo can't take back a push.

If the remote branch has commits you never had locally (a colleague pushed while you rewrote
yours, and a fetch brought them in), **Force push** stays off: pull or review those commits
first, so you don't overwrite someone else's work unseen.

??? note "Details"
    The push uses the lease the confirmation showed: if a fetch moves the remote-tracking branch
    while the confirmation is open (a manual Fetch, **Fetch automatically**, or a fetch from a
    terminal or another app), the push is refused ("⟨remote⟩/⟨branch⟩ changed since the force push
    was shown to you…"); open it again to review the new state. On the remote itself it is
    `git push --force-with-lease`: refused if the remote branch moved since your last fetch.

    "Commits you never had" follows `git push --force-if-includes` (git 2.30), always on here
    whatever `push.useForceIfIncludes` says: the remote-tracking tip must be reachable from an
    entry of your branch's reflog (the entries since the remote-tracking branch last changed), or
    from the branch itself. A commit you had and then rewrote counts as yours. Without a reflog
    for the branch (`core.logAllRefUpdates=false`), a force push over commits your branch doesn't
    contain is refused, as git does. Unlike git, a push whose branch contains the remote branch
    is never refused for its reflog: the remote loses nothing.

## Cherry-picking or reverting several commits

Select commits with Ctrl/Cmd+click or Shift+click, then **Cherry-pick N commits** or **Revert N
commits** (in the right-click menu and the bar under the graph). The order you select them in
doesn't matter: cherry-picks apply oldest first, reverts newest first (like `git revert A..B`).
Each commit keeps its own message and author.

**Cherry-pick N commits without committing** and **Revert N commits without committing** (in the
right-click menu) apply them in the same order as one combined change, staged and not committed,
as `git cherry-pick -n A B C` does; the commit box gets the last one's message. A conflict stops
at that commit with its conflicts in your files, and the toast names the commits after it that
weren't applied.

**Dragging commits onto a branch.** Drag a commit from the graph onto the current branch in the
sidebar's Branches section to cherry-pick it there. On release a small menu offers
**Cherry-pick ⟨commit⟩ onto ⟨branch⟩** and **Cancel**. Dragging a commit of a multi-selection
drags the whole selection (**Cherry-pick N commits onto ⟨branch⟩**, oldest first). The commit
menu and the bar under the graph offer the same actions without dragging.

A conflict pauses the sequence: the status strip shows "Cherry-picking 2/5" with **Continue
cherry-pick** and **Abort cherry-pick**. Resolve the
conflicts (see [Resolving conflicts](conflicts.md)), then **Continue cherry-pick**; it commits the resolved
step and goes on. **Abort** puts the branch back where it was before the first commit was
applied, keeping unrelated uncommitted edits. A whole sequence is one **Undo** step; an aborted
one leaves nothing to undo.

??? note "Details: selecting and dragging"
    A commit whose changes are already on the branch is skipped, and the result says so
    ("Cherry-picked 2 commits, skipped 1 with no changes"). Reverting a revert is called
    "Reapply …", as in git. Merge commits have to be picked one at a time, so the actions are
    disabled when the selection holds one.

    While you drag, a label beside the pointer says what the drop does, and the branch under the
    pointer is highlighted. A merge commit's item reads **Cherry-pick ⟨commit⟩ onto ⟨branch⟩…**
    and opens the parent picker. The same rules as the menu items apply: a cherry-pick lands on
    the current branch, so any other branch refuses the drop, as do a detached HEAD, the HEAD
    commit itself, a selection with a merge commit and a repository busy with another
    operation; the label says why. A collapsed folder opens when you hold the commit over it
    for a moment. Escape cancels the drag.

??? note "Details: a paused sequence"
    If you resolve a step so that nothing is left to commit (for example **Use ours (whole
    file)** on its only change), that step is skipped. A sequence that stops for another reason
    (say an untracked file is in the way) also shows **Continue cherry-pick** (or **Continue
    revert**), which retries the step. The
    paused sequence is kept on disk, so it is still there after you close and reopen the app.
    While it is paused, other cherry-picks, merges, rebases, commits, amend, reset, checkout,
    branch switching, pull and stash apply/pop are unavailable, and so are saving a stash and
    deleting, renaming or adding a worktree on the branch the sequence runs on. While that
    worktree is still on the branch, the windows of the repository's other worktrees can't move,
    delete, rename or switch to it either, or add a worktree on it ("branch 'main' has a paused
    cherry-pick in another worktree at …"). Unlike git, this includes renaming, so the paused
    sequence keeps its branch under the name it started with.

    If you finish a conflicted step yourself in a terminal (`git commit` after resolving),
    Continue recognises it when it is exactly that step: one commit on top of where the
    sequence stopped, with the picked commit's author, message and changes (for a cherry-pick)
    or git's "This reverts commit …" message (for a revert). Any other commit, or any commit
    after a stop that wasn't a conflict, means HEAD moved, and Continue refuses.

    If HEAD was moved elsewhere in the meantime (for example by a commit, reset or branch switch
    in a terminal), Abort only ends the sequence and leaves HEAD and every branch alone, and says
    so. If HEAD is on another commit than where the sequence stopped, Continue refuses too.
    Renaming the branch in a terminal (`git branch -m`) doesn't count as moving HEAD: Continue
    carries on on the renamed branch, and, as with `git cherry-pick --abort`, Abort puts the
    renamed branch back. The step Continue commits runs the commit hooks (see
    [Hooks](hooks.md)); the steps applied by themselves run none, like a single cherry-pick.

## Started in a terminal

If a `git cherry-pick A B C` (or `git revert A B`) from a terminal stops on a conflict, you can
resolve it and commit the step from Browsitory's commit box. Like `git commit`, this keeps git's
list of the remaining commits, so `git cherry-pick --continue` (or `git revert --continue`)
carries on with them.

While a bisect runs, started in Browsitory or with `git bisect` in a terminal, a bar says
**Bisecting (started from main)**, with **Good**, **Bad**, **Skip** and **Reset bisect** (see
[Bisect](bisect.md)).

??? note "Details: a cherry-pick or revert started in a terminal"
    The list is removed only after its last commit. A squash merge in Browsitory keeps such a
    list too. Committing also no longer ends a `git bisect` started in a terminal, as with `git
    commit`.

    While such a list is paused, the bar shows it. On a conflict it says **Cherry-picking
    (started in a terminal)** (or **Reverting …**). Between two commits (after you committed a
    step, or when git stopped on an error) it says **Cherry-pick paused in a terminal** and "Run
    git cherry-pick --continue there to apply the remaining commits." Continue it in the
    terminal. Until it is finished, cherry-pick, revert (one commit or several) and rebase in
    Browsitory say "A cherry-pick started in a terminal isn't finished. Continue it there with
    git cherry-pick --continue, or abort it first." git itself allows a single cherry-pick here;
    Browsitory refuses it so that Abort always knows which commits belong to the list. Merge,
    commit, amend, reset, checkout and stash still work, and they keep the list.

    **Abort cherry-pick** (or **Abort revert**) in the bar, the commit box or the palette works
    like `git cherry-pick --abort`. It discards the paused step's changes and your conflict
    resolutions, and keeps other edits. If HEAD is still where the list left it, it also removes
    the commits the list made and puts the branch back where the list started. It asks first:
    "Abort the whole cherry-pick? This also removes the 2 commits it made and puts the branch
    back at 1a2b3c4 "X". The paused step's changes and conflict resolutions are discarded; other
    uncommitted changes stay." If more than 1000 commits would go, it says "more than 1000". If
    you moved HEAD since (for example by committing a step yourself), HEAD stays where it is, as
    with git, and the toast says so. Either way the list ends.

    Like git, Abort checks everything first and changes nothing when it would lose work:

    - a file you changed (or an untracked file) is where putting the branch back would write:
      "Abort can't put the branch back: 'f' has changes it would overwrite. …";
    - a file of the paused step that you staged and then changed again: "Abort would discard
      your changes to 'f'. …" (Abort merge says the same in that case);
    - the list changed since you confirmed (the terminal went on): "The cherry-pick in the
      terminal changed since you looked. Check it again, then abort.";
    - git's own files for the list are damaged: Abort says which one, and that `git cherry-pick
      --quit` in a terminal ends the list without moving HEAD.

    Save or discard the change and try again. Abort can't be undone with **Undo**, but the
    removed commits are still in the reflog. **Abort** of a merge started during such a list
    removes only the merge, as git does.

??? note "Details: during a bisect"
    As with git, you can cherry-pick, revert, rebase, reset, amend, commit, and use Undo and
    Redo, and none of them ends the bisect. Only the branch the bisect started from is
    protected, because `git bisect reset` returns to it. As with git, it can't be restored from
    the reflog, deleted, renamed or checked out in a new worktree, from any worktree's window
    ("branch 'main' is being bisected in this worktree"). Undo doesn't move it either. Switching
    to it is allowed in this worktree, but not from another one. A commit made while HEAD is
    detached by the bisect is not on any branch: `git bisect reset` leaves it behind (it is
    still in the reflog).
