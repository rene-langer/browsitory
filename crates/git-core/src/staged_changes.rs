//! What a checkout of a tree over HEAD's does with staged changes, by git's rules
//! (`twoway_merge` in `unpack-trees.c`). libgit2's safe checkout looks only at the work-tree
//! file: a staged change whose file holds what HEAD or the target has is gone without a word
//! (#1548), and one that already is the target's is refused or its file written over.
//!
//! Only paths the checkout changes count, by the index entry there:
//! - HEAD's version: nothing is staged, and libgit2's check of the file decides.
//! - The target's version: git leaves the entry and the file as they are, whatever the file holds.
//! - Anything else refuses the checkout, a staged deletion included.
//! - A staged deletion of a file the target deletes too: the file, if left on disk, refuses the
//!   checkout as an untracked one, and stays as an ignored one.
//!
//! Where a file and a folder want one name (#1551), the files on disk count too: libgit2 removes
//! a folder in place of HEAD's file with everything in it, stops half-way at a folder that has
//! more than HEAD's files, and lets the index have a file and a folder of one name.
//! [`Swaps`] refuses what would be lost, more than git, which drops staged files there.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::ops::Bound;
use std::path::{Path, PathBuf};

use git2::{FileMode, Oid, Repository, Tree};

use crate::kept_submodules::Submodules;

type Version = Option<(Oid, FileMode)>;

/// The paths a checkout changes, each with HEAD's and the target's version.
type Changed = BTreeMap<Vec<u8>, (Version, Version)>;

/// The staged changes at the paths a checkout changes, and the other local changes at a name
/// that is a file on one side and a folder on the other. Sorted by path.
#[derive(Default)]
pub(crate) struct StagedChanges {
    /// The checkout would lose these.
    in_the_way: Vec<Vec<u8>>,
    /// Whether one of `in_the_way` isn't staged.
    unstaged: bool,
    /// Those of `in_the_way` that are an ignored file where the target has a folder.
    ignored: Vec<Vec<u8>>,
    /// The checkout leaves these alone, index entry and file; with HEAD's version.
    kept: Vec<(Vec<u8>, Version)>,
    /// Ignored files in a folder that is `kept` whole in place of HEAD's file.
    beside_kept: Vec<Vec<u8>>,
    /// Names with nothing on disk that the checkout makes a file of a folder, or the reverse:
    /// see [`Self::make_room`].
    bare: Vec<Vec<u8>>,
    /// Folders without a file where the checkout writes one, each after the one it is in.
    empty: Vec<Vec<u8>>,
    /// Submodules only one side has, whose folder stays as it is.
    submodules: Submodules,
}

impl StagedChanges {
    /// Changes in the way, not all of them staged.
    pub(crate) fn in_the_way(paths: BTreeSet<Vec<u8>>) -> Self {
        Self {
            in_the_way: paths.into_iter().collect(),
            unstaged: true,
            ..Self::default()
        }
    }

