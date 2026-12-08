### Merge messages and reflogs as git writes them

- Fixed: the message a merge offers for its commit is git's: "Merge branch 'feature' into
  develop" ("into …" left out for `main`/`master` or as `merge.suppressDest` says), a
  remote-tracking branch by its short name ("origin/feature"), the merged commits' subjects with
  `merge.log`, and for Pull → Merge "Merge branch 'feature' of <url>", as `git pull` writes it
  (#1401).
- Fixed: a paused merge, revert or rebase step lists its conflicts under git's `# Conflicts:`
  instead of libgit2's `#Conflicts:`, in the comment character `core.commentChar` sets and after
  git's scissors line with `commit.cleanup=scissors`; a paused revert of a merge commit keeps git's
  "reversing changes made to" (#1384, #1401).
- Fixed: reflog messages are git's: `cherry-pick:` and `revert:` for a cherry-pick's or revert's
  commit, `commit (cherry-pick):` for the commit that concludes a cherry-pick, `commit (amend):
  <subject>` and `commit: fixup! <subject>` for Fold, `branch: Created from <start point>` for a
  new branch (it named the commit's id), and `pull: Fast-forward` for Pull → Merge that
  fast-forwards (#1406).
