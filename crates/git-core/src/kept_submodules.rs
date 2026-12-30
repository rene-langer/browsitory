//! The folders of submodules around a checkout (#1557). git never writes or deletes anything in
//! one (without `submodule.recurse`): a submodule the target doesn't have leaves the index, and
//! its folder stays, untracked, unless it is empty; one the target adds takes the folder that is
//! there as it is. libgit2 removes the folder in the first case, with the repository and the
//! ignored files in it (a forced checkout, and a merge that lets conflicts pass, whatever it
//! holds), and refuses in the second one; a forced checkout replaces the folder.
//!
//! So libgit2's checkout is kept from these paths ([`Submodules::limit`], or a tree without the
//! change), and [`Submodules::finish`] does git's part after it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use git2::{FileMode, ObjectType, Oid, Repository, Tree};

use crate::staged_changes::{ancestors, on_disk, Contents, OnDisk, Room, StagedChanges};
use crate::worktree_guard::path_from_bytes;

pub(crate) const GITLINK: u32 = 0o160000;

/// The submodules a checkout leaves to [`Submodules::finish`].
#[derive(Default)]
pub(crate) struct Submodules {
    /// Those the target doesn't have, with the commit HEAD or the index has.
    gone: BTreeMap<Vec<u8>, Oid>,
    /// Those the target has, with the commit of each of its index entries by stage: one, or the
    /// sides of a conflict.
    set: BTreeMap<Vec<u8>, Vec<(u16, Oid)>>,
}

impl Submodules {
    pub(crate) fn add_gone(&mut self, path: &[u8], commit: Oid) {
        self.gone.insert(path.to_vec(), commit);
    }

    /// The target has the submodule at `commit`.
    pub(crate) fn add_target(&mut self, path: &[u8], commit: Oid) {
        self.set.insert(path.to_vec(), vec![(0, commit)]);
    }

    fn add_sides(&mut self, path: &[u8], sides: &[(u16, git2::IndexEntry)]) {
        let sides = sides.iter().map(|(stage, side)| (*stage, side.id));
        self.set.insert(path.to_vec(), sides.collect());
    }

    /// Only those at a path for which `keep` is true.
    pub(crate) fn retain(&mut self, keep: impl Fn(&[u8]) -> bool) {
        self.gone.retain(|path, _| keep(path));
        self.set.retain(|path, _| keep(path));
    }

    pub(crate) fn contains(&self, path: &[u8]) -> bool {
        self.gone.contains_key(path) || self.set.contains_key(path)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.gone.is_empty() && self.set.is_empty()
    }

    /// Changes `builder`, which makes a tree from the target's, so a checkout of it over HEAD's
    /// tree sees no change at these paths. For submodules only one of the two trees has.
    pub(crate) fn leave_out(&self, builder: &mut git2::build::TreeUpdateBuilder) {
        for (path, commit) in &self.gone {
            builder.upsert(path.as_slice(), *commit, FileMode::Commit);
        }
        for path in self.set.keys() {
            builder.remove(path.as_slice());
        }
    }

    /// Limits the checkout `builder` configures to every other path of HEAD, the index and
    /// `target`.
    pub(crate) fn limit(
        &self,
        repo: &Repository,
        target: &git2::Index,
        builder: &mut git2::build::CheckoutBuilder<'_>,
    ) -> Result<(), git2::Error> {
        if self.is_empty() {
            return Ok(());
        }
        builder.disable_pathspec_match(true);
        // No path at all would mean every path.
        builder.path(".git");
        for path in crate::index_marks::paths_in_except(repo, target, |path| self.contains(path))? {
            builder.path(path);
        }
        Ok(())
    }

    /// After the checkout: the index as the target has it at these paths, no empty folder left
    /// where a submodule went, and one where the target has a submodule and nothing is. `room`
    /// records the folders.
    pub(crate) fn finish(&self, repo: &Repository, room: &mut Room) -> Result<(), git2::Error> {
        if self.is_empty() {
            return Ok(());
        }
        let mut index = repo.index()?;
        for path in self.gone.keys().chain(self.set.keys()) {
            let path = path_from_bytes(path);
            for stage in 0..=3 {
                if index.get_path(&path, stage).is_some() {
                    index.remove(&path, stage)?;
                }
            }
        }
        for (path, sides) in &self.set {
            for (stage, commit) in sides {
                index.add(&entry(path, *stage, *commit))?;
            }
        }
        if let Err(error) = index.write() {
            // The handle is the repository's: a later write elsewhere would save the change.
            let _ = index.read(true);
            return Err(error);
        }
        self.folders(repo, room, &[])
    }

    /// [`Self::finish`] without the index, for a caller that writes it whole. No folder is made
    /// at the paths `outside` a sparse checkout.
    pub(crate) fn finish_folders(
        &self,
        repo: &Repository,
        outside: &[Vec<u8>],
    ) -> Result<(), git2::Error> {
        let mut room = Room::default();
        self.folders(repo, &mut room, outside)?;
        room.keep();
        Ok(())
    }

