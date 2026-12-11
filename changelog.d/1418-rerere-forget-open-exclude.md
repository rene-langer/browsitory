### Recorded resolutions, .git/info/exclude and Linux packages

- Added: **Forget recorded resolution** in the menu of a file git's rerere resolved, as
  `git rerere forget`: the wrong resolution is dropped and the next one you commit is recorded
  (#1420).
- Added: the Changes pane says which conflicts rerere records the resolution of at the next
  commit (what `git rerere status` lists) (#1420).
- Added: a file `rerere.autoUpdate` resolved and staged keeps the "previous resolution" tag on its
  staged row, with a note above it, like git's "Staged 'f' using previous resolution." (#1421).
- Added: **Open .git/info/exclude** in the repository tab menu and the palette, next to Open
  .gitignore; created when missing, and in a linked worktree the main repository's file (#1418).
- Removed: the Linux `.deb` and `.rpm` no longer ship `/usr/bin/tauri-app`, the script that let
  0.25.0's in-app updater restart the app after the 0.26.0 rename (#1426). Updating straight from
  0.25.0 to this version now quits the app after the update instead of restarting it; start it
  again from the menu. Updates from 0.26.0 restart as before.
