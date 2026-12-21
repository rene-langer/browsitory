//! Fetches, pulls and pushes run so that a remote that doesn't answer never holds the worker
//! past a cancel (#462 for the background fetch, #547 for the transfers the user starts, #1064
//! for a transfer that stalls after connecting).
//!
//! A transfer blocked connecting (an unreachable host, a VPN that is down, a server that accepts
//! and never answers) calls none of libgit2's progress callbacks, and neither does one whose
//! connection went silent after connecting (Wi-Fi changed, the laptop slept), so the cancel side
//! channel (`CancelRegistry`) can't reach either. The transfer therefore runs on a helper thread
//! with its own `Repository`, and the worker waits for it, polling. While the helper is still
//! connecting, the worker gives up on it when the user cancels (or, for a background fetch, when
//! it has been connecting too long); once connected, when the user's cancel goes unanswered for
//! `STALLED_CANCEL_GRACE` (a transfer that still receives answers it at its next callback). The
//! helper is abandoned, not stopped: it stays blocked until its socket fails (libgit2's server
//! timeout, `git_core::repo::SERVER_TIMEOUT`, or the operating system), but it writes nothing
//! that other commands see, because a fetch or push only downloads, sends, runs `pre-push` and
//! updates references after `TransferReporter::connected`, and only writes after
//! `TransferReporter::writing`, both of which answer `false` once the worker gave up. A fetch
//! may have renamed a downloaded pack into place by then, which no reference names. Once a
//! transfer writes (a fetch updating references, any push past connecting), the worker waits for
//! it whatever happens; a cancel then reaches it through the callbacks, if at all.
//!
//! The worker waits for the helper unless it gave up on it, so the helper's writes never overlap
//! another command's. While it waits, its own `Repository` is idle, so it serves the read lane's
//! commands on it (`TransferHost::serve_read`, #734): they only read, and the helper's writes (a
//! new pack renamed into place, then remote-tracking refs) never leave a ref naming a missing
//! object. Everything else still waits for the transfer.
use std::sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use git_core::remote::{CredentialProvider, RemoteError, TransferProgress, TransferReporter};

use super::remote::TransferOp;
use super::TransferEvent;
use crate::credentials::{CredentialService, CredentialStore, RemoteCredentialProvider};
use crate::progress_throttle::ProgressThrottle;

/// How often the worker looks at a connecting helper.
const POLL: Duration = Duration::from_millis(25);

/// How long a transfer that connected (or a clone, #1159) may leave the user's cancel unanswered
/// before the worker gives up on it as stalled (#1064).
pub(crate) const STALLED_CANCEL_GRACE: Duration = Duration::from_secs(2);

/// What the worker lends a transfer: its repository, and the queued reads it serves while it
/// waits (see the module docs).
pub(super) trait TransferHost {
    fn repo(&mut self) -> &mut git2::Repository;
    /// Runs the next queued read-lane command, if there is one: `true` when one ran.
    fn serve_read(&mut self) -> bool;
}

/// How the worker waits for one transfer.
pub(super) struct Wait<'a> {
    /// The operation the transfer runs under: its cancel, and the ID its progress is sent with.
    pub(super) op: &'a TransferOp,
    /// Where the transfer's progress goes, stamped with `op`'s ID.
    pub(super) events: &'a Sender<TransferEvent>,
    /// How long it may take to connect before the worker gives up on it, as
    /// `RemoteError::Unreachable`. `None` (the transfers the user starts) waits for the operating
    /// system to give up on the connection (libgit2's connect timeout is left alone).
    pub(super) connect_limit: Option<Duration>,
    /// `false` for a background fetch: HTTPS tokens are read without making the OS credential
    /// store prompt (see `CredentialSession`).
    pub(super) prompt: bool,
}

