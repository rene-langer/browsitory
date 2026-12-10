use thiserror::Error;

#[derive(Debug, Error)]
pub enum StatusError {
    #[error("failed to read repository status: {0}")]
    Read(#[from] git2::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum StatusKind {
    New,
    Modified,
    Deleted,
    Renamed,
    TypeChange,
    Conflicted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// For a rename, the new path.
    pub path: String,
    /// The path before a staged rename; `None` for every other entry.
    pub old_path: Option<String>,
    pub staged: bool,
    pub kind: StatusKind,
    /// An untracked folder with more than [`UNTRACKED_FOLDER_THRESHOLD`] files, listed as one
    /// entry (`path` ends in `/`) instead of file by file (#845); see [`untracked_folder_files`].
    pub untracked_folder: bool,
    /// The external filter driver (git-crypt, Git LFS) whose files Browsitory can't compare or
    /// stage (#1087): on an unstaged entry that reads the work-tree file (not a deletion, not a
    /// symbolic link) whose `filter` attribute names a configured driver.
    pub external_filter: Option<String>,
    /// The `working-tree-encoding` (other than UTF-8) that git converts the file with and
    /// Browsitory can't (#1156): on the same entries as `external_filter`.
    pub working_tree_encoding: Option<String>,
    /// An unstaged entry of a file added with `git add -N` (intent to add, #1173): tracked,
    /// as git's ` A`, not untracked.
    pub intent_to_add: bool,
    /// The custom merge driver (`merge.<name>.driver`) Browsitory doesn't run (#1165): on a
    /// conflicted entry whose `merge` attribute (or `merge.default`) names a configured one.
    pub merge_driver: Option<String>,
    /// A conflicted entry whose work-tree file git's rerere resolved with a resolution recorded
    /// earlier (#1404, `rerere::annotate`): the file has no conflict markers left, and marking
    /// it resolved keeps that resolution.
    pub reused_resolution: bool,
    /// git's rerere lists the file in its session (`MERGE_RR`, what `git rerere status` lists,
    /// #1420): it recorded the conflict and records the resolution at the next commit.
    pub recording_resolution: bool,
    /// The path (or a rename's old path) isn't valid UTF-8 (#1354): `path` is only a name to
    /// show, git's quoting of the bytes (`caf\351.txt`), and no command can act on it.
    pub non_utf8_path: bool,
    /// The stage-0 index entry's mode when it is a regular file (#1399): `Some(true)` for
    /// 100755, `Some(false)` for 100644; `None` without one (untracked, deleted from the index,
    /// conflicted) or for a symbolic link or submodule.
    pub index_executable: Option<bool>,
}

/// An untracked folder with more files than this is listed as one entry (#845).
pub const UNTRACKED_FOLDER_THRESHOLD: usize = 500;

/// The files of the untracked folder `folder` (`dir/`), as unstaged new entries (#845).
/// Refuses a path that isn't a folder of the work tree (`dir/`, relative, no `..`, not through a
/// symbolic link) or is a nested repository.
pub fn untracked_folder_files(
    repo: &git2::Repository,
    folder: &str,
) -> Result<Vec<StatusEntry>, StatusError> {
    let workdir = repo
        .workdir()
        .ok_or_else(|| git2::Error::from_str("the repository has no work tree"))?;
    let relative = std::path::Path::new(folder);
    let plain = relative
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    let is_folder = workdir
        .join(relative)
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_dir());
    if !folder.ends_with('/')
        || !plain
        || !is_folder
        || crate::worktree_guard::has_symlinked_ancestor(workdir, folder.trim_end_matches('/'))
        || crate::untracked::is_repository(workdir, folder)
    {
        return Err(
            git2::Error::from_str(&format!("'{folder}' is not an untracked folder")).into(),
        );
    }
    let crate::untracked::Folder::Files(files) =
        crate::untracked::walk(repo, workdir, folder, None)
    else {
        unreachable!("a walk without a limit lists every file")
    };
    let mut entries = files.into_iter().map(found_file).collect();
    crate::external_filter::annotate(repo, &mut entries);
    Ok(entries)
}

/// The entry of a file an untracked folder's walk found.
fn found_file(found: crate::untracked::Found) -> StatusEntry {
    StatusEntry {
        non_utf8_path: found.non_utf8,
        ..new_file(found.path)
    }
}

/// An unstaged new file (or nested repository) entry.
fn new_file(path: String) -> StatusEntry {
    StatusEntry {
        path,
        old_path: None,
        staged: false,
        kind: StatusKind::New,
        untracked_folder: false,
        external_filter: None,
        working_tree_encoding: None,
        intent_to_add: false,
        merge_driver: None,
        reused_resolution: false,
        recording_resolution: false,
        non_utf8_path: false,
        index_executable: None,
    }
}

