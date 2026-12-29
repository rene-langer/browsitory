### Switching where a file and a folder have one name

- Fixed: a switch, a checkout of a commit, a fast-forward merge or pull, a bisect, an aborted
  cherry-pick or revert sequence and a submodule update left the target's file out, staged as
  deleted, when it takes the place of a folder you had deleted (#1551).
- Fixed: the same operations deleted untracked and staged files in a folder you had put in place
  of a file when the target has a folder there too, or a file you had put in place of a folder.
  They now refuse before anything is written, and name the files (#1551).
- Fixed: they could stop half-way with "Is a directory" when a folder that becomes a file held
  untracked, ignored or empty entries, and could leave a file and a folder of one name staged
  (#1551).
- Fixed: when such a switch couldn't move HEAD afterwards (a lock, for example), a folder that
  had become a file didn't come back (#1551).
