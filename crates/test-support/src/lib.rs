//! Test-only helpers shared by the workspace's Rust test suites. Never a runtime dependency:
//! every crate pulls this in as a `[dev-dependencies]` entry only, so nothing here can change
//! the behavior of `cargo run`, the Tauri app or the VSCode sidecar outside tests.
//!
//! # Hermetic git config (#111)
//!
//! [`hermetic_git!`] makes a test binary immune to the developer's (or CI runner's)
//! global/XDG/system git config — `core.autocrlf`, `init.defaultBranch`, `fetch.prune`,
//! `commit.gpgSign`, `core.hooksPath`, … Put it once at the top level of each test binary (an
//! integration test file, a shared `tests/common/mod.rs`, or a crate root under
//! `#[cfg(test)]`). It registers a process constructor that runs [`install`] before `main`,
//! i.e. before the test harness starts any thread, which:
//!
//! - points libgit2's Global, XDG, System and ProgramData search paths at an empty directory,
//! - sets `HOME` and `XDG_CONFIG_HOME` to an empty home, plus `GIT_CONFIG_NOSYSTEM=1` and
//!   `GIT_CONFIG_GLOBAL=<empty file>`, so spawned `git` subprocesses, hook scripts and child
//!   processes (e.g. the sidecar binary, whose own libgit2 reads `$HOME/.gitconfig`) see no
//!   global or system config either,
//! - removes every inherited `GIT_*` variable (a hook's `GIT_DIR`/`GIT_INDEX_FILE`/
//!   `GIT_WORK_TREE`, `GIT_CONFIG_PARAMETERS`, `GIT_AUTHOR_*`, …), so nothing in the run acts
//!   on the repository a hook or `git rebase -x` started it in,
//! - sets `GNUPGHOME` to an empty directory (no gpg agent of the developer's) and `LC_ALL=C`,
//! - removes every inherited `GCM_*` variable (Git Credential Manager's settings; GitHub's
//!   Windows runners set `GCM_INTERACTIVE`), which a credential helper a test runs would read,
//! - removes `SSH_AUTH_SOCK` and `SSH_AGENT_PID` (no SSH agent of the developer's, #805): the
//!   `ssh-keygen -Y sign` that SSH signing starts would ask it for the key, and a keyring agent
//!   made the signing tests fail at random. A test that needs an agent starts its own and passes
//!   its socket to just the command that uses it (see `signing_ssh.rs`, #153).
//!
//! [`git_command`] applies the same isolation to each `git` CLI command a test starts, even
//! in a binary without the guard or after a test changed the environment (#282).
//!
//! Setting environment variables is only sound while no other thread runs, which is exactly
//! the guarantee a pre-`main` constructor gives; [`install`] is still `Once`-guarded so calling
//! it again later is a no-op.
//!
//! The directories live next to the test binaries (`target/<profile>/browsitory-hermetic-git/`)
//! and are never deleted during a run, so concurrently running tests and test processes can
//! always read them (deleting a config directory another thread still has open is what made
//! the old per-test `ConfigSearchPathOverride` fail on Windows). A test that needs a specific
//! global config builds its own `git2::Config` with `add_file(…, ConfigLevel::Global, …)`
//! instead of moving the process-wide search path.

use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock};

mod auth_server;
mod git_server;
mod http_git_server;
mod lfs_server;
mod release_wait;
mod required_tool;
mod ssh_server;
mod stalled_server;
pub use auth_server::AuthServer;
pub use git_server::GitServer;
pub use http_git_server::HttpGitServer;
pub use lfs_server::{basic_authorization, http_request, LfsRequest, LfsServer};
pub use release_wait::wait_for_release;
pub use required_tool::{program_available, require, require_tool};
pub use ssh_server::{keygen, keygen_with, SshServer};
pub use stalled_server::{StalledServer, STALLED_BRANCH_TIP};

#[doc(hidden)]
pub use ctor as __ctor;
#[doc(hidden)]
pub use ts_rs as __ts_rs;

