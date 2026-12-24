use crate::worktree_guard::has_symlinked_ancestor;
use git2::{ErrorClass, ErrorCode, Repository, StashFlags};
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StashError {
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
    #[error("There are no changes to stash.")]
    NothingToStash,
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("Resolve the current conflicts before applying a stash.")]
    UnresolvedConflicts,
    /// The index has conflicts: a stash can't record them (git and libgit2 refuse, "cannot
    /// create a tree from a not fully merged index"), and the path-limited stash would flatten
    /// them to HEAD's entry while the merge stays in progress.
    #[error("Resolve the current conflicts before stashing.")]
    ConflictsBeforeStash,
    #[error("Commit or unstage your staged changes before applying a stash.")]
    StagedChanges,
    #[error("Applying this stash would overwrite local changes to the same files. Commit, stash or discard them first.")]
    WouldOverwrite,
    #[error("The stash's staged changes conflict with the current files. Use \"Apply as unstaged\" or \"Pop as unstaged\" instead.")]
    IndexConflict,
    #[error("No stash with id {0}.")]
    NotAStash(String),
    #[error("'{0}' is beyond a symbolic link.")]
    BeyondSymlink(String),
    #[error("The stash list changed; refresh and try again.")]
    StashListChanged,
    /// A selected tracked path is a real directory now but a symlink, file or submodule in
    /// HEAD (or the index, with keep-index). Reverting it would make the checkout replace the
    /// directory and silently delete anything in it the stash does not hold (ignored files,
    /// untracked files when they are left out). git refuses this too.
    #[error("Can't stash '{path}': it was {was} and is now a directory. Commit or move its contents first.")]
    DirectoryReplacedNonDirectory { path: String, was: &'static str },
    /// A folder on the way to a selected tracked path was replaced by the file `parent`: the
    /// revert couldn't put the folder back (#154).
    #[error("Can't stash '{path}': '{parent}' is now a file, not a folder. Move or delete '{parent}' first.")]
    FolderIsNowAFile { path: String, parent: String },
    #[error("This stash can't be applied here because a directory was replaced by a symbolic link; use git stash apply from a terminal.")]
    SymlinkReplacedByDirectory,
    /// The stash holds the untracked file `0` (it replaced a folder of that name), but the
    /// stash's tracked changes, merged with HEAD, keep files in that folder or a file at that
    /// path (HEAD changed them since). Nothing is written (#186, #229).
    #[error("This stash can't be applied here: its untracked file '{0}' needs the folder '{0}' gone, but the folder still holds tracked files. Commit or move them first; the stash is kept.")]
    FileReplacedFolder(String),
    /// The stash holds an untracked file where the worktree now has a folder the stash knows
    /// nothing about (it appeared after stashing).
    #[error("The untracked file '{0}' in this stash would overwrite the folder '{0}'; move the folder first.")]
    UntrackedOverFolder(String),
    /// Stashing without untracked files resets `tracked`, which deletes the untracked file
    /// `untracked` in its way (a file where `tracked`'s folder was, or a file inside a folder
    /// that replaced the file `tracked`). git deletes it; Browsitory refuses (#186).
    #[error("Stashing would delete the untracked file '{untracked}', which is in the way of '{tracked}'. Turn on Include untracked files, or move '{untracked}' first.")]
    UntrackedInTheWay { untracked: String, tracked: String },
    /// Stash all resets `tracked`, which deletes the ignored file or folder `ignored` in its
    /// way, with or without untracked files (ignored files are never stashed). git deletes it;
    /// Browsitory refuses (#208).
    #[error("Stashing would delete the ignored '{ignored}', which is in the way of the tracked '{tracked}'. Move '{ignored}' first.")]
    IgnoredInTheWay { ignored: String, tracked: String },
    /// Stash all resets to the committed version of a path the index no longer has, which
    /// overwrites the ignored file or folder there: the stash doesn't record it (`git rm
    /// --cached`, then ignored, then edited). git records it; Browsitory refuses (#208).
    #[error("Stashing would overwrite the ignored '{0}' with its committed version. Commit the removal of '{0}' first, or move it.")]
    IgnoredOverwritten(String),
    /// A file the stash would take whose name isn't valid UTF-8 (#1363), named as git quotes
    /// it: Browsitory's stash works on paths as text, so it refuses rather than leave it behind.
    #[error("Can't stash '{0}': its name isn't valid UTF-8. Nothing was stashed; rename it, or use git stash on the command line.")]
    NonUtf8Path(String),
    /// Stash all resets `tracked`, which deletes the untracked repository in `path` (its
    /// history included), with or without untracked files (a nested repository is never
    /// stashed). git deletes it; Browsitory refuses (#211).
    #[error("Stashing would delete the repository in '{path}', which is in the way of the tracked '{tracked}'. Move '{path}' first.")]
    RepositoryInTheWay { path: String, tracked: String },
    /// The stash holds the untracked file `untracked` below the path `file`, which the index
    /// has as a file (the stash also holds the file's deletion, or the file was committed
    /// later). libgit2 merges the untracked files against the index, so it would leave
    /// `<file>~Updated upstream` and report success (#206).
    #[error("This stash can't be applied here: its untracked file '{untracked}' needs a folder where '{file}' is tracked. Commit the deletion of '{file}' first, then apply it; the stash is kept.")]
    UntrackedBelowTrackedFile { untracked: String, file: String },
    /// The index has the gitlink `0` that HEAD doesn't (`git add lib` with `lib` holding its own
    /// repository) and `.gitmodules` doesn't register it. libgit2's stash can't record it ("cannot
    /// create blob from '…/lib': it is a directory"); git can (#244).
    #[error("'{0}' is a repository inside this one. Add it as a submodule or remove it from the index first.")]
    EmbeddedRepository(String),
    /// The same for a submodule `.gitmodules` registers but HEAD doesn't have yet (#244).
    #[error("Can't stash the new submodule '{0}'. Commit it first, or remove it from the index.")]
    NewSubmodule(String),
    /// The same for a new gitlink whose folder is gone or holds no repository (#244).
    #[error("Can't stash '{0}': the index links it to another repository, and that link isn't committed yet. Remove '{0}' from the index first.")]
    NewGitlink(String),
    /// Stash file… on the new path `path` of the staged rename of `old`, while the worktree has
    /// a new file (or folder) at `old`: stashing the rename would also take it.
    #[error("Can't stash '{path}' on its own: it was renamed from '{old}', and '{old}' exists again. Stash '{old}' too, or move it first.")]
    RenameSourceRecreated { path: String, old: String },
    /// Where names fold: a stashed path differs only in case from `other` in HEAD or the
    /// index (a case-only rename). The stash couldn't revert it.
    #[error("Can't stash '{path}': it differs from '{other}' only in case. Commit the rename first, or undo it.")]
    CaseOnlyRename { path: String, other: String },
    /// Where names fold (macOS): like `CaseOnlyRename`, but `path` and `other` differ only in
    /// Unicode normalization, an accented letter composed (`é`, U+00E9) in one and decomposed
    /// (`e` + U+0301) in the other, so they look identical (#404).
    #[error("Can't stash '{path}': it differs from '{other}' only in how its accented letters are encoded, which this drive takes for one name. Commit the rename first, or undo it.")]
    NormalizationOnlyRename { path: String, other: String },
    /// Where names fold: HEAD or the index holds both `path` and `other`, which libgit2's
    /// ignore-case index takes for one entry (`A` and `a`, committed on a case-sensitive drive).
    /// The forced checkout after libgit2's stash dropped one of them from the index, and
    /// depending on directory order from the worktree too (#392). On macOS and Windows also two
    /// index names only the drive folds, when Stash file… picks one (#389).
    #[error("Can't stash: '{path}' and '{other}' differ only in case, and stashing would remove one of them. Rename one of the two in the repository first, or stash only other files.")]
    CasePair { path: String, other: String },
    /// Stash lines (#1320) of a file whose lines can't be stashed on their own.
    #[error("Can't stash lines of '{path}': it {why}. Stash the whole file instead.")]
    WholeFileOnly { path: String, why: &'static str },
    /// Stash lines (#1320): the hunk is gone or reads otherwise than when it was shown.
    #[error(
        "The diff changed since it was shown, so nothing was stashed. Select the lines again."
    )]
    HunkChanged,
    /// Stash lines (#1320): the selection can't be written as a patch on its own.
    #[error("The selected lines can't be stashed on their own. Select more of the hunk.")]
    LinesNotApplicable,
    #[error("{0}")]
    LinkedFolder(#[from] crate::LinkedFolder),
    #[error(transparent)]
    CaseCollision(#[from] crate::CaseCollision),
    /// `core.ignorecase` is on and the step's result holds two paths that differ only in case
    /// which HEAD doesn't (#522): the index would keep only one. Nothing the step would write
    /// was written.
    #[error(transparent)]
    CasePairBroughtIn(#[from] crate::CasePairBroughtIn),
    /// libgit2 would merge a file and a folder of the same name without a conflict; nothing was
    /// changed and the stash is kept (#410).
    #[error(transparent)]
    FileFolderConflict(#[from] crate::FileFolderConflict),
    /// `core.ignorecase` can't be read, so the case checks can't run and libgit2's checkout
    /// could stop half-way (#225, #369). Nothing is written.
    #[error(transparent)]
    CaseConfig(#[from] crate::CaseConfigUnreadable),
    /// Windows: a stash apply (or pop) stopped at a file another program holds open; what its
    /// checkout had written was put back and the stash is kept (#321).
    #[error(transparent)]
    HeldOpen(#[from] crate::HeldOpen),
    /// A file to stash or write uses an external filter driver (#1063); nothing changed.
    #[error(transparent)]
    ExternalFilter(#[from] crate::ExternalFilter),
    /// A setting written without a value that libgit2 would crash on (#1182); nothing
    /// changed.
    #[error(transparent)]
    ValuelessSetting(#[from] crate::ValuelessSetting),
}

/// Refuses when `stash@{index}` is not the stash `expected` names: the caller's list is stale
/// (another tool stashed, dropped or popped), and acting on the index would hit another stash.
fn ensure_stash_at(
    repo: &Repository,
    index: usize,
    expected: Option<&str>,
) -> Result<(), StashError> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let actual = repo
        .reflog("refs/stash")
        .ok()
        .and_then(|reflog| reflog.get(index).map(|entry| entry.id_new().to_string()));
    if actual.as_deref() == Some(expected) {
        Ok(())
    } else {
        Err(StashError::StashListChanged)
    }
}

impl From<crate::diff::DiffError> for StashError {
    fn from(error: crate::diff::DiffError) -> Self {
        match error {
            crate::diff::DiffError::Diff(error) => StashError::Git(error),
            // Compare-only variants; the stash code never calls a compare, but keep the message.
            other => StashError::Git(git2::Error::from_str(&other.to_string())),
        }
    }
}

/// Result of applying (or popping) a stash. `Conflicted` means the stash applied but left
/// conflicts in the index (and markers in the files); `repo.state()` stays `Clean`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StashApplyOutcome {
    Applied,
    Conflicted { files: Vec<String> },
}

/// The files a stash changed: `tracked` against the HEAD it was made on, `untracked` from its
/// untracked-files commit (parentless, so `diff::commit_diff` on `untracked_commit_id` shows each
/// as a whole-file add).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashFiles {
    pub tracked: Vec<String>,
    pub untracked: Vec<String>,
    pub untracked_commit_id: Option<String>,
}

/// What to stash, like `git stash push [-m <message>] [--keep-index] [-u] [-- <paths>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashOptions {
    /// `None`, empty or whitespace-only → libgit2's default "WIP on <branch>: …".
    pub message: Option<String>,
    /// Stash staged changes but also leave them staged in the index and worktree.
    pub keep_index: bool,
    pub include_untracked: bool,
    /// Literal file paths limiting the stash; empty stashes everything.
    pub paths: Vec<String>,
    /// Literal file paths the stash leaves alone, of `paths` or of everything: the files under a
    /// filter driver or working-tree-encoding Browsitory can't run, which Stash all and a
    /// selection leave out (#1107).
    pub leave_out: Vec<String>,
}

impl Default for StashOptions {
    fn default() -> Self {
        Self {
            message: None,
            keep_index: false,
            include_untracked: true,
            paths: Vec::new(),
            leave_out: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashEntry {
    pub index: usize,
    pub message: String,
    pub commit_id: String,
    /// The commit the stash was made on: its commit's first parent (#1254).
    pub base_id: Option<String>,
    /// The branch the stash was made on, from git's message (`WIP on <branch>: …`, `On
    /// <branch>: …`); `None` for a message in another form. A detached HEAD is `(no branch)`.
    pub branch: Option<String>,
    /// When the stash was made: its commit's time, seconds since the epoch.
    pub timestamp: i64,
    /// How many files it holds: tracked changes against the commit it was made on, plus
    /// untracked files.
    pub file_count: usize,
    /// It recorded staged changes (its index commit differs from its base), so "Restore staged
    /// changes" makes a difference when applying it (#657).
    pub has_staged_changes: bool,
}

/// The branch in git's stash message: `WIP on <branch>: …` or `On <branch>: …`.
fn stash_branch(message: &str) -> Option<String> {
    let rest = message
        .strip_prefix("WIP on ")
        .or_else(|| message.strip_prefix("On "))?;
    let (branch, _) = rest.split_once(": ")?;
    (!branch.is_empty()).then(|| branch.to_string())
}

/// Saves a stash with `opts`.
///
/// Without paths this is libgit2's `stash_save2`. With paths Browsitory builds the stash itself
/// (`save_path_limited_stash`): libgit2 1.9.6's path-limited stash (`stash_save_ext` with a
/// pathspec) resets the *whole* index and worktree to HEAD afterwards, silently discarding
/// changes to files outside the paths, and git2 0.21's `StashSaveOptions` cannot pass a message.
pub fn save_stash(repo: &mut Repository, opts: &StashOptions) -> Result<(), StashError> {
    crate::valueless_setting::refuse_for_checkout::<StashError>(repo)?;
    let message = opts
        .message
        .as_deref()
        .map(str::trim)
        .filter(|message| !message.is_empty());
    // First, strictly and on every OS (#369): the case checks below need the value, and the
    // path-limited route writes the stash commit and `refs/stash`, then removes the links it
    // stashed, before its checkout, which refuses an invalid value while parsing attributes and
    // ignore rules. Refusing then would leave the stash written and the worktree half reset.
    crate::worktree_guard::core_ignorecase(repo)?;
    // Before any route: the path-limited stash (Stash file…, and Stash all when it takes that
    // route) would record the conflicted file with its markers and put HEAD's entry back in
    // the index, leaving the merge in progress, so the next commit would drop the other side.
    let mut index = repo.index()?;
    // Reload if another tool (a terminal merge) changed it since the repository was opened.
    index.read(false)?;
    if index.has_conflicts() {
        return Err(StashError::ConflictsBeforeStash);
    }
    refuse_staged_repository(repo, &index, &opts.paths)?;
    let left_out = |path: &String| opts.leave_out.contains(path);
    if !opts.paths.is_empty() {
        let paths: Vec<String> = opts
            .paths
            .iter()
            .filter(|path| !left_out(path))
            .cloned()
            .collect();
        if paths.is_empty() {
            return Err(StashError::NothingToStash);
        }
        // Stashed raw, then reset to HEAD's blob unfiltered (#1063).
        crate::external_filter::refuse_paths_raw::<StashError, _>(repo, &paths)?;
        let picked = StashOptions {
            paths,
            ..opts.clone()
        };
        return save_path_limited_stash(repo, &picked, message, true, None);
    }
    // Before `entry_in_the_way`, which on macOS and Windows takes the deleted `Old` of a
    // case-only rename for an ignored file removed from the index (#370).
    refuse_staged_case_only_rename(repo, &index)?;
    // One status pass and one walk of HEAD's tree for every check below (#243).
    let scan = WorktreeScan::new(repo)?;
    scan.refuse_non_utf8(opts.include_untracked)?;
    // The changes to stash: all but those left out (#1107), which take the path-limited route.
    let changed = scan.changed_paths(opts.include_untracked);
    let leaves_out = changed.iter().any(left_out);
    let kept: Vec<String> = changed.into_iter().filter(|path| !left_out(path)).collect();
    // Before either route below. libgit2's stash stores and resets through the filters, so only
    // a driver Browsitory doesn't run is refused there; the path-limited route stores raw and
    // resets to HEAD's blobs unfiltered, so it refuses every driver (#1063, #1470).
    if leaves_out {
        crate::external_filter::refuse_paths_raw::<StashError, _>(repo, &kept)?;
    } else {
        crate::external_filter::refuse_paths::<StashError, _>(repo, &kept)?;
    }
    let head_files = head_files(repo)?;
    // The reset after stashing would delete an untracked file (#186), an ignored file or folder
    // (#208) or a nested repository (#211) in the way of a tracked path. The path-limited stash
    // checks only its own paths.
    if let Some(InTheWay {
        path,
        tracked,
        kind,
    }) = entry_in_the_way(
        repo,
        &scan,
        &head_files,
        opts.keep_index,
        opts.include_untracked,
    )? {
        return Err(match kind {
            Kind::Untracked => StashError::UntrackedInTheWay {
                untracked: path,
                tracked,
            },
            Kind::Ignored => StashError::IgnoredInTheWay {
                ignored: path,
                tracked,
            },
            Kind::Repository => StashError::RepositoryInTheWay { path, tracked },
            Kind::IgnoredOverwritten => StashError::IgnoredOverwritten(path),
        });
    }
    // libgit2's stash records and resets in one call, and its forced reset writes through a
    // symlink that replaced a tracked file or folder (#114). With such a link, stash every
    // changed path through Browsitory's path-limited stash instead: a file link is stashed and
    // then replaced by the file, a folder link is refused (`BeyondSymlink`).
    // The same route keeps a nested repository or ignored files in an untracked folder, which
    // libgit2's reset with untracked files would delete (see `kept_entry_in_untracked_folder`),
    // and an edit to a file removed from the index, which libgit2 loses or records twice (see
    // `edit_removed_from_index`).
    // And a skip-worktree entry (every file outside a sparse checkout, #1184): libgit2's stash
    // records its missing file as deleted, and its reset writes the file and drops the mark.
    // And a link kept as a file (`changes_link_kept_as_file`, #802), or a file libgit2's CRLF
    // filter cleans otherwise than git (`cleans_a_file_otherwise`, #1229).
    // And every stash with untracked files (#1243): libgit2 builds its untracked-files tree from
    // a diff of the index's tree against the worktree that ignores the index's stat data, so it
    // reads and hashes every tracked file, changed or not. On a large repository that takes
    // seconds, all of them under the worker's state lock; the path-limited stash reads only the
    // files it stashes and reverts only those. Not with a staged submodule change, which it
    // leaves out (`staged_gitlink_change`), nor with names that fold together where the drive or
    // the index folds them (`names_fold_together`), which its checks refuse or trip over.
    if leaves_out
        || (opts.include_untracked
            && !staged_gitlink_change(repo, &index)?
            && !names_fold_together(repo, &index, &kept)?)
        || crate::worktree_guard::has_hazard(repo)?
        || index
            .iter()
            .any(|entry| entry.flags_extended & crate::index_marks::SKIP_WORKTREE != 0)
        || (opts.include_untracked && kept_entry_in_untracked_folder(repo, &scan, &head_files)?)
        || edit_removed_from_index(repo)?
        || changes_link_kept_as_file(repo, &index, &scan)?
        || cleans_a_file_otherwise(repo, &index, &scan)
    {
        if kept.is_empty() {
            return Err(StashError::NothingToStash);
        }
        let routed = StashOptions {
            paths: kept,
            ..opts.clone()
        };
        // With nothing left out, `kept` is every change the scan found, so it also gives the
        // selection (#1243).
        let scan = (!leaves_out).then_some(&scan);
        return save_path_limited_stash(repo, &routed, message, false, scan);
    }
    // libgit2's stash takes one identity for author and committer; git's has both.
    let signature = crate::identity::author(repo)?;
    let mut flags = StashFlags::empty();
    if opts.keep_index {
        flags |= StashFlags::KEEP_INDEX;
    }
    if opts.include_untracked {
        flags |= StashFlags::INCLUDE_UNTRACKED;
    }
    // libgit2's reset after stashing writes each changed file in place; give one with other
    // hard links a name of its own first, as git's reset does (#420).
    crate::hardlink::before_writing(repo, &scan.changed_paths(false));
    // `stash_save2` (not `stash_save`) because it accepts a `None` message, letting libgit2
    // generate its own default ("WIP on <branch>: <short> <summary>").
    repo.stash_save2(&signature, message, Some(flags))
        .map_err(|error| {
            if error.code() == ErrorCode::NotFound && error.class() == ErrorClass::Stash {
                StashError::NothingToStash
            } else {
                StashError::Git(error)
            }
        })?;
    if message.is_none() {
        reencode_default_message(repo)?;
    }
    Ok(())
}

/// Lines of one hunk of a tracked file's unstaged diff to stash (#1320), as the diff pane showed
/// them: the hunk at `(old_start, new_start)` read with `hunk`, `line_indices` into its lines,
/// `expected_lines` every line's content as displayed.
#[derive(Debug, Clone, Copy)]
pub struct LineStash<'a> {
    pub path: &'a str,
    pub old_start: u32,
    pub new_start: u32,
    pub hunk: crate::diff::HunkOptions,
    pub line_indices: &'a [u32],
    pub expected_lines: &'a [String],
    /// `None`, empty or whitespace-only → git's default "WIP on <branch>: …".
    pub message: Option<&'a str>,
}

/// `git stash push -p` picking only `request`'s lines (#1320): the stash's working-tree tree is
/// HEAD's with the file's index content plus the selected changes, its index commit HEAD's tree
/// with the file's index entry; the working tree loses only the selected changes and the index is
/// left alone (`-p` keeps it, as `--keep-index` does).
pub fn stash_lines(repo: &Repository, request: &LineStash<'_>) -> Result<(), StashError> {
    use crate::line_patch::{build, Direction, FileRef, HunkRef};
    crate::valueless_setting::refuse_for_checkout::<StashError>(repo)?;
    crate::worktree_guard::core_ignorecase(repo)?;
    let path = request.path;
    let workdir = repo
        .workdir()
        .ok_or_else(|| git2::Error::from_str("cannot stash in a bare repository"))?;
    let mut index = repo.index()?;
    index.read(false)?;
    if index.has_conflicts() {
        return Err(StashError::ConflictsBeforeStash);
    }
    if has_symlinked_ancestor(workdir, path) {
        return Err(StashError::BeyondSymlink(path.to_string()));
    }
    let whole_file = |why| StashError::WholeFileOnly {
        path: path.to_string(),
        why,
    };
    let entry = index
        .get_path(std::path::Path::new(path), 0)
        .ok_or_else(|| whole_file("is untracked"))?;
    match entry.mode {
        0o120000 => return Err(whole_file("is a symbolic link")),
        0o160000 => return Err(whole_file("is a submodule")),
        _ => {}
    }
    let mut opts = crate::diff::working_diff_options(path, false, &request.hunk.diff_options());
    let diff = repo.diff_index_to_workdir(Some(&index), Some(&mut opts))?;
    let hunk = crate::stage::find_hunk(&diff, path, request.old_start, request.new_start)
        .map_err(|_| StashError::HunkChanged)?;
    if hunk.new_absent {
        return Err(whole_file("is deleted"));
    }
    if hunk.old_absent {
        return Err(whole_file("is new"));
    }
    if hunk.new_mode == 0o120000 {
        return Err(whole_file("is a symbolic link"));
    }
    // `(old_start, new_start)` survives edits elsewhere in the hunk, so the indices only mean
    // what the user selected while the content is unchanged.
    let current = hunk
        .lines
        .iter()
        .map(|line| String::from_utf8_lossy(&line.content));
    if !current.eq(request
        .expected_lines
        .iter()
        .map(|line| std::borrow::Cow::Borrowed(line.as_str())))
    {
        return Err(StashError::HunkChanged);
    }
    // The stash holds the selection as the working tree has it, and the working tree is written
    // from the index side, both unfiltered (#1063).
    crate::external_filter::refuse_paths_raw::<StashError, _>(repo, [path])?;
    let file = FileRef {
        path,
        old_absent: false,
        new_absent: false,
        old_mode: hunk.old_mode,
        new_mode: hunk.new_mode,
        allow_delete: false,
    };
    let at = HunkRef {
        old_start: request.old_start,
        new_start: request.new_start,
    };
    let patch = |direction| {
        build(&file, &at, &hunk.lines, request.line_indices, direction)
            .ok()
            .and_then(|patch| git2::Diff::from_buffer(&patch).ok())
            .ok_or(StashError::LinesNotApplicable)
    };
    let forward = patch(Direction::Forward)?;
    let reverse = patch(Direction::Reverse)?;
    let not_applicable = |error: git2::Error| {
        if error.code() == ErrorCode::ApplyFail || error.class() == ErrorClass::Patch {
            StashError::LinesNotApplicable
        } else {
            StashError::Git(error)
        }
    };
    // Nothing is written unless the working tree takes the selection back out.
    let mut check = git2::ApplyOptions::new();
    check.check(true);
    repo.apply(&reverse, git2::ApplyLocation::WorkDir, Some(&mut check))
        .map_err(not_applicable)?;

    // The file's index content with the selected changes.
    let mut staged = git2::Index::new()?;
    staged.add(&crate::undo::index_entry(path, entry.id, entry.mode))?;
    let staged_tree = repo.find_tree(staged.write_tree_to(repo)?)?;
    let selected = repo
        .apply_to_tree(&staged_tree, &forward, None)
        .map_err(not_applicable)?
        .get_path(std::path::Path::new(path), 0)
        .ok_or(StashError::LinesNotApplicable)?;

    let message = request
        .message
        .map(str::trim)
        .filter(|message| !message.is_empty());
    let base = StashBase::of(repo)?;
    let base_tree = base.commit.tree()?;
    let index_commit = build_index_commit(repo, &base, &base_tree, &index, &[path.to_string()])?;
    let mut overlay = git2::Index::new()?;
    overlay.read_tree(&base_tree)?;
    overlay.add(&crate::undo::index_entry(path, selected.id, entry.mode))?;
    let worktree_tree = repo.find_tree(overlay.write_tree_to(repo)?)?;
    push_stash_ref(repo, &base, message, &index_commit, None, &worktree_tree)?;

    let mut before = git2::ApplyOptions::new();
    crate::hardlink::before_apply(repo, &reverse, git2::ApplyLocation::WorkDir, &mut before);
    repo.apply(&reverse, git2::ApplyLocation::WorkDir, None)
        .map_err(not_applicable)
}

/// libgit2 names a stash after HEAD's subject as stored, in any encoding; git re-encodes it to
/// UTF-8 (#1203). When the two differ, the stash just saved gets git's message in the stash
/// list (`refs/stash`'s reflog).
fn reencode_default_message(repo: &Repository) -> Result<(), StashError> {
    let base = StashBase::of(repo)?;
    if crate::message_text::summary(&base.commit).as_bytes()
        == base.commit.summary_bytes().unwrap_or_default()
    {
        return Ok(());
    }
    let mut reflog = repo.reflog("refs/stash")?;
    let Some(stash) = reflog.get(0).map(|entry| entry.id_new()) else {
        return Ok(());
    };
    reflog.remove(0, false)?;
    reflog.append(
        stash,
        &base.signature,
        Some(&format!("WIP on {}", base.message)),
    )?;
    reflog.write()?;
    Ok(())
}

/// Refuses a stash of everything (`paths` empty), or of a selected path, when the index has a
/// gitlink there that HEAD doesn't: a submodule added but not committed yet (`NewSubmodule`,
/// registered in `.gitmodules`), `git add lib` with `lib` holding its own `.git`
/// (`EmbeddedRepository`), or else (the folder is gone or holds no `.git`) `NewGitlink`. With the
/// folder there, libgit2 1.9.6's stash fails with the raw "cannot create blob from '…/lib': it
/// is a directory" (it adds the folder by path to build its worktree tree); without it, the
/// stash succeeds but leaves the gitlink staged (`AD lib`), so Pop refuses with
/// `StagedChanges`. The path-limited stash, which skips submodules, said "There are no changes
/// to stash" for `lib`. Nothing is written. git stashes the gitlink and keeps the folder (#244).
/// A gitlink HEAD already has, changed or not, stashes fine, and the nested repository's
/// checkout is never touched (`a_committed_gitlink_stashes_and_leaves_the_nested_repository_alone`).
fn refuse_staged_repository(
    repo: &Repository,
    index: &git2::Index,
    paths: &[String],
) -> Result<(), StashError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(());
    };
    let head = repo.head().and_then(|head| head.peel_to_tree()).ok();
    for entry in index.iter() {
        if entry.mode != 0o160000 || (entry.flags >> 12) & 0x3 != 0 {
            continue;
        }
        let path = String::from_utf8_lossy(&entry.path).into_owned();
        if !paths.is_empty() && !paths.contains(&path) {
            continue;
        }
        let in_head = head.as_ref().is_some_and(|head| {
            head.get_path(std::path::Path::new(&path))
                .is_ok_and(|entry| entry.filemode() == 0o160000)
        });
        if in_head {
            continue;
        }
        let is_repository = !has_symlinked_ancestor(workdir, &path)
            && std::fs::symlink_metadata(workdir.join(&path)).is_ok_and(|meta| meta.is_dir())
            && std::fs::symlink_metadata(workdir.join(&path).join(".git")).is_ok();
        return Err(if registered_submodule(workdir, &path) {
            StashError::NewSubmodule(path)
        } else if is_repository {
            StashError::EmbeddedRepository(path)
        } else {
            StashError::NewGitlink(path)
        });
    }
    Ok(())
}

/// True when the worktree's `.gitmodules` has a `submodule.<name>.path` of `path`.
fn registered_submodule(workdir: &std::path::Path, path: &str) -> bool {
    let file = workdir.join(".gitmodules");
    if !std::fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file()) {
        return false;
    }
    let Ok(config) = git2::Config::open(&file) else {
        return false;
    };
    let Ok(mut entries) = config.entries(Some(r"^submodule\..*\.path$")) else {
        return false;
    };
    while let Some(Ok(entry)) = entries.next() {
        if entry.value().is_ok_and(|value| value == path) {
            return true;
        }
    }
    false
}

#[cfg(test)]
thread_local! {
    /// Status passes this module ran on this thread, for the tests (#243).
    static STATUS_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `repo.statuses`, counted for the tests (#243).
fn statuses<'r>(
    repo: &'r Repository,
    options: &mut git2::StatusOptions,
) -> Result<git2::Statuses<'r>, git2::Error> {
    #[cfg(test)]
    STATUS_PASSES.with(|passes| passes.set(passes.get() + 1));
    repo.statuses(Some(options))
}

/// Whether the index's submodule entries differ from HEAD's: a submodule's new commit staged, or
/// a submodule removed from the index. libgit2's stash records that in its index commit and
/// resets it, as git's does; the path-limited stash leaves submodules out, so it would stay
/// staged. (A submodule HEAD doesn't have is refused before, `refuse_staged_repository`, and so is
/// an index with conflicts, `ConflictsBeforeStash`: every entry here is at stage 0.)
fn staged_gitlink_change(repo: &Repository, index: &git2::Index) -> Result<bool, StashError> {
    const GITLINK: u32 = 0o160000;
    let head = repo.head().and_then(|head| head.peel_to_tree()).ok();
    for entry in index.iter() {
        if entry.mode != GITLINK {
            continue;
        }
        let path = crate::worktree_guard::path_from_bytes(&entry.path);
        let same = head.as_ref().is_some_and(|head| {
            head.get_path(&path).is_ok_and(|committed| {
                committed.filemode() as u32 == GITLINK && committed.id() == entry.id
            })
        });
        if !same {
            return Ok(true);
        }
    }
    let Some(head) = head else {
        return Ok(false);
    };
    let mut removed = false;
    head.walk(git2::TreeWalkMode::PreOrder, |root, entry| {
        if entry.filemode() as u32 != GITLINK {
            return git2::TreeWalkResult::Ok;
        }
        let path = [root.as_bytes(), entry.name_bytes()].concat();
        let staged = index
            .get_path(&crate::worktree_guard::path_from_bytes(&path), 0)
            .is_some_and(|staged| staged.mode == GITLINK);
        if staged {
            git2::TreeWalkResult::Ok
        } else {
            removed = true;
            git2::TreeWalkResult::Abort
        }
    })
    .or_else(|error| if removed { Ok(()) } else { Err(error) })?;
    Ok(removed)
}

/// Where names fold (`try_folds_case`), whether two names the stash would touch are one to the
/// drive or to libgit2's index (`stash_fold`): two index entries (`git add -A` after an `mv`
/// only the drive folds, `Café` -> `CAFÉ`, #389), or a changed path and a changed path's folder
/// (the file `D` deleted and the untracked `d/x` in its place, #234). libgit2's stash handles
/// both as git does; the path-limited stash refuses the first (`CasePair`) and fails on the
/// second, its status naming `D/x` where status has `d/x`. Costs one pass over the index and
/// the changes, only where names fold. (The index has no conflicts here: every entry is at
/// stage 0.)
fn names_fold_together(
    repo: &Repository,
    index: &git2::Index,
    changed: &[String],
) -> Result<bool, StashError> {
    if !crate::worktree_guard::try_folds_case(repo)? {
        return Ok(false);
    }
    let mut entries = std::collections::HashSet::new();
    for entry in index.iter() {
        if !entries.insert(stash_fold(&entry.path)) {
            return Ok(true);
        }
    }
    let files: std::collections::HashSet<Vec<u8>> = changed
        .iter()
        .map(|path| stash_fold(path.as_bytes()))
        .collect();
    if files.len() < changed.len() {
        return Ok(true);
    }
    for path in changed {
        let mut folder = path.as_str();
        while let Some((parent, _)) = folder.rsplit_once('/') {
            if files.contains(&stash_fold(parent.as_bytes())) {
                return Ok(true);
            }
            folder = parent;
        }
    }
    Ok(false)
}

/// Every file path in HEAD's tree (folders left out), as Stash all's checks compare them with
/// the worktree. Empty on an unborn branch.
fn head_files(repo: &Repository) -> Result<Vec<String>, StashError> {
    let mut paths = Vec::new();
    if let Ok(head) = repo.head().and_then(|head| head.peel_to_tree()) {
        head.walk(git2::TreeWalkMode::PreOrder, |root, entry| {
            if entry.kind() != Some(git2::ObjectType::Tree) {
                if let Ok(name) = entry.name() {
                    paths.push(format!("{root}{name}"));
                }
            }
            git2::TreeWalkResult::Ok
        })?;
    }
    Ok(paths)
}

/// `git stash push [-m <message>] [--keep-index] [-u] -- <paths>` with `paths` as literal file
/// paths. Writes the same commit shape libgit2 and git do (worktree commit with parents HEAD,
/// index commit and, when untracked files were stashed, an untracked-files commit) and the same
/// messages, pushes it on `refs/stash`, and only then reverts the stashed paths, so a failure
/// part-way never loses anything: the changes are already in the stash.
///
/// - Worktree commit: HEAD's tree with the matched tracked paths' worktree contents.
/// - Index commit: HEAD's tree plus the selected paths' index entries (git stores the whole
///   index; see below).
/// - Untracked commit (parentless): only the matched untracked files.
///
/// Reverting touches only the matched paths: tracked ones go back to HEAD in index and worktree
/// (to the index version in the worktree with `keep_index`), untracked ones are deleted.
///
/// `picked`: the user chose `opts.paths` (Stash file…), rather than Stash all routing every
/// change here; see `with_rename_partners`. `scan`: Stash all's scan, when `opts.paths` holds
/// every change it found (nothing left out): the selection then comes from it, and no staged
/// rename's other side can be missing, so neither needs a status pass of its own (#1243).
fn save_path_limited_stash(
    repo: &Repository,
    opts: &StashOptions,
    message: Option<&str>,
    picked: bool,
    scan: Option<&WorktreeScan>,
) -> Result<(), StashError> {
    let workdir = repo
        .workdir()
        .ok_or_else(|| git2::Error::from_str("cannot stash in a bare repository"))?
        .to_path_buf();
    let base = StashBase::of(repo)?;

    let paths = match scan {
        Some(_) => opts.paths.clone(),
        None => with_rename_partners(repo, &opts.paths, picked)?,
    };
    // The other side of a staged rename comes along, stashed raw and reset too (#1063); the
    // caller checked only `opts.paths`.
    crate::external_filter::refuse_paths_raw::<StashError, _>(repo, &paths[opts.paths.len()..])?;
    let mut selection = match scan {
        Some(scan) => scan.selection(&paths, opts.include_untracked),
        None => collect_paths(repo, &paths, opts.include_untracked)?,
    };
    check_selection(
        repo,
        opts,
        &workdir,
        &base.commit,
        &paths,
        &mut selection,
        scan,
    )?;
    let Selection {
        tracked, untracked, ..
    } = selection;

    let mut index = repo.index()?;
    let base_tree = base.commit.tree()?;
    let index_commit = build_index_commit(repo, &base, &base_tree, &index, &tracked)?;
    let config = crate::undo::worktree_config(repo).map_err(undo_error)?;
    // Stash all writes the untracked commit also when it is empty, as libgit2's and git's
    // stash with untracked files do.
    let untracked_commit = build_untracked_commit(
        repo,
        &base,
        &workdir,
        &config,
        &untracked,
        opts.include_untracked && !picked,
    )?;
    let worktree_tree = build_worktree_tree(repo, &workdir, &config, &base_tree, &index, &tracked)?;
    push_stash_ref(
        repo,
        &base,
        message,
        &index_commit,
        untracked_commit.as_ref(),
        &worktree_tree,
    )?;

    revert_paths(
        repo,
        &workdir,
        opts.keep_index,
        &mut index,
        &base_tree,
        &tracked,
        &untracked,
    )
}

/// What a path-limited stash's commits are made on: HEAD's commit, the identities (the
/// committer's also for the reflog), and the `<branch>: <short id> <summary>` their messages
/// share.
struct StashBase<'r> {
    author: git2::Signature<'static>,
    signature: git2::Signature<'static>,
    commit: git2::Commit<'r>,
    branch: String,
    message: String,
}

impl<'r> StashBase<'r> {
    fn of(repo: &'r Repository) -> Result<Self, StashError> {
        let author = crate::identity::author(repo)?;
        let signature = crate::identity::committer(repo)?;
        let head = repo.head()?;
        let commit = head.peel_to_commit()?;
        let branch = if repo.head_detached()? {
            "(no branch)".to_string()
        } else {
            head.shorthand().unwrap_or("(no branch)").to_string()
        };
        let short_id = commit
            .as_object()
            .short_id()?
            .as_str()
            .unwrap_or_default()
            .to_string();
        let message = format!(
            "{branch}: {short_id} {}",
            crate::message_text::summary(&commit)
        );
        Ok(StashBase {
            author,
            signature,
            commit,
            branch,
            message,
        })
    }

    /// Commits `tree` with `parents` and the message `<prefix><base message>`, without
    /// touching any reference.
    fn commit(
        &self,
        repo: &'r Repository,
        prefix: &str,
        tree: &git2::Tree<'_>,
        parents: &[&git2::Commit<'_>],
    ) -> Result<git2::Commit<'r>, StashError> {
        Ok(repo.find_commit(repo.commit(
            None,
            &self.author,
            &self.signature,
            &format!("{prefix}{}\n", self.message),
            tree,
            parents,
        )?)?)
    }
}

/// The changed paths a path-limited stash takes, from status limited to the selected paths.
#[cfg_attr(test, derive(Debug, PartialEq))]
struct Selection {
    /// Staged or unstaged changes to tracked paths.
    tracked: Vec<String>,
    /// Untracked files (with `include_untracked`).
    untracked: Vec<String>,
    /// Paths removed from the index, ignored or not.
    deleted: std::collections::HashSet<String>,
}

/// Status limited to `paths` (literal paths), split into tracked and untracked changes.
fn collect_paths(
    repo: &Repository,
    paths: &[String],
    include_untracked: bool,
) -> Result<Selection, StashError> {
    let mut status_options = git2::StatusOptions::new();
    status_options
        .include_untracked(include_untracked)
        .recurse_untracked_dirs(true)
        .include_ignored(false)
        .exclude_submodules(true)
        .disable_pathspec_match(true);
    for path in paths {
        status_options.pathspec(path.as_str());
    }
    let mut selection = Selection {
        tracked: Vec::new(),
        untracked: Vec::new(),
        deleted: std::collections::HashSet::new(),
    };
    let marked = Marked::of(repo)?;
    for entry in statuses(repo, &mut status_options)?.iter() {
        let status = marked.as_git_sees(&entry);
        if status.is_empty() {
            continue;
        }
        // Refused rather than left behind (#1363): the stash names files as text.
        let path = match crate::raw_path::display(entry.path_bytes()) {
            (path, false) => path,
            (path, true) => return Err(StashError::NonUtf8Path(path)),
        };
        if status.contains(git2::Status::INDEX_DELETED) {
            // Ignored or not: with untracked files left out, status can't tell.
            selection.deleted.insert(path.clone());
        }
        if status.contains(git2::Status::IGNORED) || path.ends_with('/') {
            continue;
        }
        if status == git2::Status::WT_NEW {
            selection.untracked.push(path);
        } else {
            selection.tracked.push(path);
        }
    }
    Ok(selection)
}

/// Refuses a selection the stash couldn't take or revert safely, before anything is written.
/// A folder that replaced a file and holds only untracked files is added to
/// `selection.untracked` instead (#207). `scan`: Stash all's, when it has one.
fn check_selection(
    repo: &Repository,
    opts: &StashOptions,
    workdir: &std::path::Path,
    base: &git2::Commit<'_>,
    paths: &[String],
    selection: &mut Selection,
    scan: Option<&WorktreeScan>,
) -> Result<(), StashError> {
    let Selection {
        tracked,
        untracked,
        deleted,
    } = selection;
    // First: the staged deletion `Old` of a case-only rename finds a file at `Old` (the new
    // `old` on a drive that folds names, or an ignored `Old` beside it), which the check below
    // would take for an ignored file removed from the index.
    refuse_case_only_rename(repo, base, tracked)?;
    // A selected file removed from the index and then ignored: refused by the same rule as
    // Stash all (#259).
    if !deleted.is_empty() {
        let own;
        let scan = match scan {
            Some(scan) => scan,
            None => {
                own = WorktreeScan::new(repo)?;
                &own
            }
        };
        for (status, raw) in &scan.entries {
            if !deleted.contains(raw) || has_symlinked_ancestor(workdir, raw) {
                continue;
            }
            if let Some(path) = scan.ignored_overwritten(Some(workdir), *status, raw) {
                return Err(StashError::IgnoredOverwritten(path));
            }
        }
    }
    if tracked.is_empty() && untracked.is_empty() {
        return Err(StashError::NothingToStash);
    }
    // A tracked path that is now a real directory but not a tree in what the revert restores
    // would have its directory (and whatever the stash does not hold in it) replaced.
    for path in tracked.iter() {
        let full = workdir.join(path);
        if !std::fs::symlink_metadata(&full).is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let restored_mode = if opts.keep_index {
            repo.index()?
                .get_path(std::path::Path::new(path), 0)
                .map(|entry| entry.mode)
        } else {
            base.tree()?
                .get_path(std::path::Path::new(path))
                .ok()
                .map(|entry| entry.filemode() as u32)
        };
        let was = match restored_mode {
            Some(0o120000) => "a symbolic link",
            Some(0o160000) => "a submodule",
            Some(0o040000) | None => continue,
            Some(_) => "a file",
        };
        // #207: a folder that replaced a file and holds only untracked files the stash takes
        // goes whole into the stash (its files as untracked files, the file's deletion as a
        // tracked change), so the revert deletes nothing the stash doesn't hold. Pop applies the
        // deletion before the files (`apply_in_order`). git's `stash push -u -- d` records no
        // deletion, and its pop fails. A symbolic link or submodule stays refused.
        if opts.include_untracked && was == "a file" {
            if let Some(files) = stashable_folder(repo, workdir, path)? {
                for file in files {
                    if !untracked.contains(&file) {
                        untracked.push(file);
                    }
                }
                continue;
            }
        }
        return Err(StashError::DirectoryReplacedNonDirectory {
            path: path.clone(),
            was,
        });
    }
    // The mirror case: `d/f` is tracked but `d` is now a file. The revert can't restore `d/f`
    // without deleting `d`; refuse before anything is recorded, unless `d` is stashed too (the
    // user picked `d`, or everything): then the revert removes it first, as git does (#186).
    for path in tracked.iter() {
        if let Some(parent) = crate::worktree_guard::file_in_place_of_folder(workdir, path)? {
            if untracked.contains(&parent) {
                continue;
            }
            if !opts.include_untracked && is_untracked(repo, &parent)? {
                return Err(StashError::UntrackedInTheWay {
                    untracked: parent,
                    tracked: path.clone(),
                });
            }
            return Err(StashError::FolderIsNowAFile {
                path: path.clone(),
                parent,
            });
        }
    }
    // Reading or reverting `d/f` while `d` is a symlink would read and write *through* it,
    // possibly outside the repository. Refuse before anything is written, like git does.
    for path in paths.iter().chain(tracked.iter()).chain(untracked.iter()) {
        if has_symlinked_ancestor(workdir, path) {
            return Err(StashError::BeyondSymlink(path.clone()));
        }
    }
    Ok(())
}

/// The index commit: HEAD's tree plus only the selected paths' index entries. (git stores the
/// whole index; then "Restore staged changes" would also re-stage, and `git stash apply
/// --index` would refuse over, files this stash never took.)
fn build_index_commit<'r>(
    repo: &'r Repository,
    base: &StashBase<'r>,
    base_tree: &git2::Tree<'_>,
    index: &git2::Index,
    tracked: &[String],
) -> Result<git2::Commit<'r>, StashError> {
    let mut staged_overlay = git2::Index::new()?;
    staged_overlay.read_tree(base_tree)?;
    for path in tracked {
        match index.get_path(std::path::Path::new(path), 0) {
            Some(entry) => staged_overlay.add(&entry)?,
            None => {
                let _ = staged_overlay.remove_path(std::path::Path::new(path));
            }
        }
    }
    let index_tree = repo.find_tree(staged_overlay.write_tree_to(repo)?)?;
    base.commit(repo, "index on ", &index_tree, &[&base.commit])
}