    /// For a checkout of `target` over HEAD's tree. Reads only.
    pub(crate) fn over(repo: &Repository, target: &Tree<'_>) -> Result<Self, git2::Error> {
        let head = repo.head().and_then(|head| head.peel_to_tree()).ok();
        let diff = repo.diff_tree_to_tree(head.as_ref(), Some(target), None)?;
        // A file that becomes a link is in the diff twice, as deleted and as added.
        let mut changed = Changed::new();
        for delta in diff.deltas() {
            let (old, new) = (delta.old_file(), delta.new_file());
            if let Some(path) = old.path_bytes().filter(|_| !old.id().is_zero()) {
                changed.entry(path.to_vec()).or_default().0 = Some((old.id(), old.mode()));
            }
            if let Some(path) = new.path_bytes().filter(|_| !new.id().is_zero()) {
                changed.entry(path.to_vec()).or_default().1 = Some((new.id(), new.mode()));
            }
        }
        let mut staged = Self::default();
        if changed.is_empty() {
            return Ok(staged);
        }

        let mut index = repo.index()?;
        // Forced: without an index file a plain read would keep what was read before.
        index.read(true)?;
        let entries: Vec<git2::IndexEntry> = index.iter().collect();
        // By the exact name, which a lookup in an index that ignores case doesn't give.
        let indexed: HashMap<&[u8], (Oid, u32)> = entries
            .iter()
            .filter(|entry| (entry.flags >> 12) & 0x3 == 0)
            .map(|entry| (entry.path.as_slice(), (entry.id, entry.mode)))
            .collect();
        let conflicted: BTreeSet<&[u8]> = entries
            .iter()
            .filter(|entry| (entry.flags >> 12) & 0x3 != 0)
            .map(|entry| entry.path.as_slice())
            .collect();
        for (path, &(old, new)) in &changed {
            if conflicted.contains(path.as_slice()) {
                staged.in_the_way.push(path.clone());
                continue;
            }
            let entry = indexed.get(path.as_slice()).copied();
            let holds = |version: Version| entry == version.map(|(id, mode)| (id, in_index(mode)));
            if holds(old) {
                match old {
                    Some((commit, FileMode::Commit))
                        if new.is_none() && !takes_the_place(target, path) =>
                    {
                        staged.submodules.add_gone(path, commit);
                    }
                    _ => {}
                }
                continue;
            }
            let path = path.clone();
            if !holds(new) {
                staged.in_the_way.push(path);
            } else if new.is_some() {
                staged.kept.push((path, old));
            } else if leaves_untracked_file(repo, &path, &entries)? {
                staged.in_the_way.push(path);
            } else if !takes_the_place(target, &path) {
                staged.kept.push((path, old));
            }
            // Else a file and a folder want the same name.
        }
        Swaps::new(repo, target, &changed, &entries).judge(&mut staged)?;
        Ok(staged)
    }

    /// The local changes the checkout would lose, to name them. An ignored file in place of a
    /// folder is left out: stashing doesn't take it away.
    pub(crate) fn named(&self) -> impl Iterator<Item = &Vec<u8>> {
        let ignored = |path: &&Vec<u8>| self.ignored.contains(path);
        self.in_the_way.iter().filter(move |path| !ignored(path))
    }

    /// [`Self::refuse`] for a checkout of the target itself instead of
    /// [`Self::tree_to_check_out`]: libgit2 then replaces a kept folder, ignored files included.
    pub(crate) fn refuse_replacing(&self) -> Result<(), git2::Error> {
        self.refuse()?;
        Self::in_the_way(self.beside_kept.iter().cloned().collect()).refuse()
    }

    /// Before the checkout: an empty folder at each bare name, and no folder left in an empty one.
    /// libgit2 leaves the target's file out where HEAD's folder is gone from disk (a staged
    /// deletion then, #1551), fails on a missing file where the target has a folder, and on
    /// empty folders where it writes a file; over an empty folder it does all three as git. The
    /// folders are put back unless [`Room::keep`] is called.
    pub(crate) fn make_room(&self, repo: &Repository) -> Result<Room, git2::Error> {
        let mut room = Room::default();
        let Some(workdir) = repo.workdir() else {
            return Ok(room);
        };
        for path in &self.bare {
            room.make_folder(workdir, path)?;
        }
        room.remove_all(workdir, &self.empty)?;
        Ok(room)
    }

    /// The submodules the checkout leaves to [`Submodules::finish`].
    pub(crate) fn submodules(&self) -> &Submodules {
        &self.submodules
    }

    /// The refusal of libgit2's safe checkout for a file in its way (class `Checkout`, code
    /// `Conflict`), but naming the files.
    pub(crate) fn refuse(&self) -> Result<(), git2::Error> {
        let Some(first) = self.in_the_way.first() else {
            return Ok(());
        };
        let first = crate::raw_path::display(first).0;
        let others = match self.in_the_way.len() - 1 {
            0 => String::new(),
            1 => " and 1 other file".to_string(),
            n => format!(" and {n} other files"),
        };
        let (changes, way_out) = match self.unstaged {
            false => ("staged", "commit or stash them first"),
            // An ignored file goes neither into a commit nor into a stash.
            true => ("local", "commit, stash or move them first"),
        };
        Err(git2::Error::new(
            git2::ErrorCode::Conflict,
            git2::ErrorClass::Checkout,
            format!("your {changes} changes to {first}{others} would be overwritten; {way_out}"),
        ))
    }

    /// Whether the checkout leaves `path` alone although the target changes it.
    pub(crate) fn keeps(&self, path: &[u8]) -> bool {
        self.submodules.contains(path) || self.kept.iter().any(|(kept, _)| kept == path)
    }

