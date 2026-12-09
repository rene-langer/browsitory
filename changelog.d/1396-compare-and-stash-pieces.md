### Compare commits and stash pieces

- Added: a branch or two-commit compare can show its commits instead of its files: what each side
  has that the other doesn't, newest first, as `git log --left-right --cherry-mark A...B` lists
  them. A commit whose change the other side already has (cherry-picked, rebased) says "also on
  main as 9f8e7d6". Click a commit to show it in the graph (Back returns to the compare), or check
  the branch's commits and cherry-pick them onto the current branch (#1397).
- Added: a stash's file can be applied to the working tree (and staged), each of its hunks
  applied, or the file restored from the stash, an untracked one too. The stash stays in the list,
  and each is one Undo step (#1396).
