# Resolving conflicts

When a merge, cherry-pick, revert, rebase or stash pop conflicts, the conflicted files head the
**Changes** group, under **Conflicts** ("resolve these first"), with the other changes below
them. The group shows a badge such as **1 conflict**, and each file is marked "(Conflicted)".

The status strip at the top of the repository says what is in progress and where, for example **Merging
feature/x into main**, **Cherry-picking onto main** or **Rebasing main onto feature/x, step 1 of
2**, with the number of conflicts left. It is the only place with the operation's status and its
buttons: **Go to conflict** shows the first conflicted file, **Abort merge** (or **Abort
cherry-pick**, **Abort revert**, **Abort rebase**) stops it, and during a rebase or a
multi-commit cherry-pick or revert **Continue rebase** (**Continue cherry-pick**, **Continue
revert**) goes on; it says "Resolve 1 conflict to
continue" until no conflict is left. Abort asks first when it would throw away your
resolutions or unsaved edits in the merge editor, since Undo can't bring them back; when nothing
was resolved yet it aborts at once, and a toast says **Aborted merge**.

While a conflicted file is open, the merge editor gets the room: the history column narrows, the
file list shrinks to the conflicts (**Show all changes** brings the rest back) and the diff
options are hidden. The history column goes back to its width when you open another file, when
the file is resolved, or when the merge, rebase or cherry-pick ends; if you drag its edge
meanwhile, it keeps the width you chose. While any conflict is left, the commit box is one line:
"Commit once every conflict is resolved."

A conflicted file opens the **Resolve conflict** pane:

![A merge stopped on a conflict, with the resolve controls](assets/conflict.png)

- For text conflicts the pane is a merge editor. It shows the file with each conflicting block
  in place; long runs of unchanged lines are collapsed to the three lines next to a conflict
  (**Show N unchanged lines** shows the rest). It has two layouts, and remembers the one you
  pick. **Three panes**, the default, shows the whole file three times side by side: our
  version on the left, the result in the middle and their version on the right, each with its
  own line numbers. The unchanged lines stay level across the panes and the panes scroll
  together; each conflicting block sits between them with its choices, our lines, the editable
  result and their lines. The arrow next to a block's lines in the ours pane (**Take ours**) or
  the theirs pane (**Take theirs**) puts those lines into the result; taking the other side
  then adds its lines after them, the same as **Ours then theirs** or **Theirs then ours**.
  Over the base or a result you typed, an arrow replaces it with that side. An arrow is
  disabled while its side is in the result; **Reset** undoes it.

  In the three panes the whole result is editable, the unchanged lines too (a collapsed run
  once you show it): click into the middle pane and type. A block without a choice shows git's
  conflict markers there (`<<<<<<< ours`, `||||||| base`, `=======`, `>>>>>>> theirs`); delete
  the markers and keep the lines you want, or take a side. Each result line is marked with
  where it came from: our lines, their lines, the base, typed lines, or a conflict still to
  resolve. Typing into a resolved block marks it "Edited". **Undo** and **Redo**, or **Ctrl+Z**
  and **Ctrl+Shift+Z** / **Ctrl+Y** (⌘Z and ⇧⌘Z on macOS) with the focus in the merge editor,
  step back and forth through your changes: typing, arrows, choices and **Reset**. Keystrokes in
  one place without a pause are one step. Inside the merge editor these keys undo the merge
  editor's changes, not the last Git operation.

  **Blocks** shows each conflicting block on its own, our lines and
  their lines side by side above its result. When the pane is too narrow for three panes, the
  layout button reads **Two panes**: ours and theirs side by side, and under each conflicting
  block its result across both. When it is too narrow even for that (the VS Code side panel,
  for example), the merge editor shows the blocks. A note under the layout buttons says which
  applies. **Show base** adds the
  common ancestor's lines ("Empty: no common lines" when there are none, for example when both
  sides added the file): in the three panes as a fourth pane, **Base**, on the left, level with
  the others and numbering the base's own lines; in the blocks above each block's sides. For each block choose **Accept ours**,
  **Accept theirs**, **Ours then theirs**, **Theirs then ours** or **Accept base**, or type the
  block's **Result** yourself: the result field is editable, and typing in it marks the block
  "Edited". **Reset** clears a block's choice and edits. Every block starts unresolved: the
  pressed button and the label next to the block's title show your choice, and a counter such
  as "1 of 3 resolved" shows how far you are (a block counts once it has a result without a
  conflict marker). **Save resolution** is enabled once every block has a result and no
  `<<<<<<<` or `>>>>>>>` line is left anywhere in the file. The sides are labelled with what they are, for example "Ours (main)" and
  "Theirs (feature)" for a merge. **Previous conflict** and **Next conflict** move between the
  blocks; from an unchanged part of the result you were typing in, they go to the conflict
  before or after it. Our lines, their lines, the base and the unchanged lines are syntax highlighted like
  the diff, following the diff's **Show syntax highlighting** option; in the result, the lines you
  took from a side or left unchanged are highlighted too, and typed lines stay plain. Inside a
  block, the words that differ between our line and their line are marked, as in the diff. A
  line both sides have, a line only one side has, and a pair of lines with no word in common
  are not marked.

  ![The merge editor in three panes: ours, the result and theirs, on one conflict block](assets/merge-editor.png)