/// The parentless untracked-files commit holding exactly `untracked`; `None` when there are
/// none, unless `always`.
fn build_untracked_commit<'r>(
    repo: &'r Repository,
    base: &StashBase<'r>,
    workdir: &std::path::Path,
    config: &crate::undo::WorktreeConfig,
    untracked: &[String],
    always: bool,
) -> Result<Option<git2::Commit<'r>>, StashError> {
    if untracked.is_empty() && !always {
        return Ok(None);
    }
    let mut overlay = git2::Index::new()?;
    for path in untracked {
        if let Some((id, mode)) = worktree_blob::<StashError>(repo, workdir, path, config, None)? {
            overlay.add(&crate::undo::index_entry(path, id, mode))?;
        }
    }
    let tree = repo.find_tree(overlay.write_tree_to(repo)?)?;
    Ok(Some(base.commit(
        repo,
        "untracked files on ",
        &tree,
        &[],
    )?))
}

/// The worktree commit's tree: HEAD's tree with the tracked paths' worktree contents (a path
/// whose file is gone removed). A skip-worktree path takes its index entry, as git's stash does
/// (`update-index --ignore-skip-worktree-entries`, #1184). A file's mode, where the file system
/// can't show it, is its index entry's (else HEAD's), as git keeps it (#1230).
fn build_worktree_tree<'r>(
    repo: &'r Repository,
    workdir: &std::path::Path,
    config: &crate::undo::WorktreeConfig,
    base_tree: &git2::Tree<'_>,
    index: &git2::Index,
    tracked: &[String],
) -> Result<git2::Tree<'r>, StashError> {
    let mut overlay = git2::Index::new()?;
    overlay.read_tree(base_tree)?;
    for path in tracked {
        if let Some(entry) = index
            .get_path(std::path::Path::new(path), 0)
            .filter(|entry| entry.flags_extended & crate::index_marks::SKIP_WORKTREE != 0)
        {
            overlay.add(&entry)?;
            continue;
        }
        // git builds this tree in an index read from the index's tree, so the index entry's
        // mode is the one kept when `core.filemode`/`core.symlinks` is off (#1230).
        let previous_mode = index
            .get_path(std::path::Path::new(path), 0)
            .or_else(|| overlay.get_path(std::path::Path::new(path), 0))
            .map(|entry| entry.mode);
        match worktree_blob::<StashError>(repo, workdir, path, config, previous_mode)? {
            Some((id, mode)) => overlay.add(&crate::undo::index_entry(path, id, mode))?,
            None => {
                let _ = overlay.remove_path(std::path::Path::new(path));
            }
        }
    }
    Ok(repo.find_tree(overlay.write_tree_to(repo)?)?)
}