/// Runs `transfer` against `remote_name` on a helper thread and waits for it (see the module
/// docs), serving `host`'s reads meanwhile. The helper opens its own `Repository` and credential
/// provider for the remote; the transfer gets them, a reporter whose progress the worker passes
/// on, and the cancel to poll.
///
/// A cancel while the transfer is still connecting is `RemoteError::Cancelled` at once, a connect
/// that outlasts `connect_limit` `RemoteError::Unreachable`, and a cancel a connected transfer
/// leaves unanswered for `STALLED_CANCEL_GRACE` `RemoteError::Cancelled`; the abandoned helper
/// writes nothing.
pub(super) fn run<S, T, F>(
    host: &mut dyn TransferHost,
    credentials: &Arc<CredentialService<S>>,
    remote_name: &str,
    wait: Wait<'_>,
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
    let phase = SharedPhase(Arc::new(Mutex::new(Phase::Connecting(Instant::now()))));
    let user_cancel = wait.op.cancel_check();
    let (tx, rx) = mpsc::channel();
    let spawned = {
        // The work tree when there is one, so the helper opens the repository the worker did
        // (its `pre-push` runs there, as on the worker).
        let repo = host.repo();
        let path = repo.workdir().unwrap_or_else(|| repo.path()).to_path_buf();
        let credentials = Arc::clone(credentials);
        let remote_name = remote_name.to_string();
        let prompt = wait.prompt;
        let phase = phase.clone();
        let user_cancel = wait.op.cancel_check();
        // The step's program log (the operation log, #887): `pre-push` runs on the helper.
        let runs = git_core::process::current_run_log().unwrap_or_default();
        std::thread::Builder::new()
            .name("transfer".to_string())
            .spawn(move || {
                git_core::process::record_runs(&runs, || {
                    // A push uploads its Git LFS objects, a pull's checkout downloads (#1470).
                    git_core::lfs::set_thread_host(Some(Arc::new(
                        crate::lfs::ServiceLfsHost::new(Arc::clone(&credentials)),
                    )));
                    let cancel = || helper_cancelled(&phase, &user_cancel);
                    let mut reporter = HelperReporter {
                        messages: tx.clone(),
                        phase: phase.clone(),
                    };
                    let result = git2::Repository::open(&path)
                        .map_err(RemoteError::from)
                        .and_then(|repo| {
                            let profile =
                                git_core::remote::remote_auth_profile(&repo, &remote_name)?;
                            let mut provider = if prompt {
                                RemoteCredentialProvider::new(&credentials, profile)
                            } else {
                                RemoteCredentialProvider::without_prompt(&credentials, profile)
                            };
                            // A pull's checkout downloads its Git LFS files
                            // together (#1529).
                            git_core::lfs::batch_checkouts(&cancel, || {
                                transfer(&repo, &mut provider, &mut reporter, &cancel)
                            })
                        });
                    let _ = tx.send(HelperMessage::Done(result));
                })
            })
    };
    if spawned.is_err() {
        return Err(helper_lost());
    }
    // When the worker first saw the user's cancel.
    let mut cancelled_at = None;
    let mut throttle = ProgressThrottle::default();
    let mut send = |progress: TransferProgress| {
        let _ = wait.events.send(TransferEvent::Progress(TransferProgress {
            operation_id: wait.op.id.clone(),
            ..progress
        }));
    };
    let result = loop {
        // After a read, look at the helper without waiting: more reads may be queued.
        let message = if host.serve_read() {
            match rx.try_recv() {
                Ok(message) => Some(message),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => break Err(helper_lost()),
            }
        } else {
            match rx.recv_timeout(POLL) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                // The helper panicked.
                Err(RecvTimeoutError::Disconnected) => break Err(helper_lost()),
            }
        };
        match message {
            Some(HelperMessage::Progress(progress)) => {
                throttle.offer(progress, Instant::now(), &mut send);
            }
            Some(HelperMessage::Done(result)) => break result,
            None => {}
        }
        throttle.tick(Instant::now(), &mut send);
        if cancelled_at.is_none() && user_cancel() {
            cancelled_at = Some(Instant::now());
        }
        if let Some(error) = give_up(&phase, cancelled_at, wait.connect_limit) {
            break Err(error);
        }
    };
    // The last progress before the caller's `Completed`.
    throttle.finish(&mut send);
    result
}

/// Whether the worker gives up on a helper now, given when it first saw the user's cancel:
/// while it is still connecting, on that cancel or once the connect limit ran out; once it
/// connected, when the cancel went unanswered for `STALLED_CANCEL_GRACE`; never once it writes.
/// The phase becomes `Abandoned` under the same lock the helper's `connected` and `writing`
/// take, so the helper can't go on to transfer or write after this.
fn give_up(
    phase: &SharedPhase,
    cancelled_at: Option<Instant>,
    connect_limit: Option<Duration>,
) -> Option<RemoteError> {
    let mut current = phase.lock();
    let error = match *current {
        Phase::Connecting(_) if cancelled_at.is_some() => RemoteError::Cancelled,
        Phase::Connecting(since) if connect_limit.is_some_and(|limit| since.elapsed() >= limit) => {
            RemoteError::Unreachable(git2::Error::from_str("connecting took too long"))
        }
        Phase::Transferring
            if cancelled_at.is_some_and(|at| at.elapsed() >= STALLED_CANCEL_GRACE) =>
        {
            RemoteError::Cancelled
        }
        _ => return None,
    };
    *current = Phase::Abandoned;
    Some(error)
}

fn helper_lost() -> RemoteError {
    RemoteError::Git(git2::Error::from_str(
        "the transfer thread ended unexpectedly",
    ))
}

/// Where a helper's transfer is, as the worker and the helper agree on it under one lock: the
/// worker can only give up on a transfer that is `Connecting` or `Transferring`, and a transfer
/// only goes on from `Connecting` to `Transferring` and from there to `Writing` while the worker
/// hasn't given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Connecting(Instant),
    Transferring,
    Writing,
    Abandoned,
}

