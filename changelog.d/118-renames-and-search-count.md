### Renames and search counts

- Fixed: a commit's file list and its lines-changed numbers now detect renames, as
  `git show --stat -M` does: a moved file is one entry, "Renamed from …", and only its edits
  count. A commit with too many removed and added files for git's `diff.renameLimit` pairs only
  files moved unchanged, as git does, and its details say renames weren't detected (#709).
- Fixed: Diff against working tree compares the commit with your files as they are on disk,
  whatever is staged: a file moved without `git add` shows as a rename, a file removed from the
  index with `git rm --cached` but still on disk is unchanged, and a staged edit undone on disk
  no longer shows (#118).
- Added: commit search counts every match in the background and shows the total ("3 of 1,234")
  instead of "3 of 100+" once the count is done (#776).