/// Commits the stash (parents HEAD, the index commit and the untracked commit, if any) and
/// pushes it on `refs/stash` with git's reflog message.
fn push_stash_ref(
    repo: &Repository,
    base: &StashBase<'_>,
    message: Option<&str>,
    index_commit: &git2::Commit<'_>,
    untracked_commit: Option<&git2::Commit<'_>>,
    worktree_tree: &git2::Tree<'_>,
) -> Result<(), StashError> {
    let reflog_message = match message {
        Some(message) => format!("On {}: {message}", base.branch),
        None => format!("WIP on {}", base.message),
    };
    let mut parents = vec![&base.commit, index_commit];
    if let Some(commit) = untracked_commit {
        parents.push(commit);
    }
    let stash_id = repo.commit(
        None,
        &base.author,
        &base.signature,
        &format!("{reflog_message}\n"),
        worktree_tree,
        &parents,
    )?;
    // Without an existing log libgit2 would not write a reflog for `refs/stash` (it is not
    // under refs/heads), and the reflog *is* the stash list.
    repo.reference_ensure_log("refs/stash")?;
    repo.reference("refs/stash", stash_id, true, &reflog_message)?;
    Ok(())
}

/// The stash is saved; now revert exactly the stashed paths. Every filesystem change below
/// re-checks, at that moment, that no directory on the way is a symlink and skips the path if
/// one is: removing or writing `d/f` with `d` a symlink would act on the link's target,
/// possibly outside the repository. Skipping only leaves a change in place; it is in the
/// stash either way.
fn revert_paths(
    repo: &Repository,
    workdir: &std::path::Path,
    keep_index: bool,
    index: &mut git2::Index,
    base_tree: &git2::Tree<'_>,
    tracked: &[String],
    untracked: &[String],
) -> Result<(), StashError> {
    // 1. Untracked files first, while the directories they live in are still real: reverting a
    //    tracked path can turn a directory back into HEAD's symlink (a tracked symlink `l` that
    //    was replaced by a directory holding untracked `l/f`), after which `l/f` would resolve
    //    into the link's target.
    for path in untracked {
        // Removes the file and the folders the stash emptied, like git's clean -d; never a
        // symlink's target, never through one, and through held folders so a swap meanwhile
        // can't redirect it (#149).
        crate::worktree_guard::remove_and_prune_beneath(workdir, std::path::Path::new(path))?;
    }
    // 2. A tracked file replaced by a symlink (typechange) must be removed before its checkout:
    //    a forced checkout writes the file's content *through* the symlink, overwriting its
    //    target, which may be another file with unsaved edits or a file outside the repository.
    //    The symlink itself is in the stash.
    //    A skip-worktree path (selected for its staged change) is never checked out: its file
    //    stays as it is, and only its index entry goes back to HEAD's, still marked (#1184).
    let mut checkout_paths = Vec::new();
    let mut marked = Vec::new();
    for path in tracked {
        if crate::index_marks::is_skip_worktree(index, std::path::Path::new(path)) {
            marked.push(path.as_str());
            continue;
        }
        if has_symlinked_ancestor(workdir, path) {
            continue;
        }
        crate::worktree_guard::clear_hazards(
            workdir,
            &[crate::worktree_guard::Hazard::Leaf(path.into())],
        )?;
        checkout_paths.push(path.as_str());
    }
    // 3. Tracked paths back to HEAD (or to the index with `keep_index`).
    if !checkout_paths.is_empty() {
        let mut checkout = git2::build::CheckoutBuilder::new();
        checkout.force().disable_pathspec_match(true);
        for path in &checkout_paths {
            checkout.path(*path);
        }
        let filters = crate::hardlink::on_checkout(repo, &mut checkout);
        if keep_index {
            index.read(true)?;
            repo.checkout_index(Some(index), Some(&mut checkout))?;
        } else {
            repo.checkout_tree(base_tree.as_object(), Some(&mut checkout))?;
        }
        filters.check()?;
    }
    if !keep_index {
        checkout_paths.extend(marked);
        restore_head_entries(index, base_tree, &checkout_paths)?;
    }
    Ok(())
}

/// After reverting `paths` to HEAD: the checkout updates the index only for the files it writes,
/// so a path removed from the index whose worktree file already matches HEAD (`git rm --cached
/// f`, or the unedited `d/g` of `git rm -r --cached d`) would stay removed, and Pop would then
/// refuse with `StagedChanges` (#248). Put HEAD's entry back for every reverted path. (Not
/// `reset_default`: it takes pathspecs, so a name like `[ab]` would also unstage `a` and `b`.)
/// Only files and links: HEAD may have a folder (or a submodule) at a reverted path whose index
/// entry was a staged file.
fn restore_head_entries(
    index: &mut git2::Index,
    base_tree: &git2::Tree<'_>,
    paths: &[&str],
) -> Result<(), StashError> {
    index.read(true)?;
    let mut changed = false;
    for path in paths {
        let Ok(entry) = base_tree.get_path(std::path::Path::new(path)) else {
            // No checkout removed a skip-worktree entry HEAD doesn't have (#1184).
            if crate::index_marks::is_skip_worktree(index, std::path::Path::new(path)) {
                index.remove_path(std::path::Path::new(path))?;
                changed = true;
            }
            continue;
        };
        let mode = entry.filemode() as u32;
        if !matches!(mode, 0o100644 | 0o100755 | 0o120000) {
            continue;
        }
        let current = index.get_path(std::path::Path::new(path), 0);
        if current
            .as_ref()
            .is_some_and(|current| current.id == entry.id() && current.mode == mode)
        {
            continue;
        }
        let mut restored = crate::undo::index_entry(path, entry.id(), mode);
        // Keep assume-unchanged and skip-worktree of an entry it replaces; drop
        // intent-to-add (HEAD's blob is real content).
        if let Some(current) = current {
            const ASSUME_VALID: u16 = 0x8000;
            const EXTENDED: u16 = 0x4000;
            const SKIP_WORKTREE: u16 = 1 << 14;
            restored.flags |= current.flags & ASSUME_VALID;
            restored.flags_extended = current.flags_extended & SKIP_WORKTREE;
            if restored.flags_extended != 0 {
                restored.flags |= EXTENDED;
            }
        }
        index.add(&restored)?;
        changed = true;
    }
    if changed {
        index.write()?;
    }
    Ok(())
}

