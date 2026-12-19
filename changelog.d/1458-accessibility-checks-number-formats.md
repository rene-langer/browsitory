### Accessibility checks, dates and numbers

- Fixed: the operation log's times and its details' start date now follow Preferences →
  Appearance → Date format and Time, like every other date, with seconds (#1460).
- Changed: numbers follow the Date format too: with ISO they are written the English way
  (1,234), with System as the operating system writes them, as dates already were. This covers
  counts in the find bar, the commit search and the diff, file sizes, durations and transfer
  progress (#1461).
- Fixed: the sidebar's section headers, the current-branch button and Line history are named
  by their visible text, so voice control finds them by what they show (#1458).
- Fixed: the dark theme's accent text (the graph's branch badges, links, "current") and, in
  VSCode, the added and removed line counts have enough contrast on every row (#1458).
- Added: the guide and `docs/ARCHITECTURE.md` say Browsitory 1.0 is in English only (#1461).
- Internal: axe-core checks the main panes and dialogs in Vitest and the main window in both E2E
  suites, failing on serious and critical violations; axe-core (MPL-2.0) is an owner exception
  for dev and test use only (#1458).