/// The options `status` reads with; `change_stamp` reads the same entries (#650).
///
/// Explicit options, because libgit2's defaults both do too much and too little: they scan
/// ignored files (whose flags then resolve to `None`/`None` and get dropped by `status`) and
/// they leave rename detection off. Renames are detected between HEAD and the index only, like
/// `git status`: a file moved but not staged is "deleted" + "new", so per-file stage and discard
/// keep acting on one path (#137). Untracked files are listed unless `status.showUntrackedFiles`
/// says not to ([`shows_untracked_files`], #1357).
pub(crate) fn status_options(repo: &git2::Repository) -> git2::StatusOptions {
    options_listing_untracked(shows_untracked_files(repo))
}

fn options_listing_untracked(untracked: bool) -> git2::StatusOptions {
    let mut options = git2::StatusOptions::new();
    options
        .include_untracked(untracked)
        // A wholly untracked folder is one `dir/` entry; `untracked::expand` lists the small
        // ones file by file (#845).
        .recurse_untracked_dirs(false)
        .include_ignored(false)
        .renames_head_to_index(true)
        .renames_index_to_workdir(false);
    options
}

/// The setting `git status` reads for which untracked files to list; libgit2 never reads it.
const SHOW_UNTRACKED_FILES: &str = "status.showUntrackedFiles";

/// Whether the status lists untracked files: not when `status.showUntrackedFiles` is `no` or
/// false, as git reads it (`off`, `0`, any case; #1357). `normal`, true (`yes`, `1`, written
/// without a value) and `all` list them; so do an unset setting and a value git rejects, which
/// shows more rather than hide files. `all` changes nothing else: small untracked folders are
/// listed file by file anyway, and one over [`UNTRACKED_FOLDER_THRESHOLD`] stays one entry.
pub(crate) fn shows_untracked_files(repo: &git2::Repository) -> bool {
    let Ok(config) =
        crate::remote_url_includes::config(repo).and_then(|mut config| config.snapshot())
    else {
        return true;
    };
    !matches!(config.get_bool(SHOW_UNTRACKED_FILES), Ok(false))
}

/// The status of `repo`, read only: the index's stat data stays as it is (the internal reads of
/// write commands use it), and files under an external filter driver are neither marked nor
/// left out. The app's own status reads use [`status_refreshing_index`].
pub fn status(repo: &git2::Repository) -> Result<Vec<StatusEntry>, StatusError> {
    read(repo, &mut status_options(repo))
}

/// [`status`] with untracked files listed whatever `status.showUntrackedFiles` says: for checks
/// that would otherwise delete files the user doesn't see (Remove worktree, #1357).
pub(crate) fn status_with_untracked(
    repo: &git2::Repository,
) -> Result<Vec<StatusEntry>, StatusError> {
    read(repo, &mut options_listing_untracked(true))
}

fn read(
    repo: &git2::Repository,
    options: &mut git2::StatusOptions,
) -> Result<Vec<StatusEntry>, StatusError> {
    let statuses = repo.statuses(Some(options))?;
    let expansion = crate::untracked::expand(repo, &statuses);
    Ok(entries(&statuses, &expansion, &repo.index()?))
}

/// The entries of a scan made with [`status_options`] against `index`. A skip-worktree file
/// that is missing (every file outside a sparse checkout's cone) isn't listed as deleted, as
/// git doesn't list it (#1146); an intent-to-add entry is an unstaged new file, as with git
/// (#1164).
pub(crate) fn entries(
    statuses: &git2::Statuses<'_>,
    expansion: &crate::untracked::Expansion,
    index: &git2::Index,
) -> Vec<StatusEntry> {
    let mut entries = Vec::new();

    for entry in statuses.iter() {
        // `entry.path()` is a rename's *old* path; each side's delta names its own paths.
        let raw = entry.path_bytes();
        let (path, non_utf8) = crate::raw_path::display(raw);
        let flags = entry.status();
        // Only UTF-8 folders are walked (`untracked::expand`).
        if !non_utf8 && expansion.small.contains(&path) {
            continue;
        }
        if !non_utf8 && expansion.large.contains(&path) {
            entries.push(StatusEntry {
                untracked_folder: true,
                ..new_file(path)
            });
            continue;
        }

        if flags.is_conflicted() {
            entries.push(StatusEntry {
                kind: StatusKind::Conflicted,
                non_utf8_path: non_utf8,
                ..new_file(path)
            });
            continue;
        }

        if flags.is_index_new() && marks(index, raw) & crate::index_marks::INTENT_TO_ADD != 0 {
            // `git add -N`: not staged, one unstaged new file (deleted when it is gone).
            let kind = if flags.is_wt_deleted() {
                StatusKind::Deleted
            } else {
                StatusKind::New
            };
            entries.push(StatusEntry {
                kind,
                intent_to_add: true,
                non_utf8_path: non_utf8,
                ..new_file(path)
            });
            continue;
        }

        if let Some(kind) = staged_kind(flags) {
            let delta = entry.head_to_index();
            let sides = delta_paths(delta.as_ref(), raw);
            let renamed = kind == StatusKind::Renamed;
            entries.push(StatusEntry {
                old_path: if renamed { sides.old } else { None },
                staged: true,
                kind,
                non_utf8_path: sides.new_non_utf8 || (renamed && sides.old_non_utf8),
                index_executable: index_executable(index, &sides.new_bytes),
                ..new_file(sides.new)
            });
        }
        if let Some(kind) = unstaged_kind(flags) {
            let delta = entry.index_to_workdir();
            let sides = delta_paths(delta.as_ref(), raw);
            if kind == StatusKind::Deleted
                && marks(index, &sides.new_bytes) & crate::index_marks::SKIP_WORKTREE != 0
            {
                continue;
            }
            entries.push(StatusEntry {
                kind,
                non_utf8_path: sides.new_non_utf8,
                index_executable: index_executable(index, &sides.new_bytes),
                ..new_file(sides.new)
            });
        }
    }

    if !expansion.files.is_empty() {
        entries.extend(expansion.files.iter().cloned().map(found_file));
        // Stable: a path's staged entry stays before its unstaged one.
        entries.sort_by(|a, b| a.path.cmp(&b.path));
    }
    entries
}