- From the keyboard: with a block focused, **1** to **5** take **Accept ours**, **Accept
  theirs**, **Ours then theirs**, **Theirs then ours** and **Accept base**. **F7** and
  **Shift+F7** (⇧F7 on macOS) go to the next and previous conflict from anywhere in the merge
  editor and focus that block. In a block's **Result** field the digits are typed as text: press
  **Esc**, **Shift+Tab** or **F7** first to get back to a block. The command palette offers the
  same moves and choices (**Next conflict**, **Accept theirs (current conflict)** and so on) for
  the conflict last focused (the first one before that); from an unchanged part of the result,
  its **Next conflict** and **Previous conflict** go to the conflict after or before it, as the
  buttons do. A whole file can be resolved without
  the mouse: **F7** to a block, a digit or **Tab** to its arrows (**Take ours**, then the
  **Result** field, then **Take theirs**) and **Enter**, type in the result, **Esc** back to the
  block, **F7** on to the next one, then **Tab** to **Save resolution**.
- With a screen reader: each block is a region named after it ("Conflict 1 of 3"), and its
  heading says whether it is chosen. In the three panes a block's sides are groups named after
  their side ("Ours (main)", "Theirs (feature)", "Base"); each arrow is named **Take ours** or
  **Take theirs**, and its description names the block and says what it does. The unchanged
  lines are read once, from the **Result** field, not once per pane. "1 of 3 resolved" is
  announced as it changes.
- **Edit whole result** turns the file into one text field, for changes outside the blocks too.
  It starts from your choices; a block without one is written with git's conflict markers
  (`<<<<<<< ours`, `||||||| base`, `=======`, `>>>>>>> theirs`), and **Save resolution** stays
  disabled until no `<<<<<<<` or `>>>>>>>` line is left. **Back to blocks** returns to the
  blocks with their choices; if you changed the text, Browsitory asks first, because those
  changes are dropped.
- **Use ours (whole file)** keeps your current branch's version (HEAD) of the whole file and
  **Use theirs (whole file)** takes the incoming version: the commit being merged, cherry-picked
  or reverted, or the stash. During a rebase "ours" is the branch you are rebasing onto and
  "theirs" the commit being replayed. These work for every conflict, including binary files and
  files one side deleted (choosing the deleting side deletes the file). The file keeps the chosen
  side's executable bit. Symlink and submodule conflicts have to be resolved with git.
  A binary file has no lines to merge: the pane says so and offers only these.
- **Mark resolved** stages the file as it is on disk, after you edited it yourself or in another
  tool. If it still contains `<<<<<<<` / `>>>>>>>` conflict markers, Browsitory asks before
  staging it. A deleted file is marked resolved as deleted.
