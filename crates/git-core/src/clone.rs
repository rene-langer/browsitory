//! Clone a remote into a new working directory, with the same credential, progress and cancel
//! seams as `remote::fetch_remote`. See
//! `docs/superpowers/specs/2026-10-17-parity-batch3a-design.md`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use git2::build::{CheckoutBuilder, RepoBuilder};
use git2::{CheckoutNotificationType, ErrorClass, ErrorCode, FetchOptions, RemoteCallbacks};
use thiserror::Error;
use url::Url;

use crate::remote::{
    contains_embedded_credentials, CredentialProvider, RemoteError, TransferErrorKind,
    TransferOperation, TransferPhase, TransferProgress, TransferReporter,
};
use crate::submodule::{init_submodule, list_submodules, update_submodule_with_credentials};
use crate::worktree_guard::{find_case_collision, CasePolicy, GuardSource};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneOptions {
    pub url: String,
    pub dest: PathBuf,
    pub branch: Option<String>,
    pub recurse_submodules: bool,
    /// `git clone --depth <n>` (#1319): only the latest `n` commits of each fetched branch.
    pub depth: Option<u32>,
    /// `git clone --single-branch` (#1319): only `branch` (or the remote's default branch) is
    /// fetched, now and by later fetches.
    pub single_branch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneOutcome {
    pub path: PathBuf,
    /// Submodule paths whose init/update failed; the clone itself succeeded.
    pub submodule_failures: Vec<String>,
}

#[derive(Debug, Error)]
pub enum CloneError {
    #[error("Unsupported URL.")]
    InvalidUrl,
    #[error("The URL contains a password or token.")]
    CredentialBearingUrl,
    #[error("Destination already exists and isn't empty.")]
    DestNotEmpty,
    #[error("Branch not found on remote.")]
    BranchNotFound,
    #[error("Clone cancelled.")]
    Cancelled,
    /// A shallow clone of a local path or `file://` URL (#1319): libgit2's local transport
    /// can't fetch shallow, so nothing was made.
    #[error("Only a repository on a server can be cloned with part of its history.")]
    ShallowNeedsServer,
    #[error("{message}")]
    Transfer {
        kind: TransferErrorKind,
        message: String,
    },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    CaseCollision(#[from] crate::CaseCollision),
    /// `core.ignorecase` is on for the new repository (a global setting on a case-sensitive
    /// file system) and its HEAD commit holds two paths that differ only in case (#512): the
    /// checkout would keep only one of them in the index.
    #[error(transparent)]
    CasePair(#[from] crate::CasePair),
    /// `core.ignorecase` can't be read, so the case-collision check can't run (#225).
    #[error(transparent)]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    /// Windows: a checkout stopped at a file another program holds open (#303).
    #[error(transparent)]
    HeldOpen(#[from] crate::HeldOpen),
    /// The user's or the system's config has a conflict style written without a value, which
    /// libgit2's checkout of the new repository would crash on (#1189); nothing was made.
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
}

impl From<git2::Error> for CloneError {
    fn from(error: git2::Error) -> Self {
        let message = error.message().to_string();
        let kind = RemoteError::Git(error).transfer_error_kind();
        CloneError::Transfer { kind, message }
    }
}

/// User-typed clone URLs may point at a local repository, so unlike submodule URLs `file://`
/// and plain paths are allowed. Refused: empty input, remote-helper syntax
/// (`<transport>::<address>`, recognised as a `::` with no `/` before it so `ssh://[::1]/r`
/// still passes), URLs carrying a password, and http(s) URLs carrying a user name: git would
/// write it, often a token, into `.git/config` in plain text (#1052).
pub fn validate_clone_url(url: &str) -> Result<(), CloneError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(CloneError::InvalidUrl);
    }
    if let Some(index) = url.find("::") {
        if !url[..index].contains('/') {
            return Err(CloneError::InvalidUrl);
        }
    }
    if let Ok(parsed) = Url::parse(url) {
        if parsed.password().is_some() || contains_embedded_credentials(&parsed) {
            return Err(CloneError::CredentialBearingUrl);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum DestState {
    Created,
    ExistingEmpty,
}

fn prepare_dest(dest: &Path) -> Result<DestState, CloneError> {
    match std::fs::symlink_metadata(dest) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(dest)?;
            Ok(DestState::Created)
        }
        Err(error) => Err(error.into()),
        Ok(meta) if meta.is_dir() && std::fs::read_dir(dest)?.next().is_none() => {
            Ok(DestState::ExistingEmpty)
        }
        Ok(_) => Err(CloneError::DestNotEmpty),
    }
}

/// Undoes a failed clone: everything in `dest` was written by us, because `prepare_dest` only
/// accepts a missing or empty directory. A directory the user picked stays, emptied.
fn cleanup(dest: &Path, state: DestState) {
    match state {
        DestState::Created => {
            let _ = std::fs::remove_dir_all(dest);
        }
        DestState::ExistingEmpty => {
            let Ok(entries) = std::fs::read_dir(dest) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let is_real_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                let _ = if is_real_dir {
                    std::fs::remove_dir_all(&path)
                } else {
                    // A Windows folder link or junction is removed with `RemoveDirectoryW`
                    // (the link itself, never its target).
                    std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path))
                };
            }
        }
    }
}

