use crate::wire::ErrorDto;
use std::sync::mpsc::Sender;
use std::sync::Arc;

use git_core::remote::{
    CredentialProvider, PullOutcome, RemoteError, RemoteInfo, TransferOperation, TransferReporter,
    UpstreamInfo,
};

use super::transfer_thread::{self, TransferHost, Wait};
use super::{Command, ReadHandle, TransferEvent, WorkerHandle};
use crate::credentials::{CredentialService, CredentialStore};

pub(super) fn list(repo: &git2::Repository, reply: Sender<Result<Vec<RemoteInfo>, ErrorDto>>) {
    let _ = reply.send(git_core::remote::list_remotes(repo).map_err(ErrorDto::from_error));
}

pub(super) fn list_branches(
    repo: &git2::Repository,
    remote_name: String,
    reply: Sender<Result<Vec<String>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::remote::list_remote_branches(repo, &remote_name).map_err(ErrorDto::from_error),
    );
}

pub(super) fn current_upstream(
    repo: &git2::Repository,
    cache: &mut git_core::ahead_behind::AheadBehindCache,
    reply: Sender<Result<Option<UpstreamInfo>, ErrorDto>>,
) {
    let _ = reply
        .send(git_core::remote::current_upstream_cached(repo, cache).map_err(ErrorDto::from_error));
}

pub(super) fn add(
    repo: &git2::Repository,
    name: String,
    fetch_url: String,
    push_url: Option<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::remote::add_remote(repo, &name, &fetch_url, push_url.as_deref())
            .map_err(ErrorDto::from_error),
    );
}
pub(super) fn rename(
    repo: &git2::Repository,
    old_name: String,
    new_name: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::remote::rename_remote(repo, &old_name, &new_name).map_err(ErrorDto::from_error),
    );
}
pub(super) fn update_urls(
    repo: &git2::Repository,
    name: String,
    fetch_url: String,
    push_url: Option<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::remote::update_remote_urls(repo, &name, &fetch_url, push_url.as_deref())
            .map_err(ErrorDto::from_error),
    );
}
pub(super) fn upstreams(
    repo: &git2::Repository,
    cache: &mut git_core::ahead_behind::AheadBehindCache,
    name: String,
    reply: Sender<Result<Vec<UpstreamInfo>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::remote::remote_upstreams_cached(repo, &name, cache).map_err(ErrorDto::from_error),
    );
}
pub(super) fn auth_mode(
    repo: &git2::Repository,
    name: String,
    reply: Sender<Result<Option<git_core::remote::RemoteAuthMode>, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::remote::remote_auth_profile(repo, &name)
            .map_err(|_| "could not read remote authentication settings".into()),
    );
}
pub(super) fn save_https<S: CredentialStore>(
    repo: &git2::Repository,
    credentials: &CredentialService<S>,
    remote_name: String,
    username: String,
    token: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = git_core::remote::list_remotes(repo)
        .map_err(|_| ErrorDto::from("could not find remote"))
        .and_then(|remotes| {
            remotes
                .into_iter()
                .find(|remote| remote.name == remote_name)
                .ok_or_else(|| "could not find remote".into())
        })
        .and_then(|remote| {
            // A listed URL can show user information hidden as `***` (#1081).
            let url = git_core::remote::url_without_user_info(&remote.fetch_url);
            credentials
                .save_https(&url, &username, &token)
                .map_err(ErrorDto::from)
        });
    let _ = reply.send(result);
}
pub(super) fn forget_https<S: CredentialStore>(
    repo: &git2::Repository,
    credentials: &CredentialService<S>,
    remote_name: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = (|| {
        let profile = git_core::remote::remote_auth_profile(repo, &remote_name)
            .map_err(|_| "could not read remote authentication settings".to_string())?;
        let Some(git_core::remote::RemoteAuthMode::HttpsToken { username }) = profile else {
            return Ok(());
        };
        let remote = git_core::remote::list_remotes(repo)
            .map_err(|_| "could not find remote".to_string())?
            .into_iter()
            .find(|remote| remote.name == remote_name)
            .ok_or_else(|| "could not find remote".to_string())?;
        let url = git_core::remote::url_without_user_info(&remote.fetch_url);
        credentials
            .forget_https(&url, &username)
            .map_err(ErrorDto::from)
    })();
    let _ = reply.send(result);
}

/// Looks for the key `forget_https` deletes: the HTTPS profile's username under the fetch URL
/// without its user information. Any other profile has none.
pub(super) fn has_https<S: CredentialStore>(
    repo: &git2::Repository,
    credentials: &CredentialService<S>,
    remote_name: String,
    reply: Sender<Result<Option<bool>, ErrorDto>>,
) {
    let result = (|| -> Result<Option<bool>, ErrorDto> {
        let profile = git_core::remote::remote_auth_profile(repo, &remote_name)
            .map_err(|_| "could not read remote authentication settings".to_string())?;
        let Some(git_core::remote::RemoteAuthMode::HttpsToken { username }) = profile else {
            return Ok(Some(false));
        };
        let remote = git_core::remote::list_remotes(repo)
            .map_err(|_| "could not find remote".to_string())?
            .into_iter()
            .find(|remote| remote.name == remote_name)
            .ok_or_else(|| "could not find remote".to_string())?;
        let url = git_core::remote::url_without_user_info(&remote.fetch_url);
        Ok(credentials.has_https(&url, &username))
    })();
    let _ = reply.send(result);
}

