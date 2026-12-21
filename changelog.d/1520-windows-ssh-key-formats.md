### Every SSH key format on Windows

- Changed: on Windows the built-in SSH reads Ed25519 and ECDSA keys and keys in OpenSSH's own
  format (what `ssh-keygen` writes by default), not only PEM RSA key files, so `~/.ssh/id_ed25519`
  signs in without an agent or an SSH program there too. libssh2 is now built against OpenSSL on
  every platform, as on Linux and macOS (#1520).
- Internal: building on Windows needs a native Perl (Strawberry Perl) and NASM for OpenSSL; see
  `CONTRIBUTING.md` (#1520).
