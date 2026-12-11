# History and diffs

Click a commit in the graph to see the files it changed and their diffs. **Blame** on a file
shows who last changed each line: the commit's short SHA, author and date once for each run of
lines from the same commit, colored like the diff. Click the SHA to go to that commit; **Back to
diff** in the file's header returns to the diff. The clock button after the SHA (also **Blame
before this change** in a line's right-click menu) shows the blame of the file as it was just
before that commit, at the path it had there, scrolled to that line: the way to dig past a
reformatting or a refactoring. **Back** above it returns. A commit that added the file has
nothing before it, and the button says so. **Blame of current file** in the command palette
shows the blame of the file whose diff you clicked last, in place of the diffs: as of the
selected commit, or as of the last commit (HEAD) in the uncommitted changes. **×** or Escape
closes it. A merge commit's diff is against its first
parent: **Changes compared with** above the diff names that parent and lets you pick another
one. **All files** above the list browses every file of the commit
instead (see [Files at a commit](files-at-a-commit.md)). Each row shows the branches and tags that point at the commit,
the author and how long ago it was made (**3h**, **2d**, **4mo**; hover it for the date). They
hide when the pane is narrow. A commit with several branches and tags shows the first (the
checked-out branch when it is one of them) and **+N** for the others; hover it for their names. Selecting a commit shows its full
message, author, date, full SHA (**Copy** copies it), parents and children (the loaded commits
it is a parent of) above the file list; click a parent or child to jump to it. The date is the
author's, as `2026-09-08 21:00` in your time zone (the graph's date tooltips use the same form)
with "2 days ago" after it. When someone else committed it (a patch applied, a cherry-pick),
**Committer** shows them and when they committed; when the author committed it later (a rebase,
an amend), **Committed** shows that time. **Contained in** lists the local branches, remote
branches (dashed) and tags (with a tag icon) whose tip is the commit or comes after it, the first eight and
the rest under **Show N more**, or "No branch or tag". In a repository with very many branches
and tags the check stops after a moment and says "Not every branch and tag was checked."
**Follows** names the nearest tag before the commit and how many commits came after it, as
`git describe --tags` finds it: "v1.4.0 + 12 commits", or just "v1.4.0" when the commit is
tagged; lightweight and annotated tags count, whichever branches the graph shows. Click the tag
to go to its commit (when that is loaded), and **Copy describe** copies Git's form,
`v1.4.0-12-gabc1234`. The commit's **Copy** menu in the graph has **Copy describe** too (the
short SHA when no tag comes before the commit, as `git describe --always`). No tag before the
commit: no row; a very long history: "Not every tag was checked." Web links (`http://` and `https://`) in the message open in your browser
when you click them or press Enter on them; the link's tooltip shows where it goes. When the
repository has a supported forge remote, issue references such as `#123` and `owner/repo#123`
are links to that issue too (on the forge of the remote the current branch tracks, else
`origin`, else the first forge remote); without one they stay plain text. The message stays
plain text to select and copy. The graph loads the latest 300 commits and the next ones as you
scroll towards the end (or press End, or ↓ past the last row); "Loading older commits…" under
the list shows while they come. Only the rows on screen are drawn, so a long history scrolls as
smoothly as a short one. Use ↑/↓ or j/k to move through the commits, and PageUp/PageDown to move
a page at a time; a screen reader reads the commit you move to (the file history and the search
results do the same). To jump to a commit, branch, tag or stash,
use **Go to commit…** and the other Go to commands in the [command
palette](command-palette.md#go-to-a-commit-branch-tag-or-stash), or click a branch or tag in the
sidebar. To export a commit's files as a `.zip` or `.tar.gz`, see
[Exporting as an archive](files-at-a-commit.md#exporting-as-an-archive). To revert or apply
only one file or hunk of a commit, or to save commits as a patch,
see [Patches and partial reverts](patches.md).

**Copying a commit's details.** A commit's menu (right-click its row, or the Menu key or
Shift+F10 on it) ends with **Copy**, a submenu (click it, or press → or Enter on it; ← or Esc goes
back) with **Copy SHA**, **Copy short SHA**, **Copy subject**, **Copy author** (`Name <email>`) and
**Copy date** (ISO 8601, for example `2026-11-10T09:30:00.000Z`, the same instant the details
show). They copy plain text, work while another operation runs, and a
short notification confirms the copy; if the clipboard refuses, an error says so. Branch, remote
and tag menus have copy items too (see [Branches and remotes](branches-and-remotes.md) and
[Tags](tags.md)).

**Opening a commit on GitHub.** When a remote is on GitHub, GitLab, Bitbucket, Gitea or Forgejo
(Codeberg), a commit's menu has **Open on GitHub** (with the forge's name), and its **Copy** submenu
**Copy link to commit**; the details have **Open on …** and **Copy link** next to the SHA, and the
command palette **Open commit … on …** and **Copy link to commit …**. The link goes to the remote
the current branch tracks, else `origin`, else the first remote on a forge. A commit that no
remote branch contains may not be on the forge yet: the details' buttons say "Not pushed: the link
may not work yet". A file in a commit's diff (its **…** menu) gets **Open file on …** and **Copy
link to file**, a line in Blame (right-click it) **Open line on …** and **Copy link to line**, and
a branch whose upstream is on a forge, or a remote branch, **Open branch on …**. File and line
links name the commit, so they keep pointing at that version. The link opens in your web browser.

??? note "Details"
    The forge page comes from the remote's fetch URL, after `url.<base>.insteadOf` as
    `git remote get-url` shows it: `https://`, `ssh://`, `git@host:owner/name` and `git://` forms
    all lead to `https://<host>/<owner>/<name>` (an `http://` remote keeps its scheme and port),
    without a user name or password. Hosts are known by name (`github.com`, `gitlab.com`,
    `bitbucket.org`, `codeberg.org`, `gitea.com`) or, for a self-hosted forge, by the host name's
    first part: `github.`, `gitlab.`, `gitea.` or `forgejo.` (for example
    `gitlab.example.com`). GitLab groups can nest; the others are `owner/name`. Bitbucket Data
    Center's links differ from Bitbucket Cloud's, so its remotes have none.

**Authors and `.mailmap`.** Authors and committers show as `git log` and `git blame` show them,
with the repository's `.mailmap` applied: when it maps an old name or email address to someone's
current one, the rows, the details, blame and the rebase list show the current one, and
**Copy author** copies it. The `author:` and `committer:` [search](search.md) terms match what
is shown, so `author:` with an address the `.mailmap` replaces finds nothing, as in `git log
--author`. A `.mailmap` without entries for a commit changes nothing; editing it updates the
history.

??? note "Details"
    Like git, Browsitory reads the `.mailmap` file at the top of the work tree (unless it is a
    symbolic link), then the blob `mailmap.blob` names (`HEAD:.mailmap` in a bare repository),
    then the file `mailmap.file` names; a later entry for the same identity wins. Names and
    email addresses match whatever their case. The identities git keeps as recorded stay so:
    amend, rebase and cherry-pick keep the commit's own author, and **Add co-author…** suggests
    authors as they were recorded.

**Notes.** A commit's git notes show below its message in the details, as `git show` prints
them: the notes of `refs/notes/commits` under **Notes**, a note from another ref under **Notes
(name)**, for example **Notes (review)**. The ref is `core.notesRef` when your git config sets it,
and `notes.displayRef` adds refs (also patterns like `refs/notes/*`).

To write one, choose **Add or edit note…** in the commit's menu or the command palette, or
**Edit** next to the note in the details. The dialog shows the commit's note, if it has one;
**Save** writes it as `git notes add -f` does, and **Remove note…** removes it after asking (an
emptied note is removed too). Browsitory writes only to `core.notesRef` (`refs/notes/commits`
when unset): a note from a `notes.displayRef` ref is read-only, and its heading names the ref
that can be edited. Each change is one **Undo** step. Git doesn't push notes with your branches:
**Push notes to ⟨remote⟩** in the command palette pushes the notes ref to the same ref on the
remote, as `git push <remote> refs/notes/commits` does (never forced: notes someone else pushed
first make it fail, and the `pre-push` hook runs). Fetching notes stays as your git config sets
it (`remote.<name>.fetch`).

With `notes.rewriteRef` set (for example to `refs/notes/commits`), amend, **Reword…**, folding
staged changes into a commit and a rebase copy a commit's notes to the commit that replaces it,
as git does; without it notes stay on the old commit, as in git. `notes.rewrite.amend` or
`notes.rewrite.rebase` set to false turns that off, and `notes.rewriteMode` says how notes of
squashed commits are joined (`concatenate`, the default; `overwrite`, `ignore`,
`cat_sort_uniq`). The copy is part of the rewrite's **Undo** step.

??? note "Details"
    The note is cleaned up as git cleans it (spaces at line ends and blank lines at the start and
    end go, several blank lines become one; lines starting with `#` stay). Each change is a commit
    on the notes ref with your name and email and git's message ("Notes added by 'git notes
    add'", "Notes removed by 'git notes remove'"), so `git notes` and `git log refs/notes/commits`
    show it as one of git's own. A `core.notesRef` outside `refs/notes/` is refused, as git
    refuses it.

**Lines changed.** Each commit row shows how big the commit is, for example `+12 −3`: lines
added in green, lines removed in red (screen readers read "12 lines added, 3 removed"). The
numbers are counted as rows scroll into view, a few dozen at a time, so a row first appears
without them; a very large commit that would take too long to count gets none. The selected
commit's details show the totals ("4 files changed, +120 −37") under **Size**, and each file's
header its own `+/−` (or **Binary**: a binary file counts as a changed file, with no lines).
A commit is counted against its first parent (a merge too, like its file list; the first commit
against nothing). A file the commit renamed is one file, listed once under its new name with
"Renamed from …", and only its edits count: a file moved unchanged adds `+0 −0`, as in
`git show --stat`. Copies aren't detected.
**Show lines changed** in the **View** menu of the search bar above the graph hides the row
numbers or shows them again; the choice applies to every tab and is kept after a restart.

??? note "Details"
    Renames are found as `git show -M` finds them: a removed and an added file at least 50%
    alike. A commit that removes and adds many files may skip that: once the files moved
    unchanged are paired, if the removed files times the added ones left are more than
    `diff.renameLimit` squared (1000 unless your git config sets it; 0 means no limit), only
    those unchanged moves are paired, as in git. Past 5000 removed and 5000 added files not even
    those are. The commit's details then say "Renames weren't detected", and a moved file shows
    as removed and added.

The bar above the graph has **Fetch**, **Pull** and **Push** buttons for the
current branch's upstream, with ahead/behind counts (for example `↑2 ↓1`)
based on the last fetch.

## Shallow history

A repository cloned with only the latest commits (**History: Only the latest *N* commits** in
the [clone dialog](opening-repositories.md#cloning-and-creating-repositories), or
`git clone --depth`) is *shallow*: the commits below a point weren't downloaded. The graph marks
each commit whose parents are missing with **Shallow** ("History is shallow here: older commits
aren't downloaded."), and below the last row offers:

- **Fetch more history** — about 100 more commits below each marked commit, as
  `git fetch --deepen=100`.
- **Fetch full history** — everything, as `git fetch --unshallow`; the marks go.

Both are in a marked row's right-click menu and the command palette too, fetch from the remote
the toolbar's Fetch uses, and show their progress and **Cancel** like Fetch. Search, a file's
history and blame say "Older history isn't downloaded (shallow clone)." where they reach the
end of what is there; blame's **Blame before this change** is off on such a commit's lines.

**Fetch all branches from *remote*** (command palette) makes a remote that fetches one branch
(**Only this branch** in the clone dialog, `git clone --single-branch`) fetch all of them, as
`git remote set-branches <remote> '*'` and a fetch.

??? note "Details"
    libgit2 asks the server for a depth counted from the branch tips, not for "100 more", so
    Fetch more history asks for the current depth plus 100: each marked commit gets about 100
    commits below it while the remote's branches haven't moved since the last fetch. A
    repository that isn't shallow gets a plain fetch. Fetch all branches in a shallow repository
    downloads the other branches' history down to the commits already marked, as `git fetch`
    does there.

## Parent, child, back and forward

With the commit list focused, `[` selects the commit's first parent and `]` its child. When the
parent is older than the loaded history, the graph loads up to it, as **Go to commit…** does.
On a merge commit, Shift+`[` lists all its parents to choose from. When a commit has several
loaded children, `]` takes the one drawn on the same lane, or lists them when none is.

Each tab remembers the commits you select (by clicking, with the keys, a parent or child link,
Go to, a search result or a file's history), so you can go back to where you were. Moving
through the list with the arrow keys counts as one step. Go back and forward with the **←** and
**→** buttons left of the undo buttons, Alt+← and Alt+→ (⌘[ and ⌘] on macOS), your
mouse's back and forward buttons, or **Back to previous commit** and **Forward to next commit**
in the command palette. A commit that is no longer in the list, for example after a rebase
rewrote it or when its branch is now hidden, is skipped. The keys do nothing in a text field,
and where the host uses them for its own navigation (in VSCode on Windows, Alt+Left is its own
Go Back), use the buttons or the palette. The list is kept when you switch
to another tab and back, like the selection, unless the tab was unloaded meanwhile (see
[Multiple repositories](tabs.md)).

![A commit from history with its diff](assets/commit-diff.png)

## Which branches the graph shows

At first the graph shows the commits of every local branch. In the Branches section, each branch
has a dot in front of its name, in the colour the graph draws that branch's latest commit in; the
branch badges on the graph's rows carry the same colour as a stripe, and the checked-out branch's
badge is filled with the accent colour. A shown branch whose latest commit isn't loaded yet (older
than the loaded commits, or inside a collapsed merge) has a grey dashed ring instead; a hidden
branch a hollow ring. The colours follow the graph's lanes, so a branch's colour can change when
the history does. Click the dot (**Show … in graph**), or choose **Show in graph** in the
branch's menu, to add the branch to the graph or take it out. This works for remote branches too: a remote branch you turn on adds
its commits to the graph, even ones no local branch has (a colleague's fetched branch, for
example). Until you pick remote branches, the graph shows no remote-only commits, and the badge
of every remote branch whose commit is already in the graph. A branch's menu, local or remote,
has **Isolate branch**, which shows only that branch.

A commit's menu (also opened by right-clicking its branch badges) acts on every branch whose latest
commit it is, local and remote: **Hide branches at this commit** takes them out of the graph, and
**Show only branches at this commit** shows them alone. Both are in the command palette for the
selected commit too.

While the graph leaves out some local branch, a strip above it says so ("Showing
feature/offline-tiles only", or how many branches it shows); while it leaves out only remote
branches whose commits it has, the strip names them ("Hiding origin/main", or how many). **Show all branches**, there, in
every branch's menu (while some branch is left out) and in the **+** menu of the Branches
section, goes back to the graph you
started with: every local branch, also ones you create later, no remote-only commits, and every
remote branch's badge. Turning dots back on until
every local branch is on does the same for the local branches; the remote branches you picked
stay. Browsitory remembers the choice per repository. Deleting a branch takes it out of the
choice (deleting the isolated branch shows every branch again); **Undo** of the delete puts it
back in.

When the graph shows a single branch, local or remote (after **Isolate branch**, for example),
it shows only that branch's own line: the commits made directly on it and its merge commits, newest
first. The commits of the branches merged into it are left out, so the list answers "what landed
on this branch, and when?". A merge commit still lists all its parents in the commit details; in
the graph it has a short dashed stub ("Merged from a branch not shown in this view") in place of
the merged branch. With two or more branches, or all of them, the graph shows every commit they
reach, merged branches included.

The **Uncommitted changes** row stays at the top. When the graph doesn't show the branch you are
on, it names that branch ("Uncommitted changes on main"): the changes belong to it, not to the
branch shown.

## Collapse merges

In a repository that merges feature branches, the graph can show just the line of each branch:
turn on **Collapse merges** in the **View** menu of the search bar above the graph, or the
**Collapse merges** command in the command palette. The graph then follows only the first
parents of every branch it shows, as for a single branch above, whichever branches you picked.
Browsitory remembers the choice per repository; turning it off (the same menu item, or **Show
every commit of merged branches** in the palette) brings back every commit.

Each merge commit in such a graph (also with a single isolated branch) has a **+N** button after
its subject: N is how many commits the merge brought in, the commits of the merged branch (and
of any branch merged into that one) that the branch had not had before. Click it to show those
commits right below the merge, with their lanes; **−N** hides them again. With the commit list
focused, → expands the selected merge and ← collapses it; on one of its commits, ← goes back to
the merge. A merge of a long-lived branch shows its first hundred commits; **More** shows the next
hundred. The commits shown this way work like any other row: select them, select several, open
their menu, compare them, see their size.

Going to a commit that a collapsed merge holds, with **Go to commit…** or the parent key `[`
(a merge's second parent, chosen with Shift+`[`), expands that merge and selects the commit.
Commit search still searches every commit of the branches the graph shows, so it finds commits
inside collapsed merges too. Back and Forward skip a commit whose merge you collapsed again.

If a merged branch still exists and the graph shows it, its commits are already rows of their
own, so expanding its merge adds no rows for them.

When HEAD is detached (you checked out a commit or a tag), the graph also shows the commit you are
on and the commits before it, whichever branches you picked, and marks that commit with a **HEAD**
badge. Commits you make there are on no branch until you create one (**Branch from here**), but
they stay in the graph and in commit search while HEAD is on them.

## Stashes in the graph

Each [stash](stashes.md) shows in the graph as a row of its own, right above the commit it was
made from: a small hollow square beside that commit's line, joined to it by a dashed line, with
the stash's name in italics and "Stash on main" where a commit shows its author. Click it (or
move to it with the arrow keys) to see what it holds, as when you click it in the **Stashes**
panel. Its menu (right-click it, or press Enter, the Menu key or Shift+F10 on it) has **Show
changes**, **Apply**, **Pop** (and **Apply as unstaged** and **Pop as unstaged** for a stash with
staged changes) and **Drop…**, which work as in the panel. `[` on a stash goes to its commit.

A stash shows only while its commit does: not for a commit further down than the loaded history
(it appears once you scroll that far), nor for one on a branch the graph doesn't show. A stash
is never part of a selection of several commits. To hide the stashes, untick **Show stashes in
the graph** in **Preferences → Graph**.

## Order and dates

**Preferences → Graph → Commit order** sets the order of the graph's rows:

- **Default**, the order the graph always had: like **Commit date**, except that commits made in
  the same second can come in another order than git's.
- **Commit date**: newest commit date first, as `git log --date-order` lists them.
- **Author date**: newest author date first, as `git log --author-date-order`.

In each a commit comes after all its children. A rebased or cherry-picked commit keeps its
author date, so **Author date** puts it where it was first written. **Go to commit…** and commit
search use the same order.

**Date column** in the same group chooses the date each row shows: the **Commit date** (the
default) or the **Author date**. Hover it for the full date. These three settings apply to every
tab and are kept on this computer. Whether times read 2:05 PM or 14:05 is **Time** in
**Preferences → Appearance** (see [The main window](main-window.md)).

## Image previews

A changed PNG, JPEG, GIF, WebP or SVG file shows the old and new image side by side (**Before**
and **After**) instead of a text diff, with each image's size in pixels and file size, on a
checkerboard so transparency shows. A new file shows **Added** on the left and a deleted one
**Deleted** on the right. This works in the working tree, commits, stashes and compares. Each
side is previewed up to 20 MB; a bigger one says "Too large to preview". The image type is
checked from the file's content, not its name, and a file that isn't really one of these images
says "Can't display this image". Images are only shown as pictures, so an SVG can never run a
script. An SVG is text too: **Show text diff** switches to its diff (and back with **Show
image**). A conflicted image opens the conflict pane, like any conflict.

## Diff options

Each pane has one diff toolbar, above its files: the working tree, a commit, a stash and a
compare. It shows **Unified** / **Split** / **Auto** and the context lines; the options you change less
often are in its **View** menu, each with a check mark when it is on: **Wrap lines**, **Show
whole file**, **Ignore whitespace**, **Show whitespace** and **Show syntax highlighting**. The
menu stays open when you turn one on or off, so you can set several; Esc or a click outside
closes it. Everything on it applies to every diff in the pane and is remembered across sessions. **Unified
view** shows old and new lines in one column; **Split view** shows the old and new version side
by side. **Auto** picks for you from the width of each diff: split while it is at least
**Preferences → Diff → Auto split width** wide (1000 px unless you change it, 400 to 4000), unified
when it is narrower, and it switches as you resize the window or a pane, in every pane and in the
stacked working tree view too. Once split, a diff turns unified only when it is clearly narrower
than that width (64 px less), so a width right at it doesn't make the layout jump back and forth.
Picking **Unified** or **Split** again keeps that layout whatever the width; the choice of the
three is remembered on this computer. **Ignore whitespace**, **Context lines** (− and +, 0 to 20) and **Show syntax
highlighting** are kept in your settings. While whitespace is ignored, partial staging (lines and hunks) is unavailable in
the working tree and a hint says so; staging and unstaging whole files still works. Right after
you change an option, hunk and line actions return once the diff has reloaded with it.
Highlighting covers common languages and is skipped when a file's diff has more than 2,000 lines
in total across its hunks. The command palette has an entry for each of these three.

**Show whitespace** makes whitespace visible: a faint `·` for each space, a faint arrow across
each tab (as wide as the tab size in **Preferences → Appearance**), and a faint `↵` for a
carriage return, such as the end of a line with Windows line endings. On added lines, trailing
spaces and tabs are highlighted. The markers are only drawn over the text: copying from the diff
copies the original characters, lines wrap as before, and staging is unaffected. It is off by
default, remembered across sessions, and in the command palette as **Show whitespace** or **Hide
whitespace**.

**Wrap lines** wraps long lines at the pane's width, or turns wrapping off so each line stays on
one row and the diff scrolls sideways. Line numbers stay next to their line either way, and
selecting and staging lines works the same. The menu item sets **Preferences → Diff → Word wrap**
to **On** or **Off** for every diff; the setting also has **Auto** (the default, where the item
reads **Wrap lines (automatic)** with a small **A** where the check mark goes). Auto wraps the split view, prose files (Markdown, plain text, reStructuredText,
AsciiDoc and the like) and any diff with a line longer than 300 characters, such as minified or
generated files; code in the unified view scrolls sideways so its indentation stays readable.

**Show whole file** shows every line of each file, with the changes highlighted where they are,
in the unified and the split view; choose it again for the changes with context. Like the
layout, it is remembered on this computer. It works in the
working tree, commits, stashes and compares. In the working tree the whole file is one hunk:
**Stage hunk** then stages every change in the file, and selected lines stage just those lines.
A file longer than 10,000 lines is too long to show whole: a note says so and the diff keeps the
normal context.

**Find in the diff.** Press **Ctrl+F** (**⌘F** on macOS) with the focus in the diff pane (a
commit's, stash's or compare's diff, the working tree's diff, a blame or a file shown at a
commit) to open a find bar at the top of the pane; **Find in diff** in the command palette opens
it too. Type to find text: every match is highlighted, the current one more strongly, and the bar
counts them ("3 of 17"). Enter or F3 goes to the next match and Shift+Enter or Shift+F3 to the
previous one, wrapping around at the end; the arrows next to the count do the same. **Aa** (Match
case) matches upper and lower case exactly. Esc or **×** closes the bar and puts the focus back
where it was. Ctrl+F with the commit list focused still opens the commit search (see
[Searching commits](search.md)).

??? note "Details"
    The bar searches everything the pane has loaded, not only the lines on screen: the rest of a
    long diff or blame scrolls into view when a match is there. It searches added, removed and
    unchanged lines, and the file names of a commit's files and of the working tree's
    **All diffs at once** view. A collapsed large or generated diff (**Load diff (N lines)**), a
    collapsed file and a file whose diff hasn't loaded yet aren't searched; the bar says how many
    lines or files it left out. The query is plain text, not a pattern. Screen readers hear the
    count when it changes. In VSCode, Ctrl+F (⌘F) opens Browsitory's find bar while Browsitory has
    the focus, not VSCode's own.

**Large and generated diffs** start collapsed, so opening one never stalls the pane: a diff with
more than 1,000 lines (context included), or of a file that tools write, shows **Load diff (N
lines)** instead. Generated files are lockfiles (such as `Cargo.lock`, `package-lock.json`,
`pnpm-lock.yaml`, `yarn.lock`, `go.sum` or `poetry.lock`), minified code (`.min.js`,
`.min.css`) and source maps (`.map`). A loaded diff stays loaded for that file, also after you
stage part of it. A loaded diff shows its first 2,000 lines; **Show 2,000 more** and **Show all**
below it show the rest. `]` and `↓` move past the last shown line and show more on their own.

**Very large files** aren't diffed until you ask: when either version of a file is over 20 MB,
the diff says how large it is and offers **Load diff anyway**. Nothing of the file is read until
then, so a database dump or a regenerated data file never holds up the app. A file you load
anyway stays loaded while you stay on it, also after you stage part of it; another file, or the
same file in another commit, asks again. A binary file over 20 MB shows the same note, and once
loaded says it has no text differences.

**Commits with many files** stay quick to open: when a commit (or a stash) changes more than 50
files, every file starts collapsed, and a file's diff loads when you expand it (**Expand all**
expands them all). The list shows its first 200 files; "N more files not shown." under it has
**Show 200 more** and, with more than that left, **Show all**.

**Blame** of a long file draws only the lines on screen, so it scrolls smoothly however long the
file is. A file over 20 MB has no blame: the view says how large it is instead, without reading
the file. A binary file says it has no line-by-line blame.

**Ignored revisions.** Blame skips the commits listed in the files the `blame.ignoreRevsFile`
setting names, conventionally `.git-blame-ignore-revs`, as `git blame`, GitHub and GitLab do: a
line a skipped commit changed (a `rustfmt`, `black` or `prettier` run) shows the commit before
it. Set it once with `git config blame.ignoreRevsFile .git-blame-ignore-revs`.

??? note "Details: ignored revisions"
    Every `blame.ignoreRevsFile` value counts; a relative path is read from the top of the work
    tree, and `~/` is your home folder. Each line of such a file is one full commit id; `#`
    starts a comment. A file that doesn't exist is skipped (git stops with an error unless the
    path starts with `:(optional)`), so a global setting doesn't break blame in repositories
    without the file, and a line that isn't a commit id is skipped too. A line the skipped
    commit only changed goes to the line of the commit before that it most resembles (in the
    same changed block, in order), else to the line at the same place in the block; a line it
    added with nothing like it before stays with the skipped commit, as `git blame` leaves such
    lines. This matching is Browsitory's own and agrees with git's on reformatted lines and
    added ones; on other edits the two can pick a different line. Lines aren't marked as
    coming through a skipped commit (`blame.markIgnoredLines`).

With a screen reader, each line of a diff is read with what it is and its line number, such as
"Added line 12", "Removed line 7" or "Unchanged line 3", before its text; the `+`/`−` markers
and the line-number columns are not read. Where lines can be selected, each hunk's lines are a
list: the line cursor is read as you move it, with whether the line is selected.

The command palette also has **Wrap lines** (or **Stop wrapping lines**) and **Show whole file**
(or **Show changes only**), named for what they do to the current diff: the one you last clicked
or moved the focus into, or the working tree's current file.

**Preferences → Diff → Diff algorithm** chooses how the old and new lines are lined up, for every
diff: **Default** (Myers, what `git diff` uses), **Patience** or **Minimal**. Patience lines up
the lines that occur once on each side first, which often keeps a moved or reordered block of
code readable where Default interleaves it with unrelated braces and blank lines. Minimal
searches longer for the smallest diff. The choice also changes where hunks start and end, so
hunk and line actions always work on the hunks as you see them: staging, unstaging, discarding,
reverting or applying a hunk or lines uses the algorithm the diff was shown with. git's
`histogram` algorithm isn't offered.
