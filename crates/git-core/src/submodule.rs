use std::path::{Component, Path, PathBuf};

use git2::{ObjectType, Oid, Repository, Tree};
use thiserror::Error;

use crate::submodule_transport::Requester;
use crate::submodule_update_mode::{Step, UpdateMode};
use crate::worktree_guard::{CasePolicy, GuardSource};

#[cfg(test)]
mod tests {
    use super::resolve_against_backslash_path;

    #[test]
    fn resolves_a_relative_url_against_a_drive_path_with_backslashes() {
        let base = r"C:\Users\me\upstream";
        let resolve = |url| resolve_against_backslash_path(base, url);
        assert_eq!(resolve("../child").as_deref(), Some("C:/Users/me/child"));
        assert_eq!(
            resolve("../child.git").as_deref(),
            Some("C:/Users/me/child.git")
        );
        assert_eq!(
            resolve("./child").as_deref(),
            Some("C:/Users/me/upstream/child")
        );
        assert_eq!(
            resolve("../../libs/core").as_deref(),
            Some("C:/Users/libs/core")
        );
        assert_eq!(resolve("../a/../b").as_deref(), Some("C:/Users/me/a/../b"));
        assert_eq!(resolve(r"..\child").as_deref(), Some("C:/Users/me/child"));
        assert_eq!(resolve("../../../../x"), None);
    }

