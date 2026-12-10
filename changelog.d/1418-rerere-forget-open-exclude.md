### Recorded resolutions, .git/info/exclude and Linux packages

- Removed: the Linux `.deb` and `.rpm` no longer ship `/usr/bin/tauri-app`, the script that let
  0.25.0's in-app updater restart the app after the 0.26.0 rename (#1426). Updating straight from
  0.25.0 to this version now quits the app after the update instead of restarting it; start it
  again from the menu. Updates from 0.26.0 restart as before.