/// TypeScript declarations (ts-rs) of the listed wire DTOs, as one file: `header`, then one
/// `export type` per type, sorted by TypeScript name (#306). 64-bit integers become `number`,
/// as the frontend reads them. Panics when a listed type uses a type that isn't listed, or when
/// two types share a TypeScript name, so the file is always complete and self-contained.
///
/// `import "./module" { A, B };` before the types makes the file import `A` and `B` (declared
/// in another generated file) instead of declaring them; each import must be used.
#[macro_export]
macro_rules! ts_declarations {
    ($header:expr; $($ty:ty),* $(,)?) => {
        $crate::ts_declarations!($header; import "" {}; $($ty),*)
    };
    ($header:expr; import $module:literal { $($import:ty),* $(,)? }; $($ty:ty),* $(,)?) => {{
        // Fully qualified: a type's own inherent `name` (such as `user_command::Variable::name`)
        // would win over the trait's.
        use $crate::__ts_rs::TS;
        let cfg = $crate::__ts_rs::Config::new().with_large_int("number");
        let imports: Vec<String> = vec![$(<$import as TS>::name(&cfg)),*];
        let mut declarations: Vec<(String, String)> = Vec::new();
        let mut used: Vec<String> = Vec::new();
        $(
            declarations.push((<$ty as TS>::name(&cfg), <$ty as TS>::decl(&cfg)));
            used.extend(<$ty as TS>::dependencies(&cfg).into_iter().map(|dep| dep.ts_name));
        )*
        $crate::join_ts_declarations($header, ($module, imports), declarations, used)
    }};
}

#[doc(hidden)]
pub fn join_ts_declarations(
    header: &str,
    (module, mut imports): (&str, Vec<String>),
    mut declarations: Vec<(String, String)>,
    used: Vec<String>,
) -> String {
    declarations.sort();
    imports.sort();
    for pair in declarations.windows(2) {
        assert_ne!(pair[0].0, pair[1].0, "two types are named {}", pair[0].0);
    }
    for name in &imports {
        assert!(
            !declarations.iter().any(|(declared, _)| declared == name),
            "{name} is both imported and declared"
        );
        assert!(used.contains(name), "{name} is imported but not used");
    }
    // Matches TypeScript names, not Rust types: an unlisted Rust type that a `ts(rename)` gives
    // the name of a listed one would pass here (and then fail the frontend's `dtoContract.ts`).
    for name in used {
        assert!(
            imports.contains(&name) || declarations.iter().any(|(declared, _)| *declared == name),
            "{name} is used by a listed type but not listed itself"
        );
    }
    let mut out = header.to_string();
    if !imports.is_empty() {
        out.push_str(&format!(
            "\nimport type {{ {} }} from \"{module}\";\n",
            imports.join(", ")
        ));
    }
    for (_, declaration) in declarations {
        out.push_str("\nexport ");
        out.push_str(&declaration);
        out.push('\n');
    }
    out
}

/// Registers a constructor that runs [`install`] before `main` in the test binary this
/// expands into. Use once per test binary, at module level.
///
/// `hermetic_git!(allow_file_transport)` runs [`install_allowing_file_transport`] instead, for
/// a binary whose tests have Browsitory clone or fetch submodules from local paths.
#[macro_export]
macro_rules! hermetic_git {
    () => {
        #[$crate::__ctor::ctor(unsafe, crate_path = $crate::__ctor)]
        fn __browsitory_hermetic_git() {
            $crate::install();
        }
    };
    (allow_file_transport) => {
        #[$crate::__ctor::ctor(unsafe, crate_path = $crate::__ctor)]
        fn __browsitory_hermetic_git() {
            $crate::install_allowing_file_transport();
        }
    };
}

/// Where the hermetic guard points git.
#[derive(Debug)]
pub struct HermeticPaths {
    /// Always empty: libgit2's Global/XDG/System/ProgramData search path.
    pub search_dir: PathBuf,
    /// `HOME` (and `XDG_CONFIG_HOME` = `home/.config`) for this process and its children.
    pub home: PathBuf,
    /// Empty file: `GIT_CONFIG_GLOBAL` for spawned `git`.
    pub global_config: PathBuf,
    /// Empty `GNUPGHOME` (mode 0700 on Unix) for the git CLI started by [`git_command`], so a
    /// twin never talks to the developer's gpg agent.
    pub gnupg_home: PathBuf,
}

