use std::path::{Component, Path};

use thiserror::Error;

use crate::diff::{working_diff_options, HunkOptions};
use crate::line_patch::{self, Direction, FileRef, HunkRef, LinePatchError, PatchLine};
use crate::patch::{ApplyTarget, PatchError};
use crate::worktree_guard::Leaf;

#[derive(Debug, Error)]
pub enum StageError {
    #[error("failed to update the index: {0}")]
    Index(#[from] git2::Error),
    #[error("repository has no working directory (bare repository)")]
    NoWorkdir,
    #[error("hunk not found (file changed since the diff was fetched)")]
    HunkNotFound,
    #[error("Select at least one added or removed line.")]
    EmptySelection,
    #[error("Only added or removed lines can be staged.")]
    ContextLineSelected,
    #[error("Couldn't apply just those lines. Try the whole hunk instead.")]
    SelectionNotApplicable,
    #[error("That path is outside the repository.")]
    InvalidPath,
    #[error("'{0}' is beyond a symbolic link.")]
    BeyondSymlink(String),
    #[error("Ignore pattern can't be empty or span several lines.")]
    InvalidPattern,
    #[error("{0} is a folder (for example a nested repository) and wasn't discarded.")]
    IsFolder(String),
    /// A folder on the way to `path` was replaced by the (untracked) file `parent` (#154).
    #[error("Couldn't discard '{path}': '{parent}' is now a file, not a folder. Discard or move '{parent}' first.")]
    FolderIsNowAFile { path: String, parent: String },
    /// A tracked file that is now a folder holding `inner`, which the discard would delete and
    /// Undo's snapshot can't hold (an ignored file, a nested repository) (#154).
    #[error("Couldn't discard '{path}': it is now a folder holding '{inner}', which Undo can't bring back. Move it first.")]
    FolderHoldsUnrestorable { path: String, inner: String },
    /// "Discard all" went through every listed path but some couldn't be discarded.
    #[error("{message}")]
    DiscardIncomplete {
        failed: Vec<String>,
        message: String,
    },
    /// Unstaging the folder/file pair rooted at the path would rewrite conflict entries a merge
    /// left at or below it; libgit2 can't reset those, and dropping them loses a side (#187).
    #[error("Can't unstage '{0}': the merge left conflicts in it. Resolve them first.")]
    ConflictsBelow(String),
    #[error("failed to update the working tree: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to read status: {0}")]
    Status(String),
    #[error(transparent)]
    CaseCollision(#[from] crate::CaseCollision),
    /// `core.ignorecase` is on and the checkout includes two paths that differ only in case
    /// (#403); nothing was changed.
    #[error(transparent)]
    CasePair(#[from] crate::CasePair),
    /// `core.ignorecase` can't be read, so the case-collision check can't run (#225).
    #[error(transparent)]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    /// The file to write is read-only; nothing was written (#209).
    #[error("'{0}' is read-only. Make it writable, then try again.")]
    ReadOnlyFile(String),
    /// Windows: another program keeps the file open so it can't be replaced; nothing was
    /// written (#239).
    #[error("'{0}' is open in another program. Close it, then try again.")]
    FileInUse(String),
    /// `restore_file_version`: the path is not a file or symlink in that commit.
    #[error("'{0}' is not a file in that commit.")]
    NotAFileInCommit(String),
    /// `restore_stash_file` of an untracked file: something is already at `path`.
    #[error(
        "Couldn't restore '{0}': it already exists in the working tree. Move or delete it first."
    )]
    RestoreBlockedByExisting(String),
    /// `restore_file_version`: a folder on the way to `path` is now the file `parent`.
    #[error(
        "Couldn't restore '{path}': '{parent}' is now a file, not a folder. Move '{parent}' first."
    )]
    RestoreBlockedByFile { path: String, parent: String },
    /// `restore_file_version`: `path` is now a folder holding `inner`, which Undo can't bring
    /// back.
    #[error("Couldn't restore '{path}': it is now a folder holding '{inner}', which Undo can't bring back. Move it first.")]
    RestoreBlockedByFolder { path: String, inner: String },
    /// A file to stage or write uses an external filter driver (#1063); nothing changed.
    #[error(transparent)]
    ExternalFilter(#[from] crate::ExternalFilter),
    /// The path's index entry is skip-worktree (outside the sparse checkout, or marked with
    /// `git update-index --skip-worktree`): git doesn't stage it either (#1146).
    #[error(
        "'{0}' is marked skip-worktree (outside the sparse checkout), so git doesn't stage it."
    )]
    SkipWorktree(String),
    /// A setting written without a value that libgit2 would crash on (#1182); nothing
    /// changed.
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
    /// "Edit staged version…" (#1261): the path has no staged (stage 0) entry.
    #[error("'{0}' has no staged version to edit.")]
    NotStaged(String),
    /// The path has conflict entries: there is no single staged version to edit.
    #[error("'{0}' has merge conflicts. Resolve them first.")]
    StagedConflicted(String),
    /// The staged entry is a symbolic link or a submodule, not a file.
    #[error("The staged version of '{0}' isn't a file (it is a symbolic link or a submodule).")]
    NotAFileStaged(String),
    /// The path is only marked intent-to-add (`git add -N`): it has no staged content yet.
    #[error("'{0}' is only marked intent-to-add, with no staged content yet. Stage it first.")]
    IntentToAdd(String),
    /// The staged blob is binary or not UTF-8 text.
    #[error("The staged version of '{0}' isn't UTF-8 text, so it can't be edited here.")]
    NotText(String),
    /// The staged blob mixes line endings (or has a lone carriage return), which the editor
    /// can't keep as they are.
    #[error("The staged version of '{0}' mixes line endings, so it can't be edited here.")]
    MixedLineEndings(String),
    /// The staged blob is over [`STAGED_TEXT_LIMIT`].
    #[error("The staged version of '{0}' is too large to edit here.")]
    StagedTooLarge(String),
    /// The staged version changed after it was read for editing; nothing was saved.
    #[error("The staged version of '{0}' changed since it was opened; nothing was saved. Open it again.")]
    StagedChanged(String),
    /// A changed tracked file whose name isn't UTF-8 (#1354), which staging every tracked change
    /// (#1349) can't name; nothing was staged.
    #[error("'{0}' has a name that isn't UTF-8, so Browsitory can't stage it. Stage it with git in a terminal.")]
    NonUtf8Path(String),
    /// Stop tracking or the executable mark (#1394, #1399): the path has no index entry.
    #[error("'{0}' isn't tracked.")]
    NotTracked(String),
    /// Stop tracking (#1394): the staged version differs from both the file and HEAD, so
    /// removing it from the index would lose it; `git rm --cached` refuses it too.
    #[error("'{0}' has staged changes unlike both the file and the last commit, which stopping tracking would lose. Stage or unstage it first.")]
    StagedDiffers(String),
    /// Stop tracking (#1394): the entry is skip-worktree (outside the sparse checkout), so no
    /// file on disk would stay; `git rm --cached` refuses it too.
    #[error("'{0}' is outside the sparse checkout, so it isn't on disk to keep.")]
    OutsideCheckout(String),
}

