### Graph: stashes, order and dates

- Added: the graph draws each stash as a row beside the commit it was made from, with Show
  changes, Apply, Pop and Drop… in its menu (Enter, the Menu key or a right-click), once that
  commit is loaded and shown; **Preferences → Graph → Show stashes in the graph** hides them
  (#1254).
- Added: **Preferences → Graph → Commit order**: the order the graph always had, or by commit or
  author date as `git log --date-order` and `--author-date-order` list them; Go to and commit
  search follow it (#1255).
- Added: **Preferences → Graph → Date column** shows the commit date (as before) or the author
  date in the graph's rows (#1255).
- Added: **Preferences → Appearance → Time**: 12-hour or 24-hour times everywhere; System, the
  default, keeps today's times (#1255).
