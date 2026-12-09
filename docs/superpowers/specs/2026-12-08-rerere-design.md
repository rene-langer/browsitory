# rerere: reuse recorded resolutions (#1404)

## Goal

`rerere.enabled` and `rerere.autoUpdate` work in Browsitory as in git 2.56: a conflict resolution
recorded by the git CLI is replayed by the app, and one made in the app is recorded so git
replays it. Both share `.git/rr-cache` and the worktree's `MERGE_RR` in git's format.

## Design

A port of git's `rerere.c` in `crates/git-core/src/rerere.rs`:

- **Enabled**: `rerere.enabled`, or without it an existing `rr-cache` folder (common git dir).
  An unreadable value turns it off for the app (git refuses to run).
- **Conflict id**: SHA-1 over each conflict hunk's two sides (diff3 ancestor dropped, sides in
  byte order), each followed by a NUL; marker lines as git reads them (`conflict-marker-size`).
  SHA-1 is implemented in the module (no new dependency).
- **Pass** (`rerere::run`, git's `repo_rerere`): run where git runs it, after a merge
  (also squash), cherry-pick, revert, rebase step and stash apply stopped with conflicts, after
  every commit (`git commit`), after a rebase Continue that lands the paused step and a
  cherry-pick/revert Continue. Records preimages, replays a clean variant (three-way merge of
  `thisimage` with `preimage` as base and `postimage` as other), stages it with
  `rerere.autoUpdate` (`mark_resolved`), records postimages of resolved files, keeps variants,
  writes `MERGE_RR` under `MERGE_RR.lock`. A held lock skips the pass.
- The operation's outcome still lists the conflicts it met: git stops even when rerere resolved
  them all.
- **Aborts**: merge/cherry-pick/revert abort and reset remove `MERGE_RR` (git's
  `remove_branch_state`); a rebase abort runs `rerere clear`.
- **Visible note**: `StatusEntry::reused_resolution` on a conflicted file the cache resolved
  (not listed in `MERGE_RR`, no conflict hunks on disk, a recorded resolution for the id its
  stages make). The Changes pane tags the row and explains it above the file.

## Out of scope (follow-up issues)

- `git rerere forget`, `diff`, `status`, `remaining`, a UI for the cache and `git rerere gc`
  (Browsitory runs no gc; `git gc` prunes the shared cache): #1420.
- A note naming files `rerere.autoUpdate` staged (they show as staged changes): #1421.
- `--rerere-autoupdate` per operation; replay through a custom merge driver (text merge only).
