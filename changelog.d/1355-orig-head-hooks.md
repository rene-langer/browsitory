### ORIG_HEAD, merging into a new branch, rebase hooks

- Fixed: a reset, a fast-forward merge, a rebase and a pull now record the commit HEAD was on in
  `ORIG_HEAD`, where git does (also an up-to-date merge, a refused fast-forward-only merge and a
  squash), so `git reset --hard ORIG_HEAD` no longer jumps to a stale commit from an earlier
  terminal command (#1355).
- Fixed: merging into a branch without commits yet (a new repository, `git switch --orphan`)
  failed with a raw libgit2 error; it now moves the branch to the merged commit, as `git merge`
  does, and refuses a merge commit or a squash there with git's words (#1361).
- Added: a rebase runs the `pre-rebase` hook before it changes anything; a failing hook stops it
  and the hook dialog offers **Rebase without hooks**. `post-rewrite` runs after a rebase
  (`rebase`) and after an amend, a Reword of the latest commit or a fold into it (`amend`), with
  git's list of rewritten commits, and Add worktree runs `post-checkout` in the new worktree
  (#1360).
