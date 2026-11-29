### Branches tree from the keyboard, readable menus, saved credentials

- Changed: the Branches section is a tree for keyboards and screen readers: one Tab stop, ↑/↓
  and Home/End between the rows, → and ← to open and close folders (or move between a folder and
  its rows), Enter or Space to open a folder or switch to a branch, a letter to jump to a row.
  Screen readers announce each row's level, whether a folder is open, and a branch's ahead and
  behind counts. The Menu key and Shift+F10 still open a row's menu (#143).
- Added: a branch's menu has **Show in graph**, which does what clicking its dot does (#143).
- Fixed: a menu item that can't run can be reached with the arrow keys, so its reason is read
  out; choosing it still does nothing (#355).
- Fixed: the Stashes and Tags rows no longer hold their checkbox and **⋯** button inside the
  row's own button, so screen readers announce them on their own and name the row by the stash
  or tag alone (#355).
- Fixed: the Credentials dialog shows **Forget HTTPS credential** only when a token is saved for
  the remote, and hides it once the token is forgotten. Opening the dialog never makes your system
  ask to unlock its credential store: until Browsitory has read or saved a token in this session,
  it goes by the remote's HTTPS sign-in setting as before (#1031).
- Internal: the commit graph's end-to-end test sets the commit message by looking the field up
  in the page, so a re-rendered field no longer leaves Commit disabled (#556).