/// Stages every change to a tracked file as `git commit -a` does (`git add -u`, #1349):
/// modifications and deletions, intent-to-add files with their content, and no untracked file.
/// A file outside a sparse checkout stays as it is. All or nothing, like [`stage_paths`].
pub fn stage_tracked(repo: &git2::Repository) -> Result<(), StageError> {
    let entries = crate::status::status(repo).map_err(|e| StageError::Status(e.to_string()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let tracked_change = !entry.staged
            && (entry.kind != crate::status::StatusKind::New || entry.intent_to_add)
            && entry.kind != crate::status::StatusKind::Conflicted;
        if !tracked_change {
            continue;
        }
        if entry.non_utf8_path {
            return Err(StageError::NonUtf8Path(entry.path));
        }
        paths.push(entry.path);
    }
    if paths.is_empty() {
        return Ok(());
    }
    stage_paths(repo, &paths)
}

/// The largest staged blob "Edit staged version…" reads (#1261), in bytes.
pub const STAGED_TEXT_LIMIT: u64 = 2 * 1024 * 1024;

/// The staged (index) text of `path` for editing (#1261), its line endings as `\n`.
///
/// Refused: a path with no staged version, a conflicted path, an intent-to-add or
/// skip-worktree entry (outside the sparse checkout), a symbolic link or a submodule, and a blob
/// that is over [`STAGED_TEXT_LIMIT`], binary (a NUL byte), not UTF-8, or mixes line endings.
pub fn read_staged_text(repo: &git2::Repository, path: &str) -> Result<String, StageError> {
    let rel = checked_relative(path)?;
    let mut index = repo.index()?;
    index.read(false)?;
    let (_, text) = editable_entry(repo, &index, rel, path)?;
    Ok(text.lf)
}

/// Saves `text` as `path`'s staged version (#1261): a new blob in the entry's place, with the
/// entry's mode, the working tree untouched, as `git update-index --cacheinfo` does. Its line
/// endings become the staged blob's (`\r\n` when it has those). Refused as
/// [`read_staged_text`] refuses, and with [`StageError::StagedChanged`] when the staged text
/// isn't `expected` any more; nothing changes then.
pub fn write_staged_text(
    repo: &git2::Repository,
    path: &str,
    expected: &str,
    text: &str,
) -> Result<(), StageError> {
    let rel = checked_relative(path)?;
    let mut index = repo.index()?;
    index.read(false)?;
    let (entry, staged) = editable_entry(repo, &index, rel, path)?;
    if staged.lf != expected.replace("\r\n", "\n") {
        return Err(StageError::StagedChanged(path.to_string()));
    }
    let lf = text.replace("\r\n", "\n");
    let bytes = if staged.crlf {
        lf.replace('\n', "\r\n")
    } else {
        lf
    };
    let id = repo.blob(bytes.as_bytes())?;
    // No cached stat: git and libgit2 compare the work tree file with the new blob by content,
    // never take it as unchanged from a stat that described the old one.
    let entry = git2::IndexEntry {
        ctime: git2::IndexTime::new(0, 0),
        mtime: git2::IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        uid: 0,
        gid: 0,
        file_size: 0,
        id,
        ..entry
    };
    let written = index.add(&entry).and_then(|()| write_index(&mut index));
    let Err(error) = written else {
        return Ok(());
    };
    match index.read(true) {
        Ok(()) => Err(error.into()),
        Err(reread) => Err(StageError::Index(git2::Error::from_str(&format!(
            "{error}; re-reading the index afterwards failed too: {reread}"
        )))),
    }
}

/// A staged blob's text with `\n` line endings, and whether the blob has `\r\n` ones.
struct StagedText {
    lf: String,
    crlf: bool,
}

/// `path`'s stage-0 entry and its text, when "Edit staged version…" can edit it.
fn editable_entry(
    repo: &git2::Repository,
    index: &git2::Index,
    rel: &Path,
    path: &str,
) -> Result<(git2::IndexEntry, StagedText), StageError> {
    if has_conflict_entries(index, path) {
        return Err(StageError::StagedConflicted(path.to_string()));
    }
    let Some(entry) = index.get_path(rel, 0) else {
        return Err(StageError::NotStaged(path.to_string()));
    };
    if entry.flags_extended & crate::index_marks::INTENT_TO_ADD != 0 {
        return Err(StageError::IntentToAdd(path.to_string()));
    }
    if entry.flags_extended & crate::index_marks::SKIP_WORKTREE != 0 {
        return Err(StageError::SkipWorktree(path.to_string()));
    }
    if entry.mode != 0o100644 && entry.mode != 0o100755 {
        return Err(StageError::NotAFileStaged(path.to_string()));
    }
    let blob = repo.find_blob(entry.id)?;
    if blob.size() as u64 > STAGED_TEXT_LIMIT {
        return Err(StageError::StagedTooLarge(path.to_string()));
    }
    let bytes = blob.content();
    if bytes.contains(&0) {
        return Err(StageError::NotText(path.to_string()));
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(StageError::NotText(path.to_string()));
    };
    let crlf_count = text.matches("\r\n").count();
    let cr_count = text.matches('\r').count();
    let lf_count = text.matches('\n').count();
    let staged = if cr_count == 0 {
        StagedText {
            lf: text.to_string(),
            crlf: false,
        }
    } else if crlf_count == cr_count && crlf_count == lf_count {
        StagedText {
            lf: text.replace("\r\n", "\n"),
            crlf: true,
        }
    } else {
        return Err(StageError::MixedLineEndings(path.to_string()));
    };
    Ok((entry, staged))
}

impl From<LinePatchError> for StageError {
    fn from(error: LinePatchError) -> Self {
        match error {
            LinePatchError::OutOfRange => StageError::HunkNotFound,
            LinePatchError::ContextSelected => StageError::ContextLineSelected,
            LinePatchError::Empty => StageError::EmptySelection,
            LinePatchError::NotApplicable => StageError::SelectionNotApplicable,
        }
    }
}

/// Stages the file as it is in the work tree, or its deletion when it is gone. Below a symlinked
/// folder git sees no file at `path` (it is beyond the link), so the path is staged as deleted
/// and nothing is read through the link (#157); its siblings and the link itself stay as they
/// were, and staging the link later still replaces the folder's remaining entries (like `git add
/// -A`). A conflicted path there is refused ("beyond a symbolic link"). A symlink is staged as a
/// link even when it dangles. A skip-worktree path is refused, as `git add` refuses it.
///
/// On any error the index is read back from disk: the change is made in the repository's shared
/// index object (the worker keeps its `Repository` open), and a later write elsewhere would
/// otherwise save a stage that failed (#1166).
pub fn stage_file(repo: &git2::Repository, path: &str) -> Result<(), StageError> {
    let Err(error) = stage_unguarded(repo, &[path]) else {
        return Ok(());
    };
    match repo.index().and_then(|mut index| index.read(true)) {
        Ok(()) => Err(error),
        Err(reread) => Err(StageError::Index(git2::Error::from_str(&format!(
            "{error}; re-reading the index afterwards failed too: {reread}"
        )))),
    }
}

/// Stages each of `paths` as [`stage_file`] does into the repository's index in memory, then
/// writes the index once, when anything changed (#1155: Stage all wrote it once per file).
fn stage_unguarded<S: AsRef<str>>(repo: &git2::Repository, paths: &[S]) -> Result<(), StageError> {
    let mut index = repo.index()?;
    // As git, from the index file as it is now: a mark set outside counts.
    index.read(false)?;
    let mut drivers = Filters::default();
    let mut changed = false;
    for path in paths {
        changed |= stage_into(repo, &mut index, &mut drivers, path.as_ref())?;
    }
    if changed {
        write_index(&mut index)?;
    }
    Ok(())
}

/// The external filter drivers, loaded once per call and only when a file needs them.
#[derive(Default)]
struct Filters(Option<crate::external_filter::Drivers>);

impl Filters {
    /// Refuses the first of `paths` that goes through a driver Browsitory can't run (#1063).
    fn refuse<P: AsRef<Path>>(
        &mut self,
        repo: &git2::Repository,
        paths: impl IntoIterator<Item = P>,
    ) -> Result<(), StageError> {
        let drivers = match &mut self.0 {
            Some(drivers) => drivers,
            empty => empty.insert(crate::external_filter::Drivers::load(repo)?),
        };
        crate::external_filter::refuse_with(drivers, paths)
    }
}

/// Stages `path` into `index` without writing it; true when the index changed.
fn stage_into(
    repo: &git2::Repository,
    index: &mut git2::Index,
    drivers: &mut Filters,
    path: &str,
) -> Result<bool, StageError> {
    if path.ends_with('/') {
        return stage_untracked_folder(repo, index, drivers, path);
    }
    let rel = checked_relative(path)?;
    let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
    if crate::index_marks::is_skip_worktree(index, rel) {
        return Err(StageError::SkipWorktree(path.to_string()));
    }
    if crate::worktree_guard::has_symlinked_ancestor(workdir, path) {
        if has_conflict_entries(index, path) {
            return Err(StageError::BeyondSymlink(path.to_string()));
        }
        // Not in the index (staging the link already took it out): nothing left to stage.
        if index.get_path(rel, 0).is_none() {
            return Ok(false);
        }
        index.remove_path(rel)?;
        return Ok(true);
    }
    let full = workdir.join(rel);
    if let Ok(meta) = full.symlink_metadata() {
        if meta.is_dir() && folder_replaced_a_file(repo, index, rel)? {
            // A folder where HEAD or the index has a file or link: git sees that file deleted.
            // Its deletion is what stages here (a conflict there resolves as deleted, as `git
            // add -A`); the folder's files stage on their own (#157).
            if index.get_path(rel, 0).is_none() && !has_conflict_entries(index, path) {
                return Ok(false);
            }
            index.remove_path(rel)?;
            return Ok(true);
        }
        if meta.file_type().is_symlink() {
            // A link that replaced a tracked folder takes the folder's place, like `git add`.
            index.remove_dir(rel, 0)?;
            index.add_path(Path::new(path))?;
        } else {
            // git doesn't filter a link; a file goes through the clean filters (#1063).
            drivers.refuse(repo, [rel])?;
            let crlf_filters = crate::undo::git_crlf_filters(repo, index, path)?;
            index.add_path(Path::new(path))?;
            clean_as_git(workdir, index, path, crlf_filters)?;
        }
    } else {
        index.remove_path(Path::new(path))?;
    }
    Ok(true)
}

/// After `add_path` staged the regular file `path` (a link kept as a file too, #802): its blob
/// as git stores it, when libgit2's CRLF filter cleaned it otherwise than git (#1229):
/// `crlf_filters` is [`crate::undo::git_crlf_filters`] before staging.
fn clean_as_git(
    workdir: &Path,
    index: &mut git2::Index,
    path: &str,
    crlf_filters: Option<git2::Repository>,
) -> Result<(), StageError> {
    let Some(crlf_filters) = crlf_filters else {
        return Ok(());
    };
    let Some(mut entry) = index.get_path(Path::new(path), 0) else {
        return Ok(());
    };
    let Some(crate::worktree_guard::Leaf::File { bytes, .. }) =
        crate::worktree_guard::read_beneath(workdir, path)?
    else {
        return Ok(());
    };
    entry.id = crate::undo::filtered_blob::<StageError>(&crlf_filters, path, &bytes)?;
    index.add(&entry)?;
    Ok(())
}

/// Stages the files of the untracked folder `folder` (`dir/`, #845) into `index`, as `git add
/// dir/`: not its ignored files, and not a nested repository in it.
fn stage_untracked_folder(
    repo: &git2::Repository,
    index: &mut git2::Index,
    drivers: &mut Filters,
    folder: &str,
) -> Result<bool, StageError> {
    let files = untracked_folder_files(repo, folder)?;
    drivers.refuse(
        repo,
        files
            .iter()
            .filter(|file| !file.path.ends_with('/'))
            .filter(|file| {
                repo.workdir().is_some_and(|workdir| {
                    workdir
                        .join(&file.path)
                        .symlink_metadata()
                        .is_ok_and(|meta| !meta.file_type().is_symlink())
                })
            })
            .map(|file| Path::new(&file.path)),
    )?;
    for file in files.iter().filter(|file| !file.path.ends_with('/')) {
        index.add_path(Path::new(&file.path))?;
    }
    Ok(true)
}

/// Deletes the files of the untracked folder `folder` (`dir/`, #845), as `git clean dir/`: not
/// its ignored files, and never a nested repository in it; then the folders it emptied.
fn delete_untracked_folder(repo: &git2::Repository, folder: &str) -> Result<(), StageError> {
    let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
    if crate::untracked::is_repository(workdir, folder) {
        return Err(StageError::IsFolder(folder.to_string()));
    }
    let files = untracked_folder_files(repo, folder)?;
    for file in files.iter().filter(|file| !file.path.ends_with('/')) {
        crate::worktree_guard::remove_beneath(workdir, &file.path)?;
    }
    // Deepest first; `remove_dir` only removes an empty folder, never through a link.
    let mut folders = vec![workdir.join(folder)];
    let mut index = 0;
    while index < folders.len() {
        if let Ok(read) = std::fs::read_dir(&folders[index]) {
            for entry in read.flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    folders.push(entry.path());
                }
            }
        }
        index += 1;
    }
    for path in folders.iter().rev() {
        let _ = std::fs::remove_dir(path);
    }
    Ok(())
}

