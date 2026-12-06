### Branches and worktrees

- Fixed: **Remove…** on a linked worktree with initialized submodules deleted it, and with it the
  submodules' repositories stored in its part of the `.git` folder, local branches and stashes
  included. It now refuses, as `git worktree remove` does, and names the submodules (#1327).
- Fixed: checking out a remote branch from the Branches section or the branch switcher created
  the local branch from a tag or local branch named like `origin/feature` when one existed,
  instead of from the remote branch (#1331).
- Added: a **Filter branches** field in the Branches section. Remotes you never expanded are read
  for it, folders with a match open, the others hide; Escape clears it (#1317).
- Added: **Sort by most recent commit** in the Branches section's **+** menu, remembered per
  repository (#1317).
- Added: a **gone** marker on local branches whose upstream was deleted on the remote, and
  **Clean up branches…** (Branches **+** menu, command palette): deletes branches merged into the
  default branch or whose upstream is gone, after a review with a checkbox per branch, in one
  step that **Undo** takes back. The current branch, branches other worktrees use and the default
  branch are never offered (#1318).
