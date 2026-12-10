//! git's automatic maintenance (#1438). After a commit, a fetch, a merge and `am`, git runs
//! `git maintenance run --auto`, which repacks the packs every fetch keeps and the loose objects
//! commits leave once `gc.auto`, `gc.autoPackLimit` or `maintenance.strategy` say so, unless
//! `maintenance.auto` is false. libgit2 has no maintenance, so Browsitory runs git's: only when
//! git is installed (Browsitory doesn't need it otherwise), with no `--detach`/`--no-detach`,
//! which git before 2.47 doesn't know. The caller runs it in the background and waits for it
//! there, so it never holds up the operation it follows.

use std::path::PathBuf;

use git2::Repository;

use crate::process::SpawnSpec;

/// What runs git's automatic maintenance in a repository.
#[derive(Debug)]
pub enum AutoMaintenance {
    /// `maintenance.auto` is false, or can't be read (git would stop there).
    Off,
    /// git isn't installed: nothing repacks.
    GitMissing,
    /// `git maintenance run --auto --quiet`, as `spec` starts it.
    Run(SpawnSpec),
}

/// What runs `repo`'s automatic maintenance, with `git` the git program (if any).
pub fn auto_maintenance(repo: &Repository, git: Option<PathBuf>) -> AutoMaintenance {
    let enabled = match crate::remote_url_includes::config(repo) {
        Ok(config) => match config.get_bool("maintenance.auto") {
            Ok(enabled) => enabled,
            Err(error) if error.code() == git2::ErrorCode::NotFound => true,
            Err(_) => false,
        },
        Err(_) => false,
    };
    if !enabled {
        return AutoMaintenance::Off;
    }
    let Some(program) = git else {
        return AutoMaintenance::GitMissing;
    };
    let cwd = repo.workdir().unwrap_or_else(|| repo.path()).to_path_buf();
    AutoMaintenance::Run(SpawnSpec {
        program,
        args: ["maintenance", "run", "--auto", "--quiet"]
            .map(String::from)
            .to_vec(),
        cwd,
        env: Vec::new(),
        new_console: false,
        no_window: true,
        capture_stderr: false,
    })
}
