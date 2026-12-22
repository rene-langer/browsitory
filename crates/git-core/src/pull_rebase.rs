//! Pull with rebase (#1326): the plan `git pull --rebase` replays, and `pull.rebase=merges`.
//!
//! `git pull --rebase` runs `git rebase --onto <upstream> <fork point>`, which replays the
//! commits of `git rev-list --reverse --topo-order --no-merges --right-only --cherry-pick
//! upstream...HEAD` that the fork point doesn't have either: both sides of a local merge, the
//! merge itself dropped. The fork point (`git merge-base --fork-point`, from the upstream's
//! reflog) keeps the commits of an upstream that was since rewritten (force-pushed) out of the
//! replay (#1400). [`pull_rebase_plan`] gives that list for the ordinary rebase
//! (`rebase::start_rebase`, which leaves out the cherry-picked ones).
//!
//! `pull.rebase=merges` runs `git rebase --rebase-merges`, which keeps the merges. The rebase
//! engine replays a line of picks and can't pause in a merge, so [`rebase_merges`] builds the
//! whole new history in memory first and only then moves the branch: a pick or a merge that
//! conflicts refuses the pull, changing nothing.

use std::collections::{HashMap, HashSet};

use crate::hooks::HookOptions;
use crate::rebase::{RebaseAction, RebaseError, RebasePlanEntry, RebaseStepResult};
use git2::{Oid, Repository};

/// `git pull --rebase` onto `upstream` (a ref): the rebase of [`pull_rebase_plan`]'s commits,
/// started as `rebase::start_rebase_with` starts one, except that `pre-rebase` gets the
/// upstream's commit id, as `git pull` passes it (#1360).
pub fn start_pull_rebase(
    repo: &Repository,
    upstream: &str,
    hooks: HookOptions<'_>,
) -> Result<(crate::rebase::RebaseState, RebaseStepResult), RebaseError> {
    refuse_submodule_commits(repo, upstream)?;
    let plan = pull_rebase_plan(repo, upstream)?;
    let id = repo
        .revparse_single(upstream)?
        .peel_to_commit()?
        .id()
        .to_string();
    let started = crate::rebase::start_rebase_from(repo, upstream, plan, hooks, &id)?;
    // `git pull` updates the submodules only when its rebase is done, not after a Continue.
    if started.1 == RebaseStepResult::Done {
        crate::submodule_recurse::update_after_pull(repo, true)?;
    }
    Ok(started)
}

/// `git pull --rebase`'s refusal with `submodule.recurse` (#1411): HEAD's commits since
/// `upstream` (a ref) and its [`fork_point`] record a submodule change.
pub(crate) fn refuse_submodule_commits(
    repo: &Repository,
    upstream: &str,
) -> Result<(), crate::submodule::SubmoduleCommitsToRebase> {
    if !crate::submodule_recurse::enabled(repo) {
        return Ok(());
    }
    let ids = repo
        .revparse_single(upstream)
        .and_then(|object| object.peel_to_commit())
        .map(|commit| commit.id())
        .and_then(|onto| {
            let head = repo.head()?.peel_to_commit()?.id();
            Ok((onto, fork_point(repo, upstream, head)?))
        });
    match ids {
        Ok((onto, fork)) => {
            crate::submodule_recurse::refuse_local_submodule_commits(repo, onto, fork)
        }
        // The rebase reports what it can't read.
        Err(_) => Ok(()),
    }
}

/// The commits `git pull --rebase` replays onto `onto`, oldest first, every one a pick: those
/// reachable from HEAD and not from `onto` or its [`fork_point`], merges left out, in git's
/// order.
pub fn pull_rebase_plan(
    repo: &Repository,
    onto: &str,
) -> Result<Vec<RebasePlanEntry>, RebaseError> {
    let onto_id = repo.revparse_single(onto)?.peel_to_commit()?.id();
    let head = repo.head()?.peel_to_commit()?.id();
    let fork = fork_point(repo, onto, head)?;
    let mut plan = Vec::new();
    for id in replay_order(repo, head, onto_id, fork)? {
        if repo.find_commit(id)?.parent_count() > 1 {
            continue;
        }
        plan.push(RebasePlanEntry {
            commit_id: id.to_string(),
            action: RebaseAction::Pick,
            combined_message: None,
        });
    }
    Ok(plan)
}