pub(super) fn set_auth_mode(
    repo: &git2::Repository,
    remote_name: String,
    mode: git_core::remote::RemoteAuthMode,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::remote::set_remote_auth_profile(repo, &remote_name, mode)
            .map_err(|_| "could not configure remote authentication".into()),
    );
}

pub(super) fn remove(
    repo: &git2::Repository,
    name: String,
    clear_upstreams: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result = if clear_upstreams {
        git_core::remote::remove_remote_and_clear_upstreams(repo, &name)
    } else {
        git_core::remote::remove_remote(repo, &name)
    }
    .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn set_current_upstream(
    repo: &git2::Repository,
    remote_name: String,
    remote_branch: String,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let _ = reply.send(
        git_core::remote::set_current_upstream(repo, &remote_name, &remote_branch)
            .map_err(ErrorDto::from_error),
    );
}
pub(super) fn clear_current_upstream(repo: &git2::Repository, reply: Sender<Result<(), ErrorDto>>) {
    let _ =
        reply.send(git_core::remote::clear_current_upstream(repo).map_err(ErrorDto::from_error));
}

/// The per-operation state every cancellable operation carries: the ID the UI tracks the
/// operation by, and its registration in the shared registry a cancel request for that ID lands
/// in. Dropping it (with the command's other parts) ends the registration.
pub(super) struct TransferOp {
    pub(super) id: String,
    registered: super::cancel::OperationId,
}

impl TransferOp {
    pub(super) fn new(registered: super::cancel::OperationId) -> Self {
        Self {
            id: registered.as_str().to_string(),
            registered,
        }
    }

    /// Builds the closure `git-core` polls from inside its `git2` progress callbacks.
    ///
    /// Owns a clone of the shared registry and the operation's own ID, so the check stays valid
    /// for the whole (blocking) transfer without borrowing anything from the command loop.
    pub(super) fn cancel_check(&self) -> impl Fn() -> bool {
        let cancelled = self.registered.registry().clone();
        let operation_id = self.id.clone();
        move || cancelled.is_cancelled(&operation_id)
    }

    /// Forgets a cancel asked for so far, so a later step (such as a post hook) only honours a
    /// cancel asked for while it runs. The operation stays cancellable until dropped.
    pub(super) fn clear(&self) {
        self.registered.registry().reset(&self.id);
    }

    /// Ends the operation's registration and returns its ID, for its `Completed` event. Called
    /// before that event is sent, so whoever sees it (the "Fetch automatically" scheduler starting
    /// its next tick, a test) finds the worker idle (#567); a cancel for the ID is dropped from
    /// then on, as for any finished operation.
    pub(super) fn finish(self) -> String {
        let Self { id, registered } = self;
        drop(registered);
        id
    }
}

/// Runs a transfer the user started against `remote_name` on a helper thread, which the worker
/// gives up on when the user cancels while it is still connecting (`transfer_thread`, #547). Its
/// progress is sent as `op`'s.
fn on_helper<S, T, F>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: &str,
    op: &TransferOp,
    events: &Sender<TransferEvent>,
    transfer: F,
) -> Result<T, RemoteError>
where
    S: CredentialStore + Send + Sync + 'static,
    T: Send + 'static,
    F: FnOnce(
            &git2::Repository,
            &mut dyn CredentialProvider,
            &mut dyn TransferReporter,
            &dyn Fn() -> bool,
        ) -> Result<T, RemoteError>
        + Send
        + 'static,
{
    let wait = Wait {
        op,
        events,
        connect_limit: None,
        prompt: true,
    };
    transfer_thread::run(host, credentials, remote_name, wait, transfer)
}

/// Passes a fetch's progress on to `inner` and keeps the names of the tags it deleted (#1334):
/// no Undo brings them back, so the operation log names them; and what git's fetch would have
/// said (`notes`, #1437).
pub(super) struct PrunedTags<'a> {
    pub inner: &'a mut dyn TransferReporter,
    pub tags: Vec<String>,
    pub notes: Vec<String>,
}

impl TransferReporter for PrunedTags<'_> {
    fn report(&mut self, event: git_core::remote::TransferProgress) {
        self.inner.report(event);
    }
    fn connected(&mut self) -> bool {
        self.inner.connected()
    }
    fn writing(&mut self) -> bool {
        self.inner.writing()
    }
    fn clone_complete(&mut self) -> bool {
        self.inner.clone_complete()
    }
    fn pruned(&mut self, reference: &str) {
        if let Some(tag) = reference.strip_prefix("refs/tags/") {
            self.tags.push(tag.to_string());
        }
        self.inner.pruned(reference);
    }
    fn note(&mut self, text: &str) {
        self.notes.push(text.to_string());
        self.inner.note(text);
    }
}