pub fn clone_repo(
    opts: &CloneOptions,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
) -> Result<CloneOutcome, CloneError> {
    clone_repo_with(opts, credentials, reporter, cancel, CasePolicy::FromRepo)
}

/// [`clone_repo`] with the case-collision policy as a parameter (tests force it on Linux).
pub(crate) fn clone_repo_with(
    opts: &CloneOptions,
    credentials: &mut dyn CredentialProvider,
    reporter: &mut dyn TransferReporter,
    cancel: &dyn Fn() -> bool,
    policy: CasePolicy,
) -> Result<CloneOutcome, CloneError> {
    validate_clone_url(&opts.url)?;
    if !opts.dest.is_absolute() {
        return Err(CloneError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Destination must be an absolute path.",
        )));
    }
    let url = opts.url.trim();
    let branch = opts
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty());
    // libgit2's local transport (paths and `file://`) refuses a depth.
    if opts.depth.is_some() && crate::remote::is_local_url(url) {
        return Err(CloneError::ShallowNeedsServer);
    }
    if cancel() {
        return Err(CloneError::Cancelled);
    }
    crate::valueless_setting::refuse_for_new_checkout::<CloneError>()?;
    let remote_name = default_remote_name()?;
    let remote_name = remote_name.as_str();
    let state = prepare_dest(&opts.dest)?;

    let user_config = git2::Config::open_default().or_else(|_| git2::Config::new());
    let mut helped = None;
    let credentials = match &user_config {
        Ok(config) => crate::remote::with_helpers(credentials, config, cancel, &mut helped),
        Err(_) => credentials,
    };
    let credentials = RefCell::new(credentials);
    let reporter = RefCell::new(reporter);
    // The one branch a single-branch clone fetches.
    let mut single_branch: Option<String> = None;
    let result = git2::Config::open_default()
        .and_then(|config| {
            // The new repository's remote, which libgit2 looks the proxy up for.
            crate::network::refuse_plain_http_through_proxy(&config, Some(remote_name), url)?;
            let headers = crate::network::extra_headers(&config, url);
            Ok((
                crate::network::TlsSettings::prepare(&config)?,
                headers,
                config,
            ))
        })
        .and_then(|(tls, headers, config)| {
            let proxy = || crate::network::proxy_options(&config, Some(remote_name), url);
            let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
            let mut callbacks = RemoteCallbacks::new();
            callbacks.credentials(|url, username, allowed| {
                credentials.borrow_mut().credential(url, username, allowed)
            });
            callbacks.transfer_progress(|progress| {
                if cancel() {
                    return false;
                }
                reporter.borrow_mut().report(TransferProgress {
                    operation_id: String::new(),
                    operation: TransferOperation::Clone,
                    phase: TransferPhase::Receiving,
                    current: progress.received_objects(),
                    total: progress.total_objects(),
                    received_bytes: progress.received_bytes(),
                    message: None,
                });
                true
            });
            tls.check_certificates(url, &mut callbacks);
            if opts.single_branch {
                single_branch = match branch {
                    Some(branch) => Some(branch.to_string()),
                    None => remote_default_branch(url, &credentials, &tls, &headers, proxy())?,
                };
            }
            let mut fetch = FetchOptions::new();
            fetch
                .remote_callbacks(callbacks)
                .proxy_options(proxy())
                .custom_headers(&header_refs);
            if let Some(depth) = opts.depth {
                // A depth past `i32::MAX` (libgit2's "unshallow") and 0 both clone everything.
                fetch.depth(i32::try_from(depth).unwrap_or(i32::MAX));
                if single_branch.is_none() {
                    // As `git clone --depth --no-single-branch`, which fetches every tag (each
                    // with the depth); libgit2 would follow only the tags in the fetched history.
                    fetch.download_tags(git2::AutotagOption::All);
                }
            }

            // No checkout yet: the tree is checked for case collisions first (#156).
            let mut no_checkout = CheckoutBuilder::new();
            no_checkout.dry_run();

            let mut builder = RepoBuilder::new();
            builder.fetch_options(fetch).with_checkout(no_checkout);
            // libgit2 names the remote `origin`; git takes `clone.defaultRemoteName` (#1443).
            let name = remote_name.to_string();
            let single = single_branch.clone();
            builder.remote_create(move |repo, _origin, url| match &single {
                // As `git clone --single-branch`: only that branch, now and in later fetches.
                Some(single) => repo.remote_with_fetch(
                    &name,
                    url,
                    &format!("+refs/heads/{single}:refs/remotes/{name}/{single}"),
                ),
                None => repo.remote(&name, url),
            });
            if let Some(branch) = branch {
                builder.branch(branch);
            }
            builder.clone(url, &opts.dest)
        });

    let repo = match result.and_then(|repo| {
        credentials.borrow_mut().accepted();
        track_named_remote(&repo, remote_name)?;
        if let (Some(single), None) = (&single_branch, opts.depth) {
            drop_tags_outside(&repo, &format!("refs/remotes/{remote_name}/{single}"))?;
        }
        Ok(repo)
    }) {
        Ok(repo) => repo,
        Err(error) => {
            cleanup(&opts.dest, state);
            return Err(classify(error, branch.is_some(), cancel));
        }
    };

    if let Err(error) = checkout_clone(&repo, &reporter, cancel, policy) {
        drop(repo);
        cleanup(&opts.dest, state);
        return Err(match error {
            CheckoutFailure::Case(collision) => collision.into(),
            CheckoutFailure::CasePair(pair) => pair.into(),
            CheckoutFailure::Held(held) => held.into(),
            CheckoutFailure::CaseConfig(error) => error.into(),
            CheckoutFailure::Git(error) => classify(error, false, cancel),
        });
    }

    let submodule_failures = if cancel() {
        None
    } else if opts.recurse_submodules {
        update_all_submodules(&repo, &mut **credentials.borrow_mut(), cancel)
    } else {
        Some(Vec::new())
    };
    let Some(submodule_failures) =
        submodule_failures.filter(|_| reporter.borrow_mut().clone_complete())
    else {
        drop(repo);
        cleanup(&opts.dest, state);
        return Err(CloneError::Cancelled);
    };
    Ok(CloneOutcome {
        path: opts.dest.clone(),
        submodule_failures,
    })
}

