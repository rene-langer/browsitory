### Merge preview and pull request checkout

- Added: the merge dialog shows what the merge brings in before you merge: the incoming commits,
  whether it can fast-forward, the changed files with their line counts, and the files expected
  to conflict (naming a merge driver Browsitory doesn't run), or why the merge would be refused.
  It never holds up Merge (#1346).
- Added: **Check out pull request** and **Fetch only** in each pull request's menu, and **Check
  out pull request…** in the command palette: the pull request's commits are fetched (GitHub's
  pull ref, a Bitbucket fork's URL without adding a remote) and its branch `pr/<n>-<source>` is
  made or moved forward and checked out; a same-repository pull request's branch tracks its
  source branch (#1348).
- Fixed: Pull on a branch without commits failed with a raw libgit2 error. It now creates the
  branch at the upstream's commit, as `git pull` does, and the toolbar offers Pull there (#1366).
- Fixed: a fast-forward merge and pull wrote reflog messages unlike git's; they now write
  `merge <branch>: Fast-forward` and `pull: Fast-forward` (#1367).
