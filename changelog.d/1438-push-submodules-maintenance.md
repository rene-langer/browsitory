### Pushing submodules and repacking

- Added: Push, force push, Push to… and Sync's push follow `push.recurseSubmodules` (and
  `submodule.recurse = true`, which means `on-demand`) as `git push` does: `check` refuses a push
  that records submodule commits no submodule remote has, naming the submodules; `on-demand`
  pushes those submodules first, with their own credentials, and `only` pushes just them
  (#1442).
- Added: After a commit, a fetch (the automatic one included), a pull, a fast-forward merge and
  applying patches as commits, Browsitory runs `git maintenance run --auto` in the background,
  as git does, so the packs fetches keep and the loose objects commits leave get repacked.
  `maintenance.auto = false` turns it off; without git installed nothing repacks (#1438).
