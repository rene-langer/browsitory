//! One identity per repository (#230). The frontend names a repository by its canonical path
//! (the backend's display path) from now on; what earlier versions saved under the path the user
//! happened to open (a symbolic link, a subfolder, a trailing separator, another letter case)
//! moves to it once (`canonicalize_repo_paths`), and again for a spelling that is opened later
//! (`rename_repo_path`), so one repository keeps one recent entry, one tab and one set of
//! settings.
//!
//! When two spellings of one repository both have an entry:
//! - recent, pinned and open repositories keep the first entry's place; an open tab without a
//!   workspace takes the first workspace of its duplicates;
//! - the per-repository settings (graph branch selections, merge and pull choices, tab names)
//!   keep the newest entry, the last one in the file: every setter moves its entry to the end;
//! - a repository's user commands are the newest list, then the commands of the older lists it
//!   doesn't have (a command whose id is taken gets a new one);
//! - "Collapse merges" stays on when any spelling had it on.
//!
//! A workspace's members stay as they are: they are the folders a scan of its root lists, and
//! the workspace editor matches them against that scan. Opening them already goes through the
//! canonical path.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::{
    config_file_path, generate_workspace_id, read_config, update_config, ConfigError, ConfigFile,
    OpenRepoEntry, UserCommand, MAX_RECENT_REPOS,
};

/// Moves every repository path the config holds to `canonical(path)`, merging the entries of
/// one repository (see the module comment), once: the config remembers that it ran. A path
/// `canonical` answers `None` for (it no longer resolves) stays as it is. Returns whether it
/// rewrote the config; a config without repository paths is left alone.
pub fn canonicalize_repo_paths(
    canonical: impl FnMut(&Path) -> Option<PathBuf>,
) -> Result<bool, ConfigError> {
    canonicalize_repo_paths_at(&config_file_path()?, canonical)
}

pub fn canonicalize_repo_paths_at(
    config_file: &Path,
    mut canonical: impl FnMut(&Path) -> Option<PathBuf>,
) -> Result<bool, ConfigError> {
    let saved = read_config(config_file)?;
    if saved.repo_paths_canonical {
        return Ok(false);
    }
    let paths = repo_paths(&saved);
    if paths.is_empty() {
        return Ok(false);
    }
    // Resolved before the file is locked: resolving opens each repository.
    let renames: HashMap<PathBuf, PathBuf> = paths
        .into_iter()
        .filter_map(|path| canonical(&path).map(|to| (path, to)))
        .collect();
    update_config(config_file, |config| {
        if config.repo_paths_canonical {
            return false;
        }
        rename(config, |path| renames.get(path).cloned());
        config.repo_paths_canonical = true;
        true
    })
}

/// Moves what the config holds for the spelling `from` to `to`, the canonical path of the
/// repository `from` names, merging the entries as `canonicalize_repo_paths` does. Leaves the
/// file alone when it holds nothing for `from`.
pub fn rename_repo_path(from: &Path, to: &Path) -> Result<(), ConfigError> {
    rename_repo_path_at(&config_file_path()?, from, to)
}

pub fn rename_repo_path_at(config_file: &Path, from: &Path, to: &Path) -> Result<(), ConfigError> {
    if from == to || !repo_paths(&read_config(config_file)?).contains(from) {
        return Ok(());
    }
    update_config(config_file, |config| {
        rename(config, |path| (path == from).then(|| to.to_path_buf()));
    })
}

/// Every repository path `rename` moves.
fn repo_paths(config: &ConfigFile) -> BTreeSet<PathBuf> {
    let mut paths = BTreeSet::new();
    paths.extend(config.recent_repos.iter().cloned());
    paths.extend(config.pinned_repos.iter().cloned());
    paths.extend(config.active_repo.iter().cloned());
    paths.extend(config.graph_collapse_merges.iter().cloned());
    paths.extend(config.open_repos.iter().map(|e| e.path.clone()));
    paths.extend(
        config
            .graph_branch_selections
            .iter()
            .map(|e| e.repo_path.clone()),
    );
    paths.extend(
        config
            .graph_remote_branch_selections
            .iter()
            .map(|e| e.repo_path.clone()),
    );
    paths.extend(config.merge_preferences.iter().map(|e| e.repo_path.clone()));
    paths.extend(config.pull_preferences.iter().map(|e| e.repo_path.clone()));
    paths.extend(config.repo_aliases.iter().map(|e| e.repo_path.clone()));
    paths.extend(
        config
            .repo_user_commands
            .iter()
            .map(|e| e.repo_path.clone()),
    );
    paths
}

