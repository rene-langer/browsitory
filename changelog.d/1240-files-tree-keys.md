### Files at a commit from the keyboard

- Added: a commit's **All files** tree works from the keyboard like the Branches tree: it is one
  Tab stop, ↑/↓ and Home/End move between the rows, → and ← open and close a folder or move
  between it and its rows, a letter jumps to the next row starting with it, and Enter or Space
  opens a file or a folder. A folder's history is also in its row's menu (right-click, the Menu
  key or Shift+F10), and its clock button left the Tab order. Before, every row was a Tab stop
  of its own and the tree's arrow keys did nothing (#1240).
- Internal: five more e2e specs (first-flow, commit-signing, git-hooks, commit-message-history,
  hunk-staging) and merge.spec.ts's first merge set or read the commit message inside the page
  (`e2e/support/commitBox.ts`) instead of through an element handle that a re-render can
  replace, the cause of #556's flake (#1241).
- Internal: a test hook waiting for its release file stops once its folder is gone and after
  60 s (`test_support::wait_for_release`), so a test killed before it released the hook no
  longer leaves it polling forever (#1244).
