### Forge links and git notes

- Added: **Open on GitHub** (or GitLab, Bitbucket, Gitea, Forgejo/Codeberg) and **Copy link to
  commit** in a commit's menu, the commit details and the command palette; **Open file on …** and
  **Copy link to file** for a commit's file and in All files; **Open line on …** and **Copy link
  to line** in Blame; **Open branch on …** for a branch on a forge remote. The page comes from the
  remote URL (https, SSH and `url.<base>.insteadOf` forms), never with its credentials, and opens
  in your browser (#1347).
- Added: **Add or edit note…** writes a commit's git note as `git notes add -f` does, to
  `core.notesRef` (`refs/notes/commits` when unset); **Remove note…** removes it, and the details'
  **Edit** opens the same dialog. Notes from `notes.displayRef` refs stay read-only. Each change
  is one Undo step (#1352).
