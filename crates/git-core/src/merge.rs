use git2::{IndexConflict, Repository};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MergeError {
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
    /// A file to stage or write uses an external filter driver (#1063); nothing changed.
    #[error(transparent)]
    ExternalFilter(#[from] crate::ExternalFilter),
    #[error("failed to write resolved file: {0}")]
    Io(#[from] std::io::Error),
    #[error("repository has no working directory (bare repository)")]
    NoWorkdir,
    #[error("no conflict found for path '{0}'")]
    NoConflict(String),
    #[error("'{0}' is an add/delete conflict, not a text conflict")]
    NotATextConflict(String),
    /// `conflict_hunks` on a binary file: it has no lines to split into blocks (#720).
    #[error("'{0}' is a binary file. Use one side's whole file, or resolve it with git.")]
    BinaryConflict(String),
    #[error("no merge is currently in progress")]
    NotMerging,
    #[error("a merge is already in progress or has unresolved conflicts")]
    AlreadyMerging,
    #[error("'{0}' is a text conflict, not an add/delete conflict")]
    NotAnAddDeleteConflict(String),
    #[error("Can't fast-forward: '{0}' has diverged from the current branch.")]
    NotFastForward(String),
    #[error("'{0}' is a symlink or submodule conflict. Resolve it with git.")]
    UnsupportedEntry(String),
    #[error("'{0}' is inside a symlinked folder; resolve it with git.")]
    SymlinkedFolder(String),
    /// Mark resolved on a FIFO, socket or device (#165): libgit2 would block reading it.
    #[error(
        "'{0}' is a FIFO, socket or device, not a regular file; replace it before marking it \
         resolved."
    )]
    NotAFile(String),
    /// Mark resolved on a file it can't open safely: no permission, being deleted (Windows), or
    /// swapped for a link at that moment (#199).
    #[error("'{0}' can't be read safely; check its permissions and try again.")]
    Unreadable(String),
    /// Mark resolved on a folder that can't be staged as a nested repository's commit, which is
    /// the only way git stages a folder (#213). Nothing was staged.
    #[error("{}", .1.message(.0))]
    FolderNotStaged(String, NotStagedReason),
    #[error("{0}")]
    LinkedFolder(#[from] crate::LinkedFolder),
    /// The file to write is read-only; nothing was written (#209).
    #[error("'{0}' is read-only. Make it writable, then try again.")]
    ReadOnlyFile(String),
    /// Windows: another program keeps the file open so it can't be replaced; nothing was
    /// written (#239).
    #[error("'{0}' is open in another program. Close it, then try again.")]
    FileInUse(String),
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
    /// libgit2 merged a file and a folder of the same name without a conflict; nothing was
    /// changed (#410).
    #[error(transparent)]
    FileFolderConflict(#[from] crate::FileFolderConflict),
    /// `core.ignorecase` can't be read, so the case-collision check can't run (#225).
    #[error(transparent)]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    /// Windows: a checkout stopped at a file another program holds open (#303).
    #[error(transparent)]
    HeldOpen(#[from] crate::HeldOpen),
    /// Abort would reset a path the operation touched (staged) whose work-tree file was changed
    /// again since: both versions would be lost. git's `reset --merge` refuses the same way
    /// ("Entry '…' not uptodate"); nothing was changed.
    #[error(
        "Abort would discard your changes to '{0}'. Save them elsewhere or discard them, then \
         try again."
    )]
    WouldDiscard(String),
    /// Abort reset the files but couldn't remove one of git's merge/cherry-pick/revert state
    /// files (`commit::clear_operation_files`).
    #[error("Couldn't remove git's merge state: {0}")]
    StateFiles(#[source] std::io::Error),
    /// Abort during a `git rebase` or `git am` started in a terminal: the paused step is the
    /// rebase's, which only the terminal ends (#263). Nothing was changed.
    #[error(transparent)]
    TerminalRebase(#[from] crate::repo::TerminalRebaseInProgress),
    /// A setting written without a value that libgit2 would crash on (#1182); nothing
    /// changed.
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
    /// Stashing the local changes for `merge.autoStash`, or putting them back, failed (#1332).
    #[error(transparent)]
    Stash(#[from] crate::stash::StashError),
    /// A merge with "No fast-forward" into the unborn branch `{0}` (#1361), refused with git's
    /// words; nothing changed.
    #[error(
        "Non-fast-forward commit does not make sense into an empty head: '{0}' has no commits \
         yet. Merge with fast-forward instead."
    )]
    MergeCommitIntoUnborn(String),
    /// A squash merge into the unborn branch `{0}` (#1361), refused with git's words; nothing
    /// changed.
    #[error(
        "Squash commit into empty head not supported yet: '{0}' has no commits yet. Merge \
         without squashing instead."
    )]
    SquashIntoUnborn(String),
    /// `merge.verifySignatures` and the commit to merge has no good, trusted signature (#1440),
    /// refused with git's words; nothing changed.
    #[error(transparent)]
    Unverified(#[from] crate::signing::UnverifiedCommit),
    /// The checkout ran, but HEAD or the branch couldn't be moved, and the files didn't all come
    /// back (#1544).
    #[error(transparent)]
    FilesNotPutBack(#[from] crate::before_checkout::FilesNotPutBack),
}

/// Why Mark resolved didn't stage a folder (`MergeError::FolderNotStaged`, #213).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotStagedReason {
    /// No repository: a folder of plain files, a `.git` that is a link or missing its git
    /// folder (a `gitdir:` to a folder that is gone), or no HEAD.
    NotARepository,
    /// A repository whose branch has no commit yet.
    NoCommit,
    /// A linked worktree whose `commondir` names a folder that doesn't exist. (git writes it
    /// as `../..` inside the git folder, so a moved main repository shows up as a missing or
    /// outside git folder instead.)
    MainRepositoryGone,
    /// A repository whose git folder (or main repository) is outside the work tree, or at an
    /// absolute path not spelled like the work tree root (a symlinked or case-folded spelling,
    /// an 8.3 name, `\\?\`): never opened (#213).
    GitFolderOutside,
    /// A repository whose checked-out commit Browsitory can't read; what it can't read.
    Unsupported(&'static str),
}

impl NotStagedReason {
    fn message(&self, path: &str) -> String {
        match self {
            Self::MainRepositoryGone => format!(
                "'{path}' is a linked worktree whose main repository can't be found: its git \
                 folder's `commondir` names a folder that doesn't exist. Stage it with \
                 `git add {path}` in a terminal once git can read it."
            ),
            Self::GitFolderOutside => format!(
                "'{path}' has its git folder outside the work tree, or at a path Browsitory \
                 can't match to it. Stage it with `git add {path}` in a terminal."
            ),
            Self::NotARepository => format!(
                "'{path}' is a folder Browsitory can't read as a repository: it has no `.git`, \
                 or its `.git` is a link or names a git folder that can't be found. To stage it \
                 anyway, run `git add {path}` in a terminal."
            ),
            Self::NoCommit => format!(
                "'{path}' is a repository without a commit checked out. Commit in it first, \
                 then try again."
            ),
            Self::Unsupported(what) => format!(
                "Browsitory can't read which commit the repository '{path}' has checked out \
                 ({what}). Stage it with `git add {path}` in a terminal."
            ),
        }
    }
}

/// Refuses while a symlink stands where HEAD, the index or the merge's outcome has a folder: a
/// fast-forward checks out `theirs`' tree, any other merge writes the merged index, which is
/// returned (`None` for a fast-forward). One that holds a file and a folder of the same name
/// libgit2 didn't see as a conflict is written by `merge_with_file_folder_conflict` (#410,
/// #416), and an outcome (merged index or fast-forward tree) holding a case pair HEAD doesn't
/// is refused while `core.ignorecase` is on (#522).
fn refuse_unsafe_merge(
    repo: &Repository,
    theirs: &git2::Commit,
    fast_forward: bool,
) -> Result<Option<git2::Index>, MergeError> {
    use crate::worktree_guard::{GuardSource, Incoming};
    let ours = repo.head()?.peel_to_commit()?;
    let our_tree = ours.tree()?;
    if fast_forward {
        let tree = theirs.tree()?;
        crate::worktree_guard::refuse_linked_folders::<MergeError>(
            repo,
            &[Incoming::Checkout(&tree)],
        )?;
        // libgit2's ignore-case index keeps one name of a case pair the checkout brings in and
        // doesn't write the other's file (#522).
        crate::worktree_guard::refuse_case_pair_brought_in::<MergeError>(
            repo,
            &GuardSource::Tree(&tree),
            Some(&our_tree),
        )?;
        return Ok(None);
    }
    let merged = repo.merge_commits(&ours, theirs, None)?;
    // libgit2's merge writes the index and its state even when its checkout is refused (#1063).
    crate::external_filter::refuse_merged::<MergeError>(repo, &our_tree, &merged)?;
    // The link check first: its refusal is the more specific one when the "file" is a link.
    crate::worktree_guard::refuse_linked_folders::<MergeError>(
        repo,
        &[Incoming::MergeAsConflict(&merged)],
    )?;
    // libgit2's ignore-case index would keep one name of a case pair the merge brings in, and
    // the merge would be committed without the other (#522).
    crate::worktree_guard::refuse_case_pair_brought_in::<MergeError>(
        repo,
        &GuardSource::Index(&merged),
        Some(&our_tree),
    )?;
    Ok(Some(merged))
}

/// A merge (or squash, when `merge_head` is `None`) whose result holds a file and a folder of
/// the same name, which libgit2 merges without a conflict and can't check out (#410). Does what
/// git does: `merged` is rewritten into libgit2's own file/folder conflict shape
/// (`file_folder::record_as_conflicts`), written as the index and checked out (HEAD's file
/// becomes `c~HEAD`, the folder's files are written), and the merge state is left as
/// libgit2's `merge` does, with `merge_head`'s message (`merge_msg::merge_message`) and git's
/// list of the conflicts as `MERGE_MSG`. Returns the conflicted files.
fn merge_with_file_folder_conflict(
    repo: &Repository,
    merged: git2::Index,
    merge_head: Option<(git2::Oid, &str)>,
    their_label: &str,
) -> Result<Vec<String>, MergeError> {
    // libgit2's merge checkout is safe and refuses a local change in the way.
    let how = crate::file_folder::ConflictCheckout {
        our_label: "HEAD",
        their_label,
        untracked: None,
        skip_local_changes: false,
    };
    let index = crate::file_folder::check_out_as_conflicts::<MergeError>(repo, merged, how)?;
    let files = conflicted_files(&index)?;
    if let Some((their_id, message)) = merge_head {
        let git_dir = repo.path();
        std::fs::write(git_dir.join("MERGE_HEAD"), format!("{their_id}\n"))?;
        std::fs::write(git_dir.join("MERGE_MODE"), "")?;
        crate::merge_msg::write(repo, message, &index)?;
    }
    Ok(files)
}

/// Refuses a path whose existing parent folders include a symlink, so a resolution can never
/// write or delete outside the work tree through one.
fn ensure_inside_workdir(workdir: &Path, path: &str) -> Result<(), MergeError> {
    crate::stage::ensure_no_symlinked_parent(workdir, Path::new(path)).map_err(
        |error| match error {
            crate::stage::StageError::Io(error) => MergeError::Io(error),
            _ => MergeError::SymlinkedFolder(path.to_string()),
        },
    )
}

/// How "Merge into current branch" may move the branch, like `git merge --ff`, `--no-ff`
/// and `--ff-only`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FastForward {
    /// Fast-forward when possible, else create a merge commit.
    #[default]
    Allow,
    /// Always create a merge commit, even when a fast-forward is possible.
    Never,
    /// Fast-forward or refuse (`MergeError::NotFastForward`).
    Only,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MergeOptions {
    pub fast_forward: FastForward,
    /// Stage the combined changes without committing or recording a merge (`--squash`).
    /// Ignores `fast_forward`.
    pub squash: bool,
    /// The merge of "Pull → Merge" (#1401): `target` is the upstream's remote-tracking branch,
    /// and the merge is named as `git pull` names it, by the remote's branch and URL.
    pub pull: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    UpToDate,
    FastForwarded,
    Merged,
    /// Squash merge staged the combined changes and wrote `SQUASH_MSG`; nothing is committed
    /// and no merge is in progress.
    Squashed,
    Conflicted {
        files: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictSegment {
    Clean {
        content: String,
    },
    /// One conflicting block: each side's lines, and the common ancestor's lines (`base`, empty
    /// when the file has no ancestor, as in an add/add conflict).
    Conflict {
        ours: String,
        base: String,
        theirs: String,
    },
}

/// What `git pull` runs once its merge is made (#1411): with `submodule.recurse`, every
/// initialized submodule checked out at its recorded commit, recursively (`git submodule update
/// --recursive --checkout`). For "Pull → Merge" ([`MergeOptions::pull`]): after a fast-forward
/// or an up-to-date merge, and after the commit concluding a merge that stopped without
/// conflicts; never after one that conflicted, as git's pull stops there.
pub fn update_submodules_after_pull(
    repo: &Repository,
) -> Result<(), crate::submodule::SubmodulesNotUpdated> {
    crate::submodule_recurse::update_after_pull(repo, false)
}

/// Merges `target` into the current branch. `target` is a local branch name, a full ref name
/// when it starts with `refs/` (a remote-tracking branch, as the "Pull has diverged → Merge" path
/// passes it, or a tag), or a commit by its full id (#1393).
///
/// With `merge.autoStash` the tracked local changes are stashed first, as `git merge` does
/// (#1332, `autostash`): they come back when the merge is over (a fast-forward, a squash, up to
/// date, refused), else when its commit lands or it is aborted (`MERGE_AUTOSTASH`).
pub fn start_merge(
    repo: &Repository,
    target: &str,
    opts: MergeOptions,
) -> Result<MergeOutcome, MergeError> {
    refuse_unverified_target(repo, target)?;
    if matches!(repo.head(), Err(error) if error.code() == git2::ErrorCode::UnbornBranch) {
        return merge_into_unborn(repo, target, opts);
    }
    let file = crate::autostash::merge_file(repo);
    let stashed = crate::autostash::wanted(repo, crate::autostash::Setting::Merge)
        && crate::autostash::create(repo, &file)?.is_some();
    let merged = start_clean_merge(repo, target, opts);
    let paused = matches!(
        merged,
        Ok(MergeOutcome::Merged | MergeOutcome::Conflicted { .. })
    );
    if stashed && !paused {
        crate::autostash::apply(repo, &file)?;
    }
    merged
}

/// `start_merge` once any autostash is made.
fn start_clean_merge(
    repo: &Repository,
    target: &str,
    opts: MergeOptions,
) -> Result<MergeOutcome, MergeError> {
    crate::valueless_setting::refuse_for_merge::<MergeError>(repo)?;
    // A merge step of a terminal `rebase --rebase-merges` (MERGE_HEAD while libgit2 reports the
    // rebase) is the rebase's: a second merge on top would be committed as part of it (#263).
    if repo.path().join("MERGE_HEAD").exists() {
        crate::repo::check_no_terminal_rebase(repo)?;
    }
    if is_merging(repo) || repo.index()?.has_conflicts() {
        return Err(MergeError::AlreadyMerging);
    }

    let (their_commit, their_annotated) = resolve_target(repo, target)?;

    let (analysis, _preference) = repo.merge_analysis(&[&their_annotated])?;
    // git writes it once it knows what to merge: also when up to date or then refused (#1355).
    crate::orig_head::record(repo)?;

    if analysis.is_up_to_date() {
        return Ok(MergeOutcome::UpToDate);
    }

    // Safe checkouts create files through a symlinked folder (#114); libgit2 can miss a
    // file/folder conflict (#410).
    let merged = refuse_unsafe_merge(
        repo,
        &their_commit,
        analysis.is_fast_forward() && !opts.squash && opts.fast_forward != FastForward::Never,
    )?;
    if opts.squash {
        return squash_merge(
            repo,
            &their_annotated,
            their_commit.id(),
            merged,
            short_ref_name(target),
        );
    }

    if analysis.is_fast_forward() && opts.fast_forward != FastForward::Never {
        // Check out the target tree before moving the branch ref — a refused checkout
        // (modified/untracked files in the way) leaves the repo exactly as it was, matching
        // `branch::switch_branch`'s own ordering for the same reason.
        // A file another program holds open: say so, not libgit2's raw error (#303).
        // A sparse checkout's files outside the cone stay out (#1185).
        let their_tree = their_commit.tree()?;
        let mut head_ref = repo.head()?;
        crate::before_checkout::check_unlocked(repo, head_ref.name()?)?;
        let before = crate::before_checkout::BeforeCheckout::of(repo, &their_tree)?;
        let outcome = crate::outside_cone::Outcome::Tree(&their_tree);
        crate::outside_cone::around(repo, outcome, || {
            let mut checkout = git2::build::CheckoutBuilder::new();
            let filters = before.record(repo, &mut checkout);
            before
                .check_out(repo, &mut checkout)
                .map_err(crate::worktree_guard::held_open::<MergeError>(
                    repo.workdir(),
                    crate::HeldDuring::FastForward,
                ))?;
            Ok::<_, MergeError>(filters.check()?)
        })?;
        // git names what was merged as it was given: `merge feature`, `merge origin/x`; a pull
        // says `pull`.
        let message = if opts.pull {
            "pull: Fast-forward".to_string()
        } else {
            format!("merge {}: Fast-forward", short_ref_name(target))
        };
        head_ref
            .set_target(their_commit.id(), &message)
            .map_err(|error| before.put_back::<MergeError>(repo, error))?;
        return Ok(MergeOutcome::FastForwarded);
    }

    if !analysis.is_fast_forward() && opts.fast_forward == FastForward::Only {
        return Err(MergeError::NotFastForward(
            short_ref_name(target).to_string(),
        ));
    }

    refuse_case_pair_held(repo)?;
    let merged = merged.ok_or_else(|| git2::Error::from_str("the merge has no merged index"))?;
    // Before anything is written, so a failure leaves the repository as it was.
    let message = crate::merge_msg::merge_message(repo, target, their_commit.id(), opts.pull)?;
    if crate::file_folder::find_file_folder_conflict(&merged).is_some() {
        let files = merge_with_file_folder_conflict(
            repo,
            merged,
            Some((their_commit.id(), &message)),
            short_ref_name(target),
        )?;
        record_merge_mode(repo, opts.fast_forward)?;
        // git's rerere once the merge stopped (#1404).
        crate::rerere::run(repo);
        return Ok(MergeOutcome::Conflicted { files });
    }

    merge_outside_cone(repo, &merged, &their_annotated)?;
    record_merge_mode(repo, opts.fast_forward)?;

    let index = repo.index()?;
    // git's message in place of libgit2's (#1401). Left as libgit2 wrote it if that fails: the
    // merge itself is done.
    let _ = crate::merge_msg::write(repo, &message, &index);
    let files = conflicted_files(&index)?;
    if files.is_empty() {
        Ok(MergeOutcome::Merged)
    } else {
        // git's rerere once the merge stopped (#1404), after the list of what conflicted:
        // `rerere.autoUpdate` may resolve them all, and the merge still stops, as git's does.
        crate::rerere::run(repo);
        Ok(MergeOutcome::Conflicted { files })
    }
}

/// `git merge` on a branch without commits (#1361): the branch's tree is checked out (safe:
/// files in the way, untracked or staged, refuse it and nothing changes; other staged files
/// stay), then the unborn branch is created at `target`'s commit with git's reflog message
/// "initial pull". `--no-ff` and `--squash` are refused, as git refuses them. No autostash and
/// no `ORIG_HEAD`: git makes neither without a HEAD commit.
fn merge_into_unborn(
    repo: &Repository,
    target: &str,
    opts: MergeOptions,
) -> Result<MergeOutcome, MergeError> {
    crate::valueless_setting::refuse_for_merge::<MergeError>(repo)?;
    if is_merging(repo) || repo.index()?.has_conflicts() {
        return Err(MergeError::AlreadyMerging);
    }
    let head = repo.find_reference("HEAD")?;
    let branch_ref = head
        .symbolic_target()?
        .ok_or_else(|| git2::Error::from_str("HEAD names no branch"))?
        .to_string();
    let branch = branch_ref
        .strip_prefix("refs/heads/")
        .unwrap_or(&branch_ref)
        .to_string();
    if opts.squash {
        return Err(MergeError::SquashIntoUnborn(branch));
    }
    if opts.fast_forward == FastForward::Never {
        return Err(MergeError::MergeCommitIntoUnborn(branch));
    }
    let (their_commit, _) = resolve_target(repo, target)?;
    let their_tree = their_commit.tree()?;
    // The guards of a fast-forward, against an empty HEAD.
    crate::worktree_guard::refuse_linked_folders::<MergeError>(
        repo,
        &[crate::worktree_guard::Incoming::Checkout(&their_tree)],
    )?;
    crate::worktree_guard::refuse_case_pair_brought_in::<MergeError>(
        repo,
        &crate::worktree_guard::GuardSource::Tree(&their_tree),
        None,
    )?;
    crate::before_checkout::check_unlocked(repo, &branch_ref)?;
    let before = crate::before_checkout::BeforeCheckout::of(repo, &their_tree)?;
    let outcome = crate::outside_cone::Outcome::Tree(&their_tree);
    crate::outside_cone::around(repo, outcome, || {
        let mut checkout = git2::build::CheckoutBuilder::new();
        let filters = before.record(repo, &mut checkout);
        before
            .check_out(repo, &mut checkout)
            .map_err(crate::worktree_guard::held_open::<MergeError>(
                repo.workdir(),
                crate::HeldDuring::FastForward,
            ))?;
        Ok::<_, MergeError>(filters.check()?)
    })?;
    repo.reference(&branch_ref, their_commit.id(), false, "initial pull")
        .map_err(|error| before.put_back::<MergeError>(repo, error))?;
    Ok(MergeOutcome::FastForwarded)
}

/// With `core.ignorecase` on, libgit2's merge checkout refuses whenever HEAD or the index holds
/// a case pair (`A` and `a`), even when the merge touches neither name: "1 conflict prevents
/// checkout" (#512). Refused up front with `CasePair`, which says why; nothing is written. A
/// fast-forward, a cherry-pick and a revert keep both names and aren't refused.
fn refuse_case_pair_held(repo: &Repository) -> Result<(), MergeError> {
    crate::worktree_guard::refuse_case_pair::<MergeError, &str>(repo, None, None)
}

/// `MERGE_MODE` as `git merge` writes it: `no-ff` for `--no-ff`, else empty. The commit
/// concluding the merge keeps every parent only with `no-ff` (#227). libgit2 always writes
/// `no-ff`.
fn record_merge_mode(repo: &Repository, fast_forward: FastForward) -> Result<(), MergeError> {
    let mode = if fast_forward == FastForward::Never {
        "no-ff"
    } else {
        ""
    };
    std::fs::write(repo.path().join("MERGE_MODE"), mode)?;
    Ok(())
}

/// libgit2's merge of `their_annotated` into HEAD, whose result is `merged`, with the files
/// outside a sparse checkout kept out as git keeps them (#1185, `outside_cone`). libgit2's
/// default strategy for a merge (safe); with our callbacks (#420). The files it writes were
/// checked for external filters with the merged index (`refuse_unsafe_merge`).
fn merge_outside_cone(
    repo: &Repository,
    merged: &git2::Index,
    their_annotated: &git2::AnnotatedCommit<'_>,
) -> Result<(), MergeError> {
    let around = crate::kept_submodules::MergeCheckout::of(repo, merged)?;
    let outcome = crate::outside_cone::Outcome::Index(merged);
    crate::outside_cone::around(repo, outcome, || {
        let mut checkout = git2::build::CheckoutBuilder::new();
        let filters = crate::hardlink::on_checkout(repo, &mut checkout);
        around.limit(repo, &[merged], &mut checkout)?;
        around.run(repo, || {
            repo.merge(&[their_annotated], None, Some(&mut checkout))
        })?;
        Ok::<(), MergeError>(filters.check()?)
    })?;
    crate::merge_driver::keep_ours(repo);
    Ok(())
}

/// `git merge --squash`: merge into the index and worktree, write `SQUASH_MSG`, and leave no
/// merge state (`commit::clear_commit_state`, which keeps a terminal cherry-pick's todo, #241),
/// so the next commit has HEAD as its only parent. HEAD never moves, even when a fast-forward
/// was possible.
fn squash_merge(
    repo: &Repository,
    their_annotated: &git2::AnnotatedCommit<'_>,
    their_id: git2::Oid,
    merged: Option<git2::Index>,
    their_label: &str,
) -> Result<MergeOutcome, MergeError> {
    refuse_case_pair_held(repo)?;
    // Built before `repo.merge` so a failure here leaves the repository untouched.
    let message = build_squash_message(repo, their_id)?;
    let merged = merged.ok_or_else(|| git2::Error::from_str("the merge has no merged index"))?;
    let files = if crate::file_folder::find_file_folder_conflict(&merged).is_some() {
        merge_with_file_folder_conflict(repo, merged, None, their_label)?
    } else {
        merge_outside_cone(repo, &merged, their_annotated)?;
        conflicted_files(&repo.index()?)?
    };
    std::fs::write(repo.path().join("SQUASH_MSG"), message)?;
    crate::commit::clear_commit_state(repo)?;
    if files.is_empty() {
        Ok(MergeOutcome::Squashed)
    } else {
        crate::rerere::run(repo);
        Ok(MergeOutcome::Conflicted { files })
    }
}

/// git's `SQUASH_MSG` without the `Date:` lines: every commit reachable from `their_id` but not
/// from HEAD, newest first.
fn build_squash_message(repo: &Repository, their_id: git2::Oid) -> Result<String, MergeError> {
    let mut walk = repo.revwalk()?;
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)?;
    walk.push(their_id)?;
    if let Ok(head) = repo.head().and_then(|head| head.peel_to_commit()) {
        walk.hide(head.id())?;
    }
    let mut message = String::from("Squashed commit of the following:\n");
    for oid in walk {
        let commit = repo.find_commit(oid?)?;
        let author = commit.author();
        message.push_str(&format!(
            "\ncommit {}\nAuthor: {} <{}>\n\n",
            commit.id(),
            crate::message_text::name(&commit, &author),
            crate::message_text::email(&commit, &author),
        ));
        let body = crate::message_text::message(&commit);
        for line in body.trim_end_matches('\n').lines() {
            message.push_str("    ");
            message.push_str(line);
            message.push('\n');
        }
    }
    Ok(message)
}

fn conflicted_files(index: &git2::Index) -> Result<Vec<String>, MergeError> {
    let mut files = Vec::new();
    if !index.has_conflicts() {
        return Ok(files);
    }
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

/// The pending squash merge's commit message (`<gitdir>/SQUASH_MSG`), if any.
pub fn squash_message(repo: &Repository) -> Option<String> {
    std::fs::read_to_string(repo.path().join("SQUASH_MSG")).ok()
}

/// Removes `SQUASH_MSG` once it no longer applies (commit, abort, reset, undo);
/// `commit::clear_operation_files` leaves it behind. A missing file is fine.
pub(crate) fn clear_squash_message(repo: &Repository) -> std::io::Result<()> {
    match std::fs::remove_file(repo.path().join("SQUASH_MSG")) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// `target` without a `refs/heads/`, `refs/remotes/` or `refs/tags/` prefix, for messages: the
/// name `git merge` is given for it.
fn short_ref_name(target: &str) -> &str {
    target
        .strip_prefix("refs/heads/")
        .or_else(|| target.strip_prefix("refs/remotes/"))
        .or_else(|| target.strip_prefix("refs/tags/"))
        .unwrap_or(target)
}

/// Whether `target` is a full object id (SHA-1 or SHA-256), which `start_merge` takes as a
/// commit (#1393).
pub(crate) fn is_full_object_id(target: &str) -> bool {
    matches!(target.len(), 40 | 64) && target.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The commit `target` names and its annotated commit (#1393): a commit by its full id, a full
/// ref when it starts with `refs/` (a remote-tracking branch, a tag, peeled to its commit), else
/// a local branch. Like git, a full id is the object even when a branch has that name.
fn resolve_target<'r>(
    repo: &'r Repository,
    target: &str,
) -> Result<(git2::Commit<'r>, git2::AnnotatedCommit<'r>), MergeError> {
    if is_full_object_id(target) {
        let commit = repo.find_commit(git2::Oid::from_str(target)?)?;
        let annotated = repo.find_annotated_commit(commit.id())?;
        return Ok((commit, annotated));
    }
    // A pull's upstream no refspec maps (#1413): its entry marked for merge.
    if target == crate::remote::FETCH_HEAD {
        let (_, _, id) = crate::remote::fetch_head_merge(repo, None).ok_or_else(|| {
            git2::Error::new(
                git2::ErrorCode::NotFound,
                git2::ErrorClass::Reference,
                "FETCH_HEAD names no commit to merge",
            )
        })?;
        let commit = repo.find_commit(id)?;
        let annotated = repo.find_annotated_commit(id)?;
        return Ok((commit, annotated));
    }
    let refname = if target.starts_with("refs/") {
        target.to_string()
    } else {
        format!("refs/heads/{target}")
    };
    let reference = repo.find_reference(&refname)?;
    let commit = reference.peel_to_commit()?;
    let annotated = repo.reference_to_annotated_commit(&reference)?;
    Ok((commit, annotated))
}

/// What merging a branch into HEAD would do, for the merge dialog (#1346). Computed without
/// writing anything; a part left unchecked because the time budget ran out is `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePreview {
    /// Nothing to merge: `theirs` is HEAD or one of its ancestors.
    pub up_to_date: bool,
    /// HEAD is an ancestor of `theirs` (or has no commit yet).
    pub fast_forward: bool,
    /// The commits on `theirs` not on HEAD, as `git rev-list --count HEAD..theirs`.
    pub incoming: Option<usize>,
    /// The files `theirs` changes since the merge base, as `git diff --numstat HEAD...theirs`.
    pub files: Option<Vec<PreviewFile>>,
    /// The files the merge would stop with as conflicted.
    pub conflicts: Option<Vec<PreviewConflict>>,
    /// Why the merge would be refused before it starts, in the merge's own words.
    pub refusal: Option<String>,
}

/// One file of [`MergePreview::files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewFile {
    pub path: String,
    pub insertions: usize,
    pub deletions: usize,
    pub binary: bool,
}

/// One file of [`MergePreview::conflicts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewConflict {
    pub path: String,
    /// The configured merge driver (`merge.<name>.driver`) git would run on it, which Browsitory
    /// doesn't run (#1165): the file stays conflicted for the user to resolve.
    pub merge_driver: Option<String>,
}

/// [`MergePreview`] of merging `target` (as for [`start_merge`]) into HEAD. Whether it is up to
/// date or a fast-forward is always answered; the incoming commits, the files and the conflicts
/// each start only while `budget` lasts (the commit walk and the file list also stop when it
/// runs out), else they are `None`. The conflicts come from the merge's own in-memory merge
/// and refusals (`refuse_unsafe_merge`), so they are the files `start_merge` would stop with.
pub fn merge_preview(
    repo: &Repository,
    target: &str,
    budget: std::time::Duration,
) -> Result<MergePreview, MergeError> {
    let deadline = std::time::Instant::now() + budget;
    let spent = || std::time::Instant::now() >= deadline;
    let (theirs, annotated) = resolve_target(repo, target)?;
    let ours = match repo.head() {
        Err(error) if error.code() == git2::ErrorCode::UnbornBranch => None,
        head => Some(head?.peel_to_commit()?),
    };
    let (up_to_date, fast_forward) = match &ours {
        None => (false, true),
        Some(ours) => {
            let (analysis, _) = repo.merge_analysis(&[&annotated])?;
            let up_to_date = analysis.is_up_to_date() || ours.id() == theirs.id();
            (up_to_date, !up_to_date && analysis.is_fast_forward())
        }
    };
    let mut preview = MergePreview {
        up_to_date,
        fast_forward,
        incoming: None,
        files: None,
        conflicts: None,
        refusal: None,
    };
    if up_to_date {
        preview.incoming = Some(0);
        preview.files = Some(Vec::new());
        preview.conflicts = Some(Vec::new());
        return Ok(preview);
    }
    // Checked first by the merge, so its refusal is the one the merge would give.
    let unverified = refuse_unverified_target(repo, target)
        .err()
        .map(|error| error.to_string());
    if !spent() {
        preview.incoming = count_incoming(repo, &theirs, ours.as_ref(), &spent)?;
    }
    if !spent() {
        preview.files = preview_files(repo, &theirs, ours.as_ref(), &spent)?;
    }
    if fast_forward {
        preview.conflicts = Some(Vec::new());
        if let Some(ours) = &ours {
            let refused = crate::valueless_setting::refuse_for_merge::<MergeError>(repo)
                .and_then(|()| refuse_unsafe_merge(repo, &theirs, true))
                .and_then(|_| {
                    crate::external_filter::refuse_trees::<MergeError>(
                        repo,
                        Some(&ours.tree()?),
                        &theirs.tree()?,
                    )
                });
            preview.refusal = refusal(refused)?.err();
        }
        preview.refusal = unverified.or(preview.refusal);
        return Ok(preview);
    }
    if spent() {
        preview.refusal = unverified;
        return Ok(preview);
    }
    let merged = crate::valueless_setting::refuse_for_merge::<MergeError>(repo)
        .and_then(|()| refuse_unsafe_merge(repo, &theirs, false))
        .and_then(|merged| {
            refuse_case_pair_held(repo)?;
            merged.ok_or_else(|| git2::Error::from_str("the merge has no merged index").into())
        });
    match refusal(merged)? {
        Err(message) => preview.refusal = Some(message),
        Ok(mut merged) => {
            if let Some(ours) = &ours {
                // As the merge records them (`merge_with_file_folder_conflict`).
                crate::file_folder::record_as_conflicts(
                    &mut merged,
                    &ours.tree()?,
                    "HEAD",
                    short_ref_name(target),
                )?;
            }
            let conflicts = conflicted_files(&merged)?
                .into_iter()
                .map(|path| PreviewConflict {
                    merge_driver: crate::merge_driver::configured_driver(repo, &path),
                    path,
                })
                .collect();
            preview.conflicts = Some(conflicts);
        }
    }
    preview.refusal = unverified.or(preview.refusal);
    Ok(preview)
}

/// A refusal of the merge (any error but a git error, which is the preview's own) as its text.
fn refusal<T>(result: Result<T, MergeError>) -> Result<Result<T, String>, MergeError> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(MergeError::Git(error)) => Err(MergeError::Git(error)),
        Err(error) => Ok(Err(error.to_string())),
    }
}

/// The commits on `theirs` not on `ours` (every one when HEAD has no commit), `None` when the
/// walk ran out of time.
fn count_incoming(
    repo: &Repository,
    theirs: &git2::Commit<'_>,
    ours: Option<&git2::Commit<'_>>,
    spent: &dyn Fn() -> bool,
) -> Result<Option<usize>, MergeError> {
    let mut walk = repo.revwalk()?;
    walk.push(theirs.id())?;
    if let Some(ours) = ours {
        walk.hide(ours.id())?;
    }
    let mut count = 0usize;
    for oid in walk {
        oid?;
        count += 1;
        if count.is_multiple_of(256) && spent() {
            return Ok(None);
        }
    }
    Ok(Some(count))
}

/// The files `theirs` changes since its merge base with `ours` (from no files when there is no
/// HEAD commit or no merge base), with git's rename detection; `None` when the time ran out.
fn preview_files(
    repo: &Repository,
    theirs: &git2::Commit<'_>,
    ours: Option<&git2::Commit<'_>>,
    spent: &dyn Fn() -> bool,
) -> Result<Option<Vec<PreviewFile>>, MergeError> {
    let base = match ours {
        Some(ours) => match repo.merge_base(ours.id(), theirs.id()) {
            Ok(base) => Some(repo.find_commit(base)?.tree()?),
            Err(error) if error.code() == git2::ErrorCode::NotFound => None,
            Err(error) => return Err(error.into()),
        },
        None => None,
    };
    let mut diff = repo.diff_tree_to_tree(base.as_ref(), Some(&theirs.tree()?), None)?;
    diff.find_similar(None)?;
    let mut files = Vec::with_capacity(diff.deltas().len());
    for index in 0..diff.deltas().len() {
        if spent() {
            return Ok(None);
        }
        let Some(patch) = git2::Patch::from_diff(&diff, index)? else {
            continue;
        };
        let delta = patch.delta();
        let path = delta
            .new_file()
            .path_bytes()
            .or_else(|| delta.old_file().path_bytes())
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let binary = delta.flags().is_binary();
        let (_, insertions, deletions) = patch.line_stats()?;
        files.push(PreviewFile {
            path,
            insertions,
            deletions,
            binary,
        });
    }
    Ok(Some(files))
}

/// Whether a merge verifies the signature of what it merges, as `git merge` decides it:
/// the last `--verify-signatures`/`--no-verify-signatures` in the current branch's
/// `branch.<name>.mergeOptions`, else `merge.verifySignatures` (#1440).
pub(crate) fn verifies_signatures(repo: &Repository) -> bool {
    let Ok(config) = crate::remote_url_includes::config(repo) else {
        return false;
    };
    let branch = repo
        .head()
        .ok()
        .filter(|head| head.is_branch())
        .and_then(|head| head.shorthand().ok().map(str::to_string))
        .or_else(|| {
            // An unborn branch: the one HEAD names.
            let head = repo.find_reference("HEAD").ok()?;
            let target = head.symbolic_target().ok().flatten()?;
            target.strip_prefix("refs/heads/").map(str::to_string)
        });
    let from_options = branch
        .and_then(|branch| {
            config
                .get_string(&format!("branch.{branch}.mergeoptions"))
                .ok()
        })
        .and_then(|options| {
            options
                .split_whitespace()
                .rev()
                .find_map(|option| match option {
                    "--verify-signatures" => Some(true),
                    "--no-verify-signatures" => Some(false),
                    _ => None,
                })
        });
    from_options.unwrap_or_else(|| config.get_bool("merge.verifySignatures").unwrap_or(false))
}

/// Refuses to merge `target` when the merge verifies signatures and its commit has no good,
/// trusted one (#1440), before anything changes, as `git merge` checks it: also for a
/// fast-forward, a squash and a branch without commits, not when there is nothing to merge.
/// A target that can't be resolved, or a merge already in progress, is left to the merge to
/// report.
fn refuse_unverified_target(repo: &Repository, target: &str) -> Result<(), MergeError> {
    if !verifies_signatures(repo) || is_merging(repo) {
        return Ok(());
    }
    let Ok((theirs, _)) = resolve_target(repo, target) else {
        return Ok(());
    };
    if let Ok(ours) = repo.head().and_then(|head| head.peel_to_commit()) {
        if ours.id() == theirs.id() || repo.graph_descendant_of(ours.id(), theirs.id())? {
            return Ok(());
        }
    }
    crate::signing::refuse_unverified_merge(repo, theirs.id())?;
    Ok(())
}

/// The dialog's first default: `merge.ff` from the repository's (layered) git config.
pub fn merge_defaults(repo: &Repository) -> MergeOptions {
    let value = crate::remote_url_includes::config(repo)
        .ok()
        .and_then(|config| config.get_string("merge.ff").ok());
    MergeOptions {
        fast_forward: fast_forward_from_merge_ff(value.as_deref()),
        squash: false,
        pull: false,
    }
}

/// Maps a `merge.ff` value: `only` → `Only`, a false git boolean → `Never`, anything else or
/// unset → `Allow`.
pub fn fast_forward_from_merge_ff(value: Option<&str>) -> FastForward {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("only") => FastForward::Only,
        Some("false" | "no" | "off" | "0") => FastForward::Never,
        _ => FastForward::Allow,
    }
}

