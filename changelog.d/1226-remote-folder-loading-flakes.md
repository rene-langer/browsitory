### Remote folders

- Fixed: a remote's folder in the Branches section that was left open showed "Loading…" after a
  restart, or after the tab reopened, until a fetch or another ref change; a remote added or
  renamed to a name whose folder was left open did the same. It now lists its branches right
  away (#1226).
- Internal: the watcher tests that check a change is *not* reported follow what the watcher
  makes of each event and check that each report had a reason, instead of expecting no report
  at all for a while: on macOS, the kernel dropping events under load rightly makes the watcher
  report a change (#1233).
- Internal: the commit details test with 3,000 tags counts the walk's steps against its budget
  instead of timing it, which a busy Windows runner exceeded (#1234).
