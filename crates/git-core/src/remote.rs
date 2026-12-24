use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};

use git2::{
    build::CheckoutBuilder, AutotagOption, BranchType, Cred, CredentialType, Direction, ErrorClass,
    ErrorCode, FetchOptions, PushOptions, RemoteCallbacks, RemoteUpdateFlags, Repository, Tag,
};
use thiserror::Error;
use url::Url;

#[cfg(test)]
mod tests {
    use super::{connect_error, is_local_url, is_network_failure, sanitize_remote_message};
    use super::{ErrorClass, ErrorCode, RemoteError};

    fn error(class: ErrorClass, message: &str) -> git2::Error {
        git2::Error::new(ErrorCode::GenericError, class, message)
    }

    #[test]
    fn only_failures_to_reach_the_host_are_network_failures() {
        for (class, message) in [
            (
                ErrorClass::Os,
                "failed to connect to 127.0.0.1: Connection refused",
            ),
            (
                ErrorClass::Net,
                "failed to connect to example.com: Operation timed out",
            ),
            (
                ErrorClass::Net,
                "failed to resolve address for example.invalid: Name or service not known",
            ),
            (
                ErrorClass::Os,
                "failed to send request: A connection with the server could not be established",
            ),
        ] {
            assert!(is_network_failure(&error(class, message)), "{message}");
        }
        for (class, message) in [
            (ErrorClass::Net, "unsupported URL protocol"),
            (ErrorClass::Net, "failed to send request: timed out"),
            (ErrorClass::Http, "unexpected http status code: 404"),
            (ErrorClass::Http, "failed to connect to example.com"),
            (ErrorClass::Ssl, "failed to resolve address for example.com"),
        ] {
            assert!(!is_network_failure(&error(class, message)), "{message}");
        }
    }

    #[test]
    fn a_connect_failure_is_unreachable_only_for_a_host_and_not_after_a_cancel() {
        let refused = || {
            error(
                ErrorClass::Os,
                "failed to connect to 127.0.0.1: Connection refused",
            )
        };
        assert!(matches!(
            connect_error(&|| false, refused(), false),
            RemoteError::Unreachable(_)
        ));
        assert!(matches!(
            connect_error(&|| false, refused(), true),
            RemoteError::Git(_)
        ));
        assert!(matches!(
            connect_error(&|| true, refused(), false),
            RemoteError::Cancelled
        ));
        let status = error(ErrorClass::Http, "unexpected http status code: 404");
        assert!(matches!(
            connect_error(&|| false, status, false),
            RemoteError::Git(_)
        ));
    }

    #[test]
    fn paths_are_local_and_hosts_are_not() {
        for local in [
            "/srv/repo.git",
            "file:///srv/repo.git",
            "../repo.git",
            "repo.git",
            "./a:b",
        ] {
            assert!(is_local_url(local), "{local}");
        }
        #[cfg(windows)]
        assert!(is_local_url(r"C:\repos\x"));
        for remote in [
            "https://example.com/repo.git",
            "http://127.0.0.1:9/repo.git",
            "ssh://git@example.com/repo.git",
            "git://example.com/repo.git",
            "git@example.com:owner/repo.git",
            "example.com:repo.git",
        ] {
            assert!(!is_local_url(remote), "{remote}");
        }
    }

    #[test]
    fn arbitrary_remote_messages_are_dropped_before_progress_records_are_built() {
        assert_eq!(
            sanitize_remote_message(b"https://alice:secret@example.test/repo.git"),
            None
        );
    }

    /// The per-ref answers a push gets back (`push_update_reference`), as `record_ref_update`
    /// turns them into `PushState` and progress.
    mod ref_updates {
        use super::super::{
            record_ref_update, PushState, TransferErrorKind, TransferOperation, TransferPhase,
            TransferProgress, TransferReporter,
        };
        use std::cell::RefCell;

        #[derive(Default)]
        struct Phases(Vec<TransferPhase>);

        impl TransferReporter for Phases {
            fn report(&mut self, event: TransferProgress) {
                self.0.push(event.phase);
            }
        }

        /// The rejection and the progress phases after the remote answered `statuses`.
        fn answer(statuses: &[Option<&str>]) -> (Option<TransferErrorKind>, Vec<TransferPhase>) {
            let mut phases = Phases::default();
            let state = PushState::default();
            {
                let reporter: RefCell<&mut dyn TransferReporter> = RefCell::new(&mut phases);
                for status in statuses {
                    record_ref_update(*status, TransferOperation::PushBranch, &reporter, &state);
                }
            }
            (state.rejection.get(), phases.0)
        }

        #[test]
        fn an_applied_update_is_reported_as_progress() {
            assert_eq!(answer(&[None]), (None, vec![TransferPhase::Updating]));
        }

        #[test]
        fn a_rejected_ref_is_recorded_and_not_reported_as_progress() {
            let rejected = Some(TransferErrorKind::RejectedRemoteRef);
            assert_eq!(
                answer(&[Some("pre-receive hook declined")]),
                (rejected, vec![])
            );
        }

        #[test]
        fn both_spellings_of_non_fast_forward_are_recognized() {
            let nff = Some(TransferErrorKind::NonFastForward);
            assert_eq!(answer(&[Some("Non-Fast-Forward")]).0, nff);
            assert_eq!(answer(&[Some("rejected: nonfastforward")]).0, nff);
        }

