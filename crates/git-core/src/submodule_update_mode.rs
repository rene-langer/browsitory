//! `submodule.<name>.update` (#1356), which libgit2's submodule update ignores: git reads it from
//! the superproject's config, else `.gitmodules`, and then skips the submodule (`none`), checks
//! out the recorded commit (`checkout`, the default), rebases or merges the submodule's branch
//! onto it (`rebase`, `merge`) or runs a command (`!command`).
//!
//! Browsitory skips `none` (never cloning such a submodule), and does `rebase` and `merge` where
//! they come down to a fast-forward or nothing; a branch with commits of its own is refused with
//! a message naming the setting, never detached. A command is refused, never run: git refuses it
//! from `.gitmodules` too, and from the config it would run whatever a setting says. A submodule
//! just cloned is checked out for `rebase` and `merge`, as git does.

use git2::{ErrorCode, Oid, Repository};

use crate::submodule::SubmoduleError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateMode {
    Checkout,
    Rebase,
    Merge,
    None,
}

impl UpdateMode {
    fn name(self) -> &'static str {
        match self {
            UpdateMode::Checkout => "checkout",
            UpdateMode::Rebase => "rebase",
            UpdateMode::Merge => "merge",
            UpdateMode::None => "none",
        }
    }
}

/// The update mode of the submodule `name` of `repo`: its config's, else `.gitmodules`'.
pub(crate) fn update_mode(repo: &Repository, name: &str) -> Result<UpdateMode, SubmoduleError> {
    let key = format!("submodule.{name}.update");
    let value = match repo.config()?.get_string(&key) {
        Ok(value) => Some(value),
        Err(error) if error.code() == ErrorCode::NotFound => gitmodules_value(repo, &key)?,
        Err(error) => return Err(error.into()),
    };
    match value.as_deref() {
        None | Some("checkout") => Ok(UpdateMode::Checkout),
        Some("rebase") => Ok(UpdateMode::Rebase),
        Some("merge") => Ok(UpdateMode::Merge),
        Some("none") => Ok(UpdateMode::None),
        Some(command) if command.starts_with('!') => Err(SubmoduleError::UpdateCommand {
            name: name.to_string(),
            command: command[1..].to_string(),
        }),
        Some(other) => Err(SubmoduleError::UnknownUpdateMode {
            name: name.to_string(),
            value: other.to_string(),
        }),
    }
}

/// `key` in the work tree's `.gitmodules`, where git reads it.
fn gitmodules_value(repo: &Repository, key: &str) -> Result<Option<String>, SubmoduleError> {
    let Some(path) = repo.workdir().map(|workdir| workdir.join(".gitmodules")) else {
        return Ok(None);
    };
    if !path.is_file() {
        return Ok(None);
    }
    match git2::Config::open(&path)?.get_string(key) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// What `rebase` or `merge` onto `target` does to the checked-out submodule `sub`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// HEAD holds `target` already.
    Nothing,
    /// HEAD (its branch, if any) moves forward to `target`.
    FastForward,
}

/// [`Step`] for `mode` (`rebase` or `merge`) from `sub`'s HEAD to `target`, or the refusal
/// naming the setting when it would take more than that.
pub(crate) fn step(
    sub: &Repository,
    name: &str,
    mode: UpdateMode,
    target: Oid,
) -> Result<Step, SubmoduleError> {
    let head = sub.head()?.peel_to_commit()?.id();
    let refuse = || SubmoduleError::UpdateNeedsBranchWork {
        name: name.to_string(),
        mode: mode.name(),
    };
    if head == target {
        return Ok(Step::Nothing);
    }
    if sub.graph_descendant_of(head, target)? {
        // git's rebase is up to date only over a history without merges; it would rewrite one.
        if mode == UpdateMode::Rebase && !linear(sub, head, target)? {
            return Err(refuse());
        }
        return Ok(Step::Nothing);
    }
    if sub.graph_descendant_of(target, head)? {
        // With `merge.ff = false`, git's merge makes a merge commit instead.
        if mode == UpdateMode::Merge && sub.config()?.get_bool("merge.ff").ok() == Some(false) {
            return Err(refuse());
        }
        return Ok(Step::FastForward);
    }
    Err(refuse())
}

/// Whether no commit from `base` (excluded) to `tip` is a merge.
fn linear(repo: &Repository, tip: Oid, base: Oid) -> Result<bool, git2::Error> {
    let mut walk = repo.revwalk()?;
    walk.push(tip)?;
    walk.hide(base)?;
    for id in walk {
        if repo.find_commit(id?)?.parent_count() > 1 {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Moves `sub`'s HEAD to `target`: its branch when it is on one, else HEAD itself.
pub(crate) fn move_head(
    sub: &Repository,
    target: Oid,
    mode: UpdateMode,
) -> Result<(), git2::Error> {
    let head = sub.find_reference("HEAD")?;
    let message = format!("submodule update ({}): fast-forward", mode.name());
    match head.symbolic_target() {
        Ok(Some(branch)) => {
            sub.reference(branch, target, true, &message)?;
        }
        _ => sub.set_head_detached(target)?,
    }
    Ok(())
}

/// The refusal for the first submodule whose `update` in `.gitmodules` is a command, if any.
pub(crate) fn command_in_gitmodules(repo: &Repository) -> Option<SubmoduleError> {
    let path = repo.workdir()?.join(".gitmodules");
    let config = git2::Config::open(&path).ok()?;
    let mut entries = config.entries(Some(r"^submodule\..*\.update$")).ok()?;
    while let Some(Ok(entry)) = entries.next() {
        let (Ok(key), Ok(value)) = (entry.name(), entry.value()) else {
            continue;
        };
        let name = key
            .strip_prefix("submodule.")
            .and_then(|rest| rest.strip_suffix(".update"));
        if let (Some(command), Some(name)) = (value.strip_prefix('!'), name) {
            return Some(SubmoduleError::UpdateCommand {
                name: name.to_string(),
                command: command.to_string(),
            });
        }
    }
    None
}
