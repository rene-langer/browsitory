//! Client-side git hooks: discovery (`core.hooksPath`), running them the way git does, and the
//! reporter/options the commit and push paths use. See
//! `docs/superpowers/specs/2026-10-27-parity-batch4e-design.md`.
//!
//! `git-core` never prints: problems the UI does not show (a failed `post-*` hook, a hook
//! without an execute bit) are handed to the caller's `HookReporter` to log.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use git2::Repository;
use thiserror::Error;

#[cfg(windows)]
use crate::process::find_sh;
use crate::process::{run_captured, Captured, RunError, REPO_PINNING_ENV};

/// A hook still running after this long is killed (with its process group on Unix).
pub const HOOK_TIMEOUT: Duration = Duration::from_secs(600);
/// Only the last 64 KiB of a hook's combined output is kept.
pub const OUTPUT_LIMIT: usize = 64 * 1024;
/// The commit hooks `--no-verify` skips: what the "Skip hooks" checkbox is about, so it shows
/// only when one of these is installed (not for `prepare-commit-msg` or `post-commit` alone).
/// While a merge is staged `repo::head_info` also lists `pre-merge-commit`, which the commit
/// concluding a clean merge runs instead of `pre-commit` (`commit::CommitHookSet`).
pub const SKIPPABLE_COMMIT_HOOKS: [&str; 2] = ["pre-commit", "commit-msg"];
/// What `--no-verify` skips (on a commit, a clean merge's commit, a push, or a rebase).
pub const SKIPPABLE_HOOKS: [&str; 5] = [
    "pre-commit",
    "pre-merge-commit",
    "commit-msg",
    "pre-push",
    "pre-rebase",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookRun {
    pub success: bool,
    pub output: String,
    pub timed_out: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookOutcome {
    NotInstalled,
    /// Unix: the file exists without an execute bit. Not run, like git.
    NotExecutable,
    /// Windows: no `sh.exe` next to `git.exe` or on `PATH`.
    NoShell,
    Ran(HookRun),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HookError {
    #[error("Could not run the {hook} hook: {message}")]
    Spawn { hook: String, message: String },
    #[error("The {hook} hook was cancelled.")]
    Cancelled { hook: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookLookup {
    Missing,
    NotExecutable(PathBuf),
    Found(PathBuf),
}

/// Told about every hook that was found: `started` right before it is spawned, `finished` with
/// its result (also for `NotExecutable`/`NoShell`, which never start).
pub trait HookReporter {
    fn started(&mut self, hook: &str);
    fn finished(&mut self, hook: &str, result: &Result<HookOutcome, HookError>);
}

pub struct HookOptions<'a> {
    /// `--no-verify`: skip `SKIPPABLE_HOOKS`.
    pub no_verify: bool,
    pub cancel: Option<&'a dyn Fn() -> bool>,
    pub reporter: Option<&'a mut dyn HookReporter>,
    pub timeout: Duration,
}

impl Default for HookOptions<'_> {
    fn default() -> Self {
        Self {
            no_verify: false,
            cancel: None,
            reporter: None,
            timeout: HOOK_TIMEOUT,
        }
    }
}

pub struct HookInvocation<'a> {
    pub name: &'a str,
    pub args: &'a [&'a str],
    pub stdin: Option<&'a [u8]>,
    pub env: &'a [(&'a str, &'a OsStr)],
}

/// Where hooks run: the worktree root, or the git dir of a bare repository.
fn run_dir(repo: &Repository) -> &Path {
    repo.workdir().unwrap_or_else(|| repo.path())
}

/// `core.hooksPath` (`~/` expanded; relative to the worktree root) or `<common dir>/hooks`, so
/// linked worktrees share the main repository's hooks.
pub fn hooks_dir(repo: &Repository) -> Result<PathBuf, git2::Error> {
    match crate::remote_url_includes::config(repo)?.get_path("core.hooksPath") {
        Ok(path) if path.is_absolute() => Ok(path),
        Ok(path) => Ok(run_dir(repo).join(path)),
        Err(error) if error.code() == git2::ErrorCode::NotFound => {
            Ok(repo.commondir().join("hooks"))
        }
        Err(error) => Err(error),
    }
}

pub fn find_hook(repo: &Repository, name: &str) -> Result<HookLookup, git2::Error> {
    let path = hooks_dir(repo)?.join(name);
    let Ok(metadata) = std::fs::metadata(&path) else {
        return Ok(HookLookup::Missing);
    };
    if !metadata.is_file() {
        return Ok(HookLookup::Missing);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Ok(HookLookup::NotExecutable(path));
        }
    }
    Ok(HookLookup::Found(path))
}