/// What the operation log says of a fetch: the tags it deleted, then what git's fetch would have
/// said; `None` when there is neither.
pub(super) fn fetch_message(tags: Vec<String>, notes: Vec<String>) -> Option<String> {
    let lines: Vec<String> = pruned_tags_message(tags).into_iter().chain(notes).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// What the operation log says of a fetch that deleted `tags`; `None` when it deleted none.
fn pruned_tags_message(mut tags: Vec<String>) -> Option<String> {
    if tags.is_empty() {
        return None;
    }
    tags.sort();
    tags.dedup();
    Some(format!(
        "Deleted the tags the remote doesn't have: {}",
        tags.join(", ")
    ))
}

fn complete(
    events: &Sender<TransferEvent>,
    op: TransferOp,
    operation: TransferOperation,
    result: Result<(), git_core::remote::RemoteError>,
) {
    complete_noting(events, op, operation, result, None);
}

/// `complete`, with `noted` for the operation log when the transfer succeeded.
fn complete_noting(
    events: &Sender<TransferEvent>,
    op: TransferOp,
    operation: TransferOperation,
    result: Result<(), git_core::remote::RemoteError>,
    noted: Option<String>,
) {
    let hook_output = match &result {
        Err(git_core::remote::RemoteError::HookFailed { output, .. }) => Some(output.clone()),
        Err(git_core::remote::RemoteError::Hook(
            error @ git_core::hooks::HookError::Spawn { .. },
        )) => Some(git_core::hooks::spawn_failure_output(error)),
        _ => None,
    };
    super::journal::note_transfer(super::journal::TransferNote {
        error: result
            .as_ref()
            .err()
            .map(|error| error.transfer_error_kind()),
        message: match &result {
            Ok(()) => noted,
            Err(error) => Some(error.to_string()),
        },
        ..Default::default()
    });
    let _ = events.send(TransferEvent::Completed {
        operation_id: op.finish(),
        operation,
        error: result.err().map(|error| error.transfer_error_kind()),
        hook_output,
    });
}
#[allow(clippy::too_many_arguments)]
pub(super) fn fetch<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    background: &super::background_fetch::Memory,
    remote_name: String,
    prune: Option<bool>,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::Fetch,
    });
    let _ = reply.send(Ok(op.id.clone()));
    let name = remote_name.clone();
    let operation_id = op.id.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            let mut reporter = PrunedTags {
                inner: reporter,
                tags: Vec::new(),
                notes: Vec::new(),
            };
            git_core::remote::fetch_remote(
                repo,
                &name,
                prune,
                operation_id,
                provider,
                &mut reporter,
                cancel,
            )
            .map(|()| (reporter.tags, reporter.notes))
        },
    );
    if result.is_ok() {
        background.reachable(&remote_name);
    }
    let (result, noted) = match result {
        Ok((tags, notes)) => (Ok(()), fetch_message(tags, notes)),
        Err(error) => (Err(error), None),
    };
    complete_noting(&events, op, TransferOperation::Fetch, result, noted);
}
/// Fetch more history, full history or every branch of `remote_name` (#1319), reported as a
/// Fetch.
pub(super) fn fetch_history<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: String,
    history: git_core::remote::HistoryFetch,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::Fetch,
    });
    let _ = reply.send(Ok(op.id.clone()));
    let name = remote_name.clone();
    let operation_id = op.id.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::fetch_history(
                repo,
                &name,
                history,
                operation_id,
                provider,
                reporter,
                cancel,
            )
        },
    );
    complete(&events, op, TransferOperation::Fetch, result);
}
pub(super) fn pull<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<PullOutcome, ErrorDto>>,
) {
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::Pull,
    });
    let cancel = op.cancel_check();
    // git's pull into a branch without commits ("initial pull", #1366) runs no post-merge.
    let unborn = matches!(
        host.repo().head(),
        Err(error) if error.code() == git2::ErrorCode::UnbornBranch
    );
    let result = (|| -> Result<PullOutcome, git_core::remote::RemoteError> {
        let upstream = git_core::remote::current_upstream(host.repo())?
            .ok_or(git_core::remote::RemoteError::NoUpstream)?;
        // The fetch runs on a helper thread a cancel abandons while it connects (#547); the
        // merge then runs here, on the worker, as before. An upstream in this repository
        // (`remote = .`, #1407) has nothing to fetch.
        if upstream.remote_name != "." {
            let name = upstream.remote_name.clone();
            let branch = upstream.remote_branch.clone();
            let operation_id = op.id.clone();
            on_helper(
                host,
                credentials,
                &upstream.remote_name,
                &op,
                &events,
                move |repo, provider, reporter, cancel| {
                    // A merge ref no refspec maps goes into `FETCH_HEAD` (#1413).
                    git_core::remote::fetch_for_pull(
                        repo,
                        &name,
                        &branch,
                        operation_id,
                        provider,
                        reporter,
                        cancel,
                    )
                },
            )?;
        }
        let upstream = git_core::remote::current_upstream(host.repo())?
            .ok_or(git_core::remote::RemoteError::NoUpstream)?;
        git_core::remote::pull_after_fetch(
            host.repo(),
            &upstream.remote_name,
            &upstream.remote_branch,
        )
    })();
    // git runs post-merge after a pull that fast-forwarded. It runs on the pull's own operation:
    // the transfer panel shows it (`RunningHook`), and its Cancel stops only the hook; the pull's
    // outcome stands (#185). A Cancel pressed earlier (during the fetch) that came too late to
    // stop the pull is dropped first, so post-merge only honours a Cancel pressed while it runs.
    if !unborn && matches!(result, Ok(PullOutcome::FastForwarded { .. })) {
        op.clear();
        let installed = git_core::hooks::will_run(host.repo(), "post-merge").unwrap_or(false);
        if installed {
            let _ = events.send(TransferEvent::Progress(
                git_core::remote::TransferProgress {
                    operation_id: op.id.clone(),
                    operation: TransferOperation::Pull,
                    phase: git_core::remote::TransferPhase::RunningHook,
                    current: 0,
                    total: 0,
                    received_bytes: 0,
                    message: None,
                },
            ));
        }
        super::hooks::run_post_hook_reported(
            host.repo(),
            "post-merge",
            &["0"],
            &mut git_core::hooks::HookOptions {
                cancel: Some(&cancel),
                ..Default::default()
            },
        );
    }
    let error = result
        .as_ref()
        .err()
        .map(|error| error.transfer_error_kind());
    super::journal::note_transfer(super::journal::TransferNote {
        error,
        message: result.as_ref().err().map(ToString::to_string),
        ..Default::default()
    });
    let _ = reply.send(result.map_err(pull_error));
    let _ = events.send(TransferEvent::Completed {
        operation_id: op.finish(),
        operation: TransferOperation::Pull,
        error,
        hook_output: None,
    });
}

