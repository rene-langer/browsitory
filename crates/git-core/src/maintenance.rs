//! git's automatic maintenance (#1438). Signatures only, so the tests compile; the next commit
//! implements them.

use std::path::PathBuf;

use git2::Repository;

use crate::process::SpawnSpec;

/// What runs git's automatic maintenance in a repository.
#[derive(Debug)]
pub enum AutoMaintenance {
    /// `maintenance.auto` is false, or can't be read.
    Off,
    /// git isn't installed: nothing repacks.
    GitMissing,
    /// `git maintenance run --auto --quiet`, as `spec` starts it.
    Run(SpawnSpec),
}

/// What runs `repo`'s automatic maintenance, with `git` the git program (if any).
pub fn auto_maintenance(_repo: &Repository, _git: Option<PathBuf>) -> AutoMaintenance {
    AutoMaintenance::Off
}
