### Faster Stash all in large repositories

- Changed: Stash all with untracked files (the default) reads only the files it stashes. Before,
  it read every file of the repository, changed or not: seconds on a large one, during which
  the same repository's other window (VSCode or the desktop app) had to wait, and past 10
  seconds its changes were refused. In a repository of 150,000 files with 10 changed, a stash
  now takes about half a second instead of four and a half (#1243).
- Fixed: Stash all with untracked files failed when an unchanged file couldn't be read
  ("Permission denied"); like `git stash push -u`, it now leaves such a file alone (#1243).
