# SSH program for SSH remotes: plan (#1264)

Spec: `docs/superpowers/specs/2026-12-04-ssh-program-design.md`. Each step: tests in their own
commit first (red run quoted), then the implementation.

1. **git-core `ssh_program`.** Stub module (API compiles, bodies wrong) plus unit tests for
   argument building, style detection, resolving and `check_ssh_program`; integration tests
   `tests/ssh_program.rs`, `ssh_program_timeout.rs`, `ssh_program_env.rs`. Expected: every
   new test fails on the stubs (the built-in-default test may pass: it pins today's behaviour).
   Then implement: raw transport registration in `configure_libgit2`, factory, subtransport,
   program session (spawn, bounded reads/writes, stderr tail, close), background batch mode in
   `remote::fetch_with`.
2. **config.** `[ssh]` table, `get/set_ssh_settings(_at)`, `use_ssh_program_setting`. Tests:
   default unset, round trip, blank and whitespace stored as unset, other tables untouched.
3. **Wire and hosts.** `SshSettingsDto`, wire fixture/cases, tauri commands, sidecar dispatch,
   both mains install the source. Sidecar test (Unix, `git`): `set_ssh_settings` refuses a
   missing program; with a fake program saved, `fetch_remote` over `ssh://` completes and the
   fake recorded its argv. Regenerate snapshots/TS with `UPDATE_TRANSPORT_METHODS=1`.
4. **Frontend.** `RepoClient.getSshSettings/setSshSettings`, fake client, `SshSection` in the
   External tools group (both hosts). Vitest: loads and shows the program, empty shows the
   built-in placeholder, saves trimmed on blur/Enter (blank as null), a refused value stays with
   the error, unchanged value doesn't save.
5. **Docs.** `docs/ARCHITECTURE.md` (transports: registration, precedence, timeouts),
   `docs/guide/external-tools.md` (SSH program section, precedence box),
   `branches-and-remotes.md`/`opening-repositories.md` (SSH agent note), `privacy.md`
   (programs you set up), changelog fragment `changelog.d/1264-ssh-program.md`.
