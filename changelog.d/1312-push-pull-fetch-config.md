### Push, pull and fetch follow more of your git config

- Fixed: Push ignored the remote's `remote.<name>.push` refspecs, so on a Gerrit remote
  (`HEAD:refs/for/main`) it updated the branch directly instead of sending the change for
  review. Push, force push and the "Push to …" tooltip now follow those entries, as `git push`
  does; when no entry names the current branch, Push opens Push to… (#1325).
- Fixed: a diverged pull asked how to reconcile although `pull.ff` was `true` or `false`; it now
  merges, as `git pull` does (#1329).
- Fixed: Pull with rebase failed on a branch with a merge commit of your own. It now replays the
  commits of both sides and drops the merge, as `git pull --rebase` does; with
  `pull.rebase=merges` the merge is kept, as `git pull --rebase=merges` does, and a commit or
  merge that doesn't replay cleanly stops the pull with nothing changed (#1326).
- Added: `rebase.autoStash` and `merge.autoStash`: a rebase, merge or pull stashes your tracked
  changes first and puts them back afterwards, as git does; changes that no longer fit stay in
  the stash list as "autostash" (#1332).
- Added: `fetch.pruneTags` and `remote.<name>.pruneTags`: a pruning fetch deletes the local tags
  the remote doesn't have, as `git fetch` does, and the operation log names them (#1334).
- Fixed: a plain `http://` remote was reached directly although a proxy was configured (the Git
  library Browsitory uses can't send such a remote through a proxy). Browsitory now refuses the
  transfer and says why instead of going around your proxy; use the remote's `https://`
  address (#1312).
