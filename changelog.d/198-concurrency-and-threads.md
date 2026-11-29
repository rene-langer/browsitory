### Overlapping actions, worktree add and waiting requests

- Fixed: when two actions overlapped (Stage all, then Commit while it ran), the first to finish
  enabled Undo, Redo, the sequence buttons and stash Apply/Drop again while the second still
  ran; they now stay disabled until the last action has finished, also when a fetch or pull ends
  in between (#411).
- Fixed: adding a worktree kept the shared undo history locked while it wrote the new worktree's
  files, so with the desktop app and the VSCode extension open on one repository, a large add
  made the other window's actions wait about 10 seconds and then run without an undo entry. The
  files are now written after the lock is released; the branch is held by the new worktree
  before that (#198).
- Fixed: in the desktop app, an open merge tool no longer holds a thread for as long as its
  window stays open (#224).
- Fixed: in the VSCode extension, requests queued behind a busy repository (a long commit hook)
  no longer each hold a thread, and changes sent quickly one after the other always reach the
  repository in the order they were made; a search waiting behind it is cancelled when a newer
  one starts (#221, #411).
