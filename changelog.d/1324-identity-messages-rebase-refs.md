### Commit identity, messages and rebased branches as git has them

- Fixed: commits, amends, cherry-picks, reverts, rebase steps, stashes, annotated tags and
  sign-offs took their name and email from `user.name` and `user.email` only. They now read
  `author.*` and `committer.*` first, and the `GIT_AUTHOR_*` and `GIT_COMMITTER_*` environment
  variables before both, as git does; with only `author.*` and `committer.*` set, committing no
  longer asks for an identity (#1324).
- Fixed: a commit, amend or reword kept its message byte for byte. It is now cleaned up as
  `git commit -m` cleans it: trailing spaces and extra blank lines go, `commit.cleanup=strip`
  drops comment lines, `verbatim` keeps the text as typed, and `commit.verbose` cuts the message
  at the scissors line. An annotated tag's message is cleaned up as `git tag -a -m` does (#1328).
- Fixed: after a rebase, `git checkout -` in a terminal went to a commit of the rebase instead of
  the branch you were on before. The rebase now writes git's own reflog entries
  (`rebase (start)`, `rebase (pick)`, `rebase (finish)`) (#1330).
- Added: with `rebase.updateRefs` set, a rebase also moves the branches stacked on its commits
  to the rewritten ones when it finishes, as `git rebase --update-refs` does; branches checked
  out in another worktree stay (#1333).
