### Nothing lost when a branch or HEAD can't be moved

- Fixed: when another Git program held the lock of HEAD or of the branch, a switch, a checkout of
  a commit, a fast-forward merge or pull, a reset, an undo, a submodule update and the abort of a
  cherry-pick or revert of several commits left the target's files checked out, with the whole
  difference shown as staged changes. They now leave the files and the index as they were,
  staged, unstaged, untracked and ignored changes included; if that isn't possible, the message
  says so and names where copies are (#1544).
- Fixed: Stash and switch that failed to switch and then to bring the stash back only gave the
  second reason; it now gives both and says that the stash is still in the list (#1544).
- Fixed: aborting Fold staged changes a second time, after a lock had stopped the first, left the
  `fixup!` commit on the branch; it now stages the changes again (#1545).
- Fixed: a rebase whose step failed went back to the branch even when a hook or a terminal had
  made a commit on top meanwhile, which was then only in the reflog; the rebase now stays paused
  and the commit stays on HEAD (#1546).
