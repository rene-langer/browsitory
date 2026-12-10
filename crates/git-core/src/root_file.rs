//! The repository's own `.gitignore` and `.gitattributes` at the work tree root, which the tab
//! menu and the palette open in the editor (#624), and the one way to create one that is
//! missing. There is no general file creation: only these two names, only at the root.

use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// The files `create_root_file` may create, in menu order.
pub const ROOT_FILES: [&str; 2] = [".gitignore", ".gitattributes"];

#[derive(Debug, Error)]
pub enum RootFileError {
    #[error("Only .gitignore and .gitattributes can be created.")]
    NotAllowed,
    #[error("{0} exists but isn't a regular file.")]
    NotAFile(String),
    #[error("Couldn't create {name}: {source}")]
    Io {
        name: String,
        #[source]
        source: std::io::Error,
    },
}

/// The `ROOT_FILES` that exist at the work tree root, in `ROOT_FILES` order. A symbolic link
/// counts, as it does for "Open in editor" (`launch::prepare_editor`).
pub fn existing_root_files(workdir: &Path) -> Vec<String> {
    ROOT_FILES
        .iter()
        .filter(|name| std::fs::symlink_metadata(workdir.join(name)).is_ok())
        .map(|name| name.to_string())
        .collect()
}

/// The repository's `info/exclude` ([`crate::stage::info_exclude_path`], the main repository's
/// for a linked worktree), created empty with its folder when missing, for the editor (#1418).
/// Never follows a link there, as [`create_root_file`].
pub fn info_exclude_file(repo: &git2::Repository) -> Result<PathBuf, RootFileError> {
    const NAME: &str = ".git/info/exclude";
    let path = crate::stage::info_exclude_path(repo);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|source| RootFileError::Io {
            name: NAME.to_string(),
            source,
        })?;
    }
    create_new(&path, NAME)?;
    Ok(path)
}

/// Creates an empty `name`, one of `ROOT_FILES`, at the work tree root. Never overwrites: an
/// existing regular file is left as it is (it may have appeared since the menu was shown). Never
/// follows a symbolic link: `File::create_new` (`O_EXCL`, `CREATE_NEW`) refuses any existing
/// entry, a dangling link included, and an existing link or folder is then refused.
pub fn create_root_file(workdir: &Path, name: &str) -> Result<(), RootFileError> {
    if !ROOT_FILES.contains(&name) {
        return Err(RootFileError::NotAllowed);
    }
    create_new(&workdir.join(name), name)
}

/// Creates the empty file `path` (shown as `name`) unless a regular file is there; anything else
/// there is refused. See [`create_root_file`].
fn create_new(path: &Path, name: &str) -> Result<(), RootFileError> {
    let error = match File::create_new(path) {
        Ok(_) => return Ok(()),
        Err(error) => error,
    };
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => Ok(()),
        // Windows answers a folder there with "access denied", not "already exists".
        Ok(_) => Err(RootFileError::NotAFile(name.to_string())),
        Err(_) if error.kind() == ErrorKind::AlreadyExists => {
            Err(RootFileError::NotAFile(name.to_string()))
        }
        Err(_) => Err(RootFileError::Io {
            name: name.to_string(),
            source: error,
        }),
    }
}
