### Staged changes and switching

- Fixed: a switch, a checkout of a commit, a fast-forward merge or pull, a bisect and a submodule
  update silently dropped a change that was only staged (or a staged deletion) when the target
  changed that file too. They now refuse before anything is written, as git does, and a switch
  offers Stash and switch (#1548).
- Fixed: Stash and switch dropped such a change when it didn't fit the new branch; the stash now
  stays in the list, and a notice says so (#1548).
- Fixed: a switch refused a staged change that is exactly what the target has when the file was
  edited again or is new, and deleted a file you had stopped tracking and ignore when the target
  has it deleted too. Both now go as with git (#1548).
- Changed: a checkout of a commit that your local changes stop says so in the same words as a
  switch (#1548).
- Internal: the bundler tool list matches the Tauri CLI 2.13.1 the lockfile has, so releases
  download those tools with retries again (#1550).