pub(crate) fn conflict_path(conflict: &IndexConflict) -> Option<String> {
    conflict
        .our
        .as_ref()
        .or(conflict.their.as_ref())
        .or(conflict.ancestor.as_ref())
        .map(|entry| String::from_utf8_lossy(&entry.path).into_owned())
}

pub(crate) fn find_conflict(repo: &Repository, path: &str) -> Result<IndexConflict, MergeError> {
    let index = repo.index()?;
    for conflict in index.conflicts()? {
        let conflict = conflict?;
        if conflict_path(&conflict).as_deref() == Some(path) {
            return Ok(conflict);
        }
    }
    Err(MergeError::NoConflict(path.to_string()))
}

/// Splits a conflicted text file into clean runs and conflicting blocks, each block with ours,
/// theirs and the common ancestor's lines. An add/add conflict (no ancestor) merges against an
/// empty base. A conflict missing a side (add/delete) is [`MergeError::NotATextConflict`], one
/// with a binary side [`MergeError::BinaryConflict`].
pub fn conflict_hunks(repo: &Repository, path: &str) -> Result<Vec<ConflictSegment>, MergeError> {
    let conflict = find_conflict(repo, path)?;
    let (our, their) = match (&conflict.our, &conflict.their) {
        (Some(o), Some(t)) => (o, t),
        _ => return Err(MergeError::NotATextConflict(path.to_string())),
    };
    let ancestor = match &conflict.ancestor {
        Some(entry) => Some(repo.find_blob(entry.id)?),
        None => None,
    };
    let ours = repo.find_blob(our.id)?;
    let theirs = repo.find_blob(their.id)?;
    // libgit2 doesn't merge binary files: its result has no content at all.
    if ours.is_binary()
        || theirs.is_binary()
        || ancestor.as_ref().is_some_and(|blob| blob.is_binary())
    {
        return Err(MergeError::BinaryConflict(path.to_string()));
    }
    let base_content = ancestor.as_ref().map_or(&[][..], |blob| blob.content());

    // Markers longer than any run of marker characters in the file, so a line of the file can
    // never be read as a marker.
    let marker_size = [base_content, ours.content(), theirs.content()]
        .into_iter()
        .map(longest_marker_run)
        .max()
        .unwrap_or(0)
        .saturating_add(1)
        .max(DEFAULT_MARKER_SIZE);
    let mut base_input = git2::MergeFileInput::new();
    base_input.content(base_content).path(path);
    let mut ours_input = git2::MergeFileInput::new();
    ours_input.content(ours.content()).path(path);
    let mut theirs_input = git2::MergeFileInput::new();
    theirs_input.content(theirs.content()).path(path);
    // zdiff3 cuts the blocks as the default style does (lines both sides share stay outside
    // them) and adds the ancestor's lines to each.
    let mut options = git2::MergeFileOptions::new();
    options
        .style_zdiff3(true)
        .marker_size(u16::try_from(marker_size).unwrap_or(u16::MAX));
    let result = git2::merge_file(&base_input, &ours_input, &theirs_input, Some(&mut options))?;
    let content = String::from_utf8_lossy(result.content()).into_owned();

    Ok(parse_conflict_markers(&content, marker_size))
}

