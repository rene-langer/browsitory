### Authors, notes, commit template and spell checking

- Changed: authors and committers show with the repository's `.mailmap` applied, as `git log` and
  `git blame` show them: in the graph, file and line history, search results, the commit
  details, blame and the rebase list, so names and email addresses can differ from before. The
  `author:` and `committer:` search terms match the names shown. Like git, Browsitory reads the
  work tree's `.mailmap`, `mailmap.blob` and `mailmap.file`, and matches names and addresses
  whatever their case (#1275).
- Added: the commit details show a commit's git notes below the message, as `git show` does,
  from `refs/notes/commits` (or `core.notesRef`) and the refs `notes.displayRef` adds (#1277).
- Added: an empty commit box starts with the `commit.template` file's text, without its comment
  lines, as `git commit` does; an unchanged template counts as no message, and a typed message or
  a merge, cherry-pick, revert or squash message is never replaced (#1276).
- Added: the desktop app on Linux underlines misspelled words in the commit message, in the
  languages of your locale; **Check spelling** turns it off (#1291).