fn untracked_folder_files(
    repo: &git2::Repository,
    folder: &str,
) -> Result<Vec<crate::status::StatusEntry>, StageError> {
    crate::status::untracked_folder_files(repo, folder)
        .map_err(|e| StageError::Status(e.to_string()))
}

/// True when HEAD or the index has a file or link (not a folder, not a submodule) at `rel`.
fn folder_replaced_a_file(
    repo: &git2::Repository,
    index: &git2::Index,
    rel: &Path,
) -> Result<bool, StageError> {
    const GITLINK: u32 = 0o160000;
    if let Some(entry) = (0..=3).find_map(|stage| index.get_path(rel, stage)) {
        return Ok(entry.mode != GITLINK);
    }
    let Ok(head) = repo.head().and_then(|head| head.peel_to_tree()) else {
        return Ok(false);
    };
    Ok(head
        .get_path(rel)
        .is_ok_and(|entry| entry.kind() == Some(git2::ObjectType::Blob)))
}

fn has_conflict_entries(index: &git2::Index, path: &str) -> bool {
    (1..=3).any(|stage| index.get_path(Path::new(path), stage).is_some())
}

/// git's "'d/f' is beyond a symbolic link" for a path below a symlinked folder.
fn refuse_beyond_symlink(workdir: &Path, path: &str) -> Result<(), StageError> {
    if crate::worktree_guard::has_symlinked_ancestor(workdir, path) {
        return Err(StageError::BeyondSymlink(path.to_string()));
    }
    Ok(())
}

pub(crate) fn checked_relative(path: &str) -> Result<&Path, StageError> {
    let p = Path::new(path);
    if p.as_os_str().is_empty()
        || p.is_absolute()
        || p.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(StageError::InvalidPath);
    }
    Ok(p)
}