/// The files below the folder `path` when it holds nothing but untracked files and links a stash
/// with untracked files takes (#207); `None` when it holds anything else: an ignored file or
/// folder, a nested repository, a tracked or unreadable entry, or something that is neither a
/// file, a link nor a folder. Then reverting `path` to HEAD's file would delete what the stash
/// doesn't hold. git's `stash push -u -- d` saves the stash and then stops half-way there
/// ("could not write file 'd'… directory not empty"), with the index changed.
fn stashable_folder(
    repo: &Repository,
    workdir: &std::path::Path,
    path: &str,
) -> Result<Option<Vec<String>>, StashError> {
    let mut files = Vec::new();
    let mut folders = vec![path.to_string()];
    while let Some(folder) = folders.pop() {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(workdir.join(&folder))? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                return Ok(None);
            };
            names.push((name, entry.file_type()?));
        }
        names.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, kind) in names {
            let rel = format!("{folder}/{name}");
            if name == ".git" || repo.is_path_ignored(&rel)? {
                return Ok(None);
            }
            if kind.is_dir() {
                folders.push(rel);
            } else if kind.is_file() || kind.is_symlink() {
                if repo.status_file(std::path::Path::new(&rel))? != git2::Status::WT_NEW {
                    return Ok(None);
                }
                files.push(rel);
            } else {
                return Ok(None);
            }
        }
    }
    files.sort();
    Ok(Some(files))
}

/// `paths` plus the other side of every staged rename one of them names (or a folder of them
/// holds), so Stash file… on a staged rename's new path also stashes the old path's deletion,
/// instead of leaving it staged (#152). Renames are detected between HEAD and the index as
/// `status::status` detects them, so they match what the file list shows. (git's `stash push
/// -- new` leaves the deletion staged, and `-- old new` fails: `old` matches no file it knows.)
///
/// When only the new path is selected and the worktree has something at the old path again (a
/// new file the user made there), this refuses (`RenameSourceRecreated`): stashing the deletion
/// would record that file and write the committed version over it, though the user picked only
/// the rename, and even with untracked files left out. Selecting the old path stashes it too.
/// `picked_alone` is false for Stash all on the path-limited route (`save_stash` selects every
/// change): nothing was picked on its own there, so the new file at the old path is stashed
/// like any edit to a file removed from the index (#247) and Pop brings it back.
///
/// Not paired: submodule renames (left out like everywhere in the path-limited stash; the new
/// gitlink is refused first, see `refuse_staged_repository`) and paths that aren't UTF-8 (status
/// paths that aren't UTF-8 are skipped everywhere here, and the frontend can't send them).
fn with_rename_partners(
    repo: &Repository,
    paths: &[String],
    picked_alone: bool,
) -> Result<Vec<String>, StashError> {
    let workdir = repo.workdir();
    let folds_case = crate::worktree_guard::try_folds_case(repo)?;
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(false)
        .include_ignored(false)
        .exclude_submodules(true)
        .renames_head_to_index(true)
        .renames_index_to_workdir(false);
    let selects = |path: &str| {
        paths.iter().any(|picked| {
            path.strip_prefix(picked.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    };
    let mut all = paths.to_vec();
    for entry in statuses(repo, &mut options)?.iter() {
        if !entry.status().contains(git2::Status::INDEX_RENAMED) {
            continue;
        }
        let Some(delta) = entry.head_to_index() else {
            continue;
        };
        let (Some(old), Some(new)) = (
            delta.old_file().path().and_then(std::path::Path::to_str),
            delta.new_file().path().and_then(std::path::Path::to_str),
        ) else {
            continue;
        };
        for (picked, partner) in [(new, old), (old, new)] {
            if !selects(picked) || selects(partner) || all.iter().any(|path| path == partner) {
                continue;
            }
            // A case-only rename on a drive that folds names finds the new file at the old
            // path; `refuse_case_only_rename` refuses it later.
            if picked_alone
                && partner == old
                && !(folds_case && stash_fold(old.as_bytes()) == stash_fold(new.as_bytes()))
                && workdir
                    .is_some_and(|workdir| std::fs::symlink_metadata(workdir.join(old)).is_ok())
            {
                return Err(StashError::RenameSourceRecreated {
                    path: new.to_string(),
                    old: old.to_string(),
                });
            }
            all.push(partner.to_string());
        }
    }
    Ok(all)
}

/// The key under which libgit2's ignore-case index (`core.ignorecase`) takes two paths for one
/// entry: it compares with `strcasecmp`/`git__strcasecmp` and hashes with `git__tolower`
/// (index.c, index_map.c), byte by byte with ASCII letters folded only (the C locale;
/// `git__tolower` on Windows). So `README`/`readme` are one entry, but `Straße`/`Strasse` or
/// NFC/NFD spellings are two, unlike `worktree_guard::fold_name`, which follows the file systems.
fn icase_index_key(path: &[u8]) -> Vec<u8> {
    path.to_ascii_lowercase()
}

/// The key under which two tracked paths are one name to a stash where names fold
/// (`try_folds_case`): libgit2's ignore-case index (`icase_index_key`, ASCII only) and, on
/// macOS and Windows, the drive (#389). APFS takes `Straße`/`Strasse`, `Café`/`CAFÉ` and NFC/NFD
/// spellings for one file (`worktree_guard::fold_name`); NTFS only upper-cases letter by letter
/// (`Café`/`CAFÉ`, not `ß`/`ss` and not NFC/NFD; `ntfs_fold`). On Linux with `core.ignorecase`
/// the drive keeps such names apart, and so does libgit2's index, so only ASCII case counts.
fn stash_fold(path: &[u8]) -> Vec<u8> {
    if cfg!(target_os = "macos") {
        crate::worktree_guard::fold_name(path)
    } else if cfg!(windows) {
        ntfs_fold(path)
    } else {
        icase_index_key(path)
    }
}

/// `path` as NTFS compares names: each letter mapped through its simple upper-case form (the
/// volume's upcase table), so `é`/`É` meet but `ß` (whose upper case is the two letters `SS`) and
/// a decomposed `é` stay apart. Not valid UTF-8: ASCII upper case only.
fn ntfs_fold(path: &[u8]) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(path) else {
        return path.to_ascii_uppercase();
    };
    text.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(single), None) => single,
                _ => c,
            }
        })
        .collect::<String>()
        .into_bytes()
}

/// Where names fold (`try_folds_case`), refuses when a stashed tracked path differs only in
/// case from a path HEAD or the index has (a case-only rename, `git mv Old old`). libgit2's index
/// then finds one as the other (`icase_index_key`), so the stash's index tree would hold both
/// names and the revert would find nothing to change: the stash is written but the rename
/// stays. Stash all checks the whole index instead (`refuse_staged_case_only_rename`).
///
/// On macOS and Windows "only in case" is what the drive folds (`stash_fold`, #389): there
/// `Straße` → `Strasse` (macOS) or `Café` → `CAFÉ` (both) are two entries to libgit2 but one
/// file, and Stash file… was refused with a misleading `IgnoredOverwritten` or
/// `RenameSourceRecreated`.
///
/// When HEAD or the index alone holds both names (`A` and `a`, committed on a case-sensitive
/// drive), it is a case pair, not a rename, and refused as `CasePair` (#392): the revert's
/// ignore-case checkout dropped one of the pair from the index, or deleted its file, and Pop
/// then refused with `StagedChanges`. A pair the stash doesn't touch stays as it is. The same
/// holds for two index names only the drive folds (`git add -A` after `mv Straße Strasse` on
/// macOS stages `Strasse` as an addition and keeps `Straße`, #389): stashing one deleted the
/// shared file until Pop, or wrote a stash that changed nothing and Pop refused.
fn refuse_case_only_rename(
    repo: &Repository,
    base: &git2::Commit,
    tracked: &[String],
) -> Result<(), StashError> {
    if !crate::worktree_guard::try_folds_case(repo)? {
        return Ok(());
    }
    let fold = stash_fold;
    // The paths of HEAD (`.0`) and of the index (`.1`) under each key.
    type Variants = (
        std::collections::BTreeSet<Vec<u8>>,
        std::collections::BTreeSet<Vec<u8>>,
    );
    let mut known = std::collections::HashMap::<Vec<u8>, Variants>::new();
    base.tree()?
        .walk(git2::TreeWalkMode::PreOrder, |root, entry| {
            if entry.kind() != Some(git2::ObjectType::Tree) {
                let path = [root.as_bytes(), entry.name_bytes()].concat();
                known.entry(fold(&path)).or_default().0.insert(path);
            }
            git2::TreeWalkResult::Ok
        })?;
    for entry in repo.index()?.iter() {
        known
            .entry(fold(&entry.path))
            .or_default()
            .1
            .insert(entry.path);
    }
    for path in tracked {
        let Some((in_head, in_index)) = known.get(&fold(path.as_bytes())) else {
            continue;
        };
        let Some(other) = in_head
            .iter()
            .chain(in_index)
            .find(|other| other.as_slice() != path.as_bytes())
        else {
            continue;
        };
        let other = String::from_utf8_lossy(other).into_owned();
        // HEAD or the index alone holds two of the names: a case pair, not a rename (#392).
        return Err(if in_head.len() > 1 || in_index.len() > 1 {
            StashError::CasePair {
                path: path.clone(),
                other,
            }
        } else {
            rename_refusal(path.clone(), other)
        });
    }
    Ok(())
}

/// The refusal for a stashed `path` renamed from `other`, two names the drive takes for one.
/// Names whose NFC forms match differ only in how accented letters are encoded (#404); any
/// other pair (a case change, `ß` → `ss`, also one combined with a normalization change) is
/// case-only.
fn rename_refusal(path: String, other: String) -> StashError {
    use unicode_normalization::UnicodeNormalization;
    if path.nfc().eq(other.nfc()) {
        StashError::NormalizationOnlyRename { path, other }
    } else {
        StashError::CaseOnlyRename { path, other }
    }
}

/// Stash all's form of `refuse_case_only_rename` (#370): where names fold, refuses when the
/// index has a path HEAD doesn't while HEAD has a path differing from it only in case
/// (`stash_fold`) that the index doesn't (`git mv Old old`, or `git mv Dir dir` for `Dir/f`;
/// on macOS also `mv Straße Strasse` staged by libgit2, #389). libgit2's stash found
/// one name as the other: on Linux with `core.ignorecase` it wrote a stash whose index tree held
/// both names and left the rename in place; on macOS and Windows the deleted `Old` found the
/// file `old` and was refused as an ignored file removed from the index. git stashes the rename
/// and puts `Old` back, which libgit2's stash can't. Runs before the checks that look at the
/// worktree; nothing is written.
///
/// HEAD or the index holding a case pair (`A` and `a`, committed on a case-sensitive drive) is
/// no rename, but refused too (`CasePair`, #392): libgit2's forced checkout after the stash
/// (`reset_index_and_workdir`) keeps only one of them in its ignore-case index, so the other
/// became a staged deletion, and depending on the directory's read order its file was deleted
/// as well. Only whole paths count, as in `icase_index_key` (`D/f` and `d/g` are kept).
fn refuse_staged_case_only_rename(
    repo: &Repository,
    index: &git2::Index,
) -> Result<(), StashError> {
    if !crate::worktree_guard::try_folds_case(repo)? {
        return Ok(());
    }
    let Ok(head) = repo.head().and_then(|head| head.peel_to_tree()) else {
        return Ok(()); // Unborn: nothing to rename from.
    };
    // HEAD's paths, by the key a rename compares with (`stash_fold`).
    let mut in_head: std::collections::HashMap<Vec<u8>, Vec<Vec<u8>>> =
        std::collections::HashMap::new();
    head.walk(git2::TreeWalkMode::PreOrder, |root, entry| {
        if entry.kind() != Some(git2::ObjectType::Tree) {
            let path = [root.as_bytes(), entry.name_bytes()].concat();
            in_head.entry(stash_fold(&path)).or_default().push(path);
        }
        git2::TreeWalkResult::Ok
    })?;
    let paths: Vec<Vec<u8>> = index.iter().map(|entry| entry.path).collect();
    let in_index: std::collections::HashSet<&[u8]> = paths.iter().map(Vec::as_slice).collect();
    for path in &paths {
        let Some(variants) = in_head.get(&stash_fold(path)) else {
            continue;
        };
        if variants.contains(path) {
            continue;
        }
        if let Some(other) = variants
            .iter()
            .find(|other| !in_index.contains(other.as_slice()))
        {
            return Err(rename_refusal(
                String::from_utf8_lossy(path).into_owned(),
                String::from_utf8_lossy(other).into_owned(),
            ));
        }
    }
    // No rename, but HEAD or the index holds two paths libgit2's index takes for one (#392).
    // Only ASCII case counts here: a pair only the drive folds (`Straße` and `Strasse` in the
    // index on macOS) stashes fine, since libgit2's checkout removes before it writes (#389).
    let mut names =
        std::collections::BTreeMap::<Vec<u8>, std::collections::BTreeSet<Vec<u8>>>::new();
    for path in in_head.into_values().flatten().chain(paths) {
        names
            .entry(icase_index_key(&path))
            .or_default()
            .insert(path);
    }
    if let Some(pair) = names.into_values().find(|names| names.len() > 1) {
        let mut pair = pair
            .into_iter()
            .map(|path| String::from_utf8_lossy(&path).into_owned());
        if let (Some(path), Some(other)) = (pair.next(), pair.next()) {
            return Err(StashError::CasePair { path, other });
        }
    }
    Ok(())
}

/// True when the worktree file `path` is untracked: not in the index and not ignored.
/// (`status_file` can't tell: the path is ambiguous while the index has entries below it.)
fn is_untracked(repo: &Repository, path: &str) -> Result<bool, StashError> {
    let path = std::path::Path::new(path);
    Ok(repo.index()?.get_path(path, 0).is_none() && !repo.is_path_ignored(path)?)
}

/// True when an untracked repository (a folder with a `.git`) or an ignored file or folder sits
/// below an untracked folder: a proper ancestor folder with no path in the index or in HEAD.
/// libgit2's reset after a stash with untracked files (`GIT_CHECKOUT_REMOVE_UNTRACKED`) removes
/// such an ancestor whole (`checkout_action_wd_only`), nested repository, history and ignored
/// files included: `wd_item_is_removable` (checkout.c) only protects a folder that itself holds
/// a `.git`. git's `stash -u` keeps them (`git clean -d` skips nested repositories and ignored
/// files). Such a stash takes the path-limited route, which deletes only the untracked files it
/// stashed; its own refusals then apply (a folder that replaced a tracked file is
/// `DirectoryReplacedNonDirectory`). An untracked folder holding only ignored entries doesn't
/// count: libgit2 sees it as ignored and leaves it.
fn kept_entry_in_untracked_folder(
    repo: &Repository,
    scan: &WorktreeScan,
    head_files: &[String],
) -> Result<bool, StashError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(false);
    };
    let mut kept = Vec::new();
    // Every untracked (not ignored) path, nested repositories included.
    let mut untracked = Vec::new();
    for (status, raw) in &scan.entries {
        let path = raw.trim_end_matches('/');
        let is_kept = match *status {
            git2::Status::IGNORED => true,
            git2::Status::WT_NEW => {
                untracked.push(path.to_string());
                raw.ends_with('/') && workdir.join(path).join(".git").exists()
            }
            _ => false,
        };
        if is_kept && path.contains('/') {
            kept.push(path.to_string());
        }
    }
    if kept.is_empty() {
        return Ok(false);
    }
    // The folders holding a path of the index, and of HEAD. A folder missing from either counts
    // as untracked: taking the path-limited route when it wasn't needed costs nothing.
    let folders_of = |paths: &mut dyn Iterator<Item = String>| {
        let mut folders = std::collections::HashSet::new();
        for path in paths {
            for (slash, _) in path.match_indices('/') {
                folders.insert(path[..slash].to_string());
            }
        }
        folders
    };
    let index = repo.index()?;
    let in_index = folders_of(
        &mut index
            .iter()
            .map(|entry| String::from_utf8_lossy(&entry.path).into_owned()),
    );
    let in_head = folders_of(&mut head_files.iter().cloned());
    // libgit2 removes the outermost untracked folder only when it holds an untracked path (one
    // holding only ignored files counts as ignored and stays).
    Ok(kept.iter().any(|path| {
        let Some(folder) = path
            .match_indices('/')
            .map(|(slash, _)| &path[..slash])
            .find(|folder| !in_index.contains(*folder) || !in_head.contains(*folder))
        else {
            return false;
        };
        untracked.iter().any(|untracked| {
            untracked
                .strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'))
        })
    }))
}

/// True when a changed path is a link kept as a file (`core.symlinks` off: a regular file where
/// the index has a link). libgit2's stash records it raw and as a regular file; git keeps the link
/// mode and cleans the file (#802), as the path-limited stash does.
fn changes_link_kept_as_file(
    repo: &Repository,
    index: &git2::Index,
    scan: &WorktreeScan,
) -> Result<bool, StashError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(false);
    };
    if crate::undo::worktree_config(repo)
        .map_err(undo_error)?
        .symlinks
    {
        return Ok(false);
    }
    Ok(scan.changed_paths(false).iter().any(|path| {
        index
            .get_path(std::path::Path::new(path), 0)
            .is_some_and(|entry| entry.mode == crate::undo::MODE_LINK)
            && std::fs::symlink_metadata(workdir.join(path)).is_ok_and(|meta| meta.is_file())
    }))
}