    #[test]
    fn resolves_against_a_trailing_separator_and_a_unc_path() {
        assert_eq!(
            resolve_against_backslash_path(r"D:\repos\upstream\", "../child").as_deref(),
            Some("D:/repos/child")
        );
        assert_eq!(
            resolve_against_backslash_path(r"\\server\share\repos\upstream", "../child").as_deref(),
            Some("//server/share/repos/child")
        );
        assert_eq!(
            resolve_against_backslash_path(r"\\server\share\upstream", "../../child"),
            None
        );
        assert_eq!(
            resolve_against_backslash_path(r"C:\upstream", "../child").as_deref(),
            Some("C:/child")
        );
        assert_eq!(
            resolve_against_backslash_path(r"C:\upstream", "../../child"),
            None
        );
    }

    #[test]
    fn leaves_every_other_url_to_libgit2() {
        let base = r"C:\Users\me\upstream";
        assert_eq!(
            resolve_against_backslash_path(base, "https://host/x.git"),
            None
        );
        assert_eq!(resolve_against_backslash_path(base, "git@host:x.git"), None);
        assert_eq!(resolve_against_backslash_path(base, "C:/other/x"), None);
        assert_eq!(resolve_against_backslash_path(base, "child"), None);
        assert_eq!(
            resolve_against_backslash_path("C:/Users/me/upstream", "../child"),
            None
        );
        assert_eq!(
            resolve_against_backslash_path("/home/me/upstream", "../child"),
            None
        );
        assert_eq!(
            resolve_against_backslash_path("https://host/org/repo", "../child"),
            None
        );
        assert_eq!(
            resolve_against_backslash_path("git@host:org/repo", "../child"),
            None
        );
        assert_eq!(
            resolve_against_backslash_path(r"relative\upstream", "../child"),
            None
        );
        // A relative path whose third character is a separator, no drive.
        assert_eq!(
            resolve_against_backslash_path(r"my\upstream", "../child"),
            None
        );
        assert_eq!(resolve_against_backslash_path(r"C:", "../child"), None);
    }
}

#[derive(Debug, Error)]
pub enum SubmoduleError {
    #[error("submodule was not found")]
    NotFound,
    #[error("submodule path is invalid")]
    InvalidPath,
    /// git's refusal of a local submodule URL (CVE-2022-39253), see `submodule_transport`.
    #[error(
        "transport 'file' not allowed: {0}. git clones and fetches a submodule from a local path \
         or a file:// URL only when protocol.file.allow is set to always in your git config."
    )]
    FileTransportNotAllowed(String),
    #[error("git operation failed: {0}")]
    Git(git2::Error),
    #[error("{0}")]
    LinkedFolder(#[from] crate::LinkedFolder),
    #[error(transparent)]
    CaseCollision(#[from] crate::CaseCollision),
    /// The target commit holds a case pair the submodule's HEAD doesn't, while the submodule's
    /// `core.ignorecase` is on (#534): its index would keep only one of the two names.
    #[error(transparent)]
    CasePairBroughtIn(#[from] crate::CasePairBroughtIn),
    /// `core.ignorecase` can't be read, so the case-collision check can't run (#225).
    #[error(transparent)]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    /// Windows: a checkout stopped at a file another program holds open (#303).
    #[error(transparent)]
    HeldOpen(#[from] crate::HeldOpen),
    /// A file to check out in the submodule uses an external filter driver (#1063); nothing changed.
    #[error(transparent)]
    ExternalFilter(#[from] crate::ExternalFilter),
    /// The submodule's config (or, for one not cloned yet, the user's) has a conflict style
    /// written without a value, which libgit2's checkout would crash on (#1189); nothing changed.
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
    /// Add submodule: the URL is empty or uses a remote helper (`<transport>::<address>`).
    #[error("Unsupported URL.")]
    InvalidUrl,
    /// Add submodule: the URL holds a password or token, which git would keep in `.gitmodules`.
    #[error("The URL contains a password or token.")]
    CredentialBearingUrl,
    /// Add submodule: the folder is in the index already, or exists and isn't empty.
    #[error("'{0}' already exists. Pick a folder that doesn't exist yet or is empty.")]
    PathTaken(String),
    /// Add submodule: the branch asked for isn't on the remote.
    #[error("Branch '{0}' not found on the remote.")]
    BranchNotFound(String),
    /// Add submodule: the repository has no commit to check out.
    #[error("The repository has no commits yet.")]
    NoCommits,
    /// The submodule's server asked for a credential the caller's provider has none for (#1287).
    #[error("This repository needs a username and token.")]
    MissingCredential,
    /// The SSH agent isn't running or has no key the submodule's server takes (#1287).
    #[error("SSH agent unavailable or has no matching key.")]
    SshAgentFailure,
    /// The operating-system credential store failed while reading the submodule's token (#1287).
    #[error("{}", crate::remote::CREDENTIAL_STORE_FAILURE_ERROR)]
    CredentialStoreFailure,
    /// Sync, Initialize all or Update all: the submodules that failed; the others were done.
    #[error("{0}")]
    Failures(#[source] SubmoduleFailures),
    /// Update: `submodule.<name>.update` runs a command, which Browsitory never runs (#1356).
    #[error("Submodule '{name}' is set to update by running a command (submodule.{name}.update = !{command}). Browsitory doesn't run commands from git settings; update it with git submodule update in a terminal if you trust the command.")]
    UpdateCommand { name: String, command: String },
    /// Update: `submodule.<name>.update` holds a value git doesn't know either.
    #[error("Submodule '{name}' has an update mode git doesn't know: submodule.{name}.update = {value}.")]
    UnknownUpdateMode { name: String, value: String },
    /// Update: with `submodule.<name>.update` = `rebase` or `merge`, the submodule's branch has
    /// commits of its own (or merges a rebase would flatten): more than a fast-forward.
    #[error("Submodule '{name}' is set to update by {mode} (submodule.{name}.update), and its branch has commits of its own. Browsitory doesn't {mode} it; do that in the submodule itself, or update it with git submodule update.")]
    UpdateNeedsBranchWork { name: String, mode: &'static str },
}

/// A credential provider's failure (#1287) by its kind; any other error is libgit2's.
impl From<git2::Error> for SubmoduleError {
    fn from(error: git2::Error) -> Self {
        match error.message() {
            crate::remote::MISSING_CREDENTIAL_ERROR => Self::MissingCredential,
            crate::remote::SSH_AGENT_FAILURE_ERROR => Self::SshAgentFailure,
            crate::remote::CREDENTIAL_STORE_FAILURE_ERROR => Self::CredentialStoreFailure,
            _ => Self::Git(error),
        }
    }
}

/// `submodule.recurse` is on and a submodule a switch or checkout would move has local changes in
/// the way: staged ones, or changed files the move would overwrite (#1403). Nothing changed.
#[derive(Debug, Error)]
#[error("Submodule '{path}' has local changes that moving it to the recorded commit would overwrite (submodule.recurse is on). Commit or stash them in the submodule first; nothing was changed.")]
pub struct SubmoduleChanges {
    /// From the top superproject's work tree, nested ones included.
    pub path: String,
}

/// `submodule.recurse` is on and the branch's own commits (those the upstream lacks) record a
/// submodule change: a pull's rebase is refused before anything changes, as `git pull --rebase`
/// refuses it (#1411).
#[derive(Debug, Error)]
#[error("Can't pull with rebase: your commits record submodule changes and submodule.recurse is on, so git refuses this rebase too (\"cannot rebase with locally recorded submodule modifications\"). Nothing changed. Pull with merge instead.")]
pub struct SubmoduleCommitsToRebase;

/// `submodule.recurse` is on: the switch, checkout, reset or pull is done, but not every
/// submodule could be moved to its recorded commit (#1403).
#[derive(Debug, Error)]
#[error("Done, but submodule.recurse couldn't move every submodule to its recorded commit. {0}")]
pub struct SubmodulesNotUpdated(#[source] pub SubmoduleError);

/// The submodules Sync, Initialize all or Update all couldn't do, each with its error. The first
/// one is the error's source, so its kind (a file held open, say) reaches the caller.
#[derive(Debug)]
pub struct SubmoduleFailures {
    pub failures: Vec<SubmoduleFailure>,
}

#[derive(Debug)]
pub struct SubmoduleFailure {
    /// From the top superproject's work tree, nested ones included (`deps/child/deps/inner`).
    pub path: String,
    pub error: SubmoduleError,
}

impl std::fmt::Display for SubmoduleFailures {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list = self
            .failures
            .iter()
            .map(|failure| format!("{}: {}", failure.path, failure.error))
            .collect::<Vec<_>>()
            .join("; ");
        match self.failures.len() {
            1 => write!(formatter, "Submodule {list}"),
            count => write!(formatter, "{count} submodules failed. {list}"),
        }
    }
}

impl std::error::Error for SubmoduleFailures {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.failures
            .first()
            .map(|failure| &failure.error as &(dyn std::error::Error + 'static))
    }
}

/// What Add submodule clones and where (`git submodule add [-b <branch>] <url> <path>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddSubmoduleOptions {
    pub url: String,
    /// The folder, relative to the work tree's root, `/`-separated.
    pub path: String,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmoduleInfo {
    pub path: String,
    pub url: Option<String>,
    pub gitlink_id: Option<String>,
    pub initialized: bool,
    pub head_id: Option<String>,
    /// The submodule's own work tree, where a tab opens it (#445): the superproject's work tree
    /// (a linked worktree's own folder, when listed from there) joined with `path`. `None`
    /// until it is checked out: an empty or missing folder would open as the superproject.
    pub workdir: Option<String>,
}

pub fn list_submodules(repo: &Repository) -> Result<Vec<SubmoduleInfo>, SubmoduleError> {
    let config = repo.config()?;
    load_submodules(repo)?
        .into_iter()
        .map(|submodule| {
            let name = submodule.name()?;
            Ok(SubmoduleInfo {
                path: submodule.path().to_string_lossy().into_owned(),
                url: submodule.url()?.map(str::to_string),
                gitlink_id: submodule.head_id().map(|id| id.to_string()),
                initialized: config.get_string(&format!("submodule.{name}.url")).is_ok(),
                head_id: submodule.workdir_id().map(|id| id.to_string()),
                workdir: checked_out_workdir(repo, submodule.path()),
            })
        })
        .collect()
}

/// The submodule's folder when a repository opens there without searching upward, so the tab
/// shows the submodule and never the superproject around it. libgit2's work tree ends in `/`
/// (on Windows too), so joining the `/`-separated submodule path keeps one separator style.
fn checked_out_workdir(repo: &Repository, path: &Path) -> Option<String> {
    let folder = repo.workdir()?.join(path);
    Repository::open(&folder).ok()?;
    Some(folder.to_string_lossy().into_owned())
}

/// `credentials_for` is called once, with the URL the clone fetches from (a relative URL
/// resolved against the superproject's remote), for the provider that authenticates it.
pub fn add_submodule<'c>(
    repo: &Repository,
    opts: &AddSubmoduleOptions,
    credentials_for: &mut dyn FnMut(&str) -> crate::remote::BoxedCredentialProvider<'c>,
) -> Result<(), SubmoduleError> {
    add_submodule_with(repo, opts, credentials_for, CasePolicy::FromRepo)
}

/// [`add_submodule`] with the case-collision policy as a parameter (tests force it on Linux).
///
/// As `git submodule add`: `.gitmodules` gets the entry, the config the (resolved) URL and
/// `active`, `.git/modules/<path>` the clone, and the index `.gitmodules` and the gitlink. The
/// clone is checked like a fresh submodule's update (case collisions, links where its tree has
/// folders) before anything is checked out. A refused or failed add puts the superproject back
/// as it was: `.gitmodules`, config, index, the folder (an empty one it was given stays) and
/// `.git/modules`.
pub(crate) fn add_submodule_with<'c>(
    repo: &Repository,
    opts: &AddSubmoduleOptions,
    credentials_for: &mut dyn FnMut(&str) -> crate::remote::BoxedCredentialProvider<'c>,
    policy: CasePolicy,
) -> Result<(), SubmoduleError> {
    let url = opts.url.trim();
    crate::clone::validate_clone_url(url).map_err(|error| match error {
        crate::clone::CloneError::CredentialBearingUrl => SubmoduleError::CredentialBearingUrl,
        _ => SubmoduleError::InvalidUrl,
    })?;
    // A relative URL is checked once libgit2 has resolved it, below.
    if !is_relative_url(url) {
        refuse_file_transport(&git2::Config::open_default()?, url, Requester::Submodule)?;
    }
    let path = new_submodule_path(&opts.path)?;
    let branch = opts
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|branch| !branch.is_empty());
    let workdir = repo
        .workdir()
        .ok_or_else(|| git2::Error::from_str("a bare repository has no work tree"))?;
    crate::worktree_guard::refuse_linked_path(workdir, Path::new(&path))?;
    refuse_taken_path(repo, workdir, &path)?;
    let modules = repo.commondir().join("modules").join(&path);
    if std::fs::symlink_metadata(&modules).is_ok() {
        return Err(git2::Error::from_str(&format!(
            "A git folder for '{path}' is in .git/modules already, from an earlier submodule there."
        ))
        .into());
    }
    // The clone's repository has only the user's and the system's config yet (#1189).
    crate::valueless_setting::refuse_for_new_checkout::<SubmoduleError>()?;

    let rollback = AddRollback::capture(workdir, &path, modules)?;
    let result = clone_new_submodule(repo, url, &path, branch, credentials_for, policy);
    if result.is_err() {
        rollback.restore(repo);
    }
    result
}

/// `path` as `/`-separated plain names, or `InvalidPath`: empty, absolute, `.`/`..`, or a
/// `.git` folder (in any case, as on a case-insensitive drive).
fn new_submodule_path(path: &str) -> Result<String, SubmoduleError> {
    let path = path.trim();
    validate_path(path)?;
    let names = Path::new(path)
        .components()
        .map(|component| component.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()
        .ok_or(SubmoduleError::InvalidPath)?;
    if names.iter().any(|name| name.eq_ignore_ascii_case(".git")) {
        return Err(SubmoduleError::InvalidPath);
    }
    Ok(names.join("/"))
}

/// Refuses a folder the index has an entry at, beneath or above (a file or submodule there),
/// and one that exists and isn't an empty folder (git would take an existing repository there
/// as the submodule; Add submodule only clones).
fn refuse_taken_path(repo: &Repository, workdir: &Path, path: &str) -> Result<(), SubmoduleError> {
    let below = format!("{path}/");
    for entry in repo.index()?.iter() {
        let entry_path = String::from_utf8_lossy(&entry.path);
        if entry_path == path || entry_path.starts_with(&below) {
            return Err(SubmoduleError::PathTaken(path.to_string()));
        }
        if path.starts_with(&format!("{entry_path}/")) {
            return Err(SubmoduleError::PathTaken(entry_path.into_owned()));
        }
    }
    let mut current = PathBuf::new();
    for name in path.split('/') {
        current.push(name);
        let taken = || SubmoduleError::PathTaken(current.to_string_lossy().replace('\\', "/"));
        match std::fs::symlink_metadata(workdir.join(&current)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(git2::Error::from_str(&error.to_string()).into()),
            Ok(meta) if !meta.is_dir() => return Err(taken()),
            Ok(_) => {}
        }
    }
    let mut entries = std::fs::read_dir(workdir.join(path))
        .map_err(|error| git2::Error::from_str(&error.to_string()))?;
    match entries.next() {
        None => Ok(()),
        Some(_) => Err(SubmoduleError::PathTaken(path.to_string())),
    }
}

/// What a failed add puts back.
struct AddRollback {
    gitmodules_path: PathBuf,
    gitmodules: Option<Vec<u8>>,
    /// The first folder of the path that didn't exist: removed with everything in it.
    created: Option<PathBuf>,
    /// The path itself, when it was an empty folder: emptied again.
    emptied: Option<PathBuf>,
    modules: PathBuf,
    path: String,
}

impl AddRollback {
    fn capture(workdir: &Path, path: &str, modules: PathBuf) -> Result<Self, SubmoduleError> {
        let gitmodules_path = workdir.join(".gitmodules");
        let gitmodules = match std::fs::read(&gitmodules_path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(git2::Error::from_str(&error.to_string()).into()),
        };
        let mut created = None;
        let mut current = workdir.to_path_buf();
        for name in path.split('/') {
            current.push(name);
            if !current.exists() {
                created = Some(current.clone());
                break;
            }
        }
        let emptied = created.is_none().then(|| workdir.join(path));
        Ok(Self {
            gitmodules_path,
            gitmodules,
            created,
            emptied,
            modules,
            path: path.to_string(),
        })
    }

    /// Best effort: each part is put back even when another one fails.
    fn restore(self, repo: &Repository) {
        if let Some(created) = &self.created {
            let _ = std::fs::remove_dir_all(created);
        }
        if let Some(emptied) = &self.emptied {
            let _ = std::fs::remove_dir_all(emptied);
            let _ = std::fs::create_dir(emptied);
        }
        let _ = match &self.gitmodules {
            Some(bytes) => std::fs::write(&self.gitmodules_path, bytes),
            None => std::fs::remove_file(&self.gitmodules_path),
        };
        let _ = std::fs::remove_dir_all(&self.modules);
        // `.git/modules` and the folders the clone made in it, now empty.
        let mut folder = self.modules.parent();
        while let Some(dir) = folder.filter(|dir| *dir != repo.commondir()) {
            if std::fs::remove_dir(dir).is_err() {
                break;
            }
            folder = dir.parent();
        }
        if let Ok(mut config) = repo.config() {
            for key in ["url", "active"] {
                let _ = config.remove(&format!("submodule.{}.{key}", self.path));
            }
        }
        // `add_finalize` adds `.gitmodules` to the repository's index in memory before its one
        // write, the last step; when that write fails, the file on disk is unchanged, but a
        // later write of the same index would stage `.gitmodules` too.
        if let Ok(mut index) = repo.index() {
            let _ = index.read(true);
        }
    }
}

/// libgit2's add setup, a clone without checkout, the checks, then the checkout (of `branch`
/// when given) and the entries git writes.
fn clone_new_submodule<'c>(
    repo: &Repository,
    url: &str,
    path: &str,
    branch: Option<&str>,
    credentials_for: &mut dyn FnMut(&str) -> crate::remote::BoxedCredentialProvider<'c>,
    policy: CasePolicy,
) -> Result<(), SubmoduleError> {
    // libgit2 can't resolve against a remote written with backslashes (#1290): it gets the
    // resolved URL then, and `.gitmodules` the relative one below, as git keeps it.
    let resolved_here = resolve_here(repo, url);
    let mut submodule = repo.submodule(
        resolved_here.as_deref().unwrap_or(url),
        Path::new(path),
        true,
    )?;
    let name = submodule.name()?.to_string();
    // What libgit2 clones from: a relative URL resolved against the superproject's remote.
    let resolved = repo
        .config()?
        .get_string(&format!("submodule.{name}.url"))?;
    let user_config = git2::Config::open_default()?;
    refuse_file_transport(&user_config, &resolved, Requester::Submodule)?;

    let mut credentials = credentials_for(&resolved);
    // No checkout yet: the tree is checked first (#156, #114).
    let mut no_checkout = git2::build::CheckoutBuilder::new();
    no_checkout.dry_run();
    let mut options = git2::SubmoduleUpdateOptions::new();
    crate::network::refuse_plain_http_through_proxy(&user_config, Some("origin"), &resolved)?;
    options.fetch(fetch_options(
        &user_config,
        &resolved,
        Some(&mut *credentials),
    )?);
    options.checkout(no_checkout);
    let sub = submodule.clone(Some(&mut options))?;

    if let Some(branch) = branch {
        switch_to_remote_branch(&sub, branch)?;
    }
    let tree = match sub.head() {
        Ok(head) => head.peel_to_tree()?,
        Err(error) if matches!(error.code(), git2::ErrorCode::UnbornBranch) => {
            return Err(SubmoduleError::NoCommits)
        }
        Err(error) => return Err(error.into()),
    };
    check_submodule_tree(&sub, &tree, None, policy)?;
    // The work tree holds only the `.git` file: nothing of the user's to keep.
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.force();
    let filters = crate::hardlink::on_checkout(&sub, &mut checkout);
    sub.checkout_head(Some(&mut checkout))
        .map_err(crate::worktree_guard::held_open::<SubmoduleError>(
            repo.workdir(),
            crate::HeldDuring::SubmoduleUpdate,
        ))?;
    filters.check()?;

    if branch.is_some() || resolved_here.is_some() {
        let workdir = repo
            .workdir()
            .ok_or_else(|| git2::Error::from_str("a bare repository has no work tree"))?;
        let mut gitmodules = git2::Config::open(&workdir.join(".gitmodules"))?;
        if let Some(branch) = branch {
            gitmodules.set_str(&format!("submodule.{name}.branch"), branch)?;
        }
        if resolved_here.is_some() {
            gitmodules.set_str(&format!("submodule.{name}.url"), url)?;
        }
    }
    repo.config()?
        .set_bool(&format!("submodule.{name}.active"), true)?;
    submodule.add_finalize()?;
    Ok(())
}

/// Checks out `branch` from `origin` as git's `-b` does: a local branch of that name tracking
/// `origin/<branch>`, HEAD on it.
fn switch_to_remote_branch(sub: &Repository, branch: &str) -> Result<(), SubmoduleError> {
    let target = match sub.refname_to_id(&format!("refs/remotes/origin/{branch}")) {
        Ok(id) => id,
        Err(error) if error.code() == git2::ErrorCode::NotFound => {
            return Err(SubmoduleError::BranchNotFound(branch.to_string()))
        }
        Err(error) if error.code() == git2::ErrorCode::InvalidSpec => {
            return Err(SubmoduleError::BranchNotFound(branch.to_string()))
        }
        Err(error) => return Err(error.into()),
    };
    if sub.find_branch(branch, git2::BranchType::Local).is_err() {
        let commit = sub.find_commit(target)?;
        let mut local = sub.branch(branch, &commit, false)?;
        local.set_upstream(Some(&format!("origin/{branch}")))?;
    }
    sub.set_head(&format!("refs/heads/{branch}"))?;
    Ok(())
}

/// As `git submodule sync [--recursive]`: copies each initialized submodule's URL from
/// `.gitmodules` into the config, and into the remote of the checked-out ones. A submodule that
/// fails (a link in its path) is reported; the others are still synced.
pub fn sync_submodules(repo: &Repository, recursive: bool) -> Result<(), SubmoduleError> {
    let mut failures = Vec::new();
    sync_in(repo, "", recursive, &mut failures)?;
    failed(failures)
}

fn sync_in(
    repo: &Repository,
    prefix: &str,
    recursive: bool,
    failures: &mut Vec<SubmoduleFailure>,
) -> Result<(), SubmoduleError> {
    for mut submodule in load_submodules(repo)? {
        let path = nested_path(prefix, &submodule);
        let result = sync_one(repo, &mut submodule).and_then(|()| match recursive {
            true => match open_checked_out(repo, &submodule)? {
                Some(nested) => sync_in(&nested, &path, true, failures),
                None => Ok(()),
            },
            false => Ok(()),
        });
        if let Err(error) = result {
            failures.push(SubmoduleFailure { path, error });
        }
    }
    Ok(())
}

fn sync_one(repo: &Repository, submodule: &mut git2::Submodule<'_>) -> Result<(), SubmoduleError> {
    let name = submodule.name()?.to_string();
    // git syncs only the initialized ones.
    if repo
        .config()?
        .get_string(&format!("submodule.{name}.url"))
        .is_err()
    {
        return Ok(());
    }
    // libgit2 writes the checked-out submodule's config, through a link standing in its path.
    if let Some(workdir) = repo.workdir() {
        crate::worktree_guard::refuse_linked_path(workdir, submodule.path())?;
    }
    submodule.sync()?;
    // libgit2 wrote its broken resolution against a backslash remote (#1304): overwrite it.
    if let Some(resolved) = submodule.url()?.and_then(|url| resolve_here(repo, url)) {
        repo.config()?
            .set_str(&format!("submodule.{name}.url"), &resolved)?;
        if let Some(sub) = open_checked_out(repo, submodule)? {
            let remote = head_remote(&sub).unwrap_or_else(|| "origin".to_string());
            sub.config()?
                .set_str(&format!("remote.{remote}.url"), &resolved)?;
        }
    }
    Ok(())
}

/// The remote whose URL libgit2's sync writes in a checked-out submodule: that of HEAD's
/// branch, `None` for `origin`.
fn head_remote(sub: &Repository) -> Option<String> {
    let head = sub.head().ok().filter(|head| head.is_branch())?;
    let branch = head.shorthand().ok()?;
    sub.config()
        .ok()?
        .get_string(&format!("branch.{branch}.remote"))
        .ok()
}

/// As `git submodule init` for one submodule: a URL already in the config is kept.
fn init_one(repo: &Repository, submodule: &mut git2::Submodule<'_>) -> Result<(), SubmoduleError> {
    let key = format!("submodule.{}.url", submodule.name()?);
    let configured = repo.config()?.get_string(&key).is_ok();
    submodule.init(false)?;
    // libgit2 can't resolve against a backslash remote (#1304).
    if !configured {
        if let Some(resolved) = submodule.url()?.and_then(|url| resolve_here(repo, url)) {
            repo.config()?.set_str(&key, &resolved)?;
        }
    }
    Ok(())
}

/// As `git submodule init`, and with `recursive` the same in each checked-out submodule. A
/// URL already in the config is kept.
pub fn init_all_submodules(repo: &Repository, recursive: bool) -> Result<(), SubmoduleError> {
    let mut failures = Vec::new();
    init_in(repo, "", recursive, &mut failures)?;
    failed(failures)
}

fn init_in(
    repo: &Repository,
    prefix: &str,
    recursive: bool,
    failures: &mut Vec<SubmoduleFailure>,
) -> Result<(), SubmoduleError> {
    for mut submodule in load_submodules(repo)? {
        let path = nested_path(prefix, &submodule);
        let result = init_one(repo, &mut submodule).and_then(|()| match recursive {
            true => match open_checked_out(repo, &submodule)? {
                Some(nested) => init_in(&nested, &path, true, failures),
                None => Ok(()),
            },
            false => Ok(()),
        });
        if let Err(error) = result {
            failures.push(SubmoduleFailure { path, error });
        }
    }
    Ok(())
}

/// As `git submodule update [--recursive]`: each initialized submodule, through
/// [`update_submodule`] and its guards; the others are left alone.
pub fn update_all_submodules(repo: &Repository, recursive: bool) -> Result<(), SubmoduleError> {
    update_all_submodules_with(repo, recursive, CasePolicy::FromRepo, None)
}

/// [`update_all_submodules`], its fetches authenticated by `credentials` (#1287).
pub fn update_all_submodules_with_credentials(
    repo: &Repository,
    recursive: bool,
    credentials: &mut dyn crate::remote::CredentialProvider,
) -> Result<(), SubmoduleError> {
    update_all_submodules_with(repo, recursive, CasePolicy::FromRepo, Some(credentials))
}

fn update_all_submodules_with(
    repo: &Repository,
    recursive: bool,
    policy: CasePolicy,
    mut credentials: Credentials<'_>,
) -> Result<(), SubmoduleError> {
    let mut failures = Vec::new();
    for submodule in list_submodules(repo)? {
        if !submodule.initialized {
            continue;
        }
        let credentials = reborrow(&mut credentials);
        if let Err(error) =
            update_submodule_with(repo, &submodule.path, recursive, policy, credentials)
        {
            failures.push(SubmoduleFailure {
                path: submodule.path,
                error,
            });
        }
    }
    failed(failures)
}

fn failed(failures: Vec<SubmoduleFailure>) -> Result<(), SubmoduleError> {
    match failures.is_empty() {
        true => Ok(()),
        false => Err(SubmoduleError::Failures(SubmoduleFailures { failures })),
    }
}

fn nested_path(prefix: &str, submodule: &git2::Submodule<'_>) -> String {
    let path = submodule.path().to_string_lossy().replace('\\', "/");
    match prefix {
        "" => path,
        prefix => format!("{prefix}/{path}"),
    }
}

/// The checked-out submodule's repository, `None` when it isn't checked out. Refused when a
/// link stands in its path: what it opens would lie outside the superproject.
fn open_checked_out(
    repo: &Repository,
    submodule: &git2::Submodule<'_>,
) -> Result<Option<Repository>, SubmoduleError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(None);
    };
    crate::worktree_guard::refuse_linked_path(workdir, submodule.path())?;
    Ok(checked_out_workdir(repo, submodule.path())
        .map(Repository::open)
        .transpose()?)
}

pub fn init_submodule(repo: &Repository, path: &str) -> Result<(), SubmoduleError> {
    init_one(repo, &mut find_submodule(repo, path)?)
}

pub fn update_submodule(
    repo: &Repository,
    path: &str,
    recursive: bool,
) -> Result<(), SubmoduleError> {
    update_submodule_with(repo, path, recursive, CasePolicy::FromRepo, None)
}

/// [`update_submodule`], its fetches authenticated by `credentials` (#1287).
pub fn update_submodule_with_credentials(
    repo: &Repository,
    path: &str,
    recursive: bool,
    credentials: &mut dyn crate::remote::CredentialProvider,
) -> Result<(), SubmoduleError> {
    update_submodule_with(
        repo,
        path,
        recursive,
        CasePolicy::FromRepo,
        Some(credentials),
    )
}

/// The provider a submodule's fetches ask; `None` leaves libgit2 without a credential
/// callback (a server that asks fails).
type Credentials<'a> = Option<&'a mut dyn crate::remote::CredentialProvider>;

/// Fetch options whose credential callback asks `credentials`, with the proxy and TLS settings
/// of `config` (#1294) and the extra headers it sets for `url` (#1405): the submodule's own, or,
/// for a clone, the user's (`git clone` reads no superproject's settings either).
fn fetch_options<'a>(
    config: &git2::Config,
    url: &str,
    credentials: Credentials<'a>,
) -> Result<git2::FetchOptions<'a>, git2::Error> {
    let tls = crate::network::TlsSettings::prepare(config)?;
    let mut callbacks = git2::RemoteCallbacks::new();
    match credentials {
        Some(credentials) if credentials.asks_helpers() => {
            callbacks.credentials(move |url, username, allowed| {
                credentials.credential(url, username, allowed)
            });
        }
        Some(credentials) => {
            // Its `Drop` tells the helpers about a credential the server took (#1464).
            let mut helped =
                crate::credential_helper::WithHelpers::new(credentials, config, &never_cancelled);
            callbacks.credentials(move |url, username, allowed| {
                crate::remote::CredentialProvider::credential(&mut helped, url, username, allowed)
            });
        }
        None => {}
    }
    tls.check_certificates(url, &mut callbacks);
    let headers = crate::network::extra_headers(config, url);
    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    let mut fetch = git2::FetchOptions::new();
    fetch
        .remote_callbacks(callbacks)
        .proxy_options(crate::network::proxy_options(config, Some("origin"), url))
        .custom_headers(&header_refs);
    Ok(fetch)
}

