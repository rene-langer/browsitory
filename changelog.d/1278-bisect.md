### Bisect

- Added: bisect from the app. Right-click the broken commit and choose **Start bisect here (bad)**,
  mark a working commit good, then answer **Good**, **Bad** or **Skip** in the status bar until it
  names the first bad commit; **Reset bisect** returns to where you started. The graph menu marks
  any commit, and marked commits carry a tag in the graph. Browsitory picks the commits to test
  as git does and keeps git's own bisect state, so a bisect continues with `git bisect` in a
  terminal and the other way round (#1278).
- Changed: a bisect started in a terminal now shows where it stands and offers the same buttons,
  instead of "Use git bisect good, bad or reset in a terminal." (#1278).
