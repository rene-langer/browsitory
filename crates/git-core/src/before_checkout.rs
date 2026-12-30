//! An operation that checks a tree out and then moves HEAD or a branch (a switch, a detached
//! checkout, a fast-forward, the rewind of an aborted sequence), when that ref update fails
//! (#1544): the index and the work tree go back to what they were.
//!
//! [`check_unlocked`] runs before the checkout and catches the usual cause, another git process
//! that holds the ref's lock, while nothing is written yet. It doesn't hold the lock during the
//! checkout: the app ending meanwhile would leave a lock file that stops every git program.
//!
//! [`BeforeCheckout`] is for whatever is left: a lock taken during the checkout, a reflog that
//! can't be written, a full disk. A forced checkout of HEAD would lose local changes, and a safe
//! one back would lose those the first one went over: libgit2's safe checkout also writes over a
//! file that holds what the target has (an unstaged edit equal to the target's), and over an
//! ignored file. So the index file is kept whole, and each path the checkout may touch where it
//! differs from HEAD is copied just before the first write.
//! Every other path was as the index had it, and is checked out from it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use git2::Repository;
use thiserror::Error;

use crate::partial_checkout::Written;
use crate::staged_changes::StagedChanges;
use crate::worktree_guard::{Content, Opened};

/// Fails, as moving the ref `name` would, while another git process holds its lock.
pub(crate) fn check_unlocked(repo: &Repository, name: &str) -> Result<(), git2::Error> {
    // Dropping the transaction releases the lock.
    repo.transaction()?.lock_ref(name)
}

/// The ref wasn't moved, and the index or a file couldn't be put back either.
#[derive(Debug, Error)]
#[error(
    "{} Putting the files back failed too: {} Files left behind show as local changes.{}",
    crate::rebase::sentence(error),
    crate::rebase::sentence(restoring),
    kept_message(kept.as_deref())
)]
pub struct FilesNotPutBack {
    /// Why the ref wasn't moved.
    #[source]
    pub error: git2::Error,
    /// The first reason the files weren't put back.
    pub restoring: String,
    /// The folder with the copies of what is neither back nor in a commit.
    pub kept: Option<PathBuf>,
}

fn kept_message(kept: Option<&Path>) -> String {
    kept.map_or_else(String::new, |folder| {
        format!(" What was there is saved in {}.", folder.display())
    })
}

/// What was at a path with a local change.
enum Was {
    /// Not looked at yet: the checkout hasn't come to write anything.
    Unknown,
    /// Nothing, in a folder that was there (or not).
    Missing {
        in_folder: bool,
    },
    /// A file, copied to the scratch folder under the same relative path.
    File {
        executable: bool,
    },
    Link(Vec<u8>),
    /// Something git sees no file in (a folder, a FIFO): the checkout doesn't touch it.
    Other,
    /// It couldn't be copied, and why.
    NotCopied(String),
}

struct Copies {
    workdir: PathBuf,
    git_dir: PathBuf,
    /// Holds the copies, once there is one.
    folder: Option<tempfile::TempDir>,
    paths: BTreeMap<Vec<u8>, Was>,
}

impl Copies {
    /// Copies each path not looked at yet.
    fn take(&mut self) {
        let mut paths = std::mem::take(&mut self.paths);
        for (path, was) in &mut paths {
            if matches!(was, Was::Unknown) {
                *was = self
                    .copy(path)
                    .unwrap_or_else(|error| Was::NotCopied(error.to_string()));
            }
        }
        self.paths = paths;
    }

    fn copy(&mut self, path: &[u8]) -> io::Result<Was> {
        let rel = utf8(path)?;
        Ok(
            match crate::worktree_guard::open_leaf_beneath(&self.workdir, rel)? {
                Some(Opened::File {
                    mut file,
                    executable,
                    ..
                }) => {
                    let copy = self.folder()?.join(rel);
                    if let Some(parent) = copy.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    io::copy(&mut file, &mut std::fs::File::create(copy)?)?;
                    Was::File { executable }
                }
                Some(Opened::Link { target, .. }) => Was::Link(target),
                None => Was::Other,
            },
        )
    }