/// The name of the clone's remote: `clone.defaultRemoteName` from the user's git config, else
/// `origin`. A name no remote can have is refused before anything is made, as git refuses it.
fn default_remote_name() -> Result<String, CloneError> {
    let name = git2::Config::open_default()
        .and_then(|config| config.get_string("clone.defaultRemoteName"))
        .unwrap_or_else(|_| "origin".to_string());
    if !git2::Remote::is_valid_name(&name) {
        return Err(CloneError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "'{name}' is not a valid remote name. Check clone.defaultRemoteName in your git \
                 config."
            ),
        )));
    }
    Ok(name)
}

/// libgit2's clone sets the checked-out branch to track `origin` whatever the remote is called;
/// git's tracks the clone's remote.
fn track_named_remote(repo: &git2::Repository, remote_name: &str) -> Result<(), git2::Error> {
    if remote_name == "origin" {
        return Ok(());
    }
    let head = repo.find_reference("HEAD")?;
    let Some(branch) = head
        .symbolic_target()?
        .and_then(|target| target.strip_prefix("refs/heads/"))
    else {
        return Ok(());
    };
    let key = format!("branch.{branch}.remote");
    let mut config = repo.config()?.open_level(git2::ConfigLevel::Local)?;
    if config
        .get_string(&key)
        .is_ok_and(|remote| remote == "origin")
    {
        config.set_str(&key, remote_name)?;
    }
    Ok(())
}

