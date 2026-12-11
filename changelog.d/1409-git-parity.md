### Git parity: includes, pull, reflog and patch dates

- Fixed: `url.<base>.insteadOf` and `pushInsteadOf` from a file that
  `[includeIf "hasconfig:remote.*.url:…"]` includes now decide where Fetch and Push go and the
  URLs the remotes list shows, as in git; `core.autocrlf`, `core.excludesFile` and the other
  settings libgit2 applies itself come from such a file too when your user or system git config
  includes it (an include in the repository's own `.git/config` still doesn't reach them)
  (#1409).
- Fixed: Pull of a branch whose upstream no fetch refspec of its remote stores no longer
  refuses: as `git pull` does, it fetches that branch into `FETCH_HEAD` and fast-forwards to,
  merges or rebases onto it, with git's merge message (#1413).
- Fixed: reflog messages of commits, amends, cherry-picks, reverts, rebase steps and Fold take
  the first line of the commit message, as git writes them, not the first paragraph joined
  (#1414).
- Fixed: Apply as commits refuses a mail whose `Date:` header git can't read, as `git am` does
  ("invalid date format"), instead of dating the commit now; nothing of the file is applied
  (#1410).
