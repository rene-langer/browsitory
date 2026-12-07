//! The wire format of Browsitory's own paused rebase, `<gitdir>/browsitory/rebase.json`
//! ([`file`]): repo-service's rebase store writes and loads it for its own worktree, and
//! `repo::branches_held` loads other worktrees' files the same way (#291), so a file
//! counts there exactly when its own worktree would load it.
//!
//! Versioning follows `sequence_store`: a later version that only adds fields with a safe
//! default bumps `FORMAT_VERSION` and keeps reading the older one (`OLDEST_READABLE_VERSION`).
//! An unknown version is refused, and the next `StartRebase` overwrites it.
use std::path::{Path, PathBuf};

use git2::{Oid, Repository};
use serde::{Deserialize, Serialize};

use crate::rebase::{RebaseAction, RebasePlanEntry, RebaseState, RebaseStop, UpdateRef};

/// The file in a worktree's own git folder (`git_dir`): every worktree has its own rebase.
pub fn file(git_dir: &Path) -> PathBuf {
    git_dir.join("browsitory").join("rebase.json")
}

/// The file's contents for `state`.
pub fn encode(state: &RebaseState) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(&StoredRebase::from(state)).map_err(|error| error.to_string())
}

/// The state in `bytes`, checked against `repo` ([`to_state`]); `Err` says why it can't be used.
pub fn decode(bytes: &[u8], repo: &Repository) -> Result<RebaseState, String> {
    let stored = serde_json::from_slice::<StoredRebase>(bytes)
        .map_err(|error| format!("malformed: {error}"))?;
    if !(OLDEST_READABLE_VERSION..=FORMAT_VERSION).contains(&stored.version) {
        return Err(format!("unknown version {}", stored.version));
    }
    to_state(stored, repo)
}

