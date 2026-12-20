# License compliance

Browsitory is MIT-licensed. The allowed licences are MIT, Apache-2.0, ISC, BSD-2-Clause,
BSD-3-Clause, MIT-0, Unicode-3.0, Zlib, BlueOak-1.0.0, 0BSD and PSF-2.0 / Python-2.0.
Anything else needs a recorded owner decision: the libgit2 exception and the per-package
exceptions below.

The tables below list the direct dependencies, verified with `cargo info <crate>` (Rust) and
`npm info <package> license` (JS) on 2026-08-12, against `crates/*/Cargo.toml`,
`frontend/package.json`, `extension/package.json`, `e2e/package.json`,
`extension/e2e/package.json` and `extension/publish/package.json`; dependencies added later
carry their own verification date in the Notes column. CI checks the full transitive trees automatically (see "Automated checks").

## Rust (`cargo info <crate>`)

| Crate | License | Notes |
|---|---|---|
| git2 | MIT OR Apache-2.0 (binding); vendored libgit2 is GPL-2.0-with-linking-exception | Deliberate exception — see below. Direct dep of `git-core`; dev-dependency of `tauri-app`. |
| libgit2-sys 0.18.8+1.9.7 | MIT OR Apache-2.0 (binding); vendored libgit2 as for `git2` | The crate `git2` already builds on, under the same deliberate exception (see below and "Rust exceptions"); no new crate or licence. Direct dep of `git-core` for one call git2 doesn't wrap fully: `git_worktree_add` with checkout options, so worktree add can check its files out after the state lock is released (#198). Source: [crates.io](https://crates.io/crates/libgit2-sys/0.18.8+1.9.7); verified with `cargo info libgit2-sys@0.18.8+1.9.7` on 2026-11-29. |
| libssh2-sys 0.3.4 | MIT OR Apache-2.0 (binding); vendored libssh2 is BSD-3-Clause | Already in the tree through `libgit2-sys` (its `ssh` feature); no new crate. Direct dep of `git-core` only for its `openssl-on-win32` and `vendored-openssl` features (#1520), which libgit2-sys doesn't forward: libssh2 is then built against OpenSSL on Windows too, not Windows CNG, so the built-in SSH reads Ed25519, ECDSA and OpenSSH-format keys there. That links OpenSSL (`openssl-sys` 0.9.118, MIT; `openssl-src` 300.6.1+3.6.3, MIT OR Apache-2.0 for the crate, Apache-2.0 for OpenSSL 3) into the Windows builds as well, the same crates Linux and macOS already link; no new licence, so `deny.toml` and `about.toml` stay unchanged. Owner decision 2026-12-20 (#1520). Build-time on Windows: a native Perl and NASM (see `CONTRIBUTING.md`). Source: [crates.io](https://crates.io/crates/libssh2-sys/0.3.4); verified with `cargo info libssh2-sys@0.3.4` and `cargo info openssl-src@300.6.1+3.6.3` on 2026-12-20. |
| keyring 4.1.6 | MIT OR Apache-2.0 | `repo-service` — cross-platform operating-system credential storage. Source: [crates.io](https://crates.io/crates/keyring/4.1.6); verified with `cargo info keyring@4.1.6` on 2026-08-15. |
| reqwest 0.13.5 | MIT OR Apache-2.0 | `repo-service` — blocking HTTP client (`default-features = false`, `["blocking", "rustls-no-provider", "json"]`) for the GitHub/Bitbucket pull-request adapters; blocking to match the synchronous per-repo worker thread, no tokio runtime elsewhere in this codebase. TLS via rustls with the aws-lc-rs provider (see the `rustls` row); certificates checked against the operating system's store through `rustls-platform-verifier` 0.7.1 (MIT OR Apache-2.0, already a transitive dependency). Source: [crates.io](https://crates.io/crates/reqwest/0.13.5); verified with `cargo info reqwest@0.13.5` on 2026-11-02. |
| rustls 0.23.48 | Apache-2.0 OR ISC OR MIT | `repo-service` — direct dependency (`default-features = false`, `["aws_lc_rs", "std"]`) only to install the aws-lc-rs provider as rustls's process-default crypto provider, first thing in both hosts' `main` (#1311): it offers the hybrid post-quantum key exchange X25519MLKEM768 first, which ring can't. Already in the tree through reqwest and Tauri's updater; the `aws_lc_rs` feature adds the crates in the next row. ring stays in the desktop app's tree: Tauri's updater plugin enables rustls' `ring` feature for its fallback (it installs ring only when no provider is installed). Source: [crates.io](https://crates.io/crates/rustls/0.23.48); verified with `cargo info rustls@0.23.48` on 2026-12-09. |
| aws-lc-rs 1.19.0, aws-lc-sys 0.47.0 | ISC AND (Apache-2.0 OR ISC); aws-lc-sys: ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | Through rustls' `aws_lc_rs` feature (above); ship in the desktop app and the sidecar. aws-lc-sys vendors and builds AWS-LC, a C library (BoringSSL and OpenSSL descendant): `THIRD_PARTY_NOTICES.md` carries its whole licence file through `scripts/notices/native-libraries.md`, and the generator checks that file names the locked aws-lc-sys version. Owner decision 2026-12-09 (#1311): move to aws-lc-rs for post-quantum key exchange, accepting a licence exception for its OpenSSL-derived code if needed. None is needed: AWS-LC's licence file now puts the OpenSSL-derived code under Apache-2.0, and every licence in both expressions is on the policy, so `deny.toml` and `about.toml` stay unchanged (if a later version names the OpenSSL licence again, `cargo deny` fails and the exception is the owner's recorded choice). Build-time only: `cmake` 0.1.58 (MIT OR Apache-2.0) and `fs_extra` 1.3.0 (MIT); the build uses the C compiler, not CMake, on our targets, and prebuilt NASM objects on Windows x86_64. Source: [crates.io](https://crates.io/crates/aws-lc-sys/0.47.0); verified with `cargo info aws-lc-rs@1.19.0`, `cargo info aws-lc-sys@0.47.0` and `cargo deny check licenses` on 2026-12-09. |
| notify 9.0.0 | CC0-1.0 | `repo-service` — watches each open repository's work tree and git folder for changes made outside the app (#756) over the operating system's API (inotify, FSEvents, ReadDirectoryChangesW). Per-crate owner exception, see "Rust exceptions". Its dependencies are within the policy except `xxhash-rust` 0.8.21 (BSL-1.0, new in notify 9; its own per-crate owner exception, see "Rust exceptions"): `notify-types` 2.3.1 (MIT OR Apache-2.0), `inotify` 0.11.5 and `inotify-sys` 0.1.8 (ISC), `mio` 1.2.5 (MIT), `objc2-core-services` 0.3.2 (Zlib OR Apache-2.0 OR MIT), `kqueue`/`kqueue-sys` (MIT, BSD targets only, not shipped); `walkdir`, `log`, `libc`, `bitflags` and `objc2-core-foundation` were already in the tree. No debouncer crate: repo-service debounces itself. Source: [crates.io](https://crates.io/crates/notify/9.0.0); verified with `cargo metadata` on 2026-11-11 (8.2.2) and 2026-12-11 (9.0.0). |
| fontdb 0.24.0 | MIT | `repo-service` — lists the installed font families for the code font suggestions in Preferences (#858), reading the system's font folders (on Linux the ones fontconfig's configuration names); pure Rust, no network. Its dependencies are within the policy: `fontconfig-parser` 0.5.8 (MIT), `roxmltree` 0.20.0 (MIT OR Apache-2.0), `memmap2` 0.9.12 (MIT OR Apache-2.0), `slotmap` 1.1.1 (Zlib, see "Zlib"); `log`, `libc` and `tinyvec` were already in the tree. Source: [crates.io](https://crates.io/crates/fontdb/0.24.0); verified with `cargo info` for each crate and `cargo tree -p repo-service` on 2026-11-12. |
| tokio 1.54.1 | MIT | `tauri-app` — the `process` feature, to wait for an external merge tool's exit on the async runtime instead of on a blocking-pool thread (#224); `rt-multi-thread` for the tests' own runtime. Already in the tree as the async runtime Tauri runs; the `process` feature adds `signal-hook-registry` (MIT OR Apache-2.0), also already in the tree. Source: [crates.io](https://crates.io/crates/tokio/1.54.1); verified with `cargo info tokio@1.54.1` on 2026-11-29. |
| thiserror | MIT OR Apache-2.0 | `git-core`; also `config` |
| libc 0.2.189 | MIT OR Apache-2.0 | `git-core`, unix targets only — `openat` with `O_DIRECTORY`/`O_NOFOLLOW`/`O_NONBLOCK`/`O_CLOEXEC`/`O_CREAT`/`O_EXCL`, `fstatat`/`fstat` (`AT_SYMLINK_NOFOLLOW`, `S_IF*`), `unlinkat` (`AT_REMOVEDIR`), `mkdirat`, `symlinkat`, `readlinkat` and `fchmod` (and their `errno` values) for `worktree_guard`'s work-tree walker (`worktree_guard/beneath_unix.rs`), which reads, writes and deletes work-tree files one component at a time through held folder descriptors, without following a symlink or hanging on a FIFO (and `mkfifo` in tests); `setsid` (hooks and signing programs start in a new session, `process.rs`) and `killpg` (timeout/cancel kill their process group). Already a transitive dependency. Source: [crates.io](https://crates.io/crates/libc/0.2.189); verified with `cargo info libc@0.2.189` on 2026-10-28. |
| unicode-normalization 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | `git-core` — NFD before case folding in `worktree_guard::fold_name`, so names equal after Unicode normalization (é as one or two code points) collide as on APFS/HFS+ (#166). The Unicode-3.0 part covers its Unicode Character Database tables. Pulls `tinyvec` (Zlib OR Apache-2.0 OR MIT), already a transitive dependency. Source: [crates.io](https://crates.io/crates/unicode-normalization/0.1.26); verified with `cargo info unicode-normalization@0.1.26` on 2026-10-31. |
| sha2 0.11.1 | MIT OR Apache-2.0 | `git-core` — SHA-256 of a work-tree file under the Git LFS filter, compared with its stored pointer's `oid`, so a file whose content matches it isn't listed as changed (#1087). Already in the tree through `secret-service` (Linux keyring), with `digest`, `block-buffer`, `crypto-common`, `hybrid-array`, `typenum` and `cpufeatures`. Source: [crates.io](https://crates.io/crates/sha2/0.11.1); verified with `cargo info sha2@0.11.1` on 2026-11-24. |
| tar 0.4.46 | MIT OR Apache-2.0 | `git-core` — writes the `.tar.gz` of **Export as archive…** (#1303), entry by entry to a file (`default-features = false`: no `xattr`). Already in the tree through `tauri-plugin-updater` (Linux, macOS), with `filetime`. Source: [crates.io](https://crates.io/crates/tar/0.4.46); verified with `cargo info tar@0.4.46` and `cargo deny check licenses` on 2026-12-04. |
| flate2 1.1.11 | MIT OR Apache-2.0 | `git-core` — the gzip layer of **Export as archive…**'s `.tar.gz` and the deflate of its `.zip` (#1303), with its default pure-Rust `miniz_oxide` backend. Already in the tree through `png` and `tauri-plugin-updater`, with `miniz_oxide` (MIT OR Zlib OR Apache-2.0), `adler2`, `simd-adler32` and `crc32fast`. Source: [crates.io](https://crates.io/crates/flate2/1.1.11); verified with `cargo info flate2@1.1.11` on 2026-12-04. |
| zip 9.4.1 | MIT | `git-core` — writes the `.zip` of **Export as archive…** (#1303) (`default-features = false`, `["deflate-flate2"]`: deflate only, no encryption or other codecs). Already in the tree through `tauri-plugin-updater` on Windows; also a dev-dependency of `repo-service` and `vscode-sidecar` (their tests read an export back); now shipped on every platform, with `typed-path` 0.13.0 (MIT OR Apache-2.0) and, on macOS, `nix` 0.31.3 (MIT); `indexmap`, `memchr`, `crc32fast` and `getrandom` were already in the tree. Source: [crates.io](https://crates.io/crates/zip/9.4.1); verified with `cargo info zip@9.4.1`, `cargo tree -p git-core` and `cargo deny check licenses` on 2026-12-04. |
| url | MIT OR Apache-2.0 | `git-core` and `repo-service` — structurally parses HTTP(S) remote URLs so embedded credentials are rejected and credential keychain keys normalize the default port without fragile string matching. |
| tempfile | MIT OR Apache-2.0 | dev-dependency of `tauri-app`, `repo-service` and `vscode-sidecar`; dependency of the test-only `test-support` (its `sshd` fixture); runtime dependency of `config` (atomic config-file writes) and `git-core` (signature temp files for the signer programs) |
| ctor 1.0.13 | Apache-2.0 OR MIT | `test-support` (dev-only crate; dev-dependency of `git-core`, `repo-service`, `vscode-sidecar`, `tauri-app`) — runs the hermetic-git test guard before `main`, so env vars are set before the test harness starts threads (#111). Never linked into the app or the sidecar. Already a transitive dependency. Source: [crates.io](https://crates.io/crates/ctor/1.0.13); verified with `cargo info ctor@1.0.13` on 2026-11-02 (pulls in `link-section` and `linktime-proc-macro`, both Apache-2.0 OR MIT). |
| ts-rs 12.0.1 | MIT | Test-only (#306). Dev-dependency of `tauri-app` and `vscode-sidecar`, dependency of the dev-only `test-support`, and an optional dependency of `git-core` and `repo-service` behind their `ts` feature, which only those dev-dependencies enable. Generates TypeScript types from the wire DTOs so the frontend type check catches drift. Never linked into the app or the sidecar. Pulls in `ts-rs-macros` 12.0.1 (MIT) and `termcolor` 1.4.1 (Unlicense OR MIT, used as MIT); the rest (`thiserror`, `syn`, `quote`, `proc-macro2`) is already in the tree. Chosen over specta, whose 2.0 line is still a release candidate (2.0.0-rc.27) and splits serde support into separate crates. Source: [crates.io](https://crates.io/crates/ts-rs/12.0.1); verified with `cargo info ts-rs@12.0.1` and `cargo deny check licenses` on 2026-11-03. |
| tauri | Apache-2.0 OR MIT | `tauri-app` |
| tauri-build | Apache-2.0 OR MIT | build-dependency of `tauri-app` |
| tauri-plugin-dialog | Apache-2.0 OR MIT | `tauri-app` — native folder-picker dialog |
| tauri-plugin-opener 2.5.4 | Apache-2.0 OR MIT | `tauri-app` — opens a pull request's provider URL in the user's default external browser instead of navigating the app's own webview away. Source: [crates.io](https://crates.io/crates/tauri-plugin-opener/2.5.4); verified with `cargo info tauri-plugin-opener` on 2026-08-17. |
| serde | MIT OR Apache-2.0 | `tauri-app`, `repo-service` and `git-core`; also `config` |
| serde_json | MIT OR Apache-2.0 | `tauri-app`, `repo-service` and `git-core` |
| directories | MIT OR Apache-2.0 | `config` |
| toml | MIT OR Apache-2.0 | `config` |
| tauri-plugin-updater 2 | Apache-2.0 OR MIT | `tauri-app` — checks/downloads app updates for `UpdateBanner`. Source: [crates.io](https://crates.io/crates/tauri-plugin-updater); verified with `cargo info tauri-plugin-updater` on 2026-08-26. |
| tauri-plugin-process 2 | Apache-2.0 OR MIT | `tauri-app` — restarts the app to apply a downloaded update. Source: [crates.io](https://crates.io/crates/tauri-plugin-process); verified with `cargo info tauri-plugin-process` on 2026-08-26. |
| tauri-plugin-single-instance 2 | Apache-2.0 OR MIT | `tauri-app` — a second launch shows the running app's window instead of starting a second process (#1136); pulls in no crate the tree didn't have (zbus on Linux already came with it). Source: [crates.io](https://crates.io/crates/tauri-plugin-single-instance/2.5.5); verified with `cargo info tauri-plugin-single-instance@2` on 2026-11-27. |
| webkit2gtk 2.0.2 | MIT | `tauri-app`, Linux only — turns on spell checking for the window's web context with the locale's languages (#1291), which Tauri and wry don't expose. Already in the tree through wry (the same 2.0.2, Tauri's own `v2_40` feature), so it adds no crate and leaves the shipped tree and `THIRD_PARTY_NOTICES.md` as they were. Owner-approved in #1291. Source: [crates.io](https://crates.io/crates/webkit2gtk/2.0.2); verified with `cargo info webkit2gtk@2.0.2` on 2026-12-02. |
| log 0.4 | MIT OR Apache-2.0 | `tauri-app`, `repo-service`, `git-core` — logging facade: the backend's warnings, the start line and the panic hook (#1491), which the desktop app's log plugin writes to its file and the VSCode sidecar's logger to stderr. Already in the tree, so the shipped tree and `THIRD_PARTY_NOTICES.md` stay as they were. Source: [crates.io](https://crates.io/crates/log); verified with `cargo info log` on 2026-08-28 and 2026-12-19 (0.4.35). |
| tauri-plugin-log 2 | Apache-2.0 OR MIT | `tauri-app` — rotated file logging (OS log dir) for failure diagnosis, backing `frontend`'s `@tauri-apps/plugin-log`. Source: [crates.io](https://crates.io/crates/tauri-plugin-log); verified with `cargo info tauri-plugin-log` on 2026-08-28. |

## JavaScript (`npm info <package> license`)

| Package | License | Notes |
|---|---|---|
| react | MIT | |
| react-dom | MIT | |
| lucide-react | ISC | Icon set adopted in Phase 5 for stage/unstage, merge-conflict, branch, stash, tag, worktree, submodule, PR-status, and theme-toggle iconography. |
| @tauri-apps/api | Apache-2.0 OR MIT | |
| vite | MIT | dev only |
| typescript | Apache-2.0 | dev only; shared by the frontend and VSCode extension packages. |
| vitest | MIT | dev only; shared by the frontend and VSCode extension packages. |
| @testing-library/react | MIT | dev only |
| @testing-library/jest-dom | MIT | dev only |
| jsdom | MIT | dev only |
| @tauri-apps/cli | Apache-2.0 OR MIT | dev only |
| eslint | MIT | dev only |
| @eslint/js | MIT | dev only |
| eslint-plugin-react-hooks | MIT | dev only |
| eslint-plugin-react-refresh | MIT | dev only |
| eslint-plugin-jsx-a11y 6.10.2 | MIT | dev only; accessibility lint (#1458). Pulls in `axe-core` (MPL-2.0) and, through `language-tags`, `language-subtag-registry` (CC0-1.0), both under "JavaScript dev-tree exceptions". Source: `npm info eslint-plugin-jsx-a11y@6.10.2 license`, verified 2026-12-19. |
| axe-core 4.14.1 | MPL-2.0 | dev only; the accessibility checks in Vitest (`src/test/axe.ts`, #1458). A licence outside the allowed list: owner exception for dev/test use only, never shipped (see "JavaScript dev-tree exceptions"). Source: `npm info axe-core@4.14.1 license`, verified 2026-12-19. |
| typescript-eslint | MIT | dev only |
| globals | MIT | dev only |
| @vitejs/plugin-react | MIT | dev only |
| @types/node | MIT | dev only; shared by the frontend and VSCode extension packages. |
| @types/react | MIT | dev only |
| @types/react-dom | MIT | dev only |
| @tauri-apps/plugin-process | MIT OR Apache-2.0 | frontend half of `tauri-plugin-process`, used by `UpdateBanner`. Source: `npm info @tauri-apps/plugin-process license`, verified 2026-08-26. |
| @tauri-apps/plugin-updater | MIT OR Apache-2.0 | frontend half of `tauri-plugin-updater`, used by `UpdateBanner`. Source: `npm info @tauri-apps/plugin-updater license`, verified 2026-08-26. |
| @tauri-apps/plugin-log | MIT OR Apache-2.0 | frontend half of `tauri-plugin-log`; `tauriRepoClient.ts` and `main.tsx` log IPC/uncaught failures into the same rotated file as the Rust backend. Source: `npm info @tauri-apps/plugin-log license`, verified 2026-08-28. |
| shiki 4.5.0 | MIT | `frontend` — syntax highlighting in diffs, with its CSS-variables theme. Languages load on demand. Since #843 it tokenizes in a Web Worker with its Oniguruma WebAssembly engine (`shiki/engine/oniguruma` and `shiki/wasm`, the two rows below), which needs `'wasm-unsafe-eval'` in the webview CSPs. Source: [npm](https://www.npmjs.com/package/shiki/v/4.5.0); verified with `npm info shiki@4.5.0 license` on 2026-10-16. |
| @shikijs/engine-oniguruma 4.6.0 (through `shiki`) | MIT | `frontend`, not a direct dependency: `shiki/engine/oniguruma` and `shiki/wasm` re-export it. Its `wasm-inlined` module carries the Oniguruma WebAssembly binary (gzip, base64) and ships in both builds, in the highlight worker and in the page fallback. Source: [npm](https://www.npmjs.com/package/@shikijs/engine-oniguruma/v/4.6.0); verified with `npm info @shikijs/engine-oniguruma@4.6.0 license` on 2026-11-12. Already in `THIRD_PARTY_NOTICES.md` through the npm tree. |
| onig.wasm: vscode-oniguruma 1.7.0 with Oniguruma 6.9.5_rev1 | MIT (vscode-oniguruma, Microsoft) and BSD-2-Clause (Oniguruma, K.Kosako) | `frontend`, embedded in `@shikijs/engine-oniguruma` (#843). The binary is byte-identical to `release/onig.wasm` of `vscode-oniguruma` 1.7.0 (the version `@shikijs/engine-oniguruma` 4.6.0 builds from), which compiles Oniguruma 6.9.5_rev1 (its `NOTICES.txt`). No npm package of either is installed, so the generator can't find their licences: both texts are kept in `scripts/notices/native-libraries.md` (section "Oniguruma (WebAssembly)") and so ship in `THIRD_PARTY_NOTICES.md`; BSD-2-Clause asks for the notice in binary redistributions. Both licences are on the allowed list. Source: [npm](https://www.npmjs.com/package/vscode-oniguruma/v/1.7.0) and <https://github.com/kkos/oniguruma/tree/v6.9.5_rev1>; verified 2026-11-12. |
| tm-grammars 1.32.22 | MIT | `frontend`, dev only, pinned exactly. The TextMate grammar collection Shiki's `@shikijs/langs` is built from; `scripts/generate-third-party-notices.py` reads its per-grammar metadata and `NOTICE` to list the shipped grammars' upstream licences. Nothing of it is bundled. Keep it on the release `@shikijs/langs` was built from: the generator fails when a shipped grammar differs between the two. No dependencies. Source: [npm](https://www.npmjs.com/package/tm-grammars/v/1.32.22); verified with `npm info tm-grammars@1.32.22 license` on 2026-11-04. |

## JavaScript, `extension/` (`npm info <package> license`)

`extension/` is a separate pnpm package. Its dependencies are development tooling and VSCode
extension-host typings; none are loaded by the packaged extension itself.

| Package | License | Notes |
|---|---|---|
| @types/node | MIT | dev only; same package as the frontend row above. |
| @types/vscode 1.134.0 | MIT | dev only; VSCode extension-host API types. |
| @vscode/vsce 4.1.0 | MIT | dev only; packages target-specific VSIX artifacts, and `release.yml` runs it to publish them to the Visual Studio Marketplace. Source: `npm info @vscode/vsce@4.1.0 license`, verified 2026-11-07. |
| typescript | Apache-2.0 | dev only; same package as the frontend row above. |
| vitest | MIT | dev only; same package as the frontend row above. |

## Build-only CI tools (not dependencies)

These tools run only inside a GitHub Actions job. They are not declared in any `package.json`
or `Cargo.toml`, are not linked into anything, and are not shipped. Running a tool places no
licence obligation on Browsitory, so they may be under a licence outside the allowed list.
Each tool is pinned to an exact version where it runs. GitHub Actions in `ci.yml` and
`docs.yml` are pinned to a major tag like `v2` instead, and Renovate updates them.
`renovate-notices.yml`, which can push to Renovate branches, and `release.yml`, which holds the
release's credentials (#1109), pin their actions to a full commit SHA with the version in a
comment; Renovate updates both. A GitHub Action is listed here only when its
licence is outside the policy.

| Tool | License | Notes |
|---|---|---|
| cargo-deny | MIT OR Apache-2.0 | `ci.yml`'s `licenses` job installs it with `taiki-e/install-action` and runs `cargo deny check licenses`. The exact version is pinned in that job's `CARGO_DENY_VERSION` (Renovate updates it). Licence verified with `cargo info cargo-deny@0.20.2` on 2026-11-03; re-check it when a Renovate PR bumps the version. |
| cargo-about | MIT OR Apache-2.0 | `ci.yml`'s `licenses` job installs it with `taiki-e/install-action` and `scripts/generate-third-party-notices.py --check` runs `cargo about generate --format json` (configuration: `about.toml`) to collect the licence texts of the shipped Rust crates for `THIRD_PARTY_NOTICES.md`. Only its output, licence texts copied from the crates, ships. The exact version is pinned in that job's `CARGO_ABOUT_VERSION` (Renovate updates it). Owner approved it as a build-only tool on 2026-11-04 (#301). Licence verified with `cargo info cargo-about@0.9.3` on 2026-11-04; re-check it when a Renovate PR bumps the version. |
| cargo-mutants | MIT | `ci.yml`'s `mutants` job (pull requests and dispatched runs only, informational) installs it with `taiki-e/install-action` and runs `cargo mutants` on the changed code. The exact version is pinned in that job's `MUTANTS_VERSION` (Renovate updates it). Licence verified with `cargo info cargo-mutants@27.1.0` on 2026-11-03; re-check it when a Renovate PR bumps the version. |
| Swatinem/rust-cache v2 | LGPL-3.0 | A GitHub Action. `ci.yml`'s cargo jobs run it to cache `~/.cargo` and the dependency build output in `target/` (#308). LGPL-3.0 is weak copyleft: it only covers changes to the action itself, which we neither make nor distribute, and it runs on the CI runner only, so nothing of it is built into or shipped with Browsitory. The owner accepted it as a build-only tool (2026-11-03). Never add it as a dependency. Pinned to the `v2` major tag in `ci.yml` and by commit SHA in `release.yml` (Renovate updates both). Source: the repository's `LICENSE` and `package.json` (`"license": "LGPL-3.0"`), checked for v2.9.3 on 2026-11-03. |

## JavaScript, `e2e/` (`npm info <package> license`)

`e2e/` is a separate pnpm package from `frontend/`; its dependencies aren't shipped in the app
and are dev-only test tooling, but are recorded here for completeness.

| Package | License | Notes |
|---|---|---|
| webdriverio | MIT | |
| @wdio/cli | MIT | |
| @wdio/globals | MIT | |
| @wdio/local-runner | MIT | |
| @wdio/mocha-framework | MIT | |
| @wdio/spec-reporter | MIT | |
| @wdio/types | MIT | |
| tsx | MIT | |
| typescript | Apache-2.0 | same package as `frontend/`'s row above |
| @types/node | MIT | same package as `frontend/`'s row above |
| @types/mocha | MIT | |
| axe-core | MPL-2.0 | the accessibility spec (`support/axe.ts`, #1458) injects it into the app's webview; owner exception, see "JavaScript dev-tree exceptions" |

## JavaScript, `extension/e2e/` (`npm info <package> license`)

`extension/e2e/` is a separate pnpm package from `extension/`, a standalone Electron E2E
harness (`@vscode/test-electron` + Mocha) that launches a real VSCode Extension Development Host
against the unpacked, dev-mode extension (`vscode.ExtensionMode.Test`), never a packaged
`.vsix`; none of its dependencies are shipped in the extension itself. The
webview panel is driven over a raw Chrome DevTools Protocol connection hand-rolled in
`support/webviewPage.ts` on Node's built-in `WebSocket`/`fetch` globals — no browser-automation
library is involved, so this table has no dependency row for one.

| Package | License | Notes |
|---|---|---|
| @types/mocha 10.0.10 | MIT | dev only; same package as `e2e/`'s row above. |
| @types/node 24.13.3 | MIT | dev only; same package as the frontend row above. |
| @types/vscode 1.134.0 | MIT | dev only; VSCode extension-host API types, for typechecking the `vscode.commands`/`vscode.workspace` calls in `specs/first-flow.spec.ts`. Same package already verified for `extension/`'s own row above — not re-verified here. |
| @vscode/test-electron 2.5.2 | MIT | dev only; downloads/launches a real VSCode Extension Development Host for the harness. Source: `npm info @vscode/test-electron@2.5.2 license`, verified 2026-09-01. |
| mocha 11.8.0 | MIT | dev only; test runner loaded by `suite/index.ts`. |
| typescript 6.0.3 | Apache-2.0 | dev only; same package as the frontend row above. |
| axe-core 4.14.1 | MPL-2.0 | dev only; the accessibility spec (`support/axe.ts`, #1458) injects it into the webview over CDP. Owner exception, see "JavaScript dev-tree exceptions". |

## JavaScript, `extension/publish/` (`npm info <package> license`)

`extension/publish/` is a separate pnpm package, not part of `extension/`'s tree: it only locks
the publishing tool that `release.yml`'s `publish-vsix-open-vsx` and `dry-run-open-vsx` jobs run
(`pnpm --dir extension/publish exec ovsx`, #1110). Nothing of it is built into, linked into or
shipped with the app or the VSIX. Until #1110 the jobs ran `npx --yes ovsx@1.3.0`, which
resolved ovsx's dependencies anew on every run, next to `OVSX_PAT`; the lockfile now fixes the
whole tree with integrity hashes, and Renovate and the `licenses` job cover it.

| Package | License | Notes |
|---|---|---|
| ovsx | EPL-2.0 | dev only; a build-time CI tool, in the dev-tree exceptions below. Listed from 2026-11-02 under "Build-only CI tools" while the jobs ran it through `npx`; as a locked dev dependency of this package it is a dev-tree exception. Owner decision 2026-11-25 (#1110). EPL-2.0 is weak copyleft: it only covers changes to ovsx itself, which we neither make nor distribute. Never add it to `extension/` or any shipped tree. Its dependencies include `@vscode/vsce` (and through it `@vscode/vsce-sign` and the secretlint packages), covered by the exceptions below like `extension/`'s. Source: `npm info ovsx@1.3.0 license`, verified 2026-11-02 and 2026-11-25. |

## Python, user guide site (`docs/requirements.txt`)

Build-only. `.github/workflows/docs.yml` installs these into a throwaway virtual environment on
the CI runner to build the user guide site from `docs/guide/` (`mkdocs.yml`) and publishes only
the generated HTML. Nothing of them ships in the desktop app or the VSCode extension. The one
direct dependency, Zensical, is named without a version in `docs/requirements.in`.
`docs/requirements.txt`, generated from it with `pip-compile --generate-hashes`, pins every
package, direct and transitive, to an exact version with hashes; Renovate updates it. Owner
approved MkDocs with the Material theme as a build-only docs tool on 2026-11-04 (#320), and its
successor Zensical, from the same team, on 2026-11-07 (#340). Licences read from each package's
metadata (`License-Expression`, else `License` and the classifiers) with `importlib.metadata`
on 2026-11-07; re-check them when a Renovate PR adds a package or changes one's licence.

| Package | License | Notes |
|---|---|---|
| zensical 0.1.0 | MIT | Direct. The site generator; reads `mkdocs.yml`. Ships a compiled Rust extension (`zensical.abi3.so`), whose crates are listed below. |
| zensical-ui 0.0.41 | MIT | Through `zensical`. The theme (templates, CSS, JavaScript, icons); `theme.variant: classic` keeps the Material for MkDocs look. |
| pathspec 1.1.1 | MPL-2.0 | Through `zensical`. MPL-2.0 is file-level copyleft: it only covers changes to pathspec itself, which we neither make nor distribute, and it runs on the CI runner only. Owner decision 2026-11-04, #320: accepted as a build-only exception. |
| click, markdown, markupsafe, jinja2 | BSD-3-Clause | Transitive. jinja2 declares it only through the "BSD License" classifier; its licence file is BSD-3-Clause. |
| pygments | BSD-2-Clause | Transitive. |
| pymdown-extensions, pyyaml, tomli | MIT | Transitive. |

### Published site assets

The site on GitHub Pages holds our own text plus zensical-ui's CSS, JavaScript and icons, as
generated by `zensical build` (zensical-ui 0.0.41). Checked on 2026-11-07 against the built
`site/` and zensical-ui's `assets/javascripts/LICENSE`; re-check when Renovate updates
zensical-ui.

| Asset | License | Notes |
|---|---|---|
| Inlined icons (all pages) | Apache-2.0 | Pictogrammers' Material Design Icons (Pictogrammers Free License, icons Apache-2.0), including the repository link's icon: `mkdocs.yml` sets `theme.icon.repo: material/git` because the default is Font Awesome's `brands/git-alt` (CC-BY-4.0) (#423). |
| Icons embedded in the theme CSS | Apache-2.0, MIT | Material Design Icons and GitHub Octicons (MIT), as `data:` URIs. One exception, see the Font Awesome row. |
| Font Awesome `solid/caret-down`, embedded in the theme CSS | CC-BY-4.0 | The version selector's icon (`--md-version-icon`). We use no version selector, so it is never shown, but it is in the published stylesheets. Outside the policy. Owner decision 2026-11-07 (#423): accepted as an exception for the published docs site only; it is in neither the app nor the extension. CC-BY-4.0 asks for attribution, which the icon keeps in its own comment inside the CSS: "Font Awesome Free 7.3.1 by @fontawesome - https://fontawesome.com License - https://fontawesome.com/license/free (Icons: CC BY 4.0, Fonts: SIL OFL 1.1, Code: MIT License) Copyright 2026 Fonticons, Inc." (version and year follow zensical-ui). Don't strip that comment from the published CSS. |
| clipboard 2.0.11, escape-html 1.0.3 | MIT | In the theme's JavaScript bundle; listed in `assets/javascripts/LICENSE`, published next to it. |
| rxjs 7.8.2 | Apache-2.0 | Same bundle and list. |
| focus-visible 5.2.1 | W3C Software License | Same bundle and list. Outside the policy. Owner decision 2026-11-07 (#423): accepted as an exception for the published docs site only; it is in neither the app nor the extension. |
| tslib helpers | 0BSD | rxjs's runtime helpers (`__extends`, `__generator`, ...) are in the same bundle (their error messages are in the minified code) but not in its `LICENSE` list. 0BSD is on the allowed list since 2026-11-07 (owner decision, #423). |

### Rust crates inside Zensical

Read from the CycloneDX SBOM that ships in the wheel
(`zensical-<version>.dist-info/sboms/zensical.cyclonedx.json`, 321 crates for 0.1.0) on
2026-11-07. Every crate is under a licence in the policy, or offers one (`MIT OR Apache-2.0`,
`Unlicense OR MIT`, `Apache-2.0 OR GPL-2.0-only`, `Apache-2.0 OR BSL-1.0`, ...), except the
five below. Each is an owner decision 2026-11-07 (#340), build-only (docs site build on CI),
not shipped: accepted as an exception limited to this docs build tool. Zensical builds the site
on the CI runner, and the published site holds none of its Rust code. Re-read the SBOM when Renovate updates Zensical;
a new crate outside the policy needs a new owner decision.

| Crate | License | How it reaches us |
|---|---|---|
| jpeg-encoder 0.7.1 | (MIT OR Apache-2.0) AND IJG | Direct dependency of `zensical` (image handling). Compiled in. |
| notify 8.2.0 | CC0-1.0 | `zensical-watch` 0.0.10 → `zensical` (file watching for `zensical serve`). Compiled in. |
| webpki-roots 1.0.11 | CDLA-Permissive-2.0 | `ureq` 3.4.0 → `zensical` (root certificates for HTTPS). Compiled in. |
| dragonbox_ecma 0.0.5 | Apache-2.0 WITH LLVM-exception OR BSL-1.0 | `oxc_codegen` 0.81.0 → `zensical` (JavaScript code generation). |
| target-lexicon 0.13.5 | Apache-2.0 WITH LLVM-exception | `pyo3-build-config` → `pyo3-ffi` → `pyo3` → `zensical`. Build time of the wheel only. The same crate is approved for the app's Rust build (see "Rust exceptions"); this decision extends it to this tree. |

No script enforces these licences. `scripts/check-license-compliance.py` and
`scripts/check-dependency-licenses.py` cover Rust and npm only (`cargo deny` reads our
`Cargo.lock`, not Zensical's crates), so CI checks neither these tables nor the packages in
`docs/requirements.txt`; they are kept up to date by hand.

## The one exception: libgit2 via `git2`

`git2` vendors libgit2, which is GPL-2.0-with-linking-exception, not MIT. The linking
exception explicitly permits linking libgit2 from software under a different license (like
Browsitory's MIT), so this is a conscious, documented choice, not an oversight — see
`docs/ARCHITECTURE.md`'s "Why git2 (libgit2 bindings), not gitoxide" for the rationale. No
other GPL/AGPL/SSPL dependency is acceptable without a new, equally explicit decision recorded
here. `deny.toml` scopes this exception to the `libgit2-sys` crate alone (see "Rust
exceptions").

The desktop app and every VSCode extension package (`.vsix`, through its `vscode-sidecar`
binary) link libgit2 statically. Both ship `THIRD_PARTY_NOTICES.md` (see "Third-party
notices" below), which carries libgit2's full `COPYING` (GPL-2.0 text, the linking exception,
and the licences of the code libgit2 bundles), plus the licence texts of the other native
libraries: libssh2 (static), OpenSSL (static, on every platform: libssh2's cryptography, on
Windows too since #1520, and libgit2's HTTPS on Linux) and zlib (static, or the build machine's
system zlib where `libz-sys` finds one).

## Unicode-3.0

Unicode-3.0 (the Unicode License v3, OSI-approved) is a permissive notice license for the
Unicode Character Database and code derived from it; it allows use, modification and
redistribution with the copyright and permission notice kept. It is on the allowed list since
2026-10-31 (#166). Crates carrying it: `unicode-normalization` (direct, above) and the
transitive `icu_*` crates (`icu_normalizer`, `icu_properties`, `icu_collections`, …) that
`url` pulls in through `idna`.

## Zlib

Zlib (the zlib/libpng license, OSI-approved) is a short permissive license: it allows use,
modification and redistribution, including in binaries, with no copyleft and no notice
requirement for binary distribution; altered source must be marked as altered and the notice
kept in source distributions. It is on the allowed list since 2026-11-02 (user decision, Renovate
lockfile maintenance #279). Crates carrying it only: the transitive `zlib-rs` (0.6.8, verified with
`cargo info zlib-rs` on 2026-11-02), which `flate2` 1.1.10 uses as its default Rust backend
(`flate2` itself is MIT OR Apache-2.0); `flate2` comes in through Tauri's updater and zip
handling. Also `slotmap` (1.1.1, verified with `cargo info slotmap@1.1.1` on 2026-11-12), which
`fontdb` uses (#858). Other crates offer Zlib as one option among MIT/Apache-2.0 (`tinyvec`,
`miniz_oxide`).

## BlueOak-1.0.0 and PSF-2.0 / Python-2.0

Both are permissive licences on the allowed list since 2026-11-03 (owner decision, #273).
BlueOak-1.0.0 (the Blue Oak Model License) allows use, modification and redistribution with
the licence or its notice kept; it also grants patent rights. PSF-2.0 (the Python Software
Foundation License) and Python-2.0 (the Python licence stack that contains it) allow the same
with the copyright notice kept. They appear only in the npm dev trees: BlueOak-1.0.0 in `glob`,
`minimatch`, `lru-cache`, `path-scurry` and related packages; PSF-2.0 / Python-2.0 in
`argparse` (through `js-yaml`).

## 0BSD

On the allowed list since 2026-11-07 (owner decision, #423). 0BSD (the Zero-Clause BSD
licence) allows use, modification and redistribution without even the copyright notice. It
appears in `tslib` (TypeScript's runtime helpers): in `@vscode/vsce`'s dependencies
(`extension/`, packaging only; this needed a dev-tree exception until then) and inside the
user guide site's theme JavaScript (see "Published site assets"). Some Rust crates offer it as
one option among MIT/Apache-2.0 (`adler2`); `about.toml` lists it last, so the notices still
carry MIT or Apache-2.0 for those.

## Rust exceptions

Recorded in `deny.toml`'s `[licenses] exceptions`, pinned by crate name (not version, so a
routine update doesn't break CI; a new crate under the same licence still fails).

| Crate | License | Why it's acceptable |
|---|---|---|
| libgit2-sys | GPL-2.0-only WITH GCC-exception-2.0 (vendored libgit2) | The one exception, see "The one exception" below. `libgit2-sys` declares only `MIT OR Apache-2.0` (its binding), so `deny.toml` clarifies the real licence from `libgit2/COPYING`, pinned by that file's hash. If the file changes, the clarification stops matching, the exception goes unused and the check fails, so someone re-reads the licence. `git2` vendors nothing and needs no entry. |
| option-ext | MPL-2.0 | **Ships** in the desktop app and in the VSCode sidecar, through `directories` (our `config` crate) and `dirs` (Tauri). MPL-2.0 is file-level copyleft: we use it unmodified and say where its source is in `THIRD_PARTY_NOTICES.md`, which ships with both (source of every version: <https://crates.io/crates/option-ext>, <https://github.com/soc/option-ext>). Owner decision 2026-11-03 (#273). |
| cssparser, cssparser-macros, selectors, dtoa-short | MPL-2.0 | Build time only on our targets: Tauri's build and code generation (`tauri-build`, `tauri-codegen`) through `dom_query`. Not linked into anything we ship. Owner decision 2026-11-03 (#273). |
| target-lexicon | Apache-2.0 WITH LLVM-exception | Build time only (`system-deps`, used by the Linux GTK bindings' build scripts). The LLVM exception only adds permissions to Apache-2.0. Owner decision 2026-11-03 (#273). |
| notify | CC0-1.0 | **Ships** in the desktop app and in the VSCode sidecar: the file watcher behind the change events (#756). CC0-1.0 is a public-domain dedication with a permissive fallback licence, but it explicitly grants no patent licence (section 4a). Accepted for a thin wrapper over the operating systems' watch APIs; only `notify` itself, its dependencies must stay within the policy. Owner decision 2026-11-11 (#756). |
| xxhash-rust | BSL-1.0 | **Ships** in the desktop app and in the VSCode sidecar: a dependency of `notify` 9 (repo-service's file watcher). BSL-1.0 (Boost Software License 1.0) is permissive and OSI-approved, with no copyleft; its text ships in `THIRD_PARTY_NOTICES.md`. Only `xxhash-rust`; BSL-1.0 stays off the general allow-list. Owner decision 2026-12-11 (PR #1435). |

## Syntax highlighting grammars

The diff view's syntax highlighting bundles TextMate grammars from Shiki (`@shikijs/langs`,
built from `tm-grammars`). Each grammar keeps its upstream licence, so
`scripts/generate-third-party-notices.py` works out which grammars ship (the loaders in
`frontend/src/lib/highlightTokenizer.ts` plus the grammars they import) and copies their licence texts
from `tm-grammars`' `NOTICE` into `THIRD_PARTY_NOTICES.md`. It fails on a shipped grammar
whose licence is not allowed and has no entry below. Almost all shipped grammars are MIT.

| Grammar | License | Decision |
|---|---|---|
| yaml, toml | TextMate bundle permission notice ("Permission to copy, use, modify, sell and distribute this software is granted …", from the READMEs of textmate/yaml.tmbundle and textmate/toml.tmbundle) | Accepted per grammar, owner decision 2026-11-04 (#301). The notice text ships in `THIRD_PARTY_NOTICES.md` (`scripts/notices/grammars/textmate-bundle-license.txt`). Recorded in `GRAMMAR_EXCEPTIONS` in the generator, by exact grammar name. |
| glsl | none (polym0rph/GLSL.tmbundle has no licence) | Not shipped, owner decision 2026-11-04 (#301). Shiki's `cpp` grammar embeds `glsl` (GLSL in `R"glsl(...)glsl"` raw strings): from #301 to #326, `cpp` and `cpp-macro` were left out too and C++ used the C grammar. Since #326 (owner decision 2026-11-12) Browsitory ships its own minimal `glsl` grammar in its place (`frontend/src/lib/grammars/glsl.ts`, MIT, written for Browsitory from the keyword, type and built-in lists of the Khronos GLSL 4.60 specification, built on the C grammar; not derived from another grammar), so `cpp` and `cpp-macro` (MIT, microsoft/vscode) ship again. `frontend/src/lib/excludedGrammars.ts` lists the excluded grammar and the own replacement; `frontend/vite.grammars.ts` keeps the upstream `glsl` out of both builds and fails a build that still contains it; the notices list the own grammar under Browsitory's licence (`OWN_GRAMMARS` in the generator). |

## JavaScript dev-tree exceptions

Recorded in `EXCEPTIONS` and `CLARIFICATIONS` in `scripts/check-dependency-licenses.py`; keep
both in sync. None of these ship: they are build, test or packaging tools, or data those tools
read. An exception never applies to the production trees of `frontend/` and `extension/`.
"Versions" is a version prefix: `1` means any 1.x.y (not 10.x). `*-*` in a name matches the
per-platform binary packages (`lightningcss-linux-x64-gnu`, `@vscode/vsce-sign-darwin-arm64`),
not a lookalike such as `lightningcss-plugin`. Owner decision 2026-11-03 (#273).

| Package | Versions | License | Reason |
|---|---|---|---|
| lightningcss, lightningcss-*-* | 1 | MPL-2.0 | Vite's CSS minifier and its per-platform native binaries (`frontend/`, `extension/`'s vitest). A build tool; its output isn't covered. |
| caniuse-lite | 1 | CC-BY-4.0 | Browser support data for browserslist (`eslint-plugin-react-hooks` > `@babel/core`). |
| spdx-license-ids | 3 | CC0-1.0 | SPDX id list for package metadata tools (`@wdio/cli`, `e2e/` only). |
| language-subtag-registry | 0.3 | CC0-1.0 | BCP 47 language tag data for `eslint-plugin-jsx-a11y` > `language-tags` (`frontend/` lint only). Owner decision 2026-12-20 (#1458), for this package alone. |
| spdx-exceptions | 2 | CC-BY-3.0 | SPDX exception list, same tools. |
| stream-buffers | 3 | Unlicense | `@wdio/local-runner` (`e2e/` only). |
| @promptbook/utils | 0 | CC-BY-4.0 | `@wdio/utils` > `locate-app` (`e2e/` only). |
| binaryextensions, editions, istextorbinary, textextensions, version-range | 6, 6, 9, 6, 4 | Artistic-2.0 | `@vscode/vsce` > secretlint > `istextorbinary` (packaging only). |
| ovsx | 1 | EPL-2.0 | Open VSX's publishing tool, run only by `release.yml` from `extension/publish/` (#1110); before that the same version ran through `npx` as a build-only CI tool. Owner decision 2026-11-25 (#1110). |
| axe-core | 4 | MPL-2.0 | The accessibility checks (#1458): Vitest in `frontend/` and the axe specs of `e2e/` and `extension/e2e/`. Dev and test only, never bundled or shipped. Owner decision 2026-12-19 (#1458), for axe-core alone: its wrappers (`vitest-axe`, `@axe-core/webdriverio`) aren't used, and no other MPL package is covered. |
| @vscode/vsce-sign, @vscode/vsce-sign-*-* | 2 | Microsoft licence terms (`SEE LICENSE IN LICENSE.txt`, reported as Unknown) | Required by Microsoft's own publishing tool `@vscode/vsce`. Used only to package and publish, locally and in CI; never redistributed in the VSIX or the app. |

| Clarified package | Versions | License | Reason |
|---|---|---|---|
| css-value | 0.0.1 | MIT | No licence field in its `package.json`; its `Readme.md` carries the MIT licence. Through `webdriverio` (`e2e/` only). |

## Automated checks

CI's `licenses` job (`.github/workflows/ci.yml`) checks every licence in the full trees, on
every pull request, every push to `main` and the weekly scheduled run:

- **Rust:** `cargo deny check licenses` with `deny.toml`. It covers every workspace crate and
  every transitive dependency for all the platforms we build for (Linux, macOS and Windows,
  x86_64 and aarch64), all features, including build and dev dependencies. Only the
  `licenses` check runs: advisories stay with `cargo audit` in the `audit` job
  (`.cargo/audit.toml`), and cargo-deny's `bans` and `sources` checks aren't used.
- **npm:** `scripts/check-dependency-licenses.py` (unit tests in
  `scripts/test_check_dependency_licenses.py`). For each of `frontend/`, `extension/`, `e2e/`,
  `extension/e2e/` and `extension/publish/` it reads the installed tree with
  `pnpm licenses list --json`, production and dev. The production trees of `frontend/` and
  `extension/` must use allowed licences only; dev packages may also match the exceptions
  table above. pnpm installs only
  the current platform's native binaries, so the script looks up every lockfile package that
  isn't installed (esbuild, rolldown, lightningcss, `@tauri-apps/cli`, `@vscode/vsce-sign`
  for other platforms) in the npm registry by exact `name@version`. A published version can't
  change, so this is as reliable as installing every platform. Installing them instead
  (pnpm's `supportedArchitectures`, or `pnpm install --force`) would download every
  platform's native binaries, hundreds of MB, on every run. Such a binary counts as
  production when a production package depends on it. The lockfile's "env lockfile" document
  (pnpm itself, at the version `packageManager` pins) is not a dependency and is skipped.
- The npm check fails closed: an unknown pnpm lockfile format or document layout, an
  installed package missing from the lockfile, or a failed registry lookup stops it with an
  error naming the problem.
  Licence ids and `OR`/`AND` must use SPDX spelling (`mit` or `MIT or ISC` fail), and an
  old-style `licenses` array counts as all of its licences together.
- An exception or clarification that no longer matches anything fails both checks, so the
  tables can't go stale.

- **Python** (the user guide site's build tools, `docs/requirements.txt`): not checked by a
  script; see that section above.

`scripts/check-license-compliance.py` (the `audit` job) still runs: it fails if a direct
dependency has no row in the tables above. The tree checks verify licence values; this one
keeps the per-dependency notes complete.

Run them locally:

```bash
cargo install cargo-deny --locked --version <CARGO_DENY_VERSION from ci.yml>   # once
cargo deny check licenses
# after `pnpm install` in frontend/, extension/, e2e/, extension/e2e/ and extension/publish/:
python3 scripts/check-dependency-licenses.py --summary
```

When a check fails, the new package's licence is outside the policy. Replace the dependency,
or ask the owner for a decision and record it as an exception (`deny.toml` or the script)
and in the tables above, in the same PR.

## Third-party notices

`THIRD_PARTY_NOTICES.md` at the repository root carries the licence texts and copyright
notices of everything Browsitory ships (#301, #202). It is generated; never edit it by hand.

- **Where it ships:** every desktop installer as a Tauri resource (`bundle.resources` in
  `crates/tauri-app/tauri.conf.json`), in Tauri's resource folder: next to the executable on
  Windows, `/usr/lib/Browsitory/` for the `.deb` and `.rpm` packages, `usr/lib/Browsitory/`
  inside the AppImage, and `Contents/Resources/` in the macOS `.app` (Tauri's `resource_dir`
  documentation; Tauri doesn't promise these paths stay the same). It is also next to the
  bundles from `scripts/build-dist.*`, on the draft GitHub Release (`release.yml`'s `publish-vsix-release`), and in every `.vsix` at its
  root (`extension/scripts/package-vsix.mjs` copies it there; `package.json` lists it). Both
  frontend builds also put it at their root as `third-party-notices.md`
  (`frontend/vite.notices.ts`), and the app shows it under "Third-party licences" (command
  palette, and a button in the release notes dialog). It is loaded only when opened, so it
  adds nothing to the script bundle.
- **What it contains:**
  1. `scripts/notices/native-libraries.md`, kept by hand: the C libraries vendored by the
     `-sys` crates (libgit2 with its linking exception, libssh2, OpenSSL, zlib, AWS-LC), which
     cargo-about can't see, and the MPL-2.0 source notice for option-ext.
  2. Every Rust crate linked into `tauri-app` or `vscode-sidecar` on any platform we ship
     (`cargo tree -e normal,no-proc-macro` over `about.toml`'s targets), with the licence
     texts cargo-about finds in the crate (`about.toml`). Build scripts, proc macros and their
     dependencies (such as the build-only MPL-2.0 crates above) are left out.
  3. The production npm trees of `frontend/` and `extension/` (`pnpm licenses list --prod`),
     without `@types/*`, with each package's own licence files.
  4. The syntax highlighting grammars the app bundles, with their upstream licence texts (see
     "Syntax highlighting grammars" above).
- **On Renovate PRs it is regenerated for you** (#325). `.github/workflows/renovate-notices.yml`
  runs only on pull requests opened by `renovate[bot]` from a `renovate/` branch in this
  repository, and only for events Renovate itself caused (a push or reopen by someone else
  skips it). Its `generate` job, read-only and without secrets, installs the
  `CARGO_ABOUT_VERSION` from the branch's `ci.yml`, runs the generator and, if the file
  changed, uploads only `THIRD_PARTY_NOTICES.md`. Its `push` job, the only one that may write
  (`contents: write`, `actions: write`), runs no package code: it checks out the same head
  commit afresh, checks the uploaded file (a regular UTF-8 text file under 4 MiB), commits it
  as `github-actions[bot]` and pushes it, never forced, and only if the branch tip is still
  that head. A push made with `GITHUB_TOKEN` starts no workflow run, so the job then starts
  `ci.yml` on the branch with `workflow_dispatch`; that run checks the new commit, and its
  checks show on the PR as `(workflow_dispatch)`. A run that finds the file current commits
  nothing. `renovate.json`'s `gitIgnoredAuthors` lists the bot, so Renovate still rebases the
  branch; a rebase drops the bot's commit, and the workflow regenerates once more on
  Renovate's new commit. A dispatched run has no labels, so its `changelog` job ignores
  `skip-changelog` (not needed: lockfiles, manifests and this file need no changelog
  entry). If the workflow fails (for example on a `native-libraries.md` version mismatch,
  below), fix and regenerate by hand.
- **Regenerate** by hand after any other dependency change, then commit the result:

  ```bash
  cargo install cargo-about --locked --features cli --version <CARGO_ABOUT_VERSION from ci.yml>   # once
  pnpm --dir frontend install --frozen-lockfile && pnpm --dir extension install --frozen-lockfile
  python3 scripts/generate-third-party-notices.py
  ```

- **Checked in CI:** the `licenses` job (and `release.yml`'s `verify` job, before a release
  builds anything) runs `scripts/generate-third-party-notices.py --check`
  (unit tests in `scripts/test_generate_third_party_notices.py`). It fails, naming the command
  above, when the file no longer matches the dependency trees. It also fails when a
  `libgit2-sys`, `libssh2-sys`, `openssl-src`, `libz-sys` or `aws-lc-sys` version in `Cargo.lock` differs
  from the one `scripts/notices/native-libraries.md` names. Then check that library's licence
  text and version, update that file, and regenerate.

## Process

Before adding a new dependency: run `cargo info <crate>` or `npm info <package> license`,
confirm it's permissive, and add a row to the relevant table above in the same commit that
adds the dependency. CI's tree checks (above) then catch anything it pulls in transitively.
