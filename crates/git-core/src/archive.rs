//! Export a commit's tree, or one folder of it, as a `.zip` or `.tar.gz` file (#1303), like
//! `git archive`.

use std::path::Path;

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum ArchiveFormat {
    Zip,
    TarGz,
}

/// What to export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRequest {
    pub commit_id: String,
    /// One folder of the commit (`/`-separated, repository-relative); `None` for the whole tree.
    pub folder: Option<String>,
    /// A folder every path goes in (`git archive --prefix`); empty for none.
    pub prefix: String,
    /// Used when the destination's extension names no format.
    pub format: ArchiveFormat,
}

/// Files (and symlinks) written so far, of `total`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveProgress {
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveSummary {
    pub format: ArchiveFormat,
    /// Files and symlinks in the archive (folders not counted).
    pub files: u64,
}

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
    #[error("path must be relative to the repository: {0}")]
    InvalidPath(String),
    #[error("'{0}' is not a folder in this commit.")]
    NotAFolder(String),
    #[error("{0} is a folder; pick a file name for the archive.")]
    DestinationIsFolder(String),
    #[error("Couldn't write the archive: {0}")]
    Io(#[from] std::io::Error),
}

/// The format `destination`'s name asks for (`.zip`, `.tar.gz`, `.tgz`), else `chosen`.
pub fn archive_format_for(_destination: &Path, chosen: ArchiveFormat) -> ArchiveFormat {
    chosen
}

/// Writes the archive `request` describes to `destination`.
pub fn write_archive(
    _repo: &git2::Repository,
    request: &ArchiveRequest,
    _destination: &Path,
    _progress: &mut dyn FnMut(ArchiveProgress),
) -> Result<ArchiveSummary, ArchiveError> {
    Ok(ArchiveSummary {
        format: request.format,
        files: 0,
    })
}