/// 2 adds `foldBase` (#883), `None` when missing; 3 adds `splitParts` (#884), 0 when missing;
/// 4 adds `updateRefs` (#1333), none when missing; 5 adds `rewritten` (#1360), none when missing.
const FORMAT_VERSION: u32 = 5;
const OLDEST_READABLE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRebase {
    version: u32,
    original_branch_ref: String,
    original_tip: String,
    onto: String,
    plan: Vec<StoredEntry>,
    cursor: usize,
    group_start_parent: Option<String>,
    expected_head: String,
    stop: StoredStop,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fold_base: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    split_parts: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    update_refs: Vec<StoredUpdateRef>,
    /// `[old, new]` per rewritten commit, for `post-rewrite`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rewritten: Vec<[String; 2]>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredUpdateRef {
    name: String,
    before: String,
    step: Option<usize>,
    after: Option<String>,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredEntry {
    commit_id: String,
    action: StoredAction,
    combined_message: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind")]
enum StoredAction {
    Pick,
    Reword { message: String },
    Edit,
    Squash,
    Fixup,
    Drop,
}

#[derive(Serialize, Deserialize)]
enum StoredStop {
    Conflict,
    Edit,
    Error,
}

impl From<&RebaseState> for StoredRebase {
    fn from(state: &RebaseState) -> Self {
        Self {
            version: FORMAT_VERSION,
            original_branch_ref: state.original_branch_ref.clone(),
            original_tip: state.original_tip.to_string(),
            onto: state.onto.to_string(),
            plan: state
                .plan
                .iter()
                .map(|entry| StoredEntry {
                    commit_id: entry.commit_id.clone(),
                    action: match &entry.action {
                        RebaseAction::Pick => StoredAction::Pick,
                        RebaseAction::Reword { message } => StoredAction::Reword {
                            message: message.clone(),
                        },
                        RebaseAction::Edit => StoredAction::Edit,
                        RebaseAction::Squash => StoredAction::Squash,
                        RebaseAction::Fixup => StoredAction::Fixup,
                        RebaseAction::Drop => StoredAction::Drop,
                    },
                    combined_message: entry.combined_message.clone(),
                })
                .collect(),
            cursor: state.cursor,
            group_start_parent: state.group_start_parent.map(|oid| oid.to_string()),
            expected_head: state.expected_head.to_string(),
            stop: match state.stop {
                RebaseStop::Conflict => StoredStop::Conflict,
                RebaseStop::Edit => StoredStop::Edit,
                RebaseStop::Error => StoredStop::Error,
            },
            fold_base: state.fold_base.map(|oid| oid.to_string()),
            split_parts: state.split_parts,
            update_refs: state
                .update_refs
                .iter()
                .map(|update| StoredUpdateRef {
                    name: update.name.clone(),
                    before: update.before.to_string(),
                    step: update.step,
                    after: update.after.map(|oid| oid.to_string()),
                })
                .collect(),
            rewritten: state
                .rewritten
                .iter()
                .map(|(old, new)| [old.to_string(), new.to_string()])
                .collect(),
        }
    }
}

/// Rebuilds the state, checking it against `repo`: the plan is non-empty with the cursor in
/// range and not on a `Drop`, the branches are valid `refs/heads/` names, every id is a commit
/// here, a `Reword` has a message, and a branch to update has its step in the plan.
fn to_state(stored: StoredRebase, repo: &Repository) -> Result<RebaseState, String> {
    if stored.plan.is_empty() || stored.cursor > stored.plan.len() {
        return Err(format!(
            "step {} of {} is out of range",
            stored.cursor + 1,
            stored.plan.len()
        ));
    }
    let is_branch =
        |name: &str| name.starts_with("refs/heads/") && git2::Reference::is_valid_name(name);
    let branch = &stored.original_branch_ref;
    if !is_branch(branch) {
        return Err(format!("{branch:?} is not a branch"));
    }
    let commit = |id: &str| -> Result<Oid, String> {
        Oid::from_str(id)
            .ok()
            .filter(|oid| repo.find_commit(*oid).is_ok())
            .ok_or_else(|| format!("{id:?} is not a commit in this repository"))
    };
    let mut plan = Vec::with_capacity(stored.plan.len());
    for entry in stored.plan {
        commit(&entry.commit_id)?;
        let action = match entry.action {
            StoredAction::Pick => RebaseAction::Pick,
            StoredAction::Reword { message } if message.trim().is_empty() => {
                return Err("a reworded step has no message".to_string())
            }
            StoredAction::Reword { message } => RebaseAction::Reword { message },
            StoredAction::Edit => RebaseAction::Edit,
            StoredAction::Squash => RebaseAction::Squash,
            StoredAction::Fixup => RebaseAction::Fixup,
            StoredAction::Drop => RebaseAction::Drop,
        };
        plan.push(RebasePlanEntry {
            commit_id: entry.commit_id,
            action,
            combined_message: entry.combined_message,
        });
    }
    if plan
        .get(stored.cursor)
        .is_some_and(|entry| entry.action == RebaseAction::Drop)
    {
        return Err("the current step is dropped".to_string());
    }
    let plan_len = plan.len();
    Ok(RebaseState {
        plan,
        cursor: stored.cursor,
        original_tip: commit(&stored.original_tip)?,
        onto: commit(&stored.onto)?,
        group_start_parent: stored
            .group_start_parent
            .as_deref()
            .map(commit)
            .transpose()?,
        expected_head: commit(&stored.expected_head)?,
        original_branch_ref: stored.original_branch_ref,
        stop: match stored.stop {
            StoredStop::Conflict => RebaseStop::Conflict,
            StoredStop::Edit => RebaseStop::Edit,
            StoredStop::Error => RebaseStop::Error,
        },
        fold_base: stored.fold_base.as_deref().map(commit).transpose()?,
        split_parts: stored.split_parts,
        update_refs: stored
            .update_refs
            .into_iter()
            .map(|update| {
                if !is_branch(&update.name) {
                    return Err(format!("{:?} is not a branch", update.name));
                }
                if update.step.is_some_and(|step| step >= plan_len) {
                    return Err(format!("{} has no step in the plan", update.name));
                }
                Ok(UpdateRef {
                    before: commit(&update.before)?,
                    after: update.after.as_deref().map(commit).transpose()?,
                    step: update.step,
                    name: update.name,
                })
            })
            .collect::<Result<_, String>>()?,
        rewritten: stored
            .rewritten
            .iter()
            .map(|[old, new]| Ok((commit(old)?, commit(new)?)))
            .collect::<Result<_, String>>()?,
    })
}