    /// `target` with HEAD's version at each kept path, so libgit2's checkout sees no change
    /// there and touches neither the index entry nor the file. The same for the submodules.
    pub(crate) fn tree_to_check_out(
        &self,
        repo: &Repository,
        target: &Tree<'_>,
    ) -> Result<Oid, git2::Error> {
        if self.kept.is_empty() && self.submodules.is_empty() {
            return Ok(target.id());
        }
        let mut builder = git2::build::TreeUpdateBuilder::new();
        for (path, head) in &self.kept {
            match head {
                Some((id, mode)) => builder.upsert(path.as_slice(), *id, *mode),
                None => builder.remove(path.as_slice()),
            };
        }
        self.submodules.leave_out(&mut builder);
        builder.create_updated(repo, target)
    }
}

/// The folders [`StagedChanges::make_room`] changed.
#[derive(Default)]
pub(crate) struct Folders {
    /// Each after the one it is in.
    made: Vec<PathBuf>,
    /// Each before the one it is in.
    removed: Vec<PathBuf>,
}

impl Folders {
    /// As they were, except where there is a file (again).
    pub(crate) fn put_back(&self) {
        for folder in self.made.iter().rev() {
            let _ = std::fs::remove_dir(folder);
        }
        for folder in self.removed.iter().rev() {
            let _ = std::fs::create_dir(folder);
        }
    }
}

/// Puts [`Folders`] back when it is dropped.
#[derive(Default)]
pub(crate) struct Room(Folders);

impl Room {
    /// Makes the folder `path` and those above it, where nothing is.
    pub(crate) fn make_folder(&mut self, workdir: &Path, path: &[u8]) -> Result<(), git2::Error> {
        for folder in ancestors(path).chain([path]) {
            let folder = workdir.join(crate::worktree_guard::path_from_bytes(folder));
            if folder.symlink_metadata().is_err() {
                std::fs::create_dir(&folder).map_err(os)?;
                self.0.made.push(folder);
            }
        }
        Ok(())
    }

    /// Removes the empty folders `empty`, each after the one it is in.
    pub(crate) fn remove_all(
        &mut self,
        workdir: &Path,
        empty: &[Vec<u8>],
    ) -> Result<(), git2::Error> {
        for path in empty.iter().rev() {
            let folder = workdir.join(crate::worktree_guard::path_from_bytes(path));
            std::fs::remove_dir(&folder).map_err(os)?;
            self.0.removed.push(folder);
        }
        Ok(())
    }

    /// The caller has removed the empty `folder`, and none it is in yet.
    pub(crate) fn removed(&mut self, folder: PathBuf) {
        self.0.removed.push(folder);
    }

    /// After the checkout: whatever is there now stays. Returns the folders, for a checkout that
    /// is undone later.
    pub(crate) fn keep(mut self) -> Folders {
        std::mem::take(&mut self.0)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.0.put_back();
    }
}

/// An I/O error as a libgit2 one of the OS class.
pub(crate) fn os(error: io::Error) -> git2::Error {
    git2::Error::new(
        git2::ErrorCode::GenericError,
        git2::ErrorClass::Os,
        error.to_string(),
    )
}

/// What git sees at a path of the work tree.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum OnDisk {
    Nothing,
    Folder,
    /// A file, a link, or something git doesn't track.
    File,
}

/// Names that are a file on one side (HEAD, the target, the index, the work tree) and a folder
/// on another, at the paths a checkout changes.
struct Swaps<'a> {
    repo: &'a Repository,
    target: &'a Tree<'a>,
    changed: &'a Changed,
    /// Every index entry by its name, folded where names ignore case.
    entries: BTreeMap<Vec<u8>, &'a git2::IndexEntry>,
    folds: bool,
}

impl<'a> Swaps<'a> {
    fn new(
        repo: &'a Repository,
        target: &'a Tree<'a>,
        changed: &'a Changed,
        entries: &'a [git2::IndexEntry],
    ) -> Self {
        let folds = crate::worktree_guard::try_folds_case(repo).unwrap_or(false);
        let mut swaps = Self {
            repo,
            target,
            changed,
            entries: BTreeMap::new(),
            folds,
        };
        swaps.entries = entries
            .iter()
            .map(|entry| (swaps.name(&entry.path), entry))
            .collect();
        swaps
    }