/// The hermetic paths, created on first use. Never deleted while tests run.
pub fn paths() -> &'static HermeticPaths {
    static PATHS: OnceLock<HermeticPaths> = OnceLock::new();
    PATHS.get_or_init(|| {
        let root = root_dir();
        let paths = HermeticPaths {
            search_dir: root.join("empty"),
            home: root.join("home"),
            global_config: root.join("gitconfig"),
            gnupg_home: root.join("gnupg"),
        };
        let _ = std::fs::create_dir_all(&paths.search_dir);
        let _ = std::fs::create_dir_all(paths.home.join(".config"));
        let _ = std::fs::create_dir_all(&paths.gnupg_home);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&paths.gnupg_home, std::fs::Permissions::from_mode(0o700));
        }
        if !paths.global_config.exists() {
            let _ = std::fs::write(&paths.global_config, "");
        }
        paths
    })
}

/// `target/<profile>/browsitory-hermetic-git` (test binaries live in `target/<profile>/deps`),
/// falling back to the system temp dir when the executable path is unusual.
fn root_dir() -> PathBuf {
    const NAME: &str = "browsitory-hermetic-git";
    std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(Path::parent)
        .and_then(|deps| {
            if deps.file_name().is_some_and(|name| name == "deps") {
                deps.parent()
            } else {
                Some(deps)
            }
        })
        .map(|dir| dir.join(NAME))
        .unwrap_or_else(|| std::env::temp_dir().join(NAME))
}

/// Makes this process (and the processes it spawns) blind to global/XDG/system git config.
/// Runs at most once per process; see the module docs for what it changes and why it must run
/// before any other thread (use [`hermetic_git!`]).
pub fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let paths = paths();
        for name in inherited_git_env() {
            std::env::remove_var(name);
        }
        std::env::set_var("GNUPGHOME", &paths.gnupg_home);
        for name in SSH_AGENT_ENV {
            std::env::remove_var(name);
        }
        for name in inherited_gcm_env() {
            std::env::remove_var(name);
        }
        std::env::set_var("LC_ALL", "C");
        std::env::set_var("HOME", &paths.home);
        std::env::set_var("XDG_CONFIG_HOME", paths.home.join(".config"));
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        std::env::set_var("GIT_CONFIG_GLOBAL", &paths.global_config);
        for level in [
            git2::ConfigLevel::ProgramData,
            git2::ConfigLevel::System,
            git2::ConfigLevel::XDG,
            git2::ConfigLevel::Global,
        ] {
            // SAFETY: libgit2's search paths are process-global and need external
            // synchronization; this runs once, under `ONCE`, before `main` (via
            // `hermetic_git!`), so no other thread can be reading them.
            if let Err(err) = unsafe { git2::opts::set_search_path(level, &paths.search_dir) } {
                eprintln!("test-support: could not isolate git config level {level:?}: {err}");
            }
        }
    });
}

/// [`install`], then libgit2's global config is a file holding only `protocol.file.allow =
/// always`: what a user sets to have submodules cloned and fetched from local paths, which git
/// (since 2.38.1) and Browsitory refuse by default. Spawned `git` keeps the empty
/// `GIT_CONFIG_GLOBAL`: a twin passes `-c protocol.file.allow=always` itself. Runs at most once
/// per process, before any other thread, as [`install`] (use [`hermetic_git!`]).
pub fn install_allowing_file_transport() {
    static ONCE: Once = Once::new();
    install();
    ONCE.call_once(|| {
        let dir = file_transport_home();
        // SAFETY: as in `install`, this runs once, before `main`, with no other thread.
        if let Err(err) = unsafe { git2::opts::set_search_path(git2::ConfigLevel::Global, dir) } {
            eprintln!("test-support: could not set the file-transport global config: {err}");
        }
    });
}

