### Changes in behaviour: the desktop app's program is `browsitory`

- Changed: the desktop app's program is called `browsitory` instead of `tauri-app` on every
  platform, so it shows under that name in Task Manager, Activity Monitor and `ps`, and the
  install folder on `PATH` gives the `browsitory` command on Windows. An update from 0.25.0
  removes `tauri-app.exe` and `browsitory.cmd` and moves the Start-menu and desktop shortcuts;
  the `.deb` and `.rpm` keep a `/usr/bin/tauri-app` that starts `browsitory`, so the app restarts
  after that update. A macOS alias of your own needs the new path (#1391).
- Fixed: the Linux desktop entry lists Browsitory under Development instead of an empty
  `Categories=` line, so menus no longer file it under "Other" (#1385).
- Changed: TLS to GitHub, Bitbucket and the update server prefers the hybrid post-quantum key
  exchange X25519MLKEM768 (rustls' aws-lc-rs provider instead of ring) (#1311).

### Internal: release workflow

- Internal: `release.yml` can publish to the Visual Studio Marketplace with `vsce publish
  --oidc` (trusted publishing) once the variable `MARKETPLACE_OIDC` is `true`; the Entra sign-in
  stays the default (#390).
