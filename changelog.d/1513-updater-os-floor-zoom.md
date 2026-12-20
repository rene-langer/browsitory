### Updates for older systems, and 200 % zoom

- Added: the desktop app no longer downloads an update that needs a newer system than yours (a
  newer macOS, Windows build or glibc). The update notice says which system the new version
  needs and that the version you have is the last one for yours; Dismiss hides it until you
  check for updates yourself. Each release's `latest.json` now lists its minimum system
  versions (#1513).
- Fixed: at 200 % zoom, or in another short window, the commit box shrank to a strip that showed
  only part of the message field and hid the Commit button; it now keeps its height and the pane
  scrolls (#1524).