/// git's conflict marker length.
const DEFAULT_MARKER_SIZE: usize = 7;

/// The longest run of one conflict marker character (`<`, `|`, `=`, `>`) at the start of a line.
fn longest_marker_run(content: &[u8]) -> usize {
    content
        .split(|&byte| byte == b'\n')
        .map(|line| match line.first() {
            Some(&first) if matches!(first, b'<' | b'|' | b'=' | b'>') => {
                line.iter().take_while(|&&byte| byte == first).count()
            }
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

/// Whether `line` is a conflict marker: a run of exactly `size` `marker` characters. The file's
/// own runs are all shorter (see `longest_marker_run`).
fn is_marker(line: &str, marker: char, size: usize) -> bool {
    line.chars().take_while(|&c| c == marker).count() == size
}

// In zdiff3 style a conflict block is `<<<<<<< ours`, ours, `||||||| base`, the ancestor,
// `=======`, theirs, `>>>>>>> theirs`, each marker `marker_size` characters long.
//
// Iterating with `split_inclusive('\n')` (rather than `.lines()`, which strips line terminators
// including the `\r` of a CRLF ending) means every yielded piece keeps its own trailing `\n` (and
// any preceding `\r`) attached. Segments are therefore joined with `""`, not `"\n"` — each piece
// already carries its own terminator, so this naturally preserves the file's exact original line
// endings, including a final line with no trailing newline at all.
fn parse_conflict_markers(content: &str, marker_size: usize) -> Vec<ConflictSegment> {
    let mut segments = Vec::new();
    let mut clean_lines: Vec<&str> = Vec::new();
    let mut lines = content.split_inclusive('\n');

    while let Some(line) = lines.next() {
        if is_marker(line, '<', marker_size) {
            if !clean_lines.is_empty() {
                segments.push(ConflictSegment::Clean {
                    content: clean_lines.join(""),
                });
                clean_lines.clear();
            }
            let mut ours_lines = Vec::new();
            let mut base_lines = Vec::new();
            let mut in_base = false;
            for line in lines.by_ref() {
                if is_marker(line, '=', marker_size) {
                    break;
                }
                if is_marker(line, '|', marker_size) {
                    in_base = true;
                } else if in_base {
                    base_lines.push(line);
                } else {
                    ours_lines.push(line);
                }
            }
            let mut theirs_lines = Vec::new();
            for line in lines.by_ref() {
                if is_marker(line, '>', marker_size) {
                    break;
                }
                theirs_lines.push(line);
            }
            segments.push(ConflictSegment::Conflict {
                ours: ours_lines.join(""),
                base: base_lines.join(""),
                theirs: theirs_lines.join(""),
            });
        } else {
            clean_lines.push(line);
        }
    }
    if !clean_lines.is_empty() {
        segments.push(ConflictSegment::Clean {
            content: clean_lines.join(""),
        });
    }
    segments
}

pub fn resolve_conflict(
    repo: &Repository,
    path: &str,
    resolved_content: &str,
) -> Result<(), MergeError> {
    find_conflict(repo, path)?;

    let workdir = repo.workdir().ok_or(MergeError::NoWorkdir)?;
    ensure_inside_workdir(workdir, path)?;
    crate::external_filter::refuse_paths_raw::<MergeError, _>(repo, [path])?;
    // Never through a symlink that replaced the file (#114).
    if !write_resolved(workdir, path, resolved_content.as_bytes())? {
        return Err(MergeError::SymlinkedFolder(path.to_string()));
    }

    let mut index = repo.index()?;
    index.add_path(Path::new(path))?;
    index.write()?;
    Ok(())
}

/// `worktree_guard::write_beneath`, with a read-only file reported as
/// [`MergeError::ReadOnlyFile`] (#209) and a file open in another program as
/// [`MergeError::FileInUse`] (#239).
fn write_resolved(workdir: &Path, path: &str, bytes: &[u8]) -> Result<bool, MergeError> {
    crate::worktree_guard::write_beneath(workdir, path, bytes).map_err(|error| {
        if crate::worktree_guard::is_read_only(&error) {
            MergeError::ReadOnlyFile(path.to_string())
        } else if crate::worktree_guard::is_in_use(&error) {
            MergeError::FileInUse(path.to_string())
        } else {
            MergeError::Io(error)
        }
    })
}

/// Which side of a conflict to keep for a whole file, like `git checkout --ours/--theirs`.
/// "Ours" is stage 2 (HEAD); "theirs" is stage 3, the incoming commit (during a rebase, the
/// commit being replayed, so "ours" is the branch being rebased onto).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictSide {
    Ours,
    Theirs,
}

/// Resolves a conflicted path by taking one side's whole file: the chosen stage is checked out
/// through libgit2 (so filters and the file mode apply, like `git checkout --ours`) and staged.
/// When the chosen side deleted the file, the working file is removed and the deletion staged.
/// Works for content, add/delete and binary conflicts in any operation (merge, cherry-pick,
/// revert, rebase, stash). Symlink and submodule conflicts are refused. Not recorded for undo:
/// the paused operation's entry covers it.
pub fn resolve_whole_file(
    repo: &Repository,
    path: &str,
    side: ConflictSide,
) -> Result<(), MergeError> {
    crate::valueless_setting::refuse_for_checkout::<MergeError>(repo)?;
    if !crate::launch::is_safe_relative(path) {
        return Err(MergeError::NoConflict(path.to_string()));
    }
    let conflict = find_conflict(repo, path)?;
    let unsupported = [&conflict.ancestor, &conflict.our, &conflict.their]
        .into_iter()
        .flatten()
        .any(|entry| matches!(entry.mode, 0o120000 | 0o160000));
    if unsupported {
        return Err(MergeError::UnsupportedEntry(path.to_string()));
    }
    let workdir = repo.workdir().ok_or(MergeError::NoWorkdir)?;
    ensure_inside_workdir(workdir, path)?;
    let chosen = match side {
        ConflictSide::Ours => conflict.our.as_ref(),
        ConflictSide::Theirs => conflict.their.as_ref(),
    };
    match chosen {
        Some(_) => {
            // Checked out, then staged: both directions of the filter.
            crate::external_filter::refuse_paths::<MergeError, _>(repo, [path])?;
            // The forced checkout would replace a read-only file; refuse it as the other
            // resolutions do, before anything is written (#209).
            if crate::worktree_guard::is_read_only_beneath(workdir, path) {
                return Err(MergeError::ReadOnlyFile(path.to_string()));
            }
            let index = repo.index()?;
            crate::worktree_guard::prepare_forced_checkout::<MergeError, _>(
                repo,
                Some(&crate::worktree_guard::GuardSource::Index(&index)),
                Some(&[path]),
            )?;
            let mut checkout = git2::build::CheckoutBuilder::new();
            checkout.force().disable_pathspec_match(true).path(path);
            match side {
                ConflictSide::Ours => checkout.use_ours(true),
                ConflictSide::Theirs => checkout.use_theirs(true),
            };
            let filters = crate::hardlink::on_checkout(repo, &mut checkout);
            // A file another program holds open: say so, not libgit2's raw error (#268).
            repo.checkout_index(None, Some(&mut checkout))
                .map_err(|error| {
                    match crate::worktree_guard::held_open_after_checkout(workdir, &error, [path]) {
                        Some(path) => MergeError::FileInUse(path.to_string()),
                        None => error.into(),
                    }
                })?;
            filters.check()?;
            let mut index = repo.index()?;
            index.add_path(Path::new(path))?;
            index.write()?;
        }
        None => {
            crate::worktree_guard::remove_beneath(workdir, path)?;
            let mut index = repo.index()?;
            index.remove_path(Path::new(path))?;
            index.write()?;
        }
    }
    Ok(())
}

/// What `mark_resolved` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkResolvedOutcome {
    /// The work tree file was staged, which cleared the conflict.
    Resolved,
    /// Not staged: the file still has `<<<<<<<` / `>>>>>>>` lines. Ask, then call again with
    /// `force`.
    MarkersRemain,
}

/// Stages the work tree file of a conflicted path (or its deletion, when the file is gone),
/// which clears its conflict entries, like `git add` after a merge tool. Without `force`, a
/// file that still contains conflict markers is left alone and reported. Not recorded for
/// undo, like `resolve_conflict`.
pub fn mark_resolved(
    repo: &Repository,
    path: &str,
    force: bool,
) -> Result<MarkResolvedOutcome, MergeError> {
    mark_resolved_with_pause(repo, path, force, &mut || {})
}

/// `mark_resolved` with a test seam: `after_check` runs between the marker check and the
/// staging, so a test can swap the file in that instant (#199).
///
/// The file is read once, through the handle `worktree_guard::open_leaf_beneath` opened (no
/// link followed at any component, a FIFO never opened for reading), and exactly those bytes
/// are checked and staged. They stream into the object database in pieces while they are
/// checked, so a big file is never held in memory (#212); with markers, nothing is written.
/// `Index::add_path` isn't used for a file or link: libgit2 would `lstat` and open the path a
/// second time, following a link and blocking on a FIFO swapped in meanwhile, and stage content
/// that was never checked (#199). A file's blob goes through `blob_writer` with the path as
/// hint, so the same clean filters (`core.autocrlf`, `.gitattributes`) apply as with
/// `add_path`; `remove_path` moves the conflict stages to resolve-undo (REUC), as `add_path`
/// does. The new entry carries the stat data of the descriptor the bytes were read from (a
/// link's own `lstat` data, zeroed on Windows), so status trusts it like any entry `git add`
/// wrote. A folder at the path is probed and held
/// through `worktree_guard::probe_beneath`, never reopened by path: a nested repository is
/// staged as a gitlink to the commit its HEAD names, read through the held folder (#213), and
/// any other folder is refused (`FolderNotStaged`).
#[doc(hidden)]
pub fn mark_resolved_with_pause(
    repo: &Repository,
    path: &str,
    force: bool,
    after_check: &mut dyn FnMut(),
) -> Result<MarkResolvedOutcome, MergeError> {
    mark_resolved_with_pauses(repo, path, force, after_check, &mut || {})
}

/// `mark_resolved_with_pause` with a second test seam: `folder_held` runs once a folder at the
/// path is held and before anything in it is read, so a test can swap the folder then (#213).
#[doc(hidden)]
pub fn mark_resolved_with_pauses(
    repo: &Repository,
    path: &str,
    force: bool,
    after_check: &mut dyn FnMut(),
    folder_held: &mut dyn FnMut(),
) -> Result<MarkResolvedOutcome, MergeError> {
    use crate::worktree_guard::Opened;
    if !crate::launch::is_safe_relative(path) {
        return Err(MergeError::NoConflict(path.to_string()));
    }
    find_conflict(repo, path)?;
    let workdir = repo.workdir().ok_or(MergeError::NoWorkdir)?;
    ensure_inside_workdir(workdir, path)?;
    let full = workdir.join(path);
    // A FIFO, socket or device: git refuses to add one too (#165).
    if let Ok(meta) = std::fs::symlink_metadata(&full) {
        let kind = meta.file_type();
        if !kind.is_file() && !kind.is_symlink() && !kind.is_dir() {
            return Err(MergeError::NotAFile(path.to_string()));
        }
    }
    let mut index = repo.index()?;
    // The mode git keeps when `core.filemode`/`core.symlinks` is off: the stage-0 entry's, else
    // "ours"', "theirs"' or the base's, as libgit2's `index_existing_and_best`.
    let previous_mode = [0, 2, 3, 1]
        .into_iter()
        .find_map(|stage| index.get_path(Path::new(path), stage))
        .map(|entry| entry.mode);
    let config = crate::undo::worktree_config(repo).map_err(undo_error)?;
    let unreadable = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            MergeError::Unreadable(path.to_string())
        } else {
            MergeError::Io(error)
        }
    };
    let leaf = crate::worktree_guard::open_leaf_beneath(workdir, path).map_err(unreadable)?;
    match leaf {
        Some(Opened::Link { target, stat }) => {
            after_check();
            let id = repo.blob(&target)?;
            index.remove_path(Path::new(path))?;
            index.add(&staged_entry(path, id, crate::undo::MODE_LINK, &stat))?;
        }
        Some(Opened::File {
            mut file,
            executable,
            stat,
        }) => {
            let mode = crate::undo::file_mode(&config, executable, previous_mode);
            crate::external_filter::refuse_paths::<MergeError, _>(repo, [path])?;
            // Streamed from the opened handle into the object database, checked on the way
            // (#212). Through the clean filters (the path as hint), also for a link kept as a
            // file, with the CRLF filter deciding as git's (#802, #1229).
            let crlf_filters = crate::undo::git_crlf_filters(repo, &index, path)?;
            let mut writer = crlf_filters
                .as_ref()
                .unwrap_or(repo)
                .blob_writer(Some(Path::new(path)))?;
            let mut scan = MarkerScan::default();
            let mut buffer = vec![0; STREAM_CHUNK];
            loop {
                let read = match std::io::Read::read(&mut file, &mut buffer) {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(unreadable(error)),
                };
                scan.feed(&buffer[..read]);
                std::io::Write::write_all(&mut writer, &buffer[..read])?;
            }
            // A link kept as a file (`core.symlinks` off) holds a target, not text to check.
            // With markers, the writer is dropped uncommitted: nothing is written.
            if !force && mode != crate::undo::MODE_LINK && scan.finish() {
                return Ok(MarkResolvedOutcome::MarkersRemain);
            }
            after_check();
            let id = writer.commit()?;
            index.remove_path(Path::new(path))?;
            index.add(&staged_entry(path, id, mode, &stat))?;
        }
        None => {
            after_check();
            // Judged again through the held folders, never by path, so the type below is the
            // path's own, not something beyond a folder that became a link.
            use crate::worktree_guard::Probe;
            match crate::worktree_guard::probe_beneath(workdir, path)? {
                Probe::Missing => {
                    index.remove_path(Path::new(path))?;
                }
                Probe::BeyondLink => return Err(MergeError::SymlinkedFolder(path.to_string())),
                // A file or link `read_beneath` couldn't open (no permission, being deleted, or
                // swapped meanwhile).
                Probe::File | Probe::Link => return Err(MergeError::Unreadable(path.to_string())),
                Probe::Other => return Err(MergeError::NotAFile(path.to_string())),
                Probe::Folder(folder) => {
                    folder_held();
                    let head = nested_head(path, &folder)?;
                    let stat = folder.stat()?;
                    index.remove_path(Path::new(path))?;
                    index.add(&staged_entry(path, head, MODE_GITLINK, &stat))?;
                }
            }
        }
    }
    index.write()?;
    Ok(MarkResolvedOutcome::Resolved)
}

