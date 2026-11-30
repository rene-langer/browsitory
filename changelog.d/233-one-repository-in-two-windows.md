### One repository in two windows

With one repository open in two VSCode windows, or in a VSCode window and the desktop app, a
change made in one now waits while the other runs one of its own, and never runs in the middle
of it.

- Fixed: after waiting 10 seconds for the other window, a change ran anyway, without an undo
  step, inside the other window's operation. Undoing a commit made in the other window during
  a long commit hook then also took away the commit made meanwhile. Such a change is now
  refused with "Another Browsitory window (VSCode or the desktop app) is busy with this
  repository. Try again when it finishes." (#233)
- Fixed: conflict resolution, stash apply, pop and drop, creating `.gitignore` or
  `.gitattributes`, removing or pruning worktrees and initializing or updating submodules didn't
  wait for the other window at all. A resolution made in both windows at once could be lost,
  and popping one stash in both windows at once could pop the next stash too (#233).
- Fixed: a fetch that met a fetch in the other window sometimes failed with a general error
  instead of "Another Git program held a lock file" (#1248).