/// git's `merge-base --fork-point <upstream> HEAD` (`commit.c` `get_fork_point`), which
/// `git pull --rebase` replays from: of the commits `upstream`'s reflog names (the first entry's
/// old one and each entry's new one; the tip without a reflog), the one that is the only best
/// common ancestor of `head` and all of them. `None` when there is none, or `upstream` isn't a
/// ref: the replay then starts from the merge base, as git's does.
fn fork_point(repo: &Repository, upstream: &str, head: Oid) -> Result<Option<Oid>, git2::Error> {
    let Ok(reference) = repo.resolve_reference_from_short_name(upstream) else {
        return Ok(None);
    };
    let Ok(name) = reference.name().map(str::to_string) else {
        return Ok(None);
    };
    let mut named = Vec::new();
    let reflog = repo.reflog(&name)?;
    // libgit2 lists the newest entry first.
    for (index, entry) in reflog
        .iter()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .enumerate()
    {
        if index == 0 {
            named.push(entry.id_old());
        }
        named.push(entry.id_new());
    }
    if named.is_empty() {
        named.push(reference.peel_to_commit()?.id());
    }
    let mut entries: Vec<Oid> = Vec::new();
    for id in named {
        if !id.is_zero() && !entries.contains(&id) && repo.find_commit(id).is_ok() {
            entries.push(id);
        }
    }
    let mut bases: Vec<Oid> = Vec::new();
    for entry in &entries {
        let found = match repo.merge_bases(head, *entry) {
            Ok(found) => found,
            Err(error) if error.code() == git2::ErrorCode::NotFound => continue,
            Err(error) => return Err(error),
        };
        for base in found.iter() {
            if !bases.contains(base) {
                bases.push(*base);
            }
        }
    }
    let mut best = Vec::new();
    for base in &bases {
        let mut redundant = false;
        for other in &bases {
            if other != base && repo.graph_descendant_of(*other, *base)? {
                redundant = true;
                break;
            }
        }
        if !redundant {
            best.push(*base);
        }
    }
    Ok(match best.as_slice() {
        [only] if entries.contains(only) => Some(*only),
        _ => None,
    })
}

/// The commits reachable from `head` and not from `onto` (nor from `fork`), oldest first, in
/// the order of git's `rev-list --reverse --topo-order` (`sort_in_topological_order` with
/// `REV_SORT_IN_GRAPH_ORDER`): a commit is listed once all its children are, and of a merge's
/// parents the last one's line comes first, so after `--reverse` the first parent's line is
/// replayed first.
fn replay_order(
    repo: &Repository,
    head: Oid,
    onto: Oid,
    fork: Option<Oid>,
) -> Result<Vec<Oid>, git2::Error> {
    let mut walk = repo.revwalk()?;
    walk.push(head)?;
    walk.hide(onto)?;
    if let Some(fork) = fork {
        walk.hide(fork)?;
    }
    let mut parents: HashMap<Oid, Vec<Oid>> = HashMap::new();
    for id in walk {
        let id = id?;
        parents.insert(id, repo.find_commit(id)?.parent_ids().collect());
    }
    let mut children: HashMap<Oid, usize> = parents.keys().map(|id| (*id, 0)).collect();
    for list in parents.values() {
        for parent in list {
            if let Some(count) = children.get_mut(parent) {
                *count += 1;
            }
        }
    }
    let mut stack = vec![head];
    let mut newest_first = Vec::with_capacity(parents.len());
    while let Some(id) = stack.pop() {
        let Some(list) = parents.get(&id) else {
            continue;
        };
        for parent in list {
            if let Some(count) = children.get_mut(parent) {
                *count -= 1;
                if *count == 0 {
                    stack.push(*parent);
                }
            }
        }
        newest_first.push(id);
    }
    newest_first.reverse();
    Ok(newest_first)
}