/// Deletes the tags that name no commit in `branch`'s history. libgit2's clone without a depth
/// fetches every tag; `git clone --single-branch` only those in the branch's history, so the
/// clone keeps those (the others' commits were downloaded but stay out of sight).
fn drop_tags_outside(repo: &git2::Repository, branch: &str) -> Result<(), git2::Error> {
    let Ok(tip) = repo.refname_to_id(branch) else {
        return Ok(());
    };
    let mut outside = Vec::new();
    for reference in repo.references_glob("refs/tags/*")? {
        let reference = reference?;
        let inside = reference.peel_to_commit().is_ok_and(|commit| {
            commit.id() == tip || repo.graph_descendant_of(tip, commit.id()).unwrap_or(false)
        });
        if !inside {
            if let Ok(name) = reference.name() {
                outside.push(name.to_string());
            }
        }
    }
    for name in outside {
        repo.find_reference(&name)?.delete()?;
    }
    Ok(())
}

/// The branch the remote's `HEAD` names, as `git clone --single-branch` without `--branch`
/// takes it: a connection of its own before the clone, with the clone's credentials, TLS and
/// proxy settings and extra headers. `None` for a remote without one (an empty repository): the
/// clone then fetches every branch.
fn remote_default_branch(
    url: &str,
    credentials: &RefCell<&mut dyn CredentialProvider>,
    tls: &crate::network::TlsSettings,
    headers: &[String],
    proxy: git2::ProxyOptions<'static>,
) -> Result<Option<String>, git2::Error> {
    let mut remote = git2::Remote::create_detached(url)?;
    let mut callbacks = RemoteCallbacks::new();
    callbacks.credentials(|url, username, allowed| {
        credentials.borrow_mut().credential(url, username, allowed)
    });
    tls.check_certificates(url, &mut callbacks);
    let connection = crate::network::connect(
        &mut remote,
        git2::Direction::Fetch,
        callbacks,
        proxy,
        headers,
    )?;
    credentials.borrow_mut().accepted();
    let Ok(head) = connection.default_branch() else {
        return Ok(None);
    };
    Ok(head
        .as_str()
        .ok()
        .and_then(|name| name.strip_prefix("refs/heads/"))
        .map(str::to_string))
}

enum CheckoutFailure {
    Case(crate::CaseCollision),
    CasePair(crate::CasePair),
    Held(crate::HeldOpen),
    CaseConfig(crate::CaseConfigUnreadable),
    Git(git2::Error),
}

impl From<crate::CaseConfigUnreadable> for CheckoutFailure {
    fn from(error: crate::CaseConfigUnreadable) -> Self {
        Self::CaseConfig(error)
    }
}

