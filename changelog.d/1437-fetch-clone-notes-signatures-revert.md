### Fetch, clone, notes, signatures and revert as git configures them

- Fixed: a fetch now creates `refs/remotes/<remote>/HEAD` as git 2.48+ does, so the default
  branch (Clean up branches) comes from the remote; `remote.<name>.followRemoteHEAD` and
  `fetch.followRemoteHEAD` (`create`, `always`, `never`, `warn`) are honoured, and `warn`'s note
  goes into the operation log (#1437).
- Fixed: with `notes.rewriteRef` set, amend, Reword, folding staged changes and a rebase copy a
  commit's notes to the rewritten commit, as git does (`notes.rewrite.<amend|rebase>`,
  `notes.rewriteMode`), in the same Undo step (#1439).
- Fixed: `merge.verifySignatures` (and `--verify-signatures` in `branch.<name>.mergeOptions`)
  now refuses a merge, or a pull that fast-forwards, to a commit without a good, trusted
  signature, with git's message; the merge dialog shows it first (#1440).
- Fixed: with `revert.reference` set, a revert's message names the commit as
  `git revert --no-edit` writes it: `This reverts commit <id> (<subject>, <date>).` under git's
  title line (#1441).
- Fixed: Clone names the remote after `clone.defaultRemoteName` from your git config, as
  `git clone` does (#1443).
