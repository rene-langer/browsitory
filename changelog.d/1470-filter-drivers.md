### Git LFS, git-crypt and other filter drivers

Repositories that use Git LFS (or another filter driver) are no longer read-only for everyday
branch work when the filter is set up in your own Git config, as `git lfs install` does.

- Added: Browsitory runs filter drivers (`filter.<name>.clean`, `.smudge` and git's
  long-running `.process`) that your global, XDG or system config sets up, as git runs them:
  staging, the Changes list, switching branches, checking out a commit, reset, discard, merge,
  pull, cherry-pick, revert, rebase, stash and pop store and write such files through the
  filter. A filter that fails passes the file through, unless it is `required` (#1470).
- Added: Git LFS files are checked out from the copies in `.git/lfs` without running git-lfs's
  smudge; a file whose copy isn't there stays a pointer file. Browsitory doesn't download or
  upload LFS files itself: use `git lfs pull`, and the `pre-push` hook `git lfs install` adds
  uploads on push as before (#1470).
- Changed: a filter only the repository's own config sets up, or whose command that config
  changes, still doesn't run, and its files are still refused, as are part-file actions (hunks,
  lines, merge-editor resolutions, patches) on any filtered file. In VSCode's Restricted Mode no
  filter runs (#1470).