impl From<crate::CasePair> for CheckoutFailure {
    fn from(pair: crate::CasePair) -> Self {
        Self::CasePair(pair)
    }
}

impl From<crate::HeldOpen> for CheckoutFailure {
    fn from(held: crate::HeldOpen) -> Self {
        Self::Held(held)
    }
}

impl From<git2::Error> for CheckoutFailure {
    fn from(error: git2::Error) -> Self {
        Self::Git(error)
    }
}

/// Checks the fresh clone's HEAD tree for a case collision and, under `core.ignorecase`, for a
/// case pair (#512, `worktree_guard::refuse_case_pair`), then checks it out into the empty
/// work tree as the clone would have (forced), with progress and cancel. An unborn HEAD (empty
/// remote) has nothing to check out.
fn checkout_clone(
    repo: &git2::Repository,
    reporter: &RefCell<&mut dyn TransferReporter>,
    cancel: &dyn Fn() -> bool,
    policy: CasePolicy,
) -> Result<(), CheckoutFailure> {
    let Ok(tree) = repo.head().and_then(|head| head.peel_to_tree()) else {
        return Ok(());
    };
    if policy.applies(repo)? {
        const ALL: Option<&[&str]> = None;
        if let Some(collision) = find_case_collision(&GuardSource::Tree(&tree), ALL)? {
            return Err(CheckoutFailure::Case(collision));
        }
    }
    // The forced checkout below would keep one name of a pair in the ignore-case index. The
    // fresh index is empty, so the tree is all there is to check.
    crate::worktree_guard::refuse_case_pair::<CheckoutFailure, &str>(
        repo,
        Some(&GuardSource::Tree(&tree)),
        None,
    )?;
    let mut checkout = CheckoutBuilder::new();
    checkout.force();
    // Every written file is an `UPDATED` notification; returning false aborts the checkout.
    checkout.notify_on(CheckoutNotificationType::UPDATED);
    checkout.notify(|_kind, _path, _baseline, _target, _workdir| !cancel());
    checkout.progress(|_path, current, total| {
        reporter.borrow_mut().report(TransferProgress {
            operation_id: String::new(),
            operation: TransferOperation::Clone,
            phase: TransferPhase::Updating,
            current,
            total,
            received_bytes: 0,
            message: None,
        });
    });
    // A file another program holds open (#303): named while it is still there, before the
    // caller removes the clone. Its Git LFS files download together afterwards (#1529).
    crate::lfs::batch_checkouts(cancel, || repo.checkout_head(Some(&mut checkout))).map_err(
        crate::worktree_guard::held_open::<CheckoutFailure>(
            repo.workdir(),
            crate::HeldDuring::Clone,
        ),
    )?;
    Ok(())
}

fn classify(error: git2::Error, branch_requested: bool, cancel: &dyn Fn() -> bool) -> CloneError {
    if cancel() {
        return CloneError::Cancelled;
    }
    if branch_requested
        && error.code() == ErrorCode::NotFound
        && error.class() == ErrorClass::Reference
    {
        return CloneError::BranchNotFound;
    }
    let message = error.message().to_string();
    let kind = RemoteError::Git(error).transfer_error_kind();
    CloneError::Transfer { kind, message }
}

