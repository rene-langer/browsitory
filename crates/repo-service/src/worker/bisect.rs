//! Bisect from the app (#1278): `git_core::bisect`, then `post-checkout` when HEAD moved.

use std::sync::mpsc::Sender;

use git_core::bisect::BisectMark;

use super::{Command, HookEvent, WorkerHandle};
use crate::wire::ErrorDto;

pub(super) fn start(
    _repo: &git2::Repository,
    _bad: String,
    _good: Option<String>,
    op: super::remote::TransferOp,
    _events: Sender<HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    op.clear();
    let _ = reply.send(Err("not implemented".into()));
}

pub(super) fn mark(
    _repo: &git2::Repository,
    _mark: BisectMark,
    _commit_id: String,
    op: super::remote::TransferOp,
    _events: Sender<HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    op.clear();
    let _ = reply.send(Err("not implemented".into()));
}

pub(super) fn reset(
    _repo: &git2::Repository,
    op: super::remote::TransferOp,
    _events: Sender<HookEvent>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    op.clear();
    let _ = reply.send(Err("not implemented".into()));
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