- If the conflicted path is now a folder that holds a repository (a nested repository, a
  submodule's checkout or a linked worktree), **Mark resolved** stages the commit that
  repository has checked out, as `git add` does. Browsitory only reads that repository's git
  folder when it is inside the work tree, for example a submodule's under `.git/modules`, and
  written with the same path as the work tree. When it can't stage the folder, it says why: the
  folder isn't a repository, the repository has no commit yet, its git folder (or a linked
  worktree's main repository) is outside the work tree, at a path Browsitory can't match to the
  work tree, or can't be found, or the repository uses a format Browsitory can't read (SHA-256,
  reftable). Stage such a folder with `git add <path>` in a terminal.

**Several files at once.** When one side should win for many files (lockfiles, generated code, a vendored folder), select
the conflicted files in the **Conflicts** group (**Ctrl+click**, **Shift+click**, or **Ctrl+A**
with the list focused) and choose **Use ours for N files** or **Use theirs for N files** in the
selection bar or a selected file's menu, or **Resolve all…** on the group's heading for every
conflict. Browsitory asks once, listing the files, then does for each what **Use ours (whole
file)** or **Use theirs (whole file)** does and stages it, as
`git checkout --ours -- <files>` and `git add` do. **Mark N files resolved** stages the selected
files as they are on disk; if some still contain conflict markers it names them and asks before
staging those too.

??? note "Details"
    Resolving a conflict, one file or several, isn't a step for **Undo**: aborting the merge,
    rebase, cherry-pick or revert undoes everything since it started. Symlink and submodule
    conflicts are left out and named; resolve them with git. If a file is read-only or uses a
    filter Browsitory can't run, nothing is changed and the error names it.

When one side has a file and the other a folder of the same name (`c` and `c/g`), git can't
keep both under that name. Like git, a merge, cherry-pick, revert, rebase step or stash apply
then writes the folder's files and moves the file aside as a conflict: `c~HEAD` when the file
is yours (`c~Updated upstream` for a stash apply), or `c~<branch>` (`c~<commit> (<subject>)`
for a cherry-pick or rebase step, `c~parent of <commit> (<subject>)` for a revert,
`c~Stashed changes` for a stash) when it comes in. Keep the moved file under a name of your
choice, or delete it, then mark it resolved. If the stash's staged changes meet such a file
and folder, **Apply** and **Pop** (which restore them as staged) refuse instead and change
nothing, as `git stash apply --index` does; use **Apply as unstaged** or **Pop as unstaged**.

A repository can name a merge driver for some files in its `.gitattributes`, such as
`version.txt merge=ours`, with the program to run set as `merge.ours.driver` in its git config
(lock file and project file mergers work this way too). Browsitory doesn't run these programs.
When both sides changed such a file, a merge, pull, cherry-pick, revert, rebase step or stash
apply leaves it conflicted, so you decide: its row says "'ours' merge driver", and a note above
the conflict says the driver wasn't run. The file holds your side, as git's own binary driver
leaves it. Keep it (for `merge=ours`, mark it resolved), take theirs or edit it as the driver
would have, then mark it resolved, or merge on the command line, where git runs the driver.
Every other file merges as usual. A conflicted file marked `-merge` or `merge=binary` (or the
`binary` macro, as lock files often are) holds your side too, as with git: nothing of theirs is
mixed in, and the conflict view shows both sides.

??? note "Details"
    Your side is written as a checkout writes it (line endings and other conversions applied);
    the index keeps all three versions. A file one side deleted keeps the other side's version,
    as in git. A file
    only one side changed is taken from that side, and one both sides changed the same way is
    no conflict, as with git, which runs the driver in neither case. `merge.default` naming a
    configured driver counts for files without a `merge` attribute. The built-in
    `merge=binary` (and `-merge`), `merge=text` and `merge=union` work as in git, and so does a
    driver name without config, which git merges as text. A driver configured under one of
    those built-in names isn't run by git's rules here: Browsitory uses the built-in one.

If the conflicted file is read-only, **Save resolution**, **Use ours (whole file)** and **Use
theirs (whole file)** change nothing and say so: "'f.txt' is read-only. Make it writable, then
try again." Clear the file's read-only flag (Windows) or give yourself write permission (macOS,
Linux), then try again. Choosing the side that deleted the file still deletes it.

**Save resolution** writes a complete new copy of the file next to it and then swaps it in. If
the write fails partway (for example on a full disk), the file stays as it was. On Windows, if
another program keeps the file open so it can't be swapped, Browsitory says "'f.txt' is open
in another program. Close it, then try again." and changes nothing. Because the file is
replaced, you need permission to create files in its folder. If the file is a hard link, its
other names keep the old content. If Browsitory stops in the middle of a write (a crash or a
power cut), a file named like `.f.txt.browsitory-1234-0.tmp` can be left next to the file
(hidden on macOS and Linux, visible on Windows); you can delete it.

## Reusing recorded resolutions (rerere)

With git's `rerere.enabled` set (`git config rerere.enabled true`), or once the repository has a
`.git/rr-cache` folder, Browsitory remembers how you resolved a conflict and resolves the same
conflict again the same way, as git does. A merge, pull, cherry-pick, revert, rebase step or
stash apply that meets a conflict resolved before writes that resolution into the file. The
operation still stops: the file's row says "previous resolution", and a note above it says the
file holds a resolution recorded earlier. Check it, then mark it resolved. With
`rerere.autoUpdate` set, the file is staged as well and leaves the conflict list; its staged row
still says "previous resolution", as git says "Staged 'f' using previous resolution".

Your resolution is recorded when you commit (or **Continue** a rebase, cherry-pick or revert).
A conflict whose resolution will be recorded says so above the file. Browsitory and git share
the record: a resolution you made in a terminal is reused in Browsitory, and one you made in
Browsitory is reused by git.

When a recorded resolution is wrong, choose **Forget recorded resolution** in the file's menu
(on a row that says "previous resolution"). Browsitory drops it, as `git rerere forget` does,
and records your next resolution of that conflict instead. The file itself stays as it is: fix
it, mark it resolved (or stage it again) and commit.

??? note "Details"
    A conflict is recognized by its conflicting lines, not by the file's name or the branches;
    the lines around it may differ, as long as the recorded resolution still applies to them.
    Only conflicts in text files that both sides changed are recorded. Aborting a merge,
    cherry-pick or revert forgets the conflicts of that operation that weren't resolved yet;
    aborting a rebase also deletes what was recorded for them. A conflict whose resolution will
    be recorded is what `git rerere status` lists; the conflicts without "previous resolution"
    are what `git rerere remaining` lists. Old records are pruned as `git rerere gc` prunes
    them (`gc.rerereResolved`, `gc.rerereUnresolved`) whenever git's automatic gc runs: after
    a commit, fetch or merge Browsitory runs `git maintenance run --auto`, as git does (see
    [Repacking](branches-and-remotes.md#fetching)), and a `git gc` in a terminal does it too.