    fn name(&self, path: &[u8]) -> Vec<u8> {
        match self.folds {
            true => path.to_ascii_lowercase(),
            false => path.to_vec(),
        }
    }

    /// The changed paths in the folder `path`.
    fn changed_below(
        &self,
        path: &[u8],
    ) -> impl Iterator<Item = (&'a Vec<u8>, &'a (Version, Version))> {
        below(self.changed, path)
    }

    fn judge(&self, staged: &mut StagedChanges) -> Result<(), git2::Error> {
        let kept: BTreeSet<Vec<u8>> = staged.kept.iter().map(|(path, _)| path.clone()).collect();
        let mut in_the_way: BTreeSet<Vec<u8>> = staged.in_the_way.drain(..).collect();
        for (path, (_, new)) in self.changed {
            if new.is_none() {
                continue;
            }
            // The index can't have the target's file beside other files in a folder of its
            // name, nor the target's folder beside a file.
            let folder = below(&self.entries, &self.name(path)).map(|(_, entry)| *entry);
            let above =
                ancestors(path).filter_map(|above| self.entries.get(&self.name(above)).copied());
            let staged_there = folder
                .chain(above)
                .filter(|entry| self.is_staged_beside(entry));
            in_the_way.extend(staged_there.map(|entry| entry.path.clone()));
        }
        let Some(workdir) = self.repo.workdir() else {
            staged.in_the_way = in_the_way.into_iter().collect();
            return Ok(());
        };

        let mut are_staged = in_the_way.clone();
        let mut replaced = Vec::new();
        for (path, (old, new)) in self.changed {
            if kept.contains(path) {
                continue;
            }
            if let Some(file) = self.file_above(workdir, path) {
                if self.is_ignored(file)? {
                    staged.ignored.push(file.to_vec());
                }
                in_the_way.insert(file.to_vec());
                continue;
            }
            let is_file = |version: &Version| version.is_some_and(is_blob);
            let heads_folder = self.changed_below(path).any(|(_, (old, _))| old.is_some());
            let targets_folder = self.changed_below(path).any(|(_, (_, new))| new.is_some());
            match on_disk(workdir, path) {
                OnDisk::File => continue,
                OnDisk::Nothing => {
                    let all_kept = self
                        .changed_below(path)
                        .all(|(path, _)| kept.contains(path));
                    match old.zip(*new) {
                        // A link that becomes a file, or the reverse: a deleted one is a local
                        // change, as any deleted file the target changes. libgit2 refuses those.
                        Some((old, new)) if is_blob(old) && is_blob(new) => {
                            if is_link(old) != is_link(new) && !self.is_outside_sparse(path) {
                                in_the_way.insert(path.clone());
                            }
                        }
                        // A submodule and a file.
                        Some(_) => staged.bare.push(path.clone()),
                        // A folder and a file.
                        None if !all_kept => staged.bare.push(path.clone()),
                        None => {}
                    }
                    continue;
                }
                OnDisk::Folder => {}
            }
            let inside = Contents::of(workdir, path)?;
            if is_file(new) {
                staged.empty.extend(inside.empty);
            }
            if new.is_some() && heads_folder {
                // libgit2 deletes HEAD's files, and can't write the target's while others are
                // there.
                let heads: BTreeSet<Vec<u8>> = self
                    .changed_below(path)
                    .filter(|(_, (old, _))| old.is_some())
                    .map(|(path, _)| self.name(path))
                    .collect();
                let others = inside.files.into_iter();
                in_the_way.extend(others.filter(|file| !heads.contains(&self.name(file))));
            } else if is_file(new) || new.is_some() && is_file(old) {
                for file in inside.files {
                    // An ignored one may go for a file the target adds, as in git.
                    if old.is_some() || !self.is_ignored(&file)? {
                        in_the_way.insert(file);
                    }
                }
            } else if targets_folder && is_file(old) {
                let folder = self.folder_in_place(workdir, path, inside.files, &kept)?;
                are_staged.extend(folder.staged.iter().cloned());
                in_the_way.extend(folder.staged);
                in_the_way.extend(folder.in_the_way);
                staged.beside_kept.extend(folder.beside);
                if !folder.kept {
                    replaced.push(path.clone());
                }
            } else if targets_folder {
                // A submodule: libgit2 removes it, its own repository too if it is in there.
                match inside.files == [[path.as_slice(), b"/"].concat()] {
                    true if is_clean_submodule(workdir, path, None) => {}
                    true => {
                        in_the_way.insert(path.clone());
                    }
                    false => in_the_way.extend(inside.files),
                }
            } else if let (None, Some((commit, FileMode::Commit)), false) =
                (old, *new, heads_folder)
            {
                staged.submodules.add_target(path, commit);
            } else if is_file(old) && !inside.files.is_empty() {
                // The target has nothing there. libgit2 leaves the folder alone, but the index
                // entry too.
                if self.entries.contains_key(&self.name(path)) {
                    in_the_way.insert(path.clone());
                }
            }
        }
        staged.unstaged = in_the_way != are_staged;
        staged.in_the_way = in_the_way.into_iter().collect();
        staged
            .kept
            .retain(|(path, _)| !replaced.iter().any(|folder| is_below(path, folder)));
        Ok(())
    }