        #[test]
        fn a_non_fast_forward_wins_over_other_rejections() {
            let nff = Some(TransferErrorKind::NonFastForward);
            assert_eq!(answer(&[Some("non-fast-forward"), Some("declined")]).0, nff);
            assert_eq!(answer(&[Some("declined"), Some("non-fast-forward")]).0, nff);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum TransferOperation {
    Fetch,
    FetchAll,
    Pull,
    PushBranch,
    ForcePushBranch,
    PushTags,
    /// A commit pushed to a remote branch, the local branch left where it is (#1398).
    PushCommit,
    /// The notes ref pushed to the same ref on a remote (#1377).
    PushNotes,
    DeleteRemoteBranch,
    DeleteRemoteTag,
    Clone,
    /// A Fetch all the app started on its own (the "Fetch automatically" setting), reported
    /// apart from a Fetch all the user asked for so the UI can keep it quiet.
    BackgroundFetch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferPhase {
    Receiving,
    Updating,
    /// A `pre-push` hook is running; no transfer progress yet.
    RunningHook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum TransferErrorKind {
    NonFastForward,
    RejectedRemoteRef,
    StaleLease,
    MissingCredential,
    CredentialStoreFailure,
    SshAgentFailure,
    TransferFailed,
    /// The caller asked for the in-flight transfer to stop — see the `cancel` parameter on
    /// `fetch_remote`/`push_current_branch`/`push_tags`.
    Cancelled,
    /// The `pre-push` hook failed (or could not run); nothing was sent.
    HookFailed,
    /// Another Git program holds a lock file the transfer had to write (a tracking ref's, the
    /// index's), #1033.
    LockHeld,
    /// A plain `http:` remote while a proxy applies to it, which libgit2 would connect to
    /// around the proxy (#1312); nothing was sent.
    ProxyUnsupported,
    /// The built-in SSH met a host key `known_hosts` doesn't list, or one other than it lists
    /// (#1467); `ssh_keys::latest_prompt` says which.
    SshHostKey,
    /// The built-in SSH needs a key file's passphrase, or was given a wrong one (#1467).
    SshKeyPassphrase,
}

/// Stable callback marker used internally to classify a missing keychain token without sending
/// the callback or transport diagnostic across the UI boundary.
pub const MISSING_CREDENTIAL_ERROR: &str = "missing credential for remote";

/// The refusal of a transfer to a plain `http:` remote while a proxy applies to it (#1312,
/// `network::refuse_plain_http_through_proxy`); classified as `ProxyUnsupported`.
pub const PLAIN_HTTP_PROXY_ERROR: &str = "plain http:// remotes can't go through the configured proxy (libgit2 would connect around it); nothing was sent";
pub const CREDENTIAL_STORE_FAILURE_ERROR: &str = "credential keychain failure";
pub const SSH_AGENT_FAILURE_ERROR: &str = "SSH agent failure";
/// A key file the built-in SSH could sign in with needs its passphrase (#1467).
pub const SSH_KEY_PASSPHRASE_ERROR: &str = "SSH key passphrase needed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProgress {
    pub operation_id: String,
    pub operation: TransferOperation,
    pub phase: TransferPhase,
    pub current: usize,
    pub total: usize,
    pub received_bytes: usize,
    pub message: Option<String>,
}

pub trait TransferReporter {
    fn report(&mut self, event: TransferProgress);

    /// Told once a fetch or push has connected to its remote (#462, #547): the remote answered
    /// and sent its references, and nothing has been downloaded, sent or written yet. `false`
    /// stops the transfer there, as `Cancelled`. A caller waiting on another thread uses it to
    /// tell a transfer still connecting (which no progress callback interrupts) from one that is
    /// transferring, and to give up on the first safely.
    fn connected(&mut self) -> bool {
        true
    }

    /// Told once a fetch or push that connected is about to write what other commands see (#1064):
    /// a fetch has downloaded and is about to update remote-tracking refs, tags and
    /// `FETCH_HEAD`; a push is about to send, run `pre-push` and update tracking refs. `false`
    /// stops the transfer there, as `Cancelled`. A caller waiting on another thread uses it to
    /// give up on a stalled transfer only while giving up is still safe.
    fn writing(&mut self) -> bool {
        true
    }

    /// Told once a clone is complete, before it is handed over (#1159). `false` removes it
    /// again, as `Cancelled`. A caller waiting on another thread uses it to give up on a clone
    /// that stalled without one that just finished being left behind.
    fn clone_complete(&mut self) -> bool {
        true
    }

    /// Told of each local ref a pruning fetch deleted (a remote-tracking branch, or a tag with
    /// pruneTags, #1334), by its full name.
    fn pruned(&mut self, _reference: &str) {}

    /// Told of what git would print about a fetch that the operation log should say, in git's
    /// words: `followRemoteHEAD=warn`'s note that the remote's HEAD names another branch (#1437).
    fn note(&mut self, _text: &str) {}
}

pub trait CredentialProvider {
    fn credential(
        &mut self,
        url: &str,
        username: Option<&str>,
        allowed: CredentialType,
    ) -> Result<Cred, git2::Error>;

    /// Uses `profile` (another remote's, a submodule's on a recursive push, #1442) from here on
    /// and returns the one it used, to swap back afterwards. A provider without profiles keeps
    /// asking as it did.
    fn swap_profile(&mut self, profile: Option<RemoteAuthMode>) -> Option<RemoteAuthMode> {
        profile
    }

    /// Told once the transfer's connection succeeded: the server took the credentials it got.
    fn accepted(&mut self) {}

    /// Whether this provider already asks git's credential helpers (`credential_helper`), so a
    /// transfer within a transfer doesn't put them behind it twice.
    fn asks_helpers(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteAuthMode {
    HttpsToken { username: String },
    SshAgent,
}

/// `credentials` with git's credential helpers from `config`'s user levels behind it, held in
/// `slot`, unless it asks them already (a transfer within a transfer, #1464).
pub(crate) fn with_helpers<'s, 'a: 's>(
    credentials: &'a mut dyn CredentialProvider,
    config: &git2::Config,
    cancel: &'a dyn Fn() -> bool,
    slot: &'s mut Option<crate::credential_helper::WithHelpers<'a>>,
) -> &'s mut dyn CredentialProvider {
    if credentials.asks_helpers() {
        return credentials;
    }
    slot.insert(crate::credential_helper::WithHelpers::new(
        credentials,
        config,
        cancel,
    ))
}

fn sanitize_remote_message(_message: &[u8]) -> Option<String> {
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteInfo {
    pub name: String,
    pub fetch_url: String,
    pub push_url: Option<String>,
    /// Effective prune default: `remote.<name>.prune`, else `fetch.prune`, else `false`.
    pub prune: bool,
    /// The remote fetches one branch only, as `git clone --single-branch` sets it up (#1319): no
    /// fetch refspec takes every branch (`refs/heads/*`).
    pub single_branch: bool,
    /// The repository's page on its forge (#1347), from the fetch URL; `None` on another host.
    pub web: Option<crate::web_link::WebRepository>,
}

/// What [`fetch_history`] fetches beyond a plain fetch (#1319).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFetch {
    /// About `n` more commits below the shallow boundary, as `git fetch --deepen=<n>`.
    Deepen(u32),
    /// The whole history, as `git fetch --unshallow`.
    Unshallow,
    /// Every branch of a single-branch remote, as `git remote set-branches <remote> '*'` then
    /// `git fetch <remote>`.
    AllBranches,
}

/// A per-remote credential provider built by `fetch_all`'s `credentials_for` callback.
pub type BoxedCredentialProvider<'c> = Box<dyn CredentialProvider + 'c>;

/// Result of `fetch_all`: remotes fetched, and the ones that failed with why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchAllOutcome {
    pub fetched: Vec<String>,
    pub failed: Vec<(String, TransferErrorKind)>,
}

/// Whether a fetch of `remote_name` prunes when the caller leaves it to git config:
/// `remote.<name>.prune`, else `fetch.prune`, else no.
fn effective_prune(config: &git2::Config, remote_name: &str) -> Result<bool, git2::Error> {
    match config_bool(config, &format!("remote.{remote_name}.prune"))? {
        Some(prune) => Ok(prune),
        None => Ok(config_bool(config, "fetch.prune")?.unwrap_or(false)),
    }
}

/// Whether a fetch of `remote_name` adds `refs/tags/*:refs/tags/*` to the remote's refspecs, so
/// a pruning fetch also deletes the local tags the remote lacks (#1334): `remote.<name>.pruneTags`,
/// else `fetch.pruneTags`, else no. As in git, it applies whether or not the fetch prunes.
fn effective_prune_tags(config: &git2::Config, remote_name: &str) -> Result<bool, git2::Error> {
    match config_bool(config, &format!("remote.{remote_name}.pruneTags"))? {
        Some(prune_tags) => Ok(prune_tags),
        None => Ok(config_bool(config, "fetch.pruneTags")?.unwrap_or(false)),
    }
}

/// The refspecs a fetch of `remote` downloads with: none (the remote's own) unless pruneTags
/// adds `refs/tags/*:refs/tags/*` to them, which libgit2's update and prune then use too.
fn fetch_refspecs(
    config: &git2::Config,
    remote: &git2::Remote<'_>,
    remote_name: &str,
) -> Result<Vec<String>, git2::Error> {
    const TAGS: &str = "refs/tags/*:refs/tags/*";
    if !effective_prune_tags(config, remote_name)? {
        return Ok(Vec::new());
    }
    let mut refspecs: Vec<String> = remote
        .fetch_refspecs()?
        .iter()
        .flatten()
        .flatten()
        .map(str::to_string)
        .collect();
    if !refspecs
        .iter()
        .any(|refspec| refspec.trim_start_matches('+') == TAGS)
    {
        refspecs.push(TAGS.to_string());
    }
    Ok(refspecs)
}

fn config_bool(config: &git2::Config, key: &str) -> Result<Option<bool>, git2::Error> {
    match config.get_bool(key) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamInfo {
    pub local_branch: String,
    pub remote_name: String,
    pub remote_branch: String,
    /// Commits on the local branch not on its remote-tracking ref. `None` when the tracking ref
    /// does not exist locally (never fetched), so "unknown" is not shown as zero.
    pub ahead: Option<usize>,
    /// Commits on the remote-tracking ref not on the local branch; `None` as for `ahead`.
    pub behind: Option<usize>,
    /// The remote Push sends `local_branch` to, git's `@{push}` remote: `branch.<name>.pushRemote`,
    /// else `remote.pushDefault`, else `remote_name` (#1295).
    pub push_remote: String,
    /// Where pushing `local_branch` to `push_remote` lands under `push.default` (see
    /// `resolve_push_target`); `None` when that needs the user's choice.
    pub push_branch: Option<String>,
    /// The tracking ref by its short name, as git's `%(upstream:short)` names it (#1412): `main`
    /// for `remote = .`, `mirror/feature` for a remote whose fetch refspec stores it there;
    /// `None` when no fetch refspec maps the upstream.
    pub tracking_name: Option<String>,
}

/// Where a push of a local branch to a remote lands: as the remote's `remote.<name>.push`
/// refspecs say (#1325), else as `push.default` decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushTarget {
    /// Push to `refs/heads/<branch>` on `remote`.
    Branch { remote: String, branch: String },
    /// `remote.<name>.push` sends the branch to these refs (full names), in its entries' order.
    Refs {
        remote: String,
        destinations: Vec<PushDestination>,
    },
    /// `remote.<name>.push` has entries, and none of them pushes the branch: `git push` would
    /// push nothing of it.
    NotPushed {
        remote: String,
        local_branch: String,
    },
    /// `push.default` does not settle a target; ask (the UI opens "Push to…" prefilled with
    /// `remote` and `local_branch`).
    NeedsChoice {
        remote: String,
        local_branch: String,
    },
}

/// One ref a `remote.<name>.push` entry sends the branch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushDestination {
    /// The full ref name on the remote, e.g. `refs/for/main`.
    pub reference: String,
    /// The entry starts with `+`: git pushes it even when it isn't a fast-forward.
    pub force: bool,
}

/// The refs `remote.<name>.push` sends `local_branch` to, as `git push` without arguments reads
/// them (#1325); `None` when the remote has no such entry and `push.default` decides. An entry's
/// source matches the branch as `refs/heads/<branch>`, its short name, a `*` pattern, or `HEAD`
/// (`@`) when `current` (it is the checked-out branch); a destination without `refs/` is a
/// branch. A negative entry (`^…`) excludes the branch. Unlike `git push`, which pushes every
/// entry, only the entries that push this branch are used: Push never sends other branches.
fn configured_push_destinations(
    remote: &git2::Remote<'_>,
    local_branch: &str,
    current: bool,
) -> Result<Option<Vec<PushDestination>>, git2::Error> {
    let entries: Vec<String> = remote
        .push_refspecs()?
        .iter()
        .flatten()
        .flatten()
        .map(str::to_string)
        .collect();
    if entries.is_empty() {
        return Ok(None);
    }
    let full = format!("refs/heads/{local_branch}");
    let source_matches = |src: &str| -> Option<String> {
        if src == "HEAD" || src == "@" {
            return current.then(String::new);
        }
        let pattern = if src.starts_with("refs/") {
            src.to_string()
        } else {
            format!("refs/heads/{}", src.strip_prefix("heads/").unwrap_or(src))
        };
        match pattern.split_once('*') {
            Some((prefix, suffix)) => full
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(suffix))
                .map(str::to_string),
            None => (pattern == full).then(String::new),
        }
    };
    if entries.iter().any(|entry| {
        entry
            .strip_prefix('^')
            .is_some_and(|src| source_matches(src).is_some())
    }) {
        return Ok(Some(Vec::new()));
    }
    let mut destinations = Vec::new();
    for entry in entries.iter().filter(|entry| !entry.starts_with('^')) {
        let force = entry.starts_with('+');
        let entry = entry.trim_start_matches('+');
        let (src, dst) = entry.split_once(':').unwrap_or((entry, entry));
        let Some(matched) = source_matches(src) else {
            continue;
        };
        let dst = match dst {
            "" | "HEAD" | "@" => full.clone(),
            dst => dst.replacen('*', &matched, 1),
        };
        let reference = if dst.starts_with("refs/") {
            dst
        } else {
            format!("refs/heads/{dst}")
        };
        if git2::Reference::is_valid_name(&reference)
            && !destinations
                .iter()
                .any(|known: &PushDestination| known.reference == reference)
        {
            destinations.push(PushDestination { reference, force });
        }
    }
    Ok(Some(destinations))
}

/// The single push-target rule shared by push, force push and the UI.
///
/// When `remote_name` is the upstream's remote (`upstream = Some((remote, branch))`):
/// - `upstream` / `tracking`: the upstream's branch name.
/// - `current`: the local branch name.
/// - `simple` (also when unset, git's default) and `matching`: the local name when it equals the
///   upstream's branch name, otherwise `NeedsChoice` — never silently push a branch that merely
///   tracks e.g. `origin/main` onto `main`. (`matching` pushes every same-named branch in git;
///   this app only ever pushes one branch, so it applies the `simple` check to it.)
/// - `nothing`: always `NeedsChoice`.
///
/// When the remote was chosen explicitly and is not the upstream's (or there is no upstream),
/// every mode but `nothing` pushes under the local name (git's `simple`/`current` behaviour for a
/// triangular push); `nothing` asks. Unknown values behave like `simple`.
pub fn resolve_push_target(
    push_default: Option<&str>,
    local_branch: &str,
    remote_name: &str,
    upstream: Option<(&str, &str)>,
) -> PushTarget {
    let branch = |name: &str| PushTarget::Branch {
        remote: remote_name.to_string(),
        branch: name.to_string(),
    };
    let ask = || PushTarget::NeedsChoice {
        remote: remote_name.to_string(),
        local_branch: local_branch.to_string(),
    };
    let mode = push_default.unwrap_or("simple");
    if mode == "nothing" {
        return ask();
    }
    match upstream {
        Some((remote, upstream_branch)) if remote == remote_name => match mode {
            "upstream" | "tracking" => branch(upstream_branch),
            "current" => branch(local_branch),
            _ if upstream_branch == local_branch => branch(local_branch),
            _ => ask(),
        },
        _ => branch(local_branch),
    }
}

fn read_push_default(config: &git2::Config) -> Result<Option<String>, git2::Error> {
    match config.get_string("push.default") {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Where `local_branch` pushed to `remote_name` lands: through the remote's
/// `remote.<name>.push` entries when it has some (`configured_push_destinations`), else
/// `resolve_push_target`, reading `push.default` and the branch's upstream config.
pub fn push_target(
    repo: &Repository,
    local_branch: &str,
    remote_name: &str,
) -> Result<PushTarget, RemoteError> {
    if let Some(target) = configured_push_target(
        &mut crate::remote_cache::Remotes::new(repo),
        local_branch,
        remote_name,
    )? {
        return Ok(target);
    }
    let config = crate::remote_url_includes::config(repo)?;
    let push_default = read_push_default(&config)?;
    let upstream = configured_upstream(&config, local_branch)?;
    Ok(resolve_push_target(
        push_default.as_deref(),
        local_branch,
        remote_name,
        upstream
            .as_ref()
            .map(|(remote, branch)| (remote.as_str(), branch.as_str())),
    ))
}

/// The `PushTarget` `remote_name`'s `remote.<name>.push` entries give `local_branch`; `None`
/// when it has none (or doesn't exist, which the push itself reports).
fn configured_push_target(
    remotes: &mut crate::remote_cache::Remotes<'_>,
    local_branch: &str,
    remote_name: &str,
) -> Result<Option<PushTarget>, git2::Error> {
    let repo = remotes.repo();
    let Some(remote) = remotes.get(remote_name) else {
        return Ok(None);
    };
    let current = repo
        .head()
        .ok()
        .filter(git2::Reference::is_branch)
        .and_then(|head| head.shorthand().ok().map(|name| name == local_branch))
        .unwrap_or(false);
    Ok(
        configured_push_destinations(remote, local_branch, current)?.map(|destinations| {
            if destinations.is_empty() {
                PushTarget::NotPushed {
                    remote: remote_name.to_string(),
                    local_branch: local_branch.to_string(),
                }
            } else {
                PushTarget::Refs {
                    remote: remote_name.to_string(),
                    destinations,
                }
            }
        }),
    )
}

/// The `push_branch` for an `UpstreamInfo` of `local_branch` tracking `remote/remote_branch`
/// and pushing to `push_remote`: the first ref a `remote.<name>.push` entry sends it to (a
/// branch by its name, any other ref by its full name, #1325), else what `push.default` gives.
fn upstream_push_branch(
    remotes: &mut crate::remote_cache::Remotes<'_>,
    config: &git2::Config,
    local_branch: &str,
    push_remote: &str,
    remote_name: &str,
    remote_branch: &str,
) -> Result<Option<String>, git2::Error> {
    match configured_push_target(remotes, local_branch, push_remote)? {
        Some(PushTarget::Refs { destinations, .. }) => {
            let reference = &destinations[0].reference;
            return Ok(Some(
                reference
                    .strip_prefix("refs/heads/")
                    .unwrap_or(reference)
                    .to_string(),
            ));
        }
        Some(_) => return Ok(None),
        None => {}
    }
    let push_default = read_push_default(config)?;
    Ok(
        match resolve_push_target(
            push_default.as_deref(),
            local_branch,
            push_remote,
            Some((remote_name, remote_branch)),
        ) {
            PushTarget::Branch { branch, .. } => Some(branch),
            PushTarget::Refs { .. }
            | PushTarget::NotPushed { .. }
            | PushTarget::NeedsChoice { .. } => None,
        },
    )
}

/// The remote named for pushing `local_branch` by `branch.<name>.pushRemote`, else by
/// `remote.pushDefault` (git's `pushremote_for_branch`, #1295); `None` when neither is set and
/// the push goes where a fetch comes from.
fn configured_push_remote(
    config: &git2::Config,
    local_branch: &str,
) -> Result<Option<String>, git2::Error> {
    for key in [
        format!("branch.{local_branch}.pushRemote"),
        "remote.pushDefault".to_string(),
    ] {
        if let Some(remote) = config_string(config, &key)?.filter(|name| !name.is_empty()) {
            return Ok(Some(remote));
        }
    }
    Ok(None)
}

/// git's `remote_for_branch`: `branch.<name>.remote`, else the repository's only remote, else
/// `origin`, whether or not a remote of that name exists (git then finds "No configured push
/// destination"; `auto_push_remote` checks).
fn default_remote(
    repo: &Repository,
    config: &git2::Config,
    local_branch: &str,
) -> Result<String, git2::Error> {
    if let Some(remote) = config_string(config, &format!("branch.{local_branch}.remote"))? {
        return Ok(remote);
    }
    let remotes = repo.remotes()?;
    let names: Vec<&str> = remotes.iter().flatten().flatten().collect();
    Ok(match names.as_slice() {
        [only] => only.to_string(),
        _ => "origin".to_string(),
    })
}

/// With `push.autoSetupRemote`, a push of `local_branch`, which has no upstream, to
/// `remote_name` goes to the branch's own name there and makes that its upstream (#1296). As in
/// git it applies to `push.default` `simple` (or unset), `current` and `upstream`, the last only
/// when `remote_name` is the branch's default remote (git refuses `upstream` to another).
fn auto_sets_upstream(
    repo: &Repository,
    config: &git2::Config,
    local_branch: &str,
    remote_name: &str,
) -> Result<bool, git2::Error> {
    if !config_bool(config, "push.autoSetupRemote")?.unwrap_or(false)
        || configured_upstream(config, local_branch)?.is_some()
    {
        return Ok(false);
    }
    Ok(match read_push_default(config)?.as_deref() {
        Some("nothing" | "matching") => false,
        Some("upstream" | "tracking") => default_remote(repo, config, local_branch)? == remote_name,
        _ => true,
    })
}

/// The remote a toolbar Push publishes `local_branch` to without asking: git's push remote
/// (`configured_push_remote`, else `default_remote`) when `push.autoSetupRemote` applies to it
/// (`auto_sets_upstream`) and it exists; `None` when Push must ask (#1296).
pub(crate) fn auto_push_remote(
    repo: &Repository,
    local_branch: &str,
) -> Result<Option<String>, git2::Error> {
    let config = crate::remote_url_includes::config(repo)?;
    let remote = match configured_push_remote(&config, local_branch)? {
        Some(remote) => remote,
        None => default_remote(repo, &config, local_branch)?,
    };
    if repo.find_remote(&remote).is_err()
        || !auto_sets_upstream(repo, &config, local_branch, &remote)?
    {
        return Ok(None);
    }
    Ok(Some(remote))
}

/// `(remote, remote_branch)` from `branch.<local_branch>.remote` / `.merge`, or `None` when
/// either key is missing. Never checks that the tracking ref exists.
pub(crate) fn configured_upstream(
    config: &git2::Config,
    local_branch: &str,
) -> Result<Option<(String, String)>, git2::Error> {
    let read = |key: String| match config.get_string(&key) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    };
    let Some(remote) = read(format!("branch.{local_branch}.remote"))? else {
        return Ok(None);
    };
    let Some(merge) = read(format!("branch.{local_branch}.merge"))? else {
        return Ok(None);
    };
    let branch = merge
        .strip_prefix("refs/heads/")
        .unwrap_or(&merge)
        .to_string();
    Ok(Some((remote, branch)))
}

/// The ref that tracks the upstream `remote_branch` of `remote_name` (as [`configured_upstream`]
/// gives them), as git's `branch_get_upstream` finds it (#1407): the local branch itself for
/// `remote = .`, else the ref the remote's fetch refspecs map `refs/heads/<remote_branch>` to;
/// `None` when none maps it (git: "upstream branch not stored as a remote-tracking branch").
/// For a remote that isn't configured, `refs/remotes/<remote>/<remote_branch>`.
pub(crate) fn upstream_tracking_ref(
    remotes: &mut crate::remote_cache::Remotes<'_>,
    remote_name: &str,
    remote_branch: &str,
) -> Option<String> {
    let source = merge_source(remote_branch);
    if remote_name == "." {
        return Some(source);
    }
    let Some(remote) = remotes.get(remote_name) else {
        return Some(format!("refs/remotes/{remote_name}/{remote_branch}"));
    };
    fetch_destination(remote, &source).ok().flatten()
}

/// The remote's ref an upstream `remote_branch` names: itself when a full ref, else the branch.
fn merge_source(remote_branch: &str) -> String {
    match remote_branch.starts_with("refs/") {
        true => remote_branch.to_string(),
        false => format!("refs/heads/{remote_branch}"),
    }
}

/// The upstream a pull of a merge ref no fetch refspec maps reconciles with (#1413).
pub(crate) const FETCH_HEAD: &str = "FETCH_HEAD";

/// The commit `FETCH_HEAD` marks for merge from the remote's ref `source`, as `git pull` reads
/// what its fetch wrote (#1413); `None` without such an entry.
fn fetched_for_merge(repo: &Repository, source: &str) -> Option<git2::Oid> {
    fetch_head_merge(repo, Some(source)).map(|(_, _, id)| id)
}

/// The first entry of `FETCH_HEAD` marked for merge (from the remote's ref `source` when
/// given): the remote's ref (`None` for an entry that names none), its URL and the commit; what
/// `git merge FETCH_HEAD` merges. Read here, not with libgit2's `fetchhead_foreach`, whose
/// binding panics on an entry without a ref name.
pub(crate) fn fetch_head_merge(
    repo: &Repository,
    source: Option<&str>,
) -> Option<(Option<String>, String, git2::Oid)> {
    let text = std::fs::read_to_string(repo.path().join(FETCH_HEAD)).ok()?;
    text.lines().find_map(|line| {
        let mut fields = line.splitn(3, '\t');
        let id = git2::Oid::from_str(fields.next()?).ok()?;
        if !fields.next()?.is_empty() {
            return None;
        }
        let (name, url) = fetch_head_description(fields.next()?);
        if source.is_some_and(|source| name.as_deref() != Some(source)) {
            return None;
        }
        Some((name, url, id))
    })
}

/// A `FETCH_HEAD` line's description as `git fetch` writes it (`branch 'x' of <url>`, `tag`,
/// `remote-tracking branch`, `'<ref>' of <url>`, or the URL alone): the full ref and the URL.
fn fetch_head_description(description: &str) -> (Option<String>, String) {
    let kinds = [
        ("branch '", "refs/heads/"),
        ("tag '", "refs/tags/"),
        ("remote-tracking branch '", "refs/remotes/"),
        ("'", ""),
    ];
    for (kind, prefix) in kinds {
        let Some(rest) = description.strip_prefix(kind) else {
            continue;
        };
        if let Some((name, url)) = rest.split_once("' of ") {
            return (Some(format!("{prefix}{name}")), url.to_string());
        }
    }
    (None, description.to_string())
}

/// The [`upstream_tracking_ref`] by its short name, as git's `%(upstream:short)` (#1412):
/// without `refs/heads/` or `refs/remotes/`.
pub(crate) fn upstream_tracking_name(
    remotes: &mut crate::remote_cache::Remotes<'_>,
    remote_name: &str,
    remote_branch: &str,
) -> Option<String> {
    let tracking = upstream_tracking_ref(remotes, remote_name, remote_branch)?;
    let short = tracking
        .strip_prefix("refs/heads/")
        .or_else(|| tracking.strip_prefix("refs/remotes/"))
        .unwrap_or(&tracking);
    Some(short.to_string())
}

/// The tips of `local_branch` and of its [`upstream_tracking_ref`], or `None` when either
/// cannot be resolved.
pub(crate) fn tracking_pair(
    remotes: &mut crate::remote_cache::Remotes<'_>,
    local_branch: &str,
    remote_name: &str,
    remote_branch: &str,
) -> Option<(git2::Oid, git2::Oid)> {
    let repo = remotes.repo();
    let local = repo
        .find_reference(&format!("refs/heads/{local_branch}"))
        .ok()
        .and_then(|r| r.target())?;
    let tracking = upstream_tracking_ref(remotes, remote_name, remote_branch)?;
    let remote = repo
        .find_reference(&tracking)
        .ok()
        .and_then(|r| r.target())?;
    Some((local, remote))
}

/// Ahead/behind of `local_branch` against its [`upstream_tracking_ref`], or
/// `(None, None)` when either side cannot be resolved; counted once per pair of tips in `cache`.
pub(crate) fn ahead_behind(
    remotes: &mut crate::remote_cache::Remotes<'_>,
    cache: &mut crate::ahead_behind::AheadBehindCache,
    local_branch: &str,
    remote_name: &str,
    remote_branch: &str,
) -> (Option<usize>, Option<usize>) {
    let pair = tracking_pair(remotes, local_branch, remote_name, remote_branch);
    pair_ahead_behind(remotes.repo(), cache, pair)
}

/// Ahead/behind of a [`tracking_pair`]: `(None, None)` without one, or when the walk fails.
pub(crate) fn pair_ahead_behind(
    repo: &Repository,
    cache: &mut crate::ahead_behind::AheadBehindCache,
    pair: Option<(git2::Oid, git2::Oid)>,
) -> (Option<usize>, Option<usize>) {
    match pair {
        Some((local, remote)) => match cache.count(repo, local, remote) {
            Ok((ahead, behind)) => (Some(ahead), Some(behind)),
            Err(_) => (None, None),
        },
        None => (None, None),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagInfo {
    pub name: String,
    /// The object the tag points at directly: for an annotated tag its tag object's target,
    /// which is another tag for a tag of a tag.
    pub target_id: String,
    /// The commit the tag peels to through any chain of tags; `None` for a tag of a tree or blob.
    pub commit_id: Option<String>,
    pub annotated: bool,
    pub message: Option<String>,
    pub tagger_name: Option<String>,
    /// The tagger's time; `None` for a lightweight tag.
    pub timestamp: Option<i64>,
    /// git's `creatordate` (#1351): the tagger's time, or for a lightweight tag the committer
    /// time of the commit it points at; `None` for a lightweight tag of a tree or blob.
    pub creator_timestamp: Option<i64>,
    /// Position in `git tag --sort=v:refname` order, with `versionsort.suffix` (#1351).
    pub version_rank: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullOutcome {
    UpToDate,
    FastForwarded {
        upstream_ref: String,
    },
    Diverged {
        upstream_ref: String,
    },
    /// The branch could fast-forward, but git config asks for a merge commit (`pull.ff=false`,
    /// `branch.<name>.mergeoptions=--no-ff`, `merge.ff=false`) and no rebase is configured
    /// (#740). Nothing changed; the caller merges `upstream_ref` with a merge commit.
    NoFastForward {
        upstream_ref: String,
    },
}

/// How a pull reconciles a branch that has diverged from its upstream (#652).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullStrategy {
    /// Merge the upstream into the branch (`pull.rebase=false`).
    Merge,
    /// Rebase the branch's own commits onto the upstream (`pull.rebase=true`).
    Rebase,
    /// Rebase keeping the branch's merge commits (`pull.rebase=merges`, git's
    /// `--rebase-merges`).
    RebaseMerges,
    /// Only fast-forward; a diverged pull stops (`pull.ff=only`).
    FastForwardOnly,
}

/// The pull strategy git config sets for the current branch, like `git pull` reads it:
/// `branch.<name>.rebase`, else `pull.rebase` (any true value or `interactive` is a rebase,
/// `merges` a rebase that keeps merges, a false one a merge), else `pull.ff` (`only` is
/// fast-forward only, a true or false value a merge, #1329). `None` when nothing is configured:
/// git then refuses a diverged pull until told how, and the app asks.
pub fn pull_defaults(repo: &Repository) -> Option<PullStrategy> {
    let config = crate::remote_url_includes::config(repo)
        .ok()?
        .snapshot()
        .ok()?;
    let branch = repo
        .head()
        .ok()
        .filter(git2::Reference::is_branch)
        .and_then(|head| head.shorthand().ok().map(str::to_string));
    let rebase = branch
        .and_then(|branch| config.get_string(&format!("branch.{branch}.rebase")).ok())
        .or_else(|| config.get_string("pull.rebase").ok());
    if let Some(strategy) = rebase.as_deref().and_then(strategy_from_pull_rebase) {
        return Some(strategy);
    }
    let ff = config.get_string("pull.ff").ok()?;
    match ff.trim().to_ascii_lowercase().as_str() {
        "only" => Some(PullStrategy::FastForwardOnly),
        "" | "true" | "yes" | "on" | "false" | "no" | "off" => Some(PullStrategy::Merge),
        number if number.parse::<i64>().is_ok() => Some(PullStrategy::Merge),
        _ => None,
    }
}

/// Maps a `pull.rebase` / `branch.<name>.rebase` value; `None` for one git wouldn't accept.
pub fn strategy_from_pull_rebase(value: &str) -> Option<PullStrategy> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" | "interactive" | "i" | "preserve" | "p" => {
            Some(PullStrategy::Rebase)
        }
        "merges" | "m" => Some(PullStrategy::RebaseMerges),
        "false" | "no" | "off" | "0" => Some(PullStrategy::Merge),
        _ => None,
    }
}

#[derive(Debug, Error)]
pub enum RemoteError {
    #[error("git remote operation failed: {0}")]
    Git(#[from] git2::Error),
    #[error("remote URLs must not contain embedded credentials")]
    CredentialBearingUrl,
    #[error(
        "Remote '{name}' wasn't removed: it is the upstream of {}. Try again to remove it and \
         clear the upstream.",
        .branches.join(", ")
    )]
    RemoteInUse { name: String, branches: Vec<String> },
    /// The fast-forward would overwrite local changes (staged or not) to `paths`, or untracked
    /// files there; nothing changed. Changes to other files don't stop a pull (#1152).
    #[error("the pull would overwrite your local changes to {}", .paths.join(", "))]
    DirtyWorktree { paths: Vec<String> },
    #[error("cannot pull while HEAD is detached")]
    DetachedHead,
    /// A pull that rebases into a branch without commits while the index holds staged changes
    /// (#1366), refused as git refuses it; nothing changed.
    #[error(
        "Updating an unborn branch with changes added to the index isn't possible when the pull \
         rebases. Unstage them, then try again."
    )]
    UnbornWithStagedChanges,
    /// `merge.verifySignatures` and the commit a pull would fast-forward to has no good,
    /// trusted signature (#1440), refused with git's words; nothing changed.
    #[error(transparent)]
    Unverified(#[from] crate::signing::UnverifiedCommit),
    /// A pull request fetch (#1348) whose remote doesn't advertise `{0}`; nothing was written.
    #[error("the remote has no {0}; the pull request may be closed or its branch deleted")]
    MissingRemoteRef(String),
    /// A pull request's source branch name (from the provider) that isn't a valid branch name
    /// (#1348); nothing was fetched.
    #[error("the pull request's branch name '{0}' isn't a valid branch name")]
    InvalidBranchName(String),
    #[error("untracked or ignored files would be overwritten by the pull")]
    CheckoutConflict,
    /// Windows: a fast-forward pull stopped at a file another program holds open; what its
    /// checkout had written was put back (#321).
    #[error(transparent)]
    HeldOpen(#[from] crate::HeldOpen),
    #[error("current branch has no upstream")]
    NoUpstream,
    /// No fetch refspec of `remote` maps the upstream branch `branch` to a local ref (#1407):
    /// git's "upstream branch not stored as a remote-tracking branch". Nothing changed.
    #[error(
        "the upstream branch '{branch}' isn't stored as a remote-tracking branch: no fetch \
         refspec of remote '{remote}' maps it"
    )]
    UpstreamNotTracked { remote: String, branch: String },
    #[error("push was rejected because it was not a fast-forward")]
    NonFastForward,
    /// Push notes (#1377) without a notes ref `{0}`: nothing to push, nothing was sent.
    #[error("there are no notes in {0} to push")]
    NoNotes(String),
    #[error("the remote rejected a pushed reference")]
    RejectedRemoteRef,
    #[error("the remote branch changed since the last fetch")]
    StaleLease,
    /// A force push whose remote-tracking branch moved after its confirmation was shown (#1493):
    /// nothing was sent.
    #[error(
        "{tracking} changed since the force push was shown to you (a fetch brought new commits). \
         Review it and force push again."
    )]
    LeaseMovedSinceShown { tracking: String },
    /// A force push over a remote-tracking tip the local branch never had (#1493), as git's
    /// `--force-if-includes` refuses it: nothing was sent. `authors` names who wrote the commits
    /// never had locally; `count` is 0 when all of them were, long ago.
    #[error("{}", not_integrated_message(tracking, *count, authors))]
    NotIntegrated {
        tracking: String,
        count: usize,
        authors: String,
    },
    #[error("the transfer was cancelled")]
    Cancelled,
    /// Connecting to the remote failed at the network level (the host name did not resolve, the
    /// connection was refused or timed out) before anything was transferred (#462). Reported
    /// as `TransferFailed`, like any other transport failure.
    #[error("could not reach the remote: {0}")]
    Unreachable(#[source] git2::Error),
    /// `push.default` does not settle where `local_branch` goes on `remote` (e.g. `simple` with a
    /// differently named upstream): the caller must ask, e.g. with the "Push to…" dialog.
    #[error(
        "push.default does not choose where to push '{local_branch}' on '{remote}'; use Push to… to pick the remote branch"
    )]
    PushTargetNeedsChoice {
        remote: String,
        local_branch: String,
    },
    /// `remote.<remote>.push` has entries, and none of them pushes `local_branch` (#1325): `git
    /// push` would push nothing of it. Nothing was sent.
    #[error(
        "remote.{remote}.push doesn't push '{local_branch}'; use Push to… to pick the remote branch"
    )]
    PushRefspecSkipsBranch {
        remote: String,
        local_branch: String,
    },
    /// A gate hook (`pre-push`) failed; nothing was sent. `output` is what the user sees.
    #[error("the {hook} hook failed")]
    HookFailed { hook: String, output: String },
    #[error("{0}")]
    Hook(#[from] crate::hooks::HookError),
    #[error("{0}")]
    LinkedFolder(#[from] crate::LinkedFolder),
    #[error(transparent)]
    CaseCollision(#[from] crate::CaseCollision),
    /// `core.ignorecase` is on and the step's result holds two paths that differ only in case
    /// which HEAD doesn't (#522): the index would keep only one. Nothing the step would write
    /// was written.
    #[error(transparent)]
    CasePairBroughtIn(#[from] crate::CasePairBroughtIn),
    /// `core.ignorecase` can't be read, so the case-collision check can't run (#225).
    #[error(transparent)]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    /// A file the pull writes uses an external filter driver (#1063); nothing changed.
    #[error(transparent)]
    ExternalFilter(#[from] crate::ExternalFilter),
    /// A setting written without a value that libgit2 can't rewrite or read (#1180).
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
    /// Signing an annotated tag failed (`tag.gpgSign`, #1298); no tag was written.
    #[error(transparent)]
    Sign(#[from] crate::signing::SignError),
    /// Stashing the local changes for `merge.autoStash` or `rebase.autoStash`, or putting them
    /// back, failed (#1332).
    #[error(transparent)]
    Stash(#[from] crate::stash::StashError),
    /// `submodule.recurse` is on: the pull is done, but a submodule wasn't moved to its recorded
    /// commit (#1403).
    #[error(transparent)]
    SubmodulesNotUpdated(#[from] crate::submodule::SubmodulesNotUpdated),
    /// A pull that rebases with `submodule.recurse`: the branch's own commits record a submodule
    /// change (#1411); nothing changed.
    #[error(transparent)]
    SubmoduleCommits(#[from] crate::submodule::SubmoduleCommitsToRebase),
    /// `push.recurseSubmodules` stopped a push (#1442); nothing of the superproject was sent.
    #[error(transparent)]
    Submodules(#[from] crate::push_submodules::SubmodulePushError),
    /// Uploading the Git LFS objects of a push failed (#1470); nothing of it was sent.
    #[error("{0}")]
    Lfs(String),
    /// The checkout ran, but HEAD or the branch couldn't be moved, and the files didn't all come
    /// back (#1544).
    #[error(transparent)]
    FilesNotPutBack(#[from] crate::before_checkout::FilesNotPutBack),
}

impl RemoteError {
    pub fn transfer_error_kind(&self) -> TransferErrorKind {
        match self {
            Self::Cancelled => TransferErrorKind::Cancelled,
            Self::NonFastForward => TransferErrorKind::NonFastForward,
            Self::RejectedRemoteRef => TransferErrorKind::RejectedRemoteRef,
            Self::StaleLease | Self::LeaseMovedSinceShown { .. } | Self::NotIntegrated { .. } => {
                TransferErrorKind::StaleLease
            }
            Self::HookFailed { .. } | Self::Hook(crate::hooks::HookError::Spawn { .. }) => {
                TransferErrorKind::HookFailed
            }
            Self::Hook(crate::hooks::HookError::Cancelled { .. }) => TransferErrorKind::Cancelled,
            Self::Git(error) if error.code() == ErrorCode::NotFastForward => {
                TransferErrorKind::NonFastForward
            }
            Self::Git(error) if error.message() == MISSING_CREDENTIAL_ERROR => {
                TransferErrorKind::MissingCredential
            }
            Self::Git(error) if error.message() == CREDENTIAL_STORE_FAILURE_ERROR => {
                TransferErrorKind::CredentialStoreFailure
            }
            Self::Git(error) if error.message() == SSH_AGENT_FAILURE_ERROR => {
                TransferErrorKind::SshAgentFailure
            }
            Self::Git(error) | Self::Unreachable(error)
                if error.class() == git2::ErrorClass::Ssh
                    && error.code() == ErrorCode::Certificate =>
            {
                TransferErrorKind::SshHostKey
            }
            Self::Git(error) if error.message() == SSH_KEY_PASSPHRASE_ERROR => {
                TransferErrorKind::SshKeyPassphrase
            }
            Self::Git(error) | Self::Unreachable(error)
                if error.message() == PLAIN_HTTP_PROXY_ERROR =>
            {
                TransferErrorKind::ProxyUnsupported
            }
            _ if crate::held_lock::is_lock_held(self) => TransferErrorKind::LockHeld,
            _ => TransferErrorKind::TransferFailed,
        }
    }
}

/// Fetches `remote_name`, reporting progress through `reporter`.
///
/// `cancel` is polled from inside libgit2's own progress callbacks — the only place a caller can
/// interrupt a transfer that is already blocked in network I/O. Returning `false` from
/// `transfer_progress`/`sideband_progress` makes libgit2 abort the transfer, which surfaces here
/// as a generic `git2::Error` (libgit2 does not give the abort its own error code), so `cancel`
/// is polled once more after the failure to tell a cancellation from a real transport failure.
pub fn fetch_remote(
    repo: &Repository,
    remote_name: &str,
    prune: Option<bool>,
    operation_id: String,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    fetch_with(
        repo,
        remote_name,
        None,
        prune,
        0,
        TransferOperation::Fetch,
        &operation_id,
        credentials,
        reporter,
        cancel,
    )
}

/// The fetch of a pull of `remote_branch` (`branch.<name>.merge`) from `remote_name`, as
/// `git pull` runs it: [`fetch_remote`], and when no fetch refspec of the remote maps the merge
/// ref, that ref too, into `FETCH_HEAD` only and marked for merge (#1413), where
/// [`pull_after_fetch`] reads it. A merge ref the remote doesn't have fails the fetch
/// (`MissingRemoteRef`, git: "couldn't find remote ref") before anything is written.
pub fn fetch_for_pull(
    repo: &Repository,
    remote_name: &str,
    remote_branch: &str,
    operation_id: String,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let source = merge_source(remote_branch);
    let only = match upstream_tracking_ref(
        &mut crate::remote_cache::Remotes::new(repo),
        remote_name,
        remote_branch,
    ) {
        Some(_) => None,
        None => Some(ExplicitFetch {
            refspecs: vec![source.clone()],
            url: None,
            with_configured: true,
        }),
    };
    fetch_with(
        repo,
        remote_name,
        only.as_ref(),
        None,
        0,
        TransferOperation::Fetch,
        &operation_id,
        credentials,
        reporter,
        cancel,
    )?;
    if only.is_some() {
        mark_only_for_merge(repo, &source)?;
    }
    Ok(())
}

/// Marks every `FETCH_HEAD` entry but `source`'s `not-for-merge`, as `git fetch` writes it for a
/// pull: libgit2 marks each entry of a refspec without wildcards for merge, so `git merge
/// FETCH_HEAD` would merge them all.
fn mark_only_for_merge(repo: &Repository, source: &str) -> Result<(), RemoteError> {
    let path = repo.path().join(FETCH_HEAD);
    let io = |error: std::io::Error| git2::Error::from_str(&format!("FETCH_HEAD: {error}"));
    let text = std::fs::read_to_string(&path).map_err(io)?;
    let mut marked = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut fields = line.splitn(3, '\t');
        match (fields.next(), fields.next(), fields.next()) {
            (Some(id), Some(""), Some(description))
                if fetch_head_description(description.trim_end()).0.as_deref() != Some(source) =>
            {
                marked.push_str(&format!("{id}\tnot-for-merge\t{description}"));
            }
            _ => marked.push_str(line),
        }
    }
    std::fs::write(&path, marked).map_err(io)?;
    Ok(())
}

/// `fetch_remote`, reporting progress as `operation` (the background fetch reports its own).
#[allow(clippy::too_many_arguments)]
pub fn fetch_remote_as(
    operation: TransferOperation,
    repo: &Repository,
    remote_name: &str,
    prune: Option<bool>,
    operation_id: &str,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    fetch_with(
        repo,
        remote_name,
        None,
        prune,
        0,
        operation,
        operation_id,
        credentials,
        reporter,
        cancel,
    )
}

/// Fetches every remote in `repo.remotes()` order under one `operation_id`, but those
/// `git fetch --all` leaves out (`remote.<name>.skipFetchAll`, #1408), reporting progress as
/// `TransferOperation::FetchAll`. A remote that fails (transport, credentials) is recorded in
/// `failed` and the next one is tried; a cancel stops the loop with `Cancelled` (remotes fetched
/// so far stay fetched). `credentials_for` builds each remote's credential provider.
pub fn fetch_all<'c>(
    repo: &Repository,
    prune: Option<bool>,
    operation_id: String,
    credentials_for: &mut dyn FnMut(&str) -> Result<BoxedCredentialProvider<'c>, RemoteError>,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<FetchAllOutcome, RemoteError> {
    fetch_all_as(
        TransferOperation::FetchAll,
        repo,
        prune,
        operation_id,
        credentials_for,
        reporter,
        cancel,
    )
}

/// `fetch_all`, reporting progress as `operation` (`FetchAll`, or `BackgroundFetch` for the
/// fetch the app starts on its own).
pub fn fetch_all_as<'c>(
    operation: TransferOperation,
    repo: &Repository,
    prune: Option<bool>,
    operation_id: String,
    credentials_for: &mut dyn FnMut(&str) -> Result<BoxedCredentialProvider<'c>, RemoteError>,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<FetchAllOutcome, RemoteError> {
    let names = fetch_all_remote_names(repo)?;
    let mut outcome = FetchAllOutcome::default();
    for name in names {
        if cancel() {
            return Err(RemoteError::Cancelled);
        }
        let result = credentials_for(&name).and_then(|mut provider| {
            fetch_with(
                repo,
                &name,
                None,
                prune,
                0,
                operation,
                &operation_id,
                provider.as_mut(),
                reporter,
                cancel,
            )
        });
        match result {
            Ok(()) => outcome.fetched.push(name),
            Err(RemoteError::Cancelled) => return Err(RemoteError::Cancelled),
            Err(error) => outcome.failed.push((name, error.transfer_error_kind())),
        }
    }
    Ok(outcome)
}

/// The remotes Fetch all and the background fetch fetch, in `repo.remotes()` order: every one
/// but those `git fetch --all` leaves out (#1408).
pub fn fetch_all_remote_names(repo: &Repository) -> Result<Vec<String>, git2::Error> {
    let skipped = skipped_by_fetch_all(&crate::remote_url_includes::config(repo)?.snapshot()?)?;
    Ok(repo
        .remotes()?
        .iter()
        .flatten()
        .flatten()
        .filter(|name| !skipped.contains(*name))
        .map(str::to_string)
        .collect())
}

/// The remotes `git fetch --all` leaves out (#1408): those whose `remote.<name>.skipFetchAll`
/// or `remote.<name>.skipDefaultUpdate` is true. git's `remote.c` reads both keys into one flag,
/// so the last of them in the config decides; a key without a value is true.
fn skipped_by_fetch_all(config: &git2::Config) -> Result<BTreeSet<String>, git2::Error> {
    let mut skipped = BTreeSet::new();
    let mut entries = config.entries(None)?;
    while let Some(entry) = entries.next() {
        let entry = entry?;
        let Ok(name) = entry.name() else {
            continue;
        };
        let Some(rest) = name.strip_prefix("remote.") else {
            continue;
        };
        let Some((remote, key)) = rest.rsplit_once('.') else {
            continue;
        };
        if key != "skipfetchall" && key != "skipdefaultupdate" {
            continue;
        }
        // A key without a value is true; git2's `value` panics on one.
        let skip = match entry.has_value() {
            true => match entry.value() {
                Ok(value) => git2::Config::parse_bool(value)?,
                Err(_) => continue,
            },
            false => true,
        };
        if skip {
            skipped.insert(remote.to_string());
        } else {
            skipped.remove(remote);
        }
    }
    Ok(skipped)
}

/// Fetches `remote_name` with more history than a plain fetch (#1319): see [`HistoryFetch`].
/// Progress, cancel and errors as [`fetch_remote`]'s.
pub fn fetch_history(
    repo: &Repository,
    remote_name: &str,
    history: HistoryFetch,
    operation_id: String,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    // A depth asked of a complete repository would make it shallow: there it is a plain fetch.
    let depth = match history {
        HistoryFetch::Deepen(more) if repo.is_shallow() => {
            let depth = current_depth(repo, remote_name)?.saturating_add(u64::from(more));
            // Past `i32::MAX`, libgit2's "unshallow", it is the whole history anyway.
            i32::try_from(depth).unwrap_or(i32::MAX)
        }
        HistoryFetch::Unshallow if repo.is_shallow() => i32::MAX,
        HistoryFetch::AllBranches => {
            fetch_every_branch(repo, remote_name)?;
            0
        }
        _ => 0,
    };
    fetch_with(
        repo,
        remote_name,
        None,
        None,
        depth,
        TransferOperation::Fetch,
        &operation_id,
        credentials,
        reporter,
        cancel,
    )
}

/// How deep the history of `remote_name`'s branches is (#1319): one more than the longest of
/// the shortest paths from a remote-tracking branch (`HEAD` when there is none) down to a
/// commit. A fetch with this depth plus `n` deepens each shallow boundary by about `n`, as
/// `git fetch --deepen=<n>` does, while the remote's branches haven't moved; libgit2 can only
/// ask for a depth from the branch tips.
///
/// The parents are read from the commit objects and the shallow file as it is now: libgit2
/// keeps the commits it parsed before an earlier fetch of this `repo` deepened the history,
/// with the parents they had then.
fn current_depth(repo: &Repository, remote_name: &str) -> Result<u64, git2::Error> {
    let mut tips: Vec<git2::Oid> = Vec::new();
    for reference in repo.references_glob(&format!("refs/remotes/{remote_name}/*"))? {
        let reference = reference?;
        if let Ok(commit) = reference.peel_to_commit() {
            tips.push(commit.id());
        }
    }
    if tips.is_empty() {
        if let Ok(commit) = repo.head().and_then(|head| head.peel_to_commit()) {
            tips.push(commit.id());
        }
    }
    let mut distance: std::collections::HashMap<git2::Oid, u64> = std::collections::HashMap::new();
    let mut queue: std::collections::VecDeque<git2::Oid> = std::collections::VecDeque::new();
    for tip in tips {
        if distance.insert(tip, 0).is_none() {
            queue.push_back(tip);
        }
    }
    let odb = repo.odb()?;
    let shallow = crate::graph::shallow_commits(repo);
    let mut deepest = 0;
    while let Some(id) = queue.pop_front() {
        let here = distance[&id];
        deepest = deepest.max(here);
        if shallow.contains(&id) {
            continue;
        }
        for parent in raw_parents(&odb, id)? {
            if !odb.exists(parent) {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = distance.entry(parent) {
                slot.insert(here + 1);
                queue.push_back(parent);
            }
        }
    }
    Ok(deepest + 1)
}

/// The parents a commit object names, whatever the shallow file says.
fn raw_parents(odb: &git2::Odb<'_>, id: git2::Oid) -> Result<Vec<git2::Oid>, git2::Error> {
    let object = odb.read(id)?;
    let header = object.data().split(|byte| *byte == b'\n');
    Ok(header
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.strip_prefix(b"parent "))
        .filter_map(|hex| git2::Oid::from_str(std::str::from_utf8(hex).ok()?).ok())
        .collect())
}

/// Makes `remote_name` fetch every branch, as `git remote set-branches <remote> '*'` does: its
/// fetch refspecs are replaced by `+refs/heads/*:refs/remotes/<remote>/*`.
fn fetch_every_branch(repo: &Repository, remote_name: &str) -> Result<(), git2::Error> {
    let mut config = repo.config()?.open_level(git2::ConfigLevel::Local)?;
    match config.remove_multivar(&format!("remote.{remote_name}.fetch"), ".*") {
        Ok(()) => {}
        Err(error) if error.code() == ErrorCode::NotFound => {}
        Err(error) => return Err(error),
    }
    repo.remote_add_fetch(
        remote_name,
        &format!("+refs/heads/*:refs/remotes/{remote_name}/*"),
    )
}

/// Whether `remote` fetches one branch only (#1319): it has fetch refspecs and none of them
/// takes every branch (`refs/heads/*`).
fn fetches_single_branch(remote: &git2::Remote<'_>) -> Result<bool, git2::Error> {
    let refspecs = remote.fetch_refspecs()?;
    let sources: Vec<&str> = refspecs
        .iter()
        .flatten()
        .flatten()
        .map(|refspec| {
            let refspec = refspec.strip_prefix('+').unwrap_or(refspec);
            refspec.split(':').next().unwrap_or_default()
        })
        .collect();
    Ok(!sources.is_empty() && !sources.contains(&"refs/heads/*"))
}

#[allow(clippy::too_many_arguments)]
fn fetch_with(
    repo: &Repository,
    remote_name: &str,
    only: Option<&ExplicitFetch>,
    prune: Option<bool>,
    depth: i32,
    operation: TransferOperation,
    operation_id: &str,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let mut remote = match only.and_then(|only| only.url.as_deref()) {
        Some(url) => repo.remote_anonymous(url)?,
        // Its URL as an included `insteadOf` rewrites it (#1409).
        None => crate::remote_url_includes::find_remote(repo, remote_name)?,
    };
    let refspecs = match only {
        Some(only) if only.with_configured => {
            let mut configured = fetch_refspecs(&repo.config()?, &remote, remote_name)?;
            if configured.is_empty() {
                configured = remote
                    .fetch_refspecs()?
                    .iter()
                    .flatten()
                    .flatten()
                    .map(str::to_string)
                    .collect();
            }
            // The explicit ones first: libgit2 writes `FETCH_HEAD` in this order, and git reads
            // its first line as the revision `FETCH_HEAD`, the one `git pull` merges.
            only.refspecs.iter().cloned().chain(configured).collect()
        }
        Some(only) => only.refspecs.clone(),
        None => fetch_refspecs(&repo.config()?, &remote, remote_name)?,
    };
    let settings = crate::remote_url_includes::config(repo)?;
    if let Ok(url) = remote.url() {
        crate::network::refuse_plain_http_through_proxy(&settings, Some(remote_name), url)?;
    }
    let mut helped = None;
    let credentials = with_helpers(credentials, &settings, cancel, &mut helped);
    let credentials = RefCell::new(credentials);
    let reporter = RefCell::new(reporter);
    // Nobody asked for a background fetch: an SSH program must not ask anything either (#1264).
    let _no_prompts = (operation == TransferOperation::BackgroundFetch)
        .then(crate::ssh_program::NoPrompts::enter);

    // Connect first, on its own: `download` below reuses this connection (libgit2's
    // `connect_or_reset_options`), so the fetch is the same, but the caller learns when the
    // remote answered (`TransferReporter::connected`), and a network-level connect failure is
    // told apart from a failure later in the transfer (#462).
    let tls = crate::network::TlsSettings::prepare(&settings)?;
    let remote_url = remote.url().unwrap_or_default().to_string();
    let proxy = || crate::network::proxy_options(&settings, Some(remote_name), &remote_url);
    let headers = crate::network::extra_headers(&settings, &remote_url);
    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    let mut connect_callbacks = RemoteCallbacks::new();
    connect_callbacks.credentials(|url, username, allowed| {
        credentials.borrow_mut().credential(url, username, allowed)
    });
    tls.check_certificates(&remote_url, &mut connect_callbacks);
    let local = !remote.url().is_ok_and(|url| !is_local_url(url));
    let mut connection = crate::network::connect(
        &mut remote,
        Direction::Fetch,
        connect_callbacks,
        proxy(),
        &headers,
    )
    .map_err(|error| connect_error(cancel, error, local))?;
    credentials.borrow_mut().accepted();
    if !reporter.borrow_mut().connected() || cancel() {
        return Err(RemoteError::Cancelled);
    }
    // As `git fetch <remote>` (a pull's fetch too, which also fetches the remote's own
    // refspecs), not a fetch of given refspecs only (#1437).
    let head_branch = match only {
        Some(only) if !only.with_configured => None,
        _ => advertised_head_branch(connection.list()?),
    };
    if let Some(only) = only {
        let advertised: Vec<String> = connection
            .list()?
            .iter()
            .map(|head| head.name().to_string())
            .collect();
        for refspec in &only.refspecs {
            let source = refspec
                .trim_start_matches('+')
                .split_once(':')
                .map_or(refspec.as_str(), |(source, _)| source);
            if !advertised.iter().any(|name| name == source) {
                return Err(RemoteError::MissingRemoteRef(source.to_string()));
            }
        }
    }

    let mut callbacks = RemoteCallbacks::new();

    callbacks.credentials(|url, username, allowed| {
        credentials.borrow_mut().credential(url, username, allowed)
    });
    callbacks.transfer_progress(|progress| {
        if cancel() {
            return false;
        }
        reporter.borrow_mut().report(TransferProgress {
            operation_id: operation_id.to_string(),
            operation,
            phase: TransferPhase::Receiving,
            current: progress.received_objects(),
            total: progress.total_objects(),
            received_bytes: progress.received_bytes(),
            message: None,
        });
        true
    });
    callbacks.sideband_progress(|message| {
        if cancel() {
            return false;
        }
        reporter.borrow_mut().report(TransferProgress {
            operation_id: operation_id.to_string(),
            operation,
            phase: TransferPhase::Receiving,
            current: 0,
            total: 0,
            received_bytes: 0,
            message: sanitize_remote_message(message),
        });
        true
    });
    tls.check_certificates(&remote_url, &mut callbacks);
    let mut options = FetchOptions::new();
    options
        .remote_callbacks(callbacks)
        .proxy_options(proxy())
        .custom_headers(&header_refs)
        .depth(depth);

    // libgit2's `git_remote_fetch`, step by step, so the caller is asked between downloading
    // and writing (#1064): `download` writes only a new pack, which no ref names yet.
    let remote = connection.remote();
    remote
        .download(&refspecs, Some(&mut options))
        .map_err(|error| cancellation_or(cancel, error))?;
    drop(options);
    let _ = remote.disconnect();
    if !reporter.borrow_mut().writing() || cancel() {
        return Err(RemoteError::Cancelled);
    }

    let mut callbacks = RemoteCallbacks::new();
    callbacks.update_tips(|reference, _old, new| {
        if cancel() {
            return false;
        }
        // Only `prune` below deletes a ref, and reports it with a zero new id.
        if new.is_zero() {
            reporter.borrow_mut().pruned(reference);
        }
        reporter.borrow_mut().report(TransferProgress {
            operation_id: operation_id.to_string(),
            operation,
            phase: TransferPhase::Updating,
            current: 0,
            total: 0,
            received_bytes: 0,
            message: None,
        });
        true
    });
    remote
        .update_tips(
            Some(&mut callbacks),
            RemoteUpdateFlags::UPDATE_FETCHHEAD,
            AutotagOption::Unspecified,
            Some(&format!("fetch {remote_name}")),
        )
        .map_err(|error| cancellation_or(cancel, error))?;
    let prune = match prune {
        _ if only.is_some_and(|only| !only.with_configured) => false,
        Some(prune) => prune,
        None => effective_prune(&settings, remote_name)?,
    };
    if prune {
        remote
            .prune(Some(callbacks))
            .map_err(|error| cancellation_or(cancel, error))?;
    }
    if let Some(branch) = head_branch {
        let note = follow_remote_head(repo, &settings, remote_name, &branch)?;
        if let Some(note) = note {
            reporter.borrow_mut().note(&note);
        }
    }
    Ok(())
}

/// How a fetch treats `refs/remotes/<remote>/HEAD` (#1437): `remote.<name>.followRemoteHEAD`,
/// else `fetch.followRemoteHEAD`, as git 2.48+ reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FollowRemoteHead {
    /// Create it when missing (git's default).
    Create,
    /// Also move it when the remote's HEAD names another branch.
    Always,
    /// Leave it alone.
    Never,
    /// As `Create`, and say when it names another branch than the remote's HEAD, unless that
    /// is the branch given (`warn-if-not-<branch>`).
    Warn(Option<String>),
}

fn follow_remote_head_setting(
    config: &git2::Config,
    remote_name: &str,
) -> Result<FollowRemoteHead, git2::Error> {
    for key in [
        format!("remote.{remote_name}.followRemoteHEAD"),
        "fetch.followRemoteHEAD".to_string(),
    ] {
        // git ignores a value it doesn't know (case matters), keeping what came before.
        let mode = match config_string(config, &key)?.as_deref() {
            Some("create") => FollowRemoteHead::Create,
            Some("always") => FollowRemoteHead::Always,
            Some("never") => FollowRemoteHead::Never,
            Some("warn") => FollowRemoteHead::Warn(None),
            Some(value) if value.starts_with("warn-if-not-") => {
                FollowRemoteHead::Warn(value.strip_prefix("warn-if-not-").map(str::to_string))
            }
            _ => continue,
        };
        return Ok(mode);
    }
    Ok(FollowRemoteHead::Create)
}

/// The branch a remote's HEAD names, as `git fetch` finds it: the branch its symbolic HEAD names,
/// else the one branch at HEAD's commit; `None` without HEAD, for an unborn HEAD, or when several
/// branches are at its commit.
fn advertised_head_branch(heads: &[git2::RemoteHead<'_>]) -> Option<String> {
    let head = heads.iter().find(|head| head.name() == "HEAD")?;
    let mut branches = heads
        .iter()
        .filter(|branch| branch.name().starts_with("refs/heads/"));
    let found: Vec<&str> = match head.symref_target() {
        Some(target) => branches
            .find(|branch| branch.name() == target)
            .map(|branch| branch.name())
            .into_iter()
            .collect(),
        None => branches
            .filter(|branch| branch.oid() == head.oid())
            .map(|branch| branch.name())
            .collect(),
    };
    match found.as_slice() {
        [one] => one.strip_prefix("refs/heads/").map(str::to_string),
        _ => None,
    }
}

/// Points `refs/remotes/<remote>/HEAD` at `refs/remotes/<remote>/<branch>` once that exists, as
/// `git fetch` does after the fetch, under the remote's `followRemoteHEAD`; reflog `fetch`.
/// What `warn` says, in git's words, when the ref names another branch or a commit.
fn follow_remote_head(
    repo: &Repository,
    config: &git2::Config,
    remote_name: &str,
    branch: &str,
) -> Result<Option<String>, RemoteError> {
    let mode = follow_remote_head_setting(config, remote_name)?;
    if mode == FollowRemoteHead::Never {
        return Ok(None);
    }
    let head = format!("refs/remotes/{remote_name}/HEAD");
    let target = format!("refs/remotes/{remote_name}/{branch}");
    if repo.find_reference(&target).is_err() {
        return Ok(None);
    }
    let current = match repo.find_reference(&head) {
        Ok(reference) => Some(reference),
        Err(error) if error.code() == ErrorCode::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let Some(current) = current else {
        repo.reference_symbolic(&head, &target, true, "fetch")?;
        log_remote_head(repo, config, &head)?;
        return Ok(None);
    };
    match mode {
        FollowRemoteHead::Always => {
            repo.reference_symbolic(&head, &target, true, "fetch")?;
            log_remote_head(repo, config, &head)?;
            Ok(None)
        }
        FollowRemoteHead::Warn(quiet_for) if quiet_for.as_deref() != Some(branch) => {
            let ours = match current.symbolic_target()? {
                Some(name) => match name.strip_prefix(&format!("refs/remotes/{remote_name}/")) {
                    Some(ours) if ours != branch => format!("'{ours}'"),
                    _ => return Ok(None),
                },
                None => match current.target() {
                    Some(commit) => format!("a detached HEAD pointing to '{commit}'"),
                    None => return Ok(None),
                },
            };
            Ok(Some(format!(
                "'HEAD' at '{remote_name}' is '{branch}', but we have {ours} locally."
            )))
        }
        _ => Ok(None),
    }
}

/// git's reflog entry `fetch` for the remote's HEAD, which libgit2 writes for no symbolic ref
/// but `HEAD`: under `core.logAllRefUpdates` (on by default outside a bare repository), also
/// when the ref already named that branch, as git writes it. Without an identity it is left out.
fn log_remote_head(
    repo: &Repository,
    config: &git2::Config,
    head: &str,
) -> Result<(), git2::Error> {
    let logs = match config_string(config, "core.logAllRefUpdates")? {
        Some(value) if value.eq_ignore_ascii_case("always") => true,
        Some(value) => git2::Config::parse_bool(value).unwrap_or(false),
        None => !repo.is_bare(),
    };
    let Ok(committer) = crate::identity::committer(repo) else {
        return Ok(());
    };
    if !logs {
        return Ok(());
    }
    let commit = repo.refname_to_id(head)?;
    let mut reflog = repo.reflog(head)?;
    reflog.append(commit, &committer, Some("fetch"))?;
    reflog.write()
}

/// Classifies a failed transfer: libgit2 reports a callback-initiated abort as an ordinary
/// error, so the only way to tell "the user cancelled" from "the transport broke" is to ask the
/// cancel signal again now that the call has returned.
fn cancellation_or(cancel: &dyn Fn() -> bool, error: git2::Error) -> RemoteError {
    if cancel() {
        RemoteError::Cancelled
    } else {
        RemoteError::Git(error)
    }
}

/// Classifies a failed connect: a cancel, a network-level failure (`Unreachable`), or any other
/// error (credentials, HTTP status, TLS, a local path that isn't a repository). A remote on the
/// file system is never unreachable: on Windows libgit2 reads a missing `C:\…` path as an
/// SSH host `C` and fails to resolve it.
fn connect_error(cancel: &dyn Fn() -> bool, error: git2::Error, local: bool) -> RemoteError {
    if cancel() {
        RemoteError::Cancelled
    } else if !local && is_network_failure(&error) {
        RemoteError::Unreachable(error)
    } else {
        RemoteError::Git(error)
    }
}

/// A remote URL that names a path, not a host: `file://`, or an absolute or relative path.
pub(crate) fn is_local_url(url: &str) -> bool {
    if url.starts_with("file://") || std::path::Path::new(url).is_absolute() {
        return true;
    }
    // `scheme://` and scp-like `[user@]host:path` name a host; anything else is a path.
    !(url.contains("://")
        || url
            .split_once(':')
            .is_some_and(|(host, _)| !host.contains('/')))
}

/// libgit2 gives no error code for a host it couldn't reach, only its messages. Its socket
/// stream (HTTP(S) and SSH on Unix, SSH on Windows): the name didn't resolve, or no address
/// accepted the connection (refused, unreachable, timed out). WinHTTP (HTTP(S) on Windows): the
/// request could not be sent, with the system's reason (class `Os`). Other errors (an unsupported
/// URL, a protocol error, an HTTP status) are not about reaching the host. Pinned by
/// `a_fetch_whose_connection_is_refused_is_unreachable` and
/// `fetch_from_an_unreachable_remote_fails_without_creating_a_tracking_ref`.
fn is_network_failure(error: &git2::Error) -> bool {
    let message = error.message();
    match error.class() {
        ErrorClass::Net | ErrorClass::Os => {
            message.starts_with("failed to connect to ")
                || message.starts_with("failed to resolve address for ")
                || (error.class() == ErrorClass::Os
                    && message.starts_with("failed to send request: "))
        }
        _ => false,
    }
}

/// The repository's tags in `git tag -l` order: by name, or as `tag.sort` asks when it names
/// only keys Browsitory follows (`tag_sort`, #1351).
pub fn list_tags(repo: &Repository) -> Result<Vec<TagInfo>, RemoteError> {
    let mut tags = Vec::new();
    for name in repo.tag_names(None)?.iter().flatten().flatten() {
        let reference = repo.find_reference(&format!("refs/tags/{name}"))?;
        let target_id = reference
            .target()
            .ok_or_else(|| git2::Error::from_str("tag reference has no direct target"))?;
        let commit_id = reference
            .peel_to_commit()
            .ok()
            .map(|commit| commit.id().to_string());
        if let Ok(tag) = repo.find_tag(target_id) {
            let tagger = tag.tagger();
            let timestamp = tagger.as_ref().map(|signature| signature.when().seconds());
            tags.push(TagInfo {
                name: name.to_string(),
                target_id: tag.target_id().to_string(),
                commit_id,
                annotated: true,
                message: tag.message()?.map(|message| {
                    crate::signing::tag_message_without_signature(message).to_string()
                }),
                tagger_name: tagger
                    .as_ref()
                    .and_then(|signature| signature.name().ok().map(str::to_string)),
                timestamp,
                creator_timestamp: timestamp,
                version_rank: 0,
            });
        } else {
            let creator_timestamp = repo
                .find_commit(target_id)
                .ok()
                .map(|commit| commit.committer().when().seconds());
            tags.push(TagInfo {
                name: name.to_string(),
                target_id: target_id.to_string(),
                commit_id,
                annotated: false,
                message: None,
                tagger_name: None,
                timestamp: None,
                creator_timestamp,
                version_rank: 0,
            });
        }
    }
    let sort = crate::tag_sort::TagSort::from_config(&crate::remote_url_includes::config(repo)?);
    let entries: Vec<crate::tag_sort::SortEntry> = tags
        .iter()
        .map(|tag| crate::tag_sort::SortEntry {
            name: &tag.name,
            creator_timestamp: tag.creator_timestamp,
            tagger_timestamp: tag.timestamp,
        })
        .collect();
    let ranks = sort.version_ranks(&entries);
    let order = sort.listing_order(&entries);
    drop(entries);
    for (tag, rank) in tags.iter_mut().zip(ranks) {
        tag.version_rank = rank;
    }
    let mut slots: Vec<Option<TagInfo>> = tags.into_iter().map(Some).collect();
    Ok(order
        .into_iter()
        .filter_map(|index| slots[index].take())
        .collect())
}

/// Tags `target` (a full commit id), or HEAD's commit when `None`. A lightweight tag without
/// `message`, an annotated one with it (cleaned up as `git tag -a -m` cleans it, #1328, the
/// tagger the committer identity), signed as `tag.gpgSign` or `tag.forceSignAnnotated` ask
/// (`signing::create_tag_with`, bounded by `SIGN_TIMEOUT`). An id that names no commit is an error, and never a
/// revision expression: `HEAD~1` or a short id is refused like an unknown id.
pub fn create_tag(
    repo: &Repository,
    name: &str,
    message: Option<&str>,
    target: Option<&str>,
) -> Result<(), RemoteError> {
    validate_tag_name(name)?;
    let target = match target {
        Some(id) => {
            let oid = git2::Oid::from_str(id)?;
            if id.len() != oid.to_string().len() {
                return Err(git2::Error::from_str("tag target is not a full commit id").into());
            }
            repo.find_commit(oid)?.into_object()
        }
        None => repo.head()?.peel_to_commit()?.into_object(),
    };
    match message {
        Some(message) => {
            let tagger = crate::identity::committer(repo)?;
            // `git tag -a -m` keeps a message the cleanup empties (#1328).
            let message = crate::commit::MessageCleanup::for_tag(repo).apply(message);
            crate::signing::create_tag_with(
                repo,
                name,
                &target,
                &tagger,
                &message,
                &crate::signing::SignOptions::default(),
            )?;
        }
        None => {
            repo.tag_lightweight(name, &target, false)?;
        }
    }
    Ok(())
}

pub fn delete_tag(repo: &Repository, name: &str) -> Result<(), RemoteError> {
    validate_tag_name(name)?;
    repo.find_reference(&format!("refs/tags/{name}"))?
        .delete()?;
    Ok(())
}

/// Pushes the current branch to `remote_name`, to the target `push_target` resolves from
/// `push.default` (`PushTargetNeedsChoice` when it settles none; nothing is sent). A branch
/// without an upstream goes to its own name and gets that as its upstream when
/// `push.autoSetupRemote` says so (`auto_sets_upstream`). `cancel` is
/// checked once connected and at `push_negotiation` (before any data is sent); a cancel requested
/// after that is ignored so a push that lands is never reported as cancelled — see `push_refs`.
/// Runs the `pre-push` hook unless `no_verify`. `push.recurseSubmodules` pushes or checks the
/// submodules first, as `git push <remote>` does (see `push_submodules`).
pub fn push_current_branch(
    repo: &Repository,
    remote_name: &str,
    no_verify: bool,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let local = current_local_branch_name(repo)?;
    let mode = crate::push_submodules::mode(repo, false)?;
    match configured_push_target(
        &mut crate::remote_cache::Remotes::new(repo),
        &local,
        remote_name,
    )? {
        Some(PushTarget::Refs { destinations, .. }) => {
            let refspecs: Vec<String> = destinations
                .iter()
                .map(|destination| {
                    let force = if destination.force { "+" } else { "" };
                    format!("{force}refs/heads/{local}:{}", destination.reference)
                })
                .collect();
            let branches = destinations
                .into_iter()
                .map(|destination| crate::push_submodules::BranchPush {
                    local: local.clone(),
                    destination: destination.reference,
                })
                .collect();
            return push_refs(
                repo,
                &PushRequest {
                    remote_name,
                    refspecs: &refspecs,
                    operation: TransferOperation::PushBranch,
                    leases: Vec::new(),
                    no_verify,
                    submodules: Some(crate::push_submodules::Recursion { mode, branches }),
                },
                credentials,
                reporter,
                cancel,
            );
        }
        Some(_) => {
            return Err(RemoteError::PushRefspecSkipsBranch {
                remote: remote_name.to_string(),
                local_branch: local,
            })
        }
        None => {}
    }
    if auto_sets_upstream(
        repo,
        &crate::remote_url_includes::config(repo)?,
        &local,
        remote_name,
    )? {
        return push_branch_with(
            repo,
            remote_name,
            &local,
            &local,
            true,
            no_verify,
            Some(mode),
            credentials,
            reporter,
            cancel,
        );
    }
    let (local, target) = current_push_destination(repo, remote_name)?;
    push_branch_with(
        repo,
        remote_name,
        &local,
        &target,
        false,
        no_verify,
        Some(mode),
        credentials,
        reporter,
        cancel,
    )
}

/// Where Push sends the current branch of `repo` to `remote_name`, as `push_current_branch`
/// resolves it: what its submodules are asked to push (#1442).
pub(crate) fn current_branch_pushes(
    repo: &Repository,
    remote_name: &str,
) -> Result<Vec<crate::push_submodules::BranchPush>, RemoteError> {
    let local = current_local_branch_name(repo)?;
    let destinations = match configured_push_target(
        &mut crate::remote_cache::Remotes::new(repo),
        &local,
        remote_name,
    )? {
        Some(PushTarget::Refs { destinations, .. }) => destinations
            .into_iter()
            .map(|destination| destination.reference)
            .collect(),
        Some(_) => Vec::new(),
        None => {
            let config = crate::remote_url_includes::config(repo)?;
            if auto_sets_upstream(repo, &config, &local, remote_name)? {
                vec![format!("refs/heads/{local}")]
            } else {
                let (_, target) = current_push_destination(repo, remote_name)?;
                vec![format!("refs/heads/{target}")]
            }
        }
    };
    Ok(destinations
        .into_iter()
        .map(|destination| crate::push_submodules::BranchPush {
            local: local.clone(),
            destination,
        })
        .collect())
}

/// A submodule's push for its superproject's push with `push.recurseSubmodules` (#1442), as
/// git's `git push <remote> <refspecs>` in the submodule: each of `branches` to its destination,
/// never forced, its `pre-push` run, its own setting applied with `only` read as `on-demand`.
pub(crate) fn push_into_submodule(
    repo: &Repository,
    remote_name: &str,
    branches: &[crate::push_submodules::BranchPush],
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let refspecs: Vec<String> = branches
        .iter()
        .map(|branch| format!("refs/heads/{}:{}", branch.local, branch.destination))
        .collect();
    push_refs(
        repo,
        &PushRequest {
            remote_name,
            refspecs: &refspecs,
            operation: TransferOperation::PushBranch,
            leases: Vec::new(),
            no_verify: false,
            submodules: Some(crate::push_submodules::Recursion {
                mode: crate::push_submodules::mode(repo, true)?,
                branches: branches.to_vec(),
            }),
        },
        credentials,
        reporter,
        cancel,
    )
}

/// Force-pushes the current branch to the same target `push_current_branch` resolves (so never
/// to a differently named upstream unless `push.default=upstream`), but only if the remote's
/// branch still points where our `refs/remotes/<remote>/<target>` says it did at the last fetch
/// (a missing tracking ref means "must not exist on the remote"). A mismatch is
/// `RemoteError::StaleLease`, remote untouched. Runs the `pre-push` hook unless `no_verify`.
/// The submodules are pushed (never forced) or checked first as for `push_current_branch`.
pub fn force_push_current_branch(
    repo: &Repository,
    remote_name: &str,
    no_verify: bool,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let (local, destinations) = force_push_destinations(repo, remote_name)?;
    let mut leases = Vec::new();
    for dst in destinations {
        // What our remote-tracking ref says the remote has; none means "must not exist".
        let (_, expected) = tracking_tip(repo, remote_name, &dst)?;
        leases.push((dst, expected.unwrap_or(git2::Oid::ZERO_SHA1)));
    }
    force_push_with_leases(
        repo,
        remote_name,
        no_verify,
        &local,
        leases,
        credentials,
        reporter,
        cancel,
    )
}

/// The message of [`RemoteError::NotIntegrated`].
fn not_integrated_message(tracking: &str, count: usize, authors: &str) -> String {
    if count == 0 {
        return format!(
            "{tracking} moved to a commit your branch hasn't had since. Pull or review it first."
        );
    }
    format!(
        "{tracking} has commits you never had locally ({count} by {authors}). Pull or review \
         them first."
    )
}

/// The current branch and the remote branches (full refs) a force push of it to `remote_name`
/// writes: what `push_current_branch` resolves.
pub(crate) fn force_push_destinations(
    repo: &Repository,
    remote_name: &str,
) -> Result<(String, Vec<String>), RemoteError> {
    let local = current_local_branch_name(repo)?;
    let destinations = match configured_push_target(
        &mut crate::remote_cache::Remotes::new(repo),
        &local,
        remote_name,
    )? {
        Some(PushTarget::Refs { destinations, .. }) => destinations
            .into_iter()
            .map(|destination| destination.reference)
            .collect(),
        Some(_) => {
            return Err(RemoteError::PushRefspecSkipsBranch {
                remote: remote_name.to_string(),
                local_branch: local,
            })
        }
        None => {
            let (_, target) = current_push_destination(repo, remote_name)?;
            validate_branch_name(&target)?;
            vec![format!("refs/heads/{target}")]
        }
    };
    Ok((local, destinations))
}

/// The remote-tracking ref of the remote branch `destination` (full refs both) and where it
/// points; `None` for a branch no fetch refspec maps, or not fetched.
pub(crate) fn tracking_tip(
    repo: &Repository,
    remote_name: &str,
    destination: &str,
) -> Result<(Option<String>, Option<git2::Oid>), RemoteError> {
    let tracking = tracking_ref_of(repo, remote_name, destination)?;
    let tip = tracking
        .as_deref()
        .and_then(|tracking| repo.find_reference(tracking).ok())
        .and_then(|reference| reference.target());
    Ok((tracking, tip))
}

/// Force-pushes `local` to each destination of `leases`, refused unless the remote's branch
/// still points at its lease (`Oid::ZERO_SHA1`: must not exist). Runs the `pre-push` hook unless
/// `no_verify`; the submodules are pushed or checked first as for `push_current_branch`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn force_push_with_leases(
    repo: &Repository,
    remote_name: &str,
    no_verify: bool,
    local: &str,
    leases: Vec<(String, git2::Oid)>,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let mode = crate::push_submodules::mode(repo, false)?;
    let mut refspecs = Vec::new();
    let mut branches = Vec::new();
    for (dst, _) in &leases {
        refspecs.push(format!("+refs/heads/{local}:{dst}"));
        branches.push(crate::push_submodules::BranchPush {
            local: local.to_string(),
            destination: dst.clone(),
        });
    }
    push_refs(
        repo,
        &PushRequest {
            remote_name,
            refspecs: &refspecs,
            operation: TransferOperation::ForcePushBranch,
            leases,
            no_verify,
            submodules: Some(crate::push_submodules::Recursion { mode, branches }),
        },
        credentials,
        reporter,
        cancel,
    )
}

/// `push_target` for the current branch.
pub fn current_push_target(
    repo: &Repository,
    remote_name: &str,
) -> Result<PushTarget, RemoteError> {
    let local = current_local_branch_name(repo)?;
    push_target(repo, &local, remote_name)
}

/// The current branch and the remote branch it pushes to, or `PushTargetNeedsChoice`.
fn current_push_destination(
    repo: &Repository,
    remote_name: &str,
) -> Result<(String, String), RemoteError> {
    let local = current_local_branch_name(repo)?;
    match push_target(repo, &local, remote_name)? {
        PushTarget::Branch { branch, .. } => Ok((local, branch)),
        // Callers handle the remote's push refspecs before asking for a branch.
        PushTarget::Refs { remote, .. } | PushTarget::NotPushed { remote, .. } => {
            Err(RemoteError::PushRefspecSkipsBranch {
                remote,
                local_branch: local,
            })
        }
        PushTarget::NeedsChoice {
            remote,
            local_branch,
        } => Err(RemoteError::PushTargetNeedsChoice {
            remote,
            local_branch,
        }),
    }
}

/// Rejects a remote branch name that is empty, `HEAD`, `@`, starts with `refs/`, `-` or `+`
/// (`refs/heads/refs/...` would read as a full ref name to git), or is not a valid
/// `refs/heads/<name>`, so a refspec built from it can only ever address that one branch.
fn validate_branch_name(name: &str) -> Result<(), RemoteError> {
    if name.is_empty()
        || name == "HEAD"
        || name == "@"
        || name.starts_with("refs/")
        || name.starts_with('-')
        || name.starts_with('+')
        || !git2::Reference::is_valid_name(&format!("refs/heads/{name}"))
    {
        return Err(git2::Error::from_str("invalid branch name").into());
    }
    Ok(())
}

/// Records `<remote_name>/<remote_branch>` as `local_branch`'s upstream by writing
/// `branch.<local>.remote` and `.merge` directly (a branch can track a remote branch that has not
/// been fetched yet). Deliberately not `Branch::set_upstream`: it resolves its argument as a
/// *local* branch first, so a local branch literally named `origin/topic` made it write
/// `remote = .` and `merge = refs/heads/origin/topic`.
pub fn set_branch_upstream(
    repo: &Repository,
    local_branch: &str,
    remote_name: &str,
    remote_branch: &str,
) -> Result<(), RemoteError> {
    repo.find_remote(remote_name)?;
    repo.find_branch(local_branch, BranchType::Local)?;
    let mut config = repo.config()?;
    config.set_str(&format!("branch.{local_branch}.remote"), remote_name)?;
    config.set_str(
        &format!("branch.{local_branch}.merge"),
        &format!("refs/heads/{remote_branch}"),
    )?;
    Ok(())
}

/// Pushes `local_branch` to `refs/heads/<remote_branch>` on `remote_name` (never forced: a
/// non-fast-forward is `NonFastForward`). With `set_upstream`, a push that lands also makes that
/// remote branch the local branch's upstream; a failed push leaves the config untouched.
/// `cancel` behaves as for `push_current_branch`. Runs the `pre-push` hook unless `no_verify`.
/// `push.recurseSubmodules` pushes or checks the submodules first, as
/// `git push <remote> <local>:<remote>` does; with `only` nothing else is pushed and no upstream
/// set (see `push_submodules`).
#[allow(clippy::too_many_arguments)]
pub fn push_branch(
    repo: &Repository,
    remote_name: &str,
    local_branch: &str,
    remote_branch: &str,
    set_upstream: bool,
    no_verify: bool,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let mode = crate::push_submodules::mode(repo, false)?;
    push_branch_with(
        repo,
        remote_name,
        local_branch,
        remote_branch,
        set_upstream,
        no_verify,
        Some(mode),
        credentials,
        reporter,
        cancel,
    )
}

/// `push_branch` with the `push.recurseSubmodules` setting `submodules` read.
#[allow(clippy::too_many_arguments)]
fn push_branch_with(
    repo: &Repository,
    remote_name: &str,
    local_branch: &str,
    remote_branch: &str,
    set_upstream: bool,
    no_verify: bool,
    submodules: Option<crate::push_submodules::Recurse>,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    repo.find_branch(local_branch, BranchType::Local)?;
    validate_branch_name(remote_branch)?;
    let destination = format!("refs/heads/{remote_branch}");
    let refspec = format!("refs/heads/{local_branch}:{destination}");
    push_refs(
        repo,
        &PushRequest {
            remote_name,
            refspecs: &[refspec],
            operation: TransferOperation::PushBranch,
            leases: Vec::new(),
            no_verify,
            submodules: submodules.map(|mode| crate::push_submodules::Recursion {
                mode,
                branches: vec![crate::push_submodules::BranchPush {
                    local: local_branch.to_string(),
                    destination,
                }],
            }),
        },
        credentials,
        reporter,
        cancel,
    )?;
    let only_submodules = submodules == Some(crate::push_submodules::Recurse::Only);
    if set_upstream && !only_submodules {
        set_branch_upstream(repo, local_branch, remote_name, remote_branch)?;
    }
    Ok(())
}

/// Deletes `refs/heads/<branch>` on `remote_name`, then our `refs/remotes/<remote>/<branch>`.
/// Local branches that tracked it keep their config (git's "gone" upstream). A refusal
/// (protected branch, server hook) is `RejectedRemoteRef`; `cancel` behaves as for
/// `push_current_branch`. Runs the `pre-push` hook unless `no_verify`, like
/// `git push <remote> :<branch>` (its stdin line starts with `(delete)`).
pub fn delete_remote_branch(
    repo: &Repository,
    remote_name: &str,
    branch: &str,
    no_verify: bool,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    validate_branch_name(branch)?;
    push_refs(
        repo,
        &PushRequest {
            remote_name,
            refspecs: &[format!(":refs/heads/{branch}")],
            operation: TransferOperation::DeleteRemoteBranch,
            leases: Vec::new(),
            no_verify,
            submodules: None,
        },
        credentials,
        reporter,
        cancel,
    )?;
    // libgit2's push update_tips normally removed it already; this makes it not depend on that.
    // The local tracking ref is wherever the remote's fetch refspec maps the branch, not a
    // `refs/remotes/<remote>/<branch>` convention; no matching refspec means none is touched.
    if let Some(tracking_name) = tracking_ref_name(repo, remote_name, branch)? {
        match repo.find_reference(&tracking_name) {
            Ok(mut tracking) => tracking.delete()?,
            Err(error) if error.code() == ErrorCode::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Deletes `refs/tags/<tag>` on `remote_name`, like `git push <remote> :refs/tags/<tag>`. The
/// local tag stays. A refusal (protected tag, server hook) is `RejectedRemoteRef`; `cancel`
/// behaves as for `push_current_branch`. Runs the `pre-push` hook unless `no_verify`.
pub fn delete_remote_tag(
    repo: &Repository,
    remote_name: &str,
    tag: &str,
    no_verify: bool,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    validate_tag_name(tag)?;
    push_refs(
        repo,
        &PushRequest {
            remote_name,
            refspecs: &[format!(":refs/tags/{tag}")],
            operation: TransferOperation::DeleteRemoteTag,
            leases: Vec::new(),
            no_verify,
            submodules: None,
        },
        credentials,
        reporter,
        cancel,
    )
}

/// Where a pull request's commits are fetched from (#1348).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullRequestSource {
    /// GitHub: the remote's `refs/pull/<number>/head`, as `gh pr checkout` fetches it, into
    /// `refs/remotes/<remote>/pr/<number>`. `branch` is the source branch when it lives in the
    /// same repository: it is fetched too and becomes the upstream.
    PullRef { number: u64, branch: Option<String> },
    /// The source branch of the remote's own repository (Bitbucket, which has no pull refs),
    /// into its remote-tracking ref; it becomes the upstream.
    Branch { number: u64, branch: String },
    /// The source branch of a fork at `url` (Bitbucket), fetched without adding a remote, with
    /// the remote's settings, into `refs/remotes/pr/<number>`.
    Fork {
        number: u64,
        url: String,
        branch: String,
    },
}

/// What [`fetch_pull_request`] fetched: the pull request's head commit, the local ref that now
/// names it, and the remote branch a local branch for it should track (`(remote, branch)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestHead {
    pub commit_id: String,
    pub ref_name: String,
    pub upstream: Option<(String, String)>,
}

/// Fetches a pull request's head commit from `remote_name` (or a fork, see
/// [`PullRequestSource`]), reported as a Fetch. `cancel` behaves as for [`fetch_remote`].
pub fn fetch_pull_request(
    repo: &Repository,
    remote_name: &str,
    source: &PullRequestSource,
    operation_id: String,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<PullRequestHead, RemoteError> {
    // A branch name from the provider's answer only ever reaches a refspec as a valid name.
    let branch_name = |branch: &str| -> Result<String, RemoteError> {
        if git2::Branch::name_is_valid(branch)? {
            Ok(branch.to_string())
        } else {
            Err(RemoteError::InvalidBranchName(branch.to_string()))
        }
    };
    let tracking = |branch: &str| -> Result<String, RemoteError> {
        Ok(tracking_ref_name(repo, remote_name, branch)?
            .unwrap_or_else(|| format!("refs/remotes/{remote_name}/{branch}")))
    };
    repo.find_remote(remote_name)?;
    let (refspecs, ref_name, upstream, url) = match source {
        PullRequestSource::PullRef { number, branch } => {
            let ref_name = format!("refs/remotes/{remote_name}/pr/{number}");
            let mut refspecs = vec![format!("+refs/pull/{number}/head:{ref_name}")];
            let upstream = match branch {
                Some(branch) => {
                    let branch = branch_name(branch)?;
                    refspecs.push(format!("+refs/heads/{branch}:{}", tracking(&branch)?));
                    Some((remote_name.to_string(), branch))
                }
                None => None,
            };
            (refspecs, ref_name, upstream, None)
        }
        PullRequestSource::Branch { branch, .. } => {
            let branch = branch_name(branch)?;
            let ref_name = tracking(&branch)?;
            let refspecs = vec![format!("+refs/heads/{branch}:{ref_name}")];
            (
                refspecs,
                ref_name,
                Some((remote_name.to_string(), branch)),
                None,
            )
        }
        PullRequestSource::Fork {
            number,
            url,
            branch,
        } => {
            let branch = branch_name(branch)?;
            let ref_name = format!("refs/remotes/pr/{number}");
            let refspecs = vec![format!("+refs/heads/{branch}:{ref_name}")];
            (refspecs, ref_name, None, Some(url.clone()))
        }
    };
    let only = ExplicitFetch {
        refspecs,
        url,
        with_configured: false,
    };
    fetch_with(
        repo,
        remote_name,
        Some(&only),
        None,
        0,
        TransferOperation::Fetch,
        &operation_id,
        credentials,
        reporter,
        cancel,
    )?;
    let commit_id = repo.find_reference(&ref_name)?.peel_to_commit()?.id();
    Ok(PullRequestHead {
        commit_id: commit_id.to_string(),
        ref_name,
        upstream,
    })
}

/// A fetch of these refspecs only (each `+<remote ref>:<local ref>`, no wildcards), from
/// `url` when given (a fork, #1348) with the named remote's settings, else from the remote.
/// Every remote ref must exist: a missing one fails the fetch before anything is written.
/// `with_configured`: the remote's own refspecs are fetched too, after these, as a plain fetch
/// fetches them (pruned as it prunes); `git pull`'s fetch of a merge ref they don't map (#1413).
struct ExplicitFetch {
    refspecs: Vec<String>,
    url: Option<String>,
    with_configured: bool,
}

/// The local ref `remote_name`'s fetch refspecs map `refs/heads/<branch>` to, if any.
fn tracking_ref_name(
    repo: &Repository,
    remote_name: &str,
    branch: &str,
) -> Result<Option<String>, RemoteError> {
    tracking_ref_of(repo, remote_name, &format!("refs/heads/{branch}"))
}

/// The local ref `remote_name`'s fetch refspecs map the remote's ref `source` to, if any.
fn tracking_ref_of(
    repo: &Repository,
    remote_name: &str,
    source: &str,
) -> Result<Option<String>, RemoteError> {
    let remote = crate::remote_cache::find_remote(repo, remote_name)?;
    Ok(fetch_destination(&remote, source)?)
}

/// The local ref `remote`'s fetch refspecs map the remote's ref `source` to, if any.
fn fetch_destination(
    remote: &git2::Remote<'_>,
    source: &str,
) -> Result<Option<String>, git2::Error> {
    for refspec in remote.refspecs() {
        if refspec.direction() != git2::Direction::Fetch || !refspec.src_matches(source) {
            continue;
        }
        let mapped = refspec.transform(source)?;
        if let Ok(name) = mapped.as_str() {
            return Ok(Some(name.to_string()));
        }
    }
    Ok(None)
}

/// Pushes `names` (or every local tag when empty). `cancel` behaves as for
/// `push_current_branch`. Runs the `pre-push` hook unless `no_verify`.
pub fn push_tags(
    repo: &Repository,
    remote_name: &str,
    names: &[String],
    no_verify: bool,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let tag_names = if names.is_empty() {
        repo.tag_names(None)?
            .iter()
            .flatten()
            .flatten()
            .map(str::to_string)
            .collect::<Vec<_>>()
    } else {
        names.to_vec()
    };
    if tag_names.is_empty() {
        return Ok(());
    }

    let mut refspecs = Vec::with_capacity(tag_names.len());
    for name in &tag_names {
        validate_tag_name(name)?;
        refspecs.push(format!("refs/tags/{name}:refs/tags/{name}"));
    }
    push_refs(
        repo,
        &PushRequest {
            remote_name,
            refspecs: &refspecs,
            operation: TransferOperation::PushTags,
            leases: Vec::new(),
            no_verify,
            submodules: None,
        },
        credentials,
        reporter,
        cancel,
    )
}

/// Pushes the commit `commit_id` (a full id) to `refs/heads/<remote_branch>` on `remote_name`,
/// or without `remote_branch` to where Push sends the current branch (its `remote.<name>.push`
/// refs, else `push.default`'s branch), as `git push <remote> <commit>:<branch>` does (#1398).
/// The local branch stays; the remote-tracking ref follows the pushed commit. Never forced (a
/// `+` of a push refspec included): a non-fast-forward is `NonFastForward`. `cancel` behaves as
/// for `push_current_branch`. Runs the `pre-push` hook unless `no_verify`, with the commit id as
/// the local ref, as git passes it.
#[allow(clippy::too_many_arguments)]
pub fn push_commit(
    repo: &Repository,
    remote_name: &str,
    commit_id: &str,
    remote_branch: Option<&str>,
    no_verify: bool,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    if !crate::merge::is_full_object_id(commit_id) {
        return Err(git2::Error::from_str("a commit is pushed by its full id").into());
    }
    let commit = repo.find_commit(git2::Oid::from_str(commit_id)?)?;
    let destinations = match remote_branch {
        Some(branch) => {
            validate_branch_name(branch)?;
            vec![format!("refs/heads/{branch}")]
        }
        None => {
            let local = current_local_branch_name(repo)?;
            match configured_push_target(
                &mut crate::remote_cache::Remotes::new(repo),
                &local,
                remote_name,
            )? {
                Some(PushTarget::Refs { destinations, .. }) => destinations
                    .into_iter()
                    .map(|destination| destination.reference)
                    .collect(),
                Some(_) => {
                    return Err(RemoteError::PushRefspecSkipsBranch {
                        remote: remote_name.to_string(),
                        local_branch: local,
                    })
                }
                None => {
                    let (_, target) = current_push_destination(repo, remote_name)?;
                    validate_branch_name(&target)?;
                    vec![format!("refs/heads/{target}")]
                }
            }
        }
    };
    let refspecs: Vec<String> = destinations
        .iter()
        .map(|destination| format!("{}:{destination}", commit.id()))
        .collect();
    push_refs(
        repo,
        &PushRequest {
            remote_name,
            refspecs: &refspecs,
            operation: TransferOperation::PushCommit,
            leases: Vec::new(),
            no_verify,
            submodules: None,
        },
        credentials,
        reporter,
        cancel,
    )
}

/// Pushes the notes ref Add/Edit note writes (`core.notesRef`, else `refs/notes/commits`) to the
/// same ref on `remote_name`, as `git push <remote> refs/notes/commits` does (#1377). Without
/// that ref, `NoNotes` and nothing is sent. Never forced: notes that don't fast-forward the
/// remote's are `NonFastForward`. `cancel` behaves as for `push_current_branch`. Runs the
/// `pre-push` hook unless `no_verify`.
pub fn push_notes(
    repo: &Repository,
    remote_name: &str,
    no_verify: bool,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    let notes_ref = crate::notes::editable_notes_ref(repo);
    match repo.find_reference(&notes_ref) {
        Ok(_) => {}
        Err(error) if error.code() == ErrorCode::NotFound => {
            return Err(RemoteError::NoNotes(notes_ref))
        }
        Err(error) => return Err(error.into()),
    }
    let refspec = format!("{notes_ref}:{notes_ref}");
    push_refs(
        repo,
        &PushRequest {
            remote_name,
            refspecs: &[refspec],
            operation: TransferOperation::PushNotes,
            leases: Vec::new(),
            no_verify,
            submodules: None,
        },
        credentials,
        reporter,
        cancel,
    )
}

pub fn pull_after_fetch(
    repo: &Repository,
    remote_name: &str,
    remote_branch: &str,
) -> Result<PullOutcome, RemoteError> {
    let outcome = pull_fetched(repo, remote_name, remote_branch)?;
    // `git pull` then runs `git submodule update --recursive --checkout` with
    // `submodule.recurse`, also when up to date (#1403); `--rebase` when it rebases (#1411).
    if matches!(
        outcome,
        PullOutcome::UpToDate | PullOutcome::FastForwarded { .. }
    ) {
        crate::submodule_recurse::update_after_pull(repo, pull_rebases(repo))?;
    }
    Ok(outcome)
}

/// The pull rebases (`pull.rebase` or `branch.<name>.rebase`: `true` or `merges`).
fn pull_rebases(repo: &Repository) -> bool {
    matches!(
        pull_defaults(repo),
        Some(PullStrategy::Rebase | PullStrategy::RebaseMerges)
    )
}

/// [`pull_after_fetch`] before its submodules.
fn pull_fetched(
    repo: &Repository,
    remote_name: &str,
    remote_branch: &str,
) -> Result<PullOutcome, RemoteError> {
    crate::valueless_setting::refuse_for_checkout::<RemoteError>(repo)?;
    let (upstream_ref, upstream_commit) = match upstream_tracking_ref(
        &mut crate::remote_cache::Remotes::new(repo),
        remote_name,
        remote_branch,
    ) {
        Some(tracking) => {
            let commit = repo.find_reference(&tracking)?.peel_to_commit()?;
            (tracking, commit)
        }
        // No refspec maps it: what `fetch_for_pull` fetched into `FETCH_HEAD` (#1413).
        None => {
            let fetched =
                fetched_for_merge(repo, &merge_source(remote_branch)).ok_or_else(|| {
                    RemoteError::UpstreamNotTracked {
                        remote: remote_name.to_string(),
                        branch: remote_branch.to_string(),
                    }
                })?;
            (FETCH_HEAD.to_string(), repo.find_commit(fetched)?)
        }
    };
    let rebases = pull_rebases(repo);
    if let Some(branch_ref) = unborn_branch_ref(repo)? {
        return pull_into_unborn(repo, &branch_ref, &upstream_commit, upstream_ref, rebases);
    }
    let local_branch = current_local_branch_name(repo)?;
    let upstream_oid = upstream_commit.id();
    let local_oid = repo.head()?.peel_to_commit()?.id();

    if local_oid == upstream_oid || repo.graph_descendant_of(local_oid, upstream_oid)? {
        // `git pull --rebase` refuses a branch ahead whose own commits record a submodule
        // change, as it refuses a diverged one (#1411).
        if rebases {
            crate::pull_rebase::refuse_submodule_commits(repo, &upstream_ref)?;
        }
        // `git pull` merges (`--ff-only` when it rebases and could fast-forward), and the merge
        // writes `ORIG_HEAD` even with nothing to merge; a rebase of a branch ahead writes none.
        if local_oid == upstream_oid || !rebases {
            crate::orig_head::record(repo)?;
        }
        return Ok(PullOutcome::UpToDate);
    }
    if !repo.graph_descendant_of(upstream_oid, local_oid)? {
        return Ok(PullOutcome::Diverged { upstream_ref });
    }
    if pull_wants_merge_commit(repo, &local_branch)? {
        return Ok(PullOutcome::NoFastForward { upstream_ref });
    }
    // `git pull` fast-forwards with `git merge --ff-only`, which verifies, also when the pull
    // would rebase (#1440).
    if crate::merge::verifies_signatures(repo) {
        crate::signing::refuse_unverified_merge(repo, upstream_oid)?;
    }
    // `git pull` fast-forwards with `git merge --ff-only`, which stashes first with
    // `merge.autoStash`, or with `rebase.autoStash` when the pull rebases (#1332).
    let setting = match rebases {
        true => crate::autostash::Setting::Rebase,
        false => crate::autostash::Setting::Merge,
    };
    let file = repo.path().join("browsitory").join("pull-autostash");
    let stashed =
        crate::autostash::wanted(repo, setting) && crate::autostash::create(repo, &file)?.is_some();
    let pulled = fast_forward_pull(repo, &local_branch, &upstream_commit, upstream_ref);
    if stashed {
        crate::autostash::apply(repo, &file)?;
    }
    pulled
}

/// The full name of the branch HEAD names while it has no commit yet, else `None`.
fn unborn_branch_ref(repo: &Repository) -> Result<Option<String>, RemoteError> {
    match repo.head() {
        Err(error) if error.code() == ErrorCode::UnbornBranch => {}
        _ => return Ok(None),
    }
    let head = repo.find_reference("HEAD")?;
    Ok(head.symbolic_target()?.map(str::to_string))
}

/// `git pull` on a branch without commits (#1366), git's `pull_into_void`: the upstream's tree
/// is checked out (safe: a file in the way, untracked or staged, refuses it and nothing changes;
/// other staged files stay), then the branch is created at `upstream_commit` with git's reflog
/// message "initial pull". No autostash and no `ORIG_HEAD`, as git makes neither without a HEAD
/// commit. When the pull rebases, git refuses while anything is staged.
fn pull_into_unborn(
    repo: &Repository,
    branch_ref: &str,
    upstream_commit: &git2::Commit<'_>,
    upstream_ref: String,
    rebases: bool,
) -> Result<PullOutcome, RemoteError> {
    if rebases && !repo.index()?.is_empty() {
        return Err(RemoteError::UnbornWithStagedChanges);
    }
    let upstream_tree = upstream_commit.tree()?;
    // The guards of a fast-forward, against an empty HEAD.
    crate::worktree_guard::refuse_linked_folders::<RemoteError>(
        repo,
        &[crate::worktree_guard::Incoming::Checkout(&upstream_tree)],
    )?;
    crate::worktree_guard::refuse_case_pair_brought_in::<RemoteError>(
        repo,
        &crate::worktree_guard::GuardSource::Tree(&upstream_tree),
        None,
    )?;
    crate::before_checkout::check_unlocked(repo, branch_ref)?;
    let before = check_out_pulled_tree(repo, &upstream_tree)?;
    repo.reference(branch_ref, upstream_commit.id(), false, "initial pull")
        .map_err(|error| before.put_back::<RemoteError>(repo, error))?;
    Ok(PullOutcome::FastForwarded { upstream_ref })
}

/// Fast-forwards `local_branch` (checked out) to `upstream_commit`, keeping local changes the
/// checkout doesn't overwrite.
fn fast_forward_pull(
    repo: &Repository,
    local_branch: &str,
    upstream_commit: &git2::Commit<'_>,
    upstream_ref: String,
) -> Result<PullOutcome, RemoteError> {
    let upstream_oid = upstream_commit.id();
    // As `git merge --ff-only` writes it, before its checkout (#1355).
    crate::orig_head::record(repo)?;
    // Safe checkouts create files through a symlinked folder (#114).
    let upstream_tree = upstream_commit.tree()?;
    crate::worktree_guard::refuse_linked_folders::<RemoteError>(
        repo,
        &[crate::worktree_guard::Incoming::Checkout(&upstream_tree)],
    )?;
    // libgit2's ignore-case index keeps one name of a case pair the checkout brings in and
    // doesn't write the other's file (#522).
    crate::worktree_guard::refuse_case_pair_brought_in::<RemoteError>(
        repo,
        &crate::worktree_guard::GuardSource::Tree(&upstream_tree),
        Some(&repo.head()?.peel_to_tree()?),
    )?;
    let local_ref = format!("refs/heads/{local_branch}");
    crate::before_checkout::check_unlocked(repo, &local_ref)?;
    let before = check_out_pulled_tree(repo, &upstream_tree)?;
    repo.reference(&local_ref, upstream_oid, true, "pull: Fast-forward")
        .map_err(|error| before.put_back::<RemoteError>(repo, error))?;

    Ok(PullOutcome::FastForwarded { upstream_ref })
}

/// The checkout of a pull's fast-forward: the safe checkout refuses what it would overwrite, as
/// `git pull` does, and keeps every other local change (#1152). A sparse checkout's files
/// outside the cone stay out (#1191). Returns what puts the files back.
fn check_out_pulled_tree(
    repo: &Repository,
    upstream_tree: &git2::Tree<'_>,
) -> Result<crate::before_checkout::BeforeCheckout, RemoteError> {
    let checked_out = check_out_over_local_changes(repo, upstream_tree);
    if let Err(RemoteError::CheckoutConflict) = checked_out {
        // Named once the checkout is undone; an ignored file in the way names nothing.
        let paths = crate::branch::changes_in_the_way(repo, upstream_tree)?;
        if !paths.is_empty() {
            return Err(RemoteError::DirtyWorktree { paths });
        }
    }
    checked_out
}

/// [`check_out_pulled_tree`], whose refusal is `CheckoutConflict` whatever is in the way.
fn check_out_over_local_changes(
    repo: &Repository,
    upstream_tree: &git2::Tree<'_>,
) -> Result<crate::before_checkout::BeforeCheckout, RemoteError> {
    let before = crate::before_checkout::BeforeCheckout::of(repo, upstream_tree).map_err(
        |error| match error.code() {
            ErrorCode::Conflict => RemoteError::CheckoutConflict,
            _ => error.into(),
        },
    )?;
    crate::outside_cone::around(
        repo,
        crate::outside_cone::Outcome::Tree(upstream_tree),
        || {
            let mut checkout = CheckoutBuilder::new();
            checkout.safe();
            // A checkout that stops part-way (a file another program holds open, a read-only
            // file) is rolled back, so the pull can be tried again (#321).
            let filters = before.record(repo, &mut checkout);
            before.check_out(repo, &mut checkout).map_err(|error| {
                let restored = crate::partial_checkout::roll_back(repo, before.written());
                if error.code() == ErrorCode::Conflict {
                    RemoteError::CheckoutConflict
                } else {
                    crate::partial_checkout::report(
                        repo,
                        restored,
                        crate::HeldDuring::RolledBack,
                        error,
                    )
                }
            })?;
            Ok::<_, RemoteError>(filters.check()?)
        },
    )?;
    Ok(before)
}

/// Whether `git pull` would make a merge commit on `branch` where it could fast-forward
/// (#740), in git's order: `pull.ff`, else the last `--ff`/`--no-ff`/`--ff-only` in
/// `branch.<branch>.mergeoptions`, else `merge.ff`. A configured rebase (`branch.<name>.rebase`,
/// `pull.rebase`) fast-forwards whatever these say, as `git pull` does.
fn pull_wants_merge_commit(repo: &Repository, branch: &str) -> Result<bool, RemoteError> {
    if matches!(
        pull_defaults(repo),
        Some(PullStrategy::Rebase | PullStrategy::RebaseMerges)
    ) {
        return Ok(false);
    }
    let config = crate::remote_url_includes::config(repo)?.snapshot()?;
    let never = |value: &str| {
        crate::merge::fast_forward_from_merge_ff(Some(value)) == crate::merge::FastForward::Never
    };
    if let Some(value) = config_string(&config, "pull.ff")? {
        return Ok(never(&value));
    }
    let options = config_string(&config, &format!("branch.{branch}.mergeoptions"))?;
    let from_options = options.as_deref().and_then(|options| {
        options
            .split_whitespace()
            .rev()
            .find_map(|option| match option {
                "--no-ff" => Some(true),
                "--ff" | "--ff-only" => Some(false),
                _ => None,
            })
    });
    if let Some(no_ff) = from_options {
        return Ok(no_ff);
    }
    Ok(config_string(&config, "merge.ff")?.is_some_and(|value| never(&value)))
}

fn config_string(config: &git2::Config, key: &str) -> Result<Option<String>, git2::Error> {
    match config.get_string(key) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The repository's remotes. A URL with user information in it shows `***` in its place.
pub fn list_remotes(repo: &Repository) -> Result<Vec<RemoteInfo>, RemoteError> {
    let config = crate::remote_url_includes::config(repo)?;
    let mut remotes = Vec::new();
    for name in repo.remotes()?.iter().flatten().flatten() {
        let remote = crate::remote_url_includes::find_remote(repo, name)?;
        remotes.push(RemoteInfo {
            name: name.to_string(),
            fetch_url: listed_url(remote.url()?),
            push_url: remote.pushurl()?.map(listed_url),
            prune: effective_prune(&config, name)?,
            single_branch: fetches_single_branch(&remote)?,
            web: crate::web_link::web_repository(remote.url()?),
        });
    }
    Ok(remotes)
}

pub fn list_remote_branches(
    repo: &Repository,
    remote_name: &str,
) -> Result<Vec<String>, RemoteError> {
    let prefix = format!("{remote_name}/");
    let mut branches = Vec::new();
    for entry in repo.branches(Some(BranchType::Remote))? {
        let (branch, _) = entry?;
        let Ok(Some(name)) = branch.name() else {
            continue;
        };
        let Some(branch_name) = name.strip_prefix(prefix.as_str()) else {
            continue;
        };
        if branch_name == "HEAD" {
            continue;
        }
        branches.push(branch_name.to_string());
    }
    branches.sort();
    Ok(branches)
}

pub fn add_remote(
    repo: &Repository,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
) -> Result<(), RemoteError> {
    validate_urls(fetch_url, push_url)?;
    // An invalid name stays libgit2's to refuse, with its message.
    if git2::Remote::is_valid_name(name) {
        crate::valueless_setting::refuse_valueless::<RemoteError>(
            repo,
            &format!("remote.{name}.fetch"),
        )?;
    }
    repo.remote(name, fetch_url)?;
    if let Some(push_url) = push_url {
        repo.remote_set_pushurl(name, Some(push_url))?;
    }
    Ok(())
}

/// Renames remote `old_name` as `git remote rename` does (#1181): its section, its fetch
/// refspecs storing into `refs/remotes/<old_name>/` and then its refs there, and every
/// `branch.*.remote`, `branch.*.pushRemote` and `remote.pushDefault` naming it. Not libgit2's
/// remote rename: it moves the settings of a remote `<old_name>.x` too, and fails halfway on a
/// remote with several fetch refspecs.
pub fn rename_remote(repo: &Repository, old_name: &str, new_name: &str) -> Result<(), RemoteError> {
    let auth_profile = remote_auth_profile(repo, old_name)?;
    crate::valueless_setting::refuse_valueless_branch_remotes::<RemoteError>(repo)?;
    repo.find_remote(old_name)?;
    if !git2::Remote::is_valid_name(new_name) {
        return Err(git2::Error::new(
            ErrorCode::InvalidSpec,
            ErrorClass::Config,
            format!("'{new_name}' is not a valid remote name."),
        )
        .into());
    }
    match repo.find_remote(new_name) {
        Ok(_) => {
            return Err(git2::Error::new(
                ErrorCode::Exists,
                ErrorClass::Config,
                format!("remote '{new_name}' already exists"),
            )
            .into())
        }
        Err(error) if error.code() == ErrorCode::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let mut section = crate::config_section::SectionMove::plan::<RemoteError>(
        repo,
        &format!("remote.{old_name}"),
        &format!("remote.{new_name}"),
    )?;
    // git rewrites the first `:refs/remotes/<old>/` of each fetch refspec, and moves the refs
    // only when it rewrote one.
    let old_store = format!(":refs/remotes/{old_name}/");
    let new_store = format!(":refs/remotes/{new_name}/");
    let mut refspec_moved = false;
    for (variable, value) in section.values_mut() {
        if variable != "fetch" {
            continue;
        }
        if let Some(at) = value.find(&old_store) {
            value.replace_range(at..at + old_store.len(), &new_store);
            refspec_moved = true;
        }
    }
    let naming = settings_naming_remote(repo, old_name)?;
    section.apply::<RemoteError>()?;
    let mut config = repo.config()?;
    for name in naming {
        config.set_str(&name, new_name)?;
    }
    if refspec_moved {
        rename_remote_refs(repo, old_name, new_name)?;
    }
    if let Some(profile) = auth_profile {
        set_remote_auth_profile(repo, new_name, profile)?;
        clear_remote_auth_profile(repo, old_name)?;
    }
    Ok(())
}

pub fn set_remote_auth_profile(
    repo: &Repository,
    remote: &str,
    profile: RemoteAuthMode,
) -> Result<(), RemoteError> {
    repo.find_remote(remote)?;
    let mut config = repo.config()?;
    match profile {
        RemoteAuthMode::HttpsToken { username } => {
            config.set_str(&remote_auth_key(remote, "auth-mode"), "https-token")?;
            config.set_str(&remote_auth_key(remote, "username"), &username)?;
        }
        RemoteAuthMode::SshAgent => {
            config.set_str(&remote_auth_key(remote, "auth-mode"), "ssh-agent")?;
            remove_config_key(&mut config, &remote_auth_key(remote, "username"))?;
        }
    }
    Ok(())
}

pub fn clear_remote_auth_profile(repo: &Repository, remote: &str) -> Result<(), RemoteError> {
    let mut config = repo.config()?;
    remove_config_key(&mut config, &remote_auth_key(remote, "auth-mode"))?;
    remove_config_key(&mut config, &remote_auth_key(remote, "username"))?;
    Ok(())
}

/// Sets `name`'s URLs. A URL that is the listed form of the stored one, its user information
/// hidden (`list_remotes`, #1081), keeps the stored URL; any other user information in an
/// http(s) URL is refused, and then nothing is written.
pub fn update_remote_urls(
    repo: &Repository,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
) -> Result<(), RemoteError> {
    // As loaded, `url.<base>.insteadOf` already applied: what `list_remotes` showed (#1378).
    let remote = crate::remote_url_includes::find_remote(repo, name)?;
    let loaded_fetch_url = remote.url()?.to_string();
    let loaded_push_url = remote.pushurl()?.map(str::to_string);
    drop(remote);
    // A URL sent back as it was listed is kept as stored: its user information hidden (#1081),
    // or its shorthand expanded by `insteadOf`, which must keep applying.
    let keeps_fetch_url = fetch_url == listed_url(&loaded_fetch_url);
    let keeps_push_url = match (push_url, loaded_push_url.as_deref()) {
        (Some(push_url), Some(loaded)) => push_url == listed_url(loaded),
        _ => false,
    };
    let stored_push_url = loaded_push_url;
    if !keeps_fetch_url {
        validate_url(fetch_url)?;
    }
    if let Some(push_url) = push_url.filter(|_| !keeps_push_url) {
        validate_url(push_url)?;
    }
    if !keeps_fetch_url {
        repo.remote_set_url(name, fetch_url)?;
    }
    if !keeps_push_url && (push_url.is_some() || stored_push_url.is_some()) {
        repo.remote_set_pushurl(name, push_url)?;
    }
    Ok(())
}

pub fn current_upstream(repo: &Repository) -> Result<Option<UpstreamInfo>, RemoteError> {
    current_upstream_cached(repo, &mut crate::ahead_behind::AheadBehindCache::default())
}

/// [`current_upstream`], with the ahead/behind counts kept in `cache` (#112).
pub fn current_upstream_cached(
    repo: &Repository,
    cache: &mut crate::ahead_behind::AheadBehindCache,
) -> Result<Option<UpstreamInfo>, RemoteError> {
    // Unlike `current_local_branch_name`'s other callers (pull, set/clear upstream — all
    // genuine user actions that don't make sense without a current branch), this is a read-only
    // status query polled on every `refresh()`. A detached HEAD (normal mid-rebase or mid-merge)
    // just has no upstream to report, not an error. Nor has a branch with no commit yet (a new
    // repository, #983): `repo.head()` fails with UnbornBranch there.
    let unborn = unborn_branch_ref(repo)?;
    if unborn.is_none() && repo.head_detached()? {
        return Ok(None);
    }
    let local_branch = match &unborn {
        // Pull creates it (#1366); there is nothing of its own to count from.
        Some(branch_ref) => match branch_ref.strip_prefix("refs/heads/") {
            Some(name) => name.to_string(),
            None => return Ok(None),
        },
        None => current_local_branch_name(repo)?,
    };
    let config = crate::remote_url_includes::config(repo)?;
    let Some((remote_name, remote_branch)) = configured_upstream(&config, &local_branch)? else {
        return Ok(None);
    };
    let remotes = &mut crate::remote_cache::Remotes::new(repo);

    let (ahead, behind) = if unborn.is_some() {
        (None, None)
    } else {
        cache.begin(repo);
        ahead_behind(remotes, cache, &local_branch, &remote_name, &remote_branch)
    };
    let push_remote =
        configured_push_remote(&config, &local_branch)?.unwrap_or_else(|| remote_name.clone());
    let push_branch = upstream_push_branch(
        remotes,
        &config,
        &local_branch,
        &push_remote,
        &remote_name,
        &remote_branch,
    )?;
    let tracking_name = upstream_tracking_name(remotes, &remote_name, &remote_branch);
    Ok(Some(UpstreamInfo {
        local_branch,
        push_remote,
        remote_name,
        remote_branch,
        ahead,
        behind,
        tracking_name,
        push_branch,
    }))
}

pub fn set_current_upstream(
    repo: &Repository,
    remote_name: &str,
    remote_branch: &str,
) -> Result<(), RemoteError> {
    repo.find_remote(remote_name)?;
    let local_branch = current_local_branch_name(repo)?;
    set_branch_upstream(repo, &local_branch, remote_name, remote_branch)
}

pub fn clear_current_upstream(repo: &Repository) -> Result<(), RemoteError> {
    let local_branch = current_local_branch_name(repo)?;
    let mut branch = repo.find_branch(&local_branch, BranchType::Local)?;
    branch.set_upstream(None)?;
    Ok(())
}

pub fn remove_remote(repo: &Repository, name: &str) -> Result<(), RemoteError> {
    let branches = local_branches_using_remote(repo, name)?;
    if !branches.is_empty() {
        return Err(RemoteError::RemoteInUse {
            name: name.to_string(),
            branches,
        });
    }
    delete_remote(repo, name)?;
    clear_remote_auth_profile(repo, name)?;
    Ok(())
}

pub fn remote_upstreams(
    repo: &Repository,
    remote_name: &str,
) -> Result<Vec<UpstreamInfo>, RemoteError> {
    remote_upstreams_cached(
        repo,
        remote_name,
        &mut crate::ahead_behind::AheadBehindCache::default(),
    )
}

/// [`remote_upstreams`], with the ahead/behind counts kept in `cache` (#112): after the branch
/// list of the same refresh, it counts nothing again.
pub fn remote_upstreams_cached(
    repo: &Repository,
    remote_name: &str,
    cache: &mut crate::ahead_behind::AheadBehindCache,
) -> Result<Vec<UpstreamInfo>, RemoteError> {
    let config = crate::remote_url_includes::config(repo)?;
    cache.begin(repo);
    let remotes = &mut crate::remote_cache::Remotes::new(repo);
    let mut upstreams = Vec::new();
    for entry in repo.branches(Some(BranchType::Local))? {
        let (branch, _) = entry?;
        let Ok(Some(local_branch)) = branch.name() else {
            continue;
        };
        match config.get_string(&format!("branch.{local_branch}.remote")) {
            Ok(configured_remote) if configured_remote == remote_name => {}
            Ok(_) | Err(git2::Error { .. }) => continue,
        }
        let merge_ref = config.get_string(&format!("branch.{local_branch}.merge"))?;
        let remote_branch = merge_ref
            .strip_prefix("refs/heads/")
            .unwrap_or(&merge_ref)
            .to_string();
        let (ahead, behind) =
            ahead_behind(remotes, cache, local_branch, remote_name, &remote_branch);
        let push_remote = configured_push_remote(&config, local_branch)?
            .unwrap_or_else(|| remote_name.to_string());
        let push_branch = upstream_push_branch(
            remotes,
            &config,
            local_branch,
            &push_remote,
            remote_name,
            &remote_branch,
        )?;
        let tracking_name = upstream_tracking_name(remotes, remote_name, &remote_branch);
        upstreams.push(UpstreamInfo {
            local_branch: local_branch.to_string(),
            remote_name: remote_name.to_string(),
            push_remote,
            remote_branch,
            ahead,
            behind,
            tracking_name,
            push_branch,
        });
    }
    Ok(upstreams)
}

/// Removes what `git remote rm` removes (#1181), everything checked before anything changes:
/// the remote's remote-tracking refs, its section, and the settings of the repository's own file
/// that track or push to it (a tracking branch loses its `merge` too). Not libgit2's remote
/// delete: it removes the settings of a remote `<name>.x` too, deletes every ref the remote's
/// push refspecs name (local branches), and takes a `branch.a.b.remote` naming the remote for
/// branch `a`'s.
fn delete_remote(repo: &Repository, name: &str) -> Result<(), RemoteError> {
    crate::valueless_setting::refuse_valueless_branch_remotes::<RemoteError>(repo)?;
    repo.find_remote(name)?;
    let section = format!("remote.{name}");
    let naming = settings_naming_remote(repo, name)?;
    let merges: BTreeSet<String> = naming
        .iter()
        .filter_map(|setting| {
            let branch = setting.strip_prefix("branch.")?.strip_suffix(".remote")?;
            Some(format!("branch.{branch}.merge"))
        })
        .collect();
    let settings = crate::config_section::Settings::read::<RemoteError>(repo, |setting| {
        naming.contains(setting)
            || merges.contains(setting)
            || crate::config_section::variable_of(setting, &section).is_some()
    })?;
    delete_remote_tracking_refs(repo, name)?;
    settings.remove::<RemoteError>()
}

/// The remote-tracking refs `git remote rm` deletes: those under `refs/remotes/` a fetch refspec
/// of remote `name` stores into, unless another remote's fetch refspec stores into it too.
fn delete_remote_tracking_refs(repo: &Repository, name: &str) -> Result<(), RemoteError> {
    let remote = repo.find_remote(name)?;
    let mut others = Vec::new();
    for other in repo.remotes()?.iter() {
        let Some(other) = other? else { continue };
        if other != name {
            others.push(repo.find_remote(other)?);
        }
    }
    let stores_into = |remote: &git2::Remote<'_>, reference: &str| {
        remote
            .refspecs()
            .any(|spec| spec.direction() == Direction::Fetch && spec.dst_matches(reference))
    };
    let mut doomed = Vec::new();
    for reference in repo.references()? {
        let reference = reference?;
        let Ok(reference_name) = reference.name() else {
            continue;
        };
        if reference_name.starts_with("refs/remotes/")
            && stores_into(&remote, reference_name)
            && !others
                .iter()
                .any(|other| stores_into(other, reference_name))
        {
            doomed.push(reference_name.to_string());
        }
    }
    for reference_name in doomed {
        repo.find_reference(&reference_name)?.delete()?;
    }
    Ok(())
}

/// The settings of any config file naming remote `name` as a branch's upstream remote or push
/// remote, or as the default push remote: `branch.<branch>.remote`, `branch.<branch>.pushRemote`
/// and `remote.pushDefault`.
fn settings_naming_remote(repo: &Repository, name: &str) -> Result<BTreeSet<String>, RemoteError> {
    let config = repo.config()?;
    let mut naming = BTreeSet::new();
    let mut entries = config.entries(None)?;
    while let Some(entry) = entries.next() {
        let entry = entry?;
        // One written without a value names no remote (and `value` would panic on it).
        if !entry.has_value() {
            continue;
        }
        let (Ok(setting), Ok(value)) = (entry.name(), entry.value()) else {
            continue;
        };
        let names_remote = setting == "remote.pushdefault"
            || setting.strip_prefix("branch.").is_some_and(|rest| {
                rest.strip_suffix(".remote")
                    .or_else(|| rest.strip_suffix(".pushremote"))
                    .is_some_and(|branch| !branch.is_empty())
            });
        if names_remote && value == name {
            naming.insert(setting.to_string());
        }
    }
    Ok(naming)
}

/// Moves remote `old_name`'s refs (`refs/remotes/<old_name>/…`) to `refs/remotes/<new_name>/`,
/// a symbolic one (`origin/HEAD`) then pointing at the moved target.
fn rename_remote_refs(
    repo: &Repository,
    old_name: &str,
    new_name: &str,
) -> Result<(), RemoteError> {
    let old_prefix = format!("refs/remotes/{old_name}/");
    let new_prefix = format!("refs/remotes/{new_name}/");
    let message = format!("remote: renamed {old_name} to {new_name}");
    let mut names = Vec::new();
    for reference in repo.references()? {
        let reference = reference?;
        if let Ok(name) = reference.name() {
            if name.starts_with(&old_prefix) {
                names.push(name.to_string());
            }
        }
    }
    for name in names {
        let renamed_name = format!("{new_prefix}{}", &name[old_prefix.len()..]);
        let mut renamed = repo
            .find_reference(&name)?
            .rename(&renamed_name, true, &message)?;
        let target = renamed
            .symbolic_target()?
            .and_then(|target| target.strip_prefix(&old_prefix))
            .map(|rest| format!("{new_prefix}{rest}"));
        if let Some(target) = target {
            renamed.symbolic_set_target(&target, &message)?;
        }
    }
    Ok(())
}

/// Removes remote `name` with the upstream settings of the branches tracking it, as
/// `git remote rm` does.
pub fn remove_remote_and_clear_upstreams(repo: &Repository, name: &str) -> Result<(), RemoteError> {
    delete_remote(repo, name)?;
    clear_remote_auth_profile(repo, name)?;
    Ok(())
}

fn current_local_branch_name(repo: &Repository) -> Result<String, RemoteError> {
    let head = repo.head()?;
    if !head.is_branch() {
        return Err(RemoteError::DetachedHead);
    }
    Ok(head.shorthand()?.to_string())
}

/// One push: which refs go to which remote, and how.
struct PushRequest<'a> {
    remote_name: &'a str,
    refspecs: &'a [String],
    operation: TransferOperation,
    /// Force-with-lease: each destination ref and the value the remote must still have.
    leases: Vec<(String, git2::Oid)>,
    /// Skip the `pre-push` hook.
    no_verify: bool,
    /// A branch push's `push.recurseSubmodules` step (#1442), run after `pre-push`.
    submodules: Option<crate::push_submodules::Recursion>,
}

/// What the push callbacks found, for [`push_outcome`] to turn into the push's result.
#[derive(Default)]
struct PushState {
    /// Cancelled at negotiation (or while `pre-push` ran): the remote is untouched.
    cancelled_at_negotiation: Cell<bool>,
    /// The lease's ref moved on the remote.
    stale_lease: Cell<bool>,
    /// `pre-push` failed or couldn't run.
    hook_failure: RefCell<Option<RemoteError>>,
    /// The submodules weren't pushed, or `check` found some to push (#1442).
    submodule_failure: RefCell<Option<RemoteError>>,
    /// The Git LFS objects weren't uploaded (#1470).
    lfs_failure: RefCell<Option<RemoteError>>,
    /// `push.recurseSubmodules=only`: the submodules were pushed, the superproject is left.
    superproject_left: Cell<bool>,
    /// The remote rejected a ref (a non-fast-forward wins over other rejections).
    rejection: Cell<Option<TransferErrorKind>>,
}

fn push_refs(
    repo: &Repository,
    request: &PushRequest<'_>,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<(), RemoteError> {
    // Its URLs as an included `insteadOf`/`pushInsteadOf` rewrites them (#1409).
    let mut remote = crate::remote_url_includes::find_remote(repo, request.remote_name)?;
    let push_url = remote
        .pushurl()
        .ok()
        .flatten()
        .or_else(|| remote.url().ok())
        .unwrap_or_default()
        .to_string();
    let settings = crate::remote_url_includes::config(repo)?;
    crate::network::refuse_plain_http_through_proxy(
        &settings,
        Some(request.remote_name),
        &push_url,
    )?;
    let run_pre_push =
        !request.no_verify && crate::hooks::will_run(repo, "pre-push").unwrap_or(false);
    let state = PushState::default();
    let mut helped = None;
    let credentials = with_helpers(credentials, &settings, cancel, &mut helped);
    let credentials = RefCell::new(credentials);
    let reporter = RefCell::new(reporter);

    // Connect first, on its own, as a fetch does (`fetch_with`): `push` below reuses this
    // connection (libgit2's `connect_or_reset_options`), and the caller learns when the remote
    // answered (`TransferReporter::connected`) before anything is sent or written (#547).
    let tls = crate::network::TlsSettings::prepare(&settings)?;
    let proxy = || crate::network::proxy_options(&settings, Some(request.remote_name), &push_url);
    let headers = crate::network::extra_headers(&settings, &push_url);
    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    let mut connect_callbacks = RemoteCallbacks::new();
    connect_callbacks.credentials(|url, username, allowed| {
        credentials.borrow_mut().credential(url, username, allowed)
    });
    tls.check_certificates(&push_url, &mut connect_callbacks);
    let mut connection = crate::network::connect(
        &mut remote,
        Direction::Push,
        connect_callbacks,
        proxy(),
        &headers,
    )
    .map_err(|error| connect_error(cancel, error, is_local_url(&push_url)))?;
    credentials.borrow_mut().accepted();
    if !reporter.borrow_mut().connected() || cancel() {
        return Err(RemoteError::Cancelled);
    }
    let mut refspecs = request.refspecs.to_vec();
    if matches!(
        request.operation,
        TransferOperation::PushBranch | TransferOperation::ForcePushBranch
    ) && config_bool(&settings, "push.followTags")?.unwrap_or(false)
    {
        let advertised: HashSet<String> = connection
            .remote()
            .list()?
            .iter()
            .map(|head| head.name().to_string())
            .collect();
        refspecs.extend(followed_tags(repo, request.refspecs, &advertised)?);
    }
    // `push` below sends, runs `pre-push` and writes tracking refs in one call, and may land on
    // the remote however it ends, so the caller must not give up on it from here on (#1064).
    if !reporter.borrow_mut().writing() {
        return Err(RemoteError::Cancelled);
    }

    let mut callbacks = RemoteCallbacks::new();

    callbacks.credentials(|url, username, allowed| {
        credentials.borrow_mut().credential(url, username, allowed)
    });
    // `push_negotiation` fires once between ref negotiation and the pack upload; returning an
    // error there is libgit2's documented way to cancel a push, and it is the **last** point a
    // push is cancelled (the first is right after connecting, above). Nothing has been sent yet,
    // so the remote is guaranteed untouched.
    //
    // After it, the push is committed: git2 0.21's `push_transfer_progress` returns `()` and
    // cannot abort, and `push_update_reference`/`sideband_progress` run from the server's
    // report-status — i.e. *after* the remote already applied the update. Aborting there would
    // report "cancelled" for a push that actually landed (and skip the local tracking-ref
    // update), so a cancel pressed after negotiation is deliberately ignored and the push
    // reports its real outcome.
    callbacks.push_negotiation(|updates| {
        negotiate(
            repo,
            request,
            &push_url,
            run_pre_push,
            updates,
            cancel,
            &credentials,
            &reporter,
            &state,
        )
    });
    callbacks.push_transfer_progress(|current, total, transferred_bytes| {
        reporter.borrow_mut().report(TransferProgress {
            operation_id: String::new(),
            operation: request.operation,
            phase: TransferPhase::Receiving,
            current,
            total,
            received_bytes: transferred_bytes,
            message: None,
        });
    });
    callbacks.push_update_reference(|_reference, status| {
        record_ref_update(status, request.operation, &reporter, &state);
        Ok(())
    });

    tls.check_certificates(&push_url, &mut callbacks);
    let mut options = PushOptions::new();
    options
        .remote_callbacks(callbacks)
        .proxy_options(proxy())
        .custom_headers(&header_refs);
    let pushed = connection.remote().push(&refspecs, Some(&mut options));
    push_outcome(pushed, &state)
}

/// `push.followTags` (git's `--follow-tags`, #1296): a refspec for each annotated tag the remote
/// doesn't have (`advertised` lacks its name) whose commit is reachable from what `refspecs`
/// push. Lightweight tags and tags of a tree or blob never follow.
fn followed_tags(
    repo: &Repository,
    refspecs: &[String],
    advertised: &HashSet<String>,
) -> Result<Vec<String>, git2::Error> {
    let mut tips = Vec::new();
    for refspec in refspecs {
        let src = refspec
            .trim_start_matches('+')
            .split(':')
            .next()
            .unwrap_or("");
        if !src.is_empty() {
            tips.push(repo.revparse_single(src)?.peel_to_commit()?.id());
        }
    }
    let mut followed = Vec::new();
    for name in repo.tag_names(None)?.iter().flatten().flatten() {
        let full = format!("refs/tags/{name}");
        if advertised.contains(&full) {
            continue;
        }
        let Some(target) = repo.find_reference(&full)?.target() else {
            continue;
        };
        let Ok(tag) = repo.find_tag(target) else {
            continue;
        };
        let Ok(commit) = tag.as_object().peel_to_commit() else {
            continue;
        };
        let reachable = tips.iter().any(|&tip| {
            tip == commit.id() || repo.graph_descendant_of(tip, commit.id()).unwrap_or(false)
        });
        if reachable {
            followed.push(format!("{full}:{full}"));
        }
    }
    Ok(followed)
}

/// The push's negotiation step (`push_negotiation`): cancels when asked, refuses a stale lease
/// and runs `pre-push`. An `Err` aborts the push before anything is sent; `state` says why.
#[allow(clippy::too_many_arguments)]
fn negotiate(
    repo: &Repository,
    request: &PushRequest<'_>,
    push_url: &str,
    run_pre_push: bool,
    updates: &[git2::PushUpdate<'_>],
    cancel: &dyn Fn() -> bool,
    credentials: &RefCell<&mut dyn CredentialProvider>,
    reporter: &RefCell<&mut dyn TransferReporter>,
    state: &PushState,
) -> Result<(), git2::Error> {
    if cancel() {
        state.cancelled_at_negotiation.set(true);
        return Err(git2::Error::from_str("transfer cancelled"));
    }
    // Force-with-lease: `src()` is what the remote advertised for the destination ref
    // (zero when absent). This runs after advertisement and before any pack data is sent,
    // so refusing here leaves the remote untouched — the same window
    // `git push --force-with-lease` has.
    for (dst, expected) in &request.leases {
        let current = updates
            .iter()
            .find(|update| update.dst_refname() == Ok(dst.as_str()))
            .map(|update| update.src())
            .unwrap_or(git2::Oid::ZERO_SHA1);
        if current != *expected {
            state.stale_lease.set(true);
            return Err(git2::Error::from_str("stale lease"));
        }
    }
    // git runs pre-push at exactly this point: refs advertised (so `src()` is the live
    // remote SHA), nothing sent yet. A stale lease was rejected above first, as git does.
    if run_pre_push {
        reporter.borrow_mut().report(TransferProgress {
            operation_id: String::new(),
            operation: request.operation,
            phase: TransferPhase::RunningHook,
            current: 0,
            total: 0,
            received_bytes: 0,
            message: None,
        });
        let input = pre_push_input(updates);
        let args = [request.remote_name, push_url];
        let invocation = crate::hooks::HookInvocation {
            name: "pre-push",
            args: &args,
            stdin: Some(input.as_bytes()),
            env: &[],
        };
        match crate::hooks::run_hook(repo, &invocation, cancel, crate::hooks::HOOK_TIMEOUT) {
            Ok(outcome) => {
                if let Some(output) =
                    crate::hooks::failure_output(&outcome, crate::hooks::HOOK_TIMEOUT)
                {
                    *state.hook_failure.borrow_mut() = Some(RemoteError::HookFailed {
                        hook: "pre-push".to_string(),
                        output,
                    });
                    return Err(git2::Error::from_str("pre-push hook failed"));
                }
            }
            Err(crate::hooks::HookError::Cancelled { .. }) => {
                state.cancelled_at_negotiation.set(true);
                return Err(git2::Error::from_str("transfer cancelled"));
            }
            Err(error) => {
                *state.hook_failure.borrow_mut() = Some(RemoteError::Hook(error));
                return Err(git2::Error::from_str("pre-push hook could not run"));
            }
        }
    }
    // git pushes or checks the submodules here: after `pre-push`, before anything is sent. The
    // commits are what each ref would be set to, those already on the remote included.
    if let Some(recursion) = &request.submodules {
        let tips: Vec<git2::Oid> = updates
            .iter()
            .map(|update| update.dst())
            .filter(|id| !id.is_zero())
            .collect();
        let mut credentials = credentials.borrow_mut();
        let mut reporter = reporter.borrow_mut();
        match crate::push_submodules::push_first(
            repo,
            request.remote_name,
            &tips,
            recursion,
            &mut **credentials,
            &mut **reporter,
            cancel,
        ) {
            Ok(true) => {}
            Ok(false) => {
                state.superproject_left.set(true);
                return Err(git2::Error::from_str("only the submodules are pushed"));
            }
            Err(error) => {
                *state.submodule_failure.borrow_mut() = Some(error);
                return Err(git2::Error::from_str("the submodules weren't pushed"));
            }
        }
    }
    // Where git runs git-lfs's `pre-push`: its objects go before the commits that name them.
    let pairs: Vec<(git2::Oid, git2::Oid)> = updates
        .iter()
        .map(|update| (update.src(), update.dst()))
        .collect();
    let mut credentials = credentials.borrow_mut();
    if let Err(error) =
        crate::lfs::upload_for_push(repo, request.remote_name, &pairs, &mut **credentials)
    {
        *state.lfs_failure.borrow_mut() = Some(error);
        return Err(git2::Error::from_str(
            "the Git LFS objects weren't uploaded",
        ));
    }
    Ok(())
}

/// The remote's answer for one ref (`push_update_reference`): a rejection (`status`) is recorded
/// in `state`, an applied update reported as progress.
fn record_ref_update(
    status: Option<&str>,
    operation: TransferOperation,
    reporter: &RefCell<&mut dyn TransferReporter>,
    state: &PushState,
) {
    if let Some(status) = status {
        let status = status.to_ascii_lowercase();
        let kind = if status.contains("non-fast-forward") || status.contains("nonfastforward") {
            TransferErrorKind::NonFastForward
        } else {
            TransferErrorKind::RejectedRemoteRef
        };
        if state.rejection.get() != Some(TransferErrorKind::NonFastForward) {
            state.rejection.set(Some(kind));
        }
        return;
    }
    reporter.borrow_mut().report(TransferProgress {
        operation_id: String::new(),
        operation,
        phase: TransferPhase::Updating,
        current: 0,
        total: 0,
        received_bytes: 0,
        message: None,
    });
}

/// The push's result from libgit2's answer and what the callbacks recorded.
fn push_outcome(pushed: Result<(), git2::Error>, state: &PushState) -> Result<(), RemoteError> {
    // Only a negotiation-time abort is a cancellation; a genuine failure that happens while
    // Cancel is pressed keeps its real classification.
    if let Err(error) = pushed {
        return if state.stale_lease.get() {
            Err(RemoteError::StaleLease)
        } else if state.cancelled_at_negotiation.get() {
            Err(RemoteError::Cancelled)
        } else if let Some(failure) = state.hook_failure.borrow_mut().take() {
            Err(failure)
        } else if let Some(failure) = state.submodule_failure.borrow_mut().take() {
            Err(failure)
        } else if let Some(failure) = state.lfs_failure.borrow_mut().take() {
            Err(failure)
        } else if state.superproject_left.get() {
            Ok(())
        } else if error.code() == ErrorCode::NotFastForward {
            Err(RemoteError::NonFastForward)
        } else {
            Err(error.into())
        };
    }
    match state.rejection.get() {
        Some(TransferErrorKind::NonFastForward) => Err(RemoteError::NonFastForward),
        Some(TransferErrorKind::RejectedRemoteRef) => Err(RemoteError::RejectedRemoteRef),
        // A lease failure aborts at negotiation, never as a per-ref rejection.
        Some(TransferErrorKind::StaleLease) => unreachable!(),
        Some(TransferErrorKind::MissingCredential) => unreachable!(),
        Some(TransferErrorKind::CredentialStoreFailure) => unreachable!(),
        Some(TransferErrorKind::SshAgentFailure) => unreachable!(),
        Some(TransferErrorKind::TransferFailed) => unreachable!(),
        // Cancellation aborts the `push` call itself (above); it is never recorded as a
        // per-reference rejection.
        Some(TransferErrorKind::Cancelled) => unreachable!(),
        // A hook failure aborts negotiation, never a per-ref rejection.
        Some(TransferErrorKind::HookFailed) => unreachable!(),
        // A held local lock fails the `push` call itself, never a per-ref rejection.
        Some(TransferErrorKind::LockHeld) => unreachable!(),
        // Refused before connecting, never a per-ref rejection.
        Some(TransferErrorKind::ProxyUnsupported) => unreachable!(),
        // Fail the connection, never a per-ref rejection.
        Some(TransferErrorKind::SshHostKey) => unreachable!(),
        Some(TransferErrorKind::SshKeyPassphrase) => unreachable!(),
        None => Ok(()),
    }
}

/// git's pre-push stdin: `<local ref> <local sha> <remote ref> <remote sha>` per ref that will
/// change. `src()` is what the remote advertised (zero when the ref is new), `dst()` the new
/// value (zero for a deletion, whose local ref is `(delete)`).
fn pre_push_input(updates: &[git2::PushUpdate<'_>]) -> String {
    let mut input = String::new();
    for update in updates {
        if update.src() == update.dst() {
            continue;
        }
        let local_ref = if update.dst().is_zero() {
            "(delete)"
        } else {
            update.src_refname().unwrap_or("")
        };
        let remote_ref = update.dst_refname().unwrap_or("");
        input.push_str(&format!(
            "{local_ref} {} {remote_ref} {}\n",
            update.dst(),
            update.src()
        ));
    }
    input
}

fn validate_tag_name(name: &str) -> Result<(), RemoteError> {
    if name.starts_with('+') || !Tag::is_valid_name(name) {
        return Err(git2::Error::from_str("invalid tag name").into());
    }
    Ok(())
}

fn validate_urls(fetch_url: &str, push_url: Option<&str>) -> Result<(), RemoteError> {
    validate_url(fetch_url)?;
    push_url.map_or(Ok(()), validate_url)
}

fn validate_url(url: &str) -> Result<(), RemoteError> {
    if url_contains_embedded_credentials(url) {
        return Err(RemoteError::CredentialBearingUrl);
    }
    Ok(())
}

fn url_contains_embedded_credentials(url: &str) -> bool {
    Url::parse(url).is_ok_and(|parsed| contains_embedded_credentials(&parsed))
}

/// What `list_remotes` shows for `url`: an http(s) URL written outside the app with user
/// information (#1081) gets `***` in its place, so neither a user name, often a token, nor a
/// password leaves git-core.
fn listed_url(url: &str) -> String {
    match Url::parse(url) {
        Ok(mut parsed) if contains_embedded_credentials(&parsed) => {
            // Infallible for http(s): both only fail for URLs without a host.
            let _ = parsed.set_username(HIDDEN_USER_INFO);
            let _ = parsed.set_password(None);
            parsed.into()
        }
        _ => url.to_string(),
    }
}

const HIDDEN_USER_INFO: &str = "***";

/// `url` without user information, for keying a saved HTTPS token: libgit2 asks for credentials
/// with the URL as configured, and `list_remotes` shows a hidden one as `***`.
pub fn url_without_user_info(url: &str) -> String {
    match Url::parse(url) {
        Ok(mut parsed) if contains_embedded_credentials(&parsed) => {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.into()
        }
        _ => url.to_string(),
    }
}

/// An http(s) URL with any user information: a user name alone is often a token.
pub(crate) fn contains_embedded_credentials(parsed: &Url) -> bool {
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    !parsed.username().is_empty() || parsed.password().is_some()
}

pub fn remote_auth_profile(
    repo: &Repository,
    remote: &str,
) -> Result<Option<RemoteAuthMode>, RemoteError> {
    let config = repo.config()?;
    let auth_mode = match config.get_string(&remote_auth_key(remote, "auth-mode")) {
        Ok(auth_mode) => auth_mode,
        Err(error) if error.code() == ErrorCode::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    match auth_mode.as_str() {
        "https-token" => Ok(Some(RemoteAuthMode::HttpsToken {
            username: config.get_string(&remote_auth_key(remote, "username"))?,
        })),
        "ssh-agent" => Ok(Some(RemoteAuthMode::SshAgent)),
        _ => Ok(None),
    }
}

fn remote_auth_key(remote: &str, field: &str) -> String {
    format!("browsitory.remote.{remote}.{field}")
}

fn remove_config_key(config: &mut git2::Config, key: &str) -> Result<(), RemoteError> {
    match config.remove(key) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn local_branches_using_remote(
    repo: &Repository,
    remote_name: &str,
) -> Result<Vec<String>, RemoteError> {
    let config = repo.config()?;
    let mut branches = Vec::new();
    for entry in repo.branches(Some(BranchType::Local))? {
        let (branch, _) = entry?;
        let Ok(Some(name)) = branch.name() else {
            continue;
        };
        let remote_key = format!("branch.{name}.remote");
        match config.get_string(&remote_key) {
            Ok(configured_remote) if configured_remote == remote_name => {
                branches.push(name.to_string())
            }
            Ok(_) => {}
            Err(error) if error.code() == ErrorCode::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(branches)
}