#[derive(Clone)]
struct SharedPhase(Arc<Mutex<Phase>>);

impl SharedPhase {
    fn lock(&self) -> MutexGuard<'_, Phase> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// The transfer connected: it goes on unless the worker gave up on it.
    fn connected(&self) -> bool {
        let mut phase = self.lock();
        if *phase == Phase::Abandoned {
            return false;
        }
        *phase = Phase::Transferring;
        true
    }

    /// The transfer is about to write: it goes on unless the worker gave up on it.
    fn writing(&self) -> bool {
        let mut phase = self.lock();
        if *phase == Phase::Abandoned {
            return false;
        }
        *phase = Phase::Writing;
        true
    }
}

/// What stops a helper's transfer: the worker gave up on it (the registry may have forgotten the
/// operation then), or the user cancelled while it transfers.
fn helper_cancelled(phase: &SharedPhase, user_cancel: &dyn Fn() -> bool) -> bool {
    *phase.lock() == Phase::Abandoned || user_cancel()
}

enum HelperMessage<T> {
    Progress(TransferProgress),
    Done(Result<T, RemoteError>),
}

/// Sends a helper's progress to the worker, which passes it on while it still waits for that
/// helper. The helper never holds the caller's event channel, so an abandoned helper keeps no
/// listener waiting for the operation's events to end.
struct HelperReporter<T> {
    messages: Sender<HelperMessage<T>>,
    phase: SharedPhase,
}

impl<T> TransferReporter for HelperReporter<T> {
    fn report(&mut self, progress: TransferProgress) {
        let _ = self.messages.send(HelperMessage::Progress(progress));
    }

    fn connected(&mut self) -> bool {
        self.phase.connected()
    }