    fn folder(&mut self) -> io::Result<&Path> {
        if self.folder.is_none() {
            let parent = self.git_dir.join("browsitory");
            std::fs::create_dir_all(&parent)?;
            self.folder = Some(
                tempfile::Builder::new()
                    .prefix("before-checkout-")
                    .tempdir_in(parent)?,
            );
        }
        self.folder
            .as_ref()
            .map(|folder| folder.path())
            .ok_or_else(|| io::Error::other("no folder for the copies"))
    }

    fn put_back(&self, path: &[u8], was: &Was) -> io::Result<()> {
        let full = self
            .workdir
            .join(crate::worktree_guard::path_from_bytes(path));
        match was {
            Was::Unknown | Was::Other => Ok(()),
            Was::Missing { in_folder } => {
                crate::worktree_guard::remove_and_prune_beneath_keeping(
                    &self.workdir,
                    &crate::worktree_guard::path_from_bytes(path),
                    0,
                )?;
                match full.parent() {
                    Some(folder) if *in_folder => std::fs::create_dir_all(folder),
                    _ => Ok(()),
                }
            }
            Was::File { executable } => {
                let rel = utf8(path)?;
                let folder = self.folder.as_ref().map_or(Path::new(""), |f| f.path());
                let mut copy = std::fs::File::open(folder.join(rel))?;
                crate::worktree_guard::replace_beneath_from(
                    &self.workdir,
                    rel,
                    *executable,
                    &mut copy,
                )
            }
            Was::Link(target) => crate::worktree_guard::replace_beneath(
                &self.workdir,
                utf8(path)?,
                Content::Link(target),
            ),
            Was::NotCopied(error) => Err(io::Error::other(error.clone())),
        }
    }
}

fn utf8(path: &[u8]) -> io::Result<&str> {
    std::str::from_utf8(path).map_err(|_| {
        io::Error::other(format!(
            "{} has a name that isn't valid UTF-8",
            crate::raw_path::quoted(path)
        ))
    })
}

/// The index and work tree before a safe checkout, to put them back when the ref update that
/// follows it fails.
pub(crate) struct BeforeCheckout {
    /// The index file; `None` while there was none.
    index: Option<Vec<u8>>,
    written: Written,
    copies: Rc<RefCell<Copies>>,
    staged: StagedChanges,
    /// The folders made and removed for the checkout.
    folders: RefCell<crate::staged_changes::Folders>,
    /// The tree [`Self::check_out`] checks out.
    tree: git2::Oid,
}

