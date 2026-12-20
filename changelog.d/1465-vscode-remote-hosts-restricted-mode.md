### VS Code: remote hosts and Restricted Mode

- Fixed: in remote windows on Ubuntu 22.04, Debian 12, RHEL 9, Amazon Linux 2023 and other
  distributions with a glibc older than 2.39 (Remote - SSH, Dev Containers, Codespaces, WSL),
  Browsitory failed with only "Browsitory sidecar exited with code 1". The Linux package's
  helper program is now built statically with musl and needs no particular glibc (#1465).
- Changed: when the helper program can't start, the panel says why, with what it wrote to its
  error output, and it isn't started again for every request; reopen the panel to retry (#1465).
- Fixed: VS Code disabled Browsitory in Restricted Mode (a folder you haven't trusted). It now
  runs there, with your user commands withheld as the guide describes (#1469).
- Changed: Browsitory no longer starts in virtual workspaces such as GitHub Repositories, whose
  files aren't on a disk (#1469).
- Fixed: the guide and the extension's README said Browsitory doesn't run in Codespaces in the
  browser; it does, on the codespace's machine (#1465).
- Internal: CI's VSIX smoke test runs the installed package in Restricted Mode and starts the
  sidecar in Ubuntu 22.04, Debian 12, Rocky Linux 9 and Amazon Linux 2023 containers; the VSIX
  check refuses a dynamically linked Linux sidecar (#1465, #1469).
