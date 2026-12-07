### Git settings Browsitory now honours

- Fixed: a new branch gets its upstream as `git branch` and `git switch -c` give it: one made from
  a remote branch (Create branch from `origin/main`, the graph or the dialog) now tracks it, and
  `branch.autoSetupMerge` (`false`, `always`, `simple`, `inherit`) and `branch.autoSetupRebase`
  are followed, the latter writing `branch.<name>.rebase = true` so Pull rebases the branch.
  **Switch to** on a remote branch no longer sets an upstream when `branch.autoSetupMerge=false`
  (#1359).
- Fixed: submodule Update, Update all and a clone with submodules follow
  `submodule.<name>.update`: `none` submodules are skipped and never cloned, with `rebase` or
  `merge` a submodule's branch is moved forward instead of being left detached (one with commits
  of its own is refused with a message naming the setting), a submodule already at the recorded
  commit keeps its branch, and an update command (`!…`) is refused, never run (#1356).
- Fixed: commits, tags and signatures use the identity and signing settings that
  `[includeIf "hasconfig:remote.*.url:…"]` in your git config picks by remote URL, which were
  skipped (#1358).
- Fixed: **Apply as commits** reads the in-body `From:`, `Subject:` and `Date:` lines that
  `git format-patch --from` and `git send-email` put at the start of the message, as `git am`
  does: the real author is recorded instead of the sender, and the lines stay out of the message.
  The message also ends at the same lines as in `git am` (#1362).
- Fixed: commits honour `GIT_AUTHOR_DATE` and `GIT_COMMITTER_DATE`, in every date format git
  takes there (#1337).
