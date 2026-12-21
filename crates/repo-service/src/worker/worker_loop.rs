//! The worker thread's state and the steps every command goes through (#486): the state lock,
//! undo bookkeeping and the operation gate around `dispatch` (`worker_loop/dispatch.rs`), and the
//! read lane a transfer serves while the worker waits for it (`worker_loop/read.rs`, #734).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use crate::credentials::{CredentialService, CredentialStore};
use crate::pull_requests::{ForgeApi, PullRequestService};

use super::policy::{self, BusyReply, CommandPolicy};
use super::rebase_store::RebaseStore;
use super::sequence_store::SequenceStore;
use super::state_lock::{self, StateGuard};
use super::{
    background_fetch, gate, journal, maintenance, merge, rebase, restricted, undo, worktree,
    Command, PauseHook, PausePoint, SearchGeneration,
};

mod dispatch;
mod read;

/// Everything the worker thread keeps between commands.
pub(super) struct WorkerLoop<S: CredentialStore, A: ForgeApi> {
    repo_path: PathBuf,
    repo: git2::Repository,
    // The commands sent to this worker.
    queue: Receiver<Command>,
    // Commands a transfer's wait took from `queue` but couldn't run (everything not on the read
    // lane); they run, in order, before anything still in `queue` (#734).
    deferred: VecDeque<Command>,
    search_generation: SearchGeneration,
    // The walk orders and ref badges the graph, search and "Go to" reuse (#835).
    walk_cache: git_core::graph::WalkCache,
    // Shared with background fetch helpers (see `background_fetch`).
    credential_service: Arc<CredentialService<S>>,
    background_memory: background_fetch::Memory,
    // Shared with the forge request threads (`forge::list_pull_requests`, #1160).
    pull_request_service: Arc<PullRequestService<A>>,
    undo_recorder: undo::UndoRecorder,
    operations: Operations,
    // The command that just ran was a merge that fast-forwarded (#1438).
    fast_forwarded: bool,
    // The clean merge this worker staged, so its commit runs `git merge`'s hooks
    // (#124). Memory only: see `merge::CleanMerge` for the fallback (D2-A).
    clean_merge: Option<merge::CleanMerge>,
    // The branches' ahead/behind counts, counted again only for moved tips (#112).
    ahead_behind: git_core::ahead_behind::AheadBehindCache,
    // The commit box's co-author suggestions for the current HEAD (#140).
    recent_authors: git_core::commit::RecentAuthorsCache,
    // The stash list's file counts, worked out once per stash (#1070).
    stash_counts: git_core::stash::StashCountCache,
    // Undo bookkeeping is shared with other processes on this repository (#172).
    state_lock: state_lock::StateLock,
    logged_unavailable: bool,
    // After a command waited `LOCK_WAIT` in vain, later ones wait only `CONTENDED_WAIT`
    // until the lock is taken again (`Contention`): a long holder in the other window (a
    // pull, a hook, a pinentry dialog) costs one long wait, not one per click (the queue,
    // reads included, is behind it), while a brief hold is still waited out (#175).
    contention: state_lock::Contention,
    pause: Option<PauseHook>,
    // The repository's operation log (#887).
    journal: Arc<crate::oplog::Journal>,
    // Whether a command runs and whether the app asked the worker to stop (#965).
    lifecycle: Arc<super::lifecycle::Lifecycle>,
    // What the running command still does once its state lock is released (#198).
    unlocked: Option<worktree::Checkout>,
    // Whether the repository's hooks and git's maintenance may run (VSCode's workspace trust).
    trust: super::WorkspaceTrust,
}

/// The paused operations a command may run under.
struct Operations {
    // A stopped multi-commit cherry-pick/revert, persisted so it survives a restart.
    sequence_store: SequenceStore,
    // A paused rebase, persisted likewise (`rebase.json`), plus this session's copy when
    // saving it failed. To git a paused rebase is a cherry-pick on a detached HEAD, or
    // nothing at all after an error stop, so only the store says a rebase is going on;
    // a sequence stopped by an error is clean too.
    rebase_store: RebaseStore,
    rebase_memory: gate::RebaseMemory,
}

impl Operations {
    fn probe(&self) -> gate::OperationProbe<'_> {
        gate::OperationProbe {
            rebase: &self.rebase_store,
            memory: &self.rebase_memory,
            sequence: &self.sequence_store,
        }
    }

    /// Names the operation in progress (`None`: nothing is), for the undo recorder.
    fn marker(&self, repo: &git2::Repository) -> Option<String> {
        self.probe().marker(repo)
    }

    fn rebase_slot(&mut self) -> rebase::RebaseSlot<'_> {
        rebase::RebaseSlot {
            store: &self.rebase_store,
            memory: &mut self.rebase_memory,
        }
    }
}

/// What `acquire` got for a command.
enum LockOutcome {
    Held(StateGuard),
    /// The command doesn't lock, or the lock is unavailable: it runs as usual.
    Unlocked,
    /// Another holder keeps the lock: the command is refused, as nothing that locks runs
    /// without the lock (#233).
    Refused(BusyReply),
}