/// A folder holding only `.gitconfig` with `protocol.file.allow = always`: libgit2's global
/// config for [`install_allowing_file_transport`], and a `HOME` for a process a test starts
/// (such as the sidecar) that should allow the `file` transport too. Created on first use and
/// never deleted while tests run.
pub fn file_transport_home() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = root_dir().join("file-transport-allowed");
        let _ = std::fs::create_dir_all(dir.join(".config"));
        let config = dir.join(".gitconfig");
        let text = "[protocol \"file\"]\n\tallow = always\n";
        if std::fs::read_to_string(&config).ok().as_deref() != Some(text) {
            // Another test binary may read it meanwhile: never a half-written file.
            let partial = dir.join(format!(".gitconfig.{}", std::process::id()));
            let _ = std::fs::write(&partial, text);
            let _ = std::fs::rename(&partial, &config);
        }
        dir
    })
}

/// What a session's SSH agent hands its processes (#805). `ssh-keygen -Y sign`, which SSH
/// signing starts, asks that agent for the key first.
const SSH_AGENT_ENV: [&str; 2] = ["SSH_AUTH_SOCK", "SSH_AGENT_PID"];

/// Every `GIT_*` variable in this process's environment: what a hook or `git rebase -x` hands
/// its children (`GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE` pointing at the real repository),
/// config that bypasses `GIT_CONFIG_GLOBAL` (`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT`/
/// `_KEY_n`/`_VALUE_n`), and `GIT_AUTHOR_*`/`GIT_COMMITTER_*` (#282 review).
fn inherited_git_env() -> Vec<std::ffi::OsString> {
    std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| name.to_string_lossy().starts_with("GIT_"))
        .collect()
}

/// Git Credential Manager's settings (`GCM_INTERACTIVE`, …), which GitHub's Windows runners
/// set: a credential helper a test starts would read them.
fn inherited_gcm_env() -> Vec<std::ffi::OsString> {
    std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| name.to_string_lossy().starts_with("GCM_"))
        .collect()
}

/// A `git` CLI command ("twin") run in `dir`, isolated from the developer's setup whatever this
/// process's environment says (#282): every inherited `GIT_*` variable is removed (so the twin
/// works on `dir`, never a repository a hook's `GIT_DIR` names), `HOME`/`XDG_CONFIG_HOME` are the
/// hermetic home, `GIT_CONFIG_GLOBAL` is the empty hermetic file, `GIT_CONFIG_NOSYSTEM=1`,
/// `GNUPGHOME` is an empty directory of its own (no gpg agent of the developer's),
/// `SSH_AUTH_SOCK`/`SSH_AGENT_PID` are removed (no SSH agent of theirs either, #805), and
/// `LC_ALL=C` gives English messages that tests may match. Every test that runs the git CLI
/// uses this (or [`git`]); only a bare `git --version` availability check may skip it.
pub fn git_command(dir: &Path) -> std::process::Command {
    let paths = paths();
    let mut command = std::process::Command::new("git");
    for name in inherited_git_env() {
        command.env_remove(name);
    }
    for name in SSH_AGENT_ENV {
        command.env_remove(name);
    }
    for name in inherited_gcm_env() {
        command.env_remove(name);
    }
    command
        .current_dir(dir)
        .env("LC_ALL", "C")
        .env("HOME", &paths.home)
        .env("XDG_CONFIG_HOME", paths.home.join(".config"))
        .env("GIT_CONFIG_GLOBAL", &paths.global_config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GNUPGHOME", &paths.gnupg_home);
    command
}

/// Set to `1` to rewrite generated files (see [`assert_generated_file`]) instead of failing.
pub const UPDATE_ENV: &str = "UPDATE_TRANSPORT_METHODS";

/// Checks that the checked-in file at `path` holds exactly `expected`, or rewrites it when
/// [`UPDATE_ENV`] is `1`. Line endings are ignored, so a CRLF checkout still compares equal.
/// Used for the transport method lists in `frontend/src/ipc/generated/` (#306).
pub fn assert_generated_file(path: &Path, expected: &str) {
    if std::env::var(UPDATE_ENV).as_deref() == Ok("1") {
        // CI must check the checked-in file, never rewrite it.
        assert!(
            std::env::var_os("CI").is_none(),
            "{UPDATE_ENV} must not be set in CI"
        );
        std::fs::write(path, expected).unwrap_or_else(|err| panic!("write {path:?}: {err}"));
        return;
    }
    let actual = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        actual.replace("\r\n", "\n") == expected,
        "{} is out of date; rerun this test with {UPDATE_ENV}=1 to regenerate it",
        path.display()
    );
}