/// `git pull --rebase=merges`: replays the branch onto `onto` keeping its merge commits, as
/// `git rebase --rebase-merges --onto <onto> <fork point>` does: each commit reachable from HEAD
/// and not from `onto` or its fork point (#1400) is replayed on its replayed parents (`onto` for
/// a parent outside), a merge is merged again from its replayed parents with its own message and
/// author, and a commit `onto` already has (a cherry-pick) or that becomes empty is left out. Commits whose parents didn't change are kept.
///
/// Every new commit is made before anything else changes; the branch then moves to the new tip
/// and the work tree is checked out from it. Refuses, changing nothing: a step that conflicts
/// (it can't pause like a pick; merge instead, or run `git pull`), a merge of a commit `onto`
/// already has or of more than two parents, and what `start_rebase` refuses (local changes, an
/// operation in progress, a detached HEAD, a failing `pre-rebase`; with `rebase.autoStash` the
/// local changes are stashed and put back after). Commits are signed as a rebase signs them.
/// Runs `pre-rebase <upstream id>` (unless `hooks.no_verify`) and `post-rewrite rebase`, as
/// `git pull --rebase=merges` does (#1360).
pub fn rebase_merges(
    repo: &Repository,
    onto: &str,
    hooks: HookOptions<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    refuse_submodule_commits(repo, onto)?;
    // `rebase.autoStash` (#1332): this rebase never pauses, so the changes come back at once.
    let file = crate::autostash::rebase_file(repo);
    let stashed = crate::autostash::wanted(repo, crate::autostash::Setting::Rebase)
        && crate::autostash::create(repo, &file)?.is_some();
    let rebased = rebase_merges_clean(repo, onto, hooks);
    if stashed {
        crate::autostash::apply(repo, &file)?;
    }
    let rebased = rebased?;
    // As `git pull --rebase=merges` once the rebase is done (#1411).
    crate::submodule_recurse::update_after_pull(repo, true)?;
    Ok(rebased)
}