/// True when libgit2's CRLF filter would clean a changed file otherwise than git (#1229, see
/// [`crate::undo::crlf_check_differs`]): libgit2's stash would record it so, where the
/// path-limited stash cleans it as git does.
fn cleans_a_file_otherwise(repo: &Repository, index: &git2::Index, scan: &WorktreeScan) -> bool {
    let Some(workdir) = repo.workdir() else {
        return false;
    };
    scan.changed_paths(false).iter().any(|path| {
        std::fs::symlink_metadata(workdir.join(path)).is_ok_and(|meta| meta.is_file())
            && crate::undo::crlf_check_differs(repo, index, path)
    })
}

/// True when a file the index no longer has is still in the worktree and not ignored (`git rm
/// --cached`, often followed by an edit; status `INDEX_DELETED | WT_NEW`). libgit2 1.9.6's whole
/// stash mishandles it (#247):
///
/// - Its worktree tree comes from an index-to-worktree diff with untracked files but without
///   `GIT_DIFF_RECURSE_UNTRACKED_DIRS` (stash.c `build_workdir_tree`, l.391). For `d/f` in a
///   folder the index no longer has, that diff reports `d/` as untracked, and
///   `stash_delta_merge` (l.360) only joins a deletion and an untracked entry of the same path,
///   so `d/f` is recorded as deleted: the edit is lost (Pop deletes the file; with keep-index
///   the reset deletes it at once).
/// - With untracked files, `build_untracked_tree` (l.292) does recurse, so the edit lands in
///   the untracked commit (and a top-level `f` in both trees). Apply then merges the untracked
///   file against the restored `f`: conflict markers and "would overwrite".
///
/// Such a stash takes the path-limited route instead, which records the file once, as a
/// tracked change (its edit in the worktree tree, the index commit without it), then puts
/// HEAD's version back in the worktree and HEAD's entry back in the index (with keep-index it
/// deletes the file, as git does). Pop then brings the edit back, and "Restore staged changes"
/// the removal from the index too. git records it in the worktree tree as well (and, with
/// `-u`, also in the untracked commit, which its own pop can't apply).
///
/// Cost: a HEAD-to-index diff (no worktree scan), then one no-follow stat and one ignore check
/// per staged deletion. A folder at the path, or a path beyond a symlinked folder, is left to
/// the other checks.
fn edit_removed_from_index(repo: &Repository) -> Result<bool, StashError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(false);
    };
    let Ok(head) = repo.head().and_then(|head| head.peel_to_tree()) else {
        return Ok(false);
    };
    let index = repo.index()?;
    let diff = repo.diff_tree_to_index(Some(&head), Some(&index), None)?;
    for delta in diff.deltas() {
        if delta.status() != git2::Delta::Deleted {
            continue;
        }
        let Some(path) = delta.old_file().path() else {
            continue;
        };
        let Some(name) = path.to_str() else { continue };
        if has_symlinked_ancestor(workdir, name) {
            continue;
        }
        if std::fs::symlink_metadata(workdir.join(path)).is_ok_and(|meta| !meta.is_dir())
            && !repo.is_path_ignored(path)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The index's skip-worktree paths (every file outside a sparse checkout). git takes their files
/// for unchanged: its stash records neither an edit nor a missing file of one, and its reset
/// writes neither (#1184). libgit2's status reports a missing one as deleted.
struct Marked(std::collections::HashSet<Vec<u8>>);

impl Marked {
    fn of(repo: &Repository) -> Result<Self, StashError> {
        let index = repo.index()?;
        Ok(Self(
            crate::index_marks::skip_worktree_paths(&index)
                .into_iter()
                .collect(),
        ))
    }

    /// `entry`'s status without the deletion of a marked file: only a staged change is left.
    /// (libgit2 already reports a marked file that is there as unmodified, whatever it holds.)
    fn as_git_sees(&self, entry: &git2::StatusEntry<'_>) -> git2::Status {
        let status = entry.status();
        if self.0.contains(entry.path_bytes()) {
            status.difference(git2::Status::WT_DELETED)
        } else {
            status
        }
    }
}

/// The whole-worktree status Stash all checks before stashing (`entry_in_the_way`), and Stash
/// file… for a staged deletion: untracked and ignored entries included, ignored folders not
/// recursed, submodules left out.
struct WorktreeScan {
    entries: Vec<(git2::Status, String)>,
    /// The entries whose path isn't valid UTF-8, named as git quotes them (#1363).
    non_utf8: Vec<(git2::Status, String)>,
}

impl WorktreeScan {
    fn new(repo: &Repository) -> Result<Self, StashError> {
        let mut options = git2::StatusOptions::new();
        options
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(true)
            .recurse_ignored_dirs(false)
            .exclude_submodules(true);
        let marked = Marked::of(repo)?;
        let mut entries = Vec::new();
        let mut non_utf8 = Vec::new();
        for entry in statuses(repo, &mut options)?.iter() {
            let status = marked.as_git_sees(&entry);
            if status.is_empty() {
                continue;
            }
            match crate::raw_path::display(entry.path_bytes()) {
                (path, false) => entries.push((status, path)),
                (path, true) => non_utf8.push((status, path)),
            }
        }
        Ok(Self { entries, non_utf8 })
    }

    /// Refuses when the stash would take a file whose name isn't valid UTF-8 (#1363): one
    /// [`Self::changed_paths`] would list if its name were text. Without `include_untracked`
    /// an untracked one stays where it is, as with git.
    fn refuse_non_utf8(&self, include_untracked: bool) -> Result<(), StashError> {
        let mut left_out = git2::Status::IGNORED;
        if !include_untracked {
            left_out |= git2::Status::WT_NEW;
        }
        match self
            .non_utf8
            .iter()
            .find(|(status, path)| !status.difference(left_out).is_empty() && !path.ends_with('/'))
        {
            Some((_, path)) => Err(StashError::NonUtf8Path(path.clone())),
            None => Ok(()),
        }
    }

    /// `collect_paths(repo, paths, include_untracked)`, read from this scan (#1243). That status
    /// pass leaves ignored entries out (and untracked ones, unless `include_untracked`), so an
    /// entry counts here by its other flags, as in `changed_paths`.
    fn selection(&self, paths: &[String], include_untracked: bool) -> Selection {
        let picked: std::collections::HashSet<&str> = paths.iter().map(String::as_str).collect();
        let mut left_out = git2::Status::IGNORED;
        if !include_untracked {
            left_out |= git2::Status::WT_NEW;
        }
        let mut selection = Selection {
            tracked: Vec::new(),
            untracked: Vec::new(),
            deleted: std::collections::HashSet::new(),
        };
        for (status, raw) in &self.entries {
            let status = status.difference(left_out);
            if status.is_empty() || !picked.contains(raw.as_str()) {
                continue;
            }
            if status.contains(git2::Status::INDEX_DELETED) {
                selection.deleted.insert(raw.clone());
            }
            if raw.ends_with('/') {
                continue;
            }
            if status == git2::Status::WT_NEW {
                selection.untracked.push(raw.clone());
            } else {
                selection.tracked.push(raw.clone());
            }
        }
        selection
    }

    /// Every changed file path, as `save_path_limited_stash` selects them: staged and unstaged
    /// changes and, with `include_untracked`, untracked files; never ignored files or untracked
    /// nested repositories (#243).
    ///
    /// As the status pass without ignored entries (and without untracked ones, unless
    /// `include_untracked`) lists them: an entry counts by its other flags. One the index no
    /// longer has and that is ignored or untracked now (`INDEX_DELETED` with `IGNORED` or
    /// `WT_NEW`) is still a change; an untracked folder (a nested repository) is not a file.
    fn changed_paths(&self, include_untracked: bool) -> Vec<String> {
        let mut left_out = git2::Status::IGNORED;
        if !include_untracked {
            left_out |= git2::Status::WT_NEW;
        }
        self.entries
            .iter()
            .filter(|(status, raw)| !status.difference(left_out).is_empty() && !raw.ends_with('/'))
            .map(|(_, raw)| raw.clone())
            .collect()
    }

    /// For the entry `raw` with `status`: a file the index no longer has but the worktree still
    /// does, and that status doesn't report as `WT_NEW` (`git rm --cached`, then ignored, alone
    /// or as part of an ignored folder). A stash doesn't record it (libgit2's skips ignored
    /// files; the path-limited stash would record it but put HEAD's entry back in the index, so
    /// the file would be tracked again after a pop, #259), and the revert writes the committed
    /// version over it (with keep-index it deletes it): `IgnoredOverwritten`, naming the folder
    /// ignored as a whole that holds it, or else `raw`. Status reports such a folder's files one
    /// by one only when the index still had them (`INDEX_DELETED`), without the `IGNORED` flag.
    fn ignored_overwritten(
        &self,
        workdir: Option<&std::path::Path>,
        status: git2::Status,
        raw: &str,
    ) -> Option<String> {
        if !status.contains(git2::Status::INDEX_DELETED)
            || status.contains(git2::Status::WT_NEW)
            || !workdir.is_some_and(|workdir| {
                std::fs::symlink_metadata(workdir.join(raw)).is_ok_and(|meta| !meta.is_dir())
            })
        {
            return None;
        }
        let folder = self.entries.iter().find_map(|(status, folder)| {
            let folder = folder.strip_suffix('/')?;
            (status.contains(git2::Status::IGNORED)
                && raw
                    .strip_prefix(folder)
                    .is_some_and(|rest| rest.starts_with('/')))
            .then_some(folder)
        });
        Some(folder.unwrap_or(raw).to_string())
    }
}

/// What `entry_in_the_way` found: the worktree entry `path` the reset would delete, the
/// restored path `tracked` it is in the way of, and what kind of entry it is.
struct InTheWay {
    path: String,
    tracked: String,
    kind: Kind,
}

enum Kind {
    /// An untracked file (only reported when untracked files are left out of the stash).
    Untracked,
    /// An ignored file or folder: never stashed.
    Ignored,
    /// An untracked folder holding a `.git`: never stashed.
    Repository,
    /// An ignored file (or one in the ignored folder `path`) the index no longer has, at a
    /// restored file's path: the reset overwrites it.
    IgnoredOverwritten,
}

/// Before a whole stash: the first worktree entry the reset would delete because it is in the
/// way of a restored path, with that path. libgit2's forced checkout (`GIT_CHECKOUT_FORCE`)
/// removes a non-folder where the restored tree has a folder (`checkout_action_with_wd_blocker`)
/// and a folder where it has a file (`checkout_action_with_wd_dir`, removed with everything in
/// it, a nested `.git` included), ignored or not. (`GIT_CHECKOUT_REMOVE_UNTRACKED` removing a
/// whole untracked folder is left to `kept_entry_in_untracked_folder`.) So in the way are:
///
/// - an ignored file or folder, or an untracked nested repository, in either mode;
/// - an untracked file only when `include_untracked` is off (otherwise it is in the stash);
/// - a non-folder at a restored file's path that the index no longer has and status doesn't
///   report as `WT_NEW` (`git rm --cached`, then ignored, alone or as part of an ignored
///   folder): the stash doesn't record it and the reset overwrites it (`IgnoredOverwritten`).
///
/// The restored tree is HEAD's; with `keep_index` the index's too: libgit2 resets once to the
/// index commit, but with HEAD as the checkout baseline, so it still removes what is in the way
/// of a path HEAD has and the index deletes (git does too). Where names fold (`try_folds_case`:
/// the repository sets `core.ignorecase`, or always on macOS and Windows) paths compare as
/// `fold_name` folds them, like the apply/pop check (`refuse_untracked_below_tracked_file`) and
/// the case-collision walker: `docs` is in the way of `Docs/f`, `STRASSE` of `Straße/f` and an
/// NFD `Café` of an NFC `Café/f` (#337). Untracked symlinks are left to the hazard route
/// (`BeyondSymlink`).
fn entry_in_the_way(
    repo: &Repository,
    scan: &WorktreeScan,
    head_files: &[String],
    keep_index: bool,
    include_untracked: bool,
) -> Result<Option<InTheWay>, StashError> {
    let ignore_case = crate::worktree_guard::try_folds_case(repo)?;
    let fold = |path: &str| {
        if ignore_case {
            // `path` is UTF-8 and `fold_name` keeps it so; the lossy branch never runs.
            String::from_utf8(crate::worktree_guard::fold_name(path.as_bytes()))
                .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
        } else {
            path.to_string()
        }
    };
    // Folded path → the restored path: every file, and every folder with its first file.
    let mut files = std::collections::HashMap::new();
    let mut folders = std::collections::HashMap::new();
    let mut add = |path: &str| {
        let folded = fold(path);
        for (slash, _) in folded.match_indices('/') {
            folders
                .entry(folded[..slash].to_string())
                .or_insert_with(|| path.to_string());
        }
        files.insert(folded, path.to_string());
    };
    for path in head_files {
        add(path);
    }
    if keep_index {
        for entry in repo.index()?.iter() {
            if (entry.flags >> 12) & 0x3 == 0 {
                add(&String::from_utf8_lossy(&entry.path));
            }
        }
    }
    let workdir = repo.workdir().map(std::path::Path::to_path_buf);
    for (status, raw) in &scan.entries {
        let status = *status;
        if files.contains_key(&fold(raw)) {
            if let Some(path) = scan.ignored_overwritten(workdir.as_deref(), status, raw) {
                return Ok(Some(InTheWay {
                    path,
                    tracked: raw.clone(),
                    kind: Kind::IgnoredOverwritten,
                }));
            }
        }
        let ignored = status.contains(git2::Status::IGNORED);
        if status != git2::Status::WT_NEW && !ignored {
            continue;
        }
        let raw = raw.as_str();
        // Untracked folders are only reported whole when they hold a repository (empty ones
        // aren't reported); ignored ones whenever the folder is ignored as a whole.
        let is_dir = raw.ends_with('/');
        let path = raw.trim_end_matches('/');
        let kind = if ignored {
            Kind::Ignored
        } else if is_dir
            && workdir
                .as_ref()
                .is_some_and(|workdir| workdir.join(path).join(".git").exists())
        {
            Kind::Repository
        } else if include_untracked {
            continue;
        } else {
            if workdir.as_ref().is_some_and(|workdir| {
                std::fs::symlink_metadata(workdir.join(path)).is_ok_and(|meta| meta.is_symlink())
            }) {
                continue;
            }
            Kind::Untracked
        };
        let folded = fold(path);
        let in_the_way_of = if is_dir {
            // A folder where the restored tree has a file: the reset replaces the folder.
            files.get(&folded)
        } else {
            // A file where the restored tree has a folder: the reset checks out its files.
            folders.get(&folded)
        }
        .or_else(|| {
            // Anything below a path the restored tree has as a file: the reset replaces the
            // folder that holds it.
            folded
                .match_indices('/')
                .find_map(|(slash, _)| files.get(&folded[..slash]))
        });
        if let Some(tracked) = in_the_way_of {
            return Ok(Some(InTheWay {
                path: path.to_string(),
                tracked: tracked.clone(),
                kind,
            }));
        }
    }
    Ok(None)
}

/// Blob id and mode of a worktree file, with clean filters applied (as `git add` would, also to
/// a link kept as a file); `None` when the file is gone.
pub(crate) fn worktree_blob<E>(
    repo: &Repository,
    workdir: &std::path::Path,
    path: &str,
    config: &crate::undo::WorktreeConfig,
    previous_mode: Option<u32>,
) -> Result<Option<(git2::Oid, u32)>, E>
where
    E: From<git2::Error> + From<std::io::Error>,
{
    let Some(file) = crate::undo::read_worktree_file(workdir, path, config, previous_mode)? else {
        return Ok(None);
    };
    let id = if file.link {
        repo.blob(&file.bytes)?
    } else {
        crate::undo::git_filtered_blob::<E>(repo, &repo.index()?, path, &file.bytes)?
    };
    Ok(Some((id, file.mode)))
}

fn undo_error(error: crate::undo::UndoError) -> StashError {
    match error {
        crate::undo::UndoError::Git(error) => StashError::Git(error),
        crate::undo::UndoError::Io(error) => StashError::Io(error),
        other => StashError::Git(git2::Error::from_str(&other.to_string())),
    }
}

pub fn list_stashes(repo: &mut Repository) -> Result<Vec<StashEntry>, StashError> {
    list_stashes_cached(repo, &mut StashCountCache::default())
}

/// What [`list_stashes_cached`] keeps between calls (#1070): each listed stash's file count and
/// whether it has staged changes, by its commit id. A stash commit never changes, so neither do
/// they; the worker keeps one per repository, so a refresh doesn't walk a stash's untracked tree
/// (possibly a big folder) again. The id names the commit's trees too, so the counts hold in any
/// repository that has that commit.
#[derive(Default)]
pub struct StashCountCache {
    counts: HashMap<git2::Oid, (usize, bool)>,
}

/// [`list_stashes`], working out a stash's counts only the first time the cache sees it. Counts
/// of stashes no longer listed are dropped.
pub fn list_stashes_cached(
    repo: &mut Repository,
    cache: &mut StashCountCache,
) -> Result<Vec<StashEntry>, StashError> {
    let mut entries = Vec::new();
    let listed = stash_reflog(repo)?;
    cache
        .counts
        .retain(|id, _| listed.iter().any(|(_, _, listed)| listed == id));
    for (index, message, id) in listed {
        let commit = repo.find_commit(id)?;
        let (file_count, has_staged_changes) = match cache.counts.get(&id) {
            Some(&counts) => counts,
            None => {
                let counts = stash_counts(repo, &commit)?;
                cache.counts.insert(id, counts);
                counts
            }
        };
        entries.push(StashEntry {
            index,
            branch: stash_branch(&message),
            message,
            commit_id: id.to_string(),
            base_id: commit.parent_id(0).ok().map(|base| base.to_string()),
            timestamp: commit.time().seconds(),
            file_count,
            has_staged_changes,
        });
    }
    Ok(entries)
}

/// The stash list as libgit2's `stash_foreach` reads it (`refs/stash`'s reflog, newest first),
/// each message read as UTF-8 with any other byte as Latin-1: libgit2 names a stash after HEAD's
/// subject as stored, in any encoding, and git2's `stash_foreach` panics on that (#1203).
fn stash_reflog(repo: &Repository) -> Result<Vec<(usize, String, git2::Oid)>, StashError> {
    match repo.find_reference("refs/stash") {
        Err(error) if error.code() == ErrorCode::NotFound => return Ok(Vec::new()),
        result => result?,
    };
    Ok(repo
        .reflog("refs/stash")?
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let message = crate::message_text::text(entry.message_bytes().unwrap_or_default());
            (index, message, entry.id_new())
        })
        .collect())
}