/// Fetches a pull request's head commit (#1348): a Fetch in the transfer panel, its outcome in
/// the reply. The reply's text is git-core's for the refusals that name only a ref or a branch
/// name, else a fixed one (a transport error may quote a URL).
pub(super) fn fetch_pull_request<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: String,
    checkout: crate::pull_requests::PullRequestCheckout,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<git_core::remote::PullRequestHead, ErrorDto>>,
) {
    let Some(source) = checkout.source(host.repo(), &remote_name) else {
        let _ = reply.send(Err(ErrorDto::new(
            crate::wire::ErrorKind::Other,
            format!(
                "Browsitory can't tell which repository pull request #{} comes from.",
                checkout.number
            ),
        )));
        op.finish();
        return;
    };
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::Fetch,
    });
    let name = remote_name.clone();
    let operation_id = op.id.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::fetch_pull_request(
                repo,
                &name,
                &source,
                operation_id,
                provider,
                reporter,
                cancel,
            )
        },
    );
    let error_reply = |error: &RemoteError| match error {
        RemoteError::MissingRemoteRef(_)
        | RemoteError::InvalidBranchName(_)
        | RemoteError::Cancelled => {
            ErrorDto::new(crate::wire::ErrorKind::of_error(error), error.to_string())
        }
        _ => ErrorDto::new(
            crate::wire::ErrorKind::Other,
            "Couldn't fetch the pull request. Check the remote and your connection, then try \
             again.",
        ),
    };
    let reply_result = result.as_ref().map(Clone::clone).map_err(error_reply);
    complete(&events, op, TransferOperation::Fetch, result.map(|_| ()));
    let _ = reply.send(reply_result);
}

pub(super) fn pull_defaults(
    repo: &git2::Repository,
    reply: Sender<Result<Option<git_core::remote::PullStrategy>, ErrorDto>>,
) {
    let _ = reply.send(Ok(git_core::remote::pull_defaults(repo)));
}

/// What a failed pull says: git-core's own text for the refusals and errors whose text is
/// static or names only a path in the work tree, [`ErrorDto::pull_failed`] for anything else (a
/// transport error may quote a URL with credentials).
fn pull_error(error: git_core::remote::RemoteError) -> ErrorDto {
    match error {
        git_core::remote::RemoteError::DirtyWorktree { .. }
        | git_core::remote::RemoteError::NoUpstream
        // Names only the remote and the branch (#1407).
        | git_core::remote::RemoteError::UpstreamNotTracked { .. }
        | git_core::remote::RemoteError::CheckoutConflict
        | git_core::remote::RemoteError::LinkedFolder(_)
        | git_core::remote::RemoteError::CaseCollision(_)
        // Names only the setting and libgit2's parse error (#225).
        | git_core::remote::RemoteError::CaseConfig(_)
        | git_core::remote::RemoteError::DetachedHead
        | git_core::remote::RemoteError::UnbornWithStagedChanges
        // git's words, naming the commit by its short id (#1440).
        | git_core::remote::RemoteError::Unverified(_)
        // A file another program holds open; the pull was rolled back (#321).
        | git_core::remote::RemoteError::HeldOpen(_)
        // The submodules' paths and errors, as Update all says them (#1403).
        | git_core::remote::RemoteError::SubmodulesNotUpdated(_)
        // Static text (#1411).
        | git_core::remote::RemoteError::SubmoduleCommits(_)
        // Static, secret-free text: the user asked for this by pressing Cancel.
        | git_core::remote::RemoteError::Cancelled => ErrorDto::from_error(error),
        _ => ErrorDto::pull_failed(),
    }
}

/// Refuses a current-branch push before any transfer starts when `push.default` does not settle
/// its target, or the remote's push refspecs don't push the branch (#1325; the frontend then
/// offers "Push to…"); the reply carries git-core's static, secret-free message. Other
/// resolution errors are left to the transfer itself to report.
fn unresolved_push_target(repo: &git2::Repository, remote_name: &str) -> Option<String> {
    match git_core::remote::current_push_target(repo, remote_name) {
        Ok(git_core::remote::PushTarget::NotPushed {
            remote,
            local_branch,
        }) => Some(
            git_core::remote::RemoteError::PushRefspecSkipsBranch {
                remote,
                local_branch,
            }
            .to_string(),
        ),
        Ok(git_core::remote::PushTarget::NeedsChoice {
            remote,
            local_branch,
        }) => Some(
            git_core::remote::RemoteError::PushTargetNeedsChoice {
                remote,
                local_branch,
            }
            .to_string(),
        ),
        _ => None,
    }
}
/// Refuses a branch push before any transfer starts when `push.recurseSubmodules` would refuse
/// it (#1442): a bad setting, `check` finding submodule commits on no remote, or a submodule
/// `on-demand` can't push to. The push itself refuses the same once its `pre-push` ran; refusing
/// here says why. The message names only settings, submodule paths, a remote and a branch.
fn submodule_refusal(
    repo: &git2::Repository,
    remote_name: &str,
    push: git_core::push_submodules::SubmodulePush<'_>,
) -> Option<String> {
    git_core::push_submodules::refusal(repo, remote_name, push).map(|error| error.to_string())
}

