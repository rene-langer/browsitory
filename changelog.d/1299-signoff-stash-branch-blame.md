### Sign off, branch from stash, ignored revisions and blame before a change

- Added: **Sign off** in the commit button's menu adds `Signed-off-by: <your name> <your email>`
  to every commit and amend, as `git commit -s` does (after any co-authors, not again when the
  message already ends with it). The choice is kept per repository (#1299).
- Added: **Branch from stash…** in a stash's menu (Stashes panel, graph) and the command palette
  creates a branch at the commit the stash was made on, switches to it and pops the stash there
  with its staged changes, as `git stash branch` does. It refuses before changing anything when
  the stash couldn't apply there; the branch and the switch are one Undo step (#1300).
- Added: Blame skips the commits listed in the files `blame.ignoreRevsFile` names
  (`.git-blame-ignore-revs`), as `git blame`, GitHub and GitLab do: lines a formatting commit
  changed show the commit before it (#1301).
- Added: **Blame before this change** on each blame run (and in a line's right-click menu) shows
  the file's blame just before that commit, at the path it had there, scrolled to the line;
  **Back** returns (#1302).