/// Refuses `rel` when any of its existing leading components (inside `workdir`) is a symlink, so
/// a working-tree write can never land outside the repository through a symlinked folder.
pub(crate) fn ensure_no_symlinked_parent(workdir: &Path, rel: &Path) -> Result<(), StageError> {
    let mut current = workdir.to_path_buf();
    let Some(parent) = rel.parent() else {
        return Ok(());
    };
    for component in parent.components() {
        current.push(component);
        match current.symlink_metadata() {
            Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::InvalidPath),
            Ok(_) => {}
            // Nothing below a missing folder exists either; the write will create it. The same
            // below a file where a folder should be (ENOTDIR, `a` a file for `a/b`): git counts
            // the path as missing too (#213).
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(())
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Throws away the unstaged changes of one file; staged changes are kept. Untracked files are
/// deleted. Folders (for example an untracked nested repository) are never removed. A tracked
/// file that is now a folder is restored and the folder's untracked files deleted, as `git
/// restore` does (Undo brings them back); a folder that holds anything Undo can't bring back
/// (an ignored file, a nested repository) is refused instead (#154).
pub fn discard_file(repo: &git2::Repository, path: &str) -> Result<(), StageError> {
    if path.ends_with('/') {
        return delete_untracked_folder(repo, path);
    }
    crate::valueless_setting::refuse_for_checkout::<StageError>(repo)?;
    discard_one(repo, path)
}

/// [`discard_file`] after its check of the settings.
fn discard_one(repo: &git2::Repository, path: &str) -> Result<(), StageError> {
    if path.ends_with('/') {
        return delete_untracked_folder(repo, path);
    }
    let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
    if is_tracked(repo, path)? {
        check_tracked(workdir, path)?;
        if let Some(inner) = unrestorable_inside(repo, workdir, path)? {
            return Err(StageError::FolderHoldsUnrestorable {
                path: path.to_string(),
                inner,
            });
        }
        checkout_tracked(repo, workdir, &[path])?;
    } else {
        check_path(workdir, path)?;
        // Through the held-folder walker, so a folder swapped for a link after the checks above
        // can't redirect the delete outside the repository (#149).
        if !crate::worktree_guard::remove_beneath(workdir, path)? {
            if crate::worktree_guard::has_symlinked_ancestor(workdir, path) {
                return Err(StageError::BeyondSymlink(path.to_string()));
            }
            return Err(StageError::IsFolder(path.to_string()));
        }
    }
    Ok(())
}

/// Whether the index has a stage-0 entry at `path`: its discard is a checkout, not a delete.
fn is_tracked(repo: &git2::Repository, path: &str) -> Result<bool, StageError> {
    Ok(repo.index()?.get_path(checked_relative(path)?, 0).is_some())
}

/// A discard's checks of `path` itself: inside the repository, not through a symlinked folder.
fn check_path(workdir: &Path, path: &str) -> Result<(), StageError> {
    let rel = checked_relative(path)?;
    refuse_beyond_symlink(workdir, path)?;
    ensure_no_symlinked_parent(workdir, rel)
}

/// [`check_path`], and for a tracked file whose folder is now a file, that file named: libgit2
/// can't put the folder back over it ("directory exists"), and git would delete that file,
/// which the user didn't pick (#154).
fn check_tracked(workdir: &Path, path: &str) -> Result<(), StageError> {
    check_path(workdir, path)?;
    match crate::worktree_guard::file_in_place_of_folder(workdir, path)? {
        Some(parent) => Err(StageError::FolderIsNowAFile {
            path: path.to_string(),
            parent,
        }),
        None => Ok(()),
    }
}

/// Writes the index's version of each tracked file of `paths` to the work tree, in one checkout
/// (#1155).
fn checkout_tracked(
    repo: &git2::Repository,
    workdir: &Path,
    paths: &[&str],
) -> Result<(), StageError> {
    let index = repo.index()?;
    // A forced checkout writes through a symlink that replaced the file (#114).
    crate::worktree_guard::prepare_forced_checkout::<StageError, _>(
        repo,
        Some(&crate::worktree_guard::GuardSource::Index(&index)),
        Some(paths),
    )?;
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.force().disable_pathspec_match(true);
    for path in paths {
        checkout.path(*path);
    }
    // libgit2 rewrites the entries it writes the stat data of without their intent-to-add mark,
    // which would stage the emptied file as new; git keeps the mark (#1173). The index then
    // stays as it is, and the next status read refreshes the stat data (#841).
    let intent_to_add = paths.iter().any(|path| {
        crate::index_marks::marks(&index, path) & crate::index_marks::INTENT_TO_ADD != 0
    });
    if intent_to_add {
        checkout.update_index(false);
    }
    let filters = crate::hardlink::on_checkout(repo, &mut checkout);
    // A file another program holds open: say so, not libgit2's raw error (#268).
    count_checkout(repo.checkout_index(None, Some(&mut checkout))).map_err(|error| {
        match crate::worktree_guard::held_open_after_checkout(
            workdir,
            &error,
            paths.iter().copied(),
        ) {
            Some(path) => StageError::FileInUse(path.to_string()),
            None => error.into(),
        }
    })?;
    filters.check()?;
    Ok(())
}

/// Writes `path` as it is in `commit_id` to the work tree (#446), like `git restore
/// --source=<commit> -- <path>`: the index is left as it is, so the restored content shows as an
/// unstaged change. Line-ending and other checkout filters apply, and a symlink is restored as a
/// link. The same guards as `discard_file` apply: nothing is written through a symlinked folder
/// or a symlink that replaced the file, and a folder in the way that holds what Undo can't bring
/// back is refused.
pub fn restore_file_version(
    repo: &git2::Repository,
    commit_id: &str,
    path: &str,
) -> Result<(), StageError> {
    const GITLINK: i32 = 0o160000;
    crate::valueless_setting::refuse_for_checkout::<StageError>(repo)?;
    let rel = checked_relative(path)?;
    let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
    let tree = repo.find_commit(git2::Oid::from_str(commit_id)?)?.tree()?;
    match tree.get_path(rel) {
        Ok(entry)
            if entry.kind() == Some(git2::ObjectType::Blob) && entry.filemode() != GITLINK => {}
        Ok(_) => return Err(StageError::NotAFileInCommit(path.to_string())),
        Err(e) if e.code() == git2::ErrorCode::NotFound => {
            return Err(StageError::NotAFileInCommit(path.to_string()))
        }
        Err(e) => return Err(e.into()),
    }
    refuse_beyond_symlink(workdir, path)?;
    ensure_no_symlinked_parent(workdir, rel)?;
    if let Some(parent) = crate::worktree_guard::file_in_place_of_folder(workdir, path)? {
        return Err(StageError::RestoreBlockedByFile {
            path: path.to_string(),
            parent,
        });
    }
    if let Some(inner) = unrestorable_inside(repo, workdir, path)? {
        return Err(StageError::RestoreBlockedByFolder {
            path: path.to_string(),
            inner,
        });
    }
    crate::worktree_guard::prepare_forced_checkout::<StageError, _>(
        repo,
        Some(&crate::worktree_guard::GuardSource::Tree(&tree)),
        Some(&[path.to_string()]),
    )?;
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout
        .force()
        .path(rel)
        .disable_pathspec_match(true)
        .update_index(false);
    let filters = crate::hardlink::on_checkout(repo, &mut checkout);
    repo.checkout_tree(tree.as_object(), Some(&mut checkout))
        .map_err(|error| {
            match crate::worktree_guard::held_open_after_checkout(workdir, &error, [path]) {
                Some(path) => StageError::FileInUse(path.to_string()),
                None => error.into(),
            }
        })?;
    filters.check()?;
    Ok(())
}

/// `git restore --source=<stash> -- <path>` (#1396): the work tree file becomes its version in
/// the stash `stash_id`, the index stays. `untracked`: the file is one of the stash's untracked
/// files (its third parent), which is created and never replaces anything already at `path`.
pub fn restore_stash_file(
    repo: &git2::Repository,
    stash_id: &str,
    path: &str,
    untracked: bool,
) -> Result<(), StageError> {
    let stash = repo.find_commit(git2::Oid::from_str(stash_id)?)?;
    if !untracked {
        return restore_file_version(repo, stash_id, path);
    }
    let not_held = || StageError::NotAFileInCommit(path.to_string());
    let source = match stash.parent(2) {
        Ok(commit) => commit,
        Err(e) if e.code() == git2::ErrorCode::NotFound => return Err(not_held()),
        Err(e) => return Err(e.into()),
    };
    let rel = checked_relative(path)?;
    match source.tree()?.get_path(rel) {
        Ok(_) => {}
        Err(e) if e.code() == git2::ErrorCode::NotFound => return Err(not_held()),
        Err(e) => return Err(e.into()),
    }
    let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
    if workdir.join(rel).symlink_metadata().is_ok() {
        return Err(StageError::RestoreBlockedByExisting(path.to_string()));
    }
    restore_file_version(repo, &source.id().to_string(), path)
}

/// When `path` is now a real folder: the first thing in it that Undo's snapshot leaves out (an
/// ignored file or folder, a nested repository reported as `dir/`), which a forced checkout of
/// `path` would delete for good.
fn unrestorable_inside(
    repo: &git2::Repository,
    workdir: &Path,
    path: &str,
) -> Result<Option<String>, StageError> {
    let is_folder = workdir
        .join(path)
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_dir());
    if !is_folder {
        return Ok(None);
    }
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(true)
        // An ignored folder is reported (and named) as `dir/`, without listing what is in it.
        .recurse_ignored_dirs(false)
        .exclude_submodules(true)
        .disable_pathspec_match(true)
        .pathspec(format!("{path}/"));
    let below = format!("{path}/");
    let statuses = repo.statuses(Some(&mut options))?;
    let found = statuses.iter().find_map(|entry| {
        if !entry.path_bytes().starts_with(below.as_bytes()) {
            return None;
        }
        // A name that isn't UTF-8: Undo's snapshot can't store it either (#1363).
        let (inner, non_utf8) = crate::raw_path::display(entry.path_bytes());
        let unrestorable =
            non_utf8 || entry.status().contains(git2::Status::IGNORED) || inner.ends_with('/');
        unrestorable.then_some(inner)
    });
    Ok(found)
}

/// At most this many paths are named in a `DiscardIncomplete` message.
const MAX_NAMED_FAILURES: usize = 3;

/// Discards the unstaged changes of exactly `paths` (the list the user confirmed), each the way
/// `discard_file` does. Conflicted entries are skipped. Untracked paths go first (each group in
/// the given order), so a file that replaced a folder is deleted before the folder's files are
/// restored (#154). A path that can't be discarded (a folder such as a nested repository, an I/O
/// error) doesn't stop the rest; they are all reported together afterwards as
/// `DiscardIncomplete`.
pub fn discard_all_unstaged(repo: &git2::Repository, paths: &[String]) -> Result<(), StageError> {
    crate::valueless_setting::refuse_for_checkout::<StageError>(repo)?;
    let conflicted: std::collections::HashSet<String> = scan_status(repo)
        .map_err(|e| StageError::Status(e.to_string()))?
        .into_iter()
        .filter(|e| e.kind == crate::status::StatusKind::Conflicted)
        .map(|e| e.path)
        .collect();
    let index = repo.index()?;
    let (tracked, untracked): (Vec<&String>, Vec<&String>) = paths
        .iter()
        .filter(|p| !conflicted.contains(*p))
        .partition(|p| index.get_path(Path::new(p.as_str()), 0).is_some());
    drop(index);
    let mut failed = Vec::new();
    let mut any_folder = false;
    // The reasons that explain failures, with how many failures each explains.
    let mut reasons: Vec<(String, usize)> = Vec::new();
    // A tracked file that is now a folder holding what Undo can't bring back is refused before
    // anything runs, and its untracked files are left alone with it, so nothing is half done.
    let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
    let mut refused: Vec<String> = Vec::new();
    for path in &tracked {
        if let Some(inner) = unrestorable_inside(repo, workdir, path)? {
            failed.push(path.to_string());
            reasons.push((
                format!(
                    " '{path}' is now a folder holding '{inner}', which Undo can't bring back."
                ),
                1,
            ));
            refused.push(format!("{path}/"));
        }
    }
    let record = |failed: &mut Vec<String>,
                  any_folder: &mut bool,
                  reasons: &mut Vec<(String, usize)>,
                  path: &String,
                  result: Result<(), StageError>| match result {
        Ok(()) => {}
        Err(StageError::IsFolder(_)) => {
            *any_folder = true;
            failed.push(path.clone());
        }
        Err(StageError::FolderIsNowAFile { parent, .. }) => {
            reasons.push((format!(" '{parent}' is now a file, not a folder."), 1));
            failed.push(path.clone());
        }
        Err(_) => failed.push(path.clone()),
    };
    let untracked_count = untracked.len();
    // The tracked files that passed their checks, written back in one checkout (#1155).
    let mut checkout: Vec<&String> = Vec::new();
    for (position, path) in untracked.into_iter().chain(tracked).enumerate() {
        if failed.contains(path) {
            continue;
        }
        if let Some(position) = refused
            .iter()
            .position(|folder| path.starts_with(folder.as_str()))
        {
            failed.push(path.clone());
            reasons[position].1 += 1;
            continue;
        }
        if position < untracked_count {
            record(
                &mut failed,
                &mut any_folder,
                &mut reasons,
                path,
                discard_one(repo, path),
            );
        } else {
            match check_tracked(workdir, path) {
                Ok(()) => checkout.push(path),
                Err(error) => record(&mut failed, &mut any_folder, &mut reasons, path, Err(error)),
            }
        }
    }
    if !checkout.is_empty() {
        let batch: Vec<&str> = checkout.iter().map(|path| path.as_str()).collect();
        if checkout_tracked(repo, workdir, &batch).is_err() {
            // One file that can't be written stops the whole checkout: each on its own, so
            // the others are still discarded and the failures named.
            for path in checkout {
                record(
                    &mut failed,
                    &mut any_folder,
                    &mut reasons,
                    path,
                    discard_one(repo, path),
                );
            }
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    let count = failed.len();
    let mut names = failed[..count.min(MAX_NAMED_FAILURES)].join(", ");
    if count > MAX_NAMED_FAILURES {
        names.push_str(&format!(" and {} more", count - MAX_NAMED_FAILURES));
    }
    let noun = if count == 1 { "file" } else { "files" };
    let mut message = format!("Couldn't discard {count} {noun}: {names}.");
    if any_folder {
        message.push_str(" Folders (for example nested repositories) are never discarded.");
    }
    // The reason is named when one folder/file swap explains every failure (#154).
    if let [(reason, explained)] = reasons.as_slice() {
        if *explained == count {
            message.push_str(reason);
        }
    }
    Err(StageError::DiscardIncomplete { failed, message })
}

/// Stages every one of `paths` as [`stage_file`] does, all or nothing (#528): when one fails,
/// the index is put back as it was and that error is returned.
pub fn stage_paths(repo: &git2::Repository, paths: &[String]) -> Result<(), StageError> {
    for path in paths {
        checked_relative(path)?;
    }
    with_index_kept_on_error(repo, || stage_unguarded(repo, paths))
}

/// Unstages every one of `paths` as [`unstage_file`] does, all or nothing (#528).
pub fn unstage_paths(repo: &git2::Repository, paths: &[String]) -> Result<(), StageError> {
    with_index_kept_on_error(repo, || unstage_all(repo, paths))
}

/// Runs `change`; when it fails, writes back the index file as it was before and re-reads the
/// repository's index object (the worker keeps one `Repository` open), so nothing of a
/// part-way change stays.
pub(crate) fn with_index_kept_on_error(
    repo: &git2::Repository,
    change: impl FnOnce() -> Result<(), StageError>,
) -> Result<(), StageError> {
    let saved = IndexSnapshot::take(repo)?;
    let Err(error) = change() else {
        return Ok(());
    };
    match saved.restore(repo) {
        Ok(()) => Err(error),
        Err(restore) => Err(StageError::Index(git2::Error::from_str(&format!(
            "{error}; putting the index back afterwards failed too: {restore}"
        )))),
    }
}

/// The index file as it is now, to write back after a change that must not stay.
pub(crate) struct IndexSnapshot {
    /// The file and its bytes (`None`: there was no file); nothing for an index without one.
    saved: Option<(std::path::PathBuf, Option<Vec<u8>>)>,
}

impl IndexSnapshot {
    pub(crate) fn take(repo: &git2::Repository) -> Result<Self, StageError> {
        let index = repo.index()?;
        let saved = match index.path() {
            Some(path) => match std::fs::read(path) {
                Ok(bytes) => Some((path.to_path_buf(), Some(bytes))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    Some((path.to_path_buf(), None))
                }
                Err(e) => return Err(e.into()),
            },
            None => None,
        };
        Ok(Self { saved })
    }

    /// Writes the file back and re-reads the repository's index object (the worker keeps one
    /// `Repository` open), so nothing of the change stays.
    pub(crate) fn restore(&self, repo: &git2::Repository) -> Result<(), StageError> {
        match &self.saved {
            Some((path, Some(bytes))) => std::fs::write(path, bytes)?,
            Some((path, None)) => match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            },
            None => {}
        }
        repo.index()?.read(true)?;
        Ok(())
    }
}

/// Appends each of `patterns` to the repo-root `.gitignore` that isn't listed there yet, in one
/// write (#528). Every pattern is checked first: an invalid one writes nothing.
pub fn ignore_paths(repo: &git2::Repository, patterns: &[String]) -> Result<(), StageError> {
    check_patterns(patterns)?;
    if patterns.is_empty() {
        return Ok(());
    }
    let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
    // Read and written through the work tree walker: never through a link (a linked
    // `.gitignore` is refused), never blocking on or writing into a FIFO (#149).
    let existing = match crate::worktree_guard::read_beneath(workdir, ".gitignore")? {
        Some(Leaf::File { bytes, .. }) => String::from_utf8(bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?,
        Some(Leaf::Link { .. }) => return Err(StageError::InvalidPath),
        None => match std::fs::symlink_metadata(workdir.join(".gitignore")) {
            // Missing: a new file.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            // A folder, FIFO or device: not a file to append to.
            _ => return Err(StageError::InvalidPath),
        },
    };
    let Some(next) = with_patterns(&existing, patterns) else {
        return Ok(());
    };
    // A link swapped in meanwhile is removed, never written through.
    let written = crate::worktree_guard::write_beneath(workdir, ".gitignore", next.as_bytes())
        .map_err(|error| {
            if crate::worktree_guard::is_read_only(&error) {
                StageError::ReadOnlyFile(".gitignore".to_string())
            } else if crate::worktree_guard::is_in_use(&error) {
                StageError::FileInUse(".gitignore".to_string())
            } else {
                StageError::Io(error)
            }
        })?;
    if !written {
        return Err(StageError::InvalidPath);
    }
    Ok(())
}

/// Refuses a pattern that is empty, spans several lines or has whitespace around it, except a
/// trailing space git keeps because a backslash escapes it (`name\ `, #1168).
pub(crate) fn check_patterns(patterns: &[String]) -> Result<(), StageError> {
    for pattern in patterns {
        let trailing = pattern.trim_end() != pattern
            && (pattern.trim_end_matches(' ').trim_end() != pattern.trim_end_matches(' ')
                || without_trailing_spaces(pattern) != pattern);
        if pattern.is_empty()
            || pattern.contains(['\n', '\r'])
            || pattern.trim_start() != pattern
            || trailing
        {
            return Err(StageError::InvalidPattern);
        }
    }
    Ok(())
}

/// `existing` (an ignore file's text) with each of `patterns` it doesn't list yet appended, one
/// per line; `None` when it lists them all.
fn with_patterns(existing: &str, patterns: &[String]) -> Option<String> {
    // Each line as git reads it (an escaped trailing space kept), and trimmed as before.
    let mut listed: Vec<&str> = existing
        .lines()
        .flat_map(|line| [without_trailing_spaces(line), line.trim_end()])
        .collect();
    let mut added = Vec::new();
    for pattern in patterns {
        if !listed.contains(&pattern.as_str()) {
            listed.push(pattern);
            added.push(pattern);
        }
    }
    if added.is_empty() {
        return None;
    }
    let mut next = existing.to_string();
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    for pattern in added {
        next.push_str(pattern);
        next.push('\n');
    }
    Some(next)
}

/// The file git reads for ignores on this computer only: `$GIT_COMMON_DIR/info/exclude`, so a
/// linked worktree shares its main repository's (`git rev-parse --git-path info/exclude`).
pub fn info_exclude_path(repo: &git2::Repository) -> std::path::PathBuf {
    repo.commondir().join("info").join("exclude")
}

/// Appends each of `patterns` to `$GIT_COMMON_DIR/info/exclude` ([`info_exclude_path`]), the
/// file git reads for ignores on this computer only (#1394), as [`ignore_paths`] does to
/// `.gitignore`: each pattern checked first, each written once, `info/` created when missing.
/// The file is replaced whole (written beside it, then renamed over it), so a link there is
/// refused, never written through.
pub fn exclude_paths(repo: &git2::Repository, patterns: &[String]) -> Result<(), StageError> {
    check_patterns(patterns)?;
    if patterns.is_empty() {
        return Ok(());
    }
    let path = info_exclude_path(repo);
    let existing = match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_file() => String::from_utf8(std::fs::read(&path)?)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?,
        Ok(_) => return Err(StageError::InvalidPath),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let Some(next) = with_patterns(&existing, patterns) else {
        return Ok(());
    };
    write_git_file(&path, next.as_bytes())
}

/// Writes `bytes` as the git dir file `path` whole: into a new file beside it, renamed over it,
/// so a reader never sees half of it and a link at `path` is replaced, not followed. Creates the
/// folder when missing.
pub(crate) fn write_git_file(path: &Path, bytes: &[u8]) -> Result<(), StageError> {
    let folder = path.parent().ok_or(StageError::InvalidPath)?;
    std::fs::create_dir_all(folder)?;
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    std::io::Write::write_all(&mut temp, bytes)?;
    temp.persist(path).map_err(|e| StageError::Io(e.error))?;
    Ok(())
}

/// `line` as git reads a `.gitignore` line: its trailing spaces dropped, except one a
/// backslash escapes and those before it (git's `trim_trailing_spaces`).
fn without_trailing_spaces(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut last_space = None;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b' ' => {
                last_space.get_or_insert(at);
            }
            b'\\' => {
                at += 1;
                if at == bytes.len() {
                    return line;
                }
                last_space = None;
            }
            _ => last_space = None,
        }
        at += 1;
    }
    last_space.map_or(line, |at| &line[..at])
}

/// Appends `pattern` to the repo-root `.gitignore` unless it is already listed.
pub fn ignore_path(repo: &git2::Repository, pattern: &str) -> Result<(), StageError> {
    ignore_paths(repo, &[pattern.to_string()])
}

/// Puts `path`'s index entry back to HEAD's. Inside a folder/link pair (a folder replaced by a
/// link or file, or the reverse) the pair is the unit: git's index can't hold half of it, so
/// unstaging any member, the root included, restores HEAD's entries for the whole pair (#157).
/// A staged rename unstages with its source (#137), except a source inside another staged pair:
/// its deletion belongs to that pair, which stays staged (as `git restore --staged` leaves it).
pub fn unstage_file(repo: &git2::Repository, path: &str) -> Result<(), StageError> {
    unstage_all(repo, &[path])
}

/// Unstages each of `paths` as [`unstage_file`] does, with one status scan (for the staged
/// renames) and one index write for all of them (#1155: Unstage all scanned the whole work
/// tree once per file).
fn unstage_all<S: AsRef<str>>(repo: &git2::Repository, paths: &[S]) -> Result<(), StageError> {
    let head_commit = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let head_tree = head_commit.as_ref().map(|c| c.tree()).transpose()?;
    let mut index = repo.index()?;
    // Each unit to reset, mapped to whether it is the root of a folder/link pair.
    let mut units: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
    let mut reset: Vec<String> = Vec::new();
    for path in paths {
        let path = path.as_ref();
        let root = pair_root(&index, head_tree.as_ref(), path)?;
        let pair = root.is_some();
        let unit = root.unwrap_or_else(|| path.to_string());
        // A merge's conflict entries at or below the pair can't be reset ("invalid entry mode")
        // and dropping them would lose a side of the conflict: refuse before changing anything.
        if pair && has_conflict_entries_at_or_below(&index, &unit) {
            return Err(StageError::ConflictsBelow(unit));
        }
        if units.insert(unit.clone(), pair).is_none() {
            reset.push(unit);
        }
    }
    let mut sources = std::collections::HashSet::new();
    for (new, source) in staged_renames(repo)? {
        // The unit the rename's new path is in: the path itself, or a pair it is below.
        let unit = if units.contains_key(&new) {
            Some(new.as_str())
        } else {
            new.match_indices('/')
                .map(|(at, _)| &new[..at])
                .find(|ancestor| units.get(*ancestor) == Some(&true))
        };
        let Some(unit) = unit else {
            continue;
        };
        let inside_unit = source == unit || source.starts_with(&format!("{unit}/"));
        if !inside_unit
            && !units.contains_key(&source)
            && pair_root(&index, head_tree.as_ref(), &source)?.is_none()
            && sources.insert(source.clone())
        {
            reset.push(source);
        }
    }
    let mut remove_and_reset = || -> Result<(), git2::Error> {
        for (unit, _) in units.iter().filter(|(_, pair)| **pair) {
            // libgit2 can't reset a root whose index entries sit on the other side of the
            // file/folder swap (re-adding `l` silently drops `l/a`, then "index does not contain
            // l/a"), so the pair's entries go first and the reset only adds HEAD's back. The
            // removals stay in memory and the reset writes the index once, so a failed reset
            // leaves `.git/index` as it was.
            let _ = index.remove_path(Path::new(unit));
            index.remove_dir(Path::new(unit), 0)?;
        }
        reset_entries(repo, &mut index, head_tree.as_ref(), &reset)
    };
    if let Err(error) = remove_and_reset() {
        // Drop the in-memory removals: the repository's index object is shared (the worker keeps
        // its Repository open), so a later write elsewhere would otherwise save them.
        return Err(match index.read(true) {
            Ok(()) => error.into(),
            Err(reread) => StageError::Index(git2::Error::from_str(&format!(
                "{error}; re-reading the index afterwards failed too: {reread}"
            ))),
        });
    }
    Ok(())
}

/// Puts `index`'s entries at and below each of `paths` back to `tree`'s (removed where `tree`,
/// or HEAD's absence, has none), then writes the index once: libgit2's `reset_default`, step by
/// step, but with the paths matched literally. `reset_default` reads them as globs, so
/// unstaging `[id].tsx` also unstaged `i.tsx` and `d.tsx` (#1148).
fn reset_entries(
    repo: &git2::Repository,
    index: &mut git2::Index,
    tree: Option<&git2::Tree<'_>>,
    paths: &[String],
) -> Result<(), git2::Error> {
    let mut options = git2::DiffOptions::new();
    // Reversed, as `reset_default`: the new side of each delta is the tree's entry.
    options.reverse(true).disable_pathspec_match(true);
    for path in paths {
        options.pathspec(path);
    }
    let diff = repo.diff_tree_to_index(tree, Some(&*index), Some(&mut options))?;
    let deltas: Vec<_> = diff
        .deltas()
        .map(|delta| {
            let old = delta.old_file().path_bytes().unwrap_or_default().to_vec();
            let new = delta.new_file();
            let path = new.path_bytes().unwrap_or_default().to_vec();
            (delta.status(), old, path, new.id(), u32::from(new.mode()))
        })
        .collect();
    drop(diff);
    for (status, old, path, id, mode) in deltas {
        let old = crate::worktree_guard::path_from_bytes(&old);
        match index.conflict_remove(&old) {
            Err(error)
                if status == git2::Delta::Added && error.code() == git2::ErrorCode::NotFound => {}
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        if status == git2::Delta::Deleted {
            index.remove(&old, 0)?;
        } else {
            let mut entry = crate::undo::index_entry("", id, mode);
            entry.flags = path.len().min(0xfff) as u16;
            entry.path = path;
            index.add(&entry)?;
        }
    }
    write_index(index)
}

/// True when the index has a conflict entry (stage 1–3) at `path` or below the folder `path`.
fn has_conflict_entries_at_or_below(index: &git2::Index, path: &str) -> bool {
    let below = format!("{path}/");
    index.iter().any(|entry| {
        (entry.flags >> 12) & 0x3 != 0
            && (entry.path == path.as_bytes() || entry.path.starts_with(below.as_bytes()))
    })
}

/// The root of the folder/link pair `path` belongs to, if any: the outermost of `path`'s proper
/// ancestors that is a non-folder in the index (a staged link or file that replaced the folder)
/// or in HEAD (a folder that replaced a committed link or file, with `a/…` staged), or else
/// `path` itself when it is a non-folder on one side and a folder on the other (HEAD's file or
/// link with entries below it in the index, or the index's link or file over HEAD's folder).
/// Resetting the root restores HEAD's entries at and below it.
fn pair_root(
    index: &git2::Index,
    head_tree: Option<&git2::Tree>,
    path: &str,
) -> Result<Option<String>, StageError> {
    let head_kind = |p: &str| {
        head_tree.and_then(|tree| tree.get_path(Path::new(p)).ok().map(|entry| entry.kind()))
    };
    let mut ancestor = String::new();
    let components: Vec<&str> = path.split('/').collect();
    for component in &components[..components.len().saturating_sub(1)] {
        if !ancestor.is_empty() {
            ancestor.push('/');
        }
        ancestor.push_str(component);
        let in_index = index.get_path(Path::new(&ancestor), 0).is_some();
        let in_head = head_kind(&ancestor).is_some_and(|kind| kind != Some(git2::ObjectType::Tree));
        if in_index || in_head {
            return Ok(Some(ancestor));
        }
    }
    let index_file = index.get_path(Path::new(path), 0).is_some();
    let index_folder = index_has_entries_below(index, path)?;
    let head = head_kind(path);
    let head_file = head.is_some_and(|kind| kind != Some(git2::ObjectType::Tree));
    let head_folder = head == Some(Some(git2::ObjectType::Tree));
    if (head_file && index_folder) || (index_file && head_folder) {
        return Ok(Some(path.to_string()));
    }
    Ok(None)
}

/// True when the index has a (stage-0 or conflict) entry below the folder `path`.
fn index_has_entries_below(index: &git2::Index, path: &str) -> Result<bool, StageError> {
    let prefix = format!("{path}/");
    match index.find_prefix(Path::new(&prefix)) {
        Ok(position) => Ok(index
            .get(position)
            .is_some_and(|entry| entry.path.starts_with(prefix.as_bytes()))),
        Err(e) if e.code() == git2::ErrorCode::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// The staged renames, as (new path, old path).
fn staged_renames(repo: &git2::Repository) -> Result<Vec<(String, String)>, StageError> {
    let entries = scan_status(repo).map_err(|e| StageError::Status(e.to_string()))?;
    Ok(entries
        .into_iter()
        .filter(|entry| entry.staged && entry.kind == crate::status::StatusKind::Renamed)
        .filter_map(|entry| Some((entry.path, entry.old_path?)))
        .collect())
}

/// Stages one whole hunk of the index→workdir diff, identified by the `(old_start, new_start)`
/// read from `diff::working_diff(.., staged: false, ..)` with the same `hunk` options
/// (context and algorithm).
pub fn stage_hunk(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::WholeHunk { expected: None },
        Target::Stage,
    )
}

/// Reverts one whole hunk of the index→workdir diff in the working tree.
pub fn discard_hunk(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::WholeHunk { expected: None },
        Target::Discard,
    )
}

/// Unstages one whole hunk of the HEAD→index diff.
pub fn unstage_hunk(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::WholeHunk { expected: None },
        Target::Unstage,
    )
}

/// `stage_hunk` for the hunk as the user saw it: `expected_lines` is every line's `content` of
/// the hunk as displayed; if the hunk no longer reads like that, nothing happens and
/// `HunkNotFound` is returned (#1494). The same holds for `unstage_shown_hunk` and
/// `discard_shown_hunk`.
pub fn stage_shown_hunk(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
    expected_lines: &[String],
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::WholeHunk {
            expected: Some(expected_lines),
        },
        Target::Stage,
    )
}

