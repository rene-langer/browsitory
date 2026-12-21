### Git LFS, git-crypt and other filter drivers

Repositories that use Git LFS (or another filter driver) are no longer read-only for everyday
branch work when the filter is set up in your own Git config, as `git lfs install` does.

- Added: Browsitory runs filter drivers (`filter.<name>.clean`, `.smudge` and git's
  long-running `.process`) that your global, XDG or system config sets up, as git runs them:
  staging, the Changes list, switching branches, checking out a commit, reset, discard, merge,
  pull, cherry-pick, revert, rebase, stash and pop store and write such files through the
  filter. A filter that fails passes the file through, unless it is `required` (#1470).
- Added: Git LFS files are checked out from the copies in `.git/lfs` without running git-lfs's
  smudge, and a file whose copy isn't there is downloaded from the remote's Git LFS server first.
  A push uploads the LFS files of the commits it sends, and is refused if one of them isn't on
  your computer. Sign-in uses the remote's saved token, your credential helpers, or for SSH
  remotes `git-lfs-authenticate` over SSH; your own proxy and certificate settings apply. A
  failed download leaves the pointer file and logs why (#1470).
- Changed: a filter only the repository's own config sets up, or whose command that config
  changes, still doesn't run, and its files are still refused, as are part-file actions (hunks,
  lines, merge-editor resolutions, patches) on any filtered file. In VSCode's Restricted Mode no
  filter runs (#1470).