/// A stash's file count (tracked changes against its base, plus untracked files) and whether its
/// index commit differs from its base.
fn stash_counts(repo: &Repository, commit: &git2::Commit<'_>) -> Result<(usize, bool), StashError> {
    let tree = commit.tree()?;
    let base = commit.parent(0).ok().map(|base| base.tree()).transpose()?;
    let has_staged_changes = match (&base, commit.parent(1)) {
        (Some(base), Ok(index_commit)) => index_commit.tree_id() != base.id(),
        _ => false,
    };
    let mut file_count = repo
        .diff_tree_to_tree(base.as_ref(), Some(&tree), None)?
        .deltas()
        .len();
    if let Ok(untracked) = commit.parent(2) {
        untracked
            .tree()?
            .walk(git2::TreeWalkMode::PreOrder, |_, entry| {
                if entry.kind() != Some(git2::ObjectType::Tree) {
                    file_count += 1;
                }
                git2::TreeWalkResult::Ok
            })?;
    }
    Ok((file_count, has_staged_changes))
}

/// The trees of `stash@{index}`: its worktree commit and its index and untracked parents.
/// Refuses `stash@{index}` when a file its apply writes uses an external filter driver
/// (#1063): what its work-tree and index trees change over its base, and its untracked files.
/// libgit2's apply goes on after a refused checkout, so this runs before any route starts.
fn refuse_filtered_stash(repo: &Repository, index: usize) -> Result<(), StashError> {
    let Some(id) = repo
        .reflog("refs/stash")
        .ok()
        .and_then(|reflog| reflog.get(index).map(|entry| entry.id_new()))
    else {
        return Ok(());
    };
    let stash = repo.find_commit(id)?;
    let base = stash.parent(0)?.tree()?;
    crate::external_filter::refuse_trees::<StashError>(repo, Some(&base), &stash.tree()?)?;
    if let Ok(staged) = stash.parent(1) {
        crate::external_filter::refuse_trees::<StashError>(repo, Some(&base), &staged.tree()?)?;
    }
    if let Ok(untracked) = stash.parent(2) {
        crate::external_filter::refuse_trees::<StashError>(repo, None, &untracked.tree()?)?;
    }
    Ok(())
}

fn stash_trees(repo: &Repository, index: usize) -> Result<Vec<git2::Tree<'_>>, StashError> {
    let Some(id) = repo
        .reflog("refs/stash")
        .ok()
        .and_then(|reflog| reflog.get(index).map(|entry| entry.id_new()))
    else {
        return Ok(Vec::new());
    };
    let stash = repo.find_commit(id)?;
    let mut trees = vec![stash.tree()?];
    for parent in stash.parents().skip(1) {
        trees.push(parent.tree()?);
    }
    Ok(trees)
}

/// Applies `stash@{index}`. `restore_index` also restages what was staged (libgit2's
/// `REINSTATE_INDEX`, `git stash apply --index`). libgit2 refuses outright while the index
/// differs from HEAD; its errors are mapped to user-facing variants.
///
/// `expected`, when given, is the stash's commit id as the caller listed it; a mismatch with
/// `stash@{index}` is `StashListChanged`.
pub fn apply_stash(
    repo: &mut Repository,
    index: usize,
    expected: Option<&str>,
    restore_index: bool,
) -> Result<StashApplyOutcome, StashError> {
    crate::valueless_setting::refuse_for_merge::<StashError>(repo)?;
    ensure_stash_at(repo, index, expected)?;
    // Strictly, on every OS, before the checks below and libgit2's checkout (#369), as
    // `prepare_forced_checkout` does: `try_folds_case` doesn't read it on macOS and Windows.
    crate::worktree_guard::core_ignorecase(repo)?;
    if repo.index()?.has_conflicts() {
        return Err(StashError::UnresolvedConflicts);
    }
    refuse_filtered_stash(repo, index)?;
    // Safe checkouts create files through a symlinked folder (#114): the stash's worktree,
    // index and untracked trees are what the apply writes.
    {
        let incoming = stash_trees(repo, index)?;
        let incoming: Vec<_> = incoming
            .iter()
            .map(|tree| {
                crate::worktree_guard::Incoming::Merge(crate::worktree_guard::GuardSource::Tree(
                    tree,
                ))
            })
            .collect();
        crate::worktree_guard::refuse_linked_folders::<StashError>(repo, &incoming)?;
    }
    let Some(outside) = outside_cone(repo, index, restore_index)? else {
        return apply_routes(repo, index, restore_index).inspect(|outcome| rerere(repo, outcome));
    };
    match apply_routes(repo, index, restore_index) {
        Ok(outcome) => {
            outside.finish(repo)?;
            rerere(repo, &outcome);
            Ok(outcome)
        }
        // The refusal is what the user needs to read; a failed roll-back leaves only files
        // written from the index, unmarked.
        Err(error) => {
            let _ = outside.roll_back(repo);
            Err(error)
        }
    }
}

/// git's rerere once an apply stopped with conflicts (#1404). The outcome keeps the conflicts
/// it met, so Pop keeps the stash even when `rerere.autoUpdate` resolved them all, as git's.
fn rerere(repo: &Repository, outcome: &StashApplyOutcome) {
    if matches!(outcome, StashApplyOutcome::Conflicted { .. }) {
        crate::rerere::run(repo);
    }
}

/// What applying a stash does to the skip-worktree entries (every file outside a sparse
/// checkout), as `git stash apply` does it (#1184), with [`crate::outside_cone::OutsideCone`].
/// libgit2 knows nothing of the mark: it left out a stashed change to a missing marked file
/// (and Pop then dropped the stash), and it writes a file the restored staged changes add,
/// unmarked.
///
/// - A marked path the stash changes (its work-tree tree differs from its base there) leaves
///   the sparse checkout before the
///   apply: its mark goes and a missing file is written from the index, so the apply merges it
///   as any file. git writes it and drops the mark too (with conflict markers on a conflict).
/// - With the staged changes restored, such a path or a path the index didn't have that lies
///   outside the sparse patterns, and whose staged version is also its work-tree version,
///   ends marked and its file removed, as git leaves it. git leaves an unstaged edit of a marked
///   path out then (the file stays marked and missing, the edit is lost); it is kept here,
///   written and unmarked, as without the staged changes.
/// - Every other marked path keeps its mark.
///
/// Unmarks and writes the marked paths `stash@{index}` changes; `None` (nothing done) when the
/// index has no marked entry.
fn outside_cone(
    repo: &Repository,
    index: usize,
    restore_index: bool,
) -> Result<Option<crate::outside_cone::OutsideCone>, StashError> {
    use crate::outside_cone::Version;
    let mut repo_index = repo.index()?;
    repo_index.read(false)?;
    let marked = crate::index_marks::skip_worktree_paths(&repo_index);
    if marked.is_empty() {
        return Ok(None);
    }
    if repo.workdir().is_none() {
        return Ok(None);
    }
    // No such stash: the apply reports it.
    let Some(id) = repo
        .reflog("refs/stash")?
        .get(index)
        .map(|entry| entry.id_new())
    else {
        return Ok(None);
    };
    let stash = repo.find_commit(id)?;
    let base = stash.parent(0)?.tree()?;
    let worktree = stash.tree()?;
    let staged = match stash.parent(1) {
        Ok(commit) if restore_index && commit.tree_id() != base.id() => Some(commit.tree()?),
        _ => None,
    };
    let version = |tree: &git2::Tree<'_>, path: &[u8]| -> Version {
        tree.get_path(&crate::worktree_guard::path_from_bytes(path))
            .ok()
            .map(|entry| (entry.id(), entry.filemode() as u32))
    };
    // Only the work-tree tree counts: a path whose staged change alone differs from the base
    // stays marked, as git restores it into the index only.
    let (changed, kept): (Vec<_>, Vec<_>) = marked
        .into_iter()
        .partition(|path| version(&worktree, path) != version(&base, path));
    let mut restaged = Vec::new();
    if let Some(staged) = &staged {
        let sparse = crate::sparse::Sparse::read(repo)?;
        let present: std::collections::HashSet<Vec<u8>> =
            repo_index.iter().map(|entry| entry.path).collect();
        let mut flat = git2::Index::new()?;
        flat.read_tree(staged)?;
        for entry in flat.iter() {
            let new = !present.contains(&entry.path);
            if (new || changed.contains(&entry.path)) && sparse.excludes(&entry.path) {
                let in_worktree = version(&worktree, &entry.path);
                restaged.push((entry.path, in_worktree));
            }
        }
    }
    Ok(Some(crate::outside_cone::OutsideCone::prepare(
        repo, changed, kept, restaged,
    )?))
}

/// [`apply_stash`]'s routes, once its refusals are through.
fn apply_routes(
    repo: &mut Repository,
    index: usize,
    restore_index: bool,
) -> Result<StashApplyOutcome, StashError> {
    // A stash whose untracked files need a tracked path out of the way first (a file that
    // replaced a folder, or files in a folder that replaced a file, #229) is applied in git's
    // order by Browsitory itself; libgit2 checks the untracked files out first and can't.
    let swapped_folder = untracked_file_over_folder(repo, index)?;
    let below_file = untracked_below_tracked_file(repo, index)?;
    if swapped_folder || below_file.is_some() {
        return apply_in_order(repo, index, restore_index, below_file);
    }
    if let Some((merged, untracked)) = file_folder_merge(repo, index, restore_index)? {
        return apply_with_file_folder_conflict(repo, merged, untracked);
    }
    let mut options = git2::StashApplyOptions::new();
    if restore_index {
        options.reinstantiate_index();
    }
    // Default (safe) checkout strategy: refuses to overwrite a locally modified file, like
    // `branch::switch_branch`'s `checkout_tree(..., None)`. A checkout that stops part-way (a
    // file another program holds open, a read-only file) is rolled back, so the apply can be
    // tried again (#321): libgit2 checks out from the index, which it writes only at the end.
    let written = crate::partial_checkout::Written::default();
    let mut checkout = git2::build::CheckoutBuilder::new();
    let filters = written.record(repo, &mut checkout);
    options.checkout_options(checkout);
    let applied = repo.stash_apply(index, Some(&mut options));
    let repo: &Repository = repo;
    // libgit2 goes on after a refused checkout; the files were checked first
    // (`refuse_filtered_stash`).
    filters.check()?;
    applied.map_err(|error| {
        let restored = crate::partial_checkout::roll_back(repo, &written);
        match (error.code(), error.class()) {
            (ErrorCode::Uncommitted, _) => StashError::StagedChanges,
            (ErrorCode::Conflict, ErrorClass::Checkout) => StashError::WouldOverwrite,
            (ErrorCode::Conflict, _) => StashError::IndexConflict,
            // libgit2's stash apply trips over a stashed file whose directory is a symlink in
            // HEAD (the directory had replaced a tracked symlink when the file was stashed) and
            // looks up a null blob id. Nothing has been written at that point.
            (ErrorCode::NotFound, ErrorClass::Odb) if error.message().contains("null OID") => {
                StashError::SymlinkReplacedByDirectory
            }
            _ => crate::partial_checkout::report(
                repo,
                restored,
                crate::HeldDuring::RolledBack,
                error,
            ),
        }
    })?;
    crate::merge_driver::keep_ours(repo);
    let mut files = Vec::new();
    let repo_index = repo.index()?;
    if repo_index.has_conflicts() {
        for conflict in repo_index.conflicts()? {
            if let Some(path) = crate::merge::conflict_path(&conflict?) {
                if !files.contains(&path) {
                    files.push(path);
                }
            }
        }
    }
    if files.is_empty() {
        Ok(StashApplyOutcome::Applied)
    } else {
        Ok(StashApplyOutcome::Conflicted { files })
    }
}

/// Checks libgit2's merges of `stash@{index}` before anything is written. Redoes in memory the
/// merges libgit2's `git_stash_apply` checks out and stages: the stash's worktree tree onto the
/// index (against the stash's base), and with `restore_index` its index tree. libgit2 merges
/// onto the index and refuses unless it matches HEAD (`StagedChanges`), so HEAD's tree stands
/// in for it; when they differ there is nothing to check.
///
/// - A case pair HEAD doesn't hold while `core.ignorecase` is on is refused (#522).
/// - With `restore_index`, a file and a folder of the same name in the index tree's merge,
///   which libgit2 misses (#410), is refused as `IndexConflict`, as `git stash apply --index`
///   refuses it ("Conflicts in index. Try without --index.").
/// - The same in the worktree tree's merge returns that merge, with the stash's untracked
///   tree, for [`apply_with_file_folder_conflict`] to write as git's conflict (#416). git then
///   leaves the index unstashed also with `--index`. An untracked file at a path that merge
///   holds is refused (`FileFolderConflict`): git would leave the conflict without it.
///
/// The untracked files merge with no ancestor, so a file there can't hide a deletion;
/// `refuse_untracked_file_over_folder` and `refuse_untracked_below_tracked_file` cover their
/// file/folder cases.
fn file_folder_merge(
    repo: &Repository,
    index: usize,
    restore_index: bool,
) -> Result<Option<(git2::Index, Option<git2::Oid>)>, StashError> {
    let Some(id) = repo
        .reflog("refs/stash")
        .ok()
        .and_then(|reflog| reflog.get(index).map(|entry| entry.id_new()))
    else {
        return Ok(None);
    };
    let Ok(head_tree) = repo.head().and_then(|head| head.peel_to_tree()) else {
        return Ok(None);
    };
    let staged = repo.diff_tree_to_index(Some(&head_tree), None, None)?;
    if staged.deltas().len() > 0 {
        return Ok(None);
    }
    let stash = repo.find_commit(id)?;
    let base = stash.parent(0)?.tree()?;
    let modified = repo.merge_trees(&base, &head_tree, &stash.tree()?, None)?;
    let colliding = crate::file_folder::find_file_folder_conflict(&modified);
    // libgit2's ignore-case index would keep one name of a case pair the stash brings in (#522).
    crate::worktree_guard::refuse_case_pair_brought_in::<StashError>(
        repo,
        &crate::worktree_guard::GuardSource::Index(&modified),
        Some(&head_tree),
    )?;
    if restore_index {
        let index_commit = stash.parent(1)?;
        let index_tree = index_commit.tree()?;
        if index_tree.id() != base.id() {
            let index_base = index_commit.parent(0)?.tree()?;
            let unstashed = repo.merge_trees(&index_base, &head_tree, &index_tree, None)?;
            if crate::file_folder::find_file_folder_conflict(&unstashed).is_some() {
                return Err(StashError::IndexConflict);
            }
            crate::worktree_guard::refuse_case_pair_brought_in::<StashError>(
                repo,
                &crate::worktree_guard::GuardSource::Index(&unstashed),
                Some(&head_tree),
            )?;
        }
    }
    let Some(conflict) = colliding else {
        return Ok(None);
    };
    let untracked = stash.parent(2).ok().map(|commit| commit.tree_id());
    if let Some(tree) = untracked {
        let mut files = git2::Index::new()?;
        files.read_tree(&repo.find_tree(tree)?)?;
        let merged: std::collections::HashSet<Vec<u8>> =
            modified.iter().map(|entry| entry.path).collect();
        if files.iter().any(|entry| merged.contains(&entry.path)) {
            return Err(conflict.into());
        }
    }
    Ok(Some((modified, untracked)))
}

/// Applies a stash whose changes meet HEAD as a file and a folder of the same name, which
/// libgit2 merges without a conflict and can't check out (#410), as `git stash apply` does
/// (#416): `merged` (the worktree tree's merge, see [`file_folder_merge`]) becomes the index
/// with HEAD's file as the conflict `c~Updated upstream` (the stash's as `c~Stashed changes`),
/// the folder's files are written and the stash's `untracked` files restored, rolled back
/// together when the checkout stops part-way (#321). As after any conflicted apply the index
/// keeps the merged changes staged, nothing is unstashed into it, and the stash is kept.
fn apply_with_file_folder_conflict(
    repo: &Repository,
    merged: git2::Index,
    untracked: Option<git2::Oid>,
) -> Result<StashApplyOutcome, StashError> {
    let untracked = untracked.map(|id| repo.find_tree(id)).transpose()?;
    // libgit2's apply checks out safely here and refuses a local change in the way.
    let how = crate::file_folder::ConflictCheckout {
        our_label: "Updated upstream",
        their_label: "Stashed changes",
        untracked: untracked.as_ref(),
        skip_local_changes: false,
    };
    let index = crate::file_folder::check_out_as_conflicts::<StashError>(repo, merged, how)
        .map_err(|error| match error {
            // A local change or an untracked file in the way, as libgit2's apply reports it.
            StashError::Git(error) if is_checkout_conflict(&error) => StashError::WouldOverwrite,
            other => other,
        })?;
    let files = crate::file_folder::conflicted_files(&index)?;
    Ok(StashApplyOutcome::Conflicted { files })
}

/// libgit2's safe checkout refused before writing anything: a file in the way.
fn is_checkout_conflict(error: &git2::Error) -> bool {
    error.code() == ErrorCode::Conflict && error.class() == ErrorClass::Checkout
}

/// Whether `stash@{index}` holds an untracked file where the worktree has a real folder and the
/// stash itself recorded that swap (its base has the folder, its worktree tree doesn't): then
/// `true`, and [`apply_in_order`] applies it. libgit2 checks the untracked files out before the
/// tracked changes (git does it the other way round), so it can't put the file back, and it
/// would report success with the file left as `<name>~Stashed changes` (#186). A folder that is
/// new since the stash is refused (`UntrackedOverFolder`); nothing is written.
fn untracked_file_over_folder(repo: &Repository, index: usize) -> Result<bool, StashError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(false);
    };
    let Some(id) = repo
        .reflog("refs/stash")
        .ok()
        .and_then(|reflog| reflog.get(index).map(|entry| entry.id_new()))
    else {
        return Ok(false);
    };
    let stash = repo.find_commit(id)?;
    let Ok(untracked) = stash.parent(2) else {
        return Ok(false);
    };
    let mut blocked = None;
    untracked
        .tree()?
        .walk(git2::TreeWalkMode::PreOrder, |root, entry| {
            if entry.kind() == Some(git2::ObjectType::Tree) {
                return git2::TreeWalkResult::Ok;
            }
            let Ok(name) = entry.name() else {
                return git2::TreeWalkResult::Ok;
            };
            if std::fs::symlink_metadata(workdir.join(root).join(name))
                .is_ok_and(|meta| meta.is_dir())
            {
                blocked = Some(format!("{root}{name}"));
                return git2::TreeWalkResult::Abort;
            }
            git2::TreeWalkResult::Ok
        })
        .or_else(|error| {
            // `Abort` surfaces as a `User` error.
            if blocked.is_some() {
                Ok(())
            } else {
                Err(error)
            }
        })?;
    let Some(path) = blocked else {
        return Ok(false);
    };
    let is_folder = |tree: &git2::Tree| {
        tree.get_path(std::path::Path::new(&path))
            .is_ok_and(|entry| entry.kind() == Some(git2::ObjectType::Tree))
    };
    if is_folder(&stash.parent(0)?.tree()?) && !is_folder(&stash.tree()?) {
        Ok(true)
    } else {
        Err(StashError::UntrackedOverFolder(path))
    }
}

