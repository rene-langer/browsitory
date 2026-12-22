### A rebase that fails as it finishes stays paused

- Fixed: when a rebase, a one-click history edit, Fold staged changes or a pull with rebase
  failed in its last step, after the branch had already moved (for example because another Git
  program held `.git/HEAD.lock` at that moment), Browsitory reported the edit as failed and
  rolled back over the moved branch: the "failed" edit had in fact taken effect, and a commit
  made meanwhile on the detached HEAD could drop out of the branch. As with `git rebase`, the
  rebase now stays paused instead: Continue finishes it once the other program is done, and
  Abort puts the branch back where the rebase found it (#1539).
