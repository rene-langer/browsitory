### SSH program for SSH remotes

- Added: **Preferences → External tools → SSH program** (desktop app and VSCode). Set it to
  OpenSSH's `ssh` or PuTTY's `plink` and fetch, pull, push and clone reach SSH remotes through
  that program, with your `~/.ssh/config`, ProxyJump, hardware keys and known hosts. Empty keeps
  the built-in SSH, as before. The program runs without a shell; the background fetch never lets
  it ask for anything. `core.sshCommand`, `GIT_SSH_COMMAND` and `GIT_SSH` stay ignored, since a
  repository's own config could otherwise make Browsitory run commands (#1264).
