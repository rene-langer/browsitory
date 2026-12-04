# SSH program for SSH remotes (#1264)

## Goal

A preference that makes SSH remotes go through an SSH program the user picks (OpenSSH's `ssh`,
PuTTY's `plink`), so `~/.ssh/config`, ProxyJump, hardware keys and the program's own known-hosts
handling apply. libgit2's built-in libssh2 transport stays the default.

## Setting

- `config.toml` gets an `[ssh]` table: `SshSettings { program: Option<String> }`, read and
  written by `config::get_ssh_settings`/`set_ssh_settings` (blank stored as unset, trimmed).
  It is a Browsitory setting of the user, never a git setting, so a repository can't set it.
- Wire DTO `SshSettingsDto` (TS `SshSettings = { program: string | null }`), commands
  `get_ssh_settings`/`set_ssh_settings` in both hosts. Saving checks the value with
  `git_core::ssh_program::check_ssh_program`: it must name an existing program, either an
  absolute path or a bare name found in an absolute `PATH` entry (`process::find_program`), with
  no control characters. A refused value is not saved.
- Preferences → External tools gets an **SSH program** field (both hosts; in VSCode it is the
  only field there), saved on blur or Enter like the editor command. Empty means built-in.

## Transport

- `git_core::repo::configure_libgit2` registers a custom transport for `ssh://`, `ssh+git://`
  and `git+ssh://` once per process (libgit2 also uses the `ssh://` entry for scp-like
  `host:path` URLs). Registration is raw `libgit2_sys::git_transport_register`, because git2's
  `register` can only return git2 `Transport`s and the built-in SSH transport isn't one.
- The factory asks the program source (`ssh_program::set_program_source`, installed by both
  hosts right after `configure_libgit2` via `config::use_ssh_program_setting`, which reads
  `config.toml` afresh on each connection, so a change applies to the next transfer and in every
  running window):
  - no program: `git_transport_smart` with libgit2's own `git_smart_subtransport_ssh`, exactly
    the transport libgit2 picks without the registration;
  - a program: a smart subtransport (raw `git_smart_subtransport`) that spawns it;
  - the program no longer resolves, or `config.toml` can't be read: the connection fails with a
    message naming the setting. It never falls back to the built-in transport silently.
- Spawning: the resolved absolute path with an argv array, never a shell. Arguments as git
  builds them:
  - OpenSSH style (any other name): `[-p PORT] [user@]host "git-upload-pack '<path>'"`.
  - PuTTY style (`plink`, `tortoiseplink`, case-insensitive, `.exe` optional): `-batch
    [-P PORT] [user@]host "<command>"`. `-batch` for plink too (git adds it only for
    tortoiseplink): without a console a plink prompt would wait forever.
  - The path is single-quoted for the remote shell (`'` → `'\''`, `!` → `'\!'`, as git's
    `sq_quote`). `ssh://host/~user/x` sends `~user/x`. A user, host or path starting with `-`
    is refused before anything runs (git's CVE-2017-1000117 rule).
  - The background fetch (`TransferOperation::BackgroundFetch`) adds `-o BatchMode=yes`
    (OpenSSH style) and `SSH_ASKPASS_REQUIRE=never`, so it never asks for anything; plink has
    `-batch` anyway.
- Process rules, as for signers: Unix `setsid` (no controlling terminal), Windows
  `CREATE_NO_WINDOW`; `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_PREFIX` removed;
  stderr drained into a 64 KiB tail. Reads and writes are bounded by libgit2's server timeout
  (`SERVER_TIMEOUT`, read from libgit2 at each connection so a test can shorten it): nothing for
  that long kills the program's process group and fails the transfer. Close: stdin closed, the
  program gets `DRAIN_GRACE` to exit, then it is killed; it is always reaped.
- Errors: the program exiting before the protocol finished fails with "The SSH program
  <path> exited with code N: <last stderr lines>" (class `Ssh`), shown like other transfer
  errors. The credential callback is not consulted for such remotes: the program signs in.

## Precedence (owner decision)

`core.sshCommand`, `GIT_SSH_COMMAND` and `GIT_SSH` are never read, with either transport:

1. Preferences' SSH program, when set;
2. otherwise libgit2's built-in transport (which never read them either).

`core.sshCommand` and `GIT_SSH_COMMAND` are shell command lines, and `core.sshCommand` can come
from a repository's own `.git/config` (an archive, a shared drive), so honouring it would let a
repository run commands on fetch. Options belong in `~/.ssh/config` (OpenSSH) or a saved PuTTY
session. Pinned by `crates/git-core/tests/ssh_program.rs` (repository `core.sshCommand`) and
`ssh_program_env.rs` (`GIT_SSH_COMMAND`, `GIT_SSH`).

## Not in scope

Recording the program's run in the operation log; `remote.<name>.uploadpack`; git's
`ssh.variant`; network-failure classification (`Unreachable`) of the program's errors.

## Tests

- `ssh_program` unit tests: argument building (both URL forms, ports, users, IPv6, quoting,
  `/~`, option-like parts refused, PuTTY style, background batch), style detection, resolving
  and `check_ssh_program`.
- `crates/git-core/tests/ssh_program.rs` (Unix, needs `git`): a fake program script that
  records its argv and environment and runs `git upload-pack`/`receive-pack` locally; fetch,
  push, clone (scp form), background batch mode, repository `core.sshCommand` never runs,
  missing program fails without fallback, a failing program's stderr in the error, unset
  program keeps the built-in transport; with real `ssh` (all platforms) a refused port fails
  with ssh's exit code.
- `ssh_program_timeout.rs`, `ssh_program_env.rs`: own binaries for the process-wide server
  timeout and environment.
- `config` round trip; sidecar end to end (setting saved, then a fetch runs the program);
  frontend Vitest for the field.