/// `rebase_merges` once any autostash is made.
fn rebase_merges_clean(
    repo: &Repository,
    onto: &str,
    mut hooks: HookOptions<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    crate::valueless_setting::refuse_for_merge::<RebaseError>(repo)?;
    crate::repo::check_no_terminal_rebase(repo)?;
    if let Some(kind) = crate::repo::paused_operation(repo) {
        return Err(RebaseError::OperationPaused(kind));
    }
    crate::pick::check_no_terminal_sequence(repo).map_err(RebaseError::TerminalSequence)?;
    if repo.head_detached()? {
        return Err(RebaseError::InvalidPlan(
            "cannot start a rebase while HEAD is already detached — check out a branch first"
                .to_string(),
        ));
    }
    let changes = crate::rebase::local_changes(repo)?;
    if !changes.is_empty() {
        return Err(RebaseError::LocalChanges { paths: changes });
    }

    let onto_commit = repo.revparse_single(onto)?.peel_to_commit()?;
    let onto_id = onto_commit.id();
    let head_ref = repo.head()?;
    let branch_ref = head_ref.name()?.to_string();
    let original_tip = head_ref.peel_to_commit()?.id();
    drop(head_ref);
    if original_tip == onto_id {
        return Ok(RebaseStepResult::Done);
    }
    crate::rebase::run_pre_rebase(repo, &onto_id.to_string(), &mut hooks)?;
    // The branch tip, as `git rebase` writes it when it starts (#1355).
    crate::orig_head::record(repo)?;

    let fork = fork_point(repo, onto, original_tip)?;
    let order = replay_order(repo, original_tip, onto_id, fork)?;
    let replayed: HashSet<Oid> = order.iter().copied().collect();
    let dropped = cherry_picked(repo, &order, onto_id, original_tip)?;
    let committer = crate::identity::committer(repo)?;
    // Each replayed commit's new id (for one left out: what stands in its place).
    let mut new_ids: HashMap<Oid, Oid> = HashMap::new();
    // The commits that became empty and were left out: `post-rewrite` doesn't list them.
    let mut left_out: HashSet<Oid> = HashSet::new();
    // The commits made, each one `post-commit` once the branch moved (#1368).
    let mut made = 0;
    for id in &order {
        let commit = repo.find_commit(*id)?;
        let parents: Vec<Oid> = commit
            .parent_ids()
            .map(|parent| match replayed.contains(&parent) {
                true => new_ids[&parent],
                false => onto_id,
            })
            .collect();
        let refuse = |why: &str| {
            Err(RebaseError::InvalidPlan(format!(
                "pull.rebase=merges: {} \"{}\" {why}, which Browsitory can't replay. Nothing \
                 changed. Pull with merge instead, or run git pull in a terminal.",
                &id.to_string()[..7],
                crate::message_text::summary(&commit),
            )))
        };
        if parents.iter().copied().eq(commit.parent_ids()) {
            new_ids.insert(*id, *id);
            continue;
        }
        if dropped.contains(id) {
            new_ids.insert(*id, parents[0]);
            continue;
        }
        let (tree, parent_commits) = if commit.parent_count() > 1 {
            if commit.parent_count() > 2 {
                return refuse("merges more than two branches");
            }
            if commit
                .parent_ids()
                .skip(1)
                .any(|parent| !replayed.contains(&parent))
            {
                return refuse("merges a commit the upstream already has");
            }
            let ours = repo.find_commit(parents[0])?;
            let theirs = repo.find_commit(parents[1])?;
            if ours.id() == theirs.id() || repo.graph_descendant_of(ours.id(), theirs.id())? {
                return refuse("merges nothing new once replayed");
            }
            let mut index = repo.merge_commits(&ours, &theirs, None)?;
            if index.has_conflicts() {
                return refuse("conflicts when merged again");
            }
            let tree = repo.find_tree(index.write_tree_to(repo)?)?;
            (tree, vec![ours, theirs])
        } else {
            let base = repo.find_commit(parents[0])?;
            let mut index = repo.cherrypick_commit(&commit, &base, 0, None)?;
            if index.has_conflicts() {
                return refuse("conflicts when replayed");
            }
            let tree = repo.find_tree(index.write_tree_to(repo)?)?;
            let started_empty = commit
                .parents()
                .next()
                .is_some_and(|parent| parent.tree_id() == commit.tree_id());
            if tree.id() == base.tree_id() && !started_empty {
                new_ids.insert(*id, base.id());
                left_out.insert(*id);
                continue;
            }
            (tree, vec![base])
        };
        let parent_refs: Vec<&git2::Commit<'_>> = parent_commits.iter().collect();
        let new_id = crate::commit::create_signed_reporting(
            repo,
            &mut hooks,
            None,
            &crate::message_text::author(&commit)?,
            &committer,
            // In UTF-8, as git replays it (#1149).
            &crate::message_text::message(&commit),
            &tree,
            &parent_refs,
        )?;
        new_ids.insert(*id, new_id);
        made += 1;
    }

    // A branch behind `onto` replays nothing and moves to it, as git fast-forwards it.
    let new_tip = repo.find_commit(new_ids.get(&original_tip).copied().unwrap_or(onto_id))?;
    check_out(repo, &new_tip)?;
    let branch = branch_ref
        .strip_prefix("refs/heads/")
        .unwrap_or(&branch_ref)
        .to_string();
    repo.reference_matching(
        &branch_ref,
        new_tip.id(),
        true,
        original_tip,
        &format!("rebase (finish): {branch_ref} onto {onto_id}"),
    )
    .map_err(|error| {
        let error = match error.code() {
            git2::ErrorCode::Modified => RebaseError::BranchMoved { branch },
            _ => error.into(),
        };
        // HEAD is still on the branch: its files come back (#1542).
        crate::rebase::put_back_heads_tree(repo, error, &branch_ref)
    })?;
    let rewritten: Vec<(Oid, Oid)> = todo_order(repo, &order, &replayed, original_tip)?
        .into_iter()
        .filter(|id| !dropped.contains(id) && !left_out.contains(id))
        .map(|id| (id, new_ids[&id]))
        .collect();
    // git's sequencer runs these as it detaches at `onto` and makes each commit; this rebase
    // makes its commits in memory first, so they run in that order once the branch moved.
    crate::hooks::run_post_checkout(repo, original_tip, onto_id, &mut hooks);
    for _ in 0..made {
        crate::commit::run_post_commit(repo, &mut hooks);
    }
    crate::hooks::run_post_rewrite(repo, "rebase", &rewritten, &mut hooks);
    Ok(RebaseStepResult::Done)
}

