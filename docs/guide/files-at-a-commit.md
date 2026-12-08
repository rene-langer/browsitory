# Files at a commit

A commit's details list the files it changed. Switch **Changes** to **All files** above that
list to browse every file the commit has, as it was then, without checking the commit out. The
choice stays on while you move to other commits; **Changes** goes back to the diffs.

## Browsing the tree

Folders open when you click them; each loads only then, so even a large tree opens quickly.
Folders come first, then files, each with its size. Type in **Filter files** to search every
path in the commit (case doesn't matter): the tree is replaced by the matching files with their
full paths. At most 500 matches are listed; type more to narrow them down.

The clock button at the end of a folder's row opens its
[folder history](file-history.md#folder-history); so does **History of folder ⟨folder⟩** in the
row's menu (right-click the row).

At HEAD (the commit you have checked out), a file's and a folder's menu also offer **Stop
tracking…**, and a file's **Mark as executable** or **Mark as not executable**, so a file
without changes can be fixed too (see
[Stopping tracking and the executable bit](staging-and-committing.md#stopping-tracking-and-the-executable-bit)).

**From the keyboard.** The tree is one Tab stop, as the Branches section is: Tab moves into it,
on the row you were on last (else the first), and Tab again moves on past it. ↑/↓ move between
the rows shown, Home/End to the first and last, → opens a folder or goes to its first row, ←
closes a folder or goes to the folder around a row, and a letter goes to the next row starting
with it. Enter or Space opens a file, or opens and closes a folder. The Menu key or Shift+F10
(Fn+Shift+F10 on most Mac keyboards) opens a folder's menu. Screen readers announce the tree,
each row's level, whether a folder is open, and which file is open.

## Viewing a file

Click a file to see its content at that commit, read-only, with line numbers and the same syntax
highlighting as the diffs (**Show syntax highlighting** in the **View** menu of a diff's toolbar
turns it off for both). A PNG, JPEG, GIF or WebP image is shown as an image. Binary files, files over 2 MB and
submodules are not shown; a notice says so. A symbolic link shows its target.

The file's header has these actions:

- **History** opens the [file history](file-history.md) of that path.
- **History of lines N–M** (**Line history**, which says "Select lines first.", while no lines
  are selected): select lines of a text file with the mouse, then click it for the commits that
  changed those lines (see [History of lines](file-history.md#history-of-lines)).
- **Folder history** lists the commits that changed anything in the file's folder.
- **Compare with working tree** shows the diff between this version and the file in your working
  tree, as **Diff against working tree** does for a whole commit (see
  [Comparing commits and branches](compare.md)). Click it again for the content.
- **Save as…** asks where to save a copy of this version and writes it there byte for byte, as
  git stores it (`git show <commit>:<path>`). The repository is not changed.
- **Open on GitHub** (or the remote's forge) and **Copy link** open or copy the file's page at
  this commit, when a remote is on a known forge (see
  [Opening a commit on GitHub](history.md)).
- **Restore…** replaces the file in your working tree with this version, after you confirm. A
  file deleted since is created again. The index is not changed, so the restored content shows
  as an unstaged change you can review, stage or discard. **Undo** brings back the file as it
  was before (see [Undo and redo](undo-redo.md)). Restore is unavailable while another action,
  a merge, rebase, cherry-pick or revert is in progress.

## Exporting as an archive

To hand someone the files of a commit without Git, for example the sources of a release, choose
**Export as archive…** in the commit's menu in the graph (right-click it), in a tag's menu (its
badge in the graph or its row in the Tags panel), or **Export ⟨commit⟩ as archive…** in the
command palette for the selected commit. For one folder, right-click it in **All files** and
choose **Export folder as archive…**. All of these work while another operation runs; the
repository is not changed.

In the dialog, pick **Zip (.zip)** or **Gzipped tar (.tar.gz)**. **Folder in the archive** is
the folder every file goes in, `⟨repository⟩-⟨tag or short SHA⟩/` at first, so the files don't
spill out where the archive is unpacked; clear it to put them at the top. **Export…** asks where
to save the file; the name offered is `⟨repository⟩-⟨tag or short SHA⟩.zip` (or `.tar.gz`, with
the folder's name added for a folder). If a file with that name exists, the save dialog asks
before replacing it. The archive is written to a temporary file next to it first, so a failed
export leaves an existing file as it was. A name ending in `.zip`, `.tar.gz` or `.tgz` decides
the format; any other name is used as typed, with the format picked in the dialog. While the
archive is written the dialog shows how many files are done; a notification names the file when
it's finished.

The archive holds what `git archive` would write for that commit: every file as Git stores it,
the executable bit and symbolic links (as links, in both formats), folders, and submodules as
empty folders (their files are in another repository). Every entry carries the commit's date,
and the archive records the commit's SHA (`git get-tar-commit-id` reads it from a `.tar.gz`).
Files marked `export-ignore` in the commit's own `.gitattributes`, in `.git/info/attributes` or
in your global attributes file are left out, as `git archive` leaves them out.

??? note "Details"
    Unlike `git archive`, Browsitory writes every file exactly as stored: it applies no
    line-ending conversion (`text`, `eol`, `core.autocrlf`), no `ident` and no `filter` (such as
    Git LFS, whose files go in as their pointer files), and it doesn't expand `$Format:…$` in
    files marked `export-subst`. Attribute macros (`[attr]` lines) and the system-wide
    attributes file aren't read for `export-ignore`, and the tar modes follow Git's default
    `tar.umask` (files `rw-rw-r--`, executables and folders `rwxrwxr-x`), whatever
    `tar.umask` says. A folder export keeps the files' paths from the top of the repository
    (`src/lib/…`), as `git archive <commit> -- src/lib` does. A zip stores the commit's time on
    the committer's clock, plus the exact time in UTC.