/// Whether running hook `name` would start anything: an executable hooks-folder hook or an
/// enabled hook from git config (#1402). Also true when the config's hooks can't be read, so
/// the run reports git's error.
pub fn will_run(repo: &Repository, name: &str) -> Result<bool, git2::Error> {
    if matches!(find_hook(repo, name)?, HookLookup::Found(_)) {
        return Ok(true);
    }
    Ok(!matches!(
        crate::hook_config::configured_hooks(repo, name),
        Ok(hooks) if hooks.is_empty()
    ))
}

/// The subset of `names` that is installed and would run.
pub fn installed_hooks(repo: &Repository, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .filter(|name| will_run(repo, name).unwrap_or(false))
        .map(|name| name.to_string())
        .collect()
}

/// Where Git for Windows keeps `sh.exe` relative to a `git.exe` found on `PATH`
/// (`Git\cmd\git.exe`, `Git\bin\git.exe`, `Git\mingw64\bin\git.exe`), nearest first.
pub fn sh_candidates(git_exe: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut dir = git_exe.parent();
    for _ in 0..3 {
        let Some(current) = dir else { break };
        for relative in ["sh.exe", "bin/sh.exe", "usr/bin/sh.exe"] {
            let candidate = current.join(relative);
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
        dir = current.parent();
    }
    candidates
}

#[cfg(unix)]
fn hook_command(path: &Path) -> Option<Command> {
    Some(Command::new(path))
}

#[cfg(windows)]
fn hook_command(path: &Path) -> Option<Command> {
    let mut command = Command::new(find_sh()?);
    command.arg(path.to_string_lossy().replace('\\', "/"));
    Some(command)
}

fn configure(command: &mut Command, repo: &Repository, invocation: &HookInvocation<'_>) {
    command.args(invocation.args).current_dir(run_dir(repo));
    for key in REPO_PINNING_ENV {
        command.env_remove(key);
    }
    for (key, value) in invocation.env {
        command.env(key, value);
    }
}

fn captured_outcome(
    hook: &str,
    result: Result<Captured, RunError>,
) -> Result<HookOutcome, HookError> {
    match result {
        Ok(captured) => Ok(HookOutcome::Ran(HookRun {
            success: captured.success,
            output: captured.output,
            timed_out: captured.timed_out,
        })),
        Err(RunError::Cancelled) => Err(HookError::Cancelled {
            hook: hook.to_string(),
        }),
        Err(RunError::Spawn(error)) | Err(RunError::Wait(error)) => Err(HookError::Spawn {
            hook: hook.to_string(),
            message: error.to_string(),
        }),
    }
}

/// Runs hook `invocation.name` if it is installed: cwd = worktree root (no `GIT_DIR`), combined
/// output capped at `OUTPUT_LIMIT`, killed after `timeout` or when `cancel` returns true.
///
/// As git does, the hooks git config defines for the event run first, each given the same
/// arguments and input, then the hooks-folder hook (#1402). All of them run; the outcome is a
/// failure when one failed, with their output in order. A hook that times out ends the run.
pub fn run_hook(
    repo: &Repository,
    invocation: &HookInvocation<'_>,
    cancel: &dyn Fn() -> bool,
    timeout: Duration,
) -> Result<HookOutcome, HookError> {
    let configured =
        crate::hook_config::configured_hooks(repo, invocation.name).map_err(|message| {
            HookError::Spawn {
                hook: invocation.name.to_string(),
                message,
            }
        })?;
    if configured.is_empty() {
        return run_folder_hook(repo, invocation, cancel, timeout);
    }
    let started = Instant::now();
    let mut combined = HookRun {
        success: true,
        output: String::new(),
        timed_out: false,
    };
    for hook in &configured {
        let Some(mut command) = configured_command(&hook.command) else {
            return Ok(HookOutcome::NoShell);
        };
        configure(&mut command, repo, invocation);
        let left = timeout.saturating_sub(started.elapsed());
        let result = run_captured(command, invocation.stdin, cancel, left, OUTPUT_LIMIT);
        if let HookOutcome::Ran(run) = captured_outcome(invocation.name, result)? {
            add_run(&mut combined, run);
        }
        if combined.timed_out {
            return Ok(HookOutcome::Ran(combined));
        }
    }
    let left = timeout.saturating_sub(started.elapsed());
    if let HookOutcome::Ran(run) = run_folder_hook(repo, invocation, cancel, left)? {
        add_run(&mut combined, run);
    }
    Ok(HookOutcome::Ran(combined))
}

/// `run` after the runs in `combined`, keeping the last `OUTPUT_LIMIT` bytes of their output.
fn add_run(combined: &mut HookRun, run: HookRun) {
    combined.success &= run.success;
    combined.timed_out |= run.timed_out;
    combined.output.push_str(&run.output);
    if combined.output.len() > OUTPUT_LIMIT {
        let start = combined
            .output
            .ceil_char_boundary(combined.output.len() - OUTPUT_LIMIT);
        combined.output.drain(..start);
    }
}

/// A configured hook's command as git runs it: `sh -c '<command> "$@"' '<command>'`, the
/// arguments appended by `configure`.
fn configured_command(command: &str) -> Option<Command> {
    #[cfg(unix)]
    let mut shell = Command::new("sh");
    #[cfg(windows)]
    let mut shell = Command::new(find_sh()?);
    shell
        .arg("-c")
        .arg(format!("{command} \"$@\""))
        .arg(command);
    Some(shell)
}

/// The hooks-folder part of [`run_hook`].
fn run_folder_hook(
    repo: &Repository,
    invocation: &HookInvocation<'_>,
    cancel: &dyn Fn() -> bool,
    timeout: Duration,
) -> Result<HookOutcome, HookError> {
    let path = match find_hook(repo, invocation.name) {
        Ok(HookLookup::Found(path)) => path,
        Ok(HookLookup::Missing) => return Ok(HookOutcome::NotInstalled),
        Ok(HookLookup::NotExecutable(_)) => return Ok(HookOutcome::NotExecutable),
        Err(error) => {
            return Err(HookError::Spawn {
                hook: invocation.name.to_string(),
                message: error.message().to_string(),
            })
        }
    };
    let Some(mut command) = hook_command(&path) else {
        return Ok(HookOutcome::NoShell);
    };
    configure(&mut command, repo, invocation);
    let result = run_captured(command, invocation.stdin, cancel, timeout, OUTPUT_LIMIT);
    #[cfg(unix)]
    {
        // No shebang: exec fails with ENOEXEC and git runs the file with sh instead.
        const ENOEXEC: i32 = 8;
        if let Err(RunError::Spawn(error)) = &result {
            if error.raw_os_error() == Some(ENOEXEC) {
                let mut command = Command::new("sh");
                command.arg(&path);
                configure(&mut command, repo, invocation);
                return captured_outcome(
                    invocation.name,
                    run_captured(command, invocation.stdin, cancel, timeout, OUTPUT_LIMIT),
                );
            }
        }
    }
    captured_outcome(invocation.name, result)
}

/// `run_hook` plus reporter calls, using `options.cancel` and `options.timeout`.
pub fn run_reported(
    repo: &Repository,
    invocation: &HookInvocation<'_>,
    options: &mut HookOptions<'_>,
) -> Result<HookOutcome, HookError> {
    let never = || false;
    let cancel: &dyn Fn() -> bool = match options.cancel {
        Some(cancel) => cancel,
        None => &never,
    };
    let found = will_run(repo, invocation.name).unwrap_or(false);
    if found {
        if let Some(reporter) = options.reporter.as_deref_mut() {
            reporter.started(invocation.name);
        }
    }
    let result = run_hook(repo, invocation, cancel, options.timeout);
    // Every `started` gets its `finished`, even if the hook vanished in between.
    if found || !matches!(result, Ok(HookOutcome::NotInstalled)) {
        if let Some(reporter) = options.reporter.as_deref_mut() {
            reporter.finished(invocation.name, &result);
        }
    }
    result
}

/// `post-checkout <old> <new> 1`, as git's rebase runs it once it detached HEAD at its base
/// (#1368). Its failure changes nothing; the reporter logs it.
pub(crate) fn run_post_checkout(
    repo: &Repository,
    old: git2::Oid,
    new: git2::Oid,
    options: &mut HookOptions<'_>,
) {
    let (old, new) = (old.to_string(), new.to_string());
    let _ = run_reported(
        repo,
        &HookInvocation {
            name: "post-checkout",
            args: &[&old, &new, "1"],
            stdin: None,
            env: &[],
        },
        options,
    );
}

/// `post-rewrite <how>` (`amend` or `rebase`) with git's input: an `<old> <new>` line per
/// rewritten commit (#1360). Not run when nothing was rewritten, as in git. Its failure changes
/// nothing; the reporter logs it. Right before it the rewritten commits' notes are copied, as
/// git copies them there (`notes.rewriteRef`, #1439).
pub fn run_post_rewrite(
    repo: &Repository,
    how: &str,
    rewritten: &[(git2::Oid, git2::Oid)],
    options: &mut HookOptions<'_>,
) {
    if rewritten.is_empty() {
        return;
    }
    crate::notes::copy_for_rewrite(repo, how, rewritten);
    let input: String = rewritten
        .iter()
        .map(|(old, new)| format!("{old} {new}\n"))
        .collect();
    let _ = run_reported(
        repo,
        &HookInvocation {
            name: "post-rewrite",
            args: &[how],
            stdin: Some(input.as_bytes()),
            env: &[],
        },
        options,
    );
}

fn describe(timeout: Duration) -> String {
    let seconds = timeout.as_secs();
    if seconds >= 60 && seconds.is_multiple_of(60) {
        let minutes = seconds / 60;
        if minutes == 1 {
            "1 minute".to_string()
        } else {
            format!("{minutes} minutes")
        }
    } else if seconds >= 1 {
        format!("{seconds} seconds")
    } else {
        format!("{} ms", timeout.as_millis())
    }
}

/// What the user sees when a gate hook could not even start: usually a `#!` line naming an
/// interpreter that is not installed (exec then fails with "No such file or directory").
pub fn spawn_failure_output(error: &HookError) -> String {
    match error {
        HookError::Spawn { .. } => {
            format!("{error}\nCheck the hook's #! line: is its interpreter installed and on PATH?")
        }
        HookError::Cancelled { .. } => error.to_string(),
    }
}

/// What a failed gate hook shows the user; `None` when the outcome lets the operation proceed.
pub fn failure_output(outcome: &HookOutcome, timeout: Duration) -> Option<String> {
    match outcome {
        HookOutcome::Ran(run) if !run.success => {
            let mut text = run.output.clone();
            if run.timed_out {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&format!(
                    "Browsitory stopped the hook after {}.",
                    describe(timeout)
                ));
            }
            Some(text)
        }
        HookOutcome::NoShell => Some(
            "Browsitory could not find sh.exe (install Git for Windows) to run this hook."
                .to_string(),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_verify_skips_pre_merge_commit() {
        assert!(SKIPPABLE_HOOKS.contains(&"pre-merge-commit"));
    }

    #[test]
    fn sh_candidates_cover_git_for_windows_layouts() {
        let cmd = sh_candidates(Path::new("C:/Program Files/Git/cmd/git.exe"));
        assert!(cmd.contains(&Path::new("C:/Program Files/Git").join("bin/sh.exe")));
        let mingw = sh_candidates(Path::new("C:/Program Files/Git/mingw64/bin/git.exe"));
        assert!(mingw.contains(&Path::new("C:/Program Files/Git").join("usr/bin/sh.exe")));
        let bin = sh_candidates(Path::new("C:/Git/bin/git.exe"));
        assert_eq!(bin[0], Path::new("C:/Git/bin").join("sh.exe"));
    }

    #[test]
    fn failure_output_notes_a_timeout() {
        let outcome = HookOutcome::Ran(HookRun {
            success: false,
            output: "slow\n".into(),
            timed_out: true,
        });
        assert_eq!(
            failure_output(&outcome, Duration::from_secs(600)).unwrap(),
            "slow\nBrowsitory stopped the hook after 10 minutes."
        );
        let ok = HookOutcome::Ran(HookRun {
            success: true,
            output: String::new(),
            timed_out: false,
        });
        assert_eq!(failure_output(&ok, HOOK_TIMEOUT), None);
        assert_eq!(
            failure_output(&HookOutcome::NotInstalled, HOOK_TIMEOUT),
            None
        );
        assert_eq!(
            failure_output(&HookOutcome::NoShell, HOOK_TIMEOUT).unwrap(),
            "Browsitory could not find sh.exe (install Git for Windows) to run this hook."
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_failing_hook_runs_through_the_discovered_sh() {
        if !test_support::require("Git for Windows' sh.exe", find_sh().is_some()) {
            return;
        }
        let dir = tempfile::TempDir::new().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        let hooks = dir.path().join("h");
        repo.config()
            .unwrap()
            .set_str("core.hooksPath", hooks.to_str().unwrap())
            .unwrap();
        std::fs::create_dir_all(&hooks).unwrap();
        std::fs::write(
            hooks.join("pre-commit"),
            "#!/bin/sh\necho nope >&2\nexit 1\n",
        )
        .unwrap();
        let outcome = run_hook(
            &repo,
            &HookInvocation {
                name: "pre-commit",
                args: &[],
                stdin: None,
                env: &[],
            },
            &|| false,
            Duration::from_secs(60),
        )
        .unwrap();
        assert!(
            matches!(outcome, HookOutcome::Ran(ref run) if !run.success && run.output.contains("nope")),
            "{outcome:?}"
        );
    }
}
