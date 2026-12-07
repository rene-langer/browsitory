use super::sequence_store::SequenceStore;
use super::{Command, ReadHandle, WorkerHandle};
use crate::wire::ErrorDto;
use git_core::pick::{PickOutcome, SequenceAbort, SequenceKind, SequenceOutcome, SequenceRun};
use git_core::repo::HeadInfo;
use git_core::reset::ResetMode;
use std::sync::mpsc::Sender;

const NO_SEQUENCE: &str = "No cherry-pick or revert is in progress.";

/// `HeadInfo` with the stored sequence's progress and the stored rebase filled in (git-core has
/// no persistence). A rebase whose health can't be read counts as diverged: Abort is then the
/// safe way out. `clean_merge`: the staged merge is the clean one this worker remembers, so its
/// commit runs `pre-merge-commit` rather than `pre-commit`; `commit_hooks` then lists only the
/// pre-hook that commit will really run.
pub(super) fn head_info(
    repo: &git2::Repository,
    probe: &super::gate::OperationProbe<'_>,
    clean_merge: bool,
    reply: Sender<Result<HeadInfo, ErrorDto>>,
) {
    let result = git_core::repo::head_info(repo)
        .map(|mut info| {
            if repo.state() == git2::RepositoryState::Merge {
                let skipped = if clean_merge {
                    "pre-commit"
                } else {
                    "pre-merge-commit"
                };
                info.commit_hooks.retain(|hook| hook != skipped);
            }
            info.sequence = probe.sequence.load(repo).map(|state| state.progress());
            info.rebase = probe.rebase(repo).map(|state| {
                let health =
                    git_core::rebase::rebase_health(repo, &state).unwrap_or_else(|error| {
                        eprintln!("browsitory: can't check the paused rebase: {error}");
                        git_core::rebase::RebaseHealth::Diverged(
                            git_core::rebase::RebaseDivergence::OtherOperation,
                        )
                    });
                git_core::repo::RebaseInfo::new(&state, health)
            });
            info
        })
        .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

/// Keeps or forgets the sequence as `run.state` says and turns the run into the reply. A state
/// that can't be saved is reported with the outcome, since Continue/Abort would not find it.
fn persist(sequence_store: &SequenceStore, run: SequenceRun) -> Result<SequenceOutcome, ErrorDto> {
    let keep = run.state.is_some();
    let saved = match &run.state {
        Some(state) => sequence_store.save(state),
        None => sequence_store.clear(),
    };
    let Err(store_error) = saved else {
        return run.outcome.map_err(ErrorDto::from_error);
    };
    eprintln!("browsitory: could not update the sequence state: {store_error}");
    match run.outcome {
        // Nothing to continue: the sequence is over, a leftover file only offers Abort.
        Ok(outcome) if !keep => Ok(outcome),
        Ok(SequenceOutcome::HookFailed { hook, .. }) => Err(format!(
            "The {hook} hook failed, and the cherry-pick or revert's progress could not be saved ({store_error}). Commit the paused step, or abort it."
        ).into()),
        Ok(SequenceOutcome::Stopped { kept, .. }) => Err(format!(
            "Stopped after \"{kept}\" (its commit was kept), but the cherry-pick or revert's progress could not be saved ({store_error})."
        ).into()),
        Ok(_) => Err(format!(
            "The cherry-pick or revert stopped on a conflict, but its progress could not be saved ({store_error}). Resolve the conflict and commit, or abort it."
        ).into()),
        Err(error) if keep => Err(ErrorDto::new(
            crate::wire::ErrorKind::of_error(&error),
            format!("{error} (its progress could not be saved: {store_error})"),
        )),
        Err(error) => Err(ErrorDto::from_error(error)),
    }
}

/// Hook options for a pick's own hooks (`prepare-commit-msg`, signing, `post-commit`, #183):
/// reported on `events` as `HookSource::Pick`, cancellable through `op`.
fn pick_reporter(
    op: &super::remote::TransferOp,
    events: Sender<super::HookEvent>,
) -> super::hooks::ChannelHookReporter {
    super::hooks::ChannelHookReporter {
        events,
        operation_id: op.id.clone(),
        source: super::hooks::HookSource::Pick,
    }
}

pub(super) fn pick_many(
    repo: &git2::Repository,
    sequence_store: &SequenceStore,
    kind: SequenceKind,
    commit_ids: Vec<String>,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
) -> Result<SequenceOutcome, ErrorDto> {
    pick_many_with(
        repo,
        sequence_store,
        kind,
        commit_ids,
        Default::default(),
        op,
        events,
    )
}

/// [`pick_many`] with `options` (#1350).
pub(super) fn pick_many_with(
    repo: &git2::Repository,
    sequence_store: &SequenceStore,
    kind: SequenceKind,
    commit_ids: Vec<String>,
    options: git_core::pick::PickOptions,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
) -> Result<SequenceOutcome, ErrorDto> {
    let cancel = op.cancel_check();
    let mut reporter = pick_reporter(&op, events);
    let hooks = git_core::hooks::HookOptions {
        cancel: Some(&cancel),
        reporter: Some(&mut reporter),
        ..Default::default()
    };
    let run = match kind {
        SequenceKind::CherryPick => {
            git_core::pick::cherry_pick_many_with(repo, &commit_ids, options, hooks)
        }
        SequenceKind::Revert => git_core::pick::revert_many(repo, &commit_ids, hooks),
    };
    op.clear();
    persist(sequence_store, run)
}

/// The stored sequence's kind (`None` when there is none) and the continue result. The step it
/// commits runs the commit hooks, reported on `events` and cancellable through `op` (#133); a
/// failing hook keeps the stored sequence as it was.
pub(super) fn continue_sequence(
    repo: &git2::Repository,
    sequence_store: &SequenceStore,
    no_verify: bool,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
) -> (Option<SequenceKind>, Result<SequenceOutcome, ErrorDto>) {
    let Some(state) = sequence_store.load(repo) else {
        op.clear();
        return (None, Err(NO_SEQUENCE.into()));
    };
    let kind = state.kind;
    let cancel = op.cancel_check();
    let mut reporter = super::hooks::ChannelHookReporter {
        events,
        operation_id: op.id.clone(),
        source: super::hooks::HookSource::Commit,
    };
    let run = git_core::pick::continue_sequence(
        repo,
        state,
        git_core::hooks::HookOptions {
            no_verify,
            cancel: Some(&cancel),
            reporter: Some(&mut reporter),
            ..Default::default()
        },
    );
    op.clear();
    (Some(kind), persist(sequence_store, run))
}

fn abort_stored(
    repo: &git2::Repository,
    sequence_store: &SequenceStore,
) -> Result<SequenceAbort, ErrorDto> {
    let state = sequence_store.load(repo).ok_or(NO_SEQUENCE)?;
    let abort = git_core::pick::abort_sequence(repo, &state).map_err(ErrorDto::from_error)?;
    sequence_store.clear()?;
    Ok(abort)
}

/// Abort cherry-pick/revert: the stored sequence if there is one, else a `git cherry-pick A B C`
/// started in a terminal, like `git cherry-pick --abort` (#253).
///
/// A terminal sequence is aborted only as `confirmed` (what the UI showed and the user
/// confirmed): without one, or when it no longer matches, nothing changes and the reply asks
/// to look again (#281 review).
pub(super) fn abort_sequence(
    repo: &git2::Repository,
    sequence_store: &SequenceStore,
    confirmed: Option<git_core::pick::ConfirmedAbort>,
    reply: Sender<Result<SequenceAbort, ErrorDto>>,
) {
    let terminal = match sequence_store.load(repo) {
        Some(_) => None,
        None => git_core::pick::terminal_sequence(repo),
    };
    let result = match (terminal, confirmed) {
        (Some(_), Some(confirmed)) => {
            git_core::pick::abort_terminal_sequence(repo, &confirmed).map_err(ErrorDto::from_error)
        }
        (Some(sequence), None) => Err(ErrorDto::from_error(
            git_core::pick::PickError::TerminalSequenceChanged(sequence.kind),
        )),
        (None, _) => abort_stored(repo, sequence_store),
    };
    let _ = reply.send(result);
}

/// Why `AbortMerge` (no stored sequence) refuses: a terminal sequence's own step or list, which
/// only `AbortSequence` ends. The UI always sends that for one, so only a view that predates the
/// sequence gets here; nothing is changed. A merge paused during the sequence is aborted as
/// usual (`None`).
pub(super) fn abort_merge_refusal(repo: &git2::Repository) -> Option<String> {
    let sequence = git_core::pick::terminal_sequence(repo)?;
    if repo.state() == git2::RepositoryState::Merge {
        return None;
    }
    let noun = match sequence.kind {
        SequenceKind::CherryPick => "cherry-pick",
        SequenceKind::Revert => "revert",
    };
    Some(format!(
        "This {noun} was started in a terminal. Try Abort again to see what it will undo."
    ))
}

/// `AbortMerge` while a sequence is stored: abort the whole sequence.
pub(super) fn abort_sequence_for_merge(
    repo: &git2::Repository,
    sequence_store: &SequenceStore,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(abort_stored(repo, sequence_store).map(|_| ()));
}
#[allow(clippy::too_many_arguments)]
pub(super) fn amend(
    repo: &git2::Repository,
    message: String,
    no_verify: bool,
    author: Option<git_core::commit::SignatureInput>,
    trailers: Vec<git_core::commit::Trailer>,
    sign_off: bool,
    message_only: bool,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
    reply: Sender<Result<git_core::commit::CommitOutcome, ErrorDto>>,
) {
    let cancel = op.cancel_check();
    let mut reporter = super::hooks::ChannelHookReporter {
        events,
        operation_id: op.id.clone(),
        source: super::hooks::HookSource::Commit,
    };
    // Trailers and the sign-off before the hooks, as for a commit; Reword… adds neither.
    let result = git_core::commit::append_trailers_for(repo, &message, &trailers)
        .and_then(|message| super::status::signed_off(repo, message, sign_off && !message_only))
        .and_then(|message| {
            let hooks = git_core::hooks::HookOptions {
                no_verify,
                cancel: Some(&cancel),
                reporter: Some(&mut reporter),
                ..Default::default()
            };
            // Reword… on HEAD (#981): the message only.
            if message_only {
                git_core::commit::reword_head(repo, &message, hooks)
            } else {
                git_core::commit::amend_head(repo, &message, author.as_ref(), hooks)
            }
        });
    op.clear();
    let _ = reply.send(super::status::commit_reply(result));
}
/// The commit box's co-author suggestions, walked again only when HEAD moved (#140).
pub(super) fn recent_authors(
    repo: &git2::Repository,
    cache: &mut git_core::commit::RecentAuthorsCache,
    reply: Sender<Result<Vec<git_core::commit::SignatureInput>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::commit::recent_authors_cached(repo, cache, RECENT_AUTHORS_LIMIT)
            .map_err(ErrorDto::from_error),
    );
}

