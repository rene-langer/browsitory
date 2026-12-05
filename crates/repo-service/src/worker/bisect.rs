//! Bisect from the app (#1278): `git_core::bisect`, then `post-checkout` when HEAD moved.

use std::sync::mpsc::Sender;

use git_core::bisect::BisectMark;

use super::{Command, HookEvent, WorkerHandle};
use crate::wire::ErrorDto;

/// Runs `action`, then `post-checkout` when HEAD moved, reported and cancellable on `op`.
fn run(
    repo: &git2::Repository,
    op: super::remote::TransferOp,
    events: Sender<HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
    action: impl FnOnce() -> Result<(), git_core::bisect::BisectError>,
) {
    let before = super::hooks::head_oid(repo);
    let result = action().map_err(ErrorDto::from_error);
    if super::hooks::head_oid(repo) != before {
        super::hooks::run_post_checkout(repo, before, &op, events);
    }
    op.clear();
    let _ = reply.send(result);
}

pub(super) fn start(
    repo: &git2::Repository,
    bad: String,
    good: Option<String>,
    op: super::remote::TransferOp,
    events: Sender<HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    run(repo, op, events, reply, || {
        git_core::bisect::start(repo, &bad, good.as_deref())
    });
}

pub(super) fn mark(
    repo: &git2::Repository,
    mark: BisectMark,
    commit_id: String,
    op: super::remote::TransferOp,
    events: Sender<HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    run(repo, op, events, reply, || {
        git_core::bisect::mark(repo, mark, &commit_id)
    });
}

pub(super) fn reset(
    repo: &git2::Repository,
    op: super::remote::TransferOp,
    events: Sender<HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    run(repo, op, events, reply, || git_core::bisect::reset(repo));
}

impl WorkerHandle {
    /// Starts a bisect with `bad` (and `good`); `post-checkout` is reported on `events`
    /// (`HookSource::Checkout`) under a `bisect-<n>` id that `cancel_transfer` stops.
    pub fn bisect_start(
        &self,
        bad: String,
        good: Option<String>,
        events: Sender<HookEvent>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::BisectStart {
            bad,
            good,
            operation_id: self.cancelled.allocate("bisect"),
            events,
            reply,
        })
    }

    /// Marks `commit_id` good, bad or skipped; hooks as for `bisect_start`.
    pub fn bisect_mark(
        &self,
        mark: BisectMark,
        commit_id: String,
        events: Sender<HookEvent>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::BisectMark {
            mark,
            commit_id,
            operation_id: self.cancelled.allocate("bisect"),
            events,
            reply,
        })
    }

    /// Ends the bisect where it started; hooks as for `bisect_start`.
    pub fn bisect_reset(&self, events: Sender<HookEvent>) -> Result<(), ErrorDto> {
        self.request(|reply| Command::BisectReset {
            operation_id: self.cancelled.allocate("bisect"),
            events,
            reply,
        })
    }
}