/// The first untracked file of `stash@{index}` below a path the repository index has as a file,
/// with that path (`(untracked, file)`). libgit2 merges the untracked tree against the index
/// (`merge_index_and_tree(NULL, repo_index, untracked_tree)`, stash.c), so `d/x` over the
/// indexed file `d` is a directory/file conflict it checks out as `d~Updated upstream` while
/// reporting success, and a pop would drop the stash (#206). Typically the stash itself recorded
/// the swap (the untracked `d/x` with the file `d` deleted): [`apply_in_order`] applies the
/// deletion first, and refuses (`UntrackedBelowTrackedFile`) when the stash's tracked changes
/// keep `d`, writing nothing. libgit2's merge compares exact case. Where names fold (`try_folds_case`: the repository sets
/// `core.ignorecase`, or always on macOS and Windows, like the case-collision walker) paths
/// compare as `fold_name` folds them, so `d/x` is found over the indexed file `D` too (#234). On a case-insensitive
/// drive `d` is `D` and `git stash pop` refuses as well. On a case-sensitive drive with
/// `core.ignorecase` set, git would pop it; Browsitory refuses on purpose, since the setting may
/// be right (a Linux casefold folder or a vfat mount folds names too).
fn untracked_below_tracked_file(
    repo: &Repository,
    index: usize,
) -> Result<Option<(String, String)>, StashError> {
    let Some(id) = repo
        .reflog("refs/stash")
        .ok()
        .and_then(|reflog| reflog.get(index).map(|entry| entry.id_new()))
    else {
        return Ok(None);
    };
    let Ok(untracked) = repo.find_commit(id)?.parent(2) else {
        return Ok(None);
    };
    let ignore_case = crate::worktree_guard::try_folds_case(repo)?;
    let fold = |path: &[u8]| {
        let folded = if ignore_case {
            crate::worktree_guard::fold_name(path)
        } else {
            path.to_vec()
        };
        String::from_utf8_lossy(&folded).into_owned()
    };
    // Folded path → the index's own spelling. When two index paths fold together (only a
    // case-sensitive drive holds both), the first in index order is the one reported.
    let mut files = std::collections::HashMap::new();
    for entry in repo.index()?.iter() {
        if (entry.flags >> 12) & 0x3 == 0 {
            files
                .entry(fold(&entry.path))
                .or_insert_with(|| String::from_utf8_lossy(&entry.path).into_owned());
        }
    }
    let mut blocked = None;
    untracked
        .tree()?
        .walk(git2::TreeWalkMode::PreOrder, |root, entry| {
            if entry.kind() == Some(git2::ObjectType::Tree) {
                return git2::TreeWalkResult::Ok;
            }
            let Ok(name) = entry.name() else {
                return git2::TreeWalkResult::Ok;
            };
            let path = format!("{root}{name}");
            let folded = fold(path.as_bytes());
            if let Some(file) = folded
                .match_indices('/')
                .find_map(|(slash, _)| files.get(&folded[..slash]))
            {
                blocked = Some((path.clone(), file.clone()));
                return git2::TreeWalkResult::Abort;
            }
            git2::TreeWalkResult::Ok
        })
        .or_else(|error| {
            // `Abort` surfaces as a `User` error.
            if blocked.is_some() {
                Ok(())
            } else {
                Err(error)
            }
        })?;
    Ok(blocked)
}

/// `path` as the stash's file/folder checks compare it: folded where names fold (see
/// [`untracked_below_tracked_file`]).
fn compare_key(ignore_case: bool, path: &[u8]) -> String {
    let folded = if ignore_case {
        crate::worktree_guard::fold_name(path)
    } else {
        path.to_vec()
    };
    String::from_utf8_lossy(&folded).into_owned()
}

/// Applies `stash@{index}`, whose untracked files need a tracked path out of the way first, in
/// git's order (#229): the tracked changes before the untracked files. libgit2's apply checks the
/// untracked files out first, against the index, so it can't bring back a file that replaced a
/// folder (`d` with `d/f` deleted, #186) or files in a folder that replaced a file (`d/x` with
/// `d` deleted, #206).
///
/// Merges as libgit2's `git_stash_apply` does, with HEAD's tree for the index (both refuse
/// unless they match, `StagedChanges`): the stash's worktree tree onto HEAD against its base,
/// and the index to leave behind, its index tree with `restore_index` (a conflict there is
/// `IndexConflict`), else HEAD's plus the files the stash added. Then one safe checkout writes
/// the merge and the untracked files together: a checkout removes before it writes, so `d`'s
/// folder (or file) is gone before `d` (or `d/x`) is written. A local change or an entry the
/// stash doesn't hold in the way refuses the checkout (`WouldOverwrite`), and a checkout that
/// stops part-way is rolled back (#321), as for libgit2's apply.
///
/// Refused before anything is written: an untracked file below a path the merge keeps as a file
/// (`UntrackedBelowTrackedFile`; the file was committed after stashing, or HEAD changed it), an
/// untracked file at a path the merge keeps or below which it keeps files (`FileReplacedFolder`,
/// HEAD changed a file of the folder), and a file and a folder of one name in the merge
/// (`FileFolderConflict`). `below_file` is the untracked file and indexed file
/// [`untracked_below_tracked_file`] found, reported when the index differs from HEAD.
fn apply_in_order(
    repo: &mut Repository,
    index: usize,
    restore_index: bool,
    below_file: Option<(String, String)>,
) -> Result<StashApplyOutcome, StashError> {
    let repo: &Repository = repo;
    let Some(id) = repo
        .reflog("refs/stash")
        .ok()
        .and_then(|reflog| reflog.get(index).map(|entry| entry.id_new()))
    else {
        return Err(StashError::StashListChanged);
    };
    let stash = repo.find_commit(id)?;
    let head_tree = repo.head()?.peel_to_tree()?;
    let mut repo_index = repo.index()?;
    if repo
        .diff_tree_to_index(Some(&head_tree), Some(&repo_index), None)?
        .deltas()
        .len()
        > 0
    {
        return Err(match below_file {
            Some((untracked, file)) => StashError::UntrackedBelowTrackedFile { untracked, file },
            None => StashError::StagedChanges,
        });
    }
    let base = stash.parent(0)?.tree()?;
    let stash_tree = stash.tree()?;
    let modified = repo.merge_trees(&base, &head_tree, &stash_tree, None)?;
    if let Some(conflict) = crate::file_folder::find_file_folder_conflict(&modified) {
        return Err(conflict.into());
    }
    crate::worktree_guard::refuse_case_pair_brought_in::<StashError>(
        repo,
        &crate::worktree_guard::GuardSource::Index(&modified),
        Some(&head_tree),
    )?;
    let index_commit = stash.parent(1)?;
    let index_tree = index_commit.tree()?;
    let unstashed = if restore_index {
        if index_tree.id() == base.id() {
            None
        } else {
            let index_base = index_commit.parent(0)?.tree()?;
            let unstashed = repo.merge_trees(&index_base, &head_tree, &index_tree, None)?;
            if unstashed.has_conflicts()
                || crate::file_folder::find_file_folder_conflict(&unstashed).is_some()
            {
                return Err(StashError::IndexConflict);
            }
            crate::worktree_guard::refuse_case_pair_brought_in::<StashError>(
                repo,
                &crate::worktree_guard::GuardSource::Index(&unstashed),
                Some(&head_tree),
            )?;
            Some(unstashed)
        }
    } else {
        // libgit2's `stage_new_files`: the base plus the files the stash added, with their
        // stashed (worktree) content, merged onto HEAD.
        let mut adds = git2::Index::new()?;
        adds.read_tree(&base)?;
        let mut added = false;
        let mut stashed = git2::Index::new()?;
        stashed.read_tree(&stash_tree)?;
        for entry in stashed.iter() {
            if base
                .get_path(&crate::worktree_guard::path_from_bytes(&entry.path))
                .is_err()
            {
                adds.add(&entry)?;
                added = true;
            }
        }
        if added {
            let adds_tree = repo.find_tree(adds.write_tree_to(repo)?)?;
            Some(repo.merge_trees(&base, &head_tree, &adds_tree, None)?)
        } else {
            None
        }
    };

    let mut untracked_files = git2::Index::new()?;
    untracked_files.read_tree(&stash.parent(2)?.tree()?)?;
    let ignore_case = crate::worktree_guard::try_folds_case(repo)?;
    // Folded path → the merge's own spelling; the first in index order when two fold together.
    let mut merged = std::collections::HashMap::new();
    for entry in modified.iter() {
        merged
            .entry(compare_key(ignore_case, &entry.path))
            .or_insert(entry.path);
    }
    let merged_folders: std::collections::HashSet<String> = merged
        .keys()
        .flat_map(|path| {
            path.match_indices('/')
                .map(|(slash, _)| path[..slash].to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    for entry in untracked_files.iter() {
        let untracked = String::from_utf8_lossy(&entry.path).into_owned();
        let key = compare_key(ignore_case, &entry.path);
        if merged.contains_key(&key) || merged_folders.contains(&key) {
            return Err(StashError::FileReplacedFolder(untracked));
        }
        if let Some(file) = key
            .match_indices('/')
            .find_map(|(slash, _)| merged.get(&key[..slash]))
        {
            return Err(StashError::UntrackedBelowTrackedFile {
                untracked,
                file: String::from_utf8_lossy(file).into_owned(),
            });
        }
    }

    // libgit2's safe checkout doesn't refuse a folder in the way of a file that holds entries
    // HEAD doesn't have: it fails writing the file ("Is a directory"). Refuse first.
    if let Some(workdir) = repo.workdir() {
        for entry in untracked_files.iter() {
            let path = String::from_utf8_lossy(&entry.path).into_owned();
            if !folder_holds_only(&workdir.join(&path), &path, &head_tree)? {
                return Err(StashError::UntrackedOverFolder(path));
            }
        }
    }
    let original: Vec<git2::IndexEntry> = repo_index.iter().collect();
    let cached: Vec<git2::IndexEntry> = repo_index.iter().collect();
    let written = crate::partial_checkout::Written::default();
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout
        .safe()
        .our_label("Updated upstream")
        .their_label("Stashed changes");
    let filters = written.record(repo, &mut checkout);
    written.expect_conflicts(repo, &modified);
    repo_index.clear()?;
    for entry in modified.iter().chain(untracked_files.iter()) {
        repo_index.add(&entry)?;
    }
    if let Err(error) = repo.checkout_index(Some(&mut repo_index), Some(&mut checkout)) {
        let restored = crate::partial_checkout::roll_back(repo, &written);
        // Put the index back as it was (the checkout didn't write it).
        repo_index.read(true)?;
        return Err(if is_checkout_conflict(&error) {
            StashError::WouldOverwrite
        } else {
            crate::partial_checkout::report(repo, restored, crate::HeldDuring::RolledBack, error)
        });
    }
    if let Err(refusal) = filters.check() {
        // Nothing was written; put the index handle back as it was.
        repo_index.read(true)?;
        return Err(refusal.into());
    }
    // The index left behind: the merge with its conflicts when there are any (libgit2 checks
    // that out as the index), else the unstashed index, else the index as it was (HEAD's).
    // Entries that didn't change keep their cached file stats.
    let keep: std::collections::HashMap<Vec<u8>, &git2::IndexEntry> = cached
        .iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    let conflicted = modified.has_conflicts();
    let next: Vec<git2::IndexEntry> = if conflicted {
        modified.iter().collect()
    } else if let Some(unstashed) = &unstashed {
        unstashed.iter().collect()
    } else {
        original
    };
    repo_index.clear()?;
    for entry in next {
        match keep.get(&entry.path) {
            Some(old)
                if old.id == entry.id
                    && old.mode == entry.mode
                    && (entry.flags >> 12) & 0x3 == 0 =>
            {
                repo_index.add(old)?
            }
            _ => repo_index.add(&entry)?,
        }
    }
    repo_index.write()?;
    if conflicted {
        crate::merge_driver::keep_ours(repo);
        Ok(StashApplyOutcome::Conflicted {
            files: crate::file_folder::conflicted_files(&repo_index)?,
        })
    } else {
        Ok(StashApplyOutcome::Applied)
    }
}

/// Whether `full` (the worktree path of `rel`) is no real folder, or a folder holding only files
/// and links `tree` has (which a checkout that deletes them may remove), and folders of those.
fn folder_holds_only(
    full: &std::path::Path,
    rel: &str,
    tree: &git2::Tree<'_>,
) -> Result<bool, StashError> {
    if !std::fs::symlink_metadata(full).is_ok_and(|meta| meta.is_dir()) {
        return Ok(true);
    }
    for entry in std::fs::read_dir(full)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            return Ok(false);
        };
        let child = format!("{rel}/{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if name == ".git" || !folder_holds_only(&entry.path(), &child, tree)? {
                return Ok(false);
            }
        } else if !tree
            .get_path(std::path::Path::new(&child))
            .is_ok_and(|found| found.kind() == Some(git2::ObjectType::Blob))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Applies `stash@{index}` and drops it only when it applied cleanly; a conflicted apply keeps
/// the stash, like `git stash pop`. Not `git2::Repository::stash_pop`: libgit2 drops the stash
/// even when the apply left conflicts, losing it.
pub fn pop_stash(
    repo: &mut Repository,
    index: usize,
    expected: Option<&str>,
    restore_index: bool,
) -> Result<StashApplyOutcome, StashError> {
    let outcome = apply_stash(repo, index, expected, restore_index)?;
    if outcome == StashApplyOutcome::Applied {
        repo.stash_drop(index)?;
    }
    Ok(outcome)
}

/// Whether the stash commit `stash_id` holds a staged change to a file whose work-tree version
/// is the one of the commit it was made on: applying the stash without its index drops it.
pub(crate) fn has_change_only_staged(
    repo: &Repository,
    stash_id: Option<&str>,
) -> Result<bool, git2::Error> {
    let Some(stash_id) = stash_id else {
        return Ok(false);
    };
    let stash = repo.find_commit(git2::Oid::from_str(stash_id)?)?;
    let base = stash.parent(0)?.tree()?;
    let staged = stash.parent(1)?.tree()?;
    let in_worktree = repo.diff_tree_to_tree(Some(&base), Some(&stash.tree()?), None)?;
    let in_worktree: std::collections::HashSet<_> = in_worktree
        .deltas()
        .filter_map(|delta| delta.new_file().path_bytes().map(<[u8]>::to_vec))
        .collect();
    Ok(repo
        .diff_tree_to_tree(Some(&base), Some(&staged), None)?
        .deltas()
        .filter_map(|delta| delta.new_file().path_bytes().map(<[u8]>::to_vec))
        .any(|path| !in_worktree.contains(&path)))
}

/// "Branch from stash" (#1300), its first part: creates `name` at the commit `stash@{index}`
/// was made on and switches to it, after the checks that let the stash then apply there with
/// its staged changes: Apply's (no conflicts, nothing staged), the switch's (no local change in
/// its way), and no local change or untracked file at a path the stash changes or adds. git
/// switches first and only then finds that the stash can't apply; this refuses before
/// anything is created. `expected` as for [`apply_stash`].
pub fn branch_from_stash_checkout(
    repo: &mut Repository,
    index: usize,
    expected: Option<&str>,
    name: &str,
) -> Result<(), crate::branch::BranchError> {
    crate::valueless_setting::refuse_for_merge::<crate::branch::BranchError>(repo)?;
    ensure_stash_at(repo, index, expected)?;
    let stash_id = repo
        .reflog("refs/stash")?
        .get(index)
        .map(|entry| entry.id_new())
        .ok_or_else(|| StashError::NotAStash(format!("stash@{{{index}}}")))?;
    let stash = repo.find_commit(stash_id)?;
    let base = stash.parent(0)?;
    let mut repo_index = repo.index()?;
    repo_index.read(false)?;
    if repo_index.has_conflicts() {
        return Err(StashError::UnresolvedConflicts.into());
    }
    refuse_filtered_stash(repo, index)?;
    let head_tree = repo.head()?.peel_to_tree()?;
    if repo
        .diff_tree_to_index(Some(&head_tree), Some(&repo_index), None)?
        .deltas()
        .len()
        > 0
    {
        return Err(StashError::StagedChanges.into());
    }
    let base_tree = base.tree()?;
    if !crate::branch::changes_in_the_way(repo, &base_tree)?.is_empty() {
        return Err(crate::branch::BranchError::LocalChanges(name.to_string()));
    }
    let mut stashed = std::collections::HashSet::new();
    let mut add_paths = |diff: git2::Diff<'_>| {
        for delta in diff.deltas() {
            for path in [delta.old_file().path(), delta.new_file().path()]
                .into_iter()
                .flatten()
            {
                stashed.insert(path.to_string_lossy().replace('\\', "/"));
            }
        }
    };
    add_paths(repo.diff_tree_to_tree(Some(&base_tree), Some(&stash.tree()?), None)?);
    if let Ok(staged) = stash.parent(1) {
        add_paths(repo.diff_tree_to_tree(Some(&base_tree), Some(&staged.tree()?), None)?);
    }
    if let Ok(untracked) = stash.parent(2) {
        add_paths(repo.diff_tree_to_tree(None, Some(&untracked.tree()?), None)?);
    }
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false);
    let overwritten = repo
        .statuses(Some(&mut options))?
        .iter()
        .any(|entry| entry.path().is_ok_and(|path| stashed.contains(path)));
    if overwritten {
        return Err(StashError::WouldOverwrite.into());
    }
    crate::branch::create_branch(repo, name, &base.id().to_string())
}

