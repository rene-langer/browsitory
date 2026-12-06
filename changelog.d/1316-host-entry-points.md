### Opening Browsitory from the terminal, the file manager and VSCode's menus

- Added: `browsitory <folder>…` opens each folder's repository in its tab (or shows its tab), the
  first one in front; with Browsitory already running, the folders open there. The `.deb` and
  `.rpm` install the `browsitory` command and make the file manager's **Open With** menu on a
  folder offer Browsitory; on macOS a folder dropped on the Dock icon opens (#1316).
- Added: **Show Blame in Browsitory** in VSCode's editor, editor tab and Explorer menus and the
  Command Palette shows the file's blame at HEAD in its repository's tab, scrolled to the
  cursor's line and marking it (#1322).
