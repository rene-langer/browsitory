### Security: D-Bus library update

- Fixed: updated `zbus` to 5.19.2 and `zvariant` to 5.15.2 (RUSTSEC-2026-0740,
  RUSTSEC-2026-0741). On Linux, a single D-Bus message could cut Browsitory off from D-Bus or make
  it use up memory.
