### Patch mail headers, line endings, stash modes and Stash and switch

- Fixed: Save as patch wrote an author name or subject with characters outside ASCII raw in the
  mail's headers; they are now encoded as `git format-patch` encodes them (`=?UTF-8?q?…?=`), with
  its quoting, folding, MIME headers and `[PATCH 01/10]` numbering, so mail tools and `git am`
  read them as git's own patches (#1228).
- Fixed: with `core.autocrlf` on, staging, marking resolved or stashing a file whose stored
  version holds a lone CR (or is binary to git, or was a link) kept the file's CRLFs where git
  stores LFs, and during a merge the check looked at the base instead of your side (#1229).
- Fixed: Stash file… and the other path-limited stashes recorded a file's mode from the last
  commit where git takes the staged one, so with `core.filemode` or `core.symlinks` off a staged
  `chmod +x` or link was lost from the stash (#1230).
- Changed: Stash and switch no longer refuses as a whole for a changed file under a filter or
  working-tree-encoding Browsitory can't run. It leaves the file out of the stash and takes it
  along to the other branch, as `git switch` does; the dialog names it. When the other branch
  has another version of that file, Stash and switch is off and says why, before anything is
  stashed (#1232).