/// [`status`], with the index's stat data refreshed on the way (#841; see `index_refresh`) and
/// files under an external filter driver marked or, when only the filter explains the
/// difference, left out (#1087; see `external_filter::annotate`). What the app lists.
pub fn status_refreshing_index(repo: &git2::Repository) -> Result<Vec<StatusEntry>, StatusError> {
    let (statuses, index) = crate::index_refresh::scan(repo)?;
    let expansion = crate::untracked::expand(repo, &statuses);
    let mut entries = entries(&statuses, &expansion, &index);
    crate::external_filter::annotate(repo, &mut entries);
    crate::merge_driver::annotate(repo, &mut entries);
    crate::rerere::annotate(repo, &mut entries);
    Ok(entries)
}

/// Whether the stage-0 index entry at the raw path `bytes` is executable (#1399); `None` when
/// there is none or it isn't a regular file.
fn index_executable(index: &git2::Index, bytes: &[u8]) -> Option<bool> {
    match index.get_path(&crate::raw_path::to_path(bytes), 0)?.mode {
        0o100755 => Some(true),
        0o100644 => Some(false),
        _ => None,
    }
}

/// The extended flags of the stage-0 index entry at the raw path `bytes`, 0 when there is none.
fn marks(index: &git2::Index, bytes: &[u8]) -> u16 {
    index
        .get_path(&crate::raw_path::to_path(bytes), 0)
        .map_or(0, |entry| entry.flags_extended)
}

/// A delta's two paths as listed (`raw_path::display`).
struct DeltaPaths {
    new: String,
    new_bytes: Vec<u8>,
    new_non_utf8: bool,
    /// The old path when it differs from the new one.
    old: Option<String>,
    old_non_utf8: bool,
}

/// The delta's new path (falling back to `fallback`) and its old path when it differs.
fn delta_paths(delta: Option<&git2::DiffDelta<'_>>, fallback: &[u8]) -> DeltaPaths {
    let new_bytes = delta
        .and_then(|delta| delta.new_file().path_bytes())
        .unwrap_or(fallback)
        .to_vec();
    let old_bytes = delta
        .and_then(|delta| delta.old_file().path_bytes())
        .filter(|old| *old != new_bytes.as_slice());
    let (new, new_non_utf8) = crate::raw_path::display(&new_bytes);
    let (old, old_non_utf8) = match old_bytes.map(crate::raw_path::display) {
        Some((old, non_utf8)) => (Some(old), non_utf8),
        None => (None, false),
    };
    DeltaPaths {
        new,
        new_bytes,
        new_non_utf8,
        old,
        old_non_utf8,
    }
}

/// A rename with edits carries both the renamed and the modified flag; it is a rename.
fn staged_kind(flags: git2::Status) -> Option<StatusKind> {
    if flags.is_index_renamed() {
        Some(StatusKind::Renamed)
    } else if flags.is_index_new() {
        Some(StatusKind::New)
    } else if flags.is_index_modified() {
        Some(StatusKind::Modified)
    } else if flags.is_index_deleted() {
        Some(StatusKind::Deleted)
    } else if flags.is_index_typechange() {
        Some(StatusKind::TypeChange)
    } else {
        None
    }
}

fn unstaged_kind(flags: git2::Status) -> Option<StatusKind> {
    if flags.is_wt_new() {
        Some(StatusKind::New)
    } else if flags.is_wt_modified() {
        Some(StatusKind::Modified)
    } else if flags.is_wt_deleted() {
        Some(StatusKind::Deleted)
    } else if flags.is_wt_renamed() {
        Some(StatusKind::Renamed)
    } else if flags.is_wt_typechange() {
        Some(StatusKind::TypeChange)
    } else {
        None
    }
}
