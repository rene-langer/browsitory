### Sync, merging remote branches, tags and commits, pushing up to a commit

- Added: **Sync ⟨branch⟩ with ⟨upstream⟩** in the Pull menu and the command palette
  (Ctrl+Shift+Y): pulls with the repository's strategy, then pushes when the branch is still
  ahead. A pull that stops (conflicts, a merge left to commit, a paused rebase, a failure,
  Cancel) ends it with a notice that nothing was pushed (#1392).
- Added: merge a remote branch (its menu and the drop menu), a tag (tag badge, Tags panel,
  palette) or a commit (commit menu, palette) into the current branch, with git's merge
  message: "Merge remote-tracking branch 'origin/x'", "Merge tag 'v1'" with an annotated tag's
  message, "Merge commit '<id>'" (#1393).
- Added: **Push up to here** on the current branch's unpushed commits, and **What to push** in
  Push to…, as `git push <remote> <commit>:<branch>`: the local branch stays (#1398).
- Added: **Push notes to ⟨remote⟩** in the command palette, as
  `git push <remote> refs/notes/commits` (#1377).
- Fixed: **Edit remote…** saved unchanged replaced a URL written with a `url.<base>.insteadOf`
  shorthand by its expansion (#1378).
- Fixed: a branch whose upstream is a local branch (`remote = .`) showed as `./main`, and the
  toolbar's Fetch tried to fetch the remote `.`; upstreams are named as `git branch -vv` names
  them, and Fetch uses the first remote (#1412).
