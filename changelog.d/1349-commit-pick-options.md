### Commit and cherry-pick options

- Added: with nothing staged, Commit reads Commit all and stages every change to a tracked file
  before it commits, as `git commit -a` does (untracked files stay out, and nothing stays staged
  when the commit fails). Preferences → Commit message → Commit all when nothing is staged turns
  it off. The staging and the commit are one Undo step (#1349).
- Added: Commit with no changes (empty) in the Commit button's menu and the palette makes a
  commit with HEAD's files, as `git commit --allow-empty` does, also with Commit and push
  (#1349).
- Changed: a commit that would change nothing is refused, as `git commit` refuses it, with
  git's reason ("Nothing to commit, working tree clean."), unless it is a commit with no
  changes or concludes a merge, cherry-pick or revert (#1349).
- Added: Preferences → Commit message → Add "(cherry picked from commit …)", per repository:
  cherry-picks then record their origin as `git cherry-pick -x` does, in the trailer block when
  the message ends with one. A paused sequence keeps the choice for Continue (#1350).
- Added: Cherry-pick without committing and Revert without committing in the commit menu, the
  multi-selection's menu and the palette, as `git cherry-pick -n` / `git revert -n`: the
  commits' combined change is staged and the commit box is filled with the message, HEAD stays
  where it is and no cherry-pick or revert is left in progress. A conflict stops at that commit
  and says which commits weren't applied. One Undo step (#1350).