/// `git stash branch <name> stash@{index}` (#1300): [`branch_from_stash_checkout`], then a pop
/// with the staged changes restored.
pub fn branch_from_stash(
    repo: &mut Repository,
    index: usize,
    expected: Option<&str>,
    name: &str,
) -> Result<StashApplyOutcome, crate::branch::BranchError> {
    branch_from_stash_checkout(repo, index, expected, name)?;
    Ok(pop_stash(repo, index, expected, true)?)
}

/// The files of the stash whose commit is `commit_id`; `NotAStash` when no stash entry has that
/// id (keyed by id, not index, because indices shift as stashes come and go).
pub fn stash_files(repo: &mut Repository, commit_id: &str) -> Result<StashFiles, StashError> {
    if !list_stashes(repo)?
        .iter()
        .any(|entry| entry.commit_id == commit_id)
    {
        return Err(StashError::NotAStash(commit_id.to_string()));
    }
    let tracked = crate::diff::commit_files(repo, commit_id)?;
    let stash = repo.find_commit(git2::Oid::from_str(commit_id)?)?;
    let (untracked, untracked_commit_id) = match stash.parent(2) {
        Ok(untracked_commit) => {
            let id = untracked_commit.id().to_string();
            (crate::diff::commit_files(repo, &id)?, Some(id))
        }
        Err(_) => (Vec::new(), None),
    };
    Ok(StashFiles {
        tracked,
        untracked,
        untracked_commit_id,
    })
}

/// `expected` as for `apply_stash`.
pub fn drop_stash(
    repo: &mut Repository,
    index: usize,
    expected: Option<&str>,
) -> Result<(), StashError> {
    ensure_stash_at(repo, index, expected)?;
    // Indices shift after a drop (git2's own behavior) — callers always re-fetch the full list
    // afterward, so a stale index is never held across calls.
    repo.stash_drop(index)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_passes() -> usize {
        STATUS_PASSES.with(std::cell::Cell::get)
    }

    /// `changed_paths` as it was before it read the shared scan (#243): its own status pass.
    fn changed_paths_oracle(repo: &Repository, include_untracked: bool) -> Vec<String> {
        let mut options = git2::StatusOptions::new();
        options
            .include_untracked(include_untracked)
            .recurse_untracked_dirs(true)
            .include_ignored(false)
            .exclude_submodules(true);
        let mut paths = Vec::new();
        for entry in repo.statuses(Some(&mut options)).unwrap().iter() {
            let path = entry.path().unwrap();
            if entry.status().contains(git2::Status::IGNORED) || path.ends_with('/') {
                continue;
            }
            paths.push(path.to_string());
        }
        paths
    }

    fn write(dir: &std::path::Path, path: &str, text: &str) {
        let full = dir.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    /// A repository with one committed `a.txt` and `.gitignore` (`*.log`, `build/`).
    fn repo_with_a_commit() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        {
            let mut config = repo.config().unwrap();
            config.set_str("user.name", "T").unwrap();
            config.set_str("user.email", "t@example.com").unwrap();
            config.set_bool("core.autocrlf", false).unwrap();
        }
        write(dir.path(), "a.txt", "a\n");
        write(dir.path(), ".gitignore", "*.log\nbuild/\n");
        commit_everything(&repo, &["a.txt", ".gitignore"]);
        (dir, repo)
    }

    fn commit_everything(repo: &Repository, paths: &[&str]) {
        let mut index = repo.index().unwrap();
        for path in paths {
            index.add_path(std::path::Path::new(path)).unwrap();
        }
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let sig = repo.signature().unwrap();
        let parent = repo.head().ok().map(|head| head.peel_to_commit().unwrap());
        let parents: Vec<&git2::Commit> = parent.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, "c", &tree, &parents)
            .unwrap();
    }

    /// Modified, staged (new, edit), deleted, removed from the index but still there (plain and
    /// ignored), untracked (top level and in a new folder), ignored files and folders, a new
    /// folder of ignored files only, and an untracked nested repository, in `repo_with_a_commit`.
    fn every_kind_of_entry(repo: &Repository, root: &std::path::Path) {
        for path in ["d/b.txt", "gone.txt", "kept.txt", "x.log", "d/e/f.txt"] {
            write(root, path, "1\n");
        }
        let mut index = repo.index().unwrap();
        index.add_path(std::path::Path::new("x.log")).unwrap();
        index.write().unwrap();
        commit_everything(repo, &["d/b.txt", "gone.txt", "kept.txt", "d/e/f.txt"]);
        write(root, "a.txt", "edited\n");
        write(root, "d/b.txt", "staged\n");
        write(root, "new.txt", "staged new\n");
        let mut index = repo.index().unwrap();
        index.add_path(std::path::Path::new("d/b.txt")).unwrap();
        index.add_path(std::path::Path::new("new.txt")).unwrap();
        index.remove_path(std::path::Path::new("kept.txt")).unwrap();
        index.remove_path(std::path::Path::new("x.log")).unwrap();
        index.write().unwrap();
        std::fs::remove_file(root.join("gone.txt")).unwrap();
        write(root, "d/e/f.txt", "edited\n");
        for path in ["u.txt", "u/dir/f.txt", "y.log", "build/out.o", "only/z.log"] {
            write(root, path, "u\n");
        }
        Repository::init(root.join("nested")).unwrap();
        write(root, "nested/n.txt", "n\n");
    }

    /// Every kind of entry status reports: modified, staged (new, edit), deleted, removed from
    /// the index but still there (plain and ignored), untracked (top level and in a new
    /// folder), ignored files and folders, a new folder of ignored files only, and an untracked
    /// nested repository.
    #[test]
    fn changed_paths_from_the_shared_scan_equal_their_own_status_pass() {
        let (dir, repo) = repo_with_a_commit();
        every_kind_of_entry(&repo, dir.path());

        let scan = WorktreeScan::new(&repo).unwrap();
        for include_untracked in [false, true] {
            let expected = changed_paths_oracle(&repo, include_untracked);
            assert!(expected.contains(&"kept.txt".to_string()), "{expected:?}");
            assert_eq!(
                scan.changed_paths(include_untracked),
                expected,
                "include_untracked: {include_untracked}"
            );
        }
    }

    /// Stash all takes its selection from the scan it already made (#1243): the same as
    /// `collect_paths`' own status pass, for every change and for a part of them, with and
    /// without untracked files. A skip-worktree file (missing, as outside a sparse checkout)
    /// is among them.
    #[test]
    fn a_selection_from_the_shared_scan_equals_its_own_status_pass() {
        let (dir, repo) = repo_with_a_commit();
        let root = dir.path();
        write(root, "sparse.txt", "s\n");
        commit_everything(&repo, &["sparse.txt"]);
        let mut index = repo.index().unwrap();
        crate::index_marks::mark_skip_worktree(&mut index, &[b"sparse.txt".to_vec()]).unwrap();
        index.write().unwrap();
        std::fs::remove_file(root.join("sparse.txt")).unwrap();
        every_kind_of_entry(&repo, root);

        let scan = WorktreeScan::new(&repo).unwrap();
        for include_untracked in [false, true] {
            let every = scan.changed_paths(include_untracked);
            assert!(every.contains(&"kept.txt".to_string()), "{every:?}");
            let some: Vec<String> = every.iter().step_by(2).cloned().collect();
            for paths in [
                every.clone(),
                some,
                vec!["x.log".to_string()],
                vec!["u.txt".to_string()],
            ] {
                assert_eq!(
                    scan.selection(&paths, include_untracked),
                    collect_paths(&repo, &paths, include_untracked).unwrap(),
                    "include_untracked: {include_untracked}, {paths:?}"
                );
            }
        }
    }

    /// `repo_with_a_commit` with `core.ignorecase` on (names fold on every OS then), whose index
    /// also has `pair`, entries written while the setting was off (#1243).
    fn folding_repo(pair: &[&str]) -> (tempfile::TempDir, Repository) {
        let (dir, repo) = repo_with_a_commit();
        // Off while the pair is written (`git init` turns it on on Windows and macOS), so the
        // index takes both names; an open repository keeps its index's case mode.
        repo.config()
            .unwrap()
            .set_bool("core.ignorecase", false)
            .unwrap();
        drop(repo);
        let repo = Repository::open(dir.path()).unwrap();
        let id = repo.blob(b"x\n").unwrap();
        let mut index = repo.index().unwrap();
        for path in pair {
            index
                .add(&crate::undo::index_entry(path, id, 0o100644))
                .unwrap();
        }
        index.write().unwrap();
        repo.config()
            .unwrap()
            .set_bool("core.ignorecase", true)
            .unwrap();
        drop(repo);
        let repo = Repository::open(dir.path()).unwrap();
        (dir, repo)
    }

    /// Where names fold, Stash all with untracked files stays on libgit2's stash for two index
    /// entries that fold together, two changes that do, or a change and another change's
    /// folder (#1243); anything else takes the path-limited stash.
    #[test]
    fn names_fold_together_finds_index_pairs_changes_and_folders() {
        let owned = |paths: &[&str]| {
            paths
                .iter()
                .map(|path| path.to_string())
                .collect::<Vec<_>>()
        };
        let (_dir, repo) = folding_repo(&["A", "a"]);
        let index = repo.index().unwrap();
        assert_eq!(index.len(), 4, "the index keeps both names");
        assert!(names_fold_together(&repo, &index, &[]).unwrap());

        let (_dir, repo) = folding_repo(&["b"]);
        let index = repo.index().unwrap();
        for (changed, expected) in [
            (owned(&[]), false),
            (owned(&["a.txt", "b"]), false),
            (owned(&["D", "e/x"]), false),
            (owned(&["C", "c"]), true),
            (owned(&["D", "d/x"]), true),
            (owned(&["e/D", "e/d/f/x"]), true),
        ] {
            assert_eq!(
                names_fold_together(&repo, &index, &changed).unwrap(),
                expected,
                "{changed:?}"
            );
        }
    }

    /// Where names don't fold (Linux without `core.ignorecase`), nothing counts as folding.
    #[cfg(target_os = "linux")]
    #[test]
    fn names_fold_together_needs_names_that_fold() {
        let (_dir, repo) = folding_repo(&["A", "a"]);
        repo.config()
            .unwrap()
            .set_bool("core.ignorecase", false)
            .unwrap();
        let index = repo.index().unwrap();
        let changed = vec!["D".to_string(), "d/x".to_string()];
        assert!(!names_fold_together(&repo, &index, &changed).unwrap());
    }

    /// Stash all reads the worktree's status once, with untracked files (Browsitory's own stash,
    /// #1243) or without them (libgit2's route; not counting libgit2's own passes inside
    /// `stash_save2`).
    #[test]
    fn a_whole_stash_runs_one_status_pass() {
        for include_untracked in [false, true] {
            let (dir, mut repo) = repo_with_a_commit();
            write(dir.path(), "a.txt", "edited\n");
            write(dir.path(), "u.txt", "untracked\n");
            let before = status_passes();

            save_stash(
                &mut repo,
                &StashOptions {
                    include_untracked,
                    ..StashOptions::default()
                },
            )
            .unwrap();

            assert_eq!(
                status_passes() - before,
                1,
                "include_untracked: {include_untracked}"
            );
            assert_eq!(
                std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
                "a\n"
            );
            assert_eq!(
                dir.path().join("u.txt").exists(),
                !include_untracked,
                "include_untracked: {include_untracked}"
            );
        }
    }

    /// With `core.symlinks` off, only a changed link kept as a file sends Stash all through the
    /// path-limited stash (#802); a changed regular file still takes libgit2's route (without
    /// untracked files: with them, every Stash all takes Browsitory's own stash, #1243).
    #[test]
    fn without_symlinks_a_whole_stash_of_a_regular_file_takes_libgit2s_route() {
        let (dir, mut repo) = repo_with_a_commit();
        repo.config()
            .unwrap()
            .set_bool("core.symlinks", false)
            .unwrap();
        write(dir.path(), "a.txt", "edited\n");
        let before = status_passes();

        save_stash(
            &mut repo,
            &StashOptions {
                include_untracked: false,
                ..StashOptions::default()
            },
        )
        .unwrap();

        assert_eq!(status_passes() - before, 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "a\n"
        );
    }

    /// The routed stash (an ignored file in an untracked folder, kept by the path-limited
    /// route) reads the worktree's status once in all: the scan it routes by also gives its
    /// selection (#1243). Asked for by its paths, the same stash reads status itself.
    #[test]
    fn a_routed_whole_stash_scans_once_before_routing() {
        let (dir, mut repo) = repo_with_a_commit();
        write(dir.path(), "a.txt", "edited\n");
        write(dir.path(), "new/u.txt", "untracked\n");
        write(dir.path(), "new/keep.log", "ignored\n");
        let before = status_passes();
        save_stash(&mut repo, &StashOptions::default()).unwrap();
        let whole = status_passes() - before;

        // The same stash asked for by its paths goes straight to the path-limited route.
        let (dir, mut repo) = repo_with_a_commit();
        write(dir.path(), "a.txt", "edited\n");
        write(dir.path(), "new/u.txt", "untracked\n");
        write(dir.path(), "new/keep.log", "ignored\n");
        let before = status_passes();
        save_stash(
            &mut repo,
            &StashOptions {
                paths: vec!["a.txt".into(), "new/u.txt".into()],
                ..StashOptions::default()
            },
        )
        .unwrap();
        let picked = status_passes() - before;

        assert!(dir.path().join("new/keep.log").exists());
        assert_eq!(whole, 1);
        assert!(picked > whole, "{picked}");
    }

    /// Only libgit2's checkout conflict ("1 conflict prevents checkout") is a file in the way;
    /// a conflict code from another class, or another checkout error, is not (#416).
    #[test]
    fn only_a_checkout_conflict_is_a_file_in_the_way() {
        use ErrorClass::{Checkout, Index, Os};
        use ErrorCode::{Conflict, GenericError};
        let in_the_way = |code, class| is_checkout_conflict(&git2::Error::new(code, class, "x"));
        assert!(in_the_way(Conflict, Checkout));
        assert!(!in_the_way(Conflict, Index));
        assert!(!in_the_way(GenericError, Checkout));
        assert!(!in_the_way(GenericError, Os));
    }

    #[test]
    fn the_branch_comes_from_gits_stash_message() {
        assert_eq!(
            stash_branch("WIP on main: abc1234 Add").as_deref(),
            Some("main")
        );
        assert_eq!(
            stash_branch("On feat/x: my: note").as_deref(),
            Some("feat/x")
        );
        assert_eq!(
            stash_branch("WIP on (no branch): abc1234 Add").as_deref(),
            Some("(no branch)")
        );
        assert_eq!(stash_branch("autostash"), None);
        assert_eq!(stash_branch("On : x"), None);
        assert_eq!(stash_branch("On main"), None);
    }

    #[test]
    fn ntfs_fold_meets_letter_case_only() {
        // #389, as NTFS showed on CI: `Café`/`CAFÉ` are one file name, `Straße`/`STRASSE` and
        // NFC/NFD spellings are two.
        let same = |a: &str, b: &str| ntfs_fold(a.as_bytes()) == ntfs_fold(b.as_bytes());
        assert!(same("README", "readme"));
        assert!(same("Caf\u{e9}", "CAF\u{c9}"));
        assert!(!same("Stra\u{df}e", "STRASSE"));
        assert!(!same("Stra\u{df}e", "Strasse"));
        assert!(!same("Caf\u{e9}", "Cafe\u{301}"));
        assert!(!same("a", "b"));
        assert_eq!(
            ntfs_fold("Stra\u{df}e".as_bytes()),
            "STRA\u{df}E".as_bytes()
        );
        // Not UTF-8: ASCII letters only.
        assert_eq!(ntfs_fold(b"ab\xff"), b"AB\xff");
    }

    #[test]
    fn a_rename_that_only_changes_unicode_normalization_is_not_called_case_only() {
        // #404: `Café` composed (U+00E9) and decomposed (`e` + U+0301) look identical, so "only
        // in case" confused. Both directions, and inside a folder.
        for (path, other) in [
            ("Cafe\u{301}", "Caf\u{e9}"),
            ("Caf\u{e9}", "Cafe\u{301}"),
            ("Cafe\u{301}/f", "Caf\u{e9}/f"),
        ] {
            let error = rename_refusal(path.into(), other.into());
            assert!(
                matches!(
                    &error,
                    StashError::NormalizationOnlyRename { path: p, other: o } if p == path && o == other
                ),
                "{path:?}: {error:?}"
            );
            assert_eq!(
                error.to_string(),
                format!(
                    "Can't stash '{path}': it differs from '{other}' only in how its accented letters are encoded, which this drive takes for one name. Commit the rename first, or undo it."
                )
            );
        }
    }

    #[test]
    fn a_rename_that_changes_case_stays_case_only() {
        // #404: a case change, also one combined with a normalization change, `ß` → `ss`, and
        // a name that wasn't UTF-8 (read lossily, `U+FFFD`) keep the case-only message.
        for (path, other) in [
            ("readme.MD", "README.md"),
            ("CAF\u{c9}", "Caf\u{e9}"),
            ("CAFE\u{301}", "Caf\u{e9}"),
            ("Strasse", "Stra\u{df}e"),
            ("\u{fffd}a", "\u{fffd}A"),
        ] {
            let error = rename_refusal(path.into(), other.into());
            assert!(
                matches!(
                    &error,
                    StashError::CaseOnlyRename { path: p, other: o } if p == path && o == other
                ),
                "{path:?}: {error:?}"
            );
        }
    }

    #[test]
    fn stash_fold_follows_the_drive() {
        let same = |a: &str, b: &str| stash_fold(a.as_bytes()) == stash_fold(b.as_bytes());
        assert!(same("Dir/Old", "dir/old"));
        assert!(!same("Old", "new"));
        assert_eq!(same("Stra\u{df}e", "Strasse"), cfg!(target_os = "macos"));
        assert_eq!(same("Caf\u{e9}", "Cafe\u{301}"), cfg!(target_os = "macos"));
        assert_eq!(
            same("Caf\u{e9}", "CAF\u{c9}"),
            cfg!(any(target_os = "macos", windows))
        );
    }
}