fn never_cancelled() -> bool {
    false
}

/// `credentials` for one call, kept for the next.
fn reborrow<'s>(credentials: &'s mut Credentials<'_>) -> Credentials<'s> {
    match credentials {
        Some(credentials) => Some(&mut **credentials),
        None => None,
    }
}

/// Checks out the submodule at `path` at the commit the superproject's index records, detached,
/// whatever `submodule.<name>.update` says (git's `--checkout`), with Update's guards. For
/// `submodule.recurse` (#1403); a fresh, initialized one is cloned first.
pub(crate) fn check_out_recorded(repo: &Repository, path: &str) -> Result<(), SubmoduleError> {
    update_recorded(repo, path, UpdateMode::Checkout)
}

/// [`check_out_recorded`] with `mode` (`Checkout` or `Rebase`) in place of the submodule's own
/// `update` setting, as git's `--checkout` and `--rebase` (#1411).
pub(crate) fn update_recorded(
    repo: &Repository,
    path: &str,
    mode: UpdateMode,
) -> Result<(), SubmoduleError> {
    let mut submodule = find_submodule(repo, path)?;
    if let Some(workdir) = repo.workdir() {
        crate::worktree_guard::refuse_linked_path(workdir, submodule.path())?;
    }
    // git's pull fetches in a checked-out submodule as the user's own fetch.
    guarded_update(
        repo,
        &mut submodule,
        mode,
        CasePolicy::FromRepo,
        None,
        Requester::User,
    )
}

