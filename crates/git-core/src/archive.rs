//! Export a commit's tree, or one folder of it, as a `.zip` or `.tar.gz` file (#1303), like
//! `git archive`. See `docs/ARCHITECTURE.md`'s "Archive export" for what matches git and what
//! doesn't.

use std::io::{BufWriter, Seek, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use git2::{ObjectType, Oid, Repository, Tree};
use thiserror::Error;

mod attributes;

use attributes::ExportIgnore;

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
    #[error("Couldn't write the archive: {0}")]
    Zip(#[from] zip::result::ZipError),
}

/// The format `destination`'s name asks for (`.zip`, `.tar.gz`, `.tgz`), else `chosen`.
pub fn archive_format_for(destination: &Path, chosen: ArchiveFormat) -> ArchiveFormat {
    let Some(name) = destination.file_name() else {
        return chosen;
    };
    let name = name.to_string_lossy().to_ascii_lowercase();
    let named = |extension: &str| name.len() > extension.len() && name.ends_with(extension);
    if named(".zip") {
        ArchiveFormat::Zip
    } else if named(".tar.gz") || named(".tgz") {
        ArchiveFormat::TarGz
    } else {
        chosen
    }
}

const GITLINK_MODE: i32 = 0o160000;
const LINK_MODE: i32 = 0o120000;
/// How often [`write_archive`] reports progress, besides at the start and the end.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// git's default compression level, for both formats.
const LEVEL: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A folder, or a submodule (an empty folder, as `git archive` writes it).
    Folder,
    File {
        executable: bool,
    },
    Symlink,
}

/// One archive entry: its path in the archive (prefix included, no trailing `/`).
struct Item {
    path: String,
    kind: Kind,
    id: Oid,
}

/// Writes the archive `request` describes to `destination`, as `git archive` would: to a
/// temporary file next to it, renamed onto it once complete, so a failed export leaves an
/// existing file as it was. The destination is used exactly as given (no extension added); its
/// extension picks the format when it names one ([`archive_format_for`]). One blob at a time is
/// read; the archive is never held in memory.
pub fn write_archive(
    repo: &Repository,
    request: &ArchiveRequest,
    destination: &Path,
    progress: &mut dyn FnMut(ArchiveProgress),
) -> Result<ArchiveSummary, ArchiveError> {
    if destination.is_dir() {
        return Err(ArchiveError::DestinationIsFolder(
            destination.display().to_string(),
        ));
    }
    let commit = repo.find_commit(Oid::from_str(&request.commit_id)?)?;
    let time = commit.committer().when();
    let items = entries(repo, &commit.tree()?, request)?;
    let format = archive_format_for(destination, request.format);
    let total = items
        .iter()
        .filter(|item| item.kind != Kind::Folder)
        .count() as u64;

    let folder = match destination.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let temp = tempfile::Builder::new()
        .prefix(".browsitory-archive-")
        .suffix(".partial")
        .tempfile_in(folder)?;
    let mut reporter = Reporter::new(total, progress);
    let writer = BufWriter::new(temp.as_file());
    let id = commit.id();
    match format {
        ArchiveFormat::TarGz => write_tar_gz(repo, &items, id, time, writer, &mut reporter)?,
        ArchiveFormat::Zip => write_zip(repo, &items, id, time, writer, &mut reporter)?,
    }
    temp.as_file().sync_all()?;
    temp.persist(destination).map_err(|error| error.error)?;
    reporter.finish();
    Ok(ArchiveSummary {
        format,
        files: total,
    })
}

/// Reports every [`PROGRESS_EVERY`] at most, and once at the start and the end.
struct Reporter<'a> {
    done: u64,
    total: u64,
    last: Instant,
    report: &'a mut dyn FnMut(ArchiveProgress),
}

impl<'a> Reporter<'a> {
    fn new(total: u64, report: &'a mut dyn FnMut(ArchiveProgress)) -> Self {
        report(ArchiveProgress { done: 0, total });
        Self {
            done: 0,
            total,
            last: Instant::now(),
            report,
        }
    }

    fn file_written(&mut self) {
        self.done += 1;
        if self.last.elapsed() >= PROGRESS_EVERY {
            self.last = Instant::now();
            let progress = self.progress();
            (self.report)(progress);
        }
    }