/// How many co-author suggestions the commit box gets: every distinct author of the walk, which
/// stops after `RECENT_AUTHORS_WALK_LIMIT` commits (#1283). The picker shows the newest 20 until
/// you type, and filters them all.
pub const RECENT_AUTHORS_LIMIT: usize = git_core::commit::RECENT_AUTHORS_WALK_LIMIT;

/// A single cherry-pick (`kind` `CherryPick`) or revert, its hooks reported and cancellable on
/// `op` (#183).
#[allow(clippy::too_many_arguments)]
pub(super) fn pick_one(
    repo: &git2::Repository,
    kind: SequenceKind,
    commit_id: String,
    mainline: Option<u32>,
    options: git_core::pick::PickOptions,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
    reply: Sender<Result<PickOutcome, ErrorDto>>,
) {
    let cancel = op.cancel_check();
    let mut reporter = pick_reporter(&op, events);
    let hooks = git_core::hooks::HookOptions {
        cancel: Some(&cancel),
        reporter: Some(&mut reporter),
        ..Default::default()
    };
    let result = match kind {
        SequenceKind::CherryPick => {
            git_core::pick::cherry_pick_with(repo, &commit_id, mainline, options, hooks)
        }
        SequenceKind::Revert => git_core::pick::revert(repo, &commit_id, mainline, hooks),
    };
    op.clear();
    let _ = reply.send(result.map_err(ErrorDto::from_error));
}
/// Cherry-picks or reverts `commit_ids` (oldest first) without committing (#1350).
pub(super) fn apply_without_commit(
    repo: &git2::Repository,
    kind: SequenceKind,
    commit_ids: Vec<String>,
    mainline: Option<u32>,
    record_origin: bool,
    reply: Sender<Result<git_core::pick::StagedOutcome, ErrorDto>>,
) {
    let result =
        git_core::pick::apply_without_commit(repo, kind, &commit_ids, mainline, record_origin);
    let _ = reply.send(result.map_err(ErrorDto::from_error));
}

