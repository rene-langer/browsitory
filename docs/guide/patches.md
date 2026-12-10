# Patches and partial reverts

Reverting or cherry-picking a commit takes all of it. To take back, or bring over, only one file
or one hunk of a commit, or to move changes around as patch files, use the actions below. The
result lands in the working tree as unstaged changes, for you to review, stage and commit (or throw
away), unless you choose to stage it, or to apply a patch file [as commits](#apply-a-patch-file).

## Revert or apply a file or a hunk of a commit

Select a commit in the graph. Each file in its diff has a **…** menu (or right-click its header):

- **Revert file in working tree** takes back, in your working tree, what the commit changed in
  that file.
- **Apply file to working tree** brings that file's change into your working tree, like a
  cherry-pick of just that file (handy for a commit on another branch).
- **Revert file in working tree and stage** and **Apply file to working tree and stage** do the
  same and stage the result too, ready to commit.
- **History of folder ⟨folder⟩** lists the commits that changed the file's folder (see
  [Folder history](file-history.md#folder-history)).
- **Save file as patch…** saves the file's change as a patch file.

Each hunk header in a commit's diff has **Revert hunk in working tree** and **Apply hunk to
working tree** for that hunk only;
Shift+click either one to stage the result too. They
are disabled while **Ignore whitespace** is on (a hunk is identified with whitespace counted, as
for staging) and while another action, a merge, a rebase or a cherry-pick or revert is in
progress. A hunk is the one you see, with the [diff algorithm](history.md#diff-options) it was
shown with.

The change is applied where its lines are now, even when the file has changed above or below it
since the commit; only the changed lines and up to three lines around them have to match. When
they don't (the lines changed again since, or the file is gone), nothing is changed and the error
banner says why, the way `git apply` refuses a patch. A file the change would create that already
exists in the working tree is refused the same way. Staging the result needs the files it touches
to have no unstaged changes; the error names the first one that has, for you to stage or stash
it first, or to apply without staging.

Every revert or apply is one step in [Undo](undo-redo.md) ("Revert hunk in a.txt from 1234567",
for example).

## Save as patch

- **A commit**: right-click it in the graph and choose **Save as patch…**.
- **Several commits**: select them (Ctrl/Cmd+click or Shift+click) and choose **Save N commits as
  patch…** from their menu or the bar below the graph. The file holds one `git format-patch` mail
  per commit, oldest first, so `git am` can turn them back into commits.
- **A file of a commit**: **Save file as patch…** in the file's menu (a plain diff).
- **The staged changes**: **Save as patch…** next to **Unstage all** in the Staged heading, or
  **Save staged changes as patch…** in the [command palette](command-palette.md).

Browsitory asks where to save the file and suggests a name (`0001-<subject>.patch` for one
commit). Binary files are included.

## Copy as patch

To paste a diff into a chat, a review comment or an issue, copy it instead of saving it:

- **Copy as patch** next to each **Save … as patch…** above: in a commit's menu, **Copy N commits
  as patch** for several selected commits, **Copy file as patch** in a commit file's menu, and
  **Copy as patch** in the Staged heading (or **Copy staged changes as patch** in the
  [command palette](command-palette.md)). The text is what the saved file would hold.
- **Copy diff** in a working-tree file's **…** menu, or in the bar of a selection of unstaged
  files, copies their unstaged changes (what `git diff -- <files>` shows); an untracked file is
  copied as a new file.
- **Copy hunk** in a hunk header of the working tree's diff (staged or unstaged) copies that hunk
  as a patch of its own, with up to three lines around the change. It is hidden while **Ignore
  whitespace** is on.

A toast says what was copied ("Copied patch (3 files, +12 −4)"). A patch larger than 10 MB, or
one with a file that isn't UTF-8 text, isn't copied: save it as a patch file instead.

## Apply a patch from the clipboard

**Apply patch from clipboard…**, next to **Apply patch…** in the **Stash** button's menu and in
the command palette, reads the clipboard and opens the same preview as
[a patch file](#apply-a-patch-file), with **Apply**, **Apply and stage** and **Apply as commits**.
When the clipboard holds no diff, the error banner says "The clipboard holds no patch." The app may
ask you once to allow it to read the clipboard.

??? note "Details"
    The mails' headers are written as `git format-patch` writes them: a name or subject with
    characters outside ASCII is encoded for mail (`=?UTF-8?q?…?=`), long header lines are folded,
    and a message outside ASCII is marked as UTF-8. The file ends each mail with Browsitory's
    signature (the libgit2 version) where `git format-patch` puts its own version.

## Apply a patch file

**Apply patch…** in the menu of the toolbar's **Stash** button (the arrow next to it), or in the
[command palette](command-palette.md), asks for a
patch file (a plain diff or `git format-patch` mails) and shows what it holds before anything changes: each mail's
subject, author and date, and the files it changes with the lines added and removed. When the
patch doesn't apply, the preview says why (for a file with several mails, the first one is checked
against the working tree; each later one builds on the ones before it, so it is checked as it is
applied). Then choose:

- **Apply**: the changes land in the working tree, unstaged.
- **Apply and stage**: they land in the working tree and are staged (the files the patch touches
  must have no unstaged changes).
- **Apply as commits**: each mail becomes a commit on the current branch with the mail's author,
  date and message, and you as the committer (signed when your Git configuration signs commits).
  As in `git am`, `From:`, `Subject:` and `Date:` lines at the very start of the message (which
  `git format-patch --from` and `git send-email` write when the sender isn't the author) give the
  author, subject and date instead of the mail's own, and are left out of the message. The
  date is read in every format git reads (such as `2005-04-07T22:13:13Z`); a mail whose date
  Git can't read is refused, as `git am` refuses it, and nothing of the file is applied.
  Only for `git format-patch` mails, and only with nothing staged and no merge, rebase,
  cherry-pick or revert in progress. It runs the hooks `git am` runs, not the commit hooks:
  `applypatch-msg` before each mail is applied (it gets the mail's message in a file, and may
  rewrite it or reject the mail), `pre-applypatch` once the mail's changes are staged and before
  its commit (it may reject the mail; files it stages are part of the commit), and
  `post-applypatch` for each commit. Unlike `git am`, which runs `post-applypatch` right after
  each commit, Browsitory runs it once the whole file is applied, once per commit in order (so it
  sees the last commit as HEAD each time), and not at all when the file is taken back. If
  `applypatch-msg` or `pre-applypatch` rejects a mail, the whole file is taken back as described
  below and a dialog shows the hook's output. While a hook runs, it shows in the strip at the
  top of the repository with **Cancel**; cancelling takes the whole file back too.

A file with several mails is applied in order, all or nothing: when one of them doesn't apply,
the changes of the ones before it are put back too (and with **Apply as commits**, their commits
are taken back), so the working tree, the staged changes and the branch are left as they were.
Each way is one step in [Undo](undo-redo.md) ("Apply patch", "Apply and stage patch" or "Apply
patch as commits"); undoing the commits moves the branch back.

You can also drop a `.patch`, `.diff` or `.mbox` file from your file manager onto the window: it
is applied to the working tree at once, without the preview, with the same checks; each dropped
file is one undo step. In VSCode, drop it from the file manager, or hold Shift while you drag it
from VSCode's Explorer (see [Dropping files](main-window.md)).

A patch that names a file outside the repository or in `.git` (under any name a file system
reads as `.git`, such as `git~1`), would write through a symbolic link (one already in the
working tree, or one the patch itself creates), makes a symbolic link that points into `.git`
or is named `.gitmodules`, `.gitattributes`, `.gitignore` or `.mailmap`, or creates a file whose
name differs only in case from one the repository has (on a file system that ignores case) is
refused before anything is changed, whichever way you apply it, and the preview says so.