pub(super) fn push_current<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: String,
    no_verify: bool,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let refusal = unresolved_push_target(host.repo(), &remote_name).or_else(|| {
        submodule_refusal(
            host.repo(),
            &remote_name,
            git_core::push_submodules::SubmodulePush::CurrentBranch,
        )
    });
    if let Some(message) = refusal {
        op.clear();
        let error = ErrorDto::from(message);
        super::journal::note_refused(&error);
        let _ = reply.send(Err(error));
        return;
    }
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::PushBranch,
    });
    let _ = reply.send(Ok(op.id.clone()));
    super::hooks::log_skipped_pre_push(host.repo(), no_verify);
    let name = remote_name.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::push_current_branch(
                repo, &name, no_verify, provider, reporter, cancel,
            )
        },
    );
    complete(&events, op, TransferOperation::PushBranch, result);
}
/// What force pushing the current branch to `remote_name` would replace (#1493), read-only.
pub(super) fn force_push_preview(
    repo: &git2::Repository,
    remote_name: String,
    reply: Sender<Result<git_core::force_push::ForcePushPreview, ErrorDto>>,
) {
    let _ = reply.send(
        git_core::force_push::force_push_preview(repo, &remote_name).map_err(ErrorDto::from_error),
    );
}

// Mirrors its `Command` variant field for field.
#[allow(clippy::too_many_arguments)]
pub(super) fn force_push_branch<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: String,
    no_verify: bool,
    leases: Vec<git_core::force_push::ShownLease>,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    // A lease that moved since the confirmation, or a remote commit never integrated locally
    // (git's --force-if-includes), refuses before any transfer starts (#1493).
    let refusal = unresolved_push_target(host.repo(), &remote_name)
        .or_else(|| {
            git_core::force_push::check_shown(host.repo(), &remote_name, &leases)
                .err()
                .map(|error| error.to_string())
        })
        .or_else(|| {
            submodule_refusal(
                host.repo(),
                &remote_name,
                git_core::push_submodules::SubmodulePush::CurrentBranch,
            )
        });
    if let Some(message) = refusal {
        op.clear();
        let error = ErrorDto::from(message);
        super::journal::note_refused(&error);
        let _ = reply.send(Err(error));
        return;
    }
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::ForcePushBranch,
    });
    let _ = reply.send(Ok(op.id.clone()));
    super::hooks::log_skipped_pre_push(host.repo(), no_verify);
    let name = remote_name.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::force_push::force_push_as_shown(
                repo, &name, no_verify, &leases, provider, reporter, cancel,
            )
        },
    );
    complete(&events, op, TransferOperation::ForcePushBranch, result);
}
#[allow(clippy::too_many_arguments)]
pub(super) fn push_tags<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: String,
    names: Vec<String>,
    no_verify: bool,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::PushTags,
    });
    let _ = reply.send(Ok(op.id.clone()));
    super::hooks::log_skipped_pre_push(host.repo(), no_verify);
    let name = remote_name.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::push_tags(repo, &name, &names, no_verify, provider, reporter, cancel)
        },
    );
    complete(&events, op, TransferOperation::PushTags, result);
}

/// What a `PushCommit` command pushes (#1398), grouped to keep the handler at a readable arity.
pub(super) struct CommitPush {
    pub(super) remote_name: String,
    pub(super) commit_id: String,
    pub(super) remote_branch: Option<String>,
    pub(super) no_verify: bool,
}

pub(super) fn push_commit<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    push: CommitPush,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::PushCommit,
    });
    let _ = reply.send(Ok(op.id.clone()));
    super::hooks::log_skipped_pre_push(host.repo(), push.no_verify);
    let CommitPush {
        remote_name,
        commit_id,
        remote_branch,
        no_verify,
    } = push;
    let name = remote_name.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::push_commit(
                repo,
                &name,
                &commit_id,
                remote_branch.as_deref(),
                no_verify,
                provider,
                reporter,
                cancel,
            )
        },
    );
    complete(&events, op, TransferOperation::PushCommit, result);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_notes<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: String,
    no_verify: bool,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::PushNotes,
    });
    let _ = reply.send(Ok(op.id.clone()));
    super::hooks::log_skipped_pre_push(host.repo(), no_verify);
    let name = remote_name.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::push_notes(repo, &name, no_verify, provider, reporter, cancel)
        },
    );
    complete(&events, op, TransferOperation::PushNotes, result);
}

/// What a `PushBranch` command pushes, grouped to keep the handler at a readable arity.
pub(super) struct PushTarget {
    pub(super) remote_name: String,
    pub(super) local_branch: String,
    pub(super) remote_branch: String,
    pub(super) set_upstream: bool,
    pub(super) no_verify: bool,
}