    fn finish(&mut self) {
        let progress = self.progress();
        (self.report)(progress);
    }

    fn progress(&self) -> ArchiveProgress {
        ArchiveProgress {
            done: self.done,
            total: self.total,
        }
    }
}

/// The entries in `git archive`'s order: the prefix's folder, then the tree depth first, each
/// folder before its contents, leaving out what `export-ignore` matches. As in git, a folder
/// (and, for a folder export, each folder down to it) is written only once something other than
/// a folder is found below it, ignored or not: a folder holding nothing but ignored folders
/// leaves no entry, one holding only ignored files does.
fn entries(
    repo: &Repository,
    root: &Tree,
    request: &ArchiveRequest,
) -> Result<Vec<Item>, ArchiveError> {
    let prefix = match request.prefix.trim_start_matches('/') {
        "" => String::new(),
        prefix if prefix.ends_with('/') => prefix.to_string(),
        prefix => format!("{prefix}/"),
    };
    let mut walk = Walk {
        repo,
        ignore: ExportIgnore::read(repo),
        prefix,
        items: Vec::new(),
        queued: Vec::new(),
    };
    if !walk.prefix.is_empty() {
        walk.items.push(Item {
            path: walk.prefix.trim_end_matches('/').to_string(),
            kind: Kind::Folder,
            id: root.id(),
        });
    }
    walk.ignore.push(b"", attributes_of(repo, root).as_deref());
    let mut start = root.clone();
    let mut base = String::new();
    if let Some(folder) = request
        .folder
        .as_deref()
        .map(|folder| folder.trim_matches('/'))
    {
        if !folder.is_empty() {
            if !crate::launch::is_safe_relative(folder) {
                return Err(ArchiveError::InvalidPath(folder.to_string()));
            }
            let not_a_folder = || ArchiveError::NotAFolder(folder.to_string());
            for name in folder.split('/') {
                let id = match start.get_name(name) {
                    Some(entry) if entry.kind() == Some(ObjectType::Tree) => entry.id(),
                    _ => return Err(not_a_folder()),
                };
                base = joined(&base, name);
                if walk.ignore.ignores(base.as_bytes(), true) {
                    return Ok(walk.items);
                }
                walk.queue(&base, id);
                start = repo.find_tree(id)?;
                let attributes = attributes_of(repo, &start);
                walk.ignore.push(base.as_bytes(), attributes.as_deref());
            }
        }
    }
    walk.tree(&start, &base)?;
    Ok(walk.items)
}

fn joined(base: &str, name: &str) -> String {
    if base.is_empty() {
        name.to_string()
    } else {
        format!("{base}/{name}")
    }
}

/// The `.gitattributes` blob directly in `tree`. A symlink counts as its blob (its target text),
/// as `git archive` reads attributes from the index it builds from the tree.
fn attributes_of(repo: &Repository, tree: &Tree) -> Option<Vec<u8>> {
    let entry = tree.get_name(".gitattributes")?;
    if entry.kind() != Some(ObjectType::Blob) {
        return None;
    }
    repo.find_blob(entry.id())
        .ok()
        .map(|blob| blob.content().to_vec())
}

struct Walk<'r> {
    repo: &'r Repository,
    ignore: ExportIgnore,
    prefix: String,
    items: Vec<Item>,
    /// Folders entered but not written yet (git's `queue_directory`), outermost first.
    queued: Vec<Item>,
}

impl Walk<'_> {
    fn queue(&mut self, path: &str, id: Oid) {
        self.queued.push(Item {
            path: format!("{}{path}", self.prefix),
            kind: Kind::Folder,
            id,
        });
    }

    /// The entries below `tree` (at `base`, `""` for the top), depth first.
    fn tree(&mut self, tree: &Tree, base: &str) -> Result<(), ArchiveError> {
        for entry in tree.iter() {
            let name = String::from_utf8_lossy(entry.name_bytes());
            let path = joined(base, &name);
            let mode = entry.filemode();
            if entry.kind() == Some(ObjectType::Tree) {
                if self.ignore.ignores(path.as_bytes(), true) {
                    continue;
                }
                let queued = self.queued.len();
                self.queue(&path, entry.id());
                let subtree = self.repo.find_tree(entry.id())?;
                let attributes = attributes_of(self.repo, &subtree);
                let pushed = self.ignore.push(path.as_bytes(), attributes.as_deref());
                self.tree(&subtree, &path)?;
                self.ignore.pop(pushed);
                self.queued.truncate(queued);
                continue;
            }
            // git's `write_directory`: the folders above go out before this entry's own check.
            self.items.append(&mut self.queued);
            let submodule = mode == GITLINK_MODE;
            if self.ignore.ignores(path.as_bytes(), submodule) {
                continue;
            }
            let kind = if submodule {
                Kind::Folder
            } else if mode == LINK_MODE {
                Kind::Symlink
            } else {
                Kind::File {
                    executable: mode & 0o100 != 0,
                }
            };
            self.items.push(Item {
                path: format!("{}{path}", self.prefix),
                kind,
                id: entry.id(),
            });
        }
        Ok(())
    }
}