/// The paths of `repo`'s initialized submodules (a URL in its config), in listing order.
pub(crate) fn initialized_paths(repo: &Repository) -> Result<Vec<String>, SubmoduleError> {
    Ok(list_submodules(repo)?
        .into_iter()
        .filter(|submodule| submodule.initialized)
        .map(|submodule| submodule.path)
        .collect())
}

/// [`update_submodule`] with the case-collision policy as a parameter (tests force it on Linux).
pub(crate) fn update_submodule_with(
    repo: &Repository,
    path: &str,
    recursive: bool,
    policy: CasePolicy,
    mut credentials: Credentials<'_>,
) -> Result<(), SubmoduleError> {
    let mut submodule = find_submodule(repo, path)?;
    let mode = crate::submodule_update_mode::update_mode(repo, submodule.name()?)?;
    if mode == UpdateMode::None {
        return Ok(());
    }

    // libgit2 clones into the submodule's path as it finds it, following a symlink that stands
    // there or above it out of the repository.
    if let Some(workdir) = repo.workdir() {
        crate::worktree_guard::refuse_linked_path(workdir, submodule.path())?;
    }

    if recursive {
        ensure_recursive_update_is_safe(repo, &submodule, reborrow(&mut credentials))?;
    }

    guarded_update(
        repo,
        &mut submodule,
        mode,
        policy,
        reborrow(&mut credentials),
        Requester::Submodule,
    )?;

    if recursive {
        update_nested_submodules(&submodule.open()?, policy, credentials)?;
    }

    Ok(())
}

