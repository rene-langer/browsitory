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

use std::collections::{BTreeMap, HashMap};

use git2::{FileMode, Oid, Repository, Tree};

type Version = Option<(Oid, FileMode)>;

/// The staged changes at the paths a checkout changes, sorted by path.
#[derive(Default)]
pub(crate) struct StagedChanges {
    /// The checkout would lose these.
    in_the_way: Vec<Vec<u8>>,
    /// The checkout leaves these alone, index entry and file; with HEAD's version.
    kept: Vec<(Vec<u8>, Version)>,
}

impl StagedChanges {
    /// For a checkout of `target` over HEAD's tree. Reads only.
    pub(crate) fn over(repo: &Repository, target: &Tree<'_>) -> Result<Self, git2::Error> {
        let head = repo.head().and_then(|head| head.peel_to_tree()).ok();
        let diff = repo.diff_tree_to_tree(head.as_ref(), Some(target), None)?;
        // A file that becomes a link is in the diff twice, as deleted and as added.
        let mut changed: BTreeMap<Vec<u8>, (Version, Version)> = BTreeMap::new();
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
        for (path, (old, new)) in changed {
            let entry = indexed.get(path.as_slice()).copied();
            let holds = |version: Version| entry == version.map(|(id, mode)| (id, in_index(mode)));
            if holds(old) {
                continue;
            }
            if !holds(new) {
                staged.in_the_way.push(path);
            } else if new.is_some() {
                staged.kept.push((path, old));
            } else if leaves_untracked_file(repo, &path, &entries)? {
                staged.in_the_way.push(path);
            } else if !takes_the_place(target, &path) {
                staged.kept.push((path, old));
            }
            // Else libgit2 decides: a file and a folder want the same name.
        }
        Ok(staged)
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
        Err(git2::Error::new(
            git2::ErrorCode::Conflict,
            git2::ErrorClass::Checkout,
            format!(
                "your staged changes to {first}{others} would be overwritten; commit or stash \
                 them first"
            ),
        ))
    }

    /// Whether the checkout leaves `path` alone although the target changes it.
    pub(crate) fn keeps(&self, path: &[u8]) -> bool {
        self.kept.iter().any(|(kept, _)| kept == path)
    }

    /// `target` with HEAD's version at each kept path, so libgit2's checkout sees no change
    /// there and touches neither the index entry nor the file.
    pub(crate) fn tree_to_check_out(
        &self,
        repo: &Repository,
        target: &Tree<'_>,
    ) -> Result<Oid, git2::Error> {
        if self.kept.is_empty() {
            return Ok(target.id());
        }
        let mut builder = git2::build::TreeUpdateBuilder::new();
        for (path, head) in &self.kept {
            match head {
                Some((id, mode)) => builder.upsert(path.as_slice(), *id, *mode),
                None => builder.remove(path.as_slice()),
            };
        }
        builder.create_updated(repo, target)
    }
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
                kept: Vec::new(),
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
