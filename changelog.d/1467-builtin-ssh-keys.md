### SSH without an agent

The built-in SSH now signs in and checks servers the way `ssh` does, without an SSH agent or an
SSH program.

- Added: SSH remotes sign in with your key files when the agent has none: the ones
  `IdentityFile` names in `~/.ssh/config`, else `~/.ssh/id_rsa`, `id_ecdsa` and `id_ed25519`.
  A key with a passphrase asks for it in a dialog, for that connection only; the passphrase is
  never stored. On Windows only PEM RSA key files can be read; other keys work through the
  agent or an SSH program (#1467).
- Added: `~/.ssh/config` host aliases work for SSH remotes: `HostName`, `User`, `Port`,
  `IdentityFile`, `IdentitiesOnly` and `Include` (#1467).
- Added: a server Browsitory hasn't connected to shows its host key's fingerprint, and once you
  trust it, it is added to `~/.ssh/known_hosts` as `ssh` adds it. A host key that differs from
  the recorded one is refused, naming the `known_hosts` line (#1467).
- Changed: Fetch automatically skips, with a notice, a remote whose SSH key needs a passphrase
  or whose server's host key isn't trusted yet (#1467).