/// `unstage_hunk` for the HEAD→index hunk as displayed (see `stage_shown_hunk`).
pub fn unstage_shown_hunk(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
    expected_lines: &[String],
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::WholeHunk {
            expected: Some(expected_lines),
        },
        Target::Unstage,
    )
}

/// `discard_hunk` for the index→workdir hunk as displayed (see `stage_shown_hunk`).
pub fn discard_shown_hunk(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
    expected_lines: &[String],
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::WholeHunk {
            expected: Some(expected_lines),
        },
        Target::Discard,
    )
}

pub(crate) struct FoundHunk {
    pub(crate) old_absent: bool,
    pub(crate) new_absent: bool,
    pub(crate) old_mode: u32,
    pub(crate) new_mode: u32,
    pub(crate) lines: Vec<PatchLine>,
}

/// Re-walks `diff` the same way `diff::hunks_from_diff` does and returns the lines of the hunk
/// at `(old_start, new_start)` with their raw libgit2 origins, so indices line up with the UI.
/// Only `path`'s own delta counts: a literal pathspec `d` also matches `d/…` (#116).
pub(crate) fn find_hunk(
    diff: &git2::Diff,
    path: &str,
    old_start: u32,
    new_start: u32,
) -> Result<FoundHunk, StageError> {
    use std::cell::{Cell, RefCell};
    let found: RefCell<Option<FoundHunk>> = RefCell::new(None);
    let in_target = Cell::new(false);
    diff.foreach(
        &mut |_, _| true,
        None,
        Some(&mut |delta, hunk| {
            let is_target = found.borrow().is_none()
                && hunk.old_start() == old_start
                && hunk.new_start() == new_start
                && crate::diff::delta_is_one_of(&delta, &[path]);
            in_target.set(is_target);
            if is_target {
                let old_absent =
                    matches!(delta.status(), git2::Delta::Untracked | git2::Delta::Added);
                let new_absent = matches!(delta.status(), git2::Delta::Deleted);
                *found.borrow_mut() = Some(FoundHunk {
                    old_absent,
                    new_absent,
                    old_mode: u32::from(delta.old_file().mode()),
                    new_mode: u32::from(delta.new_file().mode()),
                    lines: Vec::new(),
                });
            }
            true
        }),
        Some(&mut |_, _, line| {
            if in_target.get() {
                if let Some(h) = found.borrow_mut().as_mut() {
                    h.lines.push(PatchLine {
                        origin: line.origin(),
                        content: line.content().to_vec(),
                    });
                }
            }
            true
        }),
    )?;
    found.into_inner().ok_or(StageError::HunkNotFound)
}