    /// Whether `entry` is a staged new file. Not at a changed path: [`StagedChanges::over`] has
    /// judged that one.
    fn is_staged_beside(&self, entry: &git2::IndexEntry) -> bool {
        if self.changed.contains_key(&entry.path) {
            return false;
        }
        // HEAD and the target may both have it, where names only fold to the same one.
        let path = crate::worktree_guard::path_from_bytes(&entry.path);
        let both = self.target.get_path(&path).ok();
        !both.is_some_and(|both| (both.id(), both.filemode() as u32) == (entry.id, entry.mode))
    }

    /// Whether the file is missing because a sparse checkout leaves it out.
    fn is_outside_sparse(&self, path: &[u8]) -> bool {
        let entry = self.entries.get(&self.name(path));
        entry.is_some_and(|entry| entry.flags_extended & crate::index_marks::SKIP_WORKTREE != 0)
    }

    fn is_ignored(&self, path: &[u8]) -> Result<bool, git2::Error> {
        self.repo
            .is_path_ignored(crate::worktree_guard::path_from_bytes(path))
    }

    /// A file that is neither HEAD's nor the target's nor in the index, where `path` needs a
    /// folder: libgit2 writes over it, or deletes it, once it has passed it at another path of
    /// that folder.
    fn file_above<'p>(&self, workdir: &Path, path: &'p [u8]) -> Option<&'p [u8]> {
        for above in ancestors(path) {
            match on_disk(workdir, above) {
                OnDisk::Folder => {}
                OnDisk::File
                    if !self.changed.contains_key(above)
                        && !self.entries.contains_key(&self.name(above)) =>
                {
                    return Some(above);
                }
                _ => return None,
            }
        }
        None
    }

    /// A folder on disk at `path`, where HEAD has a file and the target a folder. libgit2 removes
    /// it with all that is in it and writes the target's files.
    fn folder_in_place(
        &self,
        workdir: &Path,
        path: &[u8],
        files: Vec<Vec<u8>>,
        kept: &BTreeSet<Vec<u8>>,
    ) -> Result<FolderInPlace, git2::Error> {
        let mut folder = FolderInPlace::default();
        let staged = below(&self.entries, &self.name(path));
        for (_, entry) in staged {
            if self.is_staged_beside(entry) {
                folder.staged.push(entry.path.clone());
            }
        }
        let config = crate::undo::worktree_config(self.repo)
            .map_err(|error| git2::Error::from_str(&error.to_string()))?;
        let mut ignored = Vec::new();
        let mut present = 0;
        for file in files {
            let target = self.changed.get(&file).and_then(|(_, new)| *new);
            if let Some((id, mode)) = target {
                let mode = in_index(mode);
                let name = String::from_utf8_lossy(&file);
                let previous = Some(mode);
                let there = crate::stash::worktree_blob::<Failure>(
                    self.repo, workdir, &name, &config, previous,
                )
                .map_err(|failure| failure.0)?;
                if there == Some((id, mode)) {
                    present += 1;
                    continue;
                }
            } else if self.is_ignored(&file)? {
                ignored.push(file);
                continue;
            }
            folder.in_the_way.push(file);
        }
        folder.kept = self
            .changed_below(path)
            .all(|(path, _)| kept.contains(path))
            && present == self.changed_below(path).count();
        match folder.kept {
            true => folder.beside = ignored,
            false => folder.in_the_way.extend(ignored),
        }
        Ok(folder)
    }
}

