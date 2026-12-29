use git2::{BranchType, Repository};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BranchError {
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
    #[error("branch '{0}' has unmerged commits; use force to delete anyway")]
    NotMerged(String),
    /// Another worktree holds the branch: checked out, being rebased or bisected, or used by a
    /// paused cherry-pick or revert there (#291, #293).
    #[error(transparent)]
    Held(#[from] crate::repo::BranchHeld),
    #[error("worktree operation failed: {0}")]
    Worktree(#[from] crate::worktree::WorktreeError),
    #[error("{0}")]
    LinkedFolder(#[from] crate::LinkedFolder),
    #[error(transparent)]
    CaseCollision(#[from] crate::CaseCollision),
    /// The target's tree holds a case pair HEAD's doesn't, while `core.ignorecase` is on: the
    /// checkout would keep only one of its names (#532).
    #[error(transparent)]
    CasePairBroughtIn(#[from] crate::CasePairBroughtIn),
    /// `core.ignorecase` can't be read, so the case-collision check can't run (#225).
    #[error(transparent)]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    /// Windows: a checkout stopped at a file another program holds open (#303).
    #[error(transparent)]
    HeldOpen(#[from] crate::HeldOpen),
    /// The branch is being rebased in a terminal, in this or another worktree (#263).
    #[error(transparent)]
    BeingRebased(#[from] crate::repo::BranchBeingRebased),
    /// The switch's safe checkout would overwrite local changes (or untracked files) that differ
    /// from the target; nothing changed. [`switch_conflicts`] names the files (#653).
    #[error(
        "Your local changes would be overwritten by switching to {0}. Commit or stash them first."
    )]
    LocalChanges(String),
    /// Stashing the local changes for [`stash_and_switch`] failed, or putting them back did.
    #[error(transparent)]
    Stash(#[from] crate::stash::StashError),
    /// A file to write uses an external filter driver (#1063); nothing changed.
    #[error(transparent)]
    ExternalFilter(#[from] crate::ExternalFilter),
    /// A branch setting written without a value that libgit2 can't rewrite (#1180).
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
    /// [`delete_branches`] never deletes this branch; it deleted none of them (#1318).
    #[error("{name} wasn't deleted: {reason}. Nothing was deleted.")]
    Protected { name: String, reason: Protection },
    /// `submodule.recurse` is on and a submodule to move has local changes in the way (#1403);
    /// nothing changed.
    #[error(transparent)]
    SubmoduleChanges(#[from] crate::submodule::SubmoduleChanges),
    /// `submodule.recurse` is on: the switch or checkout is done, but a submodule wasn't moved
    /// (#1403).
    #[error(transparent)]
    SubmodulesNotUpdated(#[from] crate::submodule::SubmodulesNotUpdated),
    /// The checkout ran, but HEAD or the branch couldn't be moved, and the files didn't all come
    /// back (#1544).
    #[error(transparent)]
    FilesNotPutBack(#[from] crate::before_checkout::FilesNotPutBack),
    /// [`stash_and_switch`] couldn't switch, and the stash doesn't fit the files that switch left:
    /// it stays in the stash list (#1544).
    #[error(
        "{} Putting your changes back failed too: {} They are in the stash list.",
        crate::rebase::sentence(error),
        crate::rebase::sentence(stash)
    )]
    StashKept {
        #[source]
        error: Box<BranchError>,
        stash: crate::stash::StashError,
    },
}

/// Why [`delete_branches`] keeps a branch (#1318).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    Current,
    Default,
    Elsewhere,
}

impl std::fmt::Display for Protection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Protection::Current => "it is the current branch",
            Protection::Default => "it is the default branch",
            Protection::Elsewhere => "another worktree uses it",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchInfo {
    pub name: String,
    pub is_current: bool,
    /// `<remote>/<branch>` from `branch.<name>.remote`/`.merge`; `None` without upstream config.
    pub upstream: Option<String>,
    /// Commits on the branch not on its tracking ref; `None` without upstream or tracking ref.
    pub ahead: Option<usize>,
    /// Commits on the tracking ref not on the branch; `None` as for `ahead`.
    pub behind: Option<usize>,
    /// The upstream is configured but its tracking ref doesn't exist: `[gone]` in
    /// `git branch -vv` (#1318).
    pub upstream_gone: bool,
    /// The upstream's tracking ref by its short name, as git's `%(upstream:short)` names it
    /// (#1412): `main` for `remote = .`, `mirror/feature` for a remote whose fetch refspec stores
    /// it there; `None` without upstream or when no fetch refspec maps it.
    pub tracking_name: Option<String>,
}

pub fn list_branches(repo: &Repository) -> Result<Vec<BranchInfo>, BranchError> {
    list_branches_cached(repo, &mut crate::ahead_behind::AheadBehindCache::default())
}

/// [`list_branches`], with the ahead/behind counts kept in `cache` (#112): only a branch or
/// upstream that moved since the last call is counted again. Keeps only the counts of the
/// branches it lists.
pub fn list_branches_cached(
    repo: &Repository,
    cache: &mut crate::ahead_behind::AheadBehindCache,
) -> Result<Vec<BranchInfo>, BranchError> {
    let config = crate::remote_url_includes::config(repo)?;
    cache.begin(repo);
    let remotes = &mut crate::remote_cache::Remotes::new(repo);
    let mut pairs = Vec::new();
    let mut branches = Vec::new();
    for entry in repo.branches(Some(BranchType::Local))? {
        let (branch, _) = entry?;
        let Ok(Some(name)) = branch.name() else {
            continue;
        };
        let configured = crate::remote::configured_upstream(&config, name)?;
        let upstream_gone = configured.as_ref().is_some_and(|(remote, remote_branch)| {
            upstream_is_gone(remotes, remote, remote_branch)
        });
        let (ahead, behind) = match &configured {
            Some((remote, remote_branch)) => {
                let pair = crate::remote::tracking_pair(remotes, name, remote, remote_branch);
                pairs.extend(pair);
                crate::remote::pair_ahead_behind(repo, cache, pair)
            }
            None => (None, None),
        };
        let tracking_name = configured.as_ref().and_then(|(remote, remote_branch)| {
            crate::remote::upstream_tracking_name(remotes, remote, remote_branch)
        });
        branches.push(BranchInfo {
            name: name.to_string(),
            is_current: branch.is_head(),
            upstream: configured.map(|(remote, remote_branch)| format!("{remote}/{remote_branch}")),
            ahead,
            behind,
            upstream_gone,
            tracking_name,
        });
    }
    cache.retain(&pairs);
    Ok(branches)
}

fn resolve_start_point<'repo>(
    repo: &'repo Repository,
    start_point: &str,
) -> Result<git2::Commit<'repo>, BranchError> {
    if start_point == "HEAD" {
        Ok(repo.head()?.peel_to_commit()?)
    } else {
        Ok(repo.revparse_single(start_point)?.peel_to_commit()?)
    }
}

/// Creates `name` at `start_point` without checking it out, like `git branch <name> <start>`,
/// its upstream set as `branch.autoSetupMerge`/`autoSetupRebase` say (#1359).
pub fn create_branch_only(
    repo: &Repository,
    name: &str,
    start_point: &str,
) -> Result<(), BranchError> {
    let commit = resolve_start_point(repo, start_point)?;
    create_branch_at(repo, name, &commit, start_point)?;
    crate::branch_tracking::set_up(repo, name, start_point)?;
    Ok(())
}

/// Creates the branch `name` at `commit`, which `start_point` names, refusing an existing one,
/// with git's reflog message `branch: Created from <start point>` (#1406), where libgit2's
/// `git_branch_create` writes the commit's id. A full `refs/heads/` or `refs/remotes/` name,
/// which the app passes so that a tag of the same name can't win (#1331), is shortened to what
/// one types for git.
pub(crate) fn create_branch_at<'r>(
    repo: &'r Repository,
    name: &str,
    commit: &git2::Commit<'_>,
    start_point: &str,
) -> Result<git2::Branch<'r>, git2::Error> {
    if !git2::Branch::name_is_valid(name)? {
        return Err(git2::Error::new(
            git2::ErrorCode::InvalidSpec,
            git2::ErrorClass::Reference,
            format!("'{name}' is not a valid branch name"),
        ));
    }
    let shown = start_point
        .strip_prefix("refs/heads/")
        .or_else(|| start_point.strip_prefix("refs/remotes/"))
        .unwrap_or(start_point);
    let reference = repo.reference(
        &format!("refs/heads/{name}"),
        commit.id(),
        false,
        &format!("branch: Created from {shown}"),
    )?;
    Ok(git2::Branch::wrap(reference))
}

/// Creates `name` at `start_point` and switches to it, like `git switch -c <name> <start>`,
/// its upstream set as `branch.autoSetupMerge`/`autoSetupRebase` say (#1359).
pub fn create_branch(repo: &Repository, name: &str, start_point: &str) -> Result<(), BranchError> {
    // Before the branch is created: the switch below checks out (#1182).
    crate::valueless_setting::refuse_for_checkout::<BranchError>(repo)?;
    let commit = resolve_start_point(repo, start_point)?;
    // Before the branch is created: a start point whose tree brings in a case pair would only
    // leave a branch the switch below refuses (#532).
    refuse_case_pair_brought_in(repo, &commit.tree()?)?;
    create_branch_at(repo, name, &commit, start_point)?;
    // With the branch, so a switch refused below leaves it tracking as git would (#1359).
    crate::branch_tracking::set_up(repo, name, start_point)?;
    // The branch ref above is created regardless of what happens next — if switch_branch
    // fails (e.g. a dirty-tree conflict), the branch stays created rather than being rolled
    // back, matching `git checkout -b`'s own behavior. See the design spec's note on this.
    switch_branch(repo, name)
}

/// Refuses a switch or checkout whose `tree` holds a case pair (`A` and `a`) HEAD's tree doesn't,
/// while `core.ignorecase` is on (#532). libgit2's safe checkout keeps only one of the two names
/// in its ignore-case index and doesn't write the other's file, so the next commit would drop
/// it. Refused rather than written around: on the case-insensitive drives `core.ignorecase` is
/// meant for, the two files can't both exist anyway. Writes nothing.
fn refuse_case_pair_brought_in(
    repo: &Repository,
    tree: &git2::Tree<'_>,
) -> Result<(), BranchError> {
    let head_tree = repo.head().and_then(|head| head.peel_to_tree()).ok();
    crate::worktree_guard::refuse_case_pair_brought_in(
        repo,
        &crate::worktree_guard::GuardSource::Tree(tree),
        head_tree.as_ref(),
    )
}

pub fn switch_branch(repo: &Repository, name: &str) -> Result<(), BranchError> {
    crate::valueless_setting::refuse_for_checkout::<BranchError>(repo)?;
    // HEAD is detached during a rebase, so the check below doesn't see a branch another
    // worktree is rebasing; git refuses it ("already used by worktree"), since a commit made on
    // it here is lost when that rebase is aborted or finished (#263).
    crate::repo::check_branch_not_rebased_elsewhere(repo, name)?;
    // Read from each worktree's git folder, so this works in a linked worktree of a bare
    // repository too (#291).
    if let Some(held) = crate::repo::branch_held(
        repo,
        name,
        crate::repo::HoldRule::CheckOut {
            include_this: false,
        },
    )? {
        return Err(held.into());
    }
    let branch_ref = format!("refs/heads/{name}");
    let target = repo.find_reference(&branch_ref)?.peel_to_commit()?;
    // Checking out the tree before moving HEAD means a refused checkout (libgit2's default
    // "safe" strategy errors rather than overwriting modified/untracked files that differ from
    // the target) leaves the repo exactly as it was — HEAD only moves once the working
    // directory update has already succeeded. A HEAD that then can't be moved leaves it so too:
    // `before` puts the files back (#1544).
    // Safe checkouts create files through a symlinked folder (#114).
    let tree = target.tree()?;
    crate::worktree_guard::refuse_linked_folders::<BranchError>(
        repo,
        &[crate::worktree_guard::Incoming::Checkout(&tree)],
    )?;
    refuse_case_pair_brought_in(repo, &tree)?;
    let recursion = crate::submodule_recurse::Recursion::plan(repo, &tree)?;
    if let Some(recursion) = &recursion {
        recursion.refuse_local_changes(repo)?;
    }
    crate::before_checkout::check_unlocked(repo, "HEAD")?;
    let before = check_out(repo, &tree, name)?;
    repo.set_head(&branch_ref)
        .map_err(|error| before.put_back::<BranchError>(repo, error))?;
    if let Some(recursion) = recursion {
        recursion.check_out(repo)?;
    }
    Ok(())
}

/// The checkout of `tree`, `target`'s, of a switch or a detached checkout, before HEAD moves.
/// Changes nothing when it is refused.
fn check_out(
    repo: &Repository,
    tree: &git2::Tree<'_>,
    target: &str,
) -> Result<crate::before_checkout::BeforeCheckout, BranchError> {
    // Local changes in the way are their own error, so the app can offer to stash them (#653).
    // A file another program holds open: say so, not libgit2's raw error (#303).
    let refused = |error: git2::Error| match error.code() {
        git2::ErrorCode::Conflict => BranchError::LocalChanges(target.to_string()),
        _ => crate::worktree_guard::held_open::<BranchError>(
            repo.workdir(),
            crate::HeldDuring::Switch,
        )(error),
    };
    let before = crate::before_checkout::BeforeCheckout::of(repo, tree).map_err(refused)?;
    // A file with other hard links gets a name of its own before it is written (#420).
    let mut checkout = git2::build::CheckoutBuilder::new();
    let filters = before.record(repo, &mut checkout);
    // A sparse checkout's files outside the cone stay out (#1191).
    crate::outside_cone::around(repo, crate::outside_cone::Outcome::Tree(tree), || {
        before.check_out(repo, &mut checkout).map_err(refused)?;
        Ok::<_, BranchError>(filters.check()?)
    })?;
    Ok(before)
}

/// The files whose local changes (or untracked files) keep a switch to `name` from running: every
/// changed, staged or untracked path that the switch would change too (HEAD's tree and the
/// target's differ there), which is what the safe checkout refuses to overwrite. Reads only.
/// Empty when no local change is in the way.
pub fn switch_conflicts(repo: &Repository, name: &str) -> Result<Vec<String>, BranchError> {
    let target = repo
        .find_reference(&format!("refs/heads/{name}"))?
        .peel_to_tree()?;
    Ok(changes_in_the_way(repo, &target)?)
}

/// Every changed, staged or untracked path that a checkout of `target` from HEAD would change
/// too (HEAD's tree and `target` differ there), sorted: what a safe checkout refuses to
/// overwrite. What the checkout leaves alone ([`StagedChanges::keeps`]) isn't in the way, nor is
/// a sparse checkout's missing file (marked skip-worktree), which it leaves out (#1191). Reads
/// only.
///
/// [`StagedChanges::keeps`]: crate::staged_changes::StagedChanges::keeps
pub(crate) fn changes_in_the_way(
    repo: &Repository,
    target: &git2::Tree<'_>,
) -> Result<Vec<String>, git2::Error> {
    let head = repo.head().and_then(|head| head.peel_to_tree()).ok();
    let diff = repo.diff_tree_to_tree(head.as_ref(), Some(target), None)?;
    let mut switched = std::collections::BTreeSet::new();
    for delta in diff.deltas() {
        for path in [delta.old_file().path(), delta.new_file().path()]
            .into_iter()
            .flatten()
        {
            switched.insert(path.to_string_lossy().replace('\\', "/"));
        }
    }
    let staged = crate::staged_changes::StagedChanges::over(repo, target)?;
    let mut index = repo.index()?;
    index.read(false)?;
    let skip_worktree: std::collections::HashSet<Vec<u8>> =
        crate::index_marks::skip_worktree_paths(&index)
            .into_iter()
            .collect();
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false);
    let mut paths = Vec::new();
    for entry in repo.statuses(Some(&mut options))?.iter() {
        let missing_outside = entry.status() == git2::Status::WT_DELETED
            && skip_worktree.contains(entry.path_bytes());
        let left_alone = missing_outside || staged.keeps(entry.path_bytes());
        let in_the_way = |path: &str| switched.contains(path) && !left_alone;
        match entry.path() {
            Ok(path) => {
                if in_the_way(path) {
                    paths.push(path.to_string());
                }
            }
            // `switched` holds the diff's paths as lossy text, so such a path compares the
            // same way. Nothing can stash it by name (#1363): refused, not left out.
            Err(_) => {
                if in_the_way(&String::from_utf8_lossy(entry.path_bytes())) {
                    return Err(git2::Error::from_str(&format!(
                        "'{}' has a name that isn't valid UTF-8, and its local changes are in \
                         the way of this checkout; Browsitory can't stash them. Rename it, or \
                         use git on the command line.",
                        crate::raw_path::quoted(entry.path_bytes())
                    )));
                }
            }
        }
    }
    // Also what the target has nothing at: other files in a folder that becomes a file.
    for path in staged.named() {
        paths.push(crate::raw_path::display(path).0);
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

/// What [`stash_and_switch`] did with the stashed changes once on the new branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StashSwitchOutcome {
    /// Left in the stash list, as asked (`stash@{0}`).
    Stashed,
    /// Applied on the new branch and dropped from the stash list.
    Reapplied,
    /// Applied with conflicts; the stash stays in the list, like `git stash pop`.
    Conflicted { files: Vec<String> },
    /// Couldn't be applied on the new branch (the text says why); the stash stays in the list.
    NotReapplied { reason: String },
}

/// "Stash and switch" (#653): stashes every local change (untracked files too), switches to
/// `name`, then, with `reapply`, pops the stash onto the new branch. A switch that is refused
/// after the stash was saved puts the changes back before returning its error, so a failure
/// leaves the repository as it was. An unstaged change Browsitory can't filter or convert (the
/// status marks it, see `external_filter::annotate`) stays out of the stash and comes along
/// when the target has HEAD's version of the file; when the switch would overwrite it, the
/// `ExternalFilter` refusal naming it comes before anything is stashed (#1232). A submodule
/// `submodule.recurse` couldn't move after the switch is reported once the stash is handled
/// (#1403).
pub fn stash_and_switch(
    repo: &mut Repository,
    name: &str,
    reapply: bool,
) -> Result<StashSwitchOutcome, BranchError> {
    // The stash, the switch and the pop check out; the pop merges too (#1182).
    if reapply {
        crate::valueless_setting::refuse_for_merge::<BranchError>(repo)?;
    } else {
        crate::valueless_setting::refuse_for_checkout::<BranchError>(repo)?;
    }
    // The refusals that don't depend on the work tree, before anything is stashed.
    crate::repo::check_branch_not_rebased_elsewhere(repo, name)?;
    if let Some(held) = crate::repo::branch_held(
        repo,
        name,
        crate::repo::HoldRule::CheckOut {
            include_this: false,
        },
    )? {
        return Err(held.into());
    }
    let target = repo.find_reference(&format!("refs/heads/{name}"))?;
    // The changes under a filter driver or working-tree-encoding Browsitory can't run stay out
    // of the stash, as Stash all leaves them out (#1107); the switch carries them over as
    // `git switch` carries an unstashed change, so one it would overwrite refuses now (#1232).
    let left_out = crate::external_filter::unconvertible_changes(repo)?;
    if !left_out.is_empty() {
        let in_the_way = changes_in_the_way(repo, &target.peel_to_tree()?)?;
        if let Some(refusal) = left_out
            .iter()
            .find(|refusal| in_the_way.iter().any(|path| path == refusal.path()))
        {
            return Err(refusal.clone().into());
        }
    }
    drop(target);
    let from = repo
        .head()
        .ok()
        .and_then(|head| head.shorthand().ok().map(str::to_string))
        .unwrap_or_else(|| "HEAD".to_string());
    let options = crate::stash::StashOptions {
        message: Some(format!("Changes on {from} before switching to {name}")),
        keep_index: false,
        include_untracked: true,
        paths: Vec::new(),
        leave_out: left_out
            .iter()
            .map(|refusal| refusal.path().to_string())
            .collect(),
    };
    crate::stash::save_stash(repo, &options)?;
    let stash_id = crate::stash::list_stashes(repo)?
        .into_iter()
        .next()
        .map(|entry| entry.commit_id);
    // Submodules `submodule.recurse` couldn't move are said after the stash is back (#1403).
    let not_moved = match switch_branch(repo, name) {
        Ok(()) => None,
        Err(BranchError::SubmodulesNotUpdated(error)) => Some(error),
        Err(error) => {
            // Back to how it was: the switch moved nothing, so the stash applies cleanly, unless
            // the switch couldn't put its files back.
            return Err(
                match crate::stash::pop_stash(repo, 0, stash_id.as_deref(), true) {
                    Ok(_) => error,
                    Err(stash) => BranchError::StashKept {
                        error: Box::new(error),
                        stash,
                    },
                },
            );
        }
    };
    let outcome = reapply_after_switch(repo, stash_id, reapply)?;
    match not_moved {
        Some(error) => Err(error.into()),
        None => Ok(outcome),
    }
}

/// The rest of [`stash_and_switch`], once the switch is made.
fn reapply_after_switch(
    repo: &mut Repository,
    stash_id: Option<String>,
    reapply: bool,
) -> Result<StashSwitchOutcome, BranchError> {
    if !reapply {
        return Ok(StashSwitchOutcome::Stashed);
    }
    let popped = match crate::stash::pop_stash(repo, 0, stash_id.as_deref(), true) {
        Err(crate::stash::StashError::IndexConflict) => {
            if crate::stash::has_change_only_staged(repo, stash_id.as_deref())? {
                return Ok(StashSwitchOutcome::NotReapplied {
                    reason: "A change is only staged, not in the file, and this branch has \
                             another version of that file."
                        .to_string(),
                });
            }
            // The staged part doesn't fit the new branch's index: apply it all unstaged instead.
            crate::stash::pop_stash(repo, 0, stash_id.as_deref(), false)
        }
        other => other,
    };
    Ok(match popped {
        Ok(crate::stash::StashApplyOutcome::Applied) => StashSwitchOutcome::Reapplied,
        Ok(crate::stash::StashApplyOutcome::Conflicted { files }) => {
            StashSwitchOutcome::Conflicted { files }
        }
        Err(error) => StashSwitchOutcome::NotReapplied {
            reason: error.to_string(),
        },
    })
}

/// Checks out `commit_id` as a detached HEAD. Same refuse-before-move ordering as
/// `switch_branch`: the tree checkout (safe strategy) runs first, so a refused checkout leaves
/// HEAD and the working tree untouched.
pub fn checkout_commit(repo: &Repository, commit_id: &str) -> Result<(), BranchError> {
    crate::valueless_setting::refuse_for_checkout::<BranchError>(repo)?;
    let target = repo.find_commit(git2::Oid::from_str(commit_id)?)?;
    // Safe checkouts create files through a symlinked folder (#114).
    let tree = target.tree()?;
    crate::worktree_guard::refuse_linked_folders::<BranchError>(
        repo,
        &[crate::worktree_guard::Incoming::Checkout(&tree)],
    )?;
    refuse_case_pair_brought_in(repo, &tree)?;
    let recursion = crate::submodule_recurse::Recursion::plan(repo, &tree)?;
    if let Some(recursion) = &recursion {
        recursion.refuse_local_changes(repo)?;
    }
    crate::before_checkout::check_unlocked(repo, "HEAD")?;
    let before = check_out(repo, &tree, &target.id().to_string()[..7])?;
    repo.set_head_detached(target.id())
        .map_err(|error| before.put_back::<BranchError>(repo, error))?;
    if let Some(recursion) = recursion {
        recursion.check_out(repo)?;
    }
    Ok(())
}

pub fn rename_branch(repo: &Repository, old_name: &str, new_name: &str) -> Result<(), BranchError> {
    crate::repo::check_branch_not_rebased(repo, old_name)?;
    // A branch checked out elsewhere may be renamed (that worktree's HEAD moves along), but not
    // one a rebase or bisect returns to, as `git branch -m` refuses (#291).
    if let Some(held) = crate::repo::branch_held(repo, old_name, crate::repo::HoldRule::Rename)? {
        return Err(held.into());
    }
    let branch = repo.find_branch(old_name, BranchType::Local)?;
    // The ref moves first, then the settings, so a failure never loses them (as with git). Not
    // libgit2's branch move: it moves other branches' settings too (#1181).
    let settings = crate::config_section::SectionMove::plan::<BranchError>(
        repo,
        &format!("branch.{old_name}"),
        &format!("branch.{new_name}"),
    )?;
    branch.into_reference().rename(
        &format!("refs/heads/{new_name}"),
        false,
        &format!("branch: renamed refs/heads/{old_name} to refs/heads/{new_name}"),
    )?;
    settings.apply::<BranchError>()
}

/// How many commits of local branch `name` no other local or remote-tracking branch and no tag
/// has (#996): what deleting it would leave unreachable. Delete branch asks first when there are
/// some.
pub fn commits_only_on_branch(repo: &Repository, name: &str) -> Result<usize, BranchError> {
    let branch = repo.find_branch(name, BranchType::Local)?;
    let own = branch.get().name()?.to_string();
    let tip = branch.get().peel_to_commit()?.id();
    let mut others = std::collections::HashSet::new();
    for reference in repo.references()? {
        let reference = reference?;
        if !(reference.is_branch() || reference.is_remote() || reference.is_tag())
            || reference.name().ok() == Some(own.as_str())
        {
            continue;
        }
        // A symbolic one (`refs/remotes/origin/HEAD`) peels to its target's commit, an annotated
        // tag to its commit; a tag of a tree or blob has none and keeps nothing.
        if let Ok(commit) = reference.peel_to_commit() {
            others.insert(commit.id());
        }
    }
    Ok(crate::reach::count_unreachable_from(repo, tip, others)?)
}

pub fn delete_branch(repo: &Repository, name: &str, force: bool) -> Result<(), BranchError> {
    crate::repo::check_branch_not_rebased(repo, name)?;
    if let Some(held) = crate::repo::branch_held(repo, name, crate::repo::HoldRule::MoveOrDelete)? {
        return Err(held.into());
    }
    let branch = repo.find_branch(name, BranchType::Local)?;
    if !force {
        let branch_oid = branch.get().peel_to_commit()?.id();
        let head_oid = repo.head()?.peel_to_commit()?.id();
        // libgit2's graph_descendant_of treats a commit as not-a-descendant-of-itself, so an
        // exact tip match (the branch is fully caught up with HEAD, no divergent commits)
        // needs its own check to count as merged.
        let merged = branch_oid == head_oid || repo.graph_descendant_of(head_oid, branch_oid)?;
        if !merged {
            return Err(BranchError::NotMerged(name.to_string()));
        }
    }
    // `branch_held` leaves this worktree's own HEAD to this check (libgit2's branch delete's).
    if branch.is_head() {
        return Err(git2::Error::new(
            git2::ErrorCode::GenericError,
            git2::ErrorClass::Reference,
            format!(
                "cannot delete branch 'refs/heads/{name}' as it is the current HEAD of the \
                 repository."
            ),
        )
        .into());
    }
    // As `git branch -D`: the ref, then exactly the branch's settings. Not libgit2's branch
    // delete: it removes other branches' settings too (#1181).
    let settings =
        crate::config_section::Settings::section::<BranchError>(repo, &format!("branch.{name}"))?;
    branch.into_reference().delete()?;
    settings.remove::<BranchError>()
}

/// What Clean up branches offers (#1318).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchCleanup {
    /// The full ref name the merged branches are merged into; `None` when there is none.
    pub target: Option<String>,
    /// The full ref names the target can be chosen from.
    pub targets: Vec<String>,
    /// Local branches merged into `target`.
    pub merged: Vec<String>,
    /// Local branches whose upstream is gone, not merged into `target`.
    pub gone: Vec<GoneBranch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoneBranch {
    pub name: String,
    /// `<remote>/<branch>`.
    pub upstream: String,
    /// Commits no other branch or tag has ([`commits_only_on_branch`]).
    pub commits_only: usize,
}

/// A branch tip's committer time (#1317).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchTipTime {
    /// `refs/heads/<name>` or `refs/remotes/<remote>/<name>`.
    pub ref_name: String,
    /// Seconds since the epoch.
    pub time: i64,
}

/// Whether the tracking ref of an upstream is missing, as git's `[gone]`: the ref
/// `remote::upstream_tracking_ref` finds (#1407). An upstream no fetch refspec maps has none,
/// and git shows no `[gone]` for it.
fn upstream_is_gone(
    remotes: &mut crate::remote_cache::Remotes<'_>,
    remote: &str,
    remote_branch: &str,
) -> bool {
    let repo = remotes.repo();
    crate::remote::upstream_tracking_ref(remotes, remote, remote_branch)
        .is_some_and(|tracking| repo.find_reference(&tracking).is_err())
}

/// The default branch: the branch a remote's HEAD points at (`origin` first, then the other
/// remotes in order), as `refs/remotes/<remote>/<branch>`; else the local branch named by
/// `init.defaultBranch`, `main` or `master`, the first that exists.
fn default_branch_ref(repo: &Repository) -> Result<Option<String>, BranchError> {
    if let Some(head) = remote_heads(repo)?.into_iter().next() {
        return Ok(Some(head));
    }
    let configured = crate::remote_url_includes::config(repo)?
        .get_string("init.defaultBranch")
        .ok()
        .filter(|name| !name.is_empty());
    for name in configured
        .iter()
        .map(String::as_str)
        .chain(["main", "master"])
    {
        let full = format!("refs/heads/{name}");
        if repo.find_reference(&full).is_ok() {
            return Ok(Some(full));
        }
    }
    Ok(None)
}

/// Each remote's HEAD branch (`refs/remotes/<remote>/<branch>`, existing), `origin`'s first.
fn remote_heads(repo: &Repository) -> Result<Vec<String>, BranchError> {
    let mut names: Vec<String> = repo
        .remotes()?
        .iter()
        .flatten()
        .flatten()
        .map(String::from)
        .collect();
    names.sort_by_key(|name| name != "origin");
    let mut heads = Vec::new();
    for name in names {
        let Ok(head) = repo.find_reference(&format!("refs/remotes/{name}/HEAD")) else {
            continue;
        };
        let Some(target) = head.symbolic_target().ok().flatten().map(String::from) else {
            continue;
        };
        if repo.find_reference(&target).is_ok() {
            heads.push(target);
        }
    }
    Ok(heads)
}

/// The branch name a full ref name ends in: `main` for `refs/heads/main` and for
/// `refs/remotes/origin/main`.
fn short_branch_name(repo: &Repository, full: &str) -> Option<String> {
    if let Some(name) = full.strip_prefix("refs/heads/") {
        return Some(name.to_string());
    }
    let rest = full.strip_prefix("refs/remotes/")?;
    // The longest remote name that prefixes it: a remote may be named `team/origin`.
    let remotes = repo.remotes().ok()?;
    remotes
        .iter()
        .flatten()
        .flatten()
        .filter_map(|remote| rest.strip_prefix(remote)?.strip_prefix('/'))
        .min_by_key(|name| name.len())
        .map(String::from)
}

/// The local branches a cleanup never touches, with the reason: the current branch, every branch
/// another worktree holds (checked out, rebased, bisected) and the default branch.
fn protected_branches(
    repo: &Repository,
) -> Result<std::collections::HashMap<String, Protection>, BranchError> {
    let mut protected = std::collections::HashMap::new();
    if let Some(default) = default_branch_ref(repo)?.and_then(|full| short_branch_name(repo, &full))
    {
        protected.insert(default, Protection::Default);
    }
    for held in crate::repo::branches_held(repo, crate::repo::HoldRule::MoveOrDelete)? {
        protected.insert(held.branch, Protection::Elsewhere);
    }
    for entry in repo.branches(Some(BranchType::Local))? {
        let (branch, _) = entry?;
        let Ok(Some(name)) = branch.name() else {
            continue;
        };
        if crate::repo::check_branch_not_rebased(repo, name).is_err() {
            protected.insert(name.to_string(), Protection::Elsewhere);
        }
        if branch.is_head() {
            protected.insert(name.to_string(), Protection::Current);
        }
    }
    Ok(protected)
}

/// The branches Clean up branches offers (#1318): local branches merged into `target` (a full
/// ref name; `None`: the default branch), as `git branch --merged <target>`, and those whose
/// upstream is gone and aren't merged, as `[gone]` in `git branch -vv`. Never listed: the current
/// branch, a branch another worktree uses, the default branch and the target's branch.
pub fn branch_cleanup(
    repo: &Repository,
    target: Option<&str>,
) -> Result<BranchCleanup, BranchError> {
    let target = match target {
        Some(target) => Some(target.to_string()),
        None => default_branch_ref(repo)?,
    };
    let mut targets = remote_heads(repo)?;
    let mut protected = protected_branches(repo)?;
    let target_tip = match &target {
        Some(full) => {
            if let Some(name) = short_branch_name(repo, full) {
                protected.entry(name).or_insert(Protection::Default);
            }
            Some(repo.find_reference(full)?.peel_to_commit()?.id())
        }
        None => None,
    };
    let config = crate::remote_url_includes::config(repo)?;
    let remotes = &mut crate::remote_cache::Remotes::new(repo);
    let mut merged = Vec::new();
    let mut gone = Vec::new();
    for entry in repo.branches(Some(BranchType::Local))? {
        let (branch, _) = entry?;
        let Ok(Some(name)) = branch.name() else {
            continue;
        };
        let name = name.to_string();
        targets.push(format!("refs/heads/{name}"));
        if protected.contains_key(&name) {
            continue;
        }
        let tip = branch.get().peel_to_commit()?.id();
        let is_merged = match target_tip {
            Some(target_tip) => {
                crate::reach::count_unreachable_from(repo, tip, [target_tip].into())? == 0
            }
            None => false,
        };
        if is_merged {
            merged.push(name);
            continue;
        }
        let Some((remote, remote_branch)) = crate::remote::configured_upstream(&config, &name)?
        else {
            continue;
        };
        if upstream_is_gone(remotes, &remote, &remote_branch) {
            gone.push(GoneBranch {
                commits_only: commits_only_on_branch(repo, &name)?,
                name,
                upstream: format!("{remote}/{remote_branch}"),
            });
        }
    }
    Ok(BranchCleanup {
        target,
        targets,
        merged,
        gone,
    })
}

/// Deletes the local branches `names` (#1318), each as `git branch -D`. Checks them all first:
/// when one is the current branch, the default branch or used by another worktree, none is
/// deleted.
pub fn delete_branches(repo: &Repository, names: &[String]) -> Result<(), BranchError> {
    let protected = protected_branches(repo)?;
    for name in names {
        if let Some(reason) = protected.get(name) {
            return Err(BranchError::Protected {
                name: name.clone(),
                reason: *reason,
            });
        }
        repo.find_branch(name, BranchType::Local)?;
    }
    for name in names {
        delete_branch(repo, name, true)?;
    }
    Ok(())
}

/// The committer time of every local and remote-tracking branch tip (#1317); a symbolic ref
/// (`refs/remotes/origin/HEAD`) is left out.
pub fn branch_tip_times(repo: &Repository) -> Result<Vec<BranchTipTime>, BranchError> {
    let mut times = Vec::new();
    for reference in repo.references()? {
        let reference = reference?;
        if !(reference.is_branch() || reference.is_remote())
            || reference.kind() != Some(git2::ReferenceType::Direct)
        {
            continue;
        }
        let Ok(name) = reference.name() else {
            continue;
        };
        let name = name.to_string();
        // A tip that isn't a commit has no date to sort by.
        if let Ok(commit) = reference.peel_to_commit() {
            times.push(BranchTipTime {
                ref_name: name,
                time: commit.committer().when().seconds(),
            });
        }
    }
    Ok(times)
}

/// What [`set_pull_request_branch`] did with a pull request's local branch (#1348).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullRequestBranch {
    /// The branch didn't exist: made at the pull request's commit.
    Created,
    /// The branch is at the pull request's commit already.
    UpToDate,
    /// The branch was behind: moved forward to the pull request's commit.
    FastForwarded,
    /// The branch had diverged and `reset` asked to move it to the pull request's commit.
    Reset,
    /// The branch has diverged from the pull request; nothing changed.
    Diverged,
    /// The branch differs and is checked out here or in another worktree; nothing changed.
    CheckedOut,
}

/// The local branch name for pull request `number`: `pr/<number>-<source branch>`, with what a
/// branch name can't hold replaced by `-`.
pub fn pull_request_branch_name(number: u64, source_branch: &str) -> String {
    let mut text: String = source_branch
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, ' ' | '~' | '^' | ':' | '?' | '*' | '[' | '\\') {
                '-'
            } else {
                ch
            }
        })
        .collect();
    for sequence in ["..", "@{"] {
        while text.contains(sequence) {
            text = text.replace(sequence, "-");
        }
    }
    let components: Vec<String> = text
        .split('/')
        .filter(|component| !component.is_empty())
        .map(|component| {
            let component = match component.strip_prefix('.') {
                Some(rest) => format!("-{rest}"),
                None => component.to_string(),
            };
            match component.strip_suffix(".lock") {
                Some(rest) => format!("{rest}-lock"),
                None => component,
            }
        })
        .collect();
    let mut text = components.join("/");
    while text.contains("--") {
        text = text.replace("--", "-");
    }
    let text = text.trim_matches(|ch| ch == '-' || ch == '.');
    let name = format!("pr/{number}-{text}");
    if text.is_empty() || !git2::Reference::is_valid_name(&format!("refs/heads/{name}")) {
        format!("pr/{number}")
    } else {
        name
    }
}