/// git's `write_global_extended_header`: a pax record `comment=<commit id>`, which
/// `git get-tar-commit-id` reads.
fn pax_comment(commit: Oid) -> Vec<u8> {
    let body = format!(" comment={commit}\n");
    // The record's length counts its own digits.
    let digits = (1..)
        .find(|&digits| (body.len() + digits).to_string().len() == digits)
        .unwrap_or(1);
    format!("{}{body}", body.len() + digits).into_bytes()
}

fn tar_header(kind: tar::EntryType, mode: u32, mtime: u64) -> Result<tar::Header, ArchiveError> {
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_mtime(mtime);
    header.set_uid(0);
    header.set_gid(0);
    header.set_username("root")?;
    header.set_groupname("root")?;
    header.set_size(0);
    Ok(header)
}

/// tar as `git archive` writes it, with its default `tar.umask` (002): files 0664, executables
/// and folders 0775, symlinks 0777, owned by root, every entry at the commit's time.
fn write_tar_gz<W: Write>(
    repo: &Repository,
    items: &[Item],
    commit: Oid,
    time: git2::Time,
    writer: W,
    reporter: &mut Reporter,
) -> Result<(), ArchiveError> {
    let mtime = u64::try_from(time.seconds()).unwrap_or(0);
    let gzip = flate2::write::GzEncoder::new(writer, flate2::Compression::new(LEVEL));
    let mut tar = tar::Builder::new(gzip);
    let comment = pax_comment(commit);
    let mut header = tar_header(tar::EntryType::XGlobalHeader, 0o666, mtime)?;
    header.set_path("pax_global_header")?;
    header.set_size(comment.len() as u64);
    header.set_cksum();
    tar.append(&header, comment.as_slice())?;
    for item in items {
        match item.kind {
            Kind::Folder => {
                let mut header = tar_header(tar::EntryType::Directory, 0o775, mtime)?;
                tar.append_data(&mut header, format!("{}/", item.path), std::io::empty())?;
            }
            Kind::File { executable } => {
                let blob = repo.find_blob(item.id)?;
                let mode = if executable { 0o775 } else { 0o664 };
                let mut header = tar_header(tar::EntryType::Regular, mode, mtime)?;
                header.set_size(blob.size() as u64);
                tar.append_data(&mut header, &item.path, blob.content())?;
                reporter.file_written();
            }
            Kind::Symlink => {
                let blob = repo.find_blob(item.id)?;
                let target = String::from_utf8_lossy(blob.content()).into_owned();
                let mut header = tar_header(tar::EntryType::Symlink, 0o777, mtime)?;
                tar.append_link(&mut header, &item.path, target)?;
                reporter.file_written();
            }
        }
    }
    tar.into_inner()?.finish()?.flush()?;
    Ok(())
}

/// The commit's time on its committer's clock, for a zip's DOS time (which has no zone), so the
/// archive doesn't depend on the zone of the machine writing it.
fn dos_time(time: git2::Time) -> zip::DateTime {
    let local = time.seconds() + i64::from(time.offset_minutes()) * 60;
    let days = local.div_euclid(86_400);
    let seconds = local.rem_euclid(86_400);
    // Howard Hinnant's `civil_from_days`.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (Ok(year), Ok(month), Ok(day)) =
        (u16::try_from(year), u8::try_from(month), u8::try_from(day))
    else {
        return zip::DateTime::default();
    };
    zip::DateTime::from_date_and_time(
        year,
        month,
        day,
        (seconds / 3600) as u8,
        (seconds / 60 % 60) as u8,
        (seconds % 60) as u8,
    )
    .unwrap_or_default()
}

