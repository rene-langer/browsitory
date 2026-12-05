# Bisect

Bisect finds the commit that broke something by testing commits between one that works (good)
and one that doesn't (bad). Each test halves the commits left, as `git bisect` does.

**Start.** Right-click the first commit you know is broken, usually the newest, and choose
**Start bisect here (bad)**. The status bar says **Bisecting (started from main)** and "Mark a
good commit in the graph." Right-click a commit that still works and choose **Mark good**.
Browsitory checks out the commit in the middle (HEAD is then detached) and the bar says, for
example, "Testing 4c5beaf: 3 revisions left after this, about 2 steps."

**Test.** Build or run the checked-out commit, then press **Good** or **Bad** in the bar, or
**Skip** when it can't be tested (it doesn't build, for example). Browsitory checks out the next
commit to test. The graph menu has the same items (**Mark good**, **Mark bad**, **Skip**) for
any commit, so you can also mark a commit you already know about. Marked commits carry a small
"good", "bad" or "skip" tag in the graph.

**Result.** When only one commit is left, the bar says "First bad commit: 1a2b3c4" and the graph
tags it "first bad". If commits you skipped are all that's left, it says "Only skipped commits
left" and how many could be the first bad commit.

**End.** **Reset bisect** in the bar or the graph menu goes back to the branch (or commit) the
bisect started from and removes the bisect. Undo doesn't undo bisect steps.

Commit or stash your changes first when a test checkout would overwrite them: then nothing is
marked, and the bar says "Your local changes would be overwritten by checking out …". Changes to
files the commits don't touch go along, as with `git checkout`. A bisect can't start while a
merge, cherry-pick, revert or rebase is paused, or while another bisect runs.

??? note "Details: bisect and the terminal"
    Browsitory keeps the bisect where git keeps it (the `BISECT_*` files and the
    `refs/bisect/*` refs of the worktree), so a bisect started in Browsitory can be continued
    with `git bisect good`, `git bisect bad` and `git bisect reset` in a terminal, and one started
    in a terminal shows in the bar with the same buttons. `git bisect log` and `git bisect
    replay` read Browsitory's steps. Custom terms (`git bisect start --term-old=old
    --term-new=new`) name the buttons and menu items after them (**Old**, **New**).

    A bisect started with `--first-parent`, `--no-checkout` or a path list can only be continued
    in the terminal: the bar says "Started with options only git bisect in a terminal
    continues." and offers **Reset bisect** only.

    Browsitory picks the next commit the way git does, including git's rule for moving away
    from a skipped commit. Commits with the same commit time can come in another order than in
    git, and then Browsitory may test a different (equally useful) commit. One difference: when a
    test checkout is refused because of local changes, git records the mark anyway and waits for
    `git bisect next`; Browsitory records nothing, so you can stash and press the same button
    again.

    As with git, you can cherry-pick, revert, rebase, reset, amend, commit, and use Undo and Redo
    during a bisect, and none of them ends it (see [Rewriting
    commits](rewriting-commits.md)).
