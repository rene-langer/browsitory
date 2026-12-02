### Edit the staged version, hide branches at a commit

- Added: "Edit staged version…" in a staged file's menu opens its staged text; Save to index
  writes it as the file's new staged version with the same mode, leaves the working tree as it
  is and is one undo step. Binary, non-UTF-8, mixed line ending and over 2 MB files, symbolic
  links, submodules, conflicted, intent-to-add and skip-worktree entries are refused with the
  reason (#1261).
- Added: "Hide branches at this commit" and "Show only branches at this commit" in a commit's
  menu (and its branch badges') and in the command palette, for the local and remote branches
  whose tip it is. The filter strip also names hidden remote branches, and "Show all branches"
  undoes either (#1260).
- Internal: the remote-transfer and stash E2E specs click a context-menu item only once it is
  available, `aria-disabled` included (#1273).