/// zip as `git archive` writes it: deflate, Unix modes for executables and symlinks, folder
/// entries, the commit id as the archive's comment, and the commit's time as the DOS time plus
/// the UTC "UT" extra field.
fn write_zip<W: Write + Seek>(
    repo: &Repository,
    items: &[Item],
    commit: Oid,
    time: git2::Time,
    writer: W,
    reporter: &mut Reporter,
) -> Result<(), ArchiveError> {
    use zip::write::{FileOptions, FullFileOptions};

    let mut zip = zip::ZipWriter::new(writer);
    zip.set_comment(commit.to_string())?;
    // Unix modes on every platform: the zip crate defaults to DOS attributes on Windows, which
    // drop the executable bit.
    let mut base: FullFileOptions = FileOptions::default()
        .system(zip::System::Unix)
        .last_modified_time(dos_time(time))
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(i64::from(LEVEL)));
    let mut stamp = vec![1u8];
    stamp.extend_from_slice(&u32::try_from(time.seconds()).unwrap_or(0).to_le_bytes());
    base.add_extra_field(0x5455, stamp, false)?;
    for item in items {
        match item.kind {
            Kind::Folder => zip.add_directory(format!("{}/", item.path), base.clone())?,
            Kind::File { executable } => {
                let blob = repo.find_blob(item.id)?;
                let options = base
                    .clone()
                    .unix_permissions(if executable { 0o755 } else { 0o644 })
                    .large_file(blob.size() as u64 >= u64::from(u32::MAX));
                zip.start_file(item.path.as_str(), options)?;
                zip.write_all(blob.content())?;
                reporter.file_written();
            }
            Kind::Symlink => {
                let blob = repo.find_blob(item.id)?;
                let target = String::from_utf8_lossy(blob.content()).into_owned();
                let options = base.clone().unix_permissions(0o777);
                zip.add_symlink(item.path.as_str(), target, options)?;
                reporter.file_written();
            }
        }
    }
    zip.finish()?.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values from Python's `datetime` (UTC plus the offset); a DOS time keeps even
    /// seconds only, and has no year before 1980.
    #[test]
    fn dos_time_is_the_committers_wall_clock() {
        type Wall = (u16, u8, u8, u8, u8, u8);
        let cases: [(i64, i32, Wall); 14] = [
            (1_622_548_800, 0, (2021, 6, 1, 12, 0, 0)),
            (1_656_630_000, 60, (2022, 7, 1, 0, 0, 0)),
            (1_232_015_404, -120, (2009, 1, 15, 8, 30, 4)),
            (951_782_400, 0, (2000, 2, 29, 0, 0, 0)),
            (1_709_164_800, 0, (2024, 2, 29, 0, 0, 0)),
            (4_107_542_400, 0, (2100, 3, 1, 0, 0, 0)),
            (946_684_799, 0, (1999, 12, 31, 23, 59, 58)),
            (1_700_000_001, -480, (2023, 11, 14, 14, 13, 20)),
            (1_700_000_001, 90, (2023, 11, 14, 23, 43, 20)),
            (315_532_800, 0, (1980, 1, 1, 0, 0, 0)),
            (1_234_567_890, -300, (2009, 2, 13, 18, 31, 30)),
            (1_583_020_800, 330, (2020, 3, 1, 5, 30, 0)),
            (4_354_819_199, 0, (2107, 12, 31, 23, 59, 58)),
            (315_532_799, 0, (1980, 1, 1, 0, 0, 0)),
        ];
        for (seconds, offset, expected) in cases {
            let time = dos_time(git2::Time::new(seconds, offset));
            let got = (
                time.year(),
                time.month(),
                time.day(),
                time.hour(),
                time.minute(),
                time.second(),
            );
            assert_eq!(got, expected, "{seconds} {offset:+}");
        }
    }

    #[test]
    fn the_pax_comment_counts_its_own_length() {
        let sha1 = Oid::from_str("0123456789abcdef0123456789abcdef01234567").unwrap();
        let record = pax_comment(sha1);
        assert_eq!(record.len(), 52);
        assert!(record.starts_with(b"52 comment=0123"));
    }
}
