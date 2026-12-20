### Faster with many branches and large transfers

- Fixed: with hundreds of branches tracking an upstream, every refresh after a commit, checkout
  or fetch held the repository for seconds (1,000 tracking branches: 38 s); the branch list and
  the upstreams now look up each remote once instead of up to six times per branch, so the same
  refresh takes under 0.1 s (#1495).
- Fixed: fetch, pull, push and clone sent the window one progress update per object received
  (over a million for a large clone), which made the app sluggish and, in VS Code, held up every
  other request of the window. Progress now goes out at most ten times a second per phase,
  always ending with the final counts, and is shown at the same rate (#1496).