/// The undo bookkeeping `before` started for a command, which `after` ends.
struct UndoTurn {
    track: bool,
    aborts: bool,
    held: undo::HeldReplies,
}

impl<S, A> WorkerLoop<S, A>
where
    S: CredentialStore + Send + Sync + 'static,
    A: ForgeApi + Send + Sync + 'static,
{
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        repo_path: PathBuf,
        repo: git2::Repository,
        queue: Receiver<Command>,
        search_generation: SearchGeneration,
        credential_store: S,
        forge_api: A,
        pause: Option<PauseHook>,
        journal: Arc<crate::oplog::Journal>,
        lifecycle: Arc<super::lifecycle::Lifecycle>,
        trust: super::WorkspaceTrust,
    ) -> Self {
        let credential_service = Arc::new(CredentialService::new(credential_store));
        let background_memory = background_fetch::Memory::default();
        let pull_request_service = Arc::new(PullRequestService::new(forge_api));
        let undo_recorder = undo::UndoRecorder::open(&repo);
        let sequence_store = SequenceStore::open(&repo);
        let rebase_store = RebaseStore::open(&repo);
        let state_lock = state_lock::StateLock::open(&repo);
        Self {
            repo_path,
            repo,
            queue,
            deferred: VecDeque::new(),
            search_generation,
            walk_cache: git_core::graph::WalkCache::default(),
            credential_service,
            background_memory,
            pull_request_service,
            undo_recorder,
            operations: Operations {
                sequence_store,
                rebase_store,
                rebase_memory: gate::RebaseMemory::default(),
            },
            fast_forwarded: false,
            clean_merge: None,
            ahead_behind: git_core::ahead_behind::AheadBehindCache::default(),
            recent_authors: git_core::commit::RecentAuthorsCache::default(),
            stash_counts: git_core::stash::StashCountCache::default(),
            state_lock,
            logged_unavailable: false,
            contention: state_lock::Contention::default(),
            pause,
            journal,
            lifecycle,
            unlocked: None,
            trust,
        }
    }

    /// Runs the commands sent to this worker, one at a time, until every handle is gone or the
    /// worker is stopped (#965): a stopped worker runs no further command, and dropping the
    /// queue answers the rest `WorkerStopped`. The commands a transfer deferred come first.
    pub(super) fn run(mut self) {
        let lifecycle = Arc::clone(&self.lifecycle);
        // A checkout on this thread downloads the Git LFS files it lacks (#1470).
        git_core::lfs::set_thread_host(Some(Arc::new(crate::lfs::ServiceLfsHost::new(
            Arc::clone(&self.credential_service),
        ))));
        loop {
            let command = match self.deferred.pop_front() {
                Some(command) => command,
                None => match self.queue.recv() {
                    Ok(command) => command,
                    Err(_) => return,
                },
            };
            let Some(_running) = lifecycle.begin() else {
                return;
            };
            self.step(command);
        }
    }

    /// What a transfer borrows (see `read::Host`), and the credentials and background fetch
    /// memory it uses.
    fn transfer_parts(
        &mut self,
    ) -> (
        read::Host<'_>,
        &Arc<CredentialService<S>>,
        &background_fetch::Memory,
    ) {
        let host = read::Host {
            repo: &mut self.repo,
            queue: &self.queue,
            deferred: &mut self.deferred,
            state: read::ReadState {
                search_generation: &self.search_generation,
                walk_cache: &mut self.walk_cache,
                undo_recorder: &mut self.undo_recorder,
                operations: &self.operations,
                clean_merge: &self.clean_merge,
                ahead_behind: &mut self.ahead_behind,
                recent_authors: &mut self.recent_authors,
                stash_counts: &mut self.stash_counts,
            },
        };
        (host, &self.credential_service, &self.background_memory)
    }

    /// Runs one command, noted in the operation log unless it is a read (#887): from before the
    /// state lock is taken (so refusals are noted too) to after its undo entry. Then, once it
    /// answered, git's automatic maintenance where git runs it (#1438).
    pub(super) fn step(&mut self, mut command: Command) {
        read::reload_core_settings(&self.repo);
        let after = maintenance::after(&command);
        let outcome = match journal::Tracker::start(&self.journal, &mut command) {
            Some(tracker) => {
                git_core::process::record_runs(tracker.runs(), || self.run_step(command));
                Some(tracker.end())
            }
            None => {
                self.run_step(command);
                None
            }
        };
        let fast_forwarded = std::mem::take(&mut self.fast_forwarded);
        if maintenance::due(after, outcome, fast_forwarded) && self.trust.is_trusted() {
            maintenance::start(&self.repo);
        }
    }

    /// Runs one command: lock, undo bookkeeping and gate, the command itself, then the undo
    /// entry and the lock's release, then what the command does without the lock (#198).
    fn run_step(&mut self, mut command: Command) {
        if !self.trust.is_trusted() {
            if let Some(refusal) = restricted::refusal(&command, &self.repo) {
                if let Some(reply) = policy::reply_of(&mut command) {
                    reply.refuse(refusal);
                }
                return;
            }
        }
        let policy = policy::of(&command);
        // A command that can record an entry or end a paused operation holds the lock
        // from before `settle` until its `finish`, so no other holder ever sees "the
        // operation ended, but its entry isn't recorded yet". Reads never wait.
        let guard = match self.acquire(&policy) {
            LockOutcome::Held(guard) => Some(guard),
            LockOutcome::Unlocked => None,
            LockOutcome::Refused(busy) => {
                undo::reply_busy(&mut command, busy);
                return;
            }
        };
        // A worktree add replies after its unlocked checkout, which batches its own downloads.
        let batched = policy.locks_state && !matches!(command, Command::CreateWorktree { .. });
        let (mut command, turn) = self.before(command, policy, guard.as_ref());
        if batched {
            // A checkout's Git LFS downloads are made together once the command is done (#1529),
            // before its reply goes out, so the caller never sees the pointers.
            let mut held = undo::HeldReplies::default();
            undo::hold_reply(&mut command, &mut held);
            git_core::lfs::batch_checkouts(&|| false, || {
                self.dispatch(command, guard.as_ref());
            });
            held.release();
        } else {
            self.dispatch(command, guard.as_ref());
        }
        self.after(turn, guard);
        if let Some(checkout) = self.unlocked.take() {
            if let Some(pause) = &self.pause {
                pause.pause_here(PausePoint::Unlocked);
            }
            worktree::check_out(&self.repo_path, &mut self.repo, checkout);
        }
    }

    /// Takes the state lock for a command that locks state, logging the first unavailable lock
    /// and tracking contention.
    fn acquire(&mut self, policy: &CommandPolicy) -> LockOutcome {
        if !policy.locks_state {
            return LockOutcome::Unlocked;
        }
        let wait = self.contention.wait();
        if let Some(pause) = &self.pause {
            pause.record_lock_wait(wait);
        }
        match self.state_lock.acquire_with(wait, || {
            if let Some(pause) = &self.pause {
                pause.pause_here(PausePoint::LockWait);
            }
        }) {
            state_lock::Acquire::Held(guard) => {
                self.contention.held();
                LockOutcome::Held(guard)
            }
            state_lock::Acquire::Busy => {
                self.contention.busy();
                LockOutcome::Refused(policy.busy.unwrap_or(BusyReply::Repository))
            }
            state_lock::Acquire::Unavailable(error) => {
                if !self.logged_unavailable {
                    self.logged_unavailable = true;
                    log::warn!("undo history lock unavailable: {error}");
                }
                LockOutcome::Unlocked
            }
        }
    }

    /// Settles and begins the command's undo entry, holds its reply when it must wait for the
    /// entry, and gates it while an operation is paused.
    fn before(
        &mut self,
        mut command: Command,
        policy: CommandPolicy,
        guard: Option<&StateGuard>,
    ) -> (Command, UndoTurn) {
        // libgit2 keeps the index in memory and writes that copy out whole; git commands read
        // the file first. Re-read here (a stat call when nothing changed), so no command writes
        // over what another program staged since the last status read or undo snapshot (#1167).
        // A failure surfaces in the command itself.
        if let Ok(mut index) = self.repo.index() {
            let _ = index.read(false);
        }
        self.undo_recorder
            .settle(&self.repo, guard, || self.operations.marker(&self.repo));
        let plan = policy.undo;
        let track = plan.is_some() || self.undo_recorder.has_pending();
        let aborts = policy.aborts;
        let mut held = undo::HeldReplies::default();
        if track && policy.holds_reply {
            undo::hold_reply(&mut command, &mut held);
        }
        // While a cherry-pick/revert sequence or a rebase is stored, commands that would
        // move HEAD or rewrite the index under it are refused before git-core runs, with the
        // gate's reason; such a command records nothing.
        let gated = match self.operations.probe().gate_scope(&self.repo) {
            Some(scope) if policy.gate.refuses(&scope) => {
                command = gate::gate_during_operation(command, &policy.gate, &scope);
                true
            }
            _ => false,
        };
        if let Some(plan) = plan.filter(|_| !gated) {
            let marker = self.operations.marker(&self.repo);
            if let Some(refusal) = self
                .undo_recorder
                .begin(&self.repo, plan, marker.as_deref())
            {
                command = undo::refuse_unrecordable(command, refusal);
            }
        }
        let turn = UndoTurn {
            track,
            aborts,
            held,
        };
        (command, turn)
    }

    /// Finishes the command's undo entry, then releases the lock and the held reply.
    fn after(&mut self, turn: UndoTurn, guard: Option<StateGuard>) {
        if let Some(pause) = &self.pause {
            pause.pause_here(PausePoint::BeforeFinish);
        }
        if turn.track {
            self.undo_recorder.finish(
                &self.repo,
                guard.as_ref(),
                || self.operations.marker(&self.repo),
                turn.aborts,
            );
        }
        drop(guard);
        turn.held.release();
    }
}
