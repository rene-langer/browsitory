### Submodules after a diverged pull, and a rebase's hooks

- Fixed: With `submodule.recurse` on, a pull that has diverged now moves the submodules as
  `git pull` does: **Rebase** in the "Pull has diverged" dialog moves each submodule's branch to
  its recorded commit once the rebase is done (also a pull that fast-forwards with
  `pull.rebase` set), and **Merge** checks the submodules out once you commit the merge. A
  merge or rebase that stopped at a conflict moves none when you finish it, as in git (#1411).
- Changed: With `submodule.recurse` on, a pull that rebases is refused, changing nothing, when
  your own commits record a submodule change, as `git pull --rebase` refuses it; pull with
  merge instead (#1411).
- Fixed: A rebase now runs `post-checkout` when it starts on its base, `post-commit` after each
  commit it makes, and `post-rewrite amend` for a reworded commit and for each commit squashed
  or fixed up into the one before, as git's rebase does (#1368).
