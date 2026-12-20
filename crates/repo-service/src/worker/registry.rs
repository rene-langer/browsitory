//! One worker per repository, whatever path a caller spells it with (#223).
//!
//! Callers (the Tauri `AppState`, the VSCode sidecar's `Repos`) name a repository by the path
//! string the frontend sent. One repository can be reached through several spellings: a
//! trailing slash, a subfolder, `..` segments, a symbolic link, or a different letter case on a
//! case-insensitive file system. Keyed by that raw string, each spelling got its own worker, so
//! two commands against the same repository could run at the same time on two threads.
//!
//! `WorkerRegistry` keys workers by the repository's canonical root instead (`repo_key`) and
//! remembers which spellings were opened (`aliases`). Lookups (`get`) only consult the aliases,
//! never the file system, so a command is as cheap as before. Closing a spelling drops the
//! worker only when no other spelling still refers to it.
//!
//! The frontend names each repository by its display path (`display_path`, #230), which
//! `open_repository_with` answers: once open through any spelling, a repository is reached
//! through its display path too, and closing that path (`close_repository_with`) closes the
//! repository, whatever spellings opened it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use super::{Worker, WorkerHandle, WorkspaceTrust};

/// The canonical identity of the repository at (or above) `path`: its work tree root, or its
/// git folder for a bare repository, canonicalized (symbolic links resolved, `..` removed, and
/// the on-disk letter case on Windows and macOS). Falls back to the root with trailing
/// separators trimmed when it can't be canonicalized.
///
/// A linked worktree has its own work tree root, so it gets its own key (and worker).
///
/// Errors with the same text `Worker::spawn` gives for a path that isn't in a repository.
pub fn repo_key(path: &Path) -> Result<String, String> {
    discover(path).map(|found| found.key)
}

struct Discovered {
    key: String,
    /// The repository's git folder (`.git`, `.git/worktrees/<name>` for a linked worktree,
    /// `.git/modules/<name>` for a submodule, the repository itself when bare).
    git_dir: PathBuf,
    /// The work tree root (the git folder when bare), not canonicalized (so no `\\?\` prefix
    /// on Windows).
    root: PathBuf,
}

fn discover(path: &Path) -> Result<Discovered, String> {
    let repo = git_core::repo::open(path).map_err(|e| e.to_string())?;
    let root = repo.workdir().unwrap_or_else(|| repo.path()).to_path_buf();
    Ok(Discovered {
        key: key_of(&repo),
        git_dir: repo.path().to_path_buf(),
        root,
    })
}

/// `repo_key` of an opened repository.
pub(super) fn key_of(repo: &git2::Repository) -> String {
    let root = repo.workdir().unwrap_or_else(|| repo.path());
    match std::fs::canonicalize(root) {
        Ok(canonical) => canonical,
        Err(_) => trim_trailing_separators(root),
    }
    .to_string_lossy()
    .into_owned()
}

/// The path to spawn `found`'s worker from. The worker reopens its repository from that path
/// after worktree commands, so it must name the same repository for as long as the worker
/// lives: not `opened` (a subfolder may be deleted while another spelling still uses the
/// worker), and not blindly the work tree root (with `core.worktree`, as in a dotfiles
/// repository whose work tree is the home folder, the root has no `.git`, so discovering from
/// it finds nothing or an enclosing repository). The git folder normally is the answer; each
/// candidate is checked to discover the same key, and `opened` is the last resort.
fn spawn_path(found: Discovered, opened: &Path) -> PathBuf {
    [found.git_dir, found.root]
        .into_iter()
        .find(|candidate| discover(candidate).is_ok_and(|again| again.key == found.key))
        .unwrap_or_else(|| opened.to_path_buf())
}

/// The path the app names the repository at (or above) `path` by (#230): the frontend keys its
/// tab, its recent repositories and its per-repository settings by it, so every spelling of one
/// repository is one repository there. It is the work tree root (the git folder when bare),
/// canonicalized as `repo_key` does, but without the `\\?\` prefix `canonicalize` adds on
/// Windows. A `core.worktree` work tree has no `.git` and doesn't reopen the repository, so such
/// a repository is named by the folder holding its git folder when that is a `.git`, else by the
/// git folder itself.
///
/// Errors as `repo_key` does.
pub fn display_path(path: &Path) -> Result<String, String> {
    discover(path).map(|found| display_of(&found))
}

fn display_of(found: &Discovered) -> String {
    let holder = found
        .git_dir
        .parent()
        .filter(|_| found.git_dir.file_name() == Some(".git".as_ref()));
    [
        Some(found.root.as_path()),
        holder,
        Some(found.git_dir.as_path()),
    ]
    .into_iter()
    .flatten()
    .find(|candidate| discover(candidate).is_ok_and(|again| again.key == found.key))
    .map(|candidate| match std::fs::canonicalize(candidate) {
        Ok(canonical) => display_string(&canonical),
        Err(_) => display_string(&trim_trailing_separators(candidate)),
    })
    .unwrap_or_else(|| display_string(Path::new(&found.key)))
}

