### Stop tracking, ignore locally, the executable bit and several conflicts at once

- Added: **Stop tracking…** in a tracked file's menu, for a selection, and on files and folders
  in **All files** at HEAD: removes them from the index and keeps them on disk, as
  `git rm --cached` does, optionally ignoring them in the same step; one step for Undo (#1394).
- Added: **Ignore on this computer only** next to the ignore items and for a selection of
  untracked files: writes the pattern to `.git/info/exclude`, which is never committed; one step
  for Undo (#1394).
- Added: **Mark as executable** and **Mark as not executable** for tracked files, selections
  and files in **All files** at HEAD: changes the mode in the index (100755/100644) without
  touching the staged content, and the file's executable bit with `core.fileMode`; one step for
  Undo (#1399).
- Added: **Use ours for N files**, **Use theirs for N files** and **Mark N files resolved** for
  a selection of conflicted files, and **Resolve all…** on the Conflicts heading; symlink and
  submodule conflicts are left out and named (#1395).
