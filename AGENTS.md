# AGENTS.md

Guidance for coding agents (Claude Code, Codex and others) working in this repo. Claude Code
loads it through `CLAUDE.md`'s `@AGENTS.md` import.

## Project

Browsitory: a Git GUI. Rust backend (`git2`) shared across two frontends — a Tauri desktop app
and a VSCode extension — behind one `RepoClient` IPC interface. See
`docs/ARCHITECTURE.md` for the full design and `CHANGELOG.md` for what shipped when.
`docs/README.md` indexes every document; the user guide is `docs/guide/` (one page per topic,
published with Zensical, see "User guide site" below) and `CONTRIBUTING.md` is the human-facing
build guide.

## Commands

```bash
cargo build --workspace                          # build all Rust crates
cargo test --workspace                            # run all Rust tests
cargo clippy --workspace --all-targets -- -D warnings
scripts/check-windows.sh                          # clippy git-core's cfg(windows) code from
                                                   # Linux/macOS (needs only `rustup target add
                                                   # x86_64-pc-windows-gnu`; no MinGW, #196)
cargo fmt --all -- --check                        # format check (CI)
node ../../frontend/node_modules/@tauri-apps/cli/tauri.js dev  # run the desktop app (from
                                                   # crates/tauri-app, after `pnpm install` in
                                                   # frontend/): the Tauri CLI the lockfile pins
scripts/build-dist.sh                              # build standalone distributable (Linux/macOS)
scripts\build-dist.ps1                             # build standalone distributable (Windows)
```

Single Rust test: `cargo test -p git-core --test status` or
`cargo test -p git-core -- reports_an_untracked_file_as_unstaged_new`.

```bash
cd frontend
pnpm install
pnpm dev                                           # Vite dev server (used by `tauri dev`)
pnpm build
pnpm lint
pnpm test -- --run
```

```bash
cargo build -p vscode-sidecar                      # from repo root, before the extension tests
cd extension
pnpm install
pnpm test -- --run
pnpm run compile
```

`src/sidecarBridge.real.test.ts` spawns the real `target/debug/vscode-sidecar` and never builds
it: without the binary it is skipped with a note, and under `CI` it fails instead (#552).

### E2E: Tauri app (tauri-driver + WebdriverIO), from repo root

```bash
cargo install tauri-driver --locked --version \
  "$(sed -n 's/^ *TAURI_DRIVER_VERSION: //p' .github/workflows/ci.yml)"  # once: CI's pin (#1058)
cd frontend && VITE_E2E_REPO_PATH=/tmp/browsitory-e2e-repo pnpm build && cd ..
cargo build --workspace --features tauri-app/custom-protocol,tauri-app/forge-fixture-override
cd e2e && pnpm install && pnpm test               # spawns/reaps tauri-driver itself; needs a display
                                                   # (headless: dbus-run-session -- xvfb-run -a
                                                   # -s "-screen 0 1280x1024x24" pnpm test)
cd e2e && pnpm test:support                       # unit tests of e2e/support's helpers; no app build needed
```

### E2E: VSCode extension (@vscode/test-electron), from repo root

```bash
cargo build --workspace
cd frontend && pnpm run generate:release-notes && VITE_E2E_REPO_PATH=/tmp/browsitory-vscode-e2e-repo pnpm exec vite build --config vite.vscode.config.ts && cd ..
cd extension && pnpm install && pnpm run compile && cd ..
cd extension/e2e
pnpm install --ignore-workspace                    # extension/e2e isn't a member of
                                                    # extension/pnpm-workspace.yaml; its own
                                                    # pnpm-workspace.yaml stops pnpm walking up
                                                    # to extension/, --ignore-workspace too
pnpm test                                          # spawns the extension under vscode.ExtensionMode.Test; needs a display
                                                    # (headless: dbus-run-session -- xvfb-run -a
                                                    # -s "-screen 0 1280x1024x24" pnpm test)