pub(super) fn reset(
    repo: &git2::Repository,
    commit_id: String,
    mode: ResetMode,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ =
        reply.send(git_core::reset::reset_to(repo, &commit_id, mode).map_err(ErrorDto::from_error));
}
/// Checks out a commit (detached HEAD); `post-checkout` then runs reported and cancellable on
/// `op`, before the reply (#185).
pub(super) fn checkout(
    repo: &git2::Repository,
    commit_id: String,
    op: super::remote::TransferOp,
    events: Sender<super::HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let before = super::hooks::head_oid(repo);
    let result = git_core::branch::checkout_commit(repo, &commit_id).map_err(ErrorDto::from_error);
    if result.is_ok() {
        super::hooks::run_post_checkout(repo, before, &op, events);
    }
    op.clear();
    let _ = reply.send(result);
}

impl WorkerHandle {
    /// Amends HEAD; hooks, events and cancel as for `commit`.
    pub fn amend_commit(
        &self,
        message: String,
        no_verify: bool,
        author: Option<git_core::commit::SignatureInput>,
        trailers: Vec<git_core::commit::Trailer>,
        events: Sender<super::HookEvent>,
    ) -> Result<git_core::commit::CommitOutcome, ErrorDto> {
        self.amend_commit_with_sign_off(message, no_verify, author, trailers, false, events)
    }
    /// [`Self::amend_commit`], with `sign_off` the committer's `Signed-off-by` (#1299).
    pub fn amend_commit_with_sign_off(
        &self,
        message: String,
        no_verify: bool,
        author: Option<git_core::commit::SignatureInput>,
        trailers: Vec<git_core::commit::Trailer>,
        sign_off: bool,
        events: Sender<super::HookEvent>,
    ) -> Result<git_core::commit::CommitOutcome, ErrorDto> {
        let operation_id = self.cancelled.allocate("amend");
        self.request(|reply| Command::AmendCommit {
            message,
            no_verify,
            author,
            trailers,
            sign_off,
            message_only: false,
            operation_id,
            events,
            reply,
        })
    }
    /// Reword… on HEAD (#981): its message only, staged changes stay staged; hooks, events and
    /// cancel as for `amend_commit`.
    pub fn reword_head(
        &self,
        message: String,
        no_verify: bool,
        events: Sender<super::HookEvent>,
    ) -> Result<git_core::commit::CommitOutcome, ErrorDto> {
        let operation_id = self.cancelled.allocate("amend");
        self.request(|reply| Command::AmendCommit {
            message,
            no_verify,
            author: None,
            trailers: Vec::new(),
            sign_off: false,
            message_only: true,
            operation_id,
            events,
            reply,
        })
    }
    /// `mainline` (1-based parent) is required for a merge commit and refused otherwise. A clean
    /// pick runs `prepare-commit-msg` and `post-commit` (#183), reported on `events`
    /// (`HookSource::Pick`) under a `pick-<n>` id that `cancel_transfer` stops.
    pub fn cherry_pick(
        &self,
        commit_id: String,
        mainline: Option<u32>,
        events: Sender<super::HookEvent>,
    ) -> Result<PickOutcome, ErrorDto> {
        self.cherry_pick_with(commit_id, mainline, Default::default(), events)
    }
    /// [`Self::cherry_pick`] with `options` (#1350).
    pub fn cherry_pick_with(
        &self,
        commit_id: String,
        mainline: Option<u32>,
        options: git_core::pick::PickOptions,
        events: Sender<super::HookEvent>,
    ) -> Result<PickOutcome, ErrorDto> {
        self.request(|reply| Command::CherryPick {
            commit_id,
            mainline,
            options,
            operation_id: self.cancelled.allocate("pick"),
            events,
            reply,
        })
    }
    /// As `cherry_pick`, for a revert.
    pub fn revert_commit(
        &self,
        commit_id: String,
        mainline: Option<u32>,
        events: Sender<super::HookEvent>,
    ) -> Result<PickOutcome, ErrorDto> {
        self.request(|reply| Command::RevertCommit {
            commit_id,
            mainline,
            operation_id: self.cancelled.allocate("pick"),
            events,
            reply,
        })
    }
    /// Cherry-picks `commit_ids` (oldest-first) as one sequence; a conflict or a failing
    /// `prepare-commit-msg` pauses it, stored in `<gitdir>/browsitory/sequence.json` until
    /// `continue_sequence`/`abort_sequence`. Hooks as for `cherry_pick`.
    pub fn cherry_pick_many(
        &self,
        commit_ids: Vec<String>,
        events: Sender<super::HookEvent>,
    ) -> Result<SequenceOutcome, ErrorDto> {
        self.cherry_pick_many_with(commit_ids, Default::default(), events)
    }
    /// [`Self::cherry_pick_many`] with `options` (#1350), kept with a stopped sequence.
    pub fn cherry_pick_many_with(
        &self,
        commit_ids: Vec<String>,
        options: git_core::pick::PickOptions,
        events: Sender<super::HookEvent>,
    ) -> Result<SequenceOutcome, ErrorDto> {
        self.request(|reply| Command::CherryPickMany {
            commit_ids,
            options,
            operation_id: self.cancelled.allocate("pick"),
            events,
            reply,
        })
    }
    /// Cherry-picks (`kind` `CherryPick`, oldest first) or reverts (newest first) `commit_ids`
    /// without committing, as `git cherry-pick -n` / `git revert -n` (#1350): the combined
    /// change is staged, `MERGE_MSG` pre-fills the commit box, HEAD stays. One undo step.
    pub fn apply_without_commit(
        &self,
        kind: SequenceKind,
        commit_ids: Vec<String>,
        mainline: Option<u32>,
        record_origin: bool,
    ) -> Result<git_core::pick::StagedOutcome, ErrorDto> {
        self.request(|reply| Command::ApplyWithoutCommit {
            kind,
            commit_ids,
            mainline,
            record_origin,
            reply,
        })
    }
    /// Reverts `commit_ids` (oldest-first; applied newest-first) as one sequence.
    pub fn revert_many(
        &self,
        commit_ids: Vec<String>,
        events: Sender<super::HookEvent>,
    ) -> Result<SequenceOutcome, ErrorDto> {
        self.request(|reply| Command::RevertMany {
            commit_ids,
            operation_id: self.cancelled.allocate("pick"),
            events,
            reply,
        })
    }
    /// Continues the stored sequence. The step it commits runs the commit hooks (skipped with
    /// `no_verify`), and the clean steps after it `prepare-commit-msg`/`post-commit` (#183), all
    /// reported on `events` under a `continue-<n>` id that `cancel_transfer` stops (#133).
    pub fn continue_sequence(
        &self,
        no_verify: bool,
        events: Sender<super::HookEvent>,
    ) -> Result<SequenceOutcome, ErrorDto> {
        self.request(|reply| Command::ContinueSequence {
            no_verify,
            operation_id: self.cancelled.allocate("continue"),
            events,
            reply,
        })
    }
    /// `confirmed`: for a terminal sequence, what the user confirmed (see
    /// `history::abort_sequence`); `None` for a stored one.
    pub fn abort_sequence(
        &self,
        confirmed: Option<git_core::pick::ConfirmedAbort>,
    ) -> Result<SequenceAbort, ErrorDto> {
        self.request(|reply| Command::AbortSequence { confirmed, reply })
    }
    pub fn reset_to_commit(&self, commit_id: String, mode: ResetMode) -> Result<(), ErrorDto> {
        self.request(|reply| Command::ResetToCommit {
            commit_id,
            mode,
            reply,
        })
    }
    /// Checks out `commit_id`; `post-checkout` is reported on `events` (`HookSource::Checkout`)
    /// under a `checkout-<n>` id that `cancel_transfer` stops (#185).
    pub fn checkout_commit(
        &self,
        commit_id: String,
        events: Sender<super::HookEvent>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::CheckoutCommit {
            commit_id,
            operation_id: self.cancelled.allocate("checkout"),
            events,
            reply,
        })
    }
}

impl ReadHandle {
    pub fn get_head_info(&self) -> Result<HeadInfo, ErrorDto> {
        self.read(|reply| Command::GetHeadInfo { reply })
    }
    /// Up to `RECENT_AUTHORS_LIMIT` recent authors other than the current user, newest first.
    pub fn list_recent_authors(&self) -> Result<Vec<git_core::commit::SignatureInput>, ErrorDto> {
        self.read(|reply| Command::ListRecentAuthors { reply })
    }

    /// The commit box's starting text from `commit.template` (#1276); `None` without one.
    pub fn get_commit_template(&self) -> Result<Option<String>, ErrorDto> {
        self.read(|reply| Command::GetCommitTemplate { reply })
    }
}
