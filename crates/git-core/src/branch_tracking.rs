//! The upstream of a branch just created, as git's `setup_tracking` (`branch.c`) writes it (#1359):
//! `branch.autoSetupMerge` decides whether and what it tracks, `branch.autoSetupRebase` whether
//! pull rebases it (`branch.<name>.rebase`).
//!
//! The start point counts only when it names a local branch, or a remote-tracking branch that a
//! configured remote's fetch refspec maps (a commit, a tag or a stray `refs/remotes/…` ref
//! gives no upstream). Then, per `branch.autoSetupMerge`:
//!
//! - `true` (the default): a remote-tracking start point is tracked;
//! - `always`: a local branch is tracked too (remote `.`);
//! - `simple`: a remote-tracking start point of the same branch name only;
//! - `inherit`: the start branch's own upstream is copied;
//! - `false`: nothing.
//!
//! `branch.autoSetupRebase` (`never`, `local`, `remote`, `always`) adds `rebase = true` when the
//! upstream is set and is local or remote as asked. A value git can't read counts as the
//! default (git refuses to run).

use git2::{Config, ConfigLevel, Direction, ErrorCode, Repository};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Track {
    Never,
    Remote,
    Always,
    Simple,
    Inherit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AutoRebase {
    Never,
    Local,
    Remote,
    Always,
}

fn track(config: &Config) -> Track {
    match config.get_string("branch.autoSetupMerge").as_deref() {
        Err(error) if error.code() == ErrorCode::NotFound => Track::Remote,
        Ok("always") => Track::Always,
        Ok("simple") => Track::Simple,
        Ok("inherit") => Track::Inherit,
        _ => match config.get_bool("branch.autoSetupMerge") {
            Ok(false) => Track::Never,
            _ => Track::Remote,
        },
    }
}

fn auto_rebase(config: &Config) -> AutoRebase {
    match config.get_string("branch.autoSetupRebase").as_deref() {
        Ok("local") => AutoRebase::Local,
        Ok("remote") => AutoRebase::Remote,
        Ok("always") => AutoRebase::Always,
        _ => AutoRebase::Never,
    }
}

/// Writes the upstream of the branch `name`, just created at `start_point`, as git would.
pub(crate) fn set_up(repo: &Repository, name: &str, start_point: &str) -> Result<(), git2::Error> {
    let config = repo.config()?.snapshot()?;
    let track = track(&config);
    if track == Track::Never {
        return Ok(());
    }
    let Some(start) = start_ref(repo, start_point)? else {
        return Ok(());
    };
    // The remote (`None`: this repository, written `.`) and the branches to merge.
    let (remote, merges): (Option<String>, Vec<String>) = if track == Track::Inherit {
        let Some(branch) = start.strip_prefix("refs/heads/") else {
            return Ok(());
        };
        let Ok(remote) = config.get_string(&format!("branch.{branch}.remote")) else {
            return Ok(());
        };
        let mut merges = Vec::new();
        let mut values = config.multivar(&format!("branch.{branch}.merge"), None)?;
        while let Some(value) = values.next() {
            if let Ok(value) = value?.value() {
                merges.push(value.to_string());
            }
        }
        if merges.is_empty() {
            merges.push(start.clone());
        }
        (Some(remote), merges)
    } else {
        let tracked = tracked_by(repo, &start)?;
        match tracked.as_slice() {
            [] if track == Track::Always => (None, vec![start.clone()]),
            [] => return Ok(()),
            [(remote, source)] => {
                if track == Track::Simple && source.strip_prefix("refs/heads/") != Some(name) {
                    return Ok(());
                }
                (Some(remote.clone()), vec![source.clone()])
            }
            // git refuses ambiguous remotes ("not tracking: ambiguous information").
            _ => return Ok(()),
        }
    };
    // Never a branch's own upstream.
    if remote.is_none()
        && merges
            .iter()
            .any(|merge| merge.strip_prefix("refs/heads/") == Some(name))
    {
        return Ok(());
    }
    let rebase = match auto_rebase(&config) {
        AutoRebase::Never => false,
        AutoRebase::Local => remote.is_none(),
        AutoRebase::Remote => remote.is_some(),
        AutoRebase::Always => true,
    };
    // git refuses to rebase onto several inherited branches, and writes nothing then.
    if rebase && merges.len() > 1 {
        return Ok(());
    }

    let mut local = repo.config()?.open_level(ConfigLevel::Local)?;
    local.set_str(
        &format!("branch.{name}.remote"),
        remote.as_deref().unwrap_or("."),
    )?;
    let merge_key = format!("branch.{name}.merge");
    match local.remove_multivar(&merge_key, ".*") {
        Err(error) if error.code() != ErrorCode::NotFound => return Err(error),
        _ => {}
    }
    for merge in &merges {
        // No value is left to match: each is added.
        local.set_multivar(&merge_key, "^$", merge)?;
    }
    if rebase {
        local.set_str(&format!("branch.{name}.rebase"), "true")?;
    }
    Ok(())
}

/// The full name of the branch `start_point` names, as git's `dwim_ref` resolves it: a local
/// branch, or a remote-tracking branch some remote's fetch refspec maps. `None` otherwise.
fn start_ref(repo: &Repository, start_point: &str) -> Result<Option<String>, git2::Error> {
    let reference = match repo.resolve_reference_from_short_name(start_point) {
        Ok(reference) => reference,
        Err(error) if matches!(error.code(), ErrorCode::NotFound | ErrorCode::InvalidSpec) => {
            return Ok(None)
        }
        Err(error) => return Err(error),
    };
    let Ok(resolved) = reference.resolve() else {
        return Ok(None);
    };
    let Ok(name) = resolved.name() else {
        return Ok(None);
    };
    if name.starts_with("refs/heads/")
        || (name.starts_with("refs/remotes/") && !tracked_by(repo, name)?.is_empty())
    {
        Ok(Some(name.to_string()))
    } else {
        Ok(None)
    }
}

/// Each remote whose fetch refspec maps to `remote_ref`, with the remote's branch it fetches
/// there (git's `find_tracked_branch`: the first refspec of each remote that matches).
fn tracked_by(repo: &Repository, remote_ref: &str) -> Result<Vec<(String, String)>, git2::Error> {
    let mut found = Vec::new();
    for remote_name in repo.remotes()?.iter().flatten().flatten() {
        let Ok(remote) = repo.find_remote(remote_name) else {
            continue;
        };
        for spec in remote.refspecs() {
            if spec.direction() != Direction::Fetch || !spec.dst_matches(remote_ref) {
                continue;
            }
            if let Some(source) = spec
                .rtransform(remote_ref)
                .ok()
                .and_then(|source| source.as_str().ok().map(str::to_string))
            {
                found.push((remote_name.to_string(), source));
                break;
            }
        }
    }
    Ok(found)
}