    fn writing(&mut self) -> bool {
        self.phase.writing()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase(phase: Phase) -> SharedPhase {
        SharedPhase(Arc::new(Mutex::new(phase)))
    }

    #[test]
    fn a_connected_transfer_goes_on_unless_the_worker_gave_up_on_it() {
        let connecting = phase(Phase::Connecting(Instant::now()));
        assert!(connecting.connected());
        assert_eq!(*connecting.lock(), Phase::Transferring);
        let abandoned = phase(Phase::Abandoned);
        assert!(!abandoned.connected());
        assert_eq!(*abandoned.lock(), Phase::Abandoned);
    }

    #[test]
    fn a_helpers_reporter_lets_the_transfer_go_on_only_if_not_abandoned() {
        let (messages, _rx) = mpsc::channel::<HelperMessage<()>>();
        let mut connecting = HelperReporter {
            messages: messages.clone(),
            phase: phase(Phase::Connecting(Instant::now())),
        };
        assert!(connecting.connected());
        assert_eq!(*connecting.phase.lock(), Phase::Transferring);
        let mut abandoned = HelperReporter {
            messages,
            phase: phase(Phase::Abandoned),
        };
        assert!(!abandoned.connected());
    }

    #[test]
    fn a_helper_stops_when_abandoned_or_cancelled() {
        let transferring = phase(Phase::Transferring);
        assert!(!helper_cancelled(&transferring, &|| false));
        assert!(helper_cancelled(&transferring, &|| true));
        assert!(helper_cancelled(&phase(Phase::Abandoned), &|| false));
    }

    #[test]
    fn the_worker_gives_up_on_a_connecting_transfer_when_the_user_cancels() {
        let connecting = phase(Phase::Connecting(Instant::now()));
        assert!(give_up(&connecting, None, None).is_none());
        assert!(matches!(*connecting.lock(), Phase::Connecting(_)));
        assert!(matches!(
            give_up(&connecting, Some(Instant::now()), None),
            Some(RemoteError::Cancelled)
        ));
        assert_eq!(*connecting.lock(), Phase::Abandoned);
    }

    #[test]
    fn the_worker_gives_up_on_a_transfer_connecting_past_its_limit() {
        let started = Instant::now() - Duration::from_secs(10);
        let connecting = phase(Phase::Connecting(started));
        assert!(give_up(&connecting, None, Some(Duration::from_secs(60))).is_none());
        assert!(give_up(&connecting, None, None).is_none());
        assert!(matches!(
            give_up(&connecting, None, Some(Duration::from_secs(5))),
            Some(RemoteError::Unreachable(_))
        ));
        assert_eq!(*connecting.lock(), Phase::Abandoned);
    }

    #[test]
    fn a_transfer_writes_only_if_the_worker_has_not_given_up() {
        let transferring = phase(Phase::Transferring);
        assert!(transferring.writing());
        assert_eq!(*transferring.lock(), Phase::Writing);
        let abandoned = phase(Phase::Abandoned);
        assert!(!abandoned.writing());
        assert_eq!(*abandoned.lock(), Phase::Abandoned);
    }

    #[test]
    fn a_helpers_reporter_writes_only_if_not_abandoned() {
        let (messages, _rx) = mpsc::channel::<HelperMessage<()>>();
        let mut transferring = HelperReporter {
            messages: messages.clone(),
            phase: phase(Phase::Transferring),
        };
        assert!(transferring.writing());
        assert_eq!(*transferring.phase.lock(), Phase::Writing);
        let mut abandoned = HelperReporter {
            messages,
            phase: phase(Phase::Abandoned),
        };
        assert!(!abandoned.writing());
    }

    /// #1064: a transfer that connected answers a cancel at its next progress callback; one that
    /// left it unanswered for the grace period is stalled, and the worker gives up on it.
    #[test]
    fn the_worker_gives_up_on_a_stalled_transfer_once_a_cancel_went_unanswered() {
        let transferring = phase(Phase::Transferring);
        assert!(give_up(&transferring, None, Some(Duration::ZERO)).is_none());
        assert!(give_up(&transferring, Some(Instant::now()), None).is_none());
        assert_eq!(*transferring.lock(), Phase::Transferring);
        let unanswered = Instant::now()
            .checked_sub(STALLED_CANCEL_GRACE)
            .expect("an instant before now");
        assert!(matches!(
            give_up(&transferring, Some(unanswered), None),
            Some(RemoteError::Cancelled)
        ));
        assert_eq!(*transferring.lock(), Phase::Abandoned);
    }

    #[test]
    fn the_worker_never_gives_up_on_a_transfer_that_writes() {
        let writing = phase(Phase::Writing);
        let long_ago = Instant::now()
            .checked_sub(STALLED_CANCEL_GRACE * 10)
            .expect("an instant before now");
        assert!(give_up(&writing, Some(long_ago), Some(Duration::ZERO)).is_none());
        assert_eq!(*writing.lock(), Phase::Writing);
    }

    /// A host whose "reads" are numbers on a channel; serving one acknowledges it.
    struct FakeHost {
        repo: git2::Repository,
        reads: mpsc::Receiver<u32>,
        served: Sender<u32>,
    }

    impl TransferHost for FakeHost {
        fn repo(&mut self) -> &mut git2::Repository {
            &mut self.repo
        }

        fn serve_read(&mut self) -> bool {
            match self.reads.try_recv() {
                Ok(read) => {
                    let _ = self.served.send(read);
                    true
                }
                Err(_) => false,
            }
        }
    }

    struct NoStore;

    impl crate::credentials::CredentialStore for NoStore {
        fn get(
            &self,
            _key: &crate::credentials::CredentialKey,
        ) -> Result<Option<String>, crate::credentials::CredentialStoreError> {
            Ok(None)
        }

        fn set(
            &self,
            _key: &crate::credentials::CredentialKey,
            _token: &str,
        ) -> Result<(), crate::credentials::CredentialStoreError> {
            Ok(())
        }

        fn delete(
            &self,
            _key: &crate::credentials::CredentialKey,
        ) -> Result<(), crate::credentials::CredentialStoreError> {
            Ok(())
        }
    }

    /// #734: a transfer blocked until the test lets it go; reads sent meanwhile are served
    /// while it is still blocked, and `run` returns its result once released.
    #[test]
    fn the_worker_serves_reads_while_a_transfer_is_blocked() {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let repo = git2::Repository::init(dir.path()).expect("init");
        repo.remote("origin", "https://example.invalid/repo.git")
            .expect("remote");
        let (read_tx, reads) = mpsc::channel();
        let (served, served_rx) = mpsc::channel();
        let (release_tx, release) = mpsc::channel::<()>();
        let registry = crate::worker::CancelRegistry::default();
        let worker = std::thread::spawn(move || {
            let mut host = FakeHost {
                repo,
                reads,
                served,
            };
            let op = super::super::remote::TransferOp::new(registry.allocate("fetch"));
            let (events, _events_rx) = mpsc::channel();
            let credentials = Arc::new(CredentialService::new(NoStore));
            let wait = Wait {
                op: &op,
                events: &events,
                connect_limit: None,
                prompt: false,
            };
            run(
                &mut host,
                &credentials,
                "origin",
                wait,
                move |_repo, _provider, reporter, _cancel| {
                    assert!(reporter.connected());
                    release.recv().expect("released");
                    Ok(42)
                },
            )
        });

        for read in 1..=3 {
            read_tx.send(read).expect("send read");
            assert_eq!(
                served_rx
                    .recv_timeout(Duration::from_secs(20))
                    .expect("served while the transfer is blocked"),
                read
            );
        }
        release_tx.send(()).expect("release");
        assert_eq!(worker.join().expect("worker").expect("transfer"), 42);
    }
}