pub(super) fn push_branch<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    target: PushTarget,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let push = git_core::push_submodules::SubmodulePush::Branch {
        local: &target.local_branch,
        remote: &target.remote_branch,
    };
    if let Some(message) = submodule_refusal(host.repo(), &target.remote_name, push) {
        op.clear();
        let error = ErrorDto::from(message);
        super::journal::note_refused(&error);
        let _ = reply.send(Err(error));
        return;
    }
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::PushBranch,
    });
    let _ = reply.send(Ok(op.id.clone()));
    super::hooks::log_skipped_pre_push(host.repo(), target.no_verify);
    let remote_name = target.remote_name.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::push_branch(
                repo,
                &target.remote_name,
                &target.local_branch,
                &target.remote_branch,
                target.set_upstream,
                target.no_verify,
                provider,
                reporter,
                cancel,
            )
        },
    );
    complete(&events, op, TransferOperation::PushBranch, result);
}
#[allow(clippy::too_many_arguments)]
pub(super) fn delete_remote_branch<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: String,
    branch_name: String,
    no_verify: bool,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::DeleteRemoteBranch,
    });
    let _ = reply.send(Ok(op.id.clone()));
    super::hooks::log_skipped_pre_push(host.repo(), no_verify);
    let name = remote_name.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::delete_remote_branch(
                repo,
                &name,
                &branch_name,
                no_verify,
                provider,
                reporter,
                cancel,
            )
        },
    );
    complete(&events, op, TransferOperation::DeleteRemoteBranch, result);
}
#[allow(clippy::too_many_arguments)]
pub(super) fn delete_remote_tag<S: CredentialStore + Send + Sync + 'static>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: String,
    tag_name: String,
    no_verify: bool,
    op: TransferOp,
    events: Sender<TransferEvent>,
    reply: Sender<Result<String, ErrorDto>>,
) {
    let _ = events.send(TransferEvent::Started {
        operation_id: op.id.clone(),
        operation: TransferOperation::DeleteRemoteTag,
    });
    let _ = reply.send(Ok(op.id.clone()));
    super::hooks::log_skipped_pre_push(host.repo(), no_verify);
    let name = remote_name.clone();
    let result = on_helper(
        host,
        credentials,
        &remote_name,
        &op,
        &events,
        move |repo, provider, reporter, cancel| {
            git_core::remote::delete_remote_tag(
                repo, &name, &tag_name, no_verify, provider, reporter, cancel,
            )
        },
    );
    complete(&events, op, TransferOperation::DeleteRemoteTag, result);
}

impl WorkerHandle {
    pub fn fetch_remote(
        &self,
        remote_name: String,
        prune: Option<bool>,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("fetch");
        self.request(|reply| Command::FetchRemote {
            remote_name,
            prune,
            history: None,
            operation_id,
            events,
            reply,
        })
    }
    /// Fetch more history, full history or every branch of `remote_name` (#1319): a Fetch as
    /// far as progress, cancel and the transfer panel go.
    pub fn fetch_history(
        &self,
        remote_name: String,
        history: git_core::remote::HistoryFetch,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("fetch");
        self.request(|reply| Command::FetchRemote {
            remote_name,
            prune: None,
            history: Some(history),
            operation_id,
            events,
            reply,
        })
    }
    pub fn fetch_all_remotes(
        &self,
        prune: Option<bool>,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("fetch-all");
        self.request(|reply| Command::FetchAllRemotes {
            prune,
            background: None,
            operation_id,
            events,
            reply,
        })
    }
    /// Starts a quiet Fetch all for the "Fetch automatically" setting, every `interval_minutes`,
    /// reported as `TransferOperation::BackgroundFetch`. Returns `None`, without queueing
    /// anything, while any cancellable operation of this worker is queued or running (a fetch,
    /// pull or push, a commit, merge, checkout and the rest that `CancelRegistry` tracks): a
    /// background fetch never overlaps a manual fetch, another background fetch or a mutation,
    /// whichever tab or spelling of the repository started it. Like every fetch it records no
    /// undo entry. A remote still connecting never holds the worker past a cancel, and a remote
    /// that can't be reached backs off (see `background_fetch`).
    pub fn background_fetch(
        &self,
        prune: Option<bool>,
        interval_minutes: u32,
        events: Sender<TransferEvent>,
    ) -> Result<Option<String>, ErrorDto> {
        self.background_fetch_with(
            super::background_fetch::BackgroundFetchOptions::new(prune, interval_minutes),
            events,
        )
    }

