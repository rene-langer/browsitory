### Submodule folders stay when a branch doesn't have them

- Fixed: switching to a branch without a submodule deleted the submodule's folder, with ignored
  files in it and, for a submodule whose repository is in its folder, all its commits, branches and
  stashes. So did checking out a commit, a bisect, a pull, a merge, a rebase, a cherry-pick, a
  revert and a submodule update; a hard reset and an aborted rebase even with uncommitted changes
  in it. As with git, the folder now stays, untracked, and going back takes it up again (#1557).
- Fixed: changes in a submodule the new branch doesn't have no longer stop a switch. A cherry-pick
  or revert that removes such a submodule silently left it in the commit (#1557).
- Fixed: a merge, cherry-pick or rebase that puts a file or a folder in a submodule's place deleted
  the submodule. It now refuses, unless a folder comes and nothing is lost (#1557).
- Fixed: a merge, squash, cherry-pick or rebase stopped with "Is a directory", a merge half-written,
  when a folder that becomes a file held an empty folder or an ignored file. Empty folders now go,
  as with git; files stop the operation before anything is written, and are named (#1556).

### Internal

- Changed: the file watcher's tests wait longer after each run in which macOS dropped events, up to
  about 90 seconds in all, before they fail (#1233).