/// `names`, sorted, as a pretty-printed JSON array of strings (one per line, trailing newline).
/// The names are plain identifiers, so no JSON escaping is needed.
pub fn json_name_list(names: &[&str]) -> String {
    let mut names = names.to_vec();
    names.sort_unstable();
    if names.is_empty() {
        return "[]\n".to_string();
    }
    let lines: Vec<String> = names.iter().map(|name| format!("  \"{name}\"")).collect();
    format!("[\n{}\n]\n", lines.join(",\n"))
}

/// A wire snapshot file (#306): `header` (each line starting with `#`), then one line per case,
/// `<case> <json>`, in the given order. The JSON is the exact bytes a transport sends, so the
/// file compares them byte for byte and a change shows up as a one-line diff. Panics on a
/// repeated case name, a case name with whitespace, or JSON that spans lines.
pub fn wire_snapshot_file(header: &str, cases: &[(String, String)]) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out = String::new();
    for line in header.lines() {
        assert!(
            line.starts_with('#'),
            "header line {line:?} must start with #"
        );
        out.push_str(line);
        out.push('\n');
    }
    for (case, json) in cases {
        assert!(seen.insert(case.as_str()), "case {case} is listed twice");
        assert!(
            !case.is_empty() && !case.contains(char::is_whitespace),
            "case name {case:?} must be one word"
        );
        assert!(!json.contains('\n'), "case {case}: JSON must be one line");
        out.push_str(case);
        out.push(' ');
        out.push_str(json);
        out.push('\n');
    }
    out
}

/// The `(case, json)` lines of a wire snapshot file written by [`wire_snapshot_file`], in file
/// order (`#` lines skipped, CRLF read as LF). Panics when the file is missing or malformed.
pub fn read_wire_snapshot(path: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|err| panic!("read {path:?}: {err}"));
    text.replace("\r\n", "\n")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| {
            let (case, json) = line
                .split_once(' ')
                .unwrap_or_else(|| panic!("{}: malformed line {line:?}", path.display()));
            (case.to_string(), json.to_string())
        })
        .collect()
}

/// The repository root (the parent of `crates/`), for tests that read checked-in files.
///
/// CI skips the `rust` jobs for a pull request that changes only files those jobs never read
/// (the `changes` job in `.github/workflows/ci.yml`). A test that reads a file outside `crates/`
/// other than `frontend/src/ipc/generated/` must take that path off its no-Rust allowlist.
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/test-support has a repository root")
        .to_path_buf()
}

/// Runs `git <args>` in `dir` through [`git_command`] and returns its output.
pub fn git(dir: &Path, args: &[&str]) -> std::process::Output {
    git_command(dir)
        .args(args)
        .output()
        .unwrap_or_else(|err| panic!("run git {args:?}: {err}"))
}

#[cfg(test)]
mod tests {
    use super::join_ts_declarations;

    fn declarations() -> Vec<(String, String)> {
        vec![(
            "OpenRepos".to_string(),
            "type OpenRepos = { entries: Array<OpenRepoEntry>, };".to_string(),
        )]
    }

    #[test]
    fn imports_the_listed_types_before_the_declarations() {
        let file = join_ts_declarations(
            "// header\n",
            ("./wire-dto", vec!["OpenRepoEntry".to_string()]),
            declarations(),
            vec!["OpenRepoEntry".to_string()],
        );
        assert_eq!(
            file,
            "// header\n\
             \nimport type { OpenRepoEntry } from \"./wire-dto\";\n\
             \nexport type OpenRepos = { entries: Array<OpenRepoEntry>, };\n"
        );
    }

    #[test]
    #[should_panic(expected = "OpenRepoEntry is used by a listed type but not listed itself")]
    fn refuses_a_used_type_that_is_neither_declared_nor_imported() {
        join_ts_declarations(
            "",
            ("", Vec::new()),
            declarations(),
            vec!["OpenRepoEntry".to_string()],
        );
    }

    #[test]
    #[should_panic(expected = "Workspace is imported but not used")]
    fn refuses_an_unused_import() {
        join_ts_declarations(
            "",
            ("./wire-dto", vec!["Workspace".to_string()]),
            Vec::new(),
            Vec::new(),
        );
    }
}