fn display_string(path: &Path) -> String {
    let shown = path.to_string_lossy();
    if cfg!(windows) {
        strip_verbatim(&shown)
    } else {
        shown.into_owned()
    }
}

/// `path` without a verbatim prefix that has a plain spelling: `\\?\C:\..` is `C:\..`, and
/// `\\?\UNC\server\share\..` is `\\server\share\..`. Other verbatim paths (a volume GUID) have
/// none and are kept.
fn strip_verbatim(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    match path.strip_prefix(r"\\?\") {
        Some(rest) if is_drive(rest) => rest.to_string(),
        _ => path.to_string(),
    }
}

/// Whether `path` starts with a drive letter and its colon.
fn is_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// A repository `WorkerRegistry::open_repository_with` opened.
pub struct OpenedRepository {
    /// See `repo_key`.
    pub key: String,
    /// See `display_path`.
    pub display: String,
    pub handle: WorkerHandle,
}

fn trim_trailing_separators(path: &Path) -> PathBuf {
    // `components()` drops trailing separators (and `.` segments) but keeps a root as is.
    path.components().collect()
}

/// `open` after `stop_all`.
const STOPPED: &str = "the app is closing";

#[derive(Default)]
struct Inner {
    /// Workers by repository key.
    workers: HashMap<String, Worker>,
    /// Each opened spelling and the key of the repository it names.
    aliases: HashMap<String, String>,
    /// The display path (`display_path`) of each open repository and its key: lookups and
    /// closes through it reach the repository whatever spelling opened it (#230).
    displays: HashMap<String, String>,
    /// Set by `stop_all`: no repository is opened any more.
    stopped: bool,
}

impl Inner {
    /// Drops `key`'s worker when no spelling refers to it any more. Returns whether `key` is now
    /// unreferenced, also when its worker was already gone (a failed respawn).
    fn drop_if_unreferenced(&mut self, key: &str) -> bool {
        if self.aliases.values().any(|k| k == key) {
            return false;
        }
        self.workers.remove(key);
        self.displays.retain(|_, k| k != key);
        true
    }

    /// Forgets the spelling `path`; returns its key when no spelling refers to it any more.
    fn forget_spelling(&mut self, path: &str) -> Option<String> {
        let key = self.aliases.remove(path)?;
        self.drop_if_unreferenced(&key).then_some(key)
    }
}

/// The open repositories' workers, one per repository (see the module comment).
///
/// The lock is held only for map lookups and updates, never across `Worker::spawn` (which opens
/// a `git2::Repository` and can be slow) or a worker round trip, so a repository that is slow to
/// open can't block requests against another, already open one.
#[derive(Default)]
pub struct WorkerRegistry {
    inner: Mutex<Inner>,
    /// Shared with every worker this registry spawns.
    trust: WorkspaceTrust,
}