/// Makes or updates `name` for a pull request whose head is `commit_id` (#1348). `upstream`
/// (`(remote, branch)`) is set on a branch it creates.
pub fn set_pull_request_branch(
    repo: &Repository,
    name: &str,
    commit_id: &str,
    upstream: Option<(&str, &str)>,
    reset: bool,
) -> Result<PullRequestBranch, BranchError> {
    let commit = repo.find_commit(git2::Oid::from_str(commit_id)?)?;
    let branch = match repo.find_branch(name, BranchType::Local) {
        Ok(branch) => branch,
        Err(error) if error.code() == git2::ErrorCode::NotFound => {
            repo.branch(name, &commit, false)?;
            if let Some((remote, remote_branch)) = upstream {
                // Written directly, as `remote::set_branch_upstream` does: the remote branch
                // may not be fetched.
                let mut config = repo.config()?;
                config.set_str(&format!("branch.{name}.remote"), remote)?;
                config.set_str(
                    &format!("branch.{name}.merge"),
                    &format!("refs/heads/{remote_branch}"),
                )?;
            }
            return Ok(PullRequestBranch::Created);
        }
        Err(error) => return Err(error.into()),
    };
    let tip = branch
        .get()
        .target()
        .ok_or_else(|| git2::Error::from_str("the branch names no commit"))?;
    if tip == commit.id() {
        return Ok(PullRequestBranch::UpToDate);
    }
    let current = repo
        .head()
        .ok()
        .filter(|head| head.is_branch())
        .is_some_and(|head| head.shorthand() == Ok(name));
    let held = crate::repo::branch_held(repo, name, crate::repo::HoldRule::MoveOrDelete)?;
    if current || held.is_some() {
        return Ok(PullRequestBranch::CheckedOut);
    }
    let outcome = if repo.graph_descendant_of(commit.id(), tip)? {
        PullRequestBranch::FastForwarded
    } else if reset {
        PullRequestBranch::Reset
    } else {
        return Ok(PullRequestBranch::Diverged);
    };
    let mut reference = branch.into_reference();
    reference.set_target(commit.id(), &format!("branch: Reset to {}", commit.id()))?;
    Ok(outcome)
}