/// How much of a file `mark_resolved` reads at a time while it streams it (#212).
const STREAM_CHUNK: usize = 64 * 1024;

/// Git's file mode for a gitlink (a nested repository's commit).
const MODE_GITLINK: u32 = 0o160000;

/// The most [`nested_head`] reads of a small git file (`.git`, HEAD, `commondir`, a loose ref).
const SMALL_GIT_FILE_LIMIT: u64 = 4096;
/// The most [`nested_head`] reads of `packed-refs`.
const PACKED_REFS_LIMIT: u64 = 64 << 20;

/// Refs that live in each worktree's own git folder, not the common one (git's
/// `is_per_worktree_ref`).
const PER_WORKTREE_REFS: [&str; 3] = ["refs/worktree/", "refs/bisect/", "refs/rewritten/"];

/// The commit a nested repository has checked out, as `git add` stages it for a folder (#213):
/// HEAD, followed through symbolic refs to a loose ref or `packed-refs`. Everything is read
/// through held folders (`HeldFolder::resolve`), never by path, no link followed and no FIFO
/// opened: `.git` (a folder, or a `gitdir:` file), HEAD, `commondir` and the refs, each file
/// size-capped. A `gitdir:` or `commondir` outside the work tree is refused unopened.
fn nested_head(
    path: &str,
    folder: &crate::worktree_guard::HeldFolder,
) -> Result<git2::Oid, MergeError> {
    use crate::worktree_guard::{HeldFolder, Kind, Leaf, Resolved};
    let refuse = |reason| MergeError::FolderNotStaged(path.to_string(), reason);
    let read = |dir: &HeldFolder, name: &str, limit| match dir.read(name, limit) {
        Ok(Some(Leaf::File { bytes, .. })) => Ok(Some(bytes)),
        Ok(_) => Ok(None),
        Err(error) if crate::worktree_guard::is_too_large(&error) => Err(refuse(
            NotStagedReason::Unsupported("a file in its git folder is too large"),
        )),
        Err(error) => Err(MergeError::Io(error)),
    };
    let not_a_repository = || refuse(NotStagedReason::NotARepository);
    // Where `resolve` refused, the same for the git folder and the common folder.
    let refused = |resolved: Resolved| match resolved {
        Resolved::Outside => refuse(NotStagedReason::GitFolderOutside),
        Resolved::TooDeep => refuse(NotStagedReason::Unsupported(
            "a git folder path that is too deep",
        )),
        _ => not_a_repository(),
    };
    let resolve = |from: &HeldFolder, target: &str| match from.resolve(Path::new(target))? {
        Resolved::Held(folder) => Ok(folder),
        // A missing folder (a `gitdir:` whose git folder is gone), a link or not a folder.
        Resolved::NotFound | Resolved::NotAFolder => Err(not_a_repository()),
        other => Err(refused(other)),
    };
    let git = match read(folder, ".git", SMALL_GIT_FILE_LIMIT)? {
        Some(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let target = text
                .trim()
                .strip_prefix("gitdir:")
                .map(str::trim)
                .ok_or_else(not_a_repository)?;
            resolve(folder, target)?
        }
        // A folder; a link, FIFO or nothing gives `NotFound`.
        None => resolve(folder, ".git")?,
    };
    let mut content = read(&git, "HEAD", SMALL_GIT_FILE_LIMIT)?.ok_or_else(not_a_repository)?;
    // A linked worktree's branches are in its repository's common folder.
    let common = match read(&git, "commondir", SMALL_GIT_FILE_LIMIT)? {
        Some(bytes) => match git.resolve(Path::new(String::from_utf8_lossy(&bytes).trim()))? {
            Resolved::Held(common) => common,
            Resolved::NotFound => return Err(refuse(NotStagedReason::MainRepositoryGone)),
            Resolved::NotAFolder => {
                return Err(refuse(NotStagedReason::Unsupported(
                    "its main repository's path is a link or a file",
                )))
            }
            other => return Err(refused(other)),
        },
        None => git,
    };
    // git reads at most 5 refs, HEAD included (`SYMREF_MAXDEPTH`): HEAD and 4 symbolic refs.
    for _ in 0..5 {
        let text = String::from_utf8_lossy(&content);
        let text = text.trim();
        let Some(name) = text.strip_prefix("ref:").map(str::trim) else {
            return parse_oid(text).map_err(refuse);
        };
        // What git's reftable backend writes into HEAD so older git refuses the repository.
        if name == "refs/heads/.invalid" {
            return Err(refuse(NotStagedReason::Unsupported("reftable refs")));
        }
        if PER_WORKTREE_REFS
            .iter()
            .any(|prefix| name.starts_with(prefix))
        {
            return Err(refuse(NotStagedReason::Unsupported(
                "HEAD on a per-worktree ref",
            )));
        }
        if !name.starts_with("refs/") {
            return Err(refuse(NotStagedReason::Unsupported("HEAD outside refs/")));
        }
        if !git_accepts_refname(name) {
            return Err(refuse(NotStagedReason::Unsupported(
                "a malformed HEAD or ref",
            )));
        }
        match read(&common, name, SMALL_GIT_FILE_LIMIT)? {
            Some(next) => content = next,
            // Not a regular file, yet not absent either: a link, a folder, a FIFO, or a link on
            // the way to it. Never "no commit".
            None if common.kind(name)? != Kind::Missing => {
                return Err(refuse(NotStagedReason::Unsupported(
                    "a ref that isn't a regular file",
                )))
            }
            None => {
                let packed = match read(&common, "packed-refs", PACKED_REFS_LIMIT)? {
                    Some(packed) => packed,
                    // A link, folder or FIFO there isn't "no packed refs": never "no commit".
                    None if common.kind("packed-refs")? != Kind::Missing => {
                        return Err(refuse(NotStagedReason::Unsupported(
                            "a `packed-refs` that isn't a regular file",
                        )))
                    }
                    None => Vec::new(),
                };
                let id = String::from_utf8_lossy(&packed)
                    .lines()
                    .filter(|line| !line.starts_with('#') && !line.starts_with('^'))
                    .find_map(|line| {
                        let (id, ref_name) = line.split_once(' ')?;
                        (ref_name.trim_end() == name).then(|| id.trim().to_string())
                    });
                return match id {
                    Some(id) => parse_oid(&id).map_err(refuse),
                    // An unborn branch.
                    None => Err(refuse(NotStagedReason::NoCommit)),
                };
            }
        }
    }
    Err(refuse(NotStagedReason::Unsupported(
        "symbolic refs nested too deeply",
    )))
}

