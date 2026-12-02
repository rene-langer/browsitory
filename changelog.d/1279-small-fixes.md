### Small fixes

- Fixed: the branch name check accepted names git refuses, such as `.wip`, `feat/.wip`,
  `a.lock/b` and `HEAD`; the New branch, Rename branch and Push to… forms now say why before you
  submit (#1279).
- Fixed: a failed **Save as…** in Files at a commit showed nothing while comparing with the
  working tree, and otherwise replaced the file with a Retry that reloaded it; it now shows its
  own error above the file in both modes (#1280).
- Fixed: the Clone dialog's **Browse…** and, in VSCode, Preferences → Keyboard → **Open Keyboard
  Shortcuts** did nothing visible when they failed; they now say why (#1281).
- Fixed: the user guide and the shortcut sheet disagreed with the app: `d` (not `d d`) discards
  the selected lines or hunk, the palette command is **Discard all unstaged changes…**, the diff
  toolbar also has **Auto view**, `kdiff3` and Beyond Compare get no `BASE` when a conflict has no
  ancestor, and the tab strip's arrow keys move the focus while Enter or Space switches (#1282).
- Fixed: **Add co-author…** offered only the 20 most recent authors; it now finds every author of
  the last 1,000 commits as you type, and lists the newest 20 before you do (#1283).
- Fixed: after **Check for updates**, Preferences pointed to a banner at the top; the update notice
  is with the notifications (#1284).
