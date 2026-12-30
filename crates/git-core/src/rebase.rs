use crate::hooks::HookOptions;
use git2::{Repository, Sort};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RebaseError {
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
    /// A file to write uses an external filter driver (#1063); nothing changed.
    #[error(transparent)]
    ExternalFilter(#[from] crate::ExternalFilter),
    #[error("invalid rebase plan: {0}")]
    InvalidPlan(String),
    #[error("no rebase is currently in progress")]
    NotRebasing,
    #[error(
        "HEAD moved out from under the in-progress rebase (expected {expected}, found {actual}) \
         — something else (a branch switch, an external git command) moved it; abort the rebase \
         and start over"
    )]
    HeadMoved { expected: String, actual: String },
    #[error("{0}")]
    Sign(#[from] crate::signing::SignError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    LinkedFolder(#[from] crate::LinkedFolder),
    #[error(transparent)]
    CaseCollision(#[from] crate::CaseCollision),
    /// `core.ignorecase` is on and the checkout includes two paths that differ only in case
    /// (#403); nothing was changed.
    #[error(transparent)]
    CasePair(#[from] crate::CasePair),
    /// `core.ignorecase` is on and the step's result holds two paths that differ only in case
    /// which HEAD doesn't (#522): the index would keep only one. Nothing the step would write
    /// was written.
    #[error(transparent)]
    CasePairBroughtIn(#[from] crate::CasePairBroughtIn),
    /// libgit2 merged a file and a folder of the same name without a conflict; nothing the
    /// step would write was written (#410).
    #[error(transparent)]
    FileFolderConflict(#[from] crate::FileFolderConflict),
    /// `core.ignorecase` can't be read, so the case-collision check can't run (#225).
    #[error(transparent)]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    /// Windows: a checkout stopped at a file another program holds open (#303).
    #[error(transparent)]
    HeldOpen(#[from] crate::HeldOpen),
    #[error(
        "Another merge, cherry-pick or revert is in progress. Finish or abort it before \
         continuing the rebase."
    )]
    OperationInProgress,
    #[error(transparent)]
    Merge(#[from] crate::merge::MergeError),
    /// A `git cherry-pick A B C` / `git revert A B` started in a terminal is paused between
    /// steps (#258, D5-A).
    #[error("{}", crate::pick::terminal_sequence_refusal(*.0))]
    TerminalSequence(crate::pick::SequenceKind),
    /// A `git rebase` or `git am` started in a terminal isn't finished (#263).
    #[error(transparent)]
    TerminalRebase(#[from] crate::repo::TerminalRebaseInProgress),
    /// `start_rebase` while git has a merge, cherry-pick or revert paused (#265).
    #[error("{}", paused_operation_message(*.0))]
    OperationPaused(crate::repo::OperationKind),
    /// `branch` is the short name.
    #[error("{branch} moved since the rebase started. Abort the rebase and start again.")]
    BranchMoved { branch: String },
    #[error("{branch} no longer exists. Abort the rebase.")]
    BranchMissing { branch: String },
    /// Tracked local changes, sorted by path (#170). A rebase's rollback and Abort check out
    /// the branch with force, so it only starts from a clean tracked tree, as `git rebase` does.
    #[error("{}", local_changes_message(paths))]
    LocalChanges { paths: Vec<String> },
    /// Continue was given a message for the paused step that is empty or only whitespace
    /// (#882); nothing was changed.
    #[error("The commit message is empty. Write a message, then continue.")]
    EmptyMessage,
    /// Fold staged changes with nothing staged (#883).
    #[error("Nothing is staged. Stage the changes to fold in first.")]
    NothingStaged,
    /// Fold staged changes with unstaged changes to tracked files, sorted by path (#883): the
    /// rebase would discard them on Abort, as for any rebase.
    #[error("{}", unstaged_changes_message(paths))]
    UnstagedChanges { paths: Vec<String> },
    /// Commit part (#884) when the rebase isn't stopped at an Edit step; nothing was changed.
    #[error("The rebase isn't stopped to edit a commit.")]
    NotEditing,
    /// Continue at an edit stop with changes not staged (#884), sorted by path: the caller asks
    /// whether to commit or discard them (`EditRest`). Nothing was changed.
    #[error("{}", rest_left_message(paths))]
    RestLeft { paths: Vec<String> },
    /// Commit part (#884) with nothing staged; nothing was changed.
    #[error("Nothing is staged. Stage the changes for this part first.")]
    NothingStagedForPart,
    /// Commit part (#884) at a commit that squash or fixup steps are folded into: the group
    /// would fold the parts back into one commit.
    #[error(
        "This commit is followed by squash or fixup steps, so it can't be split. Abort the \
         rebase and plan it without them."
    )]
    SplitInGroup,
    /// Committing or discarding an edit stop's rest failed (#884).
    #[error(transparent)]
    Stage(#[from] crate::stage::StageError),
    /// A setting written without a value that libgit2 would crash on (#1182); nothing
    /// changed.
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
    /// Stashing the local changes for `rebase.autoStash`, or putting them back, failed (#1332).
    #[error(transparent)]
    Stash(#[from] crate::stash::StashError),
    /// The `pre-rebase` hook failed or couldn't start (#1360): nothing changed. `output` is
    /// what the user sees.
    #[error("The {hook} hook refused the rebase.")]
    HookFailed { hook: String, output: String },
    /// The `pre-rebase` hook was cancelled; nothing changed.
    #[error("{0}")]
    Hook(#[from] crate::hooks::HookError),
    /// A pull's rebase with `submodule.recurse`: local commits record a submodule change
    /// (#1411); nothing changed.
    #[error(transparent)]
    SubmoduleCommits(#[from] crate::submodule::SubmoduleCommitsToRebase),
    /// A pull's rebase is done, but `submodule.recurse` couldn't move every submodule (#1411).
    #[error(transparent)]
    SubmodulesNotUpdated(#[from] crate::submodule::SubmodulesNotUpdated),
    /// Continue would apply its step over uncommitted changes that aren't the step's (#1542);
    /// nothing changed.
    #[error("{}", changes_in_the_way_message(paths))]
    ChangesInTheWay { paths: Vec<String> },
    /// An operation failed and undoing it failed too (#1542): both reasons, `undoing` naming
    /// what failed second and `left` what that leaves the user with.
    #[error(
        "{} {undoing} failed too: {} {left}",
        sentence(error),
        sentence(rollback)
    )]
    RollbackFailed {
        #[source]
        error: Box<RebaseError>,
        rollback: Box<RebaseError>,
        undoing: String,
        left: String,
    },
    /// A started rebase failed and isn't back on its branch: rolling back would
    /// force-check-out over a moved branch (its `finish` failed, which may already have moved
    /// it, or the branch moved during the start, #1539) or drop a commit someone else made on
    /// the detached HEAD (#1546), or the rollback failed as well (`error` is then a
    /// `RollbackFailed`, #1542). The rebase stays paused at `state`, so the
    /// caller keeps it for Continue (which retries) or Abort, as `git rebase` stays in progress.
    #[error("{error}")]
    StillPaused {
        #[source]
        error: Box<RebaseError>,
        state: Box<RebaseState>,
    },
}

/// `error`'s text, ended with a full stop.
pub(crate) fn sentence(error: &impl std::fmt::Display) -> String {
    let text = error.to_string();
    if text.ends_with('.') {
        text
    } else {
        format!("{text}.")
    }
}

/// The refusal copy for [`RebaseError::ChangesInTheWay`].
fn changes_in_the_way_message(paths: &[String]) -> String {
    let first = paths.first().map(String::as_str).unwrap_or("");
    let which = match paths.len() {
        0 | 1 => first.to_string(),
        2 => format!("{first} and 1 other file"),
        n => format!("{first} and {} other files", n - 1),
    };
    format!(
        "You have uncommitted changes to {which} that belong to no step of the rebase. Discard \
         them, then continue, or abort the rebase."
    )
}

/// The refusal copy for [`RebaseError::RestLeft`]: the first path, and how many others there are.
fn rest_left_message(paths: &[String]) -> String {
    const ADVICE: &str = "Commit or discard them, then continue.";
    let first = paths.first().map(String::as_str).unwrap_or("");
    match paths.len() {
        0 | 1 => format!("{first} has changes that aren't staged. {ADVICE}"),
        2 => format!("{first} and 1 other file have changes that aren't staged. {ADVICE}"),
        n => format!(
            "{first} and {} other files have changes that aren't staged. {ADVICE}",
            n - 1
        ),
    }
}

/// What Continue does with an edit stop's rest (#884): the changes not staged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditRest {
    /// Stage it and commit it with the step (the last part).
    Commit,
    /// Throw it away, leaving it out of the history.
    Discard,
}

/// The refusal copy for [`RebaseError::UnstagedChanges`].
fn unstaged_changes_message(paths: &[String]) -> String {
    const ADVICE: &str = "Stage or stash them before folding staged changes into a commit.";
    let first = paths.first().map(String::as_str).unwrap_or("");
    match paths.len() {
        0 | 1 => format!("You have unstaged changes to {first}. {ADVICE}"),
        2 => format!("You have unstaged changes to {first} and 1 other file. {ADVICE}"),
        n => format!(
            "You have unstaged changes to {first} and {} other files. {ADVICE}",
            n - 1
        ),
    }
}

/// The refusal copy for [`RebaseError::OperationPaused`] (#265).
fn paused_operation_message(kind: crate::repo::OperationKind) -> String {
    let noun = match kind {
        crate::repo::OperationKind::Merge => "merge",
        crate::repo::OperationKind::CherryPick => "cherry-pick",
        crate::repo::OperationKind::Revert => "revert",
    };
    format!("A {noun} is in progress. Commit or abort it before starting a rebase.")
}

/// The refusal copy for [`RebaseError::LocalChanges`] (decision D2-A): the first path, and how
/// many others there are.
fn local_changes_message(paths: &[String]) -> String {
    const ADVICE: &str = "Commit or stash them before starting a rebase.";
    let first = paths.first().map(String::as_str).unwrap_or("");
    match paths.len() {
        0 | 1 => format!("You have uncommitted changes to {first}. {ADVICE}"),
        2 => format!("You have uncommitted changes to {first} and 1 other file. {ADVICE}"),
        n => format!(
            "You have uncommitted changes to {first} and {} other files. {ADVICE}",
            n - 1
        ),
    }
}

/// Tracked local changes a rebase would discard on rollback or Abort: any staged change, and
/// any unstaged change to a tracked file (modified, deleted, type change, conflicted), sorted by
/// path. Untracked and ignored files are not counted (git doesn't either; onto's checkout
/// refuses an untracked file in its way). Submodule changes are ignored, as `git rebase`
/// ignores them. A skip-worktree file counts when it exists and its content differs from the
/// index ([`crate::index_marks::edited_skip_worktree`]); libgit2's status hides that edit but would report a
/// sparse checkout's missing file, which git (and a forced checkout, which recreates it) don't
/// mind.
pub(crate) fn local_changes(repo: &Repository) -> Result<Vec<String>, RebaseError> {
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(false)
        .include_ignored(false)
        .exclude_submodules(true)
        .renames_head_to_index(false);
    let staged = git2::Status::INDEX_NEW
        | git2::Status::INDEX_MODIFIED
        | git2::Status::INDEX_DELETED
        | git2::Status::INDEX_RENAMED
        | git2::Status::INDEX_TYPECHANGE
        | git2::Status::CONFLICTED;
    let unstaged = git2::Status::WT_MODIFIED
        | git2::Status::WT_DELETED
        | git2::Status::WT_TYPECHANGE
        | git2::Status::WT_RENAMED;
    let (skip_worktree, mut paths) = crate::index_marks::edited_skip_worktree::<RebaseError>(repo)?;
    paths.extend(
        repo.statuses(Some(&mut options))?
            .iter()
            .filter(|entry| {
                let path = entry.path_bytes();
                let tracked = if skip_worktree.contains(path) {
                    staged
                } else {
                    staged | unstaged
                };
                entry.status().intersects(tracked)
            })
            .map(|entry| String::from_utf8_lossy(entry.path_bytes()).into_owned()),
    );
    paths.sort();
    paths.dedup();
    Ok(paths)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebasePlanCommit {
    pub id: String,
    pub short_id: String,
    pub summary: String,
    pub author_name: String,
    pub timestamp: i64,
    /// A merge commit (#982): the plan replays first parents only, so it can't be replayed.
    pub merge: bool,
}

pub fn commits_since(repo: &Repository, onto: &str) -> Result<Vec<RebasePlanCommit>, RebaseError> {
    let onto_oid = repo.revparse_single(onto)?.peel_to_commit()?.id();

    let mut revwalk = repo.revwalk()?;
    revwalk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
    revwalk.push_head()?;
    revwalk.hide(onto_oid)?;
    // First-parent only: a rebase replays a linear sequence of commits, so a merge commit's
    // second-parent side must not be pulled into the plan as a flat run of unrelated commits.
    // The merge commit itself still shows up here (`--first-parent` includes it) — that's
    // deliberate: `validate_plan` rejects a plan containing one with an explicit error rather
    // than silently dropping it (which would lose the merged side's content from the replay).
    revwalk.simplify_first_parent()?;

    let mailmap = crate::mailmap::Mailmap::load(repo);
    let mut commits = Vec::new();
    for oid_result in revwalk {
        let oid = oid_result?;
        let commit = repo.find_commit(oid)?;
        let id = oid.to_string();
        commits.push(RebasePlanCommit {
            short_id: id[..7].to_string(),
            id,
            summary: crate::message_text::summary(&commit),
            author_name: mailmap.identity(&commit, &commit.author()).0,
            timestamp: commit.time().seconds(),
            merge: commit.parent_count() > 1,
        });
    }
    // `revwalk` yields newest-first; the plan wants oldest-first, matching actual replay order.
    commits.reverse();
    Ok(commits)
}

use git2::Oid;

use crate::merge::conflict_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebaseAction {
    Pick,
    Reword { message: String },
    Edit,
    Squash,
    Fixup,
    Drop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebasePlanEntry {
    pub commit_id: String,
    pub action: RebaseAction,
    pub combined_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebaseStepResult {
    Conflicted { files: Vec<String> },
    PausedForEdit,
    Advanced,
    Done,
}

/// Why a rebase is stopped. `Conflict` and `Edit` mean the current step was applied to the
/// index (`CHERRY_PICK_HEAD` written); `Error` means a step (or `finish`) failed, so the step at
/// `cursor` is not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebaseStop {
    Conflict,
    Edit,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RebaseProgress {
    pub current_step: usize,
    pub total_steps: usize,
}

/// A paused rebase. Plain data, so `repo-service` can persist it and rebuild it after a
/// restart; whether it still matches the repository is `rebase_health`'s job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebaseState {
    pub plan: Vec<RebasePlanEntry>,
    /// Index of the stopped entry; `plan.len()` after a failed `finish`.
    pub cursor: usize,
    /// `refs/heads/<name>`: the branch being rebased, moved only by `finish`.
    pub original_branch_ref: String,
    /// The branch tip when the rebase started; `finish` refuses when the branch moved.
    pub original_tip: Oid,
    pub onto: Oid,
    pub group_start_parent: Option<Oid>,
    /// The OID this crate last moved `HEAD` to (the initial detach, then each landed step or
    /// group collapse). `rebase_continue` refuses to run when the real `HEAD` has drifted from
    /// it — e.g. because something else switched branches on the same repo mid-pause — since
    /// continuing would commit the rebased step onto whatever ref happened to be checked out.
    pub expected_head: Oid,
    pub stop: RebaseStop,
    /// Fold staged changes (#883): the branch tip before the fold committed the staged changes
    /// (as `original_tip`, the fixup commit). Abort puts the branch back here with the changes
    /// staged again. `None` for any other rebase.
    pub fold_base: Option<Oid>,
    /// Split a commit (#884): how many parts of the commit at an edit stop were committed with
    /// `rebase_commit_part`; 0 at any other stop.
    pub split_parts: usize,
    /// The branches `rebase.updateRefs` moves when the rebase finishes (#1333).
    pub update_refs: Vec<UpdateRef>,
    /// Each rewritten commit and the commit it became, in the order the steps landed, for
    /// `post-rewrite rebase` when the rebase finishes (#1360).
    pub rewritten: Vec<(Oid, Oid)>,
}

/// A local branch at one of the rebased commits (a stacked branch) that the rebase moves to the
/// rewritten commit when it finishes, as git's `update-ref` todo line does (#1333).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRef {
    /// `refs/heads/<name>`.
    pub name: String,
    /// Where it pointed when the rebase started; `finish` moves it only from there.
    pub before: Oid,
    /// The plan entry after which it takes HEAD; `None` before the first, at `onto`.
    pub step: Option<usize>,
    /// The commit it moves to, once its step is done.
    pub after: Option<Oid>,
}

impl RebaseState {
    /// 1-indexed number of the plan entry currently in flight, for a "Step N of M" display —
    /// the first pause reports step 1, not 0. Clamped to `total_steps` so a state whose cursor
    /// has run past the end (a failed `finish`) still reports "N of N" rather than N+1.
    pub fn progress(&self) -> RebaseProgress {
        RebaseProgress {
            current_step: (self.cursor + 1).min(self.plan.len()),
            total_steps: self.plan.len(),
        }
    }

    pub fn current_step(&self) -> usize {
        self.progress().current_step
    }

    pub fn total_steps(&self) -> usize {
        self.progress().total_steps
    }
}

fn validate_plan(repo: &Repository, plan: &[RebasePlanEntry]) -> Result<(), RebaseError> {
    // A merge commit can't be replayed by `Repository::cherrypick` (libgit2 errors with
    // "mainline branch is not specified but ... is a merge commit"), and the rebase model here is
    // first-parent-only anyway. Reject the plan up front — before `start_rebase` detaches HEAD —
    // rather than letting `advance` blow up mid-flight.
    for entry in plan {
        if matches!(entry.action, RebaseAction::Drop) {
            continue;
        }
        let commit = repo.find_commit(Oid::from_str(&entry.commit_id)?)?;
        if commit.parent_count() > 1 {
            return Err(RebaseError::InvalidPlan(format!(
                "{} is a merge commit — merge commits cannot be rebased (drop it from the plan \
                 or pick a different starting point)",
                &entry.commit_id[..7.min(entry.commit_id.len())]
            )));
        }
    }

    // Look past any leading `Drop` entries — a plan like `[Drop, Squash]` has no earlier entry
    // for the `Squash` to combine into either, since `Drop` never lands a commit.
    if let Some(first_non_drop) = plan
        .iter()
        .find(|e| !matches!(e.action, RebaseAction::Drop))
    {
        if matches!(
            first_non_drop.action,
            RebaseAction::Squash | RebaseAction::Fixup
        ) {
            return Err(RebaseError::InvalidPlan(
                "the first non-Drop entry cannot be Squash or Fixup — there is no preceding \
                 commit in the plan for it to combine into"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

pub fn start_rebase(
    repo: &Repository,
    onto: &str,
    plan: Vec<RebasePlanEntry>,
) -> Result<(RebaseState, RebaseStepResult), RebaseError> {
    start_rebase_with(repo, onto, plan, HookOptions::default())
}

/// `start_rebase` with a cancel check and a reporter for the hooks and the signing program
/// (#151). A rebase runs git's `pre-rebase <onto>` before it changes anything, which refuses
/// it when it fails (`RebaseError::HookFailed`; `hooks.no_verify` skips it, as
/// `git rebase --no-verify`), and `post-rewrite rebase` once it is done (#1360); no commit
/// hooks. While a step's commit is signed the reporter sees the `"signing"` pseudo-hook, as for
/// a commit; a cancel stops the signer (`RebaseError::Sign(Cancelled)`), and the rebase is
/// rolled back as after any other failed step.
///
/// With `rebase.autoStash` the tracked local changes are stashed first and put back when the
/// rebase is over (done here, refused or rolled back; else on its Continue or Abort), as
/// `git rebase` does (#1332, `autostash`).
pub fn start_rebase_with(
    repo: &Repository,
    onto: &str,
    plan: Vec<RebasePlanEntry>,
    hooks: HookOptions<'_>,
) -> Result<(RebaseState, RebaseStepResult), RebaseError> {
    start_rebase_from(repo, onto, plan, hooks, onto)
}

/// `start_rebase_with`, `pre-rebase` getting `upstream` (`git pull --rebase` passes the
/// upstream's id where `git rebase <onto>` passes `<onto>` as typed).
pub(crate) fn start_rebase_from(
    repo: &Repository,
    onto: &str,
    plan: Vec<RebasePlanEntry>,
    hooks: HookOptions<'_>,
    upstream: &str,
) -> Result<(RebaseState, RebaseStepResult), RebaseError> {
    let file = crate::autostash::rebase_file(repo);
    let stashed = crate::autostash::wanted(repo, crate::autostash::Setting::Rebase)
        && crate::autostash::create(repo, &file)?.is_some();
    let started = start_clean_rebase(repo, onto, plan, hooks, upstream);
    let paused = matches!(started, Ok((_, ref step)) if *step != RebaseStepResult::Done)
        || matches!(started, Err(RebaseError::StillPaused { .. }));
    if stashed && !paused {
        crate::autostash::apply(repo, &file)?;
    }
    started
}

/// `start_rebase_from` once any autostash is made.
fn start_clean_rebase(
    repo: &Repository,
    onto: &str,
    plan: Vec<RebasePlanEntry>,
    mut hooks: HookOptions<'_>,
    upstream: &str,
) -> Result<(RebaseState, RebaseStepResult), RebaseError> {
    crate::valueless_setting::refuse_for_merge::<RebaseError>(repo)?;
    // Any operation in progress first, named (#265): a terminal rebase or `git am` (#263), a
    // paused merge, cherry-pick or revert, then a terminal cherry-pick or revert list, which
    // goes on after the rebase, on top of whatever it left (#258, D5-A). A terminal bisect is
    // no operation in progress (#250).
    crate::repo::check_no_terminal_rebase(repo)?;
    if let Some(kind) = crate::repo::paused_operation(repo) {
        return Err(RebaseError::OperationPaused(kind));
    }
    crate::pick::check_no_terminal_sequence(repo).map_err(RebaseError::TerminalSequence)?;
    validate_plan(repo, &plan)?;

    // `Reference::name()` returns `Ok("HEAD")` for a detached HEAD — it only errors on a
    // non-UTF-8 name — so it can't be used to detect "not on a branch". Check explicitly instead;
    // without this, `finish()` would move the literal `HEAD` ref rather than a real branch ref,
    // silently stranding every rebased commit as unreachable with no error surfaced.
    if repo.head_detached()? {
        return Err(RebaseError::InvalidPlan(
            "cannot start a rebase while HEAD is already detached — check out a branch first"
                .to_string(),
        ));
    }

    // The rollback below and Abort force-check-out the whole branch, which with
    // `core.ignorecase` drops one of a case pair from the index or deletes its file (#403):
    // refuse up front, so a started rebase can be aborted (and the pair, which status reports
    // as changed, isn't refused as local changes).
    let onto_tree = repo.revparse_single(onto)?.peel_to_commit()?.tree()?;
    crate::worktree_guard::refuse_case_pair::<RebaseError, &str>(
        repo,
        Some(&crate::worktree_guard::GuardSource::Tree(&onto_tree)),
        None,
    )?;

    // Before anything is written: the rollback below and Abort force-check-out the branch, so
    // they may only ever discard what the rebase itself wrote (#170).
    let changes = local_changes(repo)?;
    if !changes.is_empty() {
        return Err(RebaseError::LocalChanges { paths: changes });
    }
    run_pre_rebase(repo, upstream, &mut hooks)?;

    let onto_commit = repo.revparse_single(onto)?.peel_to_commit()?;
    let head_ref = repo.head()?;
    let original_branch_ref = head_ref.name()?.to_string();
    let original_tip = head_ref.peel_to_commit()?.id();
    let given: Vec<RebaseAction> = plan.iter().map(|entry| entry.action.clone()).collect();
    let plan = leave_out_upstream(repo, plan, onto_commit.id(), original_tip)?;
    let update_refs = stacked_branches(
        repo,
        &given,
        &plan,
        &original_branch_ref,
        onto_commit.id(),
        original_tip,
    )?;

    // Checking out before detaching HEAD means a refused checkout (modified/untracked files in
    // the way) leaves the repo exactly as it was — the same safety ordering
    // `branch::switch_branch` and `merge::start_merge`'s fast-forward path already use.
    // Safe checkouts create files through a symlinked folder (#114).
    crate::worktree_guard::refuse_linked_folders::<RebaseError>(
        repo,
        &[crate::worktree_guard::Incoming::Checkout(&onto_tree)],
    )?;
    let before = crate::before_checkout::BeforeCheckout::of(repo, &onto_tree)?;
    // The branch tip, as `git rebase` writes it when it starts (#1355).
    crate::orig_head::record(repo)?;
    // A checkout that stops part-way (a file another program holds open, a read-only file) is
    // rolled back, so the rebase can be started again (#321).
    // A sparse checkout's files outside the cone stay out (#1185).
    crate::outside_cone::around(repo, crate::outside_cone::Outcome::Tree(&onto_tree), || {
        let mut checkout = git2::build::CheckoutBuilder::new();
        let filters = before.record(repo, &mut checkout);
        before.check_out(repo, &mut checkout).map_err(|error| {
            let restored = crate::partial_checkout::roll_back(repo, before.written());
            crate::partial_checkout::report::<RebaseError>(
                repo,
                restored,
                crate::HeldDuring::RolledBack,
                error,
            )
        })?;
        Ok::<_, RebaseError>(filters.check()?)
    })?;
    // git's message, not libgit2's `checkout: moving from …`, which `@{-1}` reads (#1330).
    if let Err(error) = repo.reference(
        "HEAD",
        onto_commit.id(),
        true,
        &format!("rebase (start): checkout {onto}"),
    ) {
        // Nothing started: HEAD is still on the branch, so its files come back (#1542).
        return Err(put_back_heads_tree(
            repo,
            error.into(),
            &original_branch_ref,
        ));
    }
    // As git's rebase once it detached at its base (#1368).
    crate::hooks::run_post_checkout(repo, original_tip, onto_commit.id(), &mut hooks);

    let mut state = RebaseState {
        plan,
        cursor: 0,
        original_branch_ref,
        original_tip,
        onto: onto_commit.id(),
        group_start_parent: None,
        expected_head: onto_commit.id(),
        stop: RebaseStop::Error,
        fold_base: None,
        split_parts: 0,
        update_refs,
        rewritten: Vec::new(),
    };

    // Everything past the detach above must roll back on failure: an `Err` escaping here would
    // otherwise leave the repo on a detached HEAD with no `RebaseState` anywhere for the caller
    // to abort with (`worker.rs` only stores the state on `Ok`), stranding the user with no
    // in-app way back to their branch. Where the rollback's forced checkout would land on a moved
    // branch (see `rolls_back`), or fails, the state goes back with the error instead.
    match advance(repo, &mut state, &mut hooks) {
        Ok(result) => Ok((state, result)),
        // `stop` is still `Error`: `advance` sets another one only when it returns `Ok`.
        Err(err) if !rolls_back(repo, &state) => Err(RebaseError::StillPaused {
            error: Box::new(err),
            state: Box::new(state),
        }),
        Err(err) => {
            // A step whose checkout stopped part-way was already rolled back in `advance`
            // (#329), so this checkout starts from the clean tree of the last step that landed.
            // A file held open (or read-only) that the step stopped at is the same there as on
            // the branch (the checkout of `onto`, or an earlier step, would have stopped at it
            // otherwise), so it isn't written again.
            let restored =
                check_out_original_branch(repo, &state.original_branch_ref, state.original_tip)
                    .inspect_err(|_| {
                        let _ = check_out_step(repo);
                    })
                    .and_then(|()| reattach_original_branch(repo, &state.original_branch_ref));
            match restored {
                Ok(()) => Err(err),
                Err(rollback) => Err(keep_after_failed_rollback(repo, state, err, rollback)),
            }
        }
    }
}

/// A started rebase that failed with `error` and whose rollback failed with `rollback` (#1542):
/// kept paused before the step that failed, as `git rebase` stays in progress there, unless HEAD
/// did get back to the branch.
fn keep_after_failed_rollback(
    repo: &Repository,
    mut state: RebaseState,
    error: RebaseError,
    rollback: RebaseError,
) -> RebaseError {
    let back = repo
        .head()
        .is_ok_and(|head| head.name().ok() == Some(state.original_branch_ref.as_str()));
    let failed = |left: &str| RebaseError::RollbackFailed {
        error: Box::new(error),
        rollback: Box::new(rollback),
        undoing: format!("Going back to {}", short_branch(&state.original_branch_ref)),
        left: left.to_string(),
    };
    if back {
        return failed("The branch is checked out again.");
    }
    let error = Box::new(failed("The rebase is paused: continue or abort it."));
    state.stop = RebaseStop::Error;
    RebaseError::StillPaused {
        error,
        state: Box::new(state),
    }
}

/// After a checkout whose ref update then failed with `error`, HEAD still on `branch_ref`: puts
/// HEAD's files back, as before the operation (which started without local changes). Returns
/// the error to report.
pub(crate) fn put_back_heads_tree(
    repo: &Repository,
    error: RebaseError,
    branch_ref: &str,
) -> RebaseError {
    match check_out_step(repo) {
        Ok(()) => error,
        Err(rollback) => {
            let branch = short_branch(branch_ref);
            RebaseError::RollbackFailed {
                error: Box::new(error),
                rollback: Box::new(rollback),
                undoing: format!("Putting the files of {branch} back"),
                left: "Discard all changes to finish it.".to_string(),
            }
        }
    }
}

/// Whether a started rebase that failed is rolled back to its branch: only while no `finish`
/// ran and the branch is where the rebase found it (#1539), and HEAD holds nothing but the
/// rebase's own commits (#1546). A `finish` may fail after it moved the branch (another git
/// process holds HEAD's lock), and the rollback would drop a commit someone else (a hook, a
/// terminal) made on the detached HEAD meanwhile; git's rebase likewise stays in progress
/// whatever fails.
fn rolls_back(repo: &Repository, state: &RebaseState) -> bool {
    state.cursor < state.plan.len()
        && head_at_expected(repo, state).unwrap_or(false)
        && holds_own_commits_only(repo, state).unwrap_or(false)
        && repo
            .find_reference(&state.original_branch_ref)
            .ok()
            .and_then(|reference| reference.target())
            == Some(state.original_tip)
}

/// Every commit from `expected_head` down to `onto` is one a step landed: a step also lands on a
/// commit made meanwhile, which `expected_head` then has below it (#1546).
fn holds_own_commits_only(repo: &Repository, state: &RebaseState) -> Result<bool, git2::Error> {
    let mut id = state.expected_head;
    while id != state.onto {
        let parent = repo.find_commit(id)?.parent_id(0)?;
        // A squash/fixup group under way is one commit, listed in `rewritten` once it ends.
        let group = state.group_start_parent == Some(parent);
        if !group && !state.rewritten.iter().any(|(_, landed)| *landed == id) {
            return Ok(false);
        }
        id = parent;
    }
    Ok(true)
}

/// `pre-rebase <upstream>`, as `git rebase` runs it before it changes anything (#1360): a hook
/// that fails, or can't start, refuses the rebase with its output (`HookFailed`), a cancelled
/// one with `Hook(Cancelled)`. `hooks.no_verify` skips it, as `git rebase --no-verify`.
pub(crate) fn run_pre_rebase(
    repo: &Repository,
    upstream: &str,
    hooks: &mut HookOptions<'_>,
) -> Result<(), RebaseError> {
    if hooks.no_verify {
        return Ok(());
    }
    let invocation = crate::hooks::HookInvocation {
        name: "pre-rebase",
        args: &[upstream],
        stdin: None,
        env: &[],
    };
    let outcome = match crate::hooks::run_reported(repo, &invocation, hooks) {
        Ok(outcome) => outcome,
        Err(error @ crate::hooks::HookError::Spawn { .. }) => {
            return Err(RebaseError::HookFailed {
                hook: invocation.name.to_string(),
                output: crate::hooks::spawn_failure_output(&error),
            })
        }
        Err(error) => return Err(error.into()),
    };
    match crate::hooks::failure_output(&outcome, hooks.timeout) {
        Some(output) => Err(RebaseError::HookFailed {
            hook: invocation.name.to_string(),
            output,
        }),
        None => Ok(()),
    }
}

/// Goes on with a paused rebase, deciding from the repository what the pause left behind (the
/// table mirrors `pick::continue_sequence`):
///
/// - git's paused pick is this rebase's step and HEAD is where the rebase left it: commit the
///   index as the step (a resolved conflict or an edit), then go on;
/// - nothing is paused and HEAD is where the rebase left it: the step never landed (an error
///   stop, or `git cherry-pick --abort` outside), so apply it again instead of committing the
///   unchanged index as an empty step;
/// - another operation is paused: `OperationInProgress`; HEAD moved: `HeadMoved`.
///
/// Refusals leave `state` untouched. Any later error marks the stop as `Error` unless the
/// step is still applied and paused; the caller keeps the state as returned (the cursor may
/// have moved past steps that landed).
pub fn rebase_continue(
    repo: &Repository,
    state: &mut RebaseState,
) -> Result<RebaseStepResult, RebaseError> {
    rebase_continue_with(repo, state, HookOptions::default())
}

/// `rebase_continue_with`, landing the paused step under `message` instead of its planned one
/// when given (Edit commit…, #882).
///
/// The message only replaces the one of a step this call lands from the index (a resolved
/// conflict or an edit stop); a step committed by hand keeps its own. An empty (or whitespace)
/// message is refused before anything changes.
pub fn rebase_continue_with_message(
    repo: &Repository,
    state: &mut RebaseState,
    message: Option<&str>,
    hooks: HookOptions<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    rebase_continue_with_rest(repo, state, message, None, hooks)
}

/// The plan entry of the commit the rebase is stopped at to be edited, if it is.
fn editing_entry(state: &RebaseState) -> Option<&RebasePlanEntry> {
    state
        .plan
        .get(state.cursor)
        .filter(|entry| state.stop == RebaseStop::Edit && entry.action == RebaseAction::Edit)
}

/// An edit stop's rest (#884), sorted by path: what Continue would not commit. Unstaged changes
/// to tracked files, and untracked files at paths the edited commit changes (a file the commit
/// adds is untracked once unstaged); other untracked files are the user's own and don't count.
/// Empty when the rebase isn't stopped at an Edit step.
pub fn edit_rest(repo: &Repository, state: &RebaseState) -> Result<Vec<String>, RebaseError> {
    let Some(entry) = editing_entry(state) else {
        return Ok(Vec::new());
    };
    let picked = repo.find_commit(Oid::from_str(&entry.commit_id)?)?;
    let parent_tree = match picked.parent_count() {
        0 => None,
        _ => Some(picked.parent(0)?.tree()?),
    };
    let diff = repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&picked.tree()?), None)?;
    let mut commit_paths = std::collections::HashSet::new();
    for delta in diff.deltas() {
        for file in [delta.old_file(), delta.new_file()] {
            if let Some(path) = file.path_bytes() {
                commit_paths.insert(path.to_vec());
            }
        }
    }
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false);
    let unstaged = git2::Status::WT_MODIFIED
        | git2::Status::WT_DELETED
        | git2::Status::WT_TYPECHANGE
        | git2::Status::WT_RENAMED;
    let mut rest = std::collections::BTreeSet::new();
    for status in repo.statuses(Some(&mut options))?.iter() {
        let flags = status.status();
        let ours = flags.intersects(unstaged)
            || (flags.contains(git2::Status::WT_NEW) && commit_paths.contains(status.path_bytes()));
        if ours {
            rest.insert(String::from_utf8_lossy(status.path_bytes()).into_owned());
        }
    }
    Ok(rest.into_iter().collect())
}

/// Split a commit (#884): commits what is staged at an Edit step's stop as a part of the edited
/// commit, under `message`, with that commit's author (the committer is the current user). The
/// rebase stays paused at the same step; Continue commits what is still staged as the last part
/// (nothing more when every change went into a part). Like the rest of a rebase it runs no
/// hooks; only a signing program, when commits are signed. Returns the part's id. Refuses,
/// changing nothing, when the rebase isn't stopped to edit (`NotEditing`), the message is
/// empty, nothing is staged, or squash/fixup steps fold into the commit.
pub fn rebase_commit_part(
    repo: &Repository,
    state: &mut RebaseState,
    message: &str,
    mut hooks: HookOptions<'_>,
) -> Result<String, RebaseError> {
    let Some(entry) = editing_entry(state).cloned() else {
        return Err(RebaseError::NotEditing);
    };
    if !is_own_paused_step(repo, state) {
        return Err(RebaseError::NotEditing);
    }
    check_head_at_expected(repo, state)?;
    if message.trim().is_empty() {
        return Err(RebaseError::EmptyMessage);
    }
    if starts_a_group(&state.plan, state.cursor) {
        return Err(RebaseError::SplitInGroup);
    }
    let mut index = repo.index()?;
    index.read(false)?;
    if index.has_conflicts() {
        return Err(RebaseError::OperationInProgress);
    }
    let tree = repo.find_tree(crate::index_marks::committed_tree(repo, &mut index)?)?;
    let parent = repo.head()?.peel_to_commit()?;
    if tree.id() == parent.tree_id() {
        return Err(RebaseError::NothingStagedForPart);
    }
    let original = repo.find_commit(Oid::from_str(&entry.commit_id)?)?;
    let committer = crate::identity::committer(repo)?;
    let part = crate::commit::create_signed_reporting(
        repo,
        &mut hooks,
        Some(crate::signing::HeadUpdate {
            expected: Some(parent.id()),
            reflog_operation: "commit",
        }),
        &crate::message_text::author(&original)?,
        &committer,
        message,
        &tree,
        &[&parent],
    )?;
    state.expected_head = part;
    state.split_parts += 1;
    Ok(part.to_string())
}

/// `rebase_continue_with_message`, deciding what happens to an edit stop's rest (#884,
/// [`edit_rest`]): `None` refuses with `RestLeft` while there is one, changing nothing;
/// `Commit` stages it and commits it with the step; `Discard` throws it away (as Discard does
/// for unstaged changes and untracked files), leaving it out of the history.
pub fn rebase_continue_with_rest(
    repo: &Repository,
    state: &mut RebaseState,
    message: Option<&str>,
    rest: Option<EditRest>,
    mut hooks: HookOptions<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    crate::valueless_setting::refuse_for_merge::<RebaseError>(repo)?;
    if message.is_some_and(|message| message.trim().is_empty()) {
        return Err(RebaseError::EmptyMessage);
    }
    let hooks = &mut hooks;
    let resume = resume_kind(repo, state)?;
    if matches!(resume, Resume::Reapply) {
        // The step would be committed with whatever is staged: a user's change, or what a
        // rollback that failed half-way left of the branch's tree (#1542). The index is read
        // anew: a checkout that failed changed the copy in memory only.
        repo.index()?.read(true)?;
        let paths = local_changes(repo)?;
        if !paths.is_empty() {
            return Err(RebaseError::ChangesInTheWay { paths });
        }
    }
    if matches!(resume, Resume::Land) {
        let left = edit_rest(repo, state)?;
        if !left.is_empty() {
            match rest {
                None => return Err(RebaseError::RestLeft { paths: left }),
                Some(EditRest::Commit) => crate::stage::stage_paths(repo, &left)?,
                Some(EditRest::Discard) => crate::stage::discard_all_unstaged(repo, &left)?,
            }
        }
    }
    let result = continue_resumed(repo, state, message, hooks, resume);
    // The rebase is over: its autostash comes back (#1332).
    if matches!(result, Ok(RebaseStepResult::Done)) {
        crate::autostash::apply(repo, &crate::autostash::rebase_file(repo))?;
    }
    result
}

/// The rest of `rebase_continue_with_rest`, once the rest is dealt with.
fn continue_resumed(
    repo: &Repository,
    state: &mut RebaseState,
    message: Option<&str>,
    hooks: &mut HookOptions<'_>,
    resume: Resume,
) -> Result<RebaseStepResult, RebaseError> {
    let result = match resume {
        Resume::Land => land_or_close_split(repo, state, message, hooks, true).and_then(|()| {
            // As the `git commit` of `git rebase --continue` records the resolution (#1404).
            crate::rerere::run(repo);
            state.cursor += 1;
            advance(repo, state, hooks)
        }),
        Resume::Reapply => advance(repo, state, hooks),
        Resume::Finish => finish(repo, state, hooks),
        Resume::Adopt => adopt_step(repo, state, hooks).and_then(|()| {
            state.cursor += 1;
            advance(repo, state, hooks)
        }),
    };
    if result.is_err() {
        state.stop = if is_own_paused_step(repo, state) {
            match state.stop {
                RebaseStop::Error => RebaseStop::Conflict,
                applied => applied,
            }
        } else if is_step_committed_by_hand(repo, state).unwrap_or(false) {
            // Adopting a step committed by hand failed before it moved anything (e.g. the
            // reworded commit couldn't be signed): it is still the paused step, so keep its stop
            // and let Continue adopt it again.
            state.stop
        } else {
            RebaseStop::Error
        };
    }
    result
}

/// Lands the paused step from the index, except at an edit stop with nothing staged (#884): a
/// split whose parts took every change commits no last part, and an edit that left nothing of
/// the commit drops it, as Drop would (owner decision). Either way the step simply ends.
/// `resumed`: Continue lands the paused step.
fn land_or_close_split(
    repo: &Repository,
    state: &mut RebaseState,
    message: Option<&str>,
    hooks: &mut HookOptions<'_>,
    resumed: bool,
) -> Result<(), RebaseError> {
    if adds_nothing(repo, state)? {
        // A split whose parts took every change rewrote the commit into them.
        let landed = state.split_parts > 0;
        return after_landed(repo, state, hooks, landed);
    }
    land_current_step(repo, state, message, hooks, resumed)
}

/// The applied step at the cursor adds nothing to HEAD and is left out, as `git rebase` drops a
/// commit that becomes empty (`--empty=drop`, #1150), also after a conflict resolved to nothing.
/// A commit that was empty from the start is kept, as git keeps it. At an edit stop, nothing
/// staged ends the step whatever the commit was (#884).
fn adds_nothing(repo: &Repository, state: &RebaseState) -> Result<bool, RebaseError> {
    let mut index = repo.index()?;
    index.read(false)?;
    let staged = crate::index_marks::committed_tree(repo, &mut index)?;
    if staged != repo.head()?.peel_to_commit()?.tree_id() {
        return Ok(false);
    }
    if editing_entry(state).is_some() {
        return Ok(true);
    }
    let entry = &state.plan[state.cursor];
    let picked = repo.find_commit(Oid::from_str(&entry.commit_id)?)?;
    Ok(!starts_empty(&picked)?)
}

/// `commit` changes nothing against its first parent (or, a root commit, holds nothing).
fn starts_empty(commit: &git2::Commit<'_>) -> Result<bool, git2::Error> {
    let parent_tree = commit.parents().next().map(|parent| parent.tree_id());
    let empty = commit.tree()?.is_empty();
    Ok(parent_tree.map_or(empty, |parent_tree| parent_tree == commit.tree_id()))
}

/// `git rebase` leaves out a commit whose change the new base already has (a cherry-pick, a
/// "Rebase and merge" pull request): its patch id equals that of a commit
/// reachable from `onto` but not from `tip` (`--no-reapply-cherry-picks`, #1150). Each such
/// `Pick` entry becomes `Drop`, except one leading a squash/fixup group (the group would lose
/// its leader). Merge commits and empty commits have no patch id here, as in git.
pub(crate) fn leave_out_upstream(
    repo: &Repository,
    mut plan: Vec<RebasePlanEntry>,
    onto: Oid,
    tip: Oid,
) -> Result<Vec<RebasePlanEntry>, RebaseError> {
    let mut ours = Vec::new();
    for (index, entry) in plan.iter().enumerate() {
        if entry.action != RebaseAction::Pick || starts_a_group(&plan, index) {
            continue;
        }
        let commit = repo.find_commit(Oid::from_str(&entry.commit_id)?)?;
        if let Some((paths, diff)) = change_of(repo, &commit)? {
            ours.push((index, paths, diff.patchid(None)?));
        }
    }
    if ours.is_empty() {
        return Ok(plan);
    }
    let mut walk = repo.revwalk()?;
    walk.push(onto)?;
    walk.hide(tip)?;
    let mut upstream = std::collections::HashSet::new();
    for oid in walk {
        let commit = repo.find_commit(oid?)?;
        // Only a commit touching exactly the paths of one of ours can share its patch id; the
        // tree comparison is cheap, the patch id reads every blob.
        let Some((paths, diff)) = change_of(repo, &commit)? else {
            continue;
        };
        if ours.iter().any(|(_, mine, _)| *mine == paths) {
            upstream.insert(diff.patchid(None)?);
        }
    }
    for (index, _, patch_id) in ours {
        if upstream.contains(&patch_id) {
            plan[index].action = RebaseAction::Drop;
        }
    }
    Ok(plan)
}

/// A commit's change: the paths it touches, sorted, and the diff.
pub(crate) type Change<'r> = (Vec<Vec<u8>>, git2::Diff<'r>);

/// A commit's change against its first parent (the empty tree for a root commit). `None` for a
/// merge commit or one that changes nothing.
pub(crate) fn change_of<'r>(
    repo: &'r Repository,
    commit: &git2::Commit<'_>,
) -> Result<Option<Change<'r>>, git2::Error> {
    if commit.parent_count() > 1 {
        return Ok(None);
    }
    let parent_tree = commit
        .parents()
        .next()
        .map(|parent| parent.tree())
        .transpose()?;
    let diff = repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&commit.tree()?), None)?;
    let mut paths: Vec<Vec<u8>> = diff
        .deltas()
        .filter_map(|delta| {
            delta
                .new_file()
                .path_bytes()
                .or(delta.old_file().path_bytes())
                .map(<[u8]>::to_vec)
        })
        .collect();
    if paths.is_empty() {
        return Ok(None);
    }
    paths.sort();
    Ok(Some((paths, diff)))
}

/// `rebase_continue` with a cancel check and a reporter for the signing program, as in
/// `start_rebase_with` (#151). A cancelled signer is an error like a timed-out one: the step
/// stays paused (or stops as an error), and Continue tries it again.
pub fn rebase_continue_with(
    repo: &Repository,
    state: &mut RebaseState,
    hooks: HookOptions<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    rebase_continue_with_message(repo, state, None, hooks)
}

enum Resume {
    /// Commit the index as the paused step.
    Land,
    /// Apply the step at the cursor again.
    Reapply,
    /// HEAD is the paused step, committed outside the app: take it as the step.
    Adopt,
    /// Every step landed but `finish` failed: retry it.
    Finish,
}

fn resume_kind(repo: &Repository, state: &RebaseState) -> Result<Resume, RebaseError> {
    // Past the end of the plan there's no step left to land — without this guard,
    // `land_current_step`'s `state.plan[state.cursor]` panics and takes the whole worker thread
    // (and every later command for this repo) down with it. Reachable from a double-clicked
    // Continue, or from a `finish()` that failed after the cursor had already run off the end.
    if state.cursor > state.plan.len() {
        return Err(RebaseError::NotRebasing);
    }
    // A terminal rebase or `git am` is git's own operation in progress (#263).
    crate::repo::check_no_terminal_rebase(repo)?;
    use git2::RepositoryState::{Bisect, CherryPick, CherryPickSequence, Clean};
    if state.cursor == state.plan.len() {
        // Every step landed and `finish` failed (the branch moved or was deleted): retry it.
        if !crate::repo::no_operation(repo) {
            return Err(RebaseError::OperationInProgress);
        }
        if !head_at_expected(repo, state)? {
            let head = repo.head()?;
            let finished = head.name().ok() == Some(state.original_branch_ref.as_str())
                && head.target() == Some(state.expected_head);
            if finished {
                // A stale caller (a double-clicked Continue) on a rebase that already finished.
                return Err(RebaseError::NotRebasing);
            }
            return Err(head_moved(repo, state)?);
        }
        return Ok(Resume::Finish);
    }
    match repo.state() {
        CherryPick | CherryPickSequence => {
            if !is_own_paused_step(repo, state) {
                return Err(RebaseError::OperationInProgress);
            }
            // Nothing but this module is supposed to move HEAD while a rebase is paused. If
            // something did (a branch switch, an external `git checkout`), landing this step
            // would commit it onto the wrong ref and silently rewrite unrelated history —
            // refuse instead, leaving `abort` as the way out.
            check_head_at_expected(repo, state)?;
            Ok(Resume::Land)
        }
        // A terminal bisect is no operation in progress (#250).
        Clean | Bisect => {
            if head_at_expected(repo, state)? {
                return Ok(Resume::Reapply);
            }
            if is_step_committed_by_hand(repo, state)? {
                return Ok(Resume::Adopt);
            }
            Err(head_moved(repo, state)?)
        }
        _ => Err(RebaseError::OperationInProgress),
    }
}

/// True when git's paused pick is this rebase's current step, not one started some other way.
fn is_own_paused_step(repo: &Repository, state: &RebaseState) -> bool {
    use git2::RepositoryState::{CherryPick, CherryPickSequence};
    let Some(entry) = state.plan.get(state.cursor) else {
        return false;
    };
    matches!(repo.state(), CherryPick | CherryPickSequence)
        && repo
            .find_reference("CHERRY_PICK_HEAD")
            .ok()
            .and_then(|reference| reference.target())
            .map(|oid| oid.to_string())
            .as_deref()
            == Some(entry.commit_id.as_str())
}

/// Whether a stored rebase still matches the repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebaseHealth {
    Paused,
    Diverged(RebaseDivergence),
}

/// What changed outside the app while the rebase was paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum RebaseDivergence {
    HeadMoved,
    BranchMoved,
    BranchMissing,
    OtherOperation,
}

/// Classifies a stored rebase against the repository. The first failing check decides: the
/// branch is gone, the branch moved, git has another operation paused, HEAD is not where the
/// rebase left it (a step committed by hand that Continue would adopt still counts as paused).
/// A diverged rebase can only be aborted.
pub fn rebase_health(repo: &Repository, state: &RebaseState) -> Result<RebaseHealth, RebaseError> {
    use RebaseDivergence::{BranchMissing, BranchMoved, HeadMoved, OtherOperation};
    let tip = match repo.find_reference(&state.original_branch_ref) {
        Ok(reference) => reference.target(),
        Err(error) if error.code() == git2::ErrorCode::NotFound => {
            return Ok(RebaseHealth::Diverged(BranchMissing))
        }
        Err(error) => return Err(error.into()),
    };
    if tip != Some(state.original_tip) && !moved_by_finish(state, tip) {
        return Ok(RebaseHealth::Diverged(BranchMoved));
    }
    let own_pick = state.cursor < state.plan.len() && is_own_paused_step(repo, state);
    if !crate::repo::no_operation(repo) && !own_pick {
        return Ok(RebaseHealth::Diverged(OtherOperation));
    }
    if head_at_expected(repo, state)? || is_step_committed_by_hand(repo, state)? {
        return Ok(RebaseHealth::Paused);
    }
    Ok(RebaseHealth::Diverged(HeadMoved))
}

/// The branch at the rebased HEAD once every step landed: a `finish` moved it and then failed
/// (#1539), so it is still this rebase's, not moved outside.
fn moved_by_finish(state: &RebaseState, tip: Option<Oid>) -> bool {
    state.cursor >= state.plan.len() && tip == Some(state.expected_head)
}

/// After a conflict or edit stop the user may finish the step with git (`git cherry-pick
/// --continue` or `git commit`, which `git status` suggests). HEAD counts as that step only when
/// git has nothing paused, HEAD is detached exactly one commit past the stop, and it keeps the
/// planned commit's author (`pick::commit_matches_pick`). After an error stop the step was
/// never applied, so nothing is adopted.
fn is_step_committed_by_hand(repo: &Repository, state: &RebaseState) -> Result<bool, RebaseError> {
    let Some(entry) = state.plan.get(state.cursor) else {
        return Ok(false);
    };
    if state.stop == RebaseStop::Error
        || matches!(entry.action, RebaseAction::Drop)
        || !crate::repo::no_operation(repo)
        || !repo.head_detached()?
    {
        return Ok(false);
    }
    let head = repo.head()?.peel_to_commit()?;
    let picked = repo.find_commit(Oid::from_str(&entry.commit_id)?)?;
    // git keeps the picked commit's message during the pause (in UTF-8 from `MERGE_MSG`, #1149,
    // or as stored); a Reword step may also have been committed with its planned message.
    let original = String::from_utf8_lossy(picked.message_bytes()).into_owned();
    let decoded = crate::message_text::message(&picked);
    let mut messages = vec![original.as_str(), decoded.as_str()];
    if let RebaseAction::Reword { message } = &entry.action {
        messages.push(message);
    }
    Ok(crate::pick::commit_matches_pick(
        repo,
        &head,
        state.expected_head,
        &picked,
        &messages,
    )?)
}

/// Takes HEAD (checked by `is_step_committed_by_hand`) as the current step: a `Reword` entry
/// gets its planned message, then the bookkeeping `land_current_step` does after its commit.
fn adopt_step(
    repo: &Repository,
    state: &mut RebaseState,
    hooks: &mut HookOptions<'_>,
) -> Result<(), RebaseError> {
    let entry = state.plan[state.cursor].clone();
    if let RebaseAction::Reword { message } = &entry.action {
        let head = repo.head()?.peel_to_commit()?;
        if head.message_bytes() != message.as_bytes() {
            let parent = head.parent(0)?;
            let committer = crate::identity::committer(repo)?;
            let reworded = crate::commit::create_signed_reporting(
                repo,
                hooks,
                None,
                &crate::message_text::author(&head)?,
                &committer,
                message,
                &head.tree()?,
                &[&parent],
            )?;
            let reworded_commit = repo.find_commit(reworded)?;
            repo.reference(
                "HEAD",
                reworded,
                true,
                &step_reflog("reword", &reworded_commit),
            )?;
        }
    }
    state.expected_head = repo.head()?.peel_to_commit()?.id();
    after_landed(repo, state, hooks, true)
}

/// HEAD detached at `expected_head`, where the rebase left it.
fn head_at_expected(repo: &Repository, state: &RebaseState) -> Result<bool, RebaseError> {
    Ok(repo.head_detached()? && repo.head()?.peel_to_commit()?.id() == state.expected_head)
}

fn check_head_at_expected(repo: &Repository, state: &RebaseState) -> Result<(), RebaseError> {
    if head_at_expected(repo, state)? {
        return Ok(());
    }
    Err(head_moved(repo, state)?)
}

/// The `HeadMoved` refusal, naming where HEAD is now.
fn head_moved(repo: &Repository, state: &RebaseState) -> Result<RebaseError, RebaseError> {
    let head = repo.head()?;
    let id = head.peel_to_commit()?.id().to_string();
    let actual = if repo.head_detached()? {
        id
    } else {
        format!("{} at {id}", head.shorthand().unwrap_or("a branch"))
    };
    Ok(RebaseError::HeadMoved {
        expected: state.expected_head.to_string(),
        actual,
    })
}

/// Auto-advances through plan entries starting at `state.cursor`: applies each via cherry-pick,
/// pausing at the first conflict or `Edit` step, or reaching `Done` once every entry lands.
fn advance(
    repo: &Repository,
    state: &mut RebaseState,
    hooks: &mut HookOptions<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    loop {
        if state.cursor >= state.plan.len() {
            return finish(repo, state, hooks);
        }

        let entry = state.plan[state.cursor].clone();

        if matches!(entry.action, RebaseAction::Drop) {
            record_update_refs(repo, state)?;
            state.cursor += 1;
            continue;
        }

        if finish_reword(repo, state, hooks)? {
            state.cursor += 1;
            continue;
        }

        let commit = repo.find_commit(Oid::from_str(&entry.commit_id)?)?;

        if state.group_start_parent.is_none() && starts_a_group(&state.plan, state.cursor) {
            state.group_start_parent = Some(repo.head()?.peel_to_commit()?.id());
        }

        // Safe checkouts create files through a symlinked folder (#114).
        // The step writes the picked result; scan that (an untracked link counts too).
        let head_commit = repo.head()?.peel_to_commit()?;
        let merged = repo.cherrypick_commit(&commit, &head_commit, 0, None)?;
        crate::worktree_guard::refuse_linked_folders::<RebaseError>(
            repo,
            &[crate::worktree_guard::Incoming::MergeAsConflict(&merged)],
        )?;
        // libgit2 can miss a file/folder conflict and would land the step without one of them
        // (#410): the step stops at git's conflict instead (#416), after the link check, whose
        // refusal is the more specific one for a link.
        let colliding = crate::file_folder::find_file_folder_conflict(&merged).is_some();
        // libgit2's ignore-case index would keep one name of a case pair the step brings in, and
        // the step would be committed without the other (#522). Nothing is written yet: the
        // step stops as an error (Continue tries it again, Abort goes back to the branch), or
        // `start_rebase` rolls back.
        crate::worktree_guard::refuse_case_pair_brought_in::<RebaseError>(
            repo,
            &crate::worktree_guard::GuardSource::Index(&merged),
            Some(&head_commit.tree()?),
        )?;
        // libgit2's pick leaves its state files even when its checkout is refused (#1063).
        crate::external_filter::refuse_merged::<RebaseError>(repo, &head_commit.tree()?, &merged)?;
        if colliding {
            return stop_at_file_folder_conflict(repo, state, merged, &commit);
        }
        // A sparse checkout's files outside the cone stay out; a conflicted one is written,
        // unmarked (#1185).
        let around = crate::kept_submodules::MergeCheckout::of(repo, &merged)?;
        crate::outside_cone::around(repo, crate::outside_cone::Outcome::Index(&merged), || {
            pick_step(repo, &commit, &merged, &around)
        })?;
        // The pause's `MERGE_MSG` as git writes it, for a commit made from it (`git commit` in a
        // terminal): the message in UTF-8 (#1149), then git's list of the conflicts (#1384).
        // Left as libgit2 wrote it if that fails: the step itself lands with the decoded message.
        if let Ok(index) = repo.index() {
            let _ = crate::merge_msg::write(repo, &crate::message_text::message(&commit), &index);
        }

        if repo.index()?.has_conflicts() {
            state.stop = RebaseStop::Conflict;
            let files = conflicted_paths(repo)?;
            // git's rerere once the step stopped (#1404), after the list of what conflicted.
            crate::rerere::run(repo);
            return Ok(RebaseStepResult::Conflicted { files });
        }

        if matches!(entry.action, RebaseAction::Edit) {
            state.stop = RebaseStop::Edit;
            return Ok(RebaseStepResult::PausedForEdit);
        }

        land_or_close_split(repo, state, None, hooks, false)?;
        state.cursor += 1;
    }
}

/// `advance`'s pick of `commit` (`merged` is libgit2's in-memory result of it) into the index
/// and work tree. A checkout that stops part-way (a file another program holds open, a
/// read-only file, a full disk) is rolled back, like `pick::apply`'s (#329): the step is then
/// as if never started, HEAD stays at `expected_head`, and Continue applies it again. libgit2's
/// own default strategy for a pick is safe with conflicts allowed; a builder of our own must say
/// so.
fn pick_step(
    repo: &Repository,
    commit: &git2::Commit<'_>,
    merged: &git2::Index,
    around: &crate::kept_submodules::MergeCheckout,
) -> Result<(), RebaseError> {
    let written = crate::partial_checkout::Written::default();
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.safe().allow_conflicts(true);
    let filters = written.record(repo, &mut checkout);
    written.expect_conflicts(repo, merged);
    around.limit(repo, &[merged], &mut checkout)?;
    let mut options = git2::CherrypickOptions::new();
    options.checkout_builder(checkout);
    let picked = around.run(repo, || repo.cherrypick(commit, Some(&mut options)));
    if let Err(refusal) = filters.check() {
        // Checked before the step (`refuse_merged`); libgit2 wrote its state files only.
        let _ = crate::commit::clear_operation_files(repo);
        return Err(refusal.into());
    }
    if let Err(error) = picked {
        let restored = crate::partial_checkout::roll_back(repo, &written);
        // libgit2 removes the pick's state files on an error; make sure.
        let _ = crate::commit::clear_operation_files(repo);
        return Err(crate::partial_checkout::report::<RebaseError>(
            repo,
            restored,
            crate::HeldDuring::RolledBack,
            error,
        ));
    }
    crate::merge_driver::keep_ours(repo);
    Ok(())
}

/// The step's merge holds a file and a folder of the same name that libgit2 didn't see as a
/// conflict (#410). Stops at git's conflict like at one libgit2 finds (#416):
/// `file_folder::check_out_as_conflicts` (onto's file becomes `c~HEAD`, the step's file
/// `c~<short id> (<subject>)`), then `CHERRY_PICK_HEAD` and `MERGE_MSG` as libgit2's pick leaves
/// them, so Continue lands the resolved step and Abort goes back to the branch. A checkout that
/// stops part-way is rolled back and the step stops as an error, as in `advance`.
fn stop_at_file_folder_conflict(
    repo: &Repository,
    state: &mut RebaseState,
    merged: git2::Index,
    commit: &git2::Commit<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    let label = crate::file_folder::commit_label(commit)?;
    // As the step's own pick checks out: safe, with conflicts allowed.
    let how = crate::file_folder::ConflictCheckout {
        our_label: "HEAD",
        their_label: &label,
        untracked: None,
        skip_local_changes: true,
    };
    let index = crate::file_folder::check_out_as_conflicts::<RebaseError>(repo, merged, how)?;
    let files = crate::file_folder::conflicted_files(&index)?;
    let message = crate::message_text::message(commit);
    crate::file_folder::write_step_state(repo, "CHERRY_PICK_HEAD", commit.id(), &message, &files)?;
    state.stop = RebaseStop::Conflict;
    crate::rerere::run(repo);
    Ok(RebaseStepResult::Conflicted { files })
}

/// The action of the nearest entry strictly after `index` that isn't itself `Drop` — `Drop`
/// entries never land a commit, so a group boundary must look past them rather than at the
/// literal next slot (a `Drop` sitting between a group's leader and its members, or between two
/// members, must not hide the group from `starts_a_group`/`ends_a_group`).
fn next_non_drop_action(plan: &[RebasePlanEntry], index: usize) -> Option<&RebaseAction> {
    plan[index + 1..]
        .iter()
        .find(|e| !matches!(e.action, RebaseAction::Drop))
        .map(|e| &e.action)
}

fn starts_a_group(plan: &[RebasePlanEntry], index: usize) -> bool {
    matches!(
        next_non_drop_action(plan, index),
        Some(RebaseAction::Squash) | Some(RebaseAction::Fixup)
    )
}

fn ends_a_group(plan: &[RebasePlanEntry], index: usize) -> bool {
    matches!(
        plan[index].action,
        RebaseAction::Squash | RebaseAction::Fixup
    ) && !matches!(
        next_non_drop_action(plan, index),
        Some(RebaseAction::Squash) | Some(RebaseAction::Fixup)
    )
}

/// Commits the currently-staged result for `plan[state.cursor]` (author preserved from the
/// original commit, committer = the current user), running `post-commit` after each commit as
/// git's sequencer does (#1368):
///
/// - a pick (or the last part of an edit) commits on HEAD;
/// - a `Reword` reached without a pause commits as picked, then amends that commit with the new
///   message, as git picks and then amends it (`post-rewrite amend`);
/// - a `Squash`/`Fixup` member amends the group's commit so far: a commit on
///   `group_start_parent` with the step's tree, the group leader's author and the group's
///   message ([`group_message`]), as git's `commit --amend` (`post-rewrite amend <before>
///   <after>`). A member with no group commit before it (the leader left out) commits on HEAD.
///
/// When the entry ends the group, `after_landed` keeps that last amend as the group's commit.
/// `message`, when given, replaces the step's own (Continue at an edit stop, #882); `resumed`:
/// Continue lands the paused step, which git commits once, a reword included.
fn land_current_step(
    repo: &Repository,
    state: &mut RebaseState,
    message: Option<&str>,
    hooks: &mut HookOptions<'_>,
    resumed: bool,
) -> Result<(), RebaseError> {
    let entry = state.plan[state.cursor].clone();
    let original_commit = repo.find_commit(Oid::from_str(&entry.commit_id)?)?;
    // Re-read the index from disk: a terminal `git add` during the pause must be seen.
    let mut index = repo.index()?;
    index.read(false)?;
    let tree_id = crate::index_marks::committed_tree(repo, &mut index)?;
    let tree = repo.find_tree(tree_id)?;
    let parent = repo.head()?.peel_to_commit()?;
    let committer = crate::identity::committer(repo)?;
    let action = action_name(&entry.action);

    let group_parent = state
        .group_start_parent
        .filter(|start| *start != parent.id());
    let amends_group = matches!(entry.action, RebaseAction::Squash | RebaseAction::Fixup);
    if let (true, Some(group_parent)) = (amends_group, group_parent) {
        let leader =
            repo.find_commit(Oid::from_str(&state.plan[group_leader(state)?].commit_id)?)?;
        let amended = crate::commit::create_signed_reporting(
            repo,
            hooks,
            None,
            &crate::message_text::author(&leader)?,
            &committer,
            &group_message(repo, state)?,
            &tree,
            &[&repo.find_commit(group_parent)?],
        )?;
        land_amend(repo, state, hooks, action, parent.id(), amended)?;
        return after_landed(repo, state, hooks, true);
    }

    let reword = match (&entry.action, message) {
        (RebaseAction::Reword { message }, None) => Some(message.clone()),
        _ => None,
    };
    let message = match (message, &reword) {
        (Some(message), _) => message.to_string(),
        (None, Some(reworded)) if resumed => reworded.clone(),
        // In UTF-8, as git replays it (#1149).
        (None, _) => crate::message_text::message(&original_commit),
    };
    let author = crate::message_text::author(&original_commit)?;
    if let (Some(reworded), false) = (&reword, resumed) {
        // Both commits are written (and signed) before HEAD moves, so a signer that fails
        // leaves the step unlanded, to apply again, never half reworded.
        let picked = crate::commit::create_signed_reporting(
            repo,
            hooks,
            None,
            &author,
            &committer,
            &message,
            &tree,
            &[&parent],
        )?;
        let amended = crate::commit::create_signed_reporting(
            repo,
            hooks,
            None,
            &author,
            &committer,
            reworded,
            &tree,
            &[&parent],
        )?;
        let picked_commit = repo.find_commit(picked)?;
        repo.reference_matching(
            "HEAD",
            picked,
            true,
            parent.id(),
            &step_reflog(action, &picked_commit),
        )?;
        state.expected_head = picked;
        crate::commit::run_post_commit(repo, hooks);
        if let Err(error) = land_amend(repo, state, hooks, action, picked, amended) {
            // The pick landed: the step is no pick in progress any more, and the entry tells
            // Continue that only the amend is left (`finish_reword`).
            state.rewritten.push((original_commit.id(), picked));
            let _ = crate::commit::clear_operation_files(repo);
            return Err(error);
        }
        return after_landed(repo, state, hooks, true);
    }
    crate::commit::create_signed_reporting(
        repo,
        hooks,
        Some(crate::signing::HeadUpdate {
            expected: Some(parent.id()),
            reflog_operation: &format!("rebase ({action})"),
        }),
        &author,
        &committer,
        &message,
        &tree,
        &[&parent],
    )?;
    // Re-baseline the drift check right away: the collapse in `after_landed` can fail (e.g. the
    // signer is cancelled), and a retried Continue must see the HEAD this step just landed, not
    // a stale one that would read as `HeadMoved`.
    state.expected_head = repo.head()?.peel_to_commit()?.id();
    crate::commit::run_post_commit(repo, hooks);
    after_landed(repo, state, hooks, true)
}

/// Amends the pick of a `Reword` that landed before its amend failed (#1542): `rewritten` then
/// ends with the step's commit and HEAD, an entry no other step at the cursor has. `false` for
/// any other step.
fn finish_reword(
    repo: &Repository,
    state: &mut RebaseState,
    hooks: &mut HookOptions<'_>,
) -> Result<bool, RebaseError> {
    let entry = state.plan[state.cursor].clone();
    let RebaseAction::Reword { message } = &entry.action else {
        return Ok(false);
    };
    let original = Oid::from_str(&entry.commit_id)?;
    let picked = state.expected_head;
    if state.rewritten.last() != Some(&(original, picked)) {
        return Ok(false);
    }
    let commit = repo.find_commit(picked)?;
    let amended = crate::commit::create_signed_reporting(
        repo,
        hooks,
        None,
        &crate::message_text::author(&commit)?,
        &crate::identity::committer(repo)?,
        message,
        &commit.tree()?,
        &[&commit.parent(0)?],
    )?;
    let action = action_name(&entry.action);
    land_amend(repo, state, hooks, action, picked, amended)?;
    state.rewritten.pop();
    after_landed(repo, state, hooks, true)?;
    Ok(true)
}

/// Moves HEAD from `before` to `amended`, a commit replacing it, then runs `post-commit` and
/// `post-rewrite amend <before> <amended>`, as git's sequencer after a `commit --amend`.
fn land_amend(
    repo: &Repository,
    state: &mut RebaseState,
    hooks: &mut HookOptions<'_>,
    action: &str,
    before: Oid,
    amended: Oid,
) -> Result<(), RebaseError> {
    let commit = repo.find_commit(amended)?;
    repo.reference_matching("HEAD", amended, true, before, &step_reflog(action, &commit))?;
    state.expected_head = amended;
    crate::commit::run_post_commit(repo, hooks);
    crate::hooks::run_post_rewrite(repo, "amend", &[(before, amended)], hooks);
    Ok(())
}

/// The index of the leader of the squash/fixup group the cursor is in: the nearest entry at or
/// before it that's neither `Squash`/`Fixup` (a group member) nor `Drop` (never landed, so it
/// can't be the leader either). Guaranteed to exist: `validate_plan` rejects a plan whose first
/// non-`Drop` entry is `Squash`/`Fixup`.
fn group_leader(state: &RebaseState) -> Result<usize, RebaseError> {
    (0..=state.cursor)
        .rev()
        .find(|&i| {
            !matches!(
                state.plan[i].action,
                RebaseAction::Squash | RebaseAction::Fixup | RebaseAction::Drop
            )
        })
        .ok_or_else(|| {
            RebaseError::InvalidPlan(
                "a squash/fixup group has no leader — validate_plan should have rejected this \
                 plan"
                    .to_string(),
            )
        })
}

/// `head` is the group's commit already: on `group_parent`, with the group's message and the
/// leader's author, as the members' amends leave it.
fn is_group_commit(
    head: &git2::Commit<'_>,
    group_parent: Oid,
    message: &str,
    author: &git2::Signature<'_>,
) -> bool {
    let theirs = head.author();
    head.parent_ids().eq([group_parent])
        && crate::message_text::message(head) == message
        && theirs.name_bytes() == author.name_bytes()
        && theirs.email_bytes() == author.email_bytes()
        && theirs.when() == author.when()
}

/// The message of the group's commit: the leader's `combined_message`, else a `Reword`ed
/// leader's new message (what the user asked this commit to say), else the leader's own. Never
/// the last member's: the leader is the semantically-original commit for the whole group.
fn group_message(repo: &Repository, state: &RebaseState) -> Result<String, RebaseError> {
    let leader = &state.plan[group_leader(state)?];
    Ok(match (&leader.combined_message, &leader.action) {
        (Some(message), _) => message.clone(),
        (None, RebaseAction::Reword { message }) => message.clone(),
        (None, _) => {
            crate::message_text::message(&repo.find_commit(Oid::from_str(&leader.commit_id)?)?)
        }
    })
}

/// What follows a landed step (committed here, or by hand and adopted; `landed` is false for
/// one that added nothing and was left out): if the entry ends a squash/fixup group, collapse
/// the group; then record what was rewritten, re-baseline `expected_head` and forget git's
/// paused pick.
fn after_landed(
    repo: &Repository,
    state: &mut RebaseState,
    hooks: &mut HookOptions<'_>,
    landed: bool,
) -> Result<(), RebaseError> {
    let committer = crate::identity::committer(repo)?;
    if ends_a_group(&state.plan, state.cursor) {
        let leader_index = group_leader(state)?;
        // The group's commit keeps the LEADER's author and message, not the last member's.
        let leader_commit =
            repo.find_commit(Oid::from_str(&state.plan[leader_index].commit_id)?)?;
        let combined_message = group_message(repo, state)?;
        let leader_author = crate::message_text::author(&leader_commit)?;

        let head = repo.head()?.peel_to_commit()?;
        let group_parent = repo.find_commit(state.group_start_parent.ok_or_else(|| {
            RebaseError::InvalidPlan(
                "ends_a_group fired without a recorded group_start_parent — internal rebase \
                 state error"
                    .to_string(),
            )
        })?)?;
        // Every step of the group added nothing and was left out (#1150): no commit, as git
        // leaves none.
        let final_oid = if head.id() == group_parent.id() {
            None
        } else if is_group_commit(&head, group_parent.id(), &combined_message, &leader_author) {
            // The members amended the group's commit as they landed (#1368): it is the one.
            Some(head.id())
        } else {
            // A chain to collapse (steps committed by hand during a pause). No `HeadUpdate`:
            // libgit2 rejects a ref-updating commit() whose first parent isn't the ref's
            // *current* target, the last commit of the chain. Create the commit untethered,
            // then move HEAD to it directly.
            let final_oid = crate::commit::create_signed_reporting(
                repo,
                hooks,
                None,
                &leader_author,
                &committer,
                &combined_message,
                &head.tree()?,
                &[&group_parent],
            )?;
            let final_commit = repo.find_commit(final_oid)?;
            let action = action_name(&state.plan[state.cursor].action);
            repo.reference("HEAD", final_oid, true, &step_reflog(action, &final_commit))?;
            Some(final_oid)
        };
        if let Some(final_oid) = final_oid {
            // Every commit of the group became this one, as git lists them.
            for entry in &state.plan[leader_index..=state.cursor] {
                if entry.action != RebaseAction::Drop {
                    state
                        .rewritten
                        .push((Oid::from_str(&entry.commit_id)?, final_oid));
                }
            }
        }
        state.group_start_parent = None;
    } else if landed && !starts_a_group(&state.plan, state.cursor) {
        let head = repo.head()?.peel_to_commit()?.id();
        let original = Oid::from_str(&state.plan[state.cursor].commit_id)?;
        state.rewritten.push((original, head));
    }

    // This function is the only place (besides `start_rebase`'s initial detach) that moves HEAD
    // during a rebase, so re-baseline the drift check from wherever it just landed.
    state.expected_head = repo.head()?.peel_to_commit()?.id();
    state.split_parts = 0;
    record_update_refs(repo, state)?;
    // The step is committed: forget its CHERRY_PICK_HEAD/MERGE_MSG, so a later stop (an error
    // before the next pick, a failed `finish`) is a clean state, never a stale pick. Only the
    // pick's own files: a terminal bisect goes on (#249).
    crate::commit::clear_operation_files(repo)?;

    Ok(())
}

fn conflicted_paths(repo: &Repository) -> Result<Vec<String>, RebaseError> {
    let index = repo.index()?;
    let mut files = Vec::new();
    for conflict in index.conflicts()? {
        let conflict = conflict?;
        if let Some(path) = conflict_path(&conflict) {
            if !files.contains(&path) {
                files.push(path);
            }
        }
    }
    Ok(files)
}

/// Moves the original branch to the rebased HEAD and reattaches HEAD. The branch must still be
/// where the rebase found it (compare-and-swap): a branch moved during the pause (another
/// worktree, `git branch -f`) would otherwise lose those commits. On an error the caller keeps
/// the state with `cursor == plan.len()`, and Continue retries; `start_rebase` hands it back in
/// `RebaseError::StillPaused` (#1539). An error after the branch moved leaves it at HEAD, which
/// the retry, `rebase_health` and Abort take as this rebase's own doing.
fn finish(
    repo: &Repository,
    state: &RebaseState,
    hooks: &mut HookOptions<'_>,
) -> Result<RebaseStepResult, RebaseError> {
    let branch = short_branch(&state.original_branch_ref);
    let current = match repo.find_reference(&state.original_branch_ref) {
        Ok(reference) => reference.target(),
        Err(error) if error.code() == git2::ErrorCode::NotFound => {
            return Err(RebaseError::BranchMissing { branch })
        }
        Err(error) => return Err(error.into()),
    };
    let final_oid = repo.head()?.peel_to_commit()?.id();
    // Already at HEAD: this retries a `finish` that moved the branch, then failed (#1539).
    if current != Some(final_oid) {
        if current != Some(state.original_tip) {
            return Err(RebaseError::BranchMoved { branch });
        }
        repo.reference_matching(
            &state.original_branch_ref,
            final_oid,
            true,
            state.original_tip,
            &format!(
                "rebase (finish): {} onto {}",
                state.original_branch_ref, state.onto
            ),
        )
        .map_err(|error| match error.code() {
            git2::ErrorCode::Modified => RebaseError::BranchMoved {
                branch: branch.clone(),
            },
            _ => error.into(),
        })?;
    }
    move_stacked_branches(repo, state);
    return_to_branch(repo, &state.original_branch_ref, "finish")?;
    // Clears CHERRY_PICK_HEAD and any other in-progress-operation state left behind by the
    // `cherrypick()` calls in `advance` — without this, `repo.state()` stays `CherryPick` even
    // though the rebase (from this module's own state machine's point of view) is done. Only
    // the pick's own files: a terminal bisect goes on (#249).
    crate::commit::clear_operation_files(repo)?;
    // Before the autostash comes back, as in git (#1360).
    crate::hooks::run_post_rewrite(repo, "rebase", &state.rewritten, hooks);
    Ok(RebaseStepResult::Done)
}

/// `refs/heads/topic` → `topic`.
fn short_branch(branch_ref: &str) -> String {
    branch_ref
        .strip_prefix("refs/heads/")
        .unwrap_or(branch_ref)
        .to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RebaseAbort {
    /// HEAD went back to the branch. `false` when HEAD was left where it is because the rebase
    /// no longer owned it (HEAD moved, the branch is gone, another operation is paused).
    pub restored: bool,
}

/// Ends a paused rebase, like `abort_sequence` (the caller forgets the state only on `Ok`):
///
/// - HEAD is where the rebase left it (or is the paused step committed by hand), the branch is still at the tip the rebase started from and
///   git has nothing else paused: go back to the branch with a forced checkout, as `git rebase
///   --abort` does. `restored: true`. A branch that a failed `finish` already moved to HEAD
///   (#1539) is first put back at that tip, as `git rebase --abort` resets it.
/// - A fold's Abort that got back to the branch but couldn't take the `fixup!` commit off
///   ([`is_half_aborted_fold`]) is finished: `restored: true` (#1545).
/// - Otherwise (the rebase diverged) HEAD and every ref stay where they are. With HEAD still at
///   `expected_head`, this rebase's paused step is undone like `git cherry-pick --abort`; with
///   HEAD moved, only git's paused-pick state is forgotten, so work staged elsewhere survives.
///   `restored: false`.
pub fn abort_rebase(repo: &Repository, state: &RebaseState) -> Result<RebaseAbort, RebaseError> {
    crate::valueless_setting::refuse_for_checkout::<RebaseError>(repo)?;
    // `git rebase --abort` first drops the preimages nobody resolved (#1404).
    crate::rerere::clear(repo);
    let own_pick = is_own_paused_step(repo, state);
    let other_operation = !crate::repo::no_operation(repo) && !own_pick;
    let at_expected = head_at_expected(repo, state)?;
    // The branch must still be where the rebase found it: a branch moved outside is a
    // divergence, and Abort then leaves HEAD (and any work made during the pause) alone (D3).
    let tip = match repo.find_reference(&state.original_branch_ref) {
        Ok(reference) => reference.target(),
        Err(error) if error.code() == git2::ErrorCode::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    // A `finish` that moved the branch and then failed (#1539) left it at HEAD: still ours.
    let finish_moved = tip != Some(state.original_tip) && moved_by_finish(state, tip);
    let branch_unmoved = tip == Some(state.original_tip);
    // A step committed by hand that Continue would adopt is still a pause (`rebase_health`
    // says Paused), so it is aborted like one.
    let paused_here = at_expected || is_step_committed_by_hand(repo, state)?;
    if paused_here && (branch_unmoved || finish_moved) && !other_operation {
        if finish_moved {
            // As `git rebase --abort`, which resets the branch to where the rebase found it.
            repo.reference_matching(
                &state.original_branch_ref,
                state.original_tip,
                true,
                state.expected_head,
                &format!("rebase (abort): returning to {}", state.original_branch_ref),
            )?;
        }
        // A file another program holds open is named (#303, in `check_out_original`).
        check_out_original_branch(repo, &state.original_branch_ref, state.original_tip)?;
        reattach_original_branch(repo, &state.original_branch_ref)?;
        return back_on_branch(repo, state);
    }
    if !other_operation && is_half_aborted_fold(repo, state)? {
        crate::commit::clear_operation_files(repo)?;
        return back_on_branch(repo, state);
    }
    if at_expected {
        let own_conflicts = crate::repo::no_operation(repo) && {
            let mut index = repo.index()?;
            index.read(false)?;
            index.has_conflicts()
        };
        if own_pick || own_conflicts {
            // HEAD is where the rebase left it, so the index holds this rebase's step: undo it
            // like `git cherry-pick --abort`.
            crate::merge::abort_merge(repo)?;
        }
    } else if own_pick {
        // HEAD moved (e.g. `git checkout other`): the index may now hold work staged there, so
        // only forget git's paused pick and leave the index and work tree alone.
        crate::commit::clear_operation_files(repo)?;
    }
    // HEAD isn't back on the branch: the autostash waits in the stash list instead.
    crate::autostash::keep(repo, &crate::autostash::rebase_file(repo))?;
    Ok(RebaseAbort { restored: false })
}

/// The end of an Abort, once HEAD is back on the branch at `original_tip`.
fn back_on_branch(repo: &Repository, state: &RebaseState) -> Result<RebaseAbort, RebaseError> {
    // `git rebase --abort` puts the autostash back (#1332). Before the fold's changes are staged
    // again: it was made on the `fixup!` commit, and a pop refuses over staged changes.
    crate::autostash::apply(repo, &crate::autostash::rebase_file(repo))?;
    if let Some(base) = state.fold_base {
        // A paused fold (#883): the branch is back at the fold's fixup commit; take it off,
        // so its changes are staged again as before the fold.
        crate::fold::put_back(repo, &state.original_branch_ref, state.original_tip, base)?;
    }
    Ok(RebaseAbort { restored: true })
}

/// An Abort of a fold went back to the branch and then couldn't take the `fixup!` commit off,
/// the branch being locked (#1545): HEAD is on the branch, still at that commit. A branch moved
/// or committed on since isn't. Taking the commit off moves only the branch, so whatever was
/// edited or staged since stays.
fn is_half_aborted_fold(repo: &Repository, state: &RebaseState) -> Result<bool, git2::Error> {
    if state.fold_base.is_none() {
        return Ok(false);
    }
    let head = repo.head()?;
    Ok(head.name().ok() == Some(state.original_branch_ref.as_str())
        && head.target() == Some(state.original_tip))
}

/// Undoes an in-progress rebase: the original branch ref is never touched while a rebase runs —
/// only the detached HEAD moves — so recovery is just reattaching to it
/// ([`reattach_original_branch`]) and force-checking-out its tree over whatever the in-progress
/// rebase left in the working directory/index. Shared by `abort_rebase` and `start_rebase`'s
/// post-detach rollback. Both run only while the branch is still at `original_tip`, so this
/// restores a tree the user already had (#161): its case collisions are not "brought in".
///
/// Check out first, reattach after: a refused checkout (a folder that can't be written) then
/// leaves HEAD detached where the rebase left it, so Abort can simply be retried.
fn check_out_original_branch(
    repo: &Repository,
    branch_ref: &str,
    original_tip: Oid,
) -> Result<(), RebaseError> {
    let tree = repo.find_reference(branch_ref)?.peel_to_tree()?;
    let original_tree = repo.find_commit(original_tip)?.tree()?;
    check_out_known_tree(repo, &tree, &original_tree)
}

/// Attaches HEAD to the branch [`check_out_original_branch`] checked out and forgets git's
/// paused pick. When HEAD can't be moved (another git process holds its lock), the rebase stays
/// paused, so the tree goes back to HEAD's (#1542): Continue would commit the branch's tree as
/// the paused step.
fn reattach_original_branch(repo: &Repository, branch_ref: &str) -> Result<(), RebaseError> {
    if let Err(error) = return_to_branch(repo, branch_ref, "abort") {
        // If this fails too, Continue refuses what is left (`ChangesInTheWay`).
        let _ = check_out_step(repo);
        return Err(error.into());
    }
    crate::commit::clear_operation_files(repo)?;
    Ok(())
}

/// Puts the index and work tree at HEAD, where the last landed step left them, and forgets
/// git's paused pick (first: without it Continue applies the step again instead of committing
/// the index).
fn check_out_step(repo: &Repository) -> Result<(), RebaseError> {
    crate::commit::clear_operation_files(repo)?;
    let tree = repo.head()?.peel_to_tree()?;
    check_out_known_tree(repo, &tree, &tree)
}

/// A forced checkout of `tree`, whose case collisions the user already had in `original_tree`.
fn check_out_known_tree(
    repo: &Repository,
    tree: &git2::Tree<'_>,
    original_tree: &git2::Tree<'_>,
) -> Result<(), RebaseError> {
    // A picked commit can bring in a case pair (`A` and `a`) under `core.ignorecase`, which
    // `start_rebase` can't check up front (#511): split between HEAD, the index and the disk.
    // libgit2's forced checkout of a pair keeps one of it in the index and may delete the
    // other's file (#403), so the checkout leaves the pair out and its files are written
    // directly, as undo does: Abort must always work.
    let target = crate::worktree_guard::GuardSource::Tree(tree);
    let pairs =
        crate::worktree_guard::case_pairs_for_abort::<RebaseError, &str>(repo, &target, None)?;
    // As Reset hard (#1145, #1172): a forced checkout of the whole tree would write every file
    // outside a sparse checkout and drop the skip-worktree marks. An edited skip-worktree file
    // is left as it is rather than refused: Abort must always work.
    let (mut marks, left) = {
        let mut index = repo.index()?;
        index.read(false)?;
        let mut marks = crate::index_marks::marks_after(repo, &index, tree)?;
        let mut left = crate::index_marks::left_alone::<RebaseError>(repo, &index, tree, &marks)?;
        crate::index_marks::apply_sparse_patterns::<RebaseError>(
            repo, &index, tree, &mut marks, &mut left,
        )?;
        (marks, left.paths)
    };
    let submodules = crate::kept_submodules::around_forced(repo, tree)?;
    if pairs.is_empty() && left.is_empty() && submodules.is_empty() {
        check_out_original(repo, tree, original_tree, None)?;
    } else {
        let others = crate::index_marks::paths_except(repo, tree, |path| {
            pairs.contains(path) || left.contains(path) || submodules.contains(path)
        })?;
        // No paths would mean the whole tree.
        if !others.is_empty() {
            check_out_original(repo, tree, original_tree, Some(&others))?;
        }
        submodules.finish_folders(repo, &marks.skip_worktree)?;
        crate::worktree_guard::restore_case_pairs::<RebaseError>(repo, tree, &pairs)?;
        crate::index_marks::remove_left_out_files(repo, &mut marks);
        // The limited checkout updated only the other paths' entries; the pair's, the ones left
        // alone (and any conflict on them) go too.
        let mut index = repo.index()?;
        index.read(true)?;
        crate::index_marks::reset_index_to_tree(&mut index, tree, &marks.skip_worktree)?;
    }
    Ok(())
}

/// With `rebase.updateRefs`, the local branches at the plan's commits (#1333), as git's
/// `todo_list_add_update_ref_commands` finds them: not the rebased branch, not one a worktree
/// holds (git's `branch_checked_out`), and not one at a commit `leave_out_upstream` dropped
/// (git leaves those out of the todo). Each takes HEAD where git's `update-ref` line would run,
/// after its commit's entry: see [`update_steps`].
fn stacked_branches(
    repo: &Repository,
    given: &[RebaseAction],
    plan: &[RebasePlanEntry],
    original_branch_ref: &str,
    onto: Oid,
    tip: Oid,
) -> Result<Vec<UpdateRef>, RebaseError> {
    let enabled = match crate::remote_url_includes::config(repo)?
        .snapshot()?
        .get_bool("rebase.updateRefs")
    {
        Ok(enabled) => enabled,
        Err(error) if error.code() == git2::ErrorCode::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    if !enabled {
        return Ok(Vec::new());
    }
    let held: Vec<String> = crate::repo::branches_held(repo, crate::repo::HoldRule::MoveOrDelete)?
        .into_iter()
        .map(|held| format!("refs/heads/{}", held.branch))
        .collect();
    let mut at_commit: std::collections::HashMap<Oid, Vec<String>> = Default::default();
    for branch in repo.branches(Some(git2::BranchType::Local))? {
        let (branch, _) = branch?;
        let reference = branch.get();
        let (Some(name), Some(target)) = (reference.name().ok(), reference.target()) else {
            continue;
        };
        if name != original_branch_ref && !held.iter().any(|held| held == name) {
            at_commit.entry(target).or_default().push(name.to_string());
        }
    }
    let steps = update_steps(repo, plan, onto, tip)?;
    let mut update_refs = Vec::new();
    for (index, entry) in plan.iter().enumerate() {
        let left_out = entry.action == RebaseAction::Drop && given[index] != RebaseAction::Drop;
        let commit = Oid::from_str(&entry.commit_id)?;
        let Some(names) = at_commit.get(&commit).filter(|_| !left_out) else {
            continue;
        };
        for name in names {
            update_refs.push(UpdateRef {
                name: name.clone(),
                before: commit,
                step: steps[index],
                after: steps[index].is_none().then_some(onto),
            });
        }
    }
    update_refs.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(update_refs)
}

/// For each plan entry, where an `update-ref` line for its commit runs: the plan entry after
/// which it takes HEAD (`None`: before the first). git puts the line right after the commit's
/// line in the todo it generates, in history order; reordering moves the other lines around
/// it. So the entries that kept their history order (the longest such run, preferring to keep
/// entries that aren't squash or fixup) stay put, and the others count as moved, each placed
/// right after the entry it now follows, as `--autosquash` places a fixup: an `update-ref` line
/// runs after the last kept entry at or before its commit in the history, and after the moved
/// entries that directly follow that one.
fn update_steps(
    repo: &Repository,
    plan: &[RebasePlanEntry],
    onto: Oid,
    tip: Oid,
) -> Result<Vec<Option<usize>>, RebaseError> {
    let mut history = Vec::new();
    let mut walk = repo.revwalk()?;
    walk.push(tip)?;
    walk.hide(onto)?;
    walk.simplify_first_parent()?;
    for oid in walk {
        history.push(oid?.to_string());
    }
    history.reverse();
    let positions: Option<Vec<usize>> = plan
        .iter()
        .map(|entry| history.iter().position(|id| *id == entry.commit_id))
        .collect();
    // Not the branch's history (a plan made some other way): take the plan's own order.
    let positions = positions.unwrap_or_else(|| (0..plan.len()).collect());

    // The heaviest run of entries in increasing history order (O(n²), plans are short).
    let weight = |entry: &RebasePlanEntry| match entry.action {
        RebaseAction::Squash | RebaseAction::Fixup => 1,
        _ => 2,
    };
    let mut best: Vec<(usize, Option<usize>)> = Vec::with_capacity(plan.len());
    for index in 0..plan.len() {
        let mut here = (weight(&plan[index]), None);
        for before in 0..index {
            if positions[before] < positions[index]
                && best[before].0 + weight(&plan[index]) > here.0
            {
                here = (best[before].0 + weight(&plan[index]), Some(before));
            }
        }
        best.push(here);
    }
    let mut kept = vec![false; plan.len()];
    let mut next = (0..plan.len()).max_by_key(|&index| (best[index].0, std::cmp::Reverse(index)));
    while let Some(index) = next {
        kept[index] = true;
        next = best[index].1;
    }

    Ok((0..plan.len())
        .map(|index| {
            let anchor = (0..plan.len())
                .filter(|&other| kept[other] && positions[other] <= positions[index])
                .max_by_key(|&other| positions[other])?;
            let moved_after = (anchor + 1..plan.len()).take_while(|&next| !kept[next]);
            Some(moved_after.last().unwrap_or(anchor))
        })
        .collect())
}

/// After the entry at the cursor is done: the branches whose `update-ref` lines have run take
/// HEAD. Inside a squash/fixup group, where git amends one commit and Browsitory lands a chain
/// it joins at the end, only right after the group's first commit (HEAD the same as git's);
/// later lines wait for the joined commit.
fn record_update_refs(repo: &Repository, state: &mut RebaseState) -> Result<(), RebaseError> {
    if state
        .update_refs
        .iter()
        .all(|update| update.after.is_some())
    {
        return Ok(());
    }
    let head = repo.head()?.peel_to_commit()?;
    if let Some(group_parent) = state.group_start_parent {
        if head.parent_id(0).ok() != Some(group_parent) {
            return Ok(());
        }
    }
    let cursor = state.cursor;
    for update in &mut state.update_refs {
        if update.after.is_none() && update.step.is_some_and(|step| step <= cursor) {
            update.after = Some(head.id());
        }
    }
    Ok(())
}

/// `finish`'s `update-ref`s: each branch moves from where it was to its new commit, with git's
/// reflog message. One moved or deleted meanwhile stays as it is (git leaves it too, but stops
/// the rebase with an error).
fn move_stacked_branches(repo: &Repository, state: &RebaseState) {
    for update in &state.update_refs {
        let Some(after) = update.after.filter(|after| *after != update.before) else {
            continue;
        };
        let _ = repo.reference_matching(
            &update.name,
            after,
            true,
            update.before,
            "rewritten during rebase",
        );
    }
}

/// Attaches HEAD to `branch_ref` with git's `rebase (finish|abort): returning to <branch>`
/// reflog message, which `@{-1}` skips (#1330).
fn return_to_branch(repo: &Repository, branch_ref: &str, how: &str) -> Result<(), git2::Error> {
    repo.reference_symbolic(
        "HEAD",
        branch_ref,
        true,
        &format!("rebase ({how}): returning to {branch_ref}"),
    )?;
    Ok(())
}

/// The name git's reflog gives a step (`rebase (<name>): <subject>`).
fn action_name(action: &RebaseAction) -> &'static str {
    match action {
        RebaseAction::Pick => "pick",
        RebaseAction::Reword { .. } => "reword",
        RebaseAction::Edit => "edit",
        RebaseAction::Squash => "squash",
        RebaseAction::Fixup => "fixup",
        RebaseAction::Drop => "drop",
    }
}

/// git's reflog message for a step that moved HEAD to `commit`.
fn step_reflog(action: &str, commit: &git2::Commit<'_>) -> String {
    format!(
        "rebase ({action}): {}",
        crate::message_text::first_line(commit)
    )
}

/// `check_out_known_tree`'s forced checkout of `tree`, limited to the literal `paths` when
/// given. The forced checkout writes (and deletes) through a symlink that replaced a tracked file
/// or folder; such links are removed first, like git (#114).
fn check_out_original(
    repo: &Repository,
    tree: &git2::Tree,
    original_tree: &git2::Tree,
    paths: Option<&[Vec<u8>]>,
) -> Result<(), RebaseError> {
    crate::worktree_guard::prepare_forced_checkout_known::<RebaseError, _>(
        repo,
        Some(&crate::worktree_guard::GuardSource::Tree(tree)),
        paths,
        Some(original_tree),
    )?;
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.force();
    if let Some(paths) = paths {
        checkout.disable_pathspec_match(true);
        for path in paths {
            checkout.path(path.as_slice());
        }
    }
    // A file another program holds open: say so, not libgit2's raw error (#303). Aborting again
    // rewrites everything, so nothing is rolled back; the message says whether the checkout
    // had already put some files back (#321).
    let written = crate::partial_checkout::Written::default();
    let filters = written.record(repo, &mut checkout);
    repo.checkout_tree(tree.as_object(), Some(&mut checkout))
        .map_err(|error| {
            let during = if written.is_empty() {
                crate::HeldDuring::RolledBack
            } else {
                crate::HeldDuring::RebaseAbort
            };
            crate::worktree_guard::held_open::<RebaseError>(repo.workdir(), during)(error)
        })?;
    filters.check()?;
    Ok(())
}
