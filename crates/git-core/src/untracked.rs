//! Untracked folders (#845). The status scan doesn't recurse into a wholly untracked folder:
//! libgit2 reports it as one `dir/` entry, as `git status` does by default. A folder with at most
//! [`crate::status::UNTRACKED_FOLDER_THRESHOLD`] files is then listed file by file from a walk
//! that stops one file past the threshold, so a forgotten `node_modules` costs a few hundred
//! file checks, not a listing of every file in it.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

use crate::status::UNTRACKED_FOLDER_THRESHOLD;

/// What a walk of an untracked folder found.
pub(crate) enum Folder {
    /// Its files as `git status --untracked-files=all` lists them (sorted), a nested repository
    /// as one `sub/` entry.
    Files(Vec<Found>),
    /// More files than the walk's limit.
    Large,
}

/// A file (or nested repository) a walk found.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    /// The path to list (see `raw_path::display`).
    pub path: String,
    /// Its path relative to the work tree, as the file system names it.
    pub relative: PathBuf,
    /// The name isn't UTF-8: `path` only shows it (#1354).
    pub non_utf8: bool,
}

impl Found {
    fn new(relative: OsString) -> Self {
        let (path, non_utf8) = crate::raw_path::os_display(&relative);
        Self {
            path,
            relative: PathBuf::from(relative),
            non_utf8,
        }
    }
}

/// Walks the untracked folder `folder` (`dir/`, relative to `workdir`): its non-ignored files,
/// and each nested repository as one `sub/` entry. With `limit`, stops at the first file past it.
/// Names that aren't UTF-8 are walked and listed too (#1354), so nothing in the folder is left
/// unseen.
pub(crate) fn walk(
    repo: &git2::Repository,
    workdir: &Path,
    folder: &str,
    limit: Option<usize>,
) -> Folder {
    let ignored = |path: &OsStr| repo.status_should_ignore(Path::new(path)).unwrap_or(false);
    let mut files = Vec::new();
    // Each folder with its trailing `/`: paths are joined by hand, with `/` on every system, as
    // git names them.
    let mut stack = vec![OsString::from(folder)];
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(workdir.join(&dir)) else {
            continue;
        };
        for entry in read.flatten() {
            let name = entry.file_name();
            if name == ".git" {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let mut path = dir.clone();
            path.push(&name);
            if kind.is_dir() {
                let repository = workdir.join(&path).join(".git").exists();
                path.push("/");
                if ignored(&path) {
                    continue;
                }
                if repository {
                    files.push(Found::new(path));
                } else {
                    stack.push(path);
                }
            } else if !ignored(&path) {
                files.push(Found::new(path));
            }
            if limit.is_some_and(|limit| files.len() > limit) {
                return Folder::Large;
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Folder::Files(files)
}

/// Whether the folder `path` (relative to `workdir`) is a nested repository.
pub(crate) fn is_repository(workdir: &Path, path: &str) -> bool {
    workdir.join(path).join(".git").exists()
}

/// The untracked folders of a scan, sorted out: small ones replaced by their files, large ones
/// kept as one entry.
#[derive(Default)]
pub(crate) struct Expansion {
    /// Folder entries (`dir/`) listed file by file instead.
    pub small: HashSet<String>,
    /// Folder entries kept as one entry.
    pub large: HashSet<String>,
    /// The files of the small folders.
    pub files: Vec<Found>,
}

/// Sorts out the untracked folder entries of `statuses` (see [`Expansion`]).
pub(crate) fn expand(repo: &git2::Repository, statuses: &git2::Statuses<'_>) -> Expansion {
    let mut expansion = Expansion::default();
    let Some(workdir) = repo.workdir() else {
        return expansion;
    };
    for entry in statuses.iter() {
        let Ok(path) = entry.path() else { continue };
        if entry.status() != git2::Status::WT_NEW
            || !path.ends_with('/')
            || is_repository(workdir, path)
        {
            continue;
        }
        match walk(repo, workdir, path, Some(UNTRACKED_FOLDER_THRESHOLD)) {
            Folder::Files(files) => {
                expansion.small.insert(path.to_string());
                expansion.files.extend(files);
            }
            Folder::Large => {
                expansion.large.insert(path.to_string());
            }
        }
    }
    expansion
}
