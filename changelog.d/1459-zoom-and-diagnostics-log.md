### Zoom and a log for bug reports

- Added: the desktop window zooms with Ctrl+= / Ctrl+- / Ctrl+0 (⌘ on macOS) from 50 % to 300 %,
  icons and graph included; the keys can be rebound, show in the shortcut sheet, and Zoom in,
  Zoom out and Reset zoom are in the command palette and Preferences → Appearance. The zoom is
  kept on this computer. VSCode's own zoom still scales the panel there (#1459).
- Added: Help → Open log folder (desktop app) and Show Browsitory output (VSCode), also in the
  command palette, for attaching the log to a bug report (#1491).
- Changed: the desktop log now records the backend's warnings (an undo history dropped or not
  saved, a state file not written, the change watcher stopping, a skipped hook), the app version,
  OS and libgit2 version at start, and a crashed background thread with its repository and stack;
  it keeps 2 MB per file instead of 40 KB (#1491).
- Changed: a failed post-commit or other post-* hook is logged without its output, which the
  operation log still shows (#1491).