/// Whether the submodule at `path` can be deleted without a loss: its repository is elsewhere,
/// and so are those of its own submodules, and no file isn't in the commit it is at. That is
/// `recorded`, if given; libgit2 checks it otherwise.
pub(crate) fn is_clean_submodule(workdir: &Path, path: &[u8], recorded: Option<Oid>) -> bool {
    let folder = workdir.join(crate::worktree_guard::path_from_bytes(path));
    let mut options = git2::StatusOptions::new();
    options.include_untracked(true).include_ignored(true);
    folder.join(".git").is_file()
        && Repository::open(&folder).is_ok_and(|submodule| {
            let head = submodule.head().ok().and_then(|head| head.target());
            let nested = submodule.index().map(|index| {
                index.iter().any(|entry| {
                    entry.mode == crate::kept_submodules::GITLINK
                        && Contents::of(&folder, &entry.path)
                            .is_ok_and(|inside| !inside.files.is_empty())
                })
            });
            let statuses = submodule.statuses(Some(&mut options));
            (recorded.is_none() || recorded == head)
                && nested.is_ok_and(|nested| !nested)
                && statuses.is_ok_and(|statuses| statuses.is_empty())
        })
}

/// See [`Swaps::folder_in_place`].
#[derive(Default)]
struct FolderInPlace {
    /// Every target file is staged and there: nothing to do.
    kept: bool,
    /// Staged, and not the target's.
    staged: Vec<Vec<u8>>,
    /// The other files the target has not, or another version of.
    in_the_way: Vec<Vec<u8>>,
    /// Ignored files in a folder that is kept.
    beside: Vec<Vec<u8>>,
}

/// `worktree_blob`'s error type.
struct Failure(git2::Error);

impl From<git2::Error> for Failure {
    fn from(error: git2::Error) -> Self {
        Self(error)
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self(os(error))
    }
}

/// The folders `path` is in, from the outermost.
pub(crate) fn ancestors(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    let slashes = path.iter().enumerate().filter(|(_, byte)| **byte == b'/');
    slashes.map(|(at, _)| &path[..at])
}

fn is_below(path: &[u8], folder: &[u8]) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.first() == Some(&b'/'))
}

/// The entries of `map` whose path is in `folder`.
pub(crate) fn below<'m, T>(
    map: &'m BTreeMap<Vec<u8>, T>,
    folder: &[u8],
) -> impl Iterator<Item = (&'m Vec<u8>, &'m T)> {
    let prefix = [folder, b"/"].concat();
    let from = (Bound::Excluded(prefix.clone()), Bound::Unbounded);
    map.range::<Vec<u8>, _>(from)
        .take_while(move |(path, _)| path.starts_with(&prefix))
}

pub(crate) fn on_disk(workdir: &Path, path: &[u8]) -> OnDisk {
    let full = workdir.join(crate::worktree_guard::path_from_bytes(path));
    match full.symlink_metadata() {
        Ok(meta) if meta.is_dir() => OnDisk::Folder,
        Ok(_) => OnDisk::File,
        Err(_) => OnDisk::Nothing,
    }
}

/// What a folder of the work tree holds, by its path there.
pub(crate) struct Contents {
    /// A nested repository is one entry, with a `/` at the end as in a status.
    pub(crate) files: Vec<Vec<u8>>,
    /// The folders in it without a file, each after the one it is in.
    pub(crate) empty: Vec<Vec<u8>>,
}

impl Contents {
    pub(crate) fn of(workdir: &Path, folder: &[u8]) -> Result<Self, git2::Error> {
        let mut files = Vec::new();
        let mut folders = BTreeSet::new();
        let mut to_read = vec![folder.to_vec()];
        while let Some(folder) = to_read.pop() {
            let full = workdir.join(crate::worktree_guard::path_from_bytes(&folder));
            if full.join(".git").symlink_metadata().is_ok() {
                files.push([&folder[..], b"/"].concat());
                continue;
            }
            for entry in std::fs::read_dir(full).map_err(os)? {
                let entry = entry.map_err(os)?;
                let path = [&folder[..], b"/", &name_bytes(&entry.file_name())].concat();
                match entry.file_type().map_err(os)?.is_dir() {
                    true => {
                        folders.insert(path.clone());
                        to_read.push(path);
                    }
                    false => files.push(path),
                }
            }
        }
        for file in &files {
            for above in ancestors(file) {
                folders.remove(above);
            }
        }
        let empty = folders.into_iter().collect();
        Ok(Self { files, empty })
    }
}