/// Which lines of the target hunk to apply.
enum Selection<'a> {
    /// Every `+`/`-` line (the whole-hunk operations); with `expected`, only while the hunk still
    /// reads exactly like that (#1494).
    WholeHunk { expected: Option<&'a [String]> },
    /// Indices into the hunk's lines as `diff::hunks_from_diff` emits them, plus every line's
    /// content as the caller displayed it; the hunk must still read exactly like that.
    Lines {
        indices: &'a [u32],
        expected: &'a [String],
    },
}

/// The three operations; each fixes which diff the hunk comes from, the patch direction and
/// where it is applied.
#[derive(Clone, Copy)]
enum Target {
    /// index→workdir hunk, forward, onto the index.
    Stage,
    /// HEAD→index hunk, reversed, onto the index.
    Unstage,
    /// index→workdir hunk, reversed, onto the working tree.
    Discard,
}

/// Single path for every hunk and line operation: re-diff exactly as `diff::working_diff` does,
/// find the hunk, build a one-hunk patch from the selection (`line_patch`), apply it.
fn apply_selection(
    repo: &git2::Repository,
    path: &str,
    (old_start, new_start): (u32, u32),
    hunk_opts: HunkOptions,
    selection: Selection,
    target: Target,
) -> Result<(), StageError> {
    if matches!(target, Target::Discard) {
        crate::valueless_setting::refuse_for_checkout::<StageError>(repo)?;
    }
    if matches!(target, Target::Stage) {
        let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
        checked_relative(path)?;
        // The index→workdir diff reads through the link; git refuses the path instead.
        refuse_beyond_symlink(workdir, path)?;
    }
    let (staged_side, direction, location) = match target {
        Target::Stage => (false, Direction::Forward, git2::ApplyLocation::Index),
        Target::Unstage => (true, Direction::Reverse, git2::ApplyLocation::Index),
        Target::Discard => (false, Direction::Reverse, git2::ApplyLocation::WorkDir),
    };
    let mut opts = working_diff_options(path, staged_side, &hunk_opts.diff_options());
    let diff = if staged_side {
        let head_tree = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
        repo.diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))?
    } else {
        repo.diff_index_to_workdir(None, Some(&mut opts))?
    };
    let hunk = find_hunk(&diff, path, old_start, new_start)?;
    // Staging writes the work tree's bytes as a blob, a discard the index's to the work tree,
    // both unfiltered (#1063). Unstaging moves blobs only.
    if !matches!(target, Target::Unstage) {
        crate::external_filter::refuse_paths_raw::<StageError, _>(repo, [path])?;
    }
    if matches!(target, Target::Discard) {
        let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
        refuse_beyond_symlink(workdir, path)?;
        ensure_no_symlinked_parent(workdir, checked_relative(path)?)?;
        // Reverting the hunk would recreate the folder over that file, as `discard_file`
        // refuses to (#154, #213).
        if let Some(parent) = crate::worktree_guard::file_in_place_of_folder(workdir, path)? {
            return Err(StageError::FolderIsNowAFile {
                path: path.to_string(),
                parent,
            });
        }
    }
    // `(old_start, new_start)` survives edits elsewhere in the hunk, so the selection only means
    // what the user saw if the content is unchanged.
    let expected = match selection {
        Selection::Lines { expected, .. } => Some(expected),
        Selection::WholeHunk { expected } => expected,
    };
    if let Some(expected) = expected {
        let current = hunk
            .lines
            .iter()
            .map(|l| String::from_utf8_lossy(&l.content));
        if !current.eq(expected
            .iter()
            .map(|e| std::borrow::Cow::Borrowed(e.as_str())))
        {
            return Err(StageError::HunkNotFound);
        }
    }
    let all_changed: Vec<u32>;
    let line_indices = match selection {
        Selection::Lines { indices, .. } => indices,
        Selection::WholeHunk { .. } => {
            all_changed = (0..hunk.lines.len() as u32)
                .filter(|&i| matches!(hunk.lines[i as usize].origin, '+' | '-'))
                .collect();
            &all_changed
        }
    };
    let file = FileRef {
        path,
        old_absent: hunk.old_absent,
        new_absent: hunk.new_absent,
        old_mode: hunk.old_mode,
        new_mode: hunk.new_mode,
        // Emptying the index side of an added/deleted file removes the entry, like `git add`
        // of a deletion. The working tree never loses a file here — deleting an untracked
        // file is `discard_file`'s job, behind its own confirmation.
        allow_delete: !matches!(target, Target::Discard),
    };
    let patch = line_patch::build(
        &file,
        &HunkRef {
            old_start,
            new_start,
        },
        &hunk.lines,
        line_indices,
        direction,
    )?;
    let parsed = git2::Diff::from_buffer(&patch).map_err(not_applicable_or_index)?;
    if !matches!(target, Target::Discard) {
        return repo
            .apply(&parsed, location, None)
            .map_err(not_applicable_or_index);
    }
    // libgit2 reads a link in the working tree through it (#586): a link's hunk is left out of
    // its apply and written here, as `apply_patch` writes one (#563), once the link points
    // where the hunk says it does now.
    let workdir = repo.workdir().ok_or(StageError::NoWorkdir)?;
    // Reverting a link's removal while a file stands in its place (a type change).
    let link_over_a_file = parsed.deltas().any(|delta| {
        crate::patch::is_link(&delta)
            && delta.status() == git2::Delta::Added
            && delta
                .new_file()
                .path()
                .is_some_and(|p| workdir.join(p).symlink_metadata().is_ok())
    });
    if link_over_a_file {
        return Err(StageError::SelectionNotApplicable);
    }
    let links = crate::patch::check_links(repo, workdir, &parsed, ApplyTarget::WorkTree)
        .map_err(link_error)?;
    // The options are set up where they stay: git2 keeps a pointer to them for the callback.
    let mut before = git2::ApplyOptions::new();
    crate::patch::skip_links(&mut before);
    crate::hardlink::before_apply(repo, &parsed, location, &mut before);
    let mut apply = git2::ApplyOptions::new();
    crate::patch::skip_links(&mut apply);
    repo.apply(&parsed, location, Some(&mut apply))
        .map_err(not_applicable_or_index)?;
    crate::patch::write_links(repo, workdir, &links, ApplyTarget::WorkTree).map_err(link_error)
}