    pub(super) fn background_fetch_with(
        &self,
        options: super::background_fetch::BackgroundFetchOptions,
        events: Sender<TransferEvent>,
    ) -> Result<Option<String>, ErrorDto> {
        let Some(operation_id) = self.cancelled.allocate_if_idle("background-fetch") else {
            return Ok(None);
        };
        self.request(|reply| Command::FetchAllRemotes {
            prune: options.prune,
            background: Some(options),
            operation_id,
            events,
            reply,
        })
        .map(Some)
    }
    pub fn push_branch(
        &self,
        remote_name: String,
        local_branch: String,
        remote_branch: String,
        set_upstream: bool,
        no_verify: bool,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("push");
        self.request(|reply| Command::PushBranch {
            remote_name,
            local_branch,
            remote_branch,
            set_upstream,
            no_verify,
            operation_id,
            events,
            reply,
        })
    }
    pub fn delete_remote_branch(
        &self,
        remote_name: String,
        branch_name: String,
        no_verify: bool,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("delete-remote");
        self.request(|reply| Command::DeleteRemoteBranch {
            remote_name,
            branch_name,
            no_verify,
            operation_id,
            events,
            reply,
        })
    }
    pub fn delete_remote_tag(
        &self,
        remote_name: String,
        tag_name: String,
        no_verify: bool,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("delete-remote");
        self.request(|reply| Command::DeleteRemoteTag {
            remote_name,
            tag_name,
            no_verify,
            operation_id,
            events,
            reply,
        })
    }
    pub fn pull_current_upstream(
        &self,
        events: Sender<TransferEvent>,
    ) -> Result<PullOutcome, ErrorDto> {
        let operation_id = self.cancelled.allocate("pull");
        self.request(|reply| Command::PullCurrentUpstream {
            operation_id,
            events,
            reply,
        })
    }
    pub fn push_current_branch(
        &self,
        remote_name: String,
        no_verify: bool,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("push");
        self.request(|reply| Command::PushCurrentBranch {
            remote_name,
            no_verify,
            operation_id,
            events,
            reply,
        })
    }
    /// `leases`: what the confirmation showed for each remote branch (see `force_push_preview`);
    /// refused when one moved since, or when its commits were never on the local branch (#1493).
    pub fn force_push_current_branch(
        &self,
        remote_name: String,
        no_verify: bool,
        leases: Vec<git_core::force_push::ShownLease>,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("force-push");
        self.request(|reply| Command::ForcePushCurrentBranch {
            remote_name,
            no_verify,
            leases,
            operation_id,
            events,
            reply,
        })
    }
    pub fn push_tags(
        &self,
        remote_name: String,
        names: Vec<String>,
        no_verify: bool,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("push");
        self.request(|reply| Command::PushTags {
            remote_name,
            names,
            no_verify,
            operation_id,
            events,
            reply,
        })
    }
    /// Pushes the commit `commit_id` to `remote_branch` on `remote_name`, or without one to where
    /// Push sends the current branch (#1398); the local branch stays.
    pub fn push_commit(
        &self,
        remote_name: String,
        commit_id: String,
        remote_branch: Option<String>,
        no_verify: bool,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("push");
        self.request(|reply| Command::PushCommit {
            remote_name,
            commit_id,
            remote_branch,
            no_verify,
            operation_id,
            events,
            reply,
        })
    }
    /// Pushes the notes ref to the same ref on `remote_name` (#1377).
    pub fn push_notes(
        &self,
        remote_name: String,
        no_verify: bool,
        events: Sender<TransferEvent>,
    ) -> Result<String, ErrorDto> {
        let operation_id = self.cancelled.allocate("push");
        self.request(|reply| Command::PushNotes {
            remote_name,
            no_verify,
            operation_id,
            events,
            reply,
        })
    }
    pub fn save_https_credential(
        &self,
        remote_name: String,
        username: String,
        token: String,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::SaveHttpsCredential {
            remote_name,
            username,
            token,
            reply,
        })
    }
    /// Whether the credential Forget would delete is saved (#1031); `None` when that can't be
    /// told without the OS store possibly asking to unlock it (`CredentialService::has_https`).
    pub fn has_https_credential(&self, remote_name: String) -> Result<Option<bool>, ErrorDto> {
        self.request(|reply| Command::HasHttpsCredential { remote_name, reply })
    }
    pub fn forget_https_credential(&self, remote_name: String) -> Result<(), ErrorDto> {
        self.request(|reply| Command::ForgetHttpsCredential { remote_name, reply })
    }
    pub fn set_remote_auth_mode(
        &self,
        remote_name: String,
        mode: git_core::remote::RemoteAuthMode,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::SetRemoteAuthMode {
            remote_name,
            mode,
            reply,
        })
    }
    pub fn add_remote(
        &self,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::AddRemote {
            name,
            fetch_url,
            push_url,
            reply,
        })
    }
    pub fn rename_remote(&self, old_name: String, new_name: String) -> Result<(), ErrorDto> {
        self.request(|reply| Command::RenameRemote {
            old_name,
            new_name,
            reply,
        })
    }
    pub fn update_remote_urls(
        &self,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::UpdateRemoteUrls {
            name,
            fetch_url,
            push_url,
            reply,
        })
    }
    pub fn remove_remote(&self, name: String, clear_upstreams: bool) -> Result<(), ErrorDto> {
        self.request(|reply| Command::RemoveRemote {
            name,
            clear_upstreams,
            reply,
        })
    }
    pub fn set_current_upstream(
        &self,
        remote_name: String,
        remote_branch: String,
    ) -> Result<(), ErrorDto> {
        self.request(|reply| Command::SetCurrentUpstream {
            remote_name,
            remote_branch,
            reply,
        })
    }
    pub fn clear_current_upstream(&self) -> Result<(), ErrorDto> {
        self.request(|reply| Command::ClearCurrentUpstream { reply })
    }
}

impl ReadHandle {
    /// What force pushing the current branch to `remote_name` would replace (#1493).
    pub fn force_push_preview(
        &self,
        remote_name: String,
    ) -> Result<git_core::force_push::ForcePushPreview, ErrorDto> {
        self.read(|reply| Command::GetForcePushPreview { remote_name, reply })
    }
    /// The pull strategy the current branch's git config sets, if any (#652).
    pub fn pull_defaults(&self) -> Result<Option<git_core::remote::PullStrategy>, ErrorDto> {
        self.read(|reply| Command::GetPullDefaults { reply })
    }
    pub fn list_remotes(&self) -> Result<Vec<RemoteInfo>, ErrorDto> {
        self.read(|reply| Command::ListRemotes { reply })
    }
    pub fn list_remote_branches(&self, remote_name: String) -> Result<Vec<String>, ErrorDto> {
        self.read(|reply| Command::ListRemoteBranches { remote_name, reply })
    }
    pub fn get_current_upstream(&self) -> Result<Option<UpstreamInfo>, ErrorDto> {
        self.read(|reply| Command::GetCurrentUpstream { reply })
    }
    pub fn get_remote_upstreams(&self, name: String) -> Result<Vec<UpstreamInfo>, ErrorDto> {
        self.read(|reply| Command::GetRemoteUpstreams { name, reply })
    }
    pub fn get_remote_auth_mode(
        &self,
        name: String,
    ) -> Result<Option<git_core::remote::RemoteAuthMode>, ErrorDto> {
        self.read(|reply| Command::GetRemoteAuthMode { name, reply })
    }
}