fn is_link((_, mode): (Oid, FileMode)) -> bool {
    mode == FileMode::Link
}

/// Whether it is a file or a link, not a submodule.
fn is_blob((_, mode): (Oid, FileMode)) -> bool {
    mode != FileMode::Commit
}

#[cfg(unix)]
fn name_bytes(name: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    name.as_bytes().to_vec()
}

#[cfg(not(unix))]
fn name_bytes(name: &std::ffi::OsStr) -> Vec<u8> {
    name.to_string_lossy().into_owned().into_bytes()
}

/// The mode an index entry has for a tree's `mode`: old trees may hold 100664.
fn in_index(mode: FileMode) -> u32 {
    match mode {
        FileMode::BlobGroupWritable => FileMode::Blob.into(),
        mode => mode.into(),
    }
}

/// Whether the staged deletion of `path`, which the target deletes too, left its file, neither
/// tracked nor ignored now. A file in place of its folder counts, as it does for git.
fn leaves_untracked_file(
    repo: &Repository,
    path: &[u8],
    entries: &[git2::IndexEntry],
) -> Result<bool, git2::Error> {
    let rel = crate::worktree_guard::path_from_bytes(path);
    let Some(workdir) = repo.workdir() else {
        return Ok(false);
    };
    let left = match workdir.join(&rel).symlink_metadata() {
        Ok(meta) => !meta.is_dir(),
        Err(_) => rel.to_str().is_some_and(|rel| {
            crate::worktree_guard::file_in_place_of_folder(workdir, rel)
                .is_ok_and(|file| file.is_some())
        }),
    };
    if !left || repo.is_path_ignored(&rel)? {
        return Ok(false);
    }
    // After a staged rename that only changes the case, it is the renamed file.
    let renamed = crate::worktree_guard::try_folds_case(repo).unwrap_or(false)
        && entries
            .iter()
            .any(|entry| entry.path.eq_ignore_ascii_case(path));
    Ok(!renamed)
}