impl BeforeCheckout {
    /// Before a checkout of `tree` over HEAD's. Refuses staged changes it would lose with the
    /// error of libgit2's own refusal ([`StagedChanges::refuse`]). Changes neither the index nor
    /// a file.
    pub(crate) fn of(repo: &Repository, tree: &git2::Tree<'_>) -> Result<Self, git2::Error> {
        let workdir = repo
            .workdir()
            .ok_or_else(|| git2::Error::from_str("a bare repository has no work tree"))?;
        let staged = StagedChanges::over(repo, tree)?;
        staged.refuse()?;
        let index = match std::fs::read(repo.path().join("index")) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(git2::Error::from_str(&error.to_string())),
        };
        let mut paths = BTreeMap::new();
        for path in changed_locally(repo, tree)? {
            let full = workdir.join(crate::worktree_guard::path_from_bytes(&path));
            let was = match full.symlink_metadata() {
                Ok(_) => Was::Unknown,
                Err(_) => Was::Missing {
                    in_folder: full.parent().is_some_and(Path::is_dir),
                },
            };
            paths.insert(path, was);
        }
        let copies = Rc::new(RefCell::new(Copies {
            workdir: workdir.to_path_buf(),
            git_dir: repo.path().to_path_buf(),
            folder: None,
            paths,
        }));
        let written = Written::default();
        let on_write = copies.clone();
        // Once the checkout is sure to run: one refused for a local change copies nothing.
        written.before_first_write(move || on_write.borrow_mut().take());
        Ok(Self {
            index,
            written,
            copies,
            tree: staged.tree_to_check_out(repo, tree)?,
            staged,
            folders: RefCell::default(),
        })
    }

    /// The checkout, as `builder` configures it. What git keeps at a path the target changes too
    /// (a staged change equal to the target's, an ignored file no longer tracked) stays.
    pub(crate) fn check_out(
        &self,
        repo: &Repository,
        builder: &mut git2::build::CheckoutBuilder<'_>,
    ) -> Result<(), git2::Error> {
        let mut room = self.staged.make_room(repo)?;
        repo.checkout_tree(repo.find_tree(self.tree)?.as_object(), Some(builder))?;
        let finished = self.staged.submodules().finish(repo, &mut room);
        self.folders.replace(room.keep());
        if let Err(error) = finished {
            // The checkout itself is done. A restore that fails leaves local changes.
            let _ = self.restore(repo);
            return Err(error);
        }
        Ok(())
    }

    /// Records the checkout `builder` configures; the caller checks the returned guard after it.
    pub(crate) fn record(
        &self,
        repo: &Repository,
        builder: &mut git2::build::CheckoutBuilder<'_>,
    ) -> crate::external_filter::FilterGuard {
        self.written.record(repo, builder)
    }

    pub(crate) fn written(&self) -> &Written {
        &self.written
    }

    /// After the checkout, when moving the ref failed with `error`: puts the index and the files
    /// back. Returns the error to report.
    pub(crate) fn put_back<E>(&self, repo: &Repository, error: git2::Error) -> E
    where
        E: From<git2::Error> + From<FilesNotPutBack>,
    {
        match self.restore(repo) {
            Ok(()) => error.into(),
            Err((restoring, kept)) => FilesNotPutBack {
                error,
                restoring,
                kept,
            }
            .into(),
        }
    }

    /// Every part is tried, also after one failed. The error is the first reason, and the
    /// folder with the copies of what isn't back.
    fn restore(&self, repo: &Repository) -> Result<(), (String, Option<PathBuf>)> {
        let mut copies = self.copies.borrow_mut();
        let mut reason = None;
        let mut lost = false;
        // First: the files below come from it.
        if let Err(error) = self.restore_index(repo) {
            reason = Some(error.to_string());
            lost = true;
            if let (Some(index), Ok(folder)) = (&self.index, copies.folder()) {
                let _ = std::fs::write(folder.join("index"), index);
            }
        }
        let touched: BTreeSet<Vec<u8>> = self.written.paths().into_iter().collect();
        self.written.forget(|path| copies.paths.contains_key(path));
        if let Err(error) = crate::partial_checkout::roll_back(repo, &self.written) {
            reason.get_or_insert(error.to_string());
        }
        for (path, was) in &copies.paths {
            let full = copies
                .workdir
                .join(crate::worktree_guard::path_from_bytes(path));
            let there = full.symlink_metadata().is_ok();
            let was_there = !matches!(was, Was::Missing { .. });
            if there == was_there && !touched.contains(path) {
                continue;
            }
            if let Err(error) = copies.put_back(path, was) {
                let path = crate::raw_path::display(path).0;
                reason.get_or_insert(format!("{path}: {error}"));
                lost = true;
            }
        }
        self.folders.borrow().put_back();
        let Some(reason) = reason else {
            return Ok(());
        };
        let kept = copies.folder.take().filter(|_| lost);
        Err((reason, kept.map(tempfile::TempDir::keep)))
    }

    /// The index file as it was, under `index.lock` as git writes it.
    fn restore_index(&self, repo: &Repository) -> Result<(), git2::Error> {
        let mut index = repo.index()?;
        let Some(bytes) = &self.index else {
            index.clear()?;
            return index.write();
        };
        crate::index_refresh::replace_index(&repo.path().join("index"), bytes)
            .map_err(|error| git2::Error::from_str(&format!("the index: {error}")))?;
        index.read(true)
    }
}