/// `submodule.update`, but the commit's tree is checked for case collisions (#156) and for links
/// standing where it has folders (#114) before anything is written in the submodule's work tree.
///
/// A checked-out submodule is checked against its target commit, then updated by libgit2 as
/// before. A fresh one is cloned without a checkout (libgit2 sets its HEAD to the target), then
/// checked, then checked out (`checkout_head`, safe, recreating the missing files). A refused fresh
/// submodule stays cloned with an empty work tree.
///
/// As in git, a checked-out submodule whose HEAD is the target is left alone, and with `mode`
/// `rebase` or `merge` its branch is fast-forwarded (or refused, see `submodule_update_mode`).
///
/// A local URL is cloned, and fetched from in a checked-out submodule for `requester`, only as
/// git allows it (see `submodule_transport`).
fn guarded_update(
    repo: &Repository,
    submodule: &mut git2::Submodule<'_>,
    mode: UpdateMode,
    policy: CasePolicy,
    mut credentials: Credentials<'_>,
    requester: Requester,
) -> Result<(), SubmoduleError> {
    let name = submodule.name()?.to_string();
    // A file another program holds open: say so, not libgit2's raw error (#303). Named from the
    // superproject's work tree (`sub/f.txt`), which the submodule's lies in.
    let held = || {
        crate::worktree_guard::held_open::<SubmoduleError>(
            repo.workdir(),
            crate::HeldDuring::SubmoduleUpdate,
        )
    };
    let status = repo.submodule_status(&name, git2::SubmoduleIgnore::None)?;
    // libgit2 clones only into an empty folder; anything else it opens as a checked-out
    // submodule (and fails as it would, when that isn't one).
    if !status.contains(git2::SubmoduleStatus::WD_UNINITIALIZED) {
        let sub = submodule.open()?;
        // The checkouts below read the submodule's own config, which the superproject's
        // refusal doesn't (#1189).
        crate::valueless_setting::refuse_for_checkout::<SubmoduleError>(&sub)?;
        let target = submodule
            .index_id()
            .ok_or_else(|| git2::Error::from_str("could not get ID of submodule in index"))?;
        if sub.find_commit(target).is_err() {
            // libgit2 would fetch it from the submodule's default remote too.
            download_target_from_origin(&sub, target, reborrow(&mut credentials), requester)?;
        }
        let commit = sub.find_commit(target)?;
        let tree = commit.tree()?;
        // An empty work tree (a clone whose checkout was refused) has nothing checked out, even
        // though its HEAD may already be the target.
        let empty = workdir_is_empty(&sub);
        if !empty && sub.head().ok().and_then(|head| head.target()) == Some(target) {
            return Ok(());
        }
        let head = match empty {
            true => None,
            false => sub.head().and_then(|head| head.peel_to_tree()).ok(),
        };
        let step = match mode {
            UpdateMode::Rebase | UpdateMode::Merge if !empty => Some(
                crate::submodule_update_mode::step(&sub, &name, mode, target)?,
            ),
            _ => None,
        };
        if step == Some(Step::Nothing) {
            return Ok(());
        }
        check_submodule_tree(&sub, &tree, head.as_ref(), policy)?;
        // The checkouts below would drop them (#1548). An empty work tree has nothing staged:
        // its index lists what was never checked out.
        let staged = crate::staged_changes::StagedChanges::over(&sub, &tree)?;
        if !empty {
            staged.refuse_replacing()?;
        }
        // Each checkout below comes before HEAD (or the branch) moves (#1544).
        let branch = match sub.head() {
            Ok(head) if step == Some(Step::FastForward) => head.name().ok().map(str::to_string),
            _ => None,
        };
        crate::before_checkout::check_unlocked(&sub, branch.as_deref().unwrap_or("HEAD"))?;
        let mut room = staged.make_room(&sub)?;
        let submodules = staged.submodules();
        let mut in_tree = git2::Index::new()?;
        in_tree.read_tree(&tree)?;
        if step == Some(Step::FastForward) {
            // libgit2's default (safe) checkout, then the branch moves, as git's fast-forward.
            let mut checkout = git2::build::CheckoutBuilder::new();
            let filters = crate::hardlink::on_checkout(&sub, &mut checkout);
            submodules.limit(&sub, &[&in_tree], &mut checkout)?;
            sub.checkout_tree(commit.as_object(), Some(&mut checkout))
                .map_err(held())?;
            filters.check()?;
            crate::submodule_update_mode::move_head(&sub, target, mode)?;
        } else if empty {
            // A clone whose checkout was refused (or never ran): its index already lists every
            // file, so libgit2's safe checkout would take the missing files for deletions.
            let mut checkout = git2::build::CheckoutBuilder::new();
            checkout.safe().recreate_missing(true);
            let filters = crate::hardlink::on_checkout(&sub, &mut checkout);
            submodules.limit(&sub, &[&in_tree], &mut checkout)?;
            sub.checkout_tree(commit.as_object(), Some(&mut checkout))
                .map_err(held())?;
            filters.check()?;
            sub.set_head_detached(target)?;
        } else {
            // libgit2's default (safe) checkout, with a file with other hard links given a name
            // of its own before it is written (#420).
            let mut checkout = git2::build::CheckoutBuilder::new();
            let filters = crate::hardlink::on_checkout(&sub, &mut checkout);
            submodules.limit(&sub, &[&in_tree], &mut checkout)?;
            let mut options = git2::SubmoduleUpdateOptions::new();
            options.checkout(checkout);
            let mut origin_url = String::new();
            if let Ok(origin) = sub.find_remote("origin") {
                if let Ok(url) = origin.url() {
                    crate::network::refuse_plain_http_through_proxy(
                        &sub.config()?,
                        Some("origin"),
                        url,
                    )?;
                    origin_url = url.to_string();
                }
            }
            options.fetch(fetch_options(
                &crate::remote_url_includes::config(&sub)?,
                &origin_url,
                credentials,
            )?);
            submodule
                .update(false, Some(&mut options))
                .map_err(held())?;
            filters.check()?;
        }
        // libgit2 wrote the index through a handle of its own.
        sub.index()?.read(true)?;
        submodules.finish(&sub, &mut room)?;
        room.keep();
        return Ok(());
    }
    // The clone's repository has only the user's and the system's config yet (#1189).
    crate::valueless_setting::refuse_for_new_checkout::<SubmoduleError>()?;
    let mut no_checkout = git2::build::CheckoutBuilder::new();
    no_checkout.dry_run();
    let mut options = git2::SubmoduleUpdateOptions::new();
    options.checkout(no_checkout);
    let user_config = git2::Config::open_default()?;
    // libgit2 clones from the URL `init` wrote into the config.
    if let Ok(configured) = repo.config()?.get_string(&format!("submodule.{name}.url")) {
        refuse_file_transport(&user_config, &configured, Requester::Submodule)?;
    }
    let url = submodule
        .url()
        .ok()
        .flatten()
        .unwrap_or_default()
        .to_string();
    crate::network::refuse_plain_http_through_proxy(&user_config, Some("origin"), &url)?;
    options.fetch(fetch_options(&user_config, &url, credentials)?);
    submodule.update(false, Some(&mut options))?;
    let sub = submodule.open()?;
    let tree = sub.head()?.peel_to_tree()?;
    // A fresh clone has no tree of its own yet: HEAD already is the target.
    check_submodule_tree(&sub, &tree, None, policy)?;
    // The no-checkout pass already wrote HEAD's entries into the index, so the missing files
    // must be recreated explicitly.
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.safe().recreate_missing(true);
    let filters = crate::hardlink::on_checkout(&sub, &mut checkout);
    sub.checkout_head(Some(&mut checkout)).map_err(held())?;
    filters.check()?;
    Ok(())
}

