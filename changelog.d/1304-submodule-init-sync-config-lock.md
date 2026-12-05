### Submodule URLs and saving settings

- Fixed: on Windows, Initialize, Initialize all and Sync of a submodule with a relative URL
  (`../lib.git`) wrote a broken URL when the repository's remote was a local path written with
  backslashes, and the next Update failed with "failed to resolve address for C". They now
  write the URL git would; `.gitmodules` keeps the relative one (#1304).
- Fixed: two windows saving settings at once could lose one change, without an error, when one
  save took longer than 5 seconds (a busy disk). A save now waits as long as the other window is
  still saving, and fails with a message instead of overwriting a window that is stuck (#1308).