/// The paths a checkout of `tree` changes, or that it goes over outside a sparse checkout, whose
/// index entry or file isn't HEAD's: ignored files too.
fn changed_locally(
    repo: &Repository,
    tree: &git2::Tree<'_>,
) -> Result<BTreeSet<Vec<u8>>, git2::Error> {
    let mut changed = BTreeSet::new();
    let mut index = repo.index()?;
    index.read(false)?;
    // A file outside a sparse checkout, whose missing file isn't a change, is brought in for
    // the checkout and taken out again (`outside_cone`).
    for path in crate::index_marks::skip_worktree_paths(&index) {
        let rel = crate::worktree_guard::path_from_bytes(&path);
        let entry = index.get_path(&rel, 0).map(|entry| entry.id);
        if entry != tree.get_path(&rel).ok().map(|entry| entry.id()) {
            changed.insert(path);
        }
    }
    let head = repo.head().and_then(|head| head.peel_to_tree()).ok();
    let diff = repo.diff_tree_to_tree(head.as_ref(), Some(tree), None)?;
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(true)
        .recurse_ignored_dirs(true)
        .exclude_submodules(true)
        .disable_pathspec_match(true);
    let mut any = false;
    for delta in diff.deltas() {
        for file in [delta.old_file(), delta.new_file()] {
            if let Some(path) = file.path_bytes() {
                options.pathspec(path);
                any = true;
            }
        }
    }
    // Without a path the status would read the whole work tree.
    if any {
        let statuses = repo.statuses(Some(&mut options))?;
        changed.extend(
            statuses
                .iter()
                .map(|entry| entry.path_bytes().to_vec())
                // A nested repository, which a checkout leaves alone.
                .filter(|path| !path.ends_with(b"/")),
        );
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `main` with `.gitignore` and `l/keep.txt`; the returned tree also has the ignored
    /// `l/x.log` and changes `l/keep.txt`. The work tree has its own `l/x.log`, "mine".
    fn fixture() -> (tempfile::TempDir, Repository, git2::Oid) {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        repo.config()
            .unwrap()
            .set_bool("core.autocrlf", false)
            .unwrap();
        let commit = |files: &[(&str, &str)]| {
            let mut index = repo.index().unwrap();
            for (path, content) in files {
                let full = dir.path().join(path);
                std::fs::create_dir_all(full.parent().unwrap()).unwrap();
                std::fs::write(full, content).unwrap();
                index.add_path(Path::new(path)).unwrap();
            }
            index.write().unwrap();
            index.write_tree().unwrap()
        };
        let base = commit(&[(".gitignore", "*.log\n"), ("l/keep.txt", "keep\n")]);
        let signature = git2::Signature::now("t", "t@example.com").unwrap();
        {
            let tree = repo.find_tree(base).unwrap();
            repo.commit(Some("HEAD"), &signature, &signature, "base", &tree, &[])
                .unwrap();
        }
        let target = commit(&[("l/keep.txt", "theirs\n"), ("l/x.log", "theirs\n")]);
        let head = repo.find_object(repo.head().unwrap().target().unwrap(), None);
        repo.reset(&head.unwrap(), git2::ResetType::Hard, None)
            .unwrap();
        std::fs::write(dir.path().join("l/x.log"), "mine\n").unwrap();
        (dir, repo, target)
    }

    fn check_out(repo: &Repository, tree: git2::Oid) -> BeforeCheckout {
        let tree = repo.find_tree(tree).unwrap();
        let before = BeforeCheckout::of(repo, &tree).unwrap();
        let mut checkout = git2::build::CheckoutBuilder::new();
        let _guard = before.record(repo, &mut checkout);
        before.check_out(repo, &mut checkout).unwrap();
        before
    }

    fn put_back(before: &BeforeCheckout, repo: &Repository) -> crate::branch::BranchError {
        before.put_back(repo, git2::Error::from_str("the ref is locked"))
    }

    fn not_put_back(error: crate::branch::BranchError) -> FilesNotPutBack {
        match error {
            crate::branch::BranchError::FilesNotPutBack(error) => error,
            other => panic!("expected FilesNotPutBack, got {other:?}"),
        }
    }

    fn scratch_folders(repo: &Repository) -> usize {
        std::fs::read_dir(repo.path().join("browsitory")).map_or(0, |entries| entries.count())
    }

    fn read(path: PathBuf) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn everything_comes_back_and_no_copy_is_left() {
        let (dir, repo, target) = fixture();
        let before = check_out(&repo, target);
        assert_eq!(read(dir.path().join("l/x.log")), "theirs\n");
        assert_eq!(scratch_folders(&repo), 1);

        let error = put_back(&before, &repo);
        drop(before);

        assert!(
            matches!(error, crate::branch::BranchError::Git(_)),
            "{error:?}"
        );
        assert_eq!(read(dir.path().join("l/x.log")), "mine\n");
        assert_eq!(read(dir.path().join("l/keep.txt")), "keep\n");
        assert!(repo
            .statuses(None)
            .unwrap()
            .iter()
            .all(|e| e.status().is_ignored()));
        assert_eq!(scratch_folders(&repo), 0);
    }

    /// A checkout that is refused copies nothing.
    #[test]
    fn a_refused_checkout_copies_nothing() {
        let (dir, repo, target) = fixture();
        std::fs::write(dir.path().join("l/keep.txt"), "my edit\n").unwrap();
        let tree = repo.find_tree(target).unwrap();
        let before = BeforeCheckout::of(&repo, &tree).unwrap();
        let mut checkout = git2::build::CheckoutBuilder::new();
        let _guard = before.record(&repo, &mut checkout);

        let refused = before.check_out(&repo, &mut checkout);

        assert_eq!(refused.unwrap_err().code(), git2::ErrorCode::Conflict);
        assert_eq!(scratch_folders(&repo), 0);
        assert_eq!(read(dir.path().join("l/x.log")), "mine\n");
    }

    /// A file that can't be written again keeps its copy, and the error names the folder.
    #[cfg(unix)]
    #[test]
    fn a_file_that_cant_be_put_back_keeps_its_copy() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            assert!(std::env::var_os("CI").is_none(), "running as root on CI");
            eprintln!("SKIP: running as root, who ignores read-only folders");
            return;
        }
        let (dir, repo, target) = fixture();
        let before = check_out(&repo, target);
        let folder = dir.path().join("l");
        let mode = |mode| std::fs::set_permissions(&folder, PermissionsExt::from_mode(mode));
        mode(0o555).unwrap();

        let error = not_put_back(put_back(&before, &repo));
        mode(0o755).unwrap();
        drop(before);

        let kept = error.kept.clone().expect("the copies are kept");
        assert_eq!(read(kept.join("l/x.log")), "mine\n");
        assert!(!kept.join("index").exists(), "the index is back");
        let message = error.to_string();
        assert!(
            message.starts_with("the ref is locked. Putting the files back failed too: "),
            "{message}"
        );
        let saved = format!("What was there is saved in {}.", kept.display());
        assert!(message.ends_with(&saved), "{message}");
    }

    /// An index that can't be written keeps a copy, which holds what was staged.
    #[test]
    fn an_index_that_cant_be_put_back_keeps_its_copy() {
        let (dir, repo, target) = fixture();
        let index = std::fs::read(repo.path().join("index")).unwrap();
        let before = check_out(&repo, target);
        let lock = repo.path().join("index.lock");
        std::fs::write(&lock, "").unwrap();

        let error = not_put_back(put_back(&before, &repo));

        assert!(lock.exists(), "another process's lock is left alone");
        let kept = error.kept.expect("the copies are kept");
        assert_eq!(std::fs::read(kept.join("index")).unwrap(), index);
        assert!(error.restoring.contains("index"), "{}", error.restoring);
        assert_eq!(read(dir.path().join("l/x.log")), "mine\n");
    }

    /// Linux only: other file systems refuse such a name.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_whose_name_cant_be_copied_is_said() {
        use std::os::unix::ffi::OsStrExt;
        let (dir, repo, _) = fixture();
        let name = std::ffi::OsStr::from_bytes(b"\xff.log");
        std::fs::write(dir.path().join(name), "theirs\n").unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new(name)).unwrap();
        let target = index.write_tree().unwrap();
        index.read(true).unwrap();
        std::fs::write(dir.path().join(name), "mine\n").unwrap();
        let before = check_out(&repo, target);

        let error = not_put_back(put_back(&before, &repo));

        assert!(error.restoring.contains("UTF-8"), "{}", error.restoring);
    }

    /// Before the first commit there may be no index at all.
    #[test]
    fn a_repository_without_an_index_gets_an_empty_one() {
        let (dir, repo, target) = fixture();
        repo.set_head("refs/heads/fresh").unwrap();
        std::fs::remove_file(repo.path().join("index")).unwrap();
        for file in [".gitignore", "l/keep.txt", "l/x.log"] {
            std::fs::remove_file(dir.path().join(file)).unwrap();
        }
        std::fs::remove_dir(dir.path().join("l")).unwrap();
        let before = check_out(&repo, target);
        assert!(dir.path().join("l/keep.txt").exists());

        let error = put_back(&before, &repo);

        assert!(
            matches!(error, crate::branch::BranchError::Git(_)),
            "{error:?}"
        );
        assert!(!dir.path().join("l").exists());
        assert_eq!(repo.statuses(None).unwrap().len(), 0);
    }
}