/// True when the submodule's work tree holds nothing but its `.git`.
fn workdir_is_empty(sub: &Repository) -> bool {
    sub.workdir()
        .and_then(|workdir| std::fs::read_dir(workdir).ok())
        .is_some_and(|entries| entries.flatten().all(|entry| entry.file_name() == ".git"))
}

/// Refuses `tree`, the commit the submodule `sub` is about to check out, when it holds a case
/// collision (#156), a case pair `head` (the submodule's checked-out tree, `None` for a fresh
/// clone) doesn't while the submodule's `core.ignorecase` is on (#534), or a folder where `sub`
/// has a link (#114).
fn check_submodule_tree(
    sub: &Repository,
    tree: &Tree<'_>,
    head: Option<&Tree<'_>>,
    policy: CasePolicy,
) -> Result<(), SubmoduleError> {
    crate::worktree_guard::refuse_case_pair_brought_in::<SubmoduleError>(
        sub,
        &GuardSource::Tree(tree),
        head,
    )?;
    if policy.applies(sub)? {
        const ALL: Option<&[&str]> = None;
        if let Some(collision) =
            crate::worktree_guard::find_case_collision(&GuardSource::Tree(tree), ALL)?
        {
            return Err(collision.into());
        }
    }
    crate::worktree_guard::refuse_linked_folders::<SubmoduleError>(
        sub,
        &[crate::worktree_guard::Incoming::Checkout(tree)],
    )
}

fn find_submodule<'repo>(
    repo: &'repo Repository,
    path: &str,
) -> Result<git2::Submodule<'repo>, SubmoduleError> {
    validate_path(path)?;
    load_submodules(repo)?
        .into_iter()
        .find(|submodule| submodule.path().to_str() == Some(path))
        .ok_or(SubmoduleError::NotFound)
}

fn update_nested_submodules(
    repo: &Repository,
    policy: CasePolicy,
    mut credentials: Credentials<'_>,
) -> Result<(), SubmoduleError> {
    for mut submodule in load_submodules(repo)? {
        let mode = crate::submodule_update_mode::update_mode(repo, submodule.name()?)?;
        if mode == UpdateMode::None {
            continue;
        }
        if let Some(workdir) = repo.workdir() {
            crate::worktree_guard::refuse_linked_path(workdir, submodule.path())?;
        }
        guarded_update(
            repo,
            &mut submodule,
            mode,
            policy,
            reborrow(&mut credentials),
            Requester::Submodule,
        )?;
        update_nested_submodules(&submodule.open()?, policy, reborrow(&mut credentials))?;
    }
    Ok(())
}

fn ensure_recursive_update_is_safe(
    repo: &Repository,
    submodule: &git2::Submodule<'_>,
    mut credentials: Credentials<'_>,
) -> Result<(), SubmoduleError> {
    let target_id = submodule
        .index_id()
        .ok_or_else(|| git2::Error::from_str("submodule has no index entry"))?;
    let name = submodule.name()?;
    let url = repo
        .config()?
        .get_string(&format!("submodule.{name}.url"))
        .map_err(|_| git2::Error::from_str("submodule is not initialized"))?;

    if submodule.workdir_id().is_some() {
        let selected_repo = submodule.open()?;
        download_target_from_origin(
            &selected_repo,
            target_id,
            reborrow(&mut credentials),
            Requester::Submodule,
        )?;
        ensure_nested_submodules_initialized_at(
            &selected_repo,
            target_id,
            Path::new(""),
            credentials,
        )?;
    } else {
        download_target_from_url(repo, &url, target_id, credentials)?;
        reject_nested_gitlinks(repo, target_id, Path::new(""))?;
    }

    Ok(())
}

fn ensure_nested_submodules_initialized_at(
    repo: &Repository,
    target_id: Oid,
    prefix: &Path,
    mut credentials: Credentials<'_>,
) -> Result<(), SubmoduleError> {
    let config = repo.config()?;
    let submodules = load_submodules(repo)?;

    for (path, nested_target_id) in target_gitlinks(repo, target_id)? {
        let full_path = prefix.join(&path);
        let Some(submodule) = submodules.iter().find(|submodule| submodule.path() == path) else {
            return Err(uninitialized_nested_submodule(&full_path));
        };

        let name = submodule.name()?;
        let url = config
            .get_string(&format!("submodule.{name}.url"))
            .map_err(|_| uninitialized_nested_submodule(&full_path))?;

        if submodule.workdir_id().is_some() {
            let nested_repo = submodule.open()?;
            download_target_from_origin(
                &nested_repo,
                nested_target_id,
                reborrow(&mut credentials),
                Requester::Submodule,
            )?;
            ensure_nested_submodules_initialized_at(
                &nested_repo,
                nested_target_id,
                &full_path,
                reborrow(&mut credentials),
            )?;
        } else {
            download_target_from_url(repo, &url, nested_target_id, reborrow(&mut credentials))?;
            reject_nested_gitlinks(repo, nested_target_id, &full_path)?;
        }
    }

    Ok(())
}

