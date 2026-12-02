### Commit message and layout

- Added: several ruler columns in the commit message field, for example `50, 72`, each drawn as
  its own line (Preferences → Commit message → Ruler columns). A single ruler column from an
  earlier version reads back unchanged, and earlier versions still see the widest column (#1259).
- Added: Check spelling in Preferences → Commit message (on by default): the message field asks
  the window to underline misspelled words. The desktop app on macOS and Windows uses the
  system's spell checker; the desktop app on Linux and VS Code show no underlines yet (#1259).
- Added: Preferences → Appearance → Layout: the commit details beside the graph (as before) or
  below it, with a divider for the graph's height, and the commit box below the working-tree
  changes (as before) or above them. Kept per computer, so the desktop app and VS Code can each
  have their own (#1263).
