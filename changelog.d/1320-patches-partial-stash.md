### Copy patches, apply from the clipboard, stash lines

- Added: "Copy as patch" next to every "Save … as patch…" item (a commit, the selected commits, a
  commit's file, the staged changes), "Copy diff" for working-tree files (their unstaged changes,
  untracked files as new files) and "Copy hunk" in a working-tree diff's hunk header. The toast
  counts the files and lines; a patch over 10 MB, or one that isn't UTF-8 text, asks for "Save as
  patch…" instead (#1321).
- Added: "Apply patch from clipboard…" in the Stash button's menu and the command palette opens
  the clipboard's patch in the "Apply patch…" preview (#1321).
- Added: "Stash hunk" / "Stash lines" (key `z`) in a working-tree diff's hunk header stashes only
  those changes of a tracked file, as `git stash push -p` does: the stash holds the file's staged
  content plus the selection, the working tree keeps the rest, and the index is left alone. Undo
  puts the lines back and keeps the stash (#1320).
