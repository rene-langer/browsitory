//! Repositories in a format libgit2 can't read (#1472): reftable refs, SHA-256 object names, a
//! repository format version above 1, or an extension it doesn't know. libgit2 refuses to open
//! them with its own text ("unsupported extension name extensions.refstorage"); `repo::open`
//! reads the repository's config again to say which format it is and what to do.

use std::fmt;
use std::path::{Path, PathBuf};

use git2::Config;

/// Why a repository's format can't be read, in the order `diagnose` names them: a format
/// version above 1 first (libgit2 reads no further), then SHA-256 (no conversion helps), then
/// reftable (`git refs migrate` converts it), then any other extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsupportedFormat {
    /// `core.repositoryformatversion` above 1.
    Version(i64),
    /// `extensions.objectFormat = sha256`.
    Sha256,
    /// `extensions.refStorage = reftable`.
    Reftable,
    /// Extensions libgit2 doesn't know (`extensions.<name>`, lower case as libgit2 reads them),
    /// sorted.
    Extensions(Vec<String>),
}

impl fmt::Display for UnsupportedFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Version(version) => write!(
                formatter,
                "This repository has format version {version}, which Browsitory can't read: it \
                 reads versions 0 and 1 only."
            ),
            Self::Sha256 => formatter.write_str(
                "This repository uses SHA-256 object names, which Browsitory can't read: it reads \
                 SHA-1 repositories only. Use git on the command line for this repository.",
            ),
            Self::Reftable => formatter.write_str(
                "This repository stores its branches and tags in the reftable format, which \
                 Browsitory can't read yet. Convert it to the files format with git refs migrate \
                 --ref-format=files (Git 2.46 or newer; it can't convert a repository that has \
                 linked worktrees), then open it again.",
            ),
            Self::Extensions(names) => {
                let noun = if names.len() == 1 {
                    "extension"
                } else {
                    "extensions"
                };
                write!(
                    formatter,
                    "This repository uses the Git {noun} {}, which Browsitory can't read. Use git \
                     on the command line for this repository.",
                    listed(names)
                )
            }
        }
    }
}

/// "a", "a and b", "a, b and c".
fn listed(names: &[String]) -> String {
    match names.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// The unsupported format of the repository at (or above) `path`, if its config names one; `None`
/// when it can't be found or read, or names none.
pub(crate) fn diagnose(path: &Path) -> Option<UnsupportedFormat> {
    let git_dir = git2::Repository::discover_path(path, std::iter::empty::<&Path>()).ok()?;
    let config = Config::open(&common_dir(&git_dir).join("config")).ok()?;
    let version = config.get_i64("core.repositoryformatversion").unwrap_or(0);
    if version > 1 {
        return Some(UnsupportedFormat::Version(version));
    }
    // As in git and libgit2, extensions count only from version 1.
    if version < 1 {
        return None;
    }
    let known = known_extensions();
    let (mut sha256, mut reftable, mut unknown) = (false, false, Vec::new());
    let mut entries = config.entries(Some("^extensions\\.")).ok()?;
    while let Some(Ok(entry)) = entries.next() {
        let (Ok(name), value) = (entry.name(), entry.value().unwrap_or_default()) else {
            continue;
        };
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "extensions.objectformat" if value.eq_ignore_ascii_case("sha1") => {}
            "extensions.objectformat" if value.eq_ignore_ascii_case("sha256") => sha256 = true,
            "extensions.refstorage" if value.eq_ignore_ascii_case("reftable") => reftable = true,
            "extensions.objectformat" => unknown.push(name),
            _ if known
                .iter()
                .any(|known| name == format!("extensions.{known}")) => {}
            _ => unknown.push(name),
        }
    }
    unknown.sort();
    unknown.dedup();
    if sha256 {
        Some(UnsupportedFormat::Sha256)
    } else if reftable {
        Some(UnsupportedFormat::Reftable)
    } else if unknown.is_empty() {
        None
    } else {
        Some(UnsupportedFormat::Extensions(unknown))
    }
}

/// The extensions libgit2 opens a repository with: its own and the ones `configure_libgit2`
/// adds, lower case.
fn known_extensions() -> Vec<String> {
    // SAFETY: reads the list libgit2 keeps for the process, which only `configure_libgit2`
    // changes, at startup.
    unsafe { git2::opts::get_extensions() }
        .map(|names| {
            names
                .iter()
                .filter_map(|name| name.ok().flatten())
                .filter(|name| !name.starts_with('!'))
                .map(str::to_ascii_lowercase)
                .collect()
        })
        .unwrap_or_default()
}

/// The folder holding the config of the repository whose git folder is `git_dir`: the main
/// repository's for a linked worktree (`commondir`), else `git_dir` itself.
fn common_dir(git_dir: &Path) -> PathBuf {
    match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(text) => git_dir.join(text.trim_end_matches(['\r', '\n'])),
        Err(_) => git_dir.to_path_buf(),
    }
}
