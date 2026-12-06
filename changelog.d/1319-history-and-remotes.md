### History and remotes

- Added: Clone can fetch only the latest commits (**History: Only the latest N commits**, as
  `git clone --depth`) and only one branch (**Only this branch**, as `--single-branch`). A
  shallow clone needs a repository on a server: libgit2 can't fetch part of the history of a
  local folder or a `file://` URL, so that is refused (#1319).
- Added: In a shallow repository the graph marks the last downloaded commit ("History is
  shallow here") with **Fetch more history** (about 100 commits, as `git fetch --deepen`) and
  **Fetch full history** (`git fetch --unshallow`), also in the command palette. Blame, file
  history and search say when they reach the end of the downloaded history (#1319).
- Added: **Fetch all branches** for a remote cloned with only one branch, as
  `git remote set-branches <remote> '*'` and a fetch (#1319).
- Added: Commit details show **Follows**: the nearest tag before the commit and how many
  commits after it, as `git describe --tags`, with **Copy describe** (`v1.4.0-12-gabc1234`);
  the commit's Copy menu has it too (#1323).