/// A link's hunk that doesn't apply is a selection that doesn't apply; anything else is
/// reported as it is.
fn link_error(e: PatchError) -> StageError {
    match e {
        PatchError::DoesNotApply(_) | PatchError::Unreadable(_) => {
            StageError::SelectionNotApplicable
        }
        PatchError::Git(e) => StageError::Index(e),
        PatchError::Io(e) => StageError::Io(e),
        other => StageError::Index(git2::Error::from_str(&other.to_string())),
    }
}

/// Only a patch libgit2 can't parse or apply means "this selection doesn't work"; anything else
/// (a locked index, I/O, the object database) is a real failure and is reported as such.
fn not_applicable_or_index(e: git2::Error) -> StageError {
    if e.code() == git2::ErrorCode::ApplyFail || e.class() == git2::ErrorClass::Patch {
        StageError::SelectionNotApplicable
    } else {
        StageError::Index(e)
    }
}

/// Stages only the hunk lines at `line_indices` (indices into the index→workdir hunk as
/// `diff::working_diff` returns it). `expected_lines` is every line's `content` of the hunk as
/// displayed; if the hunk no longer matches it, nothing happens and `HunkNotFound` is returned.
/// The same holds for `unstage_lines` and `discard_lines`.
pub fn stage_lines(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
    line_indices: &[u32],
    expected_lines: &[String],
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::Lines {
            indices: line_indices,
            expected: expected_lines,
        },
        Target::Stage,
    )
}