impl WorkerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// The workspace's trust, which every open repository's worker follows from its next
    /// command on.
    pub fn set_trusted(&self, trusted: bool) {
        self.trust.set_trusted(trusted);
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Opens `path` and returns its repository key and a live worker handle.
    ///
    /// Always recomputes the key, so a spelling that now names another repository (the folder
    /// was replaced) follows it. Reuses the repository's worker when it is alive; a dead one
    /// (its thread exited, e.g. after a panic inside a `Command` match arm,
    /// AUD-2026-09-05-CONC-001) is evicted and respawned, so a repository can't stay wedged
    /// behind a dead handle.
    ///
    /// The worker is spawned from the repository's git folder, not from `path` (see
    /// `spawn_path`).
    pub fn open(&self, path: &str) -> Result<(String, WorkerHandle), String> {
        self.open_with(path, |_| {})
    }

    /// Like `open`, but runs `on_drop` (with the registry still locked, see `get_with`) for each
    /// key this call leaves without a worker: the repository `path` named before, when it now
    /// names another one and nothing else names the old one; or `path`'s own repository, when
    /// its dead worker was evicted and the respawn failed.
    pub fn open_with(
        &self,
        path: &str,
        on_drop: impl FnMut(&str),
    ) -> Result<(String, WorkerHandle), String> {
        self.open_repository_with(path, on_drop)
            .map(|opened| (opened.key, opened.handle))
    }

    /// Like `open_with`, and answers the repository's display path too (`display_path`), which
    /// reaches it from then on as the spelling `path` does, until its worker is dropped.
    pub fn open_repository_with(
        &self,
        path: &str,
        mut on_drop: impl FnMut(&str),
    ) -> Result<OpenedRepository, String> {
        let found = discover(Path::new(path))?;
        let key = found.key.clone();
        let display = display_of(&found);
        let opened = |handle| OpenedRepository {
            key: key.clone(),
            display: display.clone(),
            handle,
        };
        {
            let mut inner = self.lock();
            if inner.stopped {
                return Err(STOPPED.to_string());
            }
            if let Some(worker) = inner.workers.get(&key) {
                let handle = worker.handle();
                if handle.is_alive() {
                    Self::record_alias(&mut inner, path, &key, &mut on_drop);
                    inner.displays.insert(display.clone(), key.clone());
                    return Ok(opened(handle));
                }
                inner.workers.remove(&key);
            }
        }

        let spawned =
            Worker::spawn_with_trust(spawn_path(found, Path::new(path)), self.trust.clone());
        let worker = match spawned {
            Ok(worker) => worker,
            Err(error) => {
                let inner = self.lock();
                if !inner.workers.contains_key(&key) {
                    on_drop(&key);
                }
                return Err(error);
            }
        };
        let mut inner = self.lock();
        if inner.stopped {
            // `stop_all` ran while this worker was spawning: it never runs a command.
            worker.stop(std::time::Duration::ZERO);
            return Err(STOPPED.to_string());
        }
        // Another caller may have opened the same repository (through any spelling) while this
        // one was spawning, unlocked. Prefer the worker already in the map: this one is dropped
        // and its idle thread exits.
        let handle = inner.workers.entry(key.clone()).or_insert(worker).handle();
        Self::record_alias(&mut inner, path, &key, &mut on_drop);
        inner.displays.insert(display.clone(), key.clone());
        Ok(opened(handle))
    }

    fn record_alias(inner: &mut Inner, path: &str, key: &str, on_drop: &mut dyn FnMut(&str)) {
        if let Some(previous) = inner.aliases.insert(path.to_string(), key.to_string()) {
            if previous != key && inner.drop_if_unreferenced(&previous) {
                on_drop(&previous);
            }
        }
    }

    /// The repository key and worker handle for an opened spelling, or for an open repository's
    /// display path. Doesn't touch the file system: any other spelling (never opened, or closed)
    /// is `None`, even when it names an open repository.
    pub fn get(&self, path: &str) -> Option<(String, WorkerHandle)> {
        self.get_with(path, |key, handle| (key.to_string(), handle))
    }

    /// Like `get`, but runs `f` with the key and handle while the registry is still locked, so
    /// a caller keeping per-repository state of its own (the Tauri app's gates) can't race a
    /// `close_with` of the same repository. `f` must be quick and must not call back into the
    /// registry.
    pub fn get_with<R>(&self, path: &str, f: impl FnOnce(&str, WorkerHandle) -> R) -> Option<R> {
        let inner = self.lock();
        let key = inner
            .aliases
            .get(path)
            .or_else(|| inner.displays.get(path))?;
        let handle = inner.workers.get(key)?.handle();
        Some(f(key, handle))
    }

    /// Forgets the spelling `path`. When no other spelling refers to its repository, drops the
    /// worker and returns the key; it returns the key also when the worker was already gone (a
    /// failed respawn). Calls already holding a handle finish as usual.
    pub fn close(&self, path: &str) -> Option<String> {
        self.close_with(path, |_| {})
    }

    /// Like `close`, but runs `on_drop` with the key while the registry is still locked, when
    /// no spelling refers to the repository any more, worker or not (see `get_with`).
    pub fn close_with(&self, path: &str, on_drop: impl FnOnce(&str)) -> Option<String> {
        let mut inner = self.lock();
        let dropped = inner.forget_spelling(path);
        if let Some(key) = &dropped {
            on_drop(key);
        }
        dropped
    }

    /// Closes a tab of the frontend, which names an open repository by its display path
    /// (#230): that path closes the repository, forgetting every spelling it was opened through
    /// (the frontend has one tab per repository), and drops its worker. Any other `path` is a
    /// spelling and is forgotten as `close_with` does. Returns the key of a dropped worker and
    /// runs `on_drop` with it, as `close_with` does.
    pub fn close_repository_with(&self, path: &str, on_drop: impl FnOnce(&str)) -> Option<String> {
        let mut inner = self.lock();
        let dropped = match inner.displays.get(path).cloned() {
            Some(key) => {
                inner.aliases.retain(|_, k| *k != key);
                inner.drop_if_unreferenced(&key);
                Some(key)
            }
            None => inner.forget_spelling(path),
        };
        if let Some(key) = &dropped {
            on_drop(key);
        }
        dropped
    }

    /// Stops every worker when the app exits (#965): each finishes the command it is running and
    /// starts no other (see `Worker::stop`), and no repository is opened any more. Waits up to
    /// `grace` in all and returns whether every running command finished.
    pub fn stop_all(&self, grace: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + grace;
        let lifecycles: Vec<_> = {
            let mut inner = self.lock();
            inner.stopped = true;
            inner
                .workers
                .values()
                .map(|worker| Arc::clone(&worker.lifecycle))
                .collect()
        };
        for lifecycle in &lifecycles {
            lifecycle.request_stop();
        }
        // One deadline for all: once it has passed, the rest would only give up at once too.
        lifecycles
            .iter()
            .all(|lifecycle| lifecycle.wait_idle(deadline))
    }

    /// The number of workers (open repositories).
    pub fn len(&self) -> usize {
        self.lock().workers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use git2::Repository;
    use tempfile::TempDir;

    use super::{display_path, repo_key, strip_verbatim, WorkerRegistry};

    /// A repository with one commit (so a linked worktree can be added) and a subfolder `sub`.
    fn repo_with_commit() -> (TempDir, Repository) {
        let dir = TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub").join("f.txt"), "f\n").unwrap();
        {
            let mut index = repo.index().unwrap();
            index.add_path(Path::new("sub/f.txt")).unwrap();
            index.write().unwrap();
            let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
            let signature = git2::Signature::now("Test User", "test@example.com").unwrap();
            repo.commit(Some("HEAD"), &signature, &signature, "base", &tree, &[])
                .unwrap();
        }
        (dir, repo)
    }

    fn spelling(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn spellings_of_one_repository_share_one_worker() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let plain = spelling(dir.path());
        let spellings = [
            plain.clone(),
            format!("{plain}{}", std::path::MAIN_SEPARATOR),
            spelling(&dir.path().join("sub").join("..")),
            spelling(&dir.path().join("sub")),
        ];

        let keys: Vec<String> = spellings
            .iter()
            .map(|path| registry.open(path).unwrap().0)
            .collect();

        assert!(keys.iter().all(|key| *key == keys[0]), "{keys:?}");
        assert_eq!(registry.len(), 1);
        for path in &spellings {
            let (key, handle) = registry.get(path).unwrap();
            assert_eq!(key, keys[0]);
            assert!(handle.get_status().is_ok());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_path_shares_the_worker() {
        let (dir, _repo) = repo_with_commit();
        let links = TempDir::new().unwrap();
        let link = links.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        let registry = WorkerRegistry::new();

        let (direct, _) = registry.open(&spelling(dir.path())).unwrap();
        let (linked, _) = registry.open(&spelling(&link)).unwrap();

        assert_eq!(direct, linked);
        assert_eq!(registry.len(), 1);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_case_variant_shares_the_worker() {
        let parent = TempDir::new().unwrap();
        let root = parent.path().join("CaseRepo");
        Repository::init(&root).unwrap();
        let registry = WorkerRegistry::new();

        let (original, _) = registry.open(&spelling(&root)).unwrap();
        let (variant, _) = registry
            .open(&spelling(&parent.path().join("caserepo")))
            .unwrap();

        assert_eq!(original, variant);
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn a_linked_worktree_gets_its_own_worker() {
        let (dir, repo) = repo_with_commit();
        let parent = TempDir::new().unwrap();
        let linked = parent.path().join("wt");
        repo.worktree("wt", &linked, None).unwrap();
        let registry = WorkerRegistry::new();

        let (main_key, _) = registry.open(&spelling(dir.path())).unwrap();
        let (linked_key, handle) = registry.open(&spelling(&linked)).unwrap();

        assert_ne!(main_key, linked_key);
        assert_eq!(registry.len(), 2);
        // The worker reopens the linked worktree (not the main one) after worktree commands.
        assert_eq!(handle.prune_worktrees(), Ok(()));
        assert_eq!(
            std::fs::canonicalize(handle.workdir().unwrap()).unwrap(),
            std::fs::canonicalize(&linked).unwrap()
        );
    }

    #[test]
    fn closing_one_spelling_keeps_the_worker_for_the_other() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let plain = spelling(dir.path());
        let slashed = format!("{plain}{}", std::path::MAIN_SEPARATOR);
        registry.open(&plain).unwrap();
        registry.open(&slashed).unwrap();

        assert_eq!(registry.close(&slashed), None);

        assert_eq!(registry.len(), 1);
        assert!(registry.get(&slashed).is_none());
        let (_, handle) = registry.get(&plain).unwrap();
        assert!(handle.get_status().is_ok());
    }

    #[test]
    fn closing_the_last_spelling_drops_the_worker() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let plain = spelling(dir.path());
        let sub = spelling(&dir.path().join("sub"));
        let (key, _) = registry.open(&plain).unwrap();
        registry.open(&sub).unwrap();

        assert_eq!(registry.close(&plain), None);
        assert_eq!(registry.close(&sub), Some(key));

        assert!(registry.is_empty());
        assert!(registry.get(&sub).is_none());
        // Closing again (or a spelling never opened) is a no-op.
        assert_eq!(registry.close(&sub), None);
    }

    #[test]
    fn close_with_runs_only_when_the_worker_is_dropped() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let plain = spelling(dir.path());
        let sub = spelling(&dir.path().join("sub"));
        registry.open(&plain).unwrap();
        registry.open(&sub).unwrap();
        let mut dropped = Vec::new();

        registry.close_with(&plain, |key| dropped.push(key.to_string()));
        assert!(dropped.is_empty());
        registry.close_with(&sub, |key| dropped.push(key.to_string()));

        assert_eq!(dropped, [repo_key(dir.path()).unwrap()]);
    }

    /// The worker reopens its repository after worktree commands; it must do so from the
    /// repository's root, not from the first opener's spelling, which may stop existing.
    #[test]
    fn the_worker_outlives_the_folder_its_first_spelling_named() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let plain = spelling(dir.path());
        let sub = spelling(&dir.path().join("sub"));
        registry.open(&sub).unwrap();
        registry.open(&plain).unwrap();
        registry.close(&sub);
        std::fs::remove_dir_all(dir.path().join("sub")).unwrap();

        let (_, handle) = registry.get(&plain).unwrap();

        assert_eq!(handle.prune_worktrees(), Ok(()));
        assert!(handle.get_status().is_ok());
    }

    /// `core.worktree` puts the work tree in a folder without a `.git` (a dotfiles repository
    /// whose work tree is the home folder): the worker must not be spawned from that folder.
    #[test]
    fn a_repository_whose_work_tree_is_set_by_core_worktree_opens() {
        let dir = TempDir::new().unwrap();
        let git_home = dir.path().join("repo");
        let work_tree = dir.path().join("home");
        std::fs::create_dir(&work_tree).unwrap();
        std::fs::write(work_tree.join("f.txt"), "f\n").unwrap();
        let repo = Repository::init(&git_home).unwrap();
        repo.config()
            .unwrap()
            .set_str("core.worktree", work_tree.to_str().unwrap())
            .unwrap();
        let registry = WorkerRegistry::new();

        let (key, handle) = registry.open(&spelling(&git_home)).unwrap();

        assert_eq!(key, spelling(&std::fs::canonicalize(&work_tree).unwrap()));
        assert_eq!(
            std::fs::canonicalize(handle.workdir().unwrap()).unwrap(),
            std::fs::canonicalize(&work_tree).unwrap()
        );
        let status = handle.get_status().unwrap();
        assert_eq!(status.len(), 1);
        assert_eq!(status[0].path, "f.txt");
        // Worktree commands reopen the repository from the spawn path.
        assert_eq!(handle.prune_worktrees(), Ok(()));
        assert_eq!(handle.get_status().unwrap().len(), 1);
    }

    /// A submodule's layout (also `git init --separate-git-dir`'s): the work tree's `.git` is a
    /// file pointing at a git folder elsewhere, here inside an enclosing repository, and that
    /// folder's `core.worktree` points back. The worker must open the submodule, not the
    /// enclosing repository, also after reopening.
    #[test]
    fn a_submodule_style_work_tree_opens_itself_not_the_enclosing_repository() {
        let (outer, _outer_repo) = repo_with_commit();
        let git_folder = outer.path().join(".git").join("modules").join("inner");
        let work_tree = outer.path().join("inner");
        let inner = Repository::init_bare(&git_folder).unwrap();
        {
            let mut config = inner.config().unwrap();
            config.set_bool("core.bare", false).unwrap();
            config.set_str("core.worktree", "../../../inner").unwrap();
        }
        std::fs::create_dir(&work_tree).unwrap();
        std::fs::write(work_tree.join(".git"), "gitdir: ../.git/modules/inner\n").unwrap();
        std::fs::write(work_tree.join("g.txt"), "g\n").unwrap();
        let registry = WorkerRegistry::new();

        let (key, handle) = registry.open(&spelling(&work_tree)).unwrap();

        assert_eq!(key, spelling(&std::fs::canonicalize(&work_tree).unwrap()));
        assert_eq!(handle.prune_worktrees(), Ok(()));
        let status = handle.get_status().unwrap();
        assert_eq!(status.len(), 1);
        assert_eq!(status[0].path, "g.txt");
    }

    /// A spelling that now names another repository moves to it; the old repository's worker
    /// is dropped when nothing else names it, and the drop hook hears about it.
    #[cfg(unix)]
    #[test]
    fn reopening_a_spelling_that_names_another_repository_reports_the_dropped_key() {
        let (first, _a) = repo_with_commit();
        let (second, _b) = repo_with_commit();
        let links = TempDir::new().unwrap();
        let link = links.path().join("link");
        std::os::unix::fs::symlink(first.path(), &link).unwrap();
        let registry = WorkerRegistry::new();
        let (first_key, _) = registry.open(&spelling(&link)).unwrap();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(second.path(), &link).unwrap();
        let mut dropped = Vec::new();

        let (second_key, _) = registry
            .open_with(&spelling(&link), |key| dropped.push(key.to_string()))
            .unwrap();

        assert_ne!(first_key, second_key);
        assert_eq!(dropped, [first_key]);
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn get_of_a_spelling_never_opened_is_none() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        registry.open(&spelling(dir.path())).unwrap();

        assert!(registry.get(&spelling(&dir.path().join("sub"))).is_none());
    }

    #[test]
    fn a_dead_worker_is_respawned_under_its_key() {
        let (dir, _repo) = repo_with_commit();
        let path = spelling(dir.path());
        let registry = WorkerRegistry::new();
        let (key, handle) = registry.open(&path).expect("spawn the first worker");
        assert!(handle.get_status().is_ok());

        // Crash the worker thread from inside its dispatch loop, the same failure mode a
        // panicking git-core call inside a `Command` match arm would trigger.
        handle.crash_for_test();

        // The channel-disconnect signal std::sync::mpsc gives is immediate, so this call
        // shouldn't hang; bound it with a timeout anyway so a regression fails instead of
        // wedging the test.
        let (done_tx, done_rx) = mpsc::channel();
        let crashed = handle.clone();
        thread::spawn(move || {
            let _ = done_tx.send(crashed.get_status());
        });
        let error = done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker did not report an error after crashing; call hung")
            .expect_err("a crashed worker must return an error, not a status list");
        // Either text: the call may reach the worker before or after it crashed.
        assert_eq!(
            error.kind,
            crate::wire::ErrorKind::WorkerStopped,
            "unexpected error message: {error}"
        );

        // The registry still holds the dead worker: `open` (what `open_repo` calls in both
        // tauri-app and vscode-sidecar) must notice and respawn rather than hand back the same
        // broken handle (AUD-2026-09-05-CONC-001).
        assert!(!handle.is_alive());
        let (fresh_key, fresh) = registry
            .open(&path)
            .expect("respawn a fresh worker for the same repository");
        assert_eq!(fresh_key, key);
        assert!(fresh.get_status().is_ok());
        assert!(registry.get(&path).unwrap().1.get_status().is_ok());
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn opening_a_folder_that_is_no_repository_fails_as_before() {
        let dir = TempDir::new().unwrap();
        let path = spelling(dir.path());
        let registry = WorkerRegistry::new();

        let error = registry.open(&path).err().expect("not a repository");

        let spawn_error = super::Worker::spawn(dir.path().to_path_buf())
            .err()
            .expect("not a repository");
        assert_eq!(error, spawn_error);
        assert!(error.starts_with("failed to open repository"), "{error}");
        assert!(registry.is_empty());
        assert!(registry.get(&path).is_none());
    }

    #[test]
    fn a_bare_repository_is_keyed_by_its_git_folder() {
        let dir = TempDir::new().unwrap();
        Repository::init_bare(dir.path()).unwrap();
        let registry = WorkerRegistry::new();

        let (key, handle) = registry.open(&spelling(dir.path())).unwrap();

        assert_eq!(key, spelling(&std::fs::canonicalize(dir.path()).unwrap()));
        assert!(handle.workdir().is_err());
    }

    /// What the app shows for `path` (#230): canonical, without Windows' `\\?\` prefix.
    fn shown(path: &Path) -> String {
        strip_verbatim(&spelling(&std::fs::canonicalize(path).unwrap()))
    }

    #[test]
    fn the_display_path_of_any_spelling_is_the_canonical_root() {
        let (dir, _repo) = repo_with_commit();
        let plain = spelling(dir.path());
        let spellings = [
            plain.clone(),
            format!("{plain}{}", std::path::MAIN_SEPARATOR),
            spelling(&dir.path().join("sub").join("..")),
            spelling(&dir.path().join("sub")),
        ];

        let displays: Vec<String> = spellings
            .iter()
            .map(|path| display_path(Path::new(path)).unwrap())
            .collect();

        for display in &displays {
            assert_eq!(*display, shown(dir.path()), "{spellings:?}");
            assert!(!display.starts_with(r"\\?\"), "{display}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_display_path_of_a_symlink_is_its_target() {
        let (dir, _repo) = repo_with_commit();
        let links = TempDir::new().unwrap();
        let link = links.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();

        let display = display_path(&link).unwrap();

        assert_eq!(display, shown(dir.path()));
        assert_ne!(display, spelling(&link));
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_display_path_of_a_case_variant_has_the_case_on_disk() {
        let parent = TempDir::new().unwrap();
        let root = parent.path().join("CaseRepo");
        Repository::init(&root).unwrap();

        let display = display_path(&parent.path().join("caserepo")).unwrap();

        assert_eq!(display, shown(&root));
        assert!(display.ends_with("CaseRepo"), "{display}");
        assert!(!display.starts_with(r"\\?\"), "{display}");
    }

    #[test]
    fn the_display_path_of_a_linked_worktree_is_its_own_root() {
        let (dir, repo) = repo_with_commit();
        let parent = TempDir::new().unwrap();
        let linked = parent.path().join("wt");
        repo.worktree("wt", &linked, None).unwrap();

        assert_eq!(display_path(&linked).unwrap(), shown(&linked));
        assert_eq!(display_path(dir.path()).unwrap(), shown(dir.path()));
    }

    #[test]
    fn the_display_path_of_a_bare_repository_is_its_folder() {
        let dir = TempDir::new().unwrap();
        Repository::init_bare(dir.path()).unwrap();

        assert_eq!(display_path(dir.path()).unwrap(), shown(dir.path()));
    }

    /// The work tree of a `core.worktree` repository has no `.git`: opening the work tree finds
    /// no repository, so the app names the repository by the folder holding its `.git`, which
    /// does reopen it.
    #[test]
    fn the_display_path_of_a_core_worktree_repository_is_the_folder_of_its_git_folder() {
        let dir = TempDir::new().unwrap();
        let git_home = dir.path().join("repo");
        let work_tree = dir.path().join("home");
        std::fs::create_dir(&work_tree).unwrap();
        let repo = Repository::init(&git_home).unwrap();
        repo.config()
            .unwrap()
            .set_str("core.worktree", work_tree.to_str().unwrap())
            .unwrap();

        let display = display_path(&git_home.join(".git")).unwrap();

        assert_eq!(display, shown(&git_home));
        assert_eq!(
            repo_key(Path::new(&display)).unwrap(),
            repo_key(&git_home).unwrap()
        );
    }

    /// A dotfiles repository (`git init --bare ~/.dotfiles`, then `core.worktree` set to the home
    /// folder): its git folder isn't a `.git`, so it is the name.
    #[test]
    fn the_display_path_of_a_core_worktree_repository_with_a_git_folder_of_its_own_is_that_folder()
    {
        let dir = TempDir::new().unwrap();
        let git_folder = dir.path().join("dotfiles");
        let work_tree = dir.path().join("home");
        std::fs::create_dir(&work_tree).unwrap();
        let repo = Repository::init_bare(&git_folder).unwrap();
        {
            let mut config = repo.config().unwrap();
            config.set_bool("core.bare", false).unwrap();
            config
                .set_str("core.worktree", work_tree.to_str().unwrap())
                .unwrap();
        }

        let display = display_path(&git_folder).unwrap();

        assert_eq!(display, shown(&git_folder));
        assert_eq!(
            repo_key(Path::new(&display)).unwrap(),
            spelling(&std::fs::canonicalize(&work_tree).unwrap())
        );
    }

    #[test]
    fn the_display_path_of_a_folder_that_is_no_repository_fails_as_opening_does() {
        let dir = TempDir::new().unwrap();

        let error = display_path(dir.path()).unwrap_err();

        assert_eq!(error, repo_key(dir.path()).unwrap_err());
    }

    #[test]
    fn strip_verbatim_drops_only_a_drive_or_unc_verbatim_prefix() {
        assert_eq!(strip_verbatim(r"\\?\C:\work\app"), r"C:\work\app");
        assert_eq!(strip_verbatim(r"\\?\d:\x"), r"d:\x");
        assert_eq!(
            strip_verbatim(r"\\?\UNC\server\share\app"),
            r"\\server\share\app"
        );
        // Kept: a volume GUID path has no other spelling, and the rest isn't verbatim.
        let volume = r"\\?\Volume{0b1c2d3e-0000-0000-0000-100000000000}\app";
        assert_eq!(strip_verbatim(volume), volume);
        assert_eq!(strip_verbatim(r"\\?\C:"), r"C:");
        assert_eq!(strip_verbatim(r"\\?\1:\x"), r"\\?\1:\x");
        assert_eq!(strip_verbatim(r"\\?\CC:\x"), r"\\?\CC:\x");
        assert_eq!(strip_verbatim(r"C:\work\app"), r"C:\work\app");
        assert_eq!(strip_verbatim("/home/me/app"), "/home/me/app");
        assert_eq!(strip_verbatim(r"\\server\share"), r"\\server\share");
    }

    #[test]
    fn opening_a_repository_answers_its_display_path_which_reaches_the_worker() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let sub = spelling(&dir.path().join("sub"));

        let opened = registry.open_repository_with(&sub, |_| {}).unwrap();

        assert_eq!(opened.display, shown(dir.path()));
        assert_eq!(opened.key, repo_key(dir.path()).unwrap());
        let (key, handle) = registry.get(&opened.display).unwrap();
        assert_eq!(key, opened.key);
        assert!(handle.get_status().is_ok());
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn closing_the_display_path_closes_every_spelling() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let sub = spelling(&dir.path().join("sub"));
        let slashed = format!("{}{}", spelling(dir.path()), std::path::MAIN_SEPARATOR);
        let display = registry.open_repository_with(&sub, |_| {}).unwrap().display;
        registry.open_repository_with(&slashed, |_| {}).unwrap();
        let mut dropped = Vec::new();

        let closed = registry.close_repository_with(&display, |key| dropped.push(key.to_string()));

        let key = repo_key(dir.path()).unwrap();
        assert_eq!(closed, Some(key.clone()));
        assert_eq!(dropped, [key]);
        assert!(registry.is_empty());
        assert!(registry.get(&sub).is_none());
        assert!(registry.get(&slashed).is_none());
        assert!(registry.get(&display).is_none());
    }

    #[test]
    fn closing_another_spelling_as_a_repository_forgets_only_that_spelling() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let sub = spelling(&dir.path().join("sub"));
        let slashed = format!("{}{}", spelling(dir.path()), std::path::MAIN_SEPARATOR);
        let display = registry.open_repository_with(&sub, |_| {}).unwrap().display;
        registry.open_repository_with(&slashed, |_| {}).unwrap();
        let mut dropped = Vec::new();

        let closed = registry.close_repository_with(&sub, |key| dropped.push(key.to_string()));

        assert_eq!(closed, None);
        assert!(dropped.is_empty());
        assert_eq!(registry.len(), 1);
        assert!(registry.get(&sub).is_none());
        assert!(registry.get(&slashed).unwrap().1.get_status().is_ok());
        assert!(registry.get(&display).unwrap().1.get_status().is_ok());

        assert_eq!(
            registry.close_repository_with(&slashed, |_| {}),
            Some(repo_key(dir.path()).unwrap())
        );
        assert!(registry.is_empty());
        assert!(registry.get(&display).is_none());
    }

    #[test]
    fn closing_the_display_path_of_a_repository_never_opened_is_a_no_op() {
        let (dir, _repo) = repo_with_commit();
        let (other, _other_repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        registry
            .open_repository_with(&spelling(other.path()), |_| {})
            .unwrap();
        let mut dropped = Vec::new();

        let closed =
            registry.close_repository_with(&shown(dir.path()), |key| dropped.push(key.to_string()));

        assert_eq!(closed, None);
        assert!(dropped.is_empty());
        assert_eq!(registry.len(), 1);
    }

    /// The registry forgets a repository's display path with its worker, so a later lookup
    /// through it fails as for any spelling that isn't open.
    #[test]
    fn closing_the_last_spelling_forgets_the_display_path() {
        let (dir, _repo) = repo_with_commit();
        let registry = WorkerRegistry::new();
        let sub = spelling(&dir.path().join("sub"));
        let display = registry.open_repository_with(&sub, |_| {}).unwrap().display;

        assert_eq!(registry.close(&sub), Some(repo_key(dir.path()).unwrap()));

        assert!(registry.get(&display).is_none());
        assert_eq!(registry.close_repository_with(&display, |_| {}), None);
    }

    /// A spelling that now names another repository takes the old one's display path with it
    /// when no other spelling still opens the old one.
    #[cfg(unix)]
    #[test]
    fn a_spelling_that_moves_to_another_repository_takes_the_old_display_path_along() {
        let (first, _a) = repo_with_commit();
        let (second, _b) = repo_with_commit();
        let links = TempDir::new().unwrap();
        let link = links.path().join("link");
        std::os::unix::fs::symlink(first.path(), &link).unwrap();
        let registry = WorkerRegistry::new();
        let first_display = registry
            .open_repository_with(&spelling(&link), |_| {})
            .unwrap()
            .display;
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(second.path(), &link).unwrap();

        let second_display = registry
            .open_repository_with(&spelling(&link), |_| {})
            .unwrap()
            .display;

        assert_eq!(second_display, shown(second.path()));
        assert!(registry.get(&first_display).is_none());
        assert!(registry.get(&second_display).is_some());
    }
}