    fn folders(
        &self,
        repo: &Repository,
        room: &mut Room,
        outside: &[Vec<u8>],
    ) -> Result<(), git2::Error> {
        let Some(workdir) = repo.workdir() else {
            return Ok(());
        };
        for path in self.gone.keys() {
            remove_empty(workdir, path, room);
        }
        for path in self.set.keys() {
            if on_disk(workdir, path) == OnDisk::Nothing && !outside.contains(path) {
                room.make_folder(workdir, path)?;
            }
        }
        Ok(())
    }
}

/// Removes the folder `path` if it is empty, and then those above it that are; never through a
/// link.
fn remove_empty(workdir: &Path, path: &[u8], room: &mut Room) {
    let rel = path_from_bytes(path);
    if crate::worktree_guard::refuse_linked_path(workdir, &rel).is_err() {
        return;
    }
    for folder in rel.ancestors().filter(|rel| !rel.as_os_str().is_empty()) {
        let full = workdir.join(folder);
        if full.symlink_metadata().is_err() {
            continue;
        }
        // A folder that isn't empty stays, and so do those it is in.
        if std::fs::remove_dir(&full).is_err() {
            return;
        }
        room.removed(full);
    }
}

fn entry(path: &[u8], stage: u16, commit: Oid) -> git2::IndexEntry {
    git2::IndexEntry {
        ctime: git2::IndexTime::new(0, 0),
        mtime: git2::IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode: GITLINK,
        uid: 0,
        gid: 0,
        file_size: 0,
        id: commit,
        flags: stage << 12,
        flags_extended: 0,
        path: path.to_vec(),
    }
}

/// Before a forced checkout of `tree`: every submodule of HEAD, the index and `tree`, whether it
/// changes or not. Not where the target has a file or a folder of that name, nor where a file is
/// in the submodule's place: libgit2 replaces those, as git does.
pub(crate) fn around_forced(repo: &Repository, tree: &Tree<'_>) -> Result<Submodules, git2::Error> {
    let mut submodules = Submodules::default();
    let Some(workdir) = repo.workdir() else {
        return Ok(submodules);
    };
    let mut target = git2::Index::new()?;
    target.read_tree(tree)?;
    let mut head = git2::Index::new()?;
    if let Ok(tree) = repo.head().and_then(|head| head.peel_to_tree()) {
        head.read_tree(&tree)?;
    }
    let mut index = repo.index()?;
    index.read(false)?;
    let left_alone = |entry: &git2::IndexEntry| {
        entry.mode == GITLINK && on_disk(workdir, &entry.path) != OnDisk::File
    };
    for entry in head.iter().chain(index.iter()).filter(left_alone) {
        if !has_anything_at(&target, &entry.path) {
            submodules.add_gone(&entry.path, entry.id);
        }
    }
    for entry in target.iter().filter(left_alone) {
        submodules.add_target(&entry.path, entry.id);
    }
    Ok(submodules)
}

/// Whether `index` has a file or submodule at `path` or a folder above it, or anything in it.
fn has_anything_at(index: &git2::Index, path: &[u8]) -> bool {
    has_folder(index, path)
        || ancestors(path)
            .chain([path])
            .any(|path| !sides(index, path).is_empty())
}

fn has_folder(index: &git2::Index, path: &[u8]) -> bool {
    index.find_prefix([path, b"/"].concat()).is_ok()
}

/// The entries of `index` at `path`, by stage: one, or the sides of a conflict.
fn sides(index: &git2::Index, path: &[u8]) -> Vec<(u16, git2::IndexEntry)> {
    let path = path_from_bytes(path);
    (0..=3)
        .filter_map(|stage| Some((stage, index.get_path(&path, i32::from(stage))?)))
        .collect()
}

/// The checkout of a merge's result (a merge, squash, cherry-pick, revert, rebase step) as
/// libgit2 makes it, with what it does unlike git taken care of: the submodules, and the empty
/// folders where the result has a file (#1556), at which it stops half-way.
#[derive(Default)]
pub(crate) struct MergeCheckout {
    submodules: Submodules,
    /// Folders without a file where the checkout writes one, each after the one it is in.
    empty: Vec<Vec<u8>>,
}

