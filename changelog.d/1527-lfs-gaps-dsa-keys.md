### Git LFS transfers and SSH keys

- Changed: a clone, pull, switch or other checkout asks the Git LFS server for all the files it
  lacks in one request (one per hundred files, as Git LFS does), instead of one request per
  file (#1529).
- Fixed: a clone of a private repository now downloads its Git LFS files with the token typed
  in the clone dialog, without a credential helper (#1529).
- Fixed: a Git LFS server that stops sending no longer hangs the transfer: a request fails after
  30 seconds without data, or after `lfs.activitytimeout` seconds from your global config, as in
  Git LFS (#1529).
- Fixed: the built-in SSH no longer offers DSA key files, which its SSH library can't read; they
  are skipped like any other unreadable key file (#1527).
