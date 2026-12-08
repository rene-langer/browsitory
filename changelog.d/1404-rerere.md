### Reusing recorded resolutions (rerere)

- Fixed: `rerere.enabled` (or an existing `.git/rr-cache`) was ignored. A merge, pull,
  cherry-pick, revert, rebase step or stash apply now resolves a conflict you resolved before
  with the recorded resolution, staged too with `rerere.autoUpdate`; the Changes pane marks such
  a file ("previous resolution") until you mark it resolved. A resolution is recorded when you
  commit or continue, and Browsitory and git reuse each other's (#1404).