impl MergeCheckout {
    /// For `merged`, a merge into HEAD. Refuses, like a switch, where the result has a file and
    /// the work tree a folder with files HEAD doesn't have, or where a submodule's folder with
    /// something in it becomes a file or an ordinary folder. Reads only.
    pub(crate) fn of(repo: &Repository, merged: &git2::Index) -> Result<Self, git2::Error> {
        let mut checkout = Self::default();
        let Some(workdir) = repo.workdir() else {
            return Ok(checkout);
        };
        let head = repo.head()?.peel_to_tree()?;
        let in_head = |path: &[u8]| head.get_path(&path_from_bytes(path)).ok();
        let mut changed = BTreeSet::new();
        for delta in repo
            .diff_tree_to_index(Some(&head), Some(merged), None)?
            .deltas()
        {
            for file in [delta.old_file(), delta.new_file()] {
                changed.extend(file.path_bytes().map(<[u8]>::to_vec));
            }
        }
        for conflict in merged.conflicts()?.flatten() {
            let sides = [conflict.ancestor, conflict.our, conflict.their];
            changed.extend(sides.into_iter().flatten().map(|side| side.path));
        }
        let mut in_the_way = BTreeSet::new();
        for path in changed {
            let old = in_head(&path);
            let new = sides(merged, &path);
            let old_submodule = old
                .as_ref()
                .filter(|old| old.kind() == Some(ObjectType::Commit))
                .map(|old| old.id());
            let on_disk = on_disk(workdir, &path);
            match old_submodule {
                Some(commit) if !has_anything_at(merged, &path) => {
                    checkout.submodules.add_gone(&path, commit);
                    continue;
                }
                Some(_) if !new.is_empty() && new.iter().all(|(_, new)| new.mode == GITLINK) => {
                    // Without a conflict it moved: libgit2 changes only the index, as git.
                    if new.len() > 1 {
                        checkout.submodules.add_sides(&path, &new);
                    }
                    continue;
                }
                Some(commit) if on_disk == OnDisk::Folder => {
                    let replaced = has_folder(merged, &path)
                        && crate::staged_changes::is_clean_submodule(workdir, &path, Some(commit));
                    if !replaced && !Contents::of(workdir, &path)?.files.is_empty() {
                        in_the_way.insert(path.clone());
                    }
                }
                _ => {}
            }
            // A side of a conflict where the result has a folder is written under another name.
            if on_disk != OnDisk::Folder || new.is_empty() || has_folder(merged, &path) {
                continue;
            }
            if new.iter().any(|(_, new)| new.mode == GITLINK) {
                if old.is_none() {
                    checkout.submodules.add_sides(&path, &new);
                }
                continue;
            }
            let inside = Contents::of(workdir, &path)?;
            // libgit2 removes the empty folder of a submodule, and refuses over a missing one.
            let empty = inside.empty.into_iter();
            checkout.empty.extend(empty.filter(|path| {
                in_head(path).is_none_or(|entry| entry.kind() != Some(ObjectType::Commit))
            }));
            // HEAD's own files go with the folder. A repository has a `/` at the end.
            for file in inside.files {
                match file.strip_suffix(b"/") {
                    Some(repository) => in_the_way.insert(repository.to_vec()),
                    None if in_head(&file).is_none() => in_the_way.insert(file),
                    None => false,
                };
            }
        }
        StagedChanges::in_the_way(in_the_way).refuse()?;
        Ok(checkout)
    }

    /// Whether `path` is a submodule whose folder stays as it is.
    pub(crate) fn leaves_out(&self, path: &[u8]) -> bool {
        self.submodules.contains(path)
    }

    /// Makes libgit2's checkout of `merged`, which `builder` configures, leave the submodules out.
    pub(crate) fn limit(
        &self,
        repo: &Repository,
        merged: &git2::Index,
        builder: &mut git2::build::CheckoutBuilder<'_>,
    ) -> Result<(), git2::Error> {
        self.submodules.limit(repo, merged, builder)
    }

    /// After [`Self::limit`], for a checkout that also writes `tree`'s files.
    pub(crate) fn limit_also(
        &self,
        tree: &Tree<'_>,
        builder: &mut git2::build::CheckoutBuilder<'_>,
    ) -> Result<(), git2::Error> {
        if !self.submodules.is_empty() {
            let mut files = git2::Index::new()?;
            files.read_tree(tree)?;
            for entry in files.iter() {
                builder.path(entry.path);
            }
        }
        Ok(())
    }

    /// Runs `checkout`: the empty folders removed before it, the submodules finished after it.
    /// When either fails, the folders come back.
    pub(crate) fn run(
        &self,
        repo: &Repository,
        checkout: impl FnOnce() -> Result<(), git2::Error>,
    ) -> Result<(), git2::Error> {
        let mut room = Room::default();
        if let Some(workdir) = repo.workdir() {
            // libgit2 takes a missing folder for a local deletion, and refuses.
            for path in self.submodules.gone.keys() {
                if on_disk(workdir, path) == OnDisk::Nothing {
                    room.make_folder(workdir, path)?;
                }
            }
            room.remove_all(workdir, &self.empty)?;
        }
        checkout()?;
        self.submodules.finish(repo, &mut room)?;
        room.keep();
        Ok(())
    }
}