/// Whether git's `check_refname_format` accepts `name` (without `REFNAME_ALLOW_ONELEVEL` or
/// `REFNAME_REFSPEC_PATTERN`): no control character, space, `~ ^ : ? * [ \`, no `..` or `@{`,
/// no part empty, starting with `.` or ending with `.lock`, not `@` alone and no trailing `.`
/// (#213). Only such a name is used as a path below the git folder: `:` would open an NTFS
/// alternate data stream on Windows.
fn git_accepts_refname(name: &str) -> bool {
    let bad_char = |c: char| c.is_ascii_control() || " ~^:?*[\\".contains(c);
    name != "@"
        && !name.contains("..")
        && !name.contains("@{")
        && !name.ends_with('.')
        && !name.chars().any(bad_char)
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

/// A full hexadecimal SHA-1 object id (git2 would also take a prefix).
fn parse_oid(text: &str) -> Result<git2::Oid, NotStagedReason> {
    let hex = text.bytes().all(|b| b.is_ascii_hexdigit());
    match text.len() {
        40 if hex => git2::Oid::from_str(text)
            .map_err(|_| NotStagedReason::Unsupported("a malformed HEAD or ref")),
        64 if hex => Err(NotStagedReason::Unsupported("SHA-256 object ids")),
        _ => Err(NotStagedReason::Unsupported("a malformed HEAD or ref")),
    }
}

/// The index entry `git add` would write for a file read with `stat`: git truncates the times,
/// device, inode and size to 32 bits. The device is `st_dev`, as the git CLI records it
/// (libgit2 records `st_rdev`; see `worktree_guard::FileStat`).
fn staged_entry(
    path: &str,
    id: git2::Oid,
    mode: u32,
    stat: &crate::worktree_guard::FileStat,
) -> git2::IndexEntry {
    let time = |(secs, nanos): (i64, u32)| git2::IndexTime::new(secs as i32, nanos);
    git2::IndexEntry {
        ctime: time(stat.ctime),
        mtime: time(stat.mtime),
        dev: stat.dev as u32,
        ino: stat.ino as u32,
        uid: stat.uid,
        gid: stat.gid,
        file_size: stat.size as u32,
        ..crate::undo::index_entry(path, id, mode)
    }
}

fn undo_error(error: crate::undo::UndoError) -> MergeError {
    match error {
        crate::undo::UndoError::Git(error) => MergeError::Git(error),
        crate::undo::UndoError::Io(error) => MergeError::Io(error),
        other => MergeError::Git(git2::Error::from_str(&other.to_string())),
    }
}

/// A line starting with `<<<<<<<` or `>>>>>>>` followed by a space or the line end. `=======`
/// alone is not a marker (it is also a Markdown/RST underline). Binary files (a NUL in the
/// first 8000 bytes, git's heuristic) are never reported.
/// How many leading bytes [`MarkerScan`] checks for a NUL, as git's binary check does.
const BINARY_CHECK_LEN: usize = 8000;

/// [`has_conflict_markers`] fed a file in pieces (#212), so a file is checked while it streams
/// into the object database instead of being held in memory. The answer is the same however
/// the bytes are split.
#[derive(Default)]
pub(crate) struct MarkerScan {
    /// Bytes fed so far, counted up to [`BINARY_CHECK_LEN`].
    checked: usize,
    /// A NUL in the first [`BINARY_CHECK_LEN`] bytes: binary, so no markers.
    binary: bool,
    found: bool,
    /// The current line's first bytes: a marker, a space or `\r`, and one more to tell a
    /// trailing `\r` from one inside the line.
    line: [u8; 9],
    /// The current line's length so far.
    line_len: usize,
}

impl MarkerScan {
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        if self.checked < BINARY_CHECK_LEN {
            let head = &bytes[..bytes.len().min(BINARY_CHECK_LEN - self.checked)];
            self.binary |= head.contains(&0);
            self.checked += head.len();
        }
        if self.found || self.binary {
            return;
        }
        for &byte in bytes {
            if byte == b'\n' {
                self.end_line();
            } else {
                if let Some(slot) = self.line.get_mut(self.line_len) {
                    *slot = byte;
                }
                self.line_len = self.line_len.saturating_add(1);
            }
        }
    }

    /// Whether the bytes fed hold a conflict marker line.
    pub(crate) fn finish(mut self) -> bool {
        self.end_line();
        self.found && !self.binary
    }

    fn end_line(&mut self) {
        let kept = &self.line[..self.line_len.min(self.line.len())];
        // A trailing `\r` is known only when the whole line was kept; in a longer line the
        // byte after the marker is kept either way.
        let line = if self.line_len <= self.line.len() {
            kept.strip_suffix(b"\r").unwrap_or(kept)
        } else {
            kept
        };
        self.found |= is_marker_line(line);
        self.line_len = 0;
    }
}