/// Best-effort: a submodule that can't be fetched (private URL, refused scheme) must not undo
/// an otherwise good clone. Failures are reported by path. `None` means the user cancelled
/// between submodules. The submodules' fetches ask the clone's `credentials` (#1287).
fn update_all_submodules(
    repo: &git2::Repository,
    credentials: &mut dyn CredentialProvider,
    cancel: &dyn Fn() -> bool,
) -> Option<Vec<String>> {
    let submodules = match list_submodules(repo) {
        Ok(submodules) => submodules,
        Err(_) => return Some(vec![".gitmodules".to_string()]),
    };
    let mut failures = Vec::new();
    for submodule in submodules {
        if cancel() {
            return None;
        }
        if init_submodule(repo, &submodule.path)
            .and_then(|()| {
                update_submodule_with_credentials(repo, &submodule.path, true, credentials)
            })
            .is_err()
        {
            failures.push(submodule.path);
        }
    }
    Some(failures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use git2::Repository;
    use tempfile::TempDir;

    struct NoCredentials;
    impl CredentialProvider for NoCredentials {
        fn credential(
            &mut self,
            _url: &str,
            _username: Option<&str>,
            _allowed: git2::CredentialType,
        ) -> Result<git2::Cred, git2::Error> {
            Err(git2::Error::from_str("no credentials"))
        }
    }

    #[derive(Default)]
    struct Phases(Vec<TransferPhase>);
    impl TransferReporter for Phases {
        fn report(&mut self, event: TransferProgress) {
            self.0.push(event.phase);
        }
    }

    /// A source repository whose `main` holds `a.txt`, plus `D -> /x` and `d/x` when `pair`.
    fn source(pair: bool) -> TempDir {
        let dir = TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut root = repo.treebuilder(None).unwrap();
        root.insert("a.txt", repo.blob(b"a\n").unwrap(), 0o100644)
            .unwrap();
        if pair {
            let mut inner = repo.treebuilder(None).unwrap();
            inner
                .insert("x", repo.blob(b"PWNED\n").unwrap(), 0o100644)
                .unwrap();
            root.insert("d", inner.write().unwrap(), 0o040000).unwrap();
            root.insert("D", repo.blob(b"/x").unwrap(), 0o120000)
                .unwrap();
        }
        let tree = repo.find_tree(root.write().unwrap()).unwrap();
        let sig = git2::Signature::now("T", "t@example.com").unwrap();
        repo.commit(Some("refs/heads/main"), &sig, &sig, "c", &tree, &[])
            .unwrap();
        repo.set_head("refs/heads/main").unwrap();
        dir
    }

    fn clone(
        src: &Path,
        dest: PathBuf,
        reporter: &mut dyn TransferReporter,
        cancel: &dyn Fn() -> bool,
    ) -> Result<CloneOutcome, CloneError> {
        let opts = CloneOptions {
            url: src.to_string_lossy().into_owned(),
            dest,
            branch: None,
            recurse_submodules: false,
            depth: None,
            single_branch: false,
        };
        clone_repo_with(
            &opts,
            &mut NoCredentials,
            reporter,
            cancel,
            CasePolicy::Always,
        )
    }

    #[test]
    fn cloning_a_repo_with_a_case_collision_fails_and_cleans_up() {
        let src = source(true);
        let parent = TempDir::new().unwrap();
        let created = parent.path().join("created");
        let error = clone(src.path(), created.clone(), &mut Phases::default(), &|| {
            false
        })
        .unwrap_err();
        assert!(matches!(error, CloneError::CaseCollision(_)), "{error}");
        assert!(!created.exists());

        let existing = parent.path().join("existing");
        std::fs::create_dir(&existing).unwrap();
        let error = clone(
            src.path(),
            existing.clone(),
            &mut Phases::default(),
            &|| false,
        )
        .unwrap_err();
        assert!(matches!(error, CloneError::CaseCollision(_)));
        assert_eq!(std::fs::read_dir(&existing).unwrap().count(), 0);
    }

    #[test]
    fn cloning_a_clean_repo_still_checks_out_and_reports_progress() {
        let src = source(false);
        let parent = TempDir::new().unwrap();
        let dest = parent.path().join("clone");
        let mut phases = Phases::default();
        let outcome = clone(src.path(), dest.clone(), &mut phases, &|| false).unwrap();
        assert_eq!(outcome.path, dest);
        assert_eq!(std::fs::read_to_string(dest.join("a.txt")).unwrap(), "a\n");
        assert!(phases.0.contains(&TransferPhase::Updating));
        let repo = Repository::open(&dest).unwrap();
        assert!(crate::status::status(&repo).unwrap().is_empty());
    }

    /// A caller that gave up on the clone, which only learns that once the clone is complete.
    struct GaveUp {
        asked: usize,
    }
    impl TransferReporter for GaveUp {
        fn report(&mut self, _event: TransferProgress) {}
        fn clone_complete(&mut self) -> bool {
            self.asked += 1;
            false
        }
    }

    /// #1159: a complete clone whose caller gave up on it is removed, not handed over: a folder
    /// it made goes, one the user picked stays, emptied.
    #[test]
    fn a_complete_clone_the_caller_gave_up_on_is_removed() {
        let src = source(false);
        let parent = TempDir::new().unwrap();
        let created = parent.path().join("created");
        let mut reporter = GaveUp { asked: 0 };
        let error = clone(src.path(), created.clone(), &mut reporter, &|| false).unwrap_err();
        assert!(matches!(error, CloneError::Cancelled), "{error}");
        assert_eq!(reporter.asked, 1);
        assert!(!created.exists());

        let existing = parent.path().join("existing");
        std::fs::create_dir(&existing).unwrap();
        let error = clone(src.path(), existing.clone(), &mut reporter, &|| false).unwrap_err();
        assert!(matches!(error, CloneError::Cancelled), "{error}");
        assert_eq!(std::fs::read_dir(&existing).unwrap().count(), 0);
    }

    /// A caller that keeps waiting gets the clone.
    #[test]
    fn a_complete_clone_is_handed_over_when_the_caller_still_waits() {
        struct Waits(usize);
        impl TransferReporter for Waits {
            fn report(&mut self, _event: TransferProgress) {}
            fn clone_complete(&mut self) -> bool {
                self.0 += 1;
                true
            }
        }
        let src = source(false);
        let parent = TempDir::new().unwrap();
        let dest = parent.path().join("clone");
        let mut reporter = Waits(0);
        clone(src.path(), dest.clone(), &mut reporter, &|| false).unwrap();
        assert_eq!(reporter.0, 1);
        assert!(dest.join("a.txt").exists());
    }

    /// Windows: the clone's checkout stopping at a file another program holds open is
    /// `HeldOpen` with the clone's advice, named while the file is still there (#303).
    #[cfg(windows)]
    #[test]
    fn a_held_file_stops_the_clone_checkout_with_held_open() {
        use std::os::windows::fs::OpenOptionsExt;
        let src = source(false);
        let parent = TempDir::new().unwrap();
        let dest = parent.path().join("clone");
        clone(src.path(), dest.clone(), &mut Phases::default(), &|| false).unwrap();
        let repo = Repository::open(&dest).unwrap();
        std::fs::write(dest.join("a.txt"), "changed\n").unwrap();
        let _editor = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(dest.join("a.txt"))
            .unwrap();
        let mut phases = Phases::default();
        let reporter: RefCell<&mut dyn TransferReporter> = RefCell::new(&mut phases);

        let failure = checkout_clone(&repo, &reporter, &|| false, CasePolicy::Always);

        let Err(CheckoutFailure::Held(held)) = failure else {
            panic!("expected HeldOpen");
        };
        assert_eq!(
            held,
            crate::HeldOpen {
                path: "a.txt".to_string(),
                during: crate::HeldDuring::Clone,
            }
        );
        assert_eq!(
            CloneError::from(held).to_string(),
            "'a.txt' is open in another program. Close it, then try again."
        );
    }

    #[test]
    fn cancel_during_checkout_still_cancels() {
        let src = source(false);
        let parent = TempDir::new().unwrap();
        let dest = parent.path().join("clone");
        let polls = std::cell::Cell::new(0);
        // Allows the pre-start check, then cancels on every later poll.
        let cancel = || {
            polls.set(polls.get() + 1);
            polls.get() > 1
        };
        let error = clone(src.path(), dest.clone(), &mut Phases::default(), &cancel).unwrap_err();
        assert!(matches!(error, CloneError::Cancelled), "{error}");
        assert!(!dest.exists());
    }
}
