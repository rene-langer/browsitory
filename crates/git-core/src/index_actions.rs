//! Index changes that keep the work tree's files: stop tracking (`git rm --cached`, #1394) and
//! the executable mark (`git update-index --chmod`, #1399).

use crate::stage::StageError;

/// Where "Also ignore it" writes its patterns (#1394).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoreFile {
    /// The work tree root's `.gitignore`, shared with everyone.
    Shared,
    /// `$GIT_COMMON_DIR/info/exclude`: this computer only.
    Local,
}

/// Removes `paths` (files, or folders with everything tracked below them) from the index and
/// keeps them on disk, like `git rm --cached -r`, then appends `ignore`'s patterns to its file.
pub fn stop_tracking(
    repo: &git2::Repository,
    paths: &[String],
    ignore: Option<(IgnoreFile, &[String])>,
) -> Result<(), StageError> {
    let _ = (repo, paths, ignore);
    unimplemented!()
}

/// Sets the index entries of `paths` to 100755 (`executable`) or 100644, like
/// `git update-index --chmod=(+|-)x`.
pub fn set_executable(
    repo: &git2::Repository,
    paths: &[String],
    executable: bool,
) -> Result<(), StageError> {
    let _ = (repo, paths, executable);
    unimplemented!()
}
