### Hooks and submodules

- Added: hooks defined in git config run as git 2.54 and later run them: each
  `hook.<name>.command` on the events its `hook.<name>.event` names, before the hooks-folder
  hook, honouring `hook.<name>.enabled` and `hook.<event>.enabled`; a failing one stops the
  commit or push, and **Skip hooks** shows for a configured `pre-commit` or `commit-msg` (#1402).
- Fixed: with `submodule.recurse=true`, switching branches, checking out a commit and a hard
  reset now move the submodules to their recorded commits (nested ones too), and a pull that
  fast-forwards or is up to date checks every initialized submodule out at its recorded commit,
  as git does. A switch is refused when a submodule's local changes are in the way. A merge
  leaves submodules alone, as `git merge` does (#1403).
- Fixed: Apply as commits reads a mail's `Date:` in every format git reads (ISO 8601,
  `@<seconds> <zone>`, zone names) instead of dating such a commit now (#1374).
