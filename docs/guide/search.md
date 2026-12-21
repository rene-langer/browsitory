# Searching commits

The search field sits above the commit graph. Click it, press **Ctrl+F** (**⌘F** on macOS)
while the commit list has focus, or run **Search commits** from the command palette. Once you
stop typing, the matches stand out in the graph: the other commits are dimmed, the matches keep
their place among them, and the first match is selected. The bar under the field counts them
("3 of 42"). With more than the first 100 to read it shows "3 of 100+" while Browsitory counts
the rest in the background, then the total ("3 of 1,234"); the count waits whenever more
matches are being read, and stops when you change or close the search. Press **Enter** or **F3** (in the
field, or in the commit list) for the next match and **Shift+Enter** or **Shift+F3** for the
previous one, or use the arrows in that bar; from a commit that isn't a match they go to the
nearest match below or above it. A match further down loads the history up to it; one inside a
collapsed merge expands the merge; one the graph doesn't show (a `branch:` search of a branch
that isn't in the graph) is still selected, and a note says why it has no row. Every match you
go to counts for **Back** and **Forward**. **List** in that bar shows only the matching commits,
as a list, instead; Browsitory remembers the choice. Press ↓ in the field to move into the
graph or the list.

![A search for author:sam: the matches stand out in the graph, the first one selected](assets/search.png)

| Syntax | Meaning |
|---|---|
| `word` | Message contains it, or SHA starts with it |
| `"two words"` | Exact phrase |
| `author:NAME` | Author name or email |
| `committer:NAME` | Committer name or email |
| `message:TEXT` | Anywhere in the full message |
| `commit:SHA` | SHA starts with it |
| `path:PATTERN` | Changes a matching path (`src/`, `*.md`) |
| `file:PATH` | Changes exactly that file |
| `tree:PATTERN` | Its files include a matching path (`src/`, `*.md`) |
| `contents:TEXT` | An added or removed line contains it |
| `line:PATH:FROM-TO` | Changed those lines of the file at HEAD, followed back |
| `after:YYYY-MM-DD` | Committed on or after that day |
| `before:YYYY-MM-DD` | Committed on or before that day |
| `branch:NAME` | Only commits reachable from NAME |
| `merges:only` | Only merge commits |
| `merges:none` | No merge commits |
| `a or b` | Either one matches |
| `-word` | Leaves out what matches it; also `not word` |
| `(a or b) c` | Parentheses group terms |

- Terms side by side combine with AND. Case is ignored except in `path:`, `file:` and `tree:`.
- Quote text with spaces or a colon (`"fix: crash"`). An unquoted `word:` that is not one of the
  keys above is an error, so a conventional-commit prefix like `fix:` needs quotes.
- A merge commit is one with two or more parents.
- `author:` and `committer:` match the names and email addresses as the graph shows them, with
  the repository's `.mailmap` applied (see [Authors and `.mailmap`](history.md)), as
  `git log --author` does.
- Dates are whole days in the commit's own timezone, inclusive.
- `path:`, `file:` and `contents:` look at what a commit changed compared with its first parent,
  so a merge counts as the changes it brought in.
- `path:` takes a pattern: `path:src` covers everything in the `src` folder, `path:*.md` every
  Markdown file, and `[`, `]`, `*` and `?` are wildcards. `file:` takes one file's path from the
  repository root, as it is: `file:src/main.rs` finds the commits that added, changed or removed
  exactly that file (a mode change counts), never one of the same name elsewhere or a folder.
  `file:pages/[id].tsx` is that file, not a pattern.
- `tree:` finds the commits that contain a matching file, whether or not they changed it:
  `tree:Cargo.toml` lists the commits from the one that added `Cargo.toml` until one removed it,
  `-tree:LICENSE` the commits without one. It takes the same patterns as `path:`.
- Without `branch:`, the search covers the commits the graph shows (see
  [Which branches the graph shows](history.md#which-branches-the-graph-shows)), remote branches
  you added to the graph included; with a single branch in the graph, only that branch's own
  line, as in the graph. `branch:NAME` always
  searches every commit reachable from NAME, merged branches included.
- `line:src/main.rs:10-20` (or `line:src/main.rs:12` for one line) lists the commits that
  changed those lines, following them back through earlier edits, the same as
  [line history](file-history.md#history-of-lines) does. The line numbers are the file's at HEAD,
  or at the tip of the `branch:` term's branch. Put a path with spaces in quotes
  (`line:"my file.txt:3-4"`). Lines outside the file are an error.
- If the search can't be read, the message under the field says why, such as a missing `)`.
- Results load 100 at a time, and "Scanned N commits…" shows progress on large histories in the
  List view; Next past the last loaded match reads the next ones.
- Selecting a result shows its diff as usual.
- Esc or × ends the search and goes back to the previous selection.
- File history opened from a result returns to the results when closed.

## Recent searches

Click the empty search field (or focus it with **Ctrl+F**) and it lists your last 10 searches
in this repository, newest first. Press ↓ and ↑ to move through them and Enter to run one, or
click it. Delete removes the highlighted search from the list, as does the × next to it. Esc
closes the list; ↓ opens it again. With text in the field, ↓ still moves into the results.

- A search counts once you've stopped typing and it has run. Editing it before you clear the
  field updates that one entry rather than adding a new one.
- A search that can't be read (the message under the field says why) isn't remembered.
- Running a search that's already in the list moves it to the top.
- The list is kept on this computer, separately for each repository, like the commit box's
  recent messages.

## Combining terms

`and`, `or` and `not` are operators when they stand alone as words, in any case (`OR` works
too). Without an operator, terms side by side must all match, so `fix login` and
`fix and login` are the same search.

- `or` binds looser than AND: `fix login or feat` means `(fix login) or feat`.
- `not` and `-` apply to the term or group right after them: `-wip`, `not author:bot`,
  `-(path:docs or path:*.md)`.
- Parentheses group terms: `(author:ada or author:bob) path:src`.
- To search for the words `and`, `or` or `not`, or for text that starts with `-` or `(`, put it
  in quotes (`"not"`, `"-x"`, `"(wip)"`). A `(` inside a word is part of it, so `fix(ui)` needs
  no quotes.
- `branch:` sets where the search starts rather than testing each commit, so it can't be
  negated or used with `or`, and appears at most once.
- `contents:` looks only at the files of the `path:` and `file:` terms that are joined to the
  whole search by AND. In `path:src (contents:a or contents:b)` both look only in `src`, in
  `file:src/main.rs contents:todo` only in that file; in `path:docs or contents:x` the
  `contents:` term looks at every file.
