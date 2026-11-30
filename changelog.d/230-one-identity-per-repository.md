### One tab per repository

- Changed: a repository has one tab, one recent entry, one tab name and one set of settings,
  whatever path you open it by: a subfolder, a symbolic link, a trailing separator, another
  letter case on Windows and macOS, or VSCode's own spelling of a workspace folder. Opening it
  by another path switches to its tab. The first start moves what earlier versions saved under
  each path to the repository's folder, merging duplicates; a path that can't be opened then
  stays as it was (#230).
- Internal: `open_repo` answers the repository's display path (canonical, without Windows'
  `\\?\` prefix); new `canonical_repo_paths`; `config::canonicalize_repo_paths` runs once at
  startup of the app and the sidecar (#230).