```

Both suites (and the VSIX smoke test and `sidecarBridge.real.test.ts`) run with a throwaway
HOME, XDG dirs, git global config and GnuPG home and without your SSH agent
(`extension/e2e/src/support/isolatedHome.ts`, #1112): your own git config, keys and agents
never take part. Their fixtures live at fixed paths under `os.tmpdir()`, so each run first takes
a lock there (`browsitory-e2e.lock`, `browsitory-vscode-e2e.lock`, #1144) and a second run of
the same suite stops at once, naming the first. To run two VSCode suites at once, give each its
own `TMPDIR` and build its frontend with `VITE_E2E_REPO_PATH="$TMPDIR/browsitory-vscode-e2e-repo"`
(the Tauri suite likewise needs `VITE_E2E_REPO_PATH="$TMPDIR/browsitory-e2e-repo"` wherever
`TMPDIR` isn't `/tmp`); the Tauri suite's fixed driver ports (4444, 4445) allow one Tauri run
per machine, which it checks before it touches a fixture.

Give `xvfb-run` that screen size, as CI does: its default differs by distribution (Fedora's is
640x480, too small for the merge editor spec, #1046; Ubuntu's is 1280x1024 at 8 bits).

### User guide site (Zensical), from repo root

```bash
python3 -m venv .venv && .venv/bin/pip install --require-hashes -r docs/requirements.txt
python3 scripts/check-docs-nav.py                 # nav vs pages, absolute links, missing images
.venv/bin/zensical build --strict                 # links to missing pages or anchors
```

Both are what `.github/workflows/docs.yml` runs.

Zensical reads `mkdocs.yml` (`theme.variant: classic` keeps the Material look). The pages are
`docs/guide/*.md`, plain Markdown with relative links (also read on GitHub); a new page needs a
`nav` entry in `mkdocs.yml`. Edge cases go in collapsible `??? note "Details"` boxes
(`pymdownx.details`, #684), after the everyday steps; GitHub shows a box's indented body as a
code block, so the site is the reference rendering. Screenshots in `docs/guide/assets/` come from
`e2e/screenshots/capture.sh` (see `e2e/screenshots/README.md`); don't edit them by hand.

## Git hooks

One-time setup, per clone (linked worktrees share it):

```bash
ln -sf "$(git worktree list --porcelain | sed -n '1s/^worktree //p')/scripts/hooks/pre-push" \
  "$(git rev-parse --git-path hooks)/pre-push"
test -x "$(git rev-parse --git-path hooks)/pre-push" ||
  echo "pre-push hook link is broken: link it to a checkout's scripts/hooks/pre-push" >&2
```

This wires up `scripts/check-changelog.py` as a `pre-push` hook: blocks a push touching `crates/`,
`frontend/src/`, `e2e/` or `extension/` (its `e2e/` included) without a changelog entry (see
below). The hook diffs against
`origin/main` if your clone has it, else `main`; it never fetches, so `git fetch` now and then
keeps it accurate. Bypass once with `SKIP_CHANGELOG_CHECK=1 git push`. A diff that touches only dependency manifests/lockfiles
(`Cargo.toml`, `Cargo.lock`, `package.json`, `pnpm-lock.yaml`, `pnpm-workspace.yaml`,
`rust-toolchain.toml`) needs no entry. A `package.json` under `extension/` or `e2e/` counts as
one only while just its dependency fields change (`dependencies`, `devDependencies`,
`optionalDependencies`, `peerDependencies`, `packageManager`, `pnpm`); a change to any other
field, such as the extension's `contributes` block or `engines`, needs an entry (#1094).
`frontend/package.json` lies outside the watched `frontend/src/` and stays exempt. CI's `changelog` job runs the same check (the
`skip-changelog` PR label bypasses it).

All worktrees of a clone share one hooks folder, so the link always points into the main
checkout (the first `git worktree list` entry): a link into a linked worktree dangles once that
worktree is removed, and pushes then run no checks, without a warning (#1049). The command
assumes a normal clone, where that entry is a checkout; with a separate git dir, a submodule or
a bare main repository the `test` line warns, so link a checkout's script by hand. It works from
any worktree and replaces a dangling link. The hook checks the worktree you push from.

The same hook then runs `cargo fmt --all -- --check`, CI's format check, and blocks the push
when Rust code isn't formatted; run `cargo fmt --all` and commit. It needs rustfmt (rustup
installs it with the pinned toolchain, see "Dependency updates"; or the distro's `rustfmt`
package); without it the check is skipped with a note. Bypass once with `SKIP_FMT_CHECK=1 git push`. Agents without rustfmt must format by hand in
default rustfmt style: there is no `rustfmt.toml`, so a call's arguments, a method chain or an
array longer than 60 characters is split, not only lines over 100 columns.

## Changelog entries

Don't edit `CHANGELOG.md` in a pull request; add a fragment instead, so parallel PRs don't
conflict. One file per PR: `changelog.d/<issue>-<short-slug>.md` (lowest issue number if
several; without an issue, a descriptive slug alone). It holds exactly the section you would
have put at the top of `## [Unreleased]`: a `### Heading` line, an optional intro, then
`- Fixed:`/`Added:`/`Changed:` bullets with issue refs, wrapped at about 100 characters. No
`## [Unreleased]` header. Format and example: `changelog.d/README.md`. Before a release,
`scripts/fold-changelog.py` folds all fragments into `CHANGELOG.md` (see `docs/RELEASING.md`).

## Dependency updates

Renovate (`renovate.json`) opens dependency PRs before 6am on Mondays (Europe/Berlin), at most
three open at a time, labelled `maintainability`, and never automerges — merge by hand once CI
is green. Covered: the Cargo workspace, all five pnpm projects (`frontend/`, `extension/`,
`e2e/`, `extension/e2e/`, `extension/publish/`, each with its own lockfile), GitHub Actions
(`release.yml` and `renovate-notices.yml` pin them by commit SHA with a version comment, #1109),
`rust-toolchain.toml`, the VSCode release the extension E2E jobs run in (`ci.yml`'s
`BROWSITORY_E2E_VSCODE_VERSION`, #918), the Tauri E2E job's tauri-driver (`TAURI_DRIVER_VERSION`,
#1058), and the user guide site's Python tools
(`docs/requirements.in`, locked with hashes in `docs/requirements.txt` by Renovate's
`pip-compile` manager). Minor/patch updates
are grouped per ecosystem (Rust, JS, Python docs tools, GitHub Actions); Tauri crates and `@tauri-apps/*` packages share one group;
`tauri-apps/tauri-action` (pinned by commit in `release.yml`, #399) and tauri-driver (#1095) get
their own PRs. Majors and
`git2`/`libgit2-sys` wait for approval on the Dependency Dashboard issue (libgit2 bumps change
behaviour the tests and `docs/ARCHITECTURE.md` characterize). Security fixes skip the
schedule; lockfiles get a monthly maintenance PR. npm versions wait a day before Renovate proposes
them: pnpm 12 (pinned in all five `packageManager` fields) refuses to install, even with
`--frozen-lockfile`, anything published less than a day ago (`minimumReleaseAge`). It also
runs no dependency build script that the project's `pnpm-workspace.yaml` `allowBuilds` doesn't
list, and an unlisted one fails the install: a new dependency with a postinstall needs an
entry (`true`, or `false` when the script isn't needed; see `docs/ARCHITECTURE.md`).

`rust-toolchain.toml` pins the exact Rust version (with rustfmt and clippy) for local builds
and every CI and release job (#220): rustup installs it on the first cargo call, and the
workflows' "Install Rust" steps run `rustup toolchain install`, which reads it. So a new lint
shows up locally and on CI at the same time. Renovate proposes each new Rust release a week
after it ships (`minimumReleaseAge`, so a quick point release is skipped), in the "Rust
toolchain" group; fix the new lints in that PR.

The license policy and the CI `audit` and `licenses` jobs still apply to these PRs. The
`licenses` job checks every licence in the full Rust and npm trees, transitive and dev
included (`cargo deny check licenses` with `deny.toml`; `scripts/check-dependency-licenses.py`
for all five pnpm projects). If an update pulls in a licence outside the policy, it fails:
replace the dependency or ask the owner, then record the decision as an exception in
`deny.toml` or the script and in `docs/LICENSE_COMPLIANCE.md`, in the same PR. A stale
exception fails too; remove it. `scripts/check-license-compliance.py` (`audit` job) still
requires a `docs/LICENSE_COMPLIANCE.md` row for every *direct* dependency. Renovate also
updates the pinned `CARGO_DENY_VERSION` in `ci.yml`; cargo-deny is 0.x, so its minor bumps
wait for approval on the Dependency Dashboard like other 0.x dependencies. Advisories stay with `cargo audit`: when an
update fixes one, drop its ignore from `.cargo/audit.toml` in the same PR and close the
matching RUSTSEC issue.

Any change to the shipped Rust or npm trees also changes the generated
`THIRD_PARTY_NOTICES.md`: CI's `licenses` job fails until it is regenerated with
`python3 scripts/generate-third-party-notices.py` (needs cargo-about and `pnpm install` in
`frontend/` and `extension/`) and committed on the PR branch. On Renovate PRs a workflow does
this (`.github/workflows/renovate-notices.yml`, #325), but only when Renovate itself pushed
or opened the PR, not when someone else pushes to a Renovate branch. A read-only job
regenerates the file; a second job, which runs no package code, commits it to the Renovate
branch as `github-actions[bot]` and starts `ci.yml` on that branch with `workflow_dispatch`,
because a push made with `GITHUB_TOKEN` starts no workflow run. That run's checks show on the
PR. `renovate.json` lists the bot in `gitIgnoredAuthors`, so Renovate keeps rebasing the
branch. A rebase drops the bot's commit; the next `pull_request` run then regenerates once
more (one cycle per Renovate update, no loop). If that workflow fails, regenerate by hand as
above. Keep `ci.yml` working on `workflow_dispatch`: a job that reads pull request context
needs a fallback for it. A dispatched run has no labels, so `changelog` ignores
`skip-changelog` there (Renovate PRs don't need it).

## Privacy notice

`docs/guide/privacy.md` lists every connection the app makes and the data it keeps. CI's `audit`
job runs `scripts/check-privacy-hosts.py`, which fails when non-test code (or the updater
config) names a host missing from its allow-list or from that page: a new outbound host needs
both, and a removed one leaves both. It scans comments too: a host the app never contacts
(a docs link, an XML namespace) goes on its `NON_NETWORK_HOSTS`, and a URL built without a
literal host (`format!("https://{host}")`) on its `DYNAMIC_URLS`, each with the reason.

## Trust boundary and known limitations

A change that reads a new repository-controlled input (a config key, an attribute, a file in
`.git` or the work tree) naming a program, a host, an outside file or a credential updates
`docs/ARCHITECTURE.md`'s "Trust boundary" and `docs/guide/security.md` in the same PR. A new
known difference from git (something git does that Browsitory can't or deliberately doesn't)
adds a row to `docs/guide/limitations.md`; removing one removes its row.

## Versioning & releases

Semantic versioning; a `release/MAJOR.MINOR.PATCH` tag (no `v` prefix) triggers
`.github/workflows/release.yml`. Full process, extension publishing and owner setup:
`docs/RELEASING.md`. Two rules agents must not break:

- **Never re-tag a published version at a different commit.** The extension registries refuse
  to replace a published version; bump the version instead.
- Don't change `VSIX_PRE_RELEASE` in `release.yml` or release secrets/environments without the
  owner asking for it.

## License policy

Permissive dependencies only: MIT, Apache-2.0, ISC, BSD-2-Clause, BSD-3-Clause, MIT-0,
Unicode-3.0, Zlib, BlueOak-1.0.0, 0BSD and PSF-2.0 / Python-2.0. One deliberate exception,
`libgit2-sys` (vendored libgit2), plus per-package owner decisions for a few Rust crates and
dev-only npm packages; all are listed in `docs/LICENSE_COMPLIANCE.md`. Never add a licence or
an exception on your own: ask the owner. Before adding a dependency: verify its license
(`cargo info <crate>` / `npm info <package> license`) and add a row to
`docs/LICENSE_COMPLIANCE.md` in the same commit. CI's `licenses` job then checks the whole
tree it pulls in (`deny.toml`, `scripts/check-dependency-licenses.py`); keep their allow-lists
(and `about.toml`'s) in sync with this one. The shipped licence texts live in the generated
`THIRD_PARTY_NOTICES.md`; never edit it by hand (see `docs/LICENSE_COMPLIANCE.md`).

## Testing conventions

- `git-core`/`repo-service`: real temp-dir repos via `git2::Repository::init`/`TempDir`, never a
  mocked `Repository`.
- A Rust test that needs an external tool (the `git` CLI, `gpg`, `ssh-keygen`, Git for Windows'
  `sh.exe`) starts with `if !test_support::require_tool("git") { return; }` (or
  `test_support::require(what, found)`), never its own availability check: locally a missing
  tool skips with a note, under CI it fails (#1113). A new tool must be on every CI runner the
  test runs on.
- `frontend`: Vitest + Testing Library, mocking `RepoClient` (a real interface seam) — never
  `@tauri-apps/api` or `postMessage` directly.
- `tauri-app`: inline tests cover only its own DTO serialization; pass-through commands rely on
  `git-core`/`repo-service` coverage.
- `e2e/` (Tauri) and `extension/e2e/` (VSCode) are black-box, one flow per major feature area.
  Build steps are order-sensitive — see the "Commands" section above, not a paraphrase of it.
- Mutation testing: on a PR that changes `crates/git-core/src/` or `crates/repo-service/src/`,
  CI's `mutants` job posts a "Mutation testing" comment. Triage it before you report the work
  done: for each missed or timed-out mutant, add a test that fails on it, or say in the PR why
  it is equivalent or harmless. Mutants in `#[cfg(windows)]` files (such as
  `crates/git-core/src/worktree_guard/beneath_windows.rs`) are always missed on the Linux
  runner; ignore them. The job is informational, not a required check.
- CI skips unaffected work on pull requests (`ci.yml`'s `changes` job): the `rust` jobs when only
  files outside Rust's inputs change (`frontend/` but not `frontend/src/ipc/generated/`,
  `extension/`, `e2e/`, docs), and every build and test job when only docs change. The skipped
  jobs still report green. A test or build step that newly reads a file on one of those
  allowlists must take it off (see `docs/ARCHITECTURE.md`'s "Testing strategy").

Full rationale and the wire-format/DTO contract details: `docs/ARCHITECTURE.md`'s "Testing
strategy".

## Task workflow

Larger implementation work: a design spec in `docs/superpowers/specs/` and a plan in
`docs/superpowers/plans/`, both named `YYYY-MM-DD-<slug>[-design].md`, written and executed with
the `superpowers` plugin's `writing-plans`, `subagent-driven-development` / `executing-plans`
and `test-driven-development` skills. Those files are a record of past decisions, not current
truth: if one disagrees with the code, `AGENTS.md` or `docs/ARCHITECTURE.md`, the latter win.
`.claude/skills/browsitory-conventions` lists the Browsitory rules generic skills don't cover.

Tests and the code they test (#310), for every agent session, subagent or interactive: an agent
that writes both tends to make its tests pass rather than find bugs, so:

- Tests come first, in their own commit before the implementation commit. A plan specifies
  them in advance, expected results included. The commit message or PR quotes the red run's
  actual output (the command and its failure); a red run that couldn't start (a tool missing,
  a build error) is not red.
- Never make a test pass by weakening it: no changed expected value, removed or loosened
  assertion, or skipped test. When the code (libgit2 or otherwise) behaves differently than a
  planned test expects, stop and report it to whoever started you (the orchestrator, or the
  owner in an interactive session); the owner decides whether the test or the plan changes.
  Plans don't offer "if it does X instead, assert X".
- A deliberate change to an existing test's expectations goes in its own commit, its message
  starting with `Test change:`, and the PR body says why.
- CI's `removed-assertions` job comments on a PR that removes or rewrites assertion lines in
  test files (`scripts/report-removed-assertions.py`). It is informational, not a required
  check: for each listed line, say in the PR whether it is a deliberate change or a moved test.
  Review agents check the test-first commit order and this comment, as they do the mutants one.

Findings outside the task: a bug, gap or other problem you notice while working on something
else and don't fix in the same change must become a GitHub issue (`gh issue create`). Check for
an existing issue first (`gh issue list --search ...`) and comment there instead of filing a
duplicate. The issue states what you found, where (`path:line`), how to reproduce it if known,
and which task surfaced it. Mention the issue number in your final report.
