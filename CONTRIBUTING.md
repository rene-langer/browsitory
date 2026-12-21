# Contributing to Browsitory

Thanks for helping. This page shows how to build and run Browsitory from source. The full list
of build, test and E2E commands, and the rules every change follows, are in
[AGENTS.md](AGENTS.md); it is written for coding agents, but it is the reference for people
too.

Report security problems privately as [SECURITY.md](SECURITY.md) says, never in a public issue
or pull request.

## How it fits together

Browsitory has a Rust backend (`git2`, in `crates/`) and one React frontend (`frontend/`) shared
by two hosts: a Tauri desktop app (`crates/tauri-app`) and a VSCode extension (`extension/`).
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) describes the design.

## Run the desktop app from source

You need Rust through [rustup](https://rustup.rs) (it installs the version `rust-toolchain.toml`
pins, the one CI uses, on the first build), Node.js 22 or newer (CI uses 24; packaging the extension with `vsce` needs 22),
[pnpm](https://pnpm.io) (the version the `packageManager` fields in `package.json` pin; a
newer pnpm switches to it), a full Perl, and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system.

- **pnpm:** where Node.js has corepack (bundled up to Node.js 24, not in 25 or later, and
  missing from some distro packages), `corepack enable` installs the pinned pnpm by itself.
  Otherwise install the pinned version with npm into your home directory, which avoids a
  root-owned global prefix, for example
  `npm install -g --prefix ~/.local pnpm@12.18.0` (with `~/.local/bin` on your `PATH`; use the
  version `frontend/package.json` names).
- **Perl:** `git2` builds OpenSSL from source (`vendored-openssl`), and OpenSSL's `Configure`
  needs Perl's core modules (FindBin, IPC::Cmd and others). Without them, `cargo build` fails
  in `openssl-sys` with "Can't locate FindBin.pm". Debian and Ubuntu's `perl` package has them;
  on Fedora, where a minimal install has only `perl-interpreter`, run `sudo dnf install perl`.
- **Windows: Perl and NASM.** On Windows OpenSSL is built too, for libssh2 (the built-in SSH,
  #1520), with MSVC. Its `Configure` needs a native Windows Perl such as
  [Strawberry Perl](https://strawberryperl.com); the Perl of Git for Windows or MSYS2 fails, so
  put Strawberry Perl first on `PATH` or set `OPENSSL_SRC_PERL` to its `perl.exe`.
  [NASM](https://www.nasm.us) on `PATH` builds OpenSSL's assembly (AES-NI and other fast,
  constant-time code); `scripts\build-dist.ps1` requires it. Without NASM a plain `cargo build`
  builds OpenSSL without assembly, which is enough for development.

The Tauri CLI comes with the frontend's dependencies (`@tauri-apps/cli`, locked in
`frontend/pnpm-lock.yaml`), the same version the release build uses; run it with `node` from
`crates/tauri-app`, where it finds `tauri.conf.json`.

```bash
git clone https://github.com/rene-langer/browsitory.git
cd browsitory
cd frontend && pnpm install && cd ../crates/tauri-app
node ../../frontend/node_modules/@tauri-apps/cli/tauri.js dev
```

The app runs once per user (#1136): while an installed Browsitory runs, a dev build only brings
that window to the front and exits. Set `BROWSITORY_CONFIG_DIR` to an empty folder to run it
beside the installed app with its own `config.toml` (on Linux the GTK application id still
allows one copy per D-Bus session).

## Build a distributable

```bash
scripts/build-dist.sh      # Linux/macOS: .deb/.rpm/.AppImage or .dmg
scripts\build-dist.ps1     # Windows: .msi/.exe
```

Bundles land in `target/release/bundle/`, with a copy of `THIRD_PARTY_NOTICES.md`.

## Tests and checks

The short version (details and the E2E suites: [AGENTS.md](AGENTS.md#commands)):

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cd frontend && pnpm test -- --run && pnpm lint
```

Some Rust tests run the `git` CLI, `gpg` (Linux and macOS) or `ssh-keygen`, `ssh-agent` and
`ssh-add`. Without one of them those tests are skipped with a `note: skipping …` line in the
output; on CI they fail instead.

Code under `#[cfg(windows)]` (in `crates/git-core`) only compiles for a Windows target. On Linux
or macOS, `scripts/check-windows.sh` runs clippy on it for `x86_64-pc-windows-gnu`; it needs
`rustup target add x86_64-pc-windows-gnu` and the Perl the normal build needs, nothing else (no
MinGW: a stub stands in for the C compiler, as nothing is linked). Its tests run only on CI's `windows-latest` job.

## Pull requests

- Every pull request that changes the app adds a changelog fragment in `changelog.d/` instead
  of editing `CHANGELOG.md` (see [changelog.d/README.md](changelog.d/README.md)).
- New dependencies must use a licence from the policy in [AGENTS.md](AGENTS.md#license-policy)
  and get a row in [docs/LICENSE_COMPLIANCE.md](docs/LICENSE_COMPLIANCE.md).
- User-facing text follows [docs/CONTENT_GUIDELINES.md](docs/CONTENT_GUIDELINES.md).
- Pull requests are squash-merged, and GitHub deletes the branch on merge. A large integration
  branch may land as a merge commit instead, when the owner decides so. After a squash merge
  the branch's own commits never reach `main`, so `git branch --merged` and
  `git fetch --prune` don't clean up your local copies; `scripts/prune-merged-branches.sh`
  lists them (merge commits included), and `--delete` removes them.

## Documentation

- The user guide lives in [docs/guide/](docs/guide/README.md), one Markdown page per topic. It
  is published to <https://rene-langer.github.io/browsitory/> with
  [Zensical](https://zensical.org/), which reads `mkdocs.yml`, by `.github/workflows/docs.yml`. Build it locally:

  ```bash
  python3 -m venv .venv
  .venv/bin/pip install --require-hashes -r docs/requirements.txt
  .venv/bin/zensical serve      # live preview
  .venv/bin/zensical build --strict && python3 scripts/check-docs-nav.py   # what CI checks
  ```

- The screenshots in `docs/guide/assets/` come from a script; see
  [e2e/screenshots/README.md](e2e/screenshots/README.md).
- [docs/README.md](docs/README.md) lists every document in `docs/`.
- Releases: [docs/RELEASING.md](docs/RELEASING.md).
