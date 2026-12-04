### Export as archive

- Added: **Export as archive…** writes a commit, a tag's commit or one folder of it as a `.zip`
  or `.tar.gz`, like `git archive`: executables and symbolic links kept, submodules as empty
  folders, `export-ignore` honoured, an optional folder around the files. From the commit and
  tag menus, a folder's menu in **All files** and the command palette; it shows its progress,
  doesn't hold up the repository, and never replaces a file without the save dialog asking
  (#1303).
- Internal: the `tar`, `flate2` and `zip` crates, already in the dependency tree, are now direct
  dependencies of `git-core` (#1303).