/// `line` (without its newline and trailing `\r`, or its first bytes) starts a conflict
/// marker: `<<<<<<<` or `>>>>>>>`, alone or followed by a space.
fn is_marker_line(line: &[u8]) -> bool {
    [&b"<<<<<<<"[..], &b">>>>>>>"[..]].iter().any(|marker| {
        line.strip_prefix(*marker)
            .is_some_and(|rest| rest.is_empty() || rest[0] == b' ')
    })
}

/// A line starting with `<<<<<<<` or `>>>>>>>`, alone or followed by a space (the marker
/// lines git writes), outside a file with a NUL in its first 8,000 bytes (binary). The whole
/// file at once, for tests; `mark_resolved` feeds a [`MarkerScan`].
#[cfg(test)]
fn has_conflict_markers(content: &[u8]) -> bool {
    let mut scan = MarkerScan::default();
    scan.feed(content);
    scan.finish()
}

pub fn abort_merge(repo: &Repository) -> Result<(), MergeError> {
    crate::valueless_setting::refuse_for_checkout::<MergeError>(repo)?;
    let reset = plan_operation_reset(repo)?;
    apply_operation_reset(repo, reset)?;
    // Only the operation's own files, as git's `remove_branch_state` after `git reset --merge`:
    // a terminal bisect, rebase or cherry-pick list goes on, except that aborting the list's
    // last pick ends the list (git's `have_finished_the_last_pick`, #249).
    crate::commit::clear_commit_state(repo).map_err(MergeError::StateFiles)?;
    crate::rerere::forget_session(repo);
    clear_squash_message(repo)?;
    // `git merge --abort` puts the merge's autostash back (#1332).
    crate::autostash::apply(repo, &crate::autostash::merge_file(repo))?;
    Ok(())
}

