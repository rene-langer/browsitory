### Diff layout by width and more search keys

- Added: the diff toolbar's layout choice has a third option, **Auto**: each diff shows split
  while it is at least **Preferences → Diff → Auto split width** wide (1000 px by default) and
  unified when narrower, switching as you resize, in every pane and the stacked view. It switches
  back only 64 px below the width, so it doesn't flicker there. Picking Unified or Split keeps
  that layout; the choice is remembered on this computer as before (#1256).
- Added: the commit search keys `file:PATH`, the commits that added, changed or removed exactly
  that file (no pattern, never a folder), and `tree:PATTERN`, the commits whose files include a
  matching path, changed or not (`tree:Cargo.toml`, `-tree:LICENSE`). `contents:` also looks only
  at the files of `file:` terms joined by AND (#1257).
