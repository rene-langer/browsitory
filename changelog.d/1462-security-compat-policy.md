### Security and compatibility policy

Changes in behaviour: the desktop app now needs macOS 13 or newer. On macOS 10.13 to 12 it can no
longer be installed or updated: the app still offers the update there, but the updated app won't
start, so don't update on those versions.

- Changed: the macOS app declares macOS 13 as its minimum version (it declared 10.13 before,
  which was never tested) (#1463).
- Added: `SECURITY.md` says how to report a vulnerability privately (GitHub private
  vulnerability reporting), which versions get fixes and what is in scope (#1462).
- Added: the user guide's Compatibility and support page says what a version number promises,
  how deprecation works, which systems are supported and what is tested on each (#1463).