impl WorkerHandle {
    /// Fetches a pull request's head commit from `remote_name` (#1348), reported as a Fetch.
    pub fn fetch_pull_request(
        &self,
        remote_name: String,
        checkout: crate::pull_requests::PullRequestCheckout,
        events: Sender<TransferEvent>,
    ) -> Result<git_core::remote::PullRequestHead, ErrorDto> {
        let operation_id = self.cancelled.allocate("fetch");
        self.request(|reply| Command::FetchPullRequest {
            remote_name,
            checkout,
            operation_id,
            events,
            reply,
        })
    }

    /// Makes or updates the local branch of pull request `number` at `commit_id` (#1348).
    pub fn set_pull_request_branch(
        &self,
        number: u64,
        source_branch: String,
        commit_id: String,
        upstream: Option<(String, String)>,
        reset: bool,
    ) -> Result<crate::pull_requests::PullRequestBranchOutcome, ErrorDto> {
        self.request(|reply| Command::SetPullRequestBranch {
            number,
            source_branch,
            commit_id,
            upstream,
            reset,
            reply,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::pull_error;
    use crate::credentials::CredentialStoreError;
    use crate::wire::{ErrorDto, ErrorKind};

    /// Answers each question with `answer` and counts the pruned refs it hears of.
    struct Asked {
        answer: bool,
        pruned: usize,
    }
    impl git_core::remote::TransferReporter for Asked {
        fn report(&mut self, _event: git_core::remote::TransferProgress) {}
        fn connected(&mut self) -> bool {
            self.answer
        }
        fn writing(&mut self) -> bool {
            self.answer
        }
        fn clone_complete(&mut self) -> bool {
            self.answer
        }
        fn pruned(&mut self, _reference: &str) {
            self.pruned += 1;
        }
    }

    /// The wrapper that keeps a fetch's pruned tags (#1334) passes every answer of the reporter
    /// it wraps on, so a cancel while connecting or before writing still stops the fetch.
    #[test]
    fn pruned_tags_passes_the_wrapped_reporter_s_answers_on() {
        use git_core::remote::TransferReporter;
        for answer in [false, true] {
            let mut inner = Asked { answer, pruned: 0 };
            let mut wrapper = super::PrunedTags {
                inner: &mut inner,
                tags: Vec::new(),
                notes: Vec::new(),
            };
            assert_eq!(wrapper.connected(), answer);
            assert_eq!(wrapper.writing(), answer);
            assert_eq!(wrapper.clone_complete(), answer);
            wrapper.pruned("refs/tags/v1");
            wrapper.pruned("refs/remotes/origin/gone");
            assert_eq!(wrapper.tags, ["v1"]);
            assert_eq!(inner.pruned, 2);
        }
    }

    /// A pull stopped at a file another program holds open names it (#321), not "pull failed".
    #[test]
    fn a_pull_stopped_at_a_held_file_says_so() {
        let error = git_core::remote::RemoteError::HeldOpen(git_core::HeldOpen {
            path: "d/f.txt".to_string(),
            during: git_core::HeldDuring::RolledBack,
        });

        assert_eq!(
            pull_error(error).message,
            "'d/f.txt' is open in another program. Close it, then try again."
        );
    }

    /// A pull stopped at an unreadable `core.ignorecase` says so (#225), not "pull failed".
    #[test]
    fn a_pull_stopped_at_an_unreadable_ignorecase_says_so() {
        let error = git_core::remote::RemoteError::CaseConfig(git_core::CaseConfigUnreadable(
            "failed to parse 'maybe' as a boolean".to_string(),
        ));

        assert_eq!(
            pull_error(error).message,
            "Can't read core.ignorecase from the Git config: failed to parse 'maybe' as a \
             boolean. Set it to true or false (or remove it), then try again."
        );
    }

    #[test]
    fn a_credential_store_failure_keeps_the_backend_diagnostic() {
        let error =
            CredentialStoreError::Keychain("CredWrite failed with Windows error 1312".to_owned());

        let error = ErrorDto::from(error);

        assert_eq!(
            error.message,
            "credential keychain failure: CredWrite failed with Windows error 1312"
        );
        assert_eq!(error.kind, ErrorKind::CredentialStoreFailure);
    }

    /// #496: a cancelled pull answers `Cancelled`, so the frontend leaves it to the pull's
    /// terminal transfer event ("Pull cancelled."); a refused one `DirtyWorktree`; a transport
    /// failure `PullFailed`, without its text.
    #[test]
    fn a_pull_error_has_its_kind() {
        use git_core::remote::RemoteError;
        assert_eq!(
            pull_error(RemoteError::Cancelled).kind,
            ErrorKind::Cancelled
        );
        assert_eq!(
            pull_error(RemoteError::DirtyWorktree {
                paths: vec!["notes.txt".into()]
            })
            .kind,
            ErrorKind::DirtyWorktree
        );
        assert_eq!(pull_error(RemoteError::NoUpstream).kind, ErrorKind::Other);
        let failed = pull_error(RemoteError::Git(git2::Error::from_str(
            "https://user:secret@example.com/repo.git: 403",
        )));
        assert_eq!(failed, ErrorDto::pull_failed());
    }
}
