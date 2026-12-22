# Rebase

Starting a rebase (from a branch or a specific commit) opens the rebase
planner as an overlay, where you can reorder/pick/squash/drop commits
before running it. Commit or stash your changes first: like `git rebase`, a rebase won't start
while tracked files have staged or unstaged changes ("You have uncommitted changes to …").
Untracked files are fine. With `rebase.autoStash = true` in your git config, the rebase stashes
those changes first and puts them back when it ends, as `git rebase` does (see below). Conflicts, once they happen, are resolved inline in the
diff pane. A paused rebase shows in the status strip, which names the branch, what it is rebased
onto and the step ("Rebasing main onto feature/x, step 1 of 2"), with **Continue rebase** and
**Abort rebase**; the toolbar says "Rebasing main" instead of a detached HEAD. Abort asks first when it
would throw away conflict resolutions or changes made at an edit stop.

??? note "Details: autostash"
    With `rebase.autoStash`, the tracked changes, staged or not, go into a stash before the
    rebase starts (untracked files stay), and come back once it finishes, is aborted, or
    can't start. As with `git rebase`, they come back unstaged. If they no longer fit, the
    files show the conflicts and the changes stay in the stash list as "autostash", for you to
    pop or drop later. While the rebase is paused the stash isn't in the list. A pull that
    rebases uses the same setting.

**Onto a branch.** Right-click a local or remote branch in **Branches** and choose **Rebase
current branch onto ⟨branch⟩…**, or type "rebase onto" in the command palette (local branches).
The planner opens with that branch as the base, and its title names it ("Rebase onto main"); it
lists the current branch's commits that the other branch doesn't have. The item isn't there on
the current branch itself or on a detached HEAD, and while a merge, rebase or cherry-pick is in
progress it is disabled and says why. **Undo** names the branch too ("Rebase onto main"). To
rebase onto any commit instead, right-click it in the graph and choose **Rebase current branch
onto here…** (in the command palette **Rebase current branch onto ⟨commit⟩…**).

**From a commit.** Right-click a commit of the current branch and choose **Interactive rebase
from here…** (in the command palette **Interactive rebase from ⟨commit⟩…**): the planner opens
based on the commit's parent, so it lists that commit and every later one, to reword, reorder,
squash or drop them. A merge commit or the first commit of the history can't be the start; the
item is disabled and says why. On a detached HEAD both commit items, and the rebase items of a
selection of several commits, are disabled with "Check out a branch first."

**The planner.** Its title names the branch and the target ("Rebase main onto 4c5beaf"), and a
line under it says how many commits it rewrites. It lists the commits oldest first, in the order
the rebase replays them. Each row has an action (Pick, Reword, Edit, Squash, Fixup, Drop) and
move up and move down buttons (arrows);
Alt+Up and Alt+Down move the row you are in. You can also drag a row by its handle (⠿ at its
left) and drop it on another row: a line above or below that row shows where it will go, and
Escape cancels the drag. **Reword** fills a message field with the commit's
whole message, body included, for you to edit. With Squash or Fixup the group's first commit
gets a combined message field, filled with the whole messages of that commit and of each Squash
row, bodies included, one after another; a Fixup row's message is left out. Edit it as you like:
the text you type stays until the group itself changes. **Start rebase** waits until the commits
and the messages it needs have loaded; if the commits can't be listed, the planner says why and
offers **Retry**, and a message that can't be read is replaced by its summary, with a note.
A merge commit can't be replayed (the rebase follows first parents only): its row says "Merge
commit: can't be replayed" and has no action, and **Start rebase** is unavailable and says why.
Rebase onto the merge commit or a newer one instead.

![The rebase planner on two commits, the second squashed into the first, with the combined message](assets/rebase-planner.png)

**Commits already there.** As `git rebase` does, a commit whose change the new base already
has (cherry-picked there, or rebased there by a pull request) is left out even when the planner
lists it as Pick, and a commit that adds nothing once replayed is dropped, also when you resolve
its conflict by keeping the base's side and continue. A commit that was empty to begin with is
kept. Messages written in another encoding than UTF-8 (ISO-8859-1, Windows-1252) are replayed
in UTF-8, as git replays them.

**Edit** stops the rebase at that commit as **Edit commit…** does (see [Editing older
commits](rewriting-commits.md)): HEAD is the commit's parent, the commit's changes are staged,
and the status strip says "Editing 1a2b3c4: change the files, then Continue rebase". Change, stage or
unstage files, edit the message in the commit area if you like, or commit the changes as
several commits with **Commit part**; the strip's **Continue rebase** commits what is staged and goes
on with the next row. Changes left unstaged make Continue ask whether to commit or discard them.

**Selecting several commits.** Ctrl/Cmd+click (mouse) toggles individual commits, which is how you
select non-adjacent ones; Shift+click or Shift+Arrow selects a range. With two or more selected, a
toolbar under the graph (and the right-click menu) offers **Interactive rebase…**, **Squash N commits…**,
**Fixup N commits…** and **Drop N commits…**. Each opens the rebase planner, based on the parent of the oldest selected
commit and listing every commit from there to the current HEAD. The selected commits are pre-marked
with the chosen action; for Interactive rebase… they are listed as **Pick**, but are still checked
against the branch history. With Squash or Fixup the oldest selected commit stays **Pick** and the
rest fold into it. Squash and Fixup are available only for commits that sit next to each other;
Drop and Interactive rebase… work for any selection. Selections that include a merge commit or a
root commit, or commits that aren't on the current branch, can't be rebased. Esc collapses a
selection back to one commit.

**One commit, one step.** To reword, edit, split, squash, fixup, move or drop a single commit,
its right-click menu runs that edit directly, without the planner (see
[Editing older commits](rewriting-commits.md)).

