# Comparing commits and branches

Compares are read-only and replace the diff pane until you click **×**, press Escape while the
focus is in the compare (it then goes back to where you opened the compare from), or click a
row (a commit, a stash, a search result), including the one already selected.

- **Two commits:** select one commit, then Ctrl-click (Cmd-click on macOS) a second one, and
  choose **Compare these commits** in the bar under the graph or in the right-click
  menu. The older commit (lower in the graph) is on the left: the header reads
  `Comparing older..newer`. **Swap** reverses it. The commits do not need to be related; this
  is `git diff A B`.
- **A branch since it diverged:** right-click a local branch other than the current one, or a
  remote-tracking branch, and choose **Compare with current branch** (**Compare with HEAD**
  when no branch is checked out). It shows what the branch changed since its merge base with
  HEAD (`git diff HEAD...branch`), so commits only on your branch do not appear.
- **A tag since it diverged:** the same **Compare with current branch** is in a tag's menu (its
  badge in the graph, or its row in the Tags section). An annotated tag compares the commit it
  points at.
- **A commit against the working tree:** right-click a commit and choose **Diff against working
  tree**. It compares the commit with your files as they are on disk, whether a change is staged
  or not, and untracked files count as added: what the commit would differ by if you staged
  everything. The view follows edits on disk.

A file git detects as renamed is listed once with "Renamed from …", and its diff shows only
the edits. In a working-tree compare that includes a file you moved on disk but haven't added
yet. Each file has **Blame** (at the newer side, or at HEAD for the working tree) and
**History**. With more than 50 files, every file starts collapsed; use **Expand all**. The list
shows its first 200 files; **Show 200 more** and **Show all** under it show the rest.

??? note "Details"
    The working-tree compare reads the working tree the way `git add -A` followed by
    `git diff --cached <commit>` would, without touching your index. So a file you removed from
    the index with `git rm --cached` but kept on disk is unchanged if git doesn't ignore it, and
    a staged edit you undid on disk shows nothing. An ignored file counts only while git tracks it:
    one you stopped tracking shows as deleted, one added with `git add -f` as added.