/// Unstages only the hunk lines at `line_indices` (indices into the HEAD→index hunk).
pub fn unstage_lines(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
    line_indices: &[u32],
    expected_lines: &[String],
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::Lines {
            indices: line_indices,
            expected: expected_lines,
        },
        Target::Unstage,
    )
}

/// Reverts only the hunk lines at `line_indices` in the working tree (indices into the
/// index→workdir hunk).
pub fn discard_lines(
    repo: &git2::Repository,
    path: &str,
    old_start: u32,
    new_start: u32,
    hunk: HunkOptions,
    line_indices: &[u32],
    expected_lines: &[String],
) -> Result<(), StageError> {
    apply_selection(
        repo,
        path,
        (old_start, new_start),
        hunk,
        Selection::Lines {
            indices: line_indices,
            expected: expected_lines,
        },
        Target::Discard,
    )
}

/// Writes `index` to its file, counted in tests (#1155: a multi-path call writes it once).
fn write_index(index: &mut git2::Index) -> Result<(), git2::Error> {
    #[cfg(test)]
    work::INDEX_WRITES.with(|count| count.set(count.get() + 1));
    index.write()
}

/// A full status scan, counted in tests (#1155: a multi-path call scans once).
fn scan_status(
    repo: &git2::Repository,
) -> Result<Vec<crate::status::StatusEntry>, crate::status::StatusError> {
    #[cfg(test)]
    work::STATUS_SCANS.with(|count| count.set(count.get() + 1));
    crate::status::status(repo)
}

/// A checkout's result, the checkout counted in tests (#1155).
fn count_checkout<T>(result: T) -> T {
    #[cfg(test)]
    work::CHECKOUTS.with(|count| count.set(count.get() + 1));
    result
}

/// What the staging commands did, counted per test thread (#1155).
#[cfg(test)]
pub(crate) mod work {
    use std::cell::Cell;

    thread_local! {
        pub(crate) static INDEX_WRITES: Cell<usize> = const { Cell::new(0) };
        pub(crate) static STATUS_SCANS: Cell<usize> = const { Cell::new(0) };
        pub(crate) static CHECKOUTS: Cell<usize> = const { Cell::new(0) };
    }

    /// (index writes, status scans, checkouts) since the last call.
    pub(crate) fn take() -> (usize, usize, usize) {
        (
            INDEX_WRITES.with(|count| count.replace(0)),
            STATUS_SCANS.with(|count| count.replace(0)),
            CHECKOUTS.with(|count| count.replace(0)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with `tracked` committed files `t00`…, each then edited, and `new`
    /// untracked files `n00`….
    fn changed(tracked: usize, new: usize) -> (tempfile::TempDir, git2::Repository) {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        for i in 0..tracked {
            std::fs::write(dir.path().join(format!("t{i:02}")), "one\n").unwrap();
        }
        {
            let mut index = repo.index().unwrap();
            index
                .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
                .unwrap();
            index.write().unwrap();
            let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
            let sig = git2::Signature::now("t", "t@example.com").unwrap();
            repo.commit(Some("HEAD"), &sig, &sig, "base", &tree, &[])
                .unwrap();
        }
        for i in 0..tracked {
            std::fs::write(dir.path().join(format!("t{i:02}")), "two\n").unwrap();
        }
        for i in 0..new {
            std::fs::write(dir.path().join(format!("n{i:02}")), "new\n").unwrap();
        }
        (dir, repo)
    }

    fn all_paths(tracked: usize, new: usize) -> Vec<String> {
        (0..tracked)
            .map(|i| format!("t{i:02}"))
            .chain((0..new).map(|i| format!("n{i:02}")))
            .collect()
    }

    /// (staged, unstaged) entries.
    fn counts(repo: &git2::Repository) -> (usize, usize) {
        let entries = crate::status::status(repo).unwrap();
        let staged = entries.iter().filter(|entry| entry.staged).count();
        (staged, entries.len() - staged)
    }

    #[test]
    fn staging_many_paths_writes_the_index_once() {
        let (_dir, repo) = changed(30, 30);
        work::take();

        stage_paths(&repo, &all_paths(30, 30)).unwrap();

        let (writes, scans, _) = work::take();
        assert_eq!((writes, scans), (1, 0), "(index writes, status scans)");
        assert_eq!(counts(&repo), (60, 0), "(staged, unstaged)");
    }

    #[test]
    fn unstaging_many_paths_scans_the_status_once_and_writes_the_index_once() {
        let (_dir, repo) = changed(30, 30);
        stage_paths(&repo, &all_paths(30, 30)).unwrap();
        work::take();

        unstage_paths(&repo, &all_paths(30, 30)).unwrap();

        let (writes, scans, _) = work::take();
        assert_eq!((writes, scans), (1, 1), "(index writes, status scans)");
        assert_eq!(counts(&repo), (0, 60), "(staged, unstaged)");
    }

    #[test]
    fn discarding_many_paths_scans_the_status_once_and_checks_out_once() {
        let (_dir, repo) = changed(30, 30);
        work::take();

        discard_all_unstaged(&repo, &all_paths(30, 30)).unwrap();

        let (writes, scans, checkouts) = work::take();
        assert_eq!(
            (writes, scans, checkouts),
            (0, 1, 1),
            "(index writes, status scans, checkouts)"
        );
        assert_eq!(counts(&repo), (0, 0), "(staged, unstaged)");
    }

    /// Only a path with an intent-to-add mark keeps libgit2 from writing the stat data of what
    /// the discard wrote (#1173): the others are recorded as written, as before.
    #[test]
    fn a_discard_records_the_written_files_stat_data() {
        let (dir, repo) = changed(2, 0);
        let indexed_size = |path: &str| {
            let mut index = repo.index().unwrap();
            index.read(true).unwrap();
            index.get_path(Path::new(path), 0).unwrap().file_size
        };
        std::fs::write(dir.path().join("t00"), "a much longer edit\n").unwrap();
        stage_file(&repo, "t00").unwrap();
        std::fs::write(dir.path().join("t00"), "x\n").unwrap();
        let mut index = repo.index().unwrap();
        index.read(true).unwrap();
        // A stale size: the stat data no longer matches what the discard will write.
        let mut entry = index.get_path(Path::new("t00"), 0).unwrap();
        entry.file_size = 1;
        index.add(&entry).unwrap();
        index.write().unwrap();

        discard_all_unstaged(&repo, &["t00".to_string(), "t01".to_string()]).unwrap();

        assert_eq!(indexed_size("t00"), "a much longer edit\n".len() as u32);
    }

    /// git's `trim_trailing_spaces` (dir.c) on the same lines.
    #[test]
    fn trailing_spaces_are_dropped_as_git_drops_them() {
        for (line, read) in [
            ("a", "a"),
            ("a  ", "a"),
            ("a\\ ", "a\\ "),
            ("a\\  ", "a\\ "),
            ("a \\ ", "a \\ "),
            ("a\\\\ ", "a\\\\"),
            ("a\\", "a\\"),
            ("a \\", "a \\"),
            ("  ", ""),
            ("", ""),
        ] {
            assert_eq!(without_trailing_spaces(line), read, "{line:?}");
        }
    }
}
