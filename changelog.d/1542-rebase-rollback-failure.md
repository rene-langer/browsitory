### A rebase that can't be rolled back stays paused

- Fixed: when a rebase, a one-click history edit, Fold staged changes or a pull with rebase
  failed and going back to the branch failed too (for example because another Git program held
  `.git/HEAD.lock`), HEAD stayed detached with nothing to continue or abort. The rebase now stays
  paused before the step that failed, with Continue and Abort, and the message gives both reasons
  (#1542).
- Fixed: Continue after an Abort that couldn't move HEAD committed the branch's old files as the
  paused step, or left them as changes after the rebase finished; it now applies the step again
  (#1542).
- Fixed: a Reword whose last write failed kept the old message after Continue (#1542).
- Fixed: a rebase that couldn't start because HEAD was locked, and a pull with
  `pull.rebase=merges` that couldn't move the branch, left the other side's files checked out
  (#1542).
- Changed: Continue refuses to apply a failed step again while tracked files have uncommitted
  changes, naming them, instead of committing staged ones with the step (#1542).