/// The commits of `order` in the order `git rebase --rebase-merges` replays them
/// (`make_script_with_merges`): for each merged side branch, oldest merge first, its
/// first-parent line not listed yet, oldest first; then HEAD's own first-parent line.
fn todo_order(
    repo: &Repository,
    order: &[Oid],
    replayed: &HashSet<Oid>,
    tip: Oid,
) -> Result<Vec<Oid>, git2::Error> {
    let mut tips = Vec::new();
    for id in order {
        // A tip listed twice, or outside the replayed commits, lists nothing (below).
        tips.extend(repo.find_commit(*id)?.parent_ids().skip(1));
    }
    tips.push(tip);
    let mut shown: HashSet<Oid> = HashSet::new();
    let mut listed = Vec::with_capacity(order.len());
    for branch_tip in tips {
        let mut line = Vec::new();
        let mut current = Some(branch_tip);
        while let Some(id) = current {
            if !replayed.contains(&id) || shown.contains(&id) {
                break;
            }
            shown.insert(id);
            line.push(id);
            current = repo.find_commit(id)?.parent_ids().next();
        }
        line.reverse();
        listed.extend(line);
    }
    Ok(listed)
}

/// The non-merge commits of `order` whose change `onto` already has (`git rebase` leaves them
/// out, as `rebase::start_rebase` does).
fn cherry_picked(
    repo: &Repository,
    order: &[Oid],
    onto: Oid,
    tip: Oid,
) -> Result<HashSet<Oid>, RebaseError> {
    let mut picks = Vec::new();
    for id in order {
        if repo.find_commit(*id)?.parent_count() <= 1 {
            picks.push(RebasePlanEntry {
                commit_id: id.to_string(),
                action: RebaseAction::Pick,
                combined_message: None,
            });
        }
    }
    let mut dropped = HashSet::new();
    for entry in crate::rebase::leave_out_upstream(repo, picks, onto, tip)? {
        if entry.action == RebaseAction::Drop {
            dropped.insert(Oid::from_str(&entry.commit_id)?);
        }
    }
    Ok(dropped)
}

/// Checks out `tip` over HEAD's tree, which the work tree matches (no local changes): with the
/// guards `start_rebase` checks out with, and rolled back when it stops part-way.
fn check_out(repo: &Repository, tip: &git2::Commit<'_>) -> Result<(), RebaseError> {
    let tree = tip.tree()?;
    crate::worktree_guard::refuse_case_pair::<RebaseError, &str>(
        repo,
        Some(&crate::worktree_guard::GuardSource::Tree(&tree)),
        None,
    )?;
    crate::worktree_guard::refuse_linked_folders::<RebaseError>(
        repo,
        &[crate::worktree_guard::Incoming::Checkout(&tree)],
    )?;
    crate::outside_cone::around(repo, crate::outside_cone::Outcome::Tree(&tree), || {
        let written = crate::partial_checkout::Written::default();
        let mut checkout = git2::build::CheckoutBuilder::new();
        let filters = written.record(repo, &mut checkout);
        repo.checkout_tree(tip.as_object(), Some(&mut checkout))
            .map_err(|error| {
                let restored = crate::partial_checkout::roll_back(repo, &written);
                crate::partial_checkout::report::<RebaseError>(
                    repo,
                    restored,
                    crate::HeldDuring::RolledBack,
                    error,
                )
            })?;
        Ok::<_, RebaseError>(filters.check()?)
    })
}