**Stacked branches.** With `rebase.updateRefs` set in your git config (as `git rebase
--update-refs` does), the rebase also moves the other local branches that point at its commits
to the rewritten ones, when it finishes; Abort moves none. A branch at a dropped commit goes to
the commit before it, one at a commit fixed up into an earlier one to the joined commit. A
branch checked out in another worktree stays, and so does one at a commit left out because the
new base has it. While the rebase is paused, the windows of other worktrees can't move or delete
those branches.

??? note "Details"
    Each branch takes the commit the rebase reached where `git rebase` would run its
    `update-ref` line: right after the branch's commit. A branch at a commit you moved in the
    planner stays after the commit that came before it in the history, and a commit moved next
    to the one it fixes up (as `--autosquash` places it) comes before the fixed-up commit's
    branch. Inside a squash or fixup group, a branch at the group's first commit gets that
    commit alone, a branch further inside the group the joined commit. A branch moved while the
    rebase was paused stays where it was moved (git leaves it too, and stops with an error).

**The reflog.** A rebase writes git's own reflog entries: `rebase (start): checkout ⟨base⟩`, one
`rebase (pick)` (or `reword`, `edit`, `squash`, `fixup`) entry per commit, and `rebase (finish):
returning to ⟨branch⟩` (`rebase (abort): …` after Abort). So `git checkout -` (`@{-1}`) still
returns to the branch you were on before the rebase, as after `git rebase`.

**A paused rebase survives restarts.** Browsitory stores a paused rebase in the repository's
`.git/browsitory/` folder, so quitting the app, closing the tab, reloading the VSCode window or a
backend crash doesn't lose it: when the repository opens again the status strip and the commit
area show the rebase where you left it, and Continue or Abort work as before. A rebase finished
after a restart is still one step for **Undo** ("Rebase onto …").

**Working on a paused rebase with git.** To the git command line a paused Browsitory rebase looks
like a cherry-pick on a detached HEAD: `git status` says "You are currently cherry-picking". Finishing
the paused step with `git cherry-pick --continue` or `git commit` is fine — Continue in Browsitory
takes that commit as the step (a reworded step still gets the message you planned) and goes on.
It does so only when the commit is recognisably that step: the step's author and message (keep the
message git suggests) and the step's changes; any other commit counts as HEAD moved.
`git cherry-pick --abort` is fine too: Continue then applies the step again.

**During a git bisect.** A rebase works while a `git bisect` started in a terminal is running
(start it from a branch: `git bisect start` alone keeps HEAD on the branch). The bisect is not
"another git operation", and finishing or aborting the rebase doesn't end it.

**During a terminal cherry-pick.** A rebase doesn't start while a `git cherry-pick A B C` (or
`git revert A B`) started in a terminal is paused. Continue or abort that first (see
[Started in a terminal](rewriting-commits.md)).

**During another operation.** A rebase doesn't start while a merge, cherry-pick or revert is
paused, even one whose conflicts you already resolved. It says which, for example "A merge is
in progress. Commit or abort it before starting a rebase."

**Rebase started in a terminal.** While a `git rebase` (or `git am`) from a terminal is paused,
the bar says **Rebasing topic, step 2 of 3 (started in a terminal)** (or **Applying patches, 1
of 3 …**) with "Continue or abort it there with git rebase --continue or git rebase --abort."
On a conflict it says "Resolve 1 conflict, then run git rebase --continue in the terminal."
It has no buttons: you continue or abort the rebase in the terminal. You can resolve the
conflicts, stage and commit in Browsitory meanwhile. A commit works as `git commit` does: at a
merge step of `git rebase --rebase-merges` it makes the merge commit, and at an empty pick it
keeps the original author. Cherry-pick, revert, merge, a new rebase, reset, amend and Abort
merge say "A rebase started in a terminal isn't finished. Continue it there with git rebase
--continue, or abort it with git rebase --abort." Abort merge refuses even a merge started by
hand during the rebase, since Browsitory can't tell it from the rebase's own merge step; use
`git merge --abort` in the terminal. Stash, amend and the sidebar's branch, tag and worktree
actions are disabled. As with git, the branch being rebased can't be deleted, renamed or
checked out in a new worktree, also from another worktree's window, and another worktree can't
switch to it.

**Interrupted rebase.** If the repository changed outside Browsitory while a rebase was paused, the
strip shows **Rebase of ⟨branch⟩ interrupted** with the reason: HEAD was moved (for example
`git switch`), the branch was changed or deleted, or another git operation is in progress. Such a
rebase can only be aborted, and **Abort rebase** then stops it without moving HEAD or touching your
branches; it only cleans up the rebase's own paused step. When the branch had changed, the toast
offers **Switch to ⟨branch⟩**, an ordinary branch switch that refuses rather than overwrite local
changes. While a rebase is paused, the branch being rebased can't be deleted, renamed or checked
out in a new worktree. The windows of the repository's other worktrees can't move, delete,
rename or switch to that branch either, or add a worktree on it ("branch 'topic' is being
rebased in another worktree at …"). Continue also refuses to finish if the
branch being rebased moved during the pause, rather than overwriting those commits; put the branch
back and Continue again, or abort and start over. A rebase whose last step failed after it had
already moved the branch (another Git program held a lock) is not interrupted: it stays paused,
and Continue finishes it (see
[Troubleshooting](troubleshooting.md#another-git-program-is-using-the-repository)).
A rebase whose step fails after something else (a hook, a terminal) made a commit on top of the
rebased ones isn't rolled back either, so that commit isn't lost. If it is on HEAD, the rebase is
interrupted: abort it, and HEAD stays on that commit.