fn reject_nested_gitlinks(
    repo: &Repository,
    target_id: Oid,
    prefix: &Path,
) -> Result<(), SubmoduleError> {
    if let Some((path, _)) = target_gitlinks(repo, target_id)?.into_iter().next() {
        return Err(uninitialized_nested_submodule(&prefix.join(path)));
    }
    Ok(())
}

fn target_gitlinks(
    repo: &Repository,
    target_id: Oid,
) -> Result<Vec<(PathBuf, Oid)>, SubmoduleError> {
    let tree = repo.find_commit(target_id)?.tree()?;
    let mut gitlinks = Vec::new();
    collect_gitlinks(repo, &tree, Path::new(""), &mut gitlinks)?;
    Ok(gitlinks)
}

fn collect_gitlinks(
    repo: &Repository,
    tree: &Tree<'_>,
    prefix: &Path,
    gitlinks: &mut Vec<(PathBuf, Oid)>,
) -> Result<(), SubmoduleError> {
    for entry in tree.iter() {
        let name = entry.name()?;
        let path = prefix.join(name);
        match entry.kind() {
            Some(ObjectType::Commit) => gitlinks.push((path, entry.id())),
            Some(ObjectType::Tree) => {
                collect_gitlinks(repo, &repo.find_tree(entry.id())?, &path, gitlinks)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// A fetch in the checked-out submodule `repo`, which reads its own config, as git's does.
fn download_target_from_origin(
    repo: &Repository,
    target_id: Oid,
    credentials: Credentials<'_>,
    requester: Requester,
) -> Result<(), SubmoduleError> {
    if repo.find_commit(target_id).is_err() {
        let mut origin = repo.find_remote("origin")?;
        let url = origin.url().unwrap_or_default().to_string();
        crate::network::refuse_plain_http_through_proxy(&repo.config()?, Some("origin"), &url)?;
        let config = crate::remote_url_includes::config(repo)?;
        refuse_file_transport(&config, &url, requester)?;
        let mut options = fetch_options(&config, &url, credentials)?;
        origin.download::<&str>(&[], Some(&mut options))?;
    }
    repo.find_commit(target_id)?;
    Ok(())
}

fn download_target_from_url(
    repo: &Repository,
    url: &str,
    target_id: Oid,
    credentials: Credentials<'_>,
) -> Result<(), SubmoduleError> {
    if repo.find_commit(target_id).is_err() {
        // In place of the submodule's clone: the user's config, as git's clone reads.
        refuse_file_transport(&git2::Config::open_default()?, url, Requester::Submodule)?;
        let mut remote = repo.remote_anonymous(url)?;
        crate::network::refuse_plain_http_through_proxy(&repo.config()?, None, url)?;
        let config = crate::remote_url_includes::config(repo)?;
        let mut options = fetch_options(&config, url, credentials)?;
        remote.download(
            &["+refs/heads/*:refs/remotes/browsitory-preflight/*"],
            Some(&mut options),
        )?;
    }
    repo.find_commit(target_id)?;
    Ok(())
}

/// `url`, a relative submodule URL (`./` or `../`, either separator), resolved against `base`,
/// the superproject's remote, when that is a local Windows path written with backslashes
/// (`C:\\…`, `\\\\server\\share\\…`): libgit2 joins with `/` only, so it would read the drive
/// as an scp-like host (#1290). `/`-separated, as libgit2 writes a resolved local path. `None`
/// for any other `base` or `url` (libgit2 resolves those as git does) and when the `..`s would
/// leave the drive or the share.
fn resolve_against_backslash_path(base: &str, url: &str) -> Option<String> {
    let bytes = base.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let unc = base.starts_with("\\\\");
    if !(drive || unc) || !base.contains('\\') {
        return None;
    }
    let url = url.replace('\\', "/");
    if !(url.starts_with("./") || url.starts_with("../")) {
        return None;
    }
    let base = base.replace('\\', "/");
    let mut names: Vec<&str> = base.trim_end_matches('/').split('/').collect();
    // What `..` never takes: the drive (`C:`), or `//server/share` (two empty names first).
    let root = if unc { 4 } else { 1 };
    let mut rest = url.as_str();
    loop {
        if let Some(after) = rest.strip_prefix("./") {
            rest = after;
        } else if let Some(after) = rest.strip_prefix("../") {
            if names.len() <= root {
                return None;
            }
            names.pop();
            rest = after;
        } else {
            break;
        }
    }
    names.push(rest);
    Some(names.join("/"))
}

/// `url` resolved here where libgit2 can't: [`resolve_against_backslash_path`] against
/// [`default_remote_url`].
fn resolve_here(repo: &Repository, url: &str) -> Option<String> {
    default_remote_url(repo).and_then(|base| resolve_against_backslash_path(&base, url))
}

/// The URL libgit2 resolves a relative submodule URL against: the remote of HEAD's branch,
/// else `origin`. `None` without either (libgit2 then uses the work tree).
fn default_remote_url(repo: &Repository) -> Option<String> {
    let branch_remote = repo
        .head()
        .ok()
        .filter(|head| head.is_branch())
        .and_then(|head| head.shorthand().ok().map(str::to_string))
        .and_then(|branch| {
            repo.config()
                .ok()?
                .get_string(&format!("branch.{branch}.remote"))
                .ok()
        });
    let remote = branch_remote
        .and_then(|name| repo.find_remote(&name).ok())
        .or_else(|| repo.find_remote("origin").ok())?;
    remote.url().ok().map(str::to_string)
}

/// [`SubmoduleError::FileTransportNotAllowed`] when `config` doesn't let `requester` clone or
/// fetch from `url`.
fn refuse_file_transport(
    config: &git2::Config,
    url: &str,
    requester: Requester,
) -> Result<(), SubmoduleError> {
    match crate::submodule_transport::allowed(config, url, requester) {
        true => Ok(()),
        false => Err(SubmoduleError::FileTransportNotAllowed(url.to_string())),
    }
}

/// `./…` or `../…` (either separator): resolved against the superproject's remote.
fn is_relative_url(url: &str) -> bool {
    ["./", "../", ".\\", "..\\"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
}

fn uninitialized_nested_submodule(path: &Path) -> SubmoduleError {
    let display_path = path.to_string_lossy().replace("\\", "/");
    git2::Error::from_str(&format!(
        "nested submodule is not initialized: {}",
        display_path
    ))
    .into()
}

fn validate_path(path: &str) -> Result<(), SubmoduleError> {
    if path.is_empty()
        || Path::new(path)
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(SubmoduleError::InvalidPath);
    }
    Ok(())
}

#[cfg(test)]
mod case_tests {
    use super::*;
    use tempfile::TempDir;

    fn sig() -> git2::Signature<'static> {
        git2::Signature::now("T", "t@example.com").unwrap()
    }

    /// The submodule's source: `clean` (`a.txt`), `clean2` (`a.txt` changed, `b.txt`) and
    /// `evil` (clean + `D -> /x` + `d/x`).
    struct Source {
        dir: TempDir,
        clean: Oid,
        clean2: Oid,
        evil: Oid,
    }

    fn source() -> Source {
        let dir = TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let blob = |bytes: &[u8]| repo.blob(bytes).unwrap();
        let commit = |tree: Oid, parent: Option<Oid>| {
            let tree = repo.find_tree(tree).unwrap();
            let parents: Vec<_> = parent
                .map(|id| repo.find_commit(id).unwrap())
                .into_iter()
                .collect();
            let parents: Vec<_> = parents.iter().collect();
            repo.commit(None, &sig(), &sig(), "c", &tree, &parents)
                .unwrap()
        };
        let mut root = repo.treebuilder(None).unwrap();
        root.insert("a.txt", blob(b"a\n"), 0o100644).unwrap();
        let clean = commit(root.write().unwrap(), None);
        root.insert("a.txt", blob(b"a2\n"), 0o100644).unwrap();
        root.insert("b.txt", blob(b"b\n"), 0o100644).unwrap();
        let clean2 = commit(root.write().unwrap(), Some(clean));
        let mut root = repo.treebuilder(None).unwrap();
        root.insert("a.txt", blob(b"a\n"), 0o100644).unwrap();
        let mut inner = repo.treebuilder(None).unwrap();
        inner.insert("x", blob(b"PWNED\n"), 0o100644).unwrap();
        root.insert("d", inner.write().unwrap(), 0o040000).unwrap();
        root.insert("D", blob(b"/x"), 0o120000).unwrap();
        let evil = commit(root.write().unwrap(), Some(clean));
        repo.reference("refs/heads/main", clean2, true, "").unwrap();
        repo.reference("refs/heads/evil", evil, true, "").unwrap();
        repo.set_head("refs/heads/main").unwrap();
        Source {
            dir,
            clean,
            clean2,
            evil,
        }
    }

    /// A super-repository whose submodule `sub` points at `src` with its gitlink at `at`,
    /// initialized (not cloned).
    fn super_repo(src: &Source, at: Oid) -> (TempDir, Repository) {
        let dir = TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let url = src.dir.path().to_string_lossy().replace('\\', "/");
        std::fs::write(
            dir.path().join(".gitmodules"),
            format!("[submodule \"sub\"]\n\tpath = sub\n\turl = {url}\n"),
        )
        .unwrap();
        set_gitlink(&repo, at);
        // A checkout of the super-repository leaves the submodule's folder empty.
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        init_submodule(&repo, "sub").unwrap();
        (dir, repo)
    }

    /// Commits `.gitmodules` + the gitlink `sub` at `at` (index and HEAD).
    fn set_gitlink(repo: &Repository, at: Oid) {
        let mut index = repo.index().unwrap();
        index.add_path(Path::new(".gitmodules")).unwrap();
        index
            .add(&crate::undo::index_entry("sub", at, 0o160000))
            .unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
        let parents: Vec<_> = parent.iter().collect();
        repo.commit(Some("HEAD"), &sig(), &sig(), "gitlink", &tree, &parents)
            .unwrap();
    }

    fn update(repo: &Repository) -> Result<(), SubmoduleError> {
        update_submodule_with(repo, "sub", false, CasePolicy::Always, None)
    }

    struct NoCredentials;
    impl crate::remote::CredentialProvider for NoCredentials {
        fn credential(
            &mut self,
            _url: &str,
            _username: Option<&str>,
            _allowed: git2::CredentialType,
        ) -> Result<git2::Cred, git2::Error> {
            Err(git2::Error::from_str("no credentials"))
        }
    }

    /// Adds `src` as the submodule `sub` of a new repository, on `branch`; the error and the
    /// repository's folder.
    fn add_refused(src: &Source, branch: Option<&str>) -> (SubmoduleError, TempDir) {
        let dir = TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let options = AddSubmoduleOptions {
            url: src.dir.path().to_string_lossy().replace('\\', "/"),
            path: "sub".into(),
            branch: branch.map(str::to_string),
        };
        let error = add_submodule_with(
            &repo,
            &options,
            &mut |_| Box::new(NoCredentials),
            CasePolicy::Always,
        )
        .unwrap_err();
        assert!(!dir.path().join("sub").exists());
        assert!(!dir.path().join(".gitmodules").exists());
        assert!(!repo.path().join("modules").exists());
        let config = repo.config().unwrap().snapshot().unwrap();
        assert!(config.get_string("submodule.sub.url").is_err());
        assert!(repo.index().unwrap().is_empty());
        (error, dir)
    }

    #[test]
    fn adding_a_submodule_whose_head_has_a_collision_is_refused_and_undone() {
        let src = source();
        Repository::open(src.dir.path())
            .unwrap()
            .set_head("refs/heads/evil")
            .unwrap();
        let (error, _dir) = add_refused(&src, None);
        assert!(matches!(error, SubmoduleError::CaseCollision(_)), "{error}");
    }

    #[test]
    fn adding_a_submodule_on_a_branch_with_a_collision_is_refused_and_undone() {
        let src = source();
        let (error, _dir) = add_refused(&src, Some("evil"));
        assert!(matches!(error, SubmoduleError::CaseCollision(_)), "{error}");
    }

    #[test]
    fn updating_a_submodule_whose_commit_has_a_collision_is_refused() {
        let src = source();
        let (dir, repo) = super_repo(&src, src.evil);
        let error = update(&repo).unwrap_err();
        assert!(matches!(error, SubmoduleError::CaseCollision(_)), "{error}");
        let sub = dir.path().join("sub");
        assert!(std::fs::symlink_metadata(sub.join("d")).is_err());
        assert!(std::fs::symlink_metadata(sub.join("D")).is_err());
        assert!(!sub.join("a.txt").exists());
    }

    #[test]
    fn moving_a_checked_out_submodule_to_a_collision_is_refused() {
        let src = source();
        let (dir, repo) = super_repo(&src, src.clean);
        update(&repo).unwrap();
        set_gitlink(&repo, src.evil);
        let error = update(&repo).unwrap_err();
        assert!(matches!(error, SubmoduleError::CaseCollision(_)), "{error}");
        let sub = Repository::open(dir.path().join("sub")).unwrap();
        assert_eq!(sub.head().unwrap().target(), Some(src.clean));
        assert!(std::fs::symlink_metadata(dir.path().join("sub/d")).is_err());
    }

    #[test]
    fn a_refused_fresh_submodule_is_complete_after_moving_to_a_clean_commit() {
        let src = source();
        let (dir, repo) = super_repo(&src, src.evil);
        assert!(update(&repo).is_err());
        set_gitlink(&repo, src.clean);
        update(&repo).unwrap();
        let sub_dir = dir.path().join("sub");
        assert_eq!(
            std::fs::read_to_string(sub_dir.join("a.txt")).unwrap(),
            "a\n"
        );
        let sub = Repository::open(&sub_dir).unwrap();
        assert_eq!(sub.head().unwrap().target(), Some(src.clean));
        assert!(crate::status::status(&sub).unwrap().is_empty());
    }

    #[test]
    fn updating_a_clean_submodule_populates_it_and_moves_it() {
        let src = source();
        let (dir, repo) = super_repo(&src, src.clean);
        update(&repo).unwrap();
        let sub_dir = dir.path().join("sub");
        assert_eq!(
            std::fs::read_to_string(sub_dir.join("a.txt")).unwrap(),
            "a\n"
        );
        let sub = Repository::open(&sub_dir).unwrap();
        assert!(crate::status::status(&sub).unwrap().is_empty());

        set_gitlink(&repo, src.clean2);
        update(&repo).unwrap();
        assert_eq!(
            std::fs::read_to_string(sub_dir.join("a.txt")).unwrap(),
            "a2\n"
        );
        assert_eq!(
            std::fs::read_to_string(sub_dir.join("b.txt")).unwrap(),
            "b\n"
        );
        assert_eq!(sub.head().unwrap().target(), Some(src.clean2));
        assert!(crate::status::status(&sub).unwrap().is_empty());
    }
}

/// `repo`'s submodules. libgit2 can't load any when one's `update` in `.gitmodules` is a
/// command; that is then said with the setting's name (#1356).
fn load_submodules(repo: &Repository) -> Result<Vec<git2::Submodule<'_>>, SubmoduleError> {
    repo.submodules().map_err(|error| {
        crate::submodule_update_mode::command_in_gitmodules(repo).unwrap_or_else(|| error.into())
    })
}