/// Whether `target` has a folder at `path`, or a file at a folder on the way to it.
fn takes_the_place(target: &Tree<'_>, path: &[u8]) -> bool {
    crate::worktree_guard::path_from_bytes(path)
        .ancestors()
        .filter(|ancestor| !ancestor.as_os_str().is_empty())
        .enumerate()
        .any(|(up, ancestor)| {
            target
                .get_path(ancestor)
                .is_ok_and(|entry| up == 0 || entry.kind() != Some(git2::ObjectType::Tree))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: u32 = 0o100644;

    fn repo() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        (dir, repo)
    }

    fn entry(repo: &Repository, path: &str, content: &str, stage: u16) -> git2::IndexEntry {
        git2::IndexEntry {
            ctime: git2::IndexTime::new(0, 0),
            mtime: git2::IndexTime::new(0, 0),
            dev: 0,
            ino: 0,
            mode: FILE,
            uid: 0,
            gid: 0,
            file_size: 0,
            id: repo.blob(content.as_bytes()).unwrap(),
            flags: stage << 12,
            flags_extended: 0,
            path: path.as_bytes().to_vec(),
        }
    }

    fn tree<'r>(repo: &'r Repository, files: &[(&str, &str)]) -> Tree<'r> {
        let mut index = git2::Index::new().unwrap();
        for (path, content) in files {
            index.add(&entry(repo, path, content, 0)).unwrap();
        }
        repo.find_tree(index.write_tree_to(repo).unwrap()).unwrap()
    }

    /// HEAD at a commit of `files`, with an index of `entries`.
    fn at(repo: &Repository, files: &[(&str, &str)], entries: &[git2::IndexEntry]) {
        let signature = git2::Signature::now("t", "t@example.com").unwrap();
        let tree = tree(repo, files);
        repo.commit(Some("HEAD"), &signature, &signature, "base", &tree, &[])
            .unwrap();
        let mut index = repo.index().unwrap();
        for entry in entries {
            index.add(entry).unwrap();
        }
        index.write().unwrap();
    }

    #[test]
    fn the_refusal_names_the_first_file_and_counts_the_others() {
        let message = |paths: &[&str]| {
            let staged = StagedChanges {
                in_the_way: paths.iter().map(|path| path.as_bytes().to_vec()).collect(),
                ..StagedChanges::default()
            };
            let error = staged.refuse().unwrap_err();
            assert_eq!(error.code(), git2::ErrorCode::Conflict);
            assert_eq!(error.class(), git2::ErrorClass::Checkout);
            error.message().to_string()
        };
        let end = "would be overwritten; commit or stash them first";
        assert_eq!(message(&["a"]), format!("your staged changes to a {end}"));
        assert_eq!(
            message(&["a", "b"]),
            format!("your staged changes to a and 1 other file {end}")
        );
        assert_eq!(
            message(&["a", "b", "c"]),
            format!("your staged changes to a and 2 other files {end}")
        );
        assert!(StagedChanges::default().refuse().is_ok());
    }

    /// The sides of a conflict are no staged version of the file: git refuses any switch then.
    #[test]
    fn a_conflicted_file_the_target_changes_is_in_the_way() {
        let (_dir, repo) = repo();
        let sides = [(1, "old\n"), (2, "ours\n"), (3, "theirs\n")];
        let sides = sides.map(|(stage, content)| entry(&repo, "a.txt", content, stage));
        at(&repo, &[("a.txt", "theirs\n")], &sides);

        let staged = StagedChanges::over(&repo, &tree(&repo, &[("a.txt", "target\n")])).unwrap();

        assert_eq!(staged.in_the_way, [b"a.txt".to_vec()]);
    }

    /// HEAD deleted the file, theirs changed it: HEAD has no version, as the index's stage 0.
    #[test]
    fn a_conflicted_file_only_the_target_has_is_in_the_way() {
        let (_dir, repo) = repo();
        let sides = [(1, "old\n"), (3, "theirs\n")];
        let sides = sides.map(|(stage, content)| entry(&repo, "a.txt", content, stage));
        at(&repo, &[], &sides);

        let staged = StagedChanges::over(&repo, &tree(&repo, &[("a.txt", "theirs\n")])).unwrap();

        assert_eq!(staged.in_the_way, [b"a.txt".to_vec()]);
    }

    /// Old trees may hold the mode 100664, which an index entry never has.
    #[test]
    fn a_group_writable_file_in_an_old_tree_is_no_staged_change() {
        assert_eq!(in_index(FileMode::BlobGroupWritable), FILE);
        assert_eq!(in_index(FileMode::Blob), FILE);
        assert_eq!(in_index(FileMode::BlobExecutable), 0o100755);
        assert_eq!(in_index(FileMode::Commit), 0o160000);
    }

    #[test]
    fn a_file_or_folder_of_the_target_takes_the_place_of_a_deleted_path() {
        let (_dir, repo) = repo();
        let target = tree(&repo, &[("file", ""), ("folder/f", ""), ("deep/er/f", "")]);
        let takes = |path: &str| takes_the_place(&target, path.as_bytes());
        assert!(takes("folder"));
        assert!(takes("file/gone"));
        assert!(takes("file/deep/gone"));
        assert!(takes("deep/er/f/gone"));
        assert!(!takes("gone"));
        assert!(!takes("folder/gone"));
        assert!(!takes("deep/er/gone"));
        assert!(!takes("gone/f"));
    }

    /// Where names fold, the file still there belongs to the renamed entry.
    #[test]
    fn a_file_left_by_a_case_only_rename_is_not_untracked_where_case_folds() {
        let (dir, repo) = repo();
        std::fs::write(dir.path().join("README"), "r\n").unwrap();
        std::fs::write(dir.path().join("other"), "o\n").unwrap();
        let renamed = [entry(&repo, "readme", "r\n", 0)];
        let left = |path: &str| leaves_untracked_file(&repo, path.as_bytes(), &renamed).unwrap();
        let folds = |on| {
            let mut config = repo.config().unwrap();
            config.set_bool("core.ignorecase", on).unwrap();
        };
        folds(true);
        assert!(!left("README"));
        assert!(left("other"));
        assert!(!left("gone"));
        assert!(!left("gone/f"));
        if cfg!(target_os = "linux") {
            folds(false);
            assert!(left("README"));
        }
    }
}
