### Find in the diff, tag order

- Added: Ctrl+F (⌘F) in the diff pane opens a find bar at its top: it finds text in a commit's,
  stash's or compare's diff, the working tree's diff, a blame or a file shown at a commit, with
  Match case, the count of matches, Enter / Shift+Enter and F3 / Shift+F3 to move between them
  and Esc to close. It searches the whole loaded diff or blame, not only the lines on screen,
  and says which collapsed diffs or files it left out. **Find in diff** in the command palette
  opens it too; with the commit list focused, Ctrl+F still searches commits. In VSCode the
  extension hands Ctrl+F (⌘F) to Browsitory while it has the focus (#1345).
- Added: the Tags panel sorts by name, by version or by date, newest first, remembered for each
  repository; **Go to tag…** uses the same order. Without a choice the tags follow the
  repository's `tag.sort` (`refname`, `v:refname`, `version:refname`, `creatordate`,
  `taggerdate`, also reversed with `-`) and `versionsort.suffix`, as `git tag` lists them (#1351).
