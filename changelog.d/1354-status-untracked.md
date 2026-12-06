### Changes list: untracked files and file names

- Fixed: A file whose name isn't valid UTF-8 (a Latin-1 `café.txt` on Linux), or an untracked folder
  holding one, was left out of the changes list without notice, and **Remove worktree** deleted
  such a worktree with those files in it where `git worktree remove` refuses. The changes list now
  names them in a note as `git status` quotes them (`caf\351.txt`), without actions, and Remove
  worktree refuses (#1354).
- Fixed: `status.showUntrackedFiles` was ignored. With `no` (common for a dotfiles repository
  whose work tree is the home folder) the changes list now shows no untracked files, as
  `git status` doesn't, and says so; **Stage all** and **Delete untracked…** leave them alone.
  Boolean values count as git reads them. **Remove worktree** still refuses a worktree holding
  untracked files the setting hides, where `git worktree remove` would delete them (#1357).