/// Aborts the paused step of a terminal `git cherry-pick A B C` like `abort_merge`, but always
/// keeps the list (`.git/sequencer`), also after its last pick: the caller
/// (`pick::abort_terminal_sequence`) removes it once the rest of the abort has worked (#253).
pub(crate) fn abort_step_keeping_list(
    repo: &Repository,
    reset: OperationReset,
) -> Result<(), MergeError> {
    apply_operation_reset(repo, reset)?;
    crate::commit::clear_operation_files(repo).map_err(MergeError::StateFiles)?;
    crate::rerere::forget_session(repo);
    clear_squash_message(repo)?;
    Ok(())
}

/// What Abort resets: the paths the paused operation touched (staged changes and conflicts).
/// Made by `plan_operation_reset`, which has checked that resetting them loses nothing git's
/// `reset --merge` would keep; applied by `apply_operation_reset`.
pub(crate) struct OperationReset {
    touched: Vec<Vec<u8>>,
    /// The case pairs among the touched paths, put back directly (#511).
    pairs: crate::worktree_guard::CasePairs,
}

impl OperationReset {
    /// The paths the reset puts back to HEAD (index and work tree).
    pub(crate) fn paths(&self) -> &[Vec<u8>] {
        &self.touched
    }
}

/// The checks of `abort_merge`, before anything is written: an operation (or its conflicts)
/// is there, and no touched path outside the conflicts has work-tree changes on top of its
/// staged version (`MergeError::WouldDiscard`, like git's "not uptodate"). A conflicted path's
/// work-tree file is the user's resolution of the step, which Abort discards, as git does.
pub(crate) fn plan_operation_reset(repo: &Repository) -> Result<OperationReset, MergeError> {
    use git2::RepositoryState::{CherryPick, CherryPickSequence, Merge, Revert, RevertSequence};
    // During a terminal rebase or `git am` the paused step is the rebase's, always: its
    // conflicts and MERGE_MSG, and also the MERGE_HEAD git writes for a `--rebase-merges` merge
    // step and the CHERRY_PICK_HEAD of an empty pick (`rebase -i`). Resetting it would make
    // `git rebase --continue` go on as if the step were resolved to nothing, dropping a merged
    // side branch. A merge started by hand during the rebase can't be told apart from the
    // rebase's own merge step, so Abort refuses that too; `git merge --abort` ends it (#263).
    crate::repo::check_no_terminal_rebase(repo)?;
    // The worker keeps one handle per repository, whose index may predate a merge or pick run
    // in a terminal: read the one on disk, or Abort would leave that operation's conflicts.
    repo.index()?.read(false)?;
    let in_operation = matches!(
        repo.state(),
        Merge | CherryPick | CherryPickSequence | Revert | RevertSequence
    );
    if !in_operation && !repo.index()?.has_conflicts() {
        return Err(MergeError::NotMerging);
    }
    let head_commit = repo.head()?.peel_to_commit()?;
    let head_tree = head_commit.tree()?;

    // Like `git merge --abort` (reset --merge): only restore paths the operation touched, so
    // unrelated unstaged edits survive.
    let mut touched: Vec<Vec<u8>> = Vec::new();
    let index = repo.index()?;
    for delta in repo
        .diff_tree_to_index(Some(&head_tree), Some(&index), None)?
        .deltas()
    {
        for file in [delta.old_file(), delta.new_file()] {
            if let Some(path) = file.path_bytes() {
                touched.push(path.to_vec());
            }
        }
    }
    for conflict in index.conflicts()?.filter_map(|c| c.ok()) {
        if let Some(entry) = conflict.our.or(conflict.their).or(conflict.ancestor) {
            touched.push(entry.path);
        }
    }
    touched.sort();
    touched.dedup();
    // A pick that brought in a case pair under `core.ignorecase` (#511): libgit2 records one
    // name in the index and writes the other's file, so its diff of them below can't be
    // trusted (it reports the file on disk as changed). They are checked here, name by name.
    let pairs = crate::worktree_guard::case_pairs_for_abort::<MergeError, _>(
        repo,
        &crate::worktree_guard::GuardSource::Tree(&head_tree),
        Some(&touched),
    )?;
    if !pairs.is_empty() {
        let workdir = repo.workdir().ok_or(MergeError::NoWorkdir)?;
        // Every name a source holds, the index's entry or not: libgit2's index may have taken
        // the other name for HEAD's entry, and the abort still puts HEAD's name back.
        // Matched byte for byte: libgit2's index lookup folds case under `core.ignorecase`.
        let entries: Vec<git2::IndexEntry> = index
            .iter()
            .filter(|entry| pairs.covers(&entry.path))
            .collect();
        let stage_zero = |path: &[u8]| {
            entries
                .iter()
                .find(|entry| entry.path == path && (entry.flags >> 12) & 0x3 == 0)
        };
        for name in pairs.tracked() {
            let entry = stage_zero(name);
            if entry.is_none() && entries.iter().any(|entry| entry.path == name) {
                // A conflict on the name: the operation's own.
                continue;
            }
            let Ok(rel) = std::str::from_utf8(name) else {
                continue;
            };
            let disk = match crate::worktree_guard::read_beneath(workdir, rel)? {
                Some(crate::worktree_guard::Leaf::File { bytes, .. }) => bytes,
                Some(crate::worktree_guard::Leaf::Link { target, .. }) => target,
                None => continue,
            };
            let id = git2::Oid::hash_object(git2::ObjectType::Blob, &disk)?;
            let in_head = |path: &[u8]| {
                head_tree
                    .get_path(&path_from_bytes(path))
                    .is_ok_and(|head| head.id() == id)
            };
            let kept = match entry {
                Some(entry) => id == entry.id || in_head(name),
                // Not in the index under this name: what the operation wrote under the other
                // name (on a drive where case folds, the same file) is no local change either.
                None => pairs
                    .tracked()
                    .filter(|other| other.eq_ignore_ascii_case(name))
                    .any(|other| {
                        in_head(other) || stage_zero(other).is_some_and(|entry| entry.id == id)
                    }),
            };
            if !kept {
                return Err(MergeError::WouldDiscard(rel.to_string()));
            }
        }
    }
    let conflicted: std::collections::HashSet<Vec<u8>> = index
        .conflicts()?
        .filter_map(|c| c.ok())
        .flat_map(|c| [c.ancestor, c.our, c.their])
        .flatten()
        .map(|entry| entry.path)
        .collect();
    // A submodule's folder is left alone, whatever it holds.
    let submodules = crate::kept_submodules::around_forced(repo, &head_tree)?;
    let checked: Vec<&Vec<u8>> = touched
        .iter()
        .filter(|path| !submodules.contains(path))
        .filter(|path| !conflicted.contains(*path))
        .filter(|path| !pairs.covers(path))
        .collect();
    if !checked.is_empty() {
        let mut options = git2::DiffOptions::new();
        options
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .disable_pathspec_match(true);
        for path in &checked {
            options.pathspec(path.as_slice());
        }
        let diff = repo.diff_index_to_workdir(Some(&index), Some(&mut options))?;
        for delta in diff.deltas() {
            // A deleted file has nothing to lose; a conflict is the step's own.
            if matches!(
                delta.status(),
                git2::Delta::Deleted | git2::Delta::Conflicted
            ) {
                continue;
            }
            if let Some(path) = delta.new_file().path().or(delta.old_file().path()) {
                return Err(MergeError::WouldDiscard(
                    path.to_string_lossy().into_owned(),
                ));
            }
        }
    }
    Ok(OperationReset { touched, pairs })
}