fn rename(config: &mut ConfigFile, to: impl Fn(&Path) -> Option<PathBuf>) {
    let moved = |path: &PathBuf| to(path).unwrap_or_else(|| path.clone());

    config.pinned_repos = first_of_each(config.pinned_repos.iter().map(moved));
    let pinned = &config.pinned_repos;
    let mut recent = first_of_each(config.recent_repos.iter().map(moved));
    recent.retain(|path| !pinned.contains(path));
    recent.truncate(MAX_RECENT_REPOS);
    config.recent_repos = recent;
    config.active_repo = config.active_repo.as_ref().map(moved);
    config.graph_collapse_merges = first_of_each(config.graph_collapse_merges.iter().map(moved));

    let mut open: Vec<OpenRepoEntry> = Vec::new();
    for entry in std::mem::take(&mut config.open_repos) {
        let path = moved(&entry.path);
        match open.iter_mut().find(|kept| kept.path == path) {
            Some(kept) => {
                if kept.workspace_id.is_none() {
                    kept.workspace_id = entry.workspace_id;
                }
            }
            None => open.push(OpenRepoEntry { path, ..entry }),
        }
    }
    config.open_repos = open;

    newest_of_each(
        &mut config.graph_branch_selections,
        |e| &mut e.repo_path,
        moved,
    );
    newest_of_each(
        &mut config.graph_remote_branch_selections,
        |e| &mut e.repo_path,
        moved,
    );
    newest_of_each(&mut config.merge_preferences, |e| &mut e.repo_path, moved);
    newest_of_each(&mut config.pull_preferences, |e| &mut e.repo_path, moved);
    newest_of_each(&mut config.repo_aliases, |e| &mut e.repo_path, moved);

    // Newest first, so each repository's newest list leads and the older ones add to it.
    let mut commands: Vec<crate::RepoUserCommands> = Vec::new();
    for entry in std::mem::take(&mut config.repo_user_commands)
        .into_iter()
        .rev()
    {
        let path = moved(&entry.repo_path);
        match commands.iter_mut().find(|kept| kept.repo_path == path) {
            Some(kept) => add_missing_commands(&mut kept.commands, entry.commands),
            None => commands.push(crate::RepoUserCommands {
                repo_path: path,
                ..entry
            }),
        }
    }
    commands.reverse();
    config.repo_user_commands = commands;
}

/// `paths` without repeats, each where it first appears.
fn first_of_each(paths: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths.filter(|path| seen.insert(path.clone())).collect()
}

/// Moves each entry's path, then keeps only the last entry of each path, where it is.
fn newest_of_each<T>(
    entries: &mut Vec<T>,
    path_of: impl Fn(&mut T) -> &mut PathBuf,
    moved: impl Fn(&PathBuf) -> PathBuf,
) {
    let mut seen = HashSet::new();
    let mut kept: Vec<T> = Vec::new();
    for mut entry in std::mem::take(entries).into_iter().rev() {
        let path = path_of(&mut entry);
        *path = moved(path);
        if seen.insert(path.clone()) {
            kept.push(entry);
        }
    }
    kept.reverse();
    *entries = kept;
}

/// Adds each of `older` that `commands` doesn't have (the same command up to its id), with a
/// new id when its own is taken.
fn add_missing_commands(commands: &mut Vec<UserCommand>, older: Vec<UserCommand>) {
    let without_id = |command: &UserCommand| UserCommand {
        id: String::new(),
        ..command.clone()
    };
    for mut command in older {
        if commands
            .iter()
            .any(|kept| without_id(kept) == without_id(&command))
        {
            continue;
        }
        if commands.iter().any(|kept| kept.id == command.id) {
            command.id = generate_workspace_id();
        }
        commands.push(command);
    }
}