/// `abort_merge` up to the state files: the planned paths back to HEAD, first in the work tree,
/// then in the index. A checkout that stops part-way (a file another program holds open, a
/// read-only file) leaves the index with the paths it didn't reach, so aborting again
/// finishes (#321): the paths it did reach are put back in full, in the work tree and the index.
/// A file the operation added that can't be removed (Windows: held open) doesn't stop the rest;
/// it stays in the index for the next abort.
fn apply_operation_reset(repo: &Repository, reset: OperationReset) -> Result<(), MergeError> {
    let OperationReset { touched, pairs } = reset;
    let head_tree = repo.head()?.peel_to_commit()?.tree()?;
    // Before the checkout below, which rewrites the entries it writes without the mark.
    let marks = {
        let mut index = repo.index()?;
        index.read(false)?;
        crate::index_marks::marks_after(repo, &index, &head_tree)?
    };
    let workdir = repo.workdir().ok_or(MergeError::NoWorkdir)?;
    // A case pair's names are put back directly, never by the forced checkout (#511). A path
    // back in the index outside the sparse checkout isn't written (#1172), nor is a marked one
    // the operation changed whose file is missing: it keeps its mark (#1185).
    let outside: std::collections::HashSet<&Vec<u8>> = marks
        .skip_worktree
        .iter()
        .filter(|path| {
            marks.sparse
                && workdir
                    .join(path_from_bytes(path))
                    .symlink_metadata()
                    .is_err()
        })
        .collect();
    let mut submodules = crate::kept_submodules::around_forced(repo, &head_tree)?;
    submodules.retain(|path| touched.iter().any(|touched| touched == path));
    let touched: Vec<Vec<u8>> = touched
        .into_iter()
        .filter(|path| {
            !pairs.covers(path)
                && !marks.added.contains(path)
                && !outside.contains(path)
                && !submodules.contains(path)
        })
        .collect();
    // HEAD's files are written back unfiltered (#1063): refused before anything is removed.
    crate::external_filter::refuse_paths_raw::<MergeError, _>(
        repo,
        touched
            .iter()
            .map(|path| path_from_bytes(path))
            .filter(|rel| {
                head_tree
                    .get_path(rel)
                    .is_ok_and(|entry| entry.filemode() != 0o120000)
            }),
    )?;
    // The forced checkout below writes through a symlink that replaced a touched file or a
    // folder on the way to one (#114): remove such links first, like git.
    crate::worktree_guard::prepare_forced_checkout::<MergeError, _>(
        repo,
        Some(&crate::worktree_guard::GuardSource::Tree(&head_tree)),
        Some(&touched),
    )?;
    crate::worktree_guard::restore_case_pairs::<MergeError>(repo, &head_tree, &pairs)?;
    let written = crate::partial_checkout::Written::default();
    let mut to_checkout = Vec::new();
    // The first file added by the operation that couldn't be removed. The rest of the abort
    // still runs, so aborting again has as little left to do as possible.
    let mut not_removed: Option<(String, std::io::Error)> = None;
    for path in touched {
        let rel = path_from_bytes(&path);
        if head_tree.get_path(&rel).is_ok() {
            to_checkout.push(path);
        } else if let Ok(rel) = std::str::from_utf8(&path) {
            // Added by the operation: not in HEAD, so remove it, never through a link and never
            // a folder.
            match crate::worktree_guard::remove_beneath(workdir, rel) {
                Ok(_) => written.push(path.clone()),
                Err(error) => {
                    not_removed.get_or_insert((rel.to_string(), error));
                }
            }
        }
    }
    let mut checked_out = Ok(());
    if !to_checkout.is_empty() {
        let mut checkout = git2::build::CheckoutBuilder::new();
        // Paths are literal file names, not globs (`[ab].txt` must not match `a.txt`).
        checkout.force().disable_pathspec_match(true);
        for path in to_checkout {
            checkout.path(path);
        }
        let filters = written.record(repo, &mut checkout);
        checked_out = repo.checkout_head(Some(&mut checkout)).and_then(|()| {
            filters
                .check()
                .map_err(|refusal| git2::Error::from_str(&refusal.to_string()))
        });
    }
    let failed = match (not_removed, checked_out) {
        (None, Ok(())) => None,
        (Some(not_removed), _) => Some(Err(not_removed)),
        (None, Err(error)) => Some(Ok(error)),
    };
    if let Some(failed) = failed {
        let finished = crate::partial_checkout::roll_forward(repo, &head_tree, &written);
        // Nothing put back yet: nothing changed, so it is the plain "try again".
        let during = if written.is_empty() {
            crate::HeldDuring::RolledBack
        } else {
            crate::HeldDuring::Abort
        };
        return Err(match failed {
            Err((path, error)) => {
                if finished.is_ok() && crate::worktree_guard::is_held_open(workdir, &path) {
                    crate::HeldOpen { path, during }.into()
                } else {
                    MergeError::Io(error)
                }
            }
            Ok(error) => {
                crate::partial_checkout::report::<MergeError>(repo, finished, during, error)
            }
        });
    }
    submodules.finish_folders(repo, &marks.skip_worktree)?;
    let mut index = repo.index()?;
    index.read(true)?;
    crate::index_marks::reset_index_to_tree(&mut index, &head_tree, &marks.skip_worktree)?;
    Ok(())
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::path::PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> std::path::PathBuf {
    std::path::PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// `MERGE_MSG`, with any byte that isn't UTF-8 read as Latin-1 as `git commit` reads it (#1149).
/// Not `Repository::message`, which panics on such a byte.
pub fn merge_message(repo: &Repository) -> Option<String> {
    let bytes = std::fs::read(repo.path().join("MERGE_MSG")).ok()?;
    Some(crate::message_text::text(&bytes))
}

pub fn is_merging(repo: &Repository) -> bool {
    repo.state() == git2::RepositoryState::Merge
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileConflictChoice {
    Ours,
    Theirs,
    Delete,
}

pub fn resolve_add_delete_conflict(
    repo: &Repository,
    path: &str,
    choice: FileConflictChoice,
) -> Result<(), MergeError> {
    let conflict = find_conflict(repo, path)?;
    if let (Some(_), Some(_), Some(_)) = (&conflict.ancestor, &conflict.our, &conflict.their) {
        return Err(MergeError::NotAnAddDeleteConflict(path.to_string()));
    }
    let workdir = repo.workdir().ok_or(MergeError::NoWorkdir)?;
    ensure_inside_workdir(workdir, path)?;
    let mut index = repo.index()?;

    let entry = match choice {
        FileConflictChoice::Ours => conflict.our.as_ref(),
        FileConflictChoice::Theirs => conflict.their.as_ref(),
        FileConflictChoice::Delete => None,
    };

    match entry {
        Some(entry) => {
            crate::external_filter::refuse_paths_raw::<MergeError, _>(repo, [path])?;
            let blob = repo.find_blob(entry.id)?;
            if !write_resolved(workdir, path, blob.content())? {
                return Err(MergeError::SymlinkedFolder(path.to_string()));
            }
            index.add_path(Path::new(path))?;
        }
        None => {
            // Ignore a missing file — the case where the chosen side already means
            // "deleted" (e.g. `Theirs` when `their` is `None`), so there's nothing on disk
            // to remove in the first place.
            let _ = crate::worktree_guard::remove_beneath(workdir, path);
            index.remove_path(Path::new(path))?;
        }
    }
    index.write()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_object_id_is_40_or_64_hex_digits() {
        assert!(is_full_object_id(&"a1".repeat(20)));
        assert!(is_full_object_id(&"F0".repeat(32)));
        assert!(!is_full_object_id("deadbeef"));
        assert!(!is_full_object_id(&"a1".repeat(21)));
        assert!(!is_full_object_id(&"z".repeat(40)));
        assert!(!is_full_object_id(&"g".repeat(64)));
    }

    #[test]
    fn conflict_markers_are_seven_angle_brackets_at_a_line_start() {
        assert!(has_conflict_markers(b"a\n<<<<<<< HEAD\nb\n"));
        assert!(has_conflict_markers(b"a\r\n>>>>>>>\r\n"));
        assert!(has_conflict_markers(b">>>>>>>"));
        assert!(!has_conflict_markers(b"Title\n=======\n"));
        assert!(!has_conflict_markers(b"x <<<<<<< y\n"));
        assert!(!has_conflict_markers(b"<<<<<<<<< nine\n"));
        assert!(!has_conflict_markers(b"\0binary\n<<<<<<< x\n"));
    }

    /// The marker check as it was before it streamed (#212), as an oracle.
    fn whole_file_oracle(content: &[u8]) -> bool {
        if content.iter().take(8000).any(|b| *b == 0) {
            return false;
        }
        content.split(|b| *b == b'\n').any(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            [&b"<<<<<<<"[..], &b">>>>>>>"[..]].iter().any(|marker| {
                line.strip_prefix(*marker)
                    .is_some_and(|rest| rest.is_empty() || rest[0] == b' ')
            })
        })
    }

    /// Fed in pieces of any size, split anywhere, the scan answers as the whole-file check.
    #[test]
    fn marker_scan_in_pieces_matches_the_whole_file_check() {
        let long = "y".repeat(7_990);
        let samples: Vec<Vec<u8>> = [
            "a\n<<<<<<< HEAD\nb\n",
            "a\r\n>>>>>>>\r\n",
            ">>>>>>>",
            "<<<<<<<\r",
            "<<<<<<<\rx\n",
            "<<<<<<< \r\n",
            "<<<<<<<x\n>>>>>>>y\n",
            "Title\n=======\n",
            "x <<<<<<< y\n",
            "<<<<<<<<< nine\n",
            "\0binary\n<<<<<<< x\n",
            "<<<<<<< x\n\0 later binary\n",
            "\r\n\r\n<<<<<<<\n",
            "",
            "\n",
        ]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .chain([
            format!("{long}\n<<<<<<< x\n\0").into_bytes(),
            format!("{long}{long}\n\0\n<<<<<<< x\n").into_bytes(),
        ])
        .collect();
        for sample in &samples {
            let expected = whole_file_oracle(sample);
            for piece in 1..=sample.len().clamp(1, 12) {
                let mut scan = MarkerScan::default();
                for chunk in sample.chunks(piece) {
                    scan.feed(chunk);
                }
                assert_eq!(
                    scan.finish(),
                    expected,
                    "{:?} in pieces of {piece}",
                    String::from_utf8_lossy(sample)
                );
            }
            let mut empty_pieces = MarkerScan::default();
            empty_pieces.feed(b"");
            empty_pieces.feed(sample);
            empty_pieces.feed(b"");
            assert_eq!(empty_pieces.finish(), expected);
            assert_eq!(has_conflict_markers(sample), expected);
        }
    }
}
