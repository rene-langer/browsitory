//! git's rerere, "reuse recorded resolution" (#1404), ported from git 2.56's `rerere.c` so the
//! git CLI and Browsitory share one cache: a resolution recorded by either is replayed by both.
//!
//! - **On** with `rerere.enabled`, or, without the setting, when the `rr-cache` folder exists
//!   (in the repository's common git folder, so every worktree shares it). `rerere.enabled=true`
//!   creates the folder.
//! - **After an operation stops with conflicts** ([`run`]: a merge, cherry-pick, revert, rebase
//!   step or stash apply, as git runs it there): each conflicted text file (both sides a regular
//!   file) whose conflict a recorded resolution resolves cleanly gets that resolution in the
//!   work tree, staged too with `rerere.autoUpdate`; every other one has its conflict recorded
//!   as a `preimage` and is listed in the worktree's `MERGE_RR`. The operation still stops, as
//!   git's does, and its list of conflicted files is the one from before.
//! - **After a commit** ([`run`] again, as `git commit` and `git rebase --continue` run it):
//!   each file `MERGE_RR` lists that no longer has conflict markers has its content recorded as
//!   the `postimage`, the resolution later conflicts reuse.
//! - **Abort** forgets the session (`MERGE_RR`, [`forget_session`]), as git's `reset --merge`
//!   does; a rebase's abort also removes the preimages nobody resolved ([`clear`]).
//!
//! A conflict is known by its id: the SHA-1 of its conflict hunks, each normalized as git does
//! (the common ancestor's lines of a diff3 conflict dropped, the two sides in byte order, the
//! marker labels dropped). A resolution is replayed with a three-way text merge of the
//! normalized conflict (`thisimage`) with the recorded `preimage` as the base and the
//! `postimage` as the other side; a conflict id with several resolutions keeps them as
//! variants (`preimage.1`, …). Browsitory has no `git rerere gc`: `git gc` prunes the cache
//! (`gc.rerereResolved`, `gc.rerereUnresolved`), and a replay marks its `postimage` as used as
//! git does. Everything here is best effort: a failure leaves the conflict as the operation
//! left it and never fails the operation.
//!
//! [`annotate`] marks a conflicted file whose work-tree file a recorded resolution resolved
//! (by the app or by git), a staged file whose content one gave (`rerere.autoUpdate`), and the
//! files the session lists (`git rerere status`), so the app can say so. [`forget`] is
//! `git rerere forget <path>`.

use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use git2::{AttrCheckFlags, Repository};

use crate::status::{StatusEntry, StatusKind};

/// git's conflict marker length, without a `conflict-marker-size` attribute.
const DEFAULT_MARKER_SIZE: usize = 7;
/// Variants numbered above this are left alone: git would grow its table to every number up to
/// one it finds in a file name.
const MAX_VARIANT: usize = 1000;

const HAS_POSTIMAGE: u8 = 1;
const HAS_PREIMAGE: u8 = 2;
/// `HAS_POSTIMAGE` and `HAS_PREIMAGE`: a recorded resolution.
const HAS_BOTH: u8 = 3;

/// git's rerere pass (`repo_rerere`): after an operation stopped with conflicts, and after a
/// commit. See the module docs.
pub(crate) fn run(repo: &Repository) {
    let _ = pass(repo);
}

/// Forgets the conflict session (`MERGE_RR`), as git's `remove_branch_state` does when a merge,
/// cherry-pick or revert is aborted or the branch reset. Whatever rerere recorded stays.
pub(crate) fn forget_session(repo: &Repository) {
    let _ = std::fs::remove_file(merge_rr_path(repo));
}

/// git's `rerere clear`, which `git rebase --abort` runs: the preimages of the session's
/// conflicts that were never resolved are removed with their folder, then `MERGE_RR`.
pub(crate) fn clear(repo: &Repository) {
    let _ = clear_session(repo);
}

/// Why [`forget`] did nothing.
#[derive(Debug, thiserror::Error)]
pub enum ForgetError {
    #[error("rerere is off in this repository.")]
    Off,
    #[error("Another git command is using rerere's state (MERGE_RR.lock exists).")]
    Busy,
    #[error("'{0}' isn't a conflict rerere knows.")]
    NotConflicted(String),
    #[error("There is no recorded resolution for '{0}'.")]
    NoResolution(String),
    #[error("Couldn't forget the resolution: {0}")]
    Io(#[from] std::io::Error),
}

/// git's `rerere forget <path>` (#1420): the recorded resolution that resolves `path`'s conflict
/// loses its postimage, its preimage is the conflict again, and the session lists the file, so
/// the next commit records how it is resolved then. The conflict comes from the index's stages,
/// or from its resolve-undo record once the file was staged (`rerere.autoUpdate`), as git's
/// `unmerge_index` brings it back in memory; neither the index nor the work tree changes.
pub fn forget(repo: &Repository, path: &str) -> Result<(), ForgetError> {
    if settings(repo, true).is_none() {
        return Err(ForgetError::Off);
    }
    let lock = Lock::take(repo).ok_or(ForgetError::Busy)?;
    let mut session = read_merge_rr(repo)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "corrupt MERGE_RR"))?;
    let not_conflicted = || ForgetError::NotConflicted(path.to_string());
    let index = repo.index().map_err(|_| not_conflicted())?;
    let stages = index_stages(&index, path)
        .or_else(|| resolve_undo_stages(&index, path))
        .ok_or_else(not_conflicted)?;
    let conflict = conflict_of_stages(repo, &stages, path, marker_size(repo, path))
        .ok_or_else(not_conflicted)?;
    let hex = to_hex(&conflict.id);
    let mut cache = Cache::new(repo);
    let count = cache.status(&hex).len();
    let mut found = None;
    for variant in 0..count {
        if cache.status(&hex)[variant] & HAS_BOTH != HAS_BOTH {
            continue;
        }
        std::fs::write(cache.path(&hex, variant, "thisimage"), &conflict.text)?;
        if resolved_by(&cache, &hex, variant, &conflict.text, path).is_some() {
            found = Some(variant);
            break;
        }
    }
    let no_resolution = || ForgetError::NoResolution(path.to_string());
    let variant = found.ok_or_else(no_resolution)?;
    match std::fs::remove_file(cache.path(&hex, variant, "postimage")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(no_resolution()),
        result => result?,
    }
    std::fs::write(cache.path(&hex, variant, "preimage"), &conflict.text)?;
    session.insert(
        path.as_bytes().to_vec(),
        Id {
            hex,
            variant: Some(variant),
        },
    );
    lock.commit(repo, &merge_rr_bytes(&session))?;
    Ok(())
}

/// Marks what rerere knows of the files of `entries`, when it is on:
/// - `StatusEntry::recording_resolution` on the conflicted or staged entry of each file the
///   session (`MERGE_RR`) lists: what `git rerere status` lists.
/// - `StatusEntry::reused_resolution` on each conflicted entry whose file a recorded resolution
///   resolved: the session doesn't list the file (rerere lists the conflicts it couldn't
///   resolve), the work-tree file has no conflict hunks, and the cache holds a resolution for
///   the conflict its stages make (computed as `git rerere forget` does).
/// - `StatusEntry::reused_resolution` on each staged entry whose content a recorded resolution
///   gave (#1421): the session doesn't list the file, and a resolution of the conflict its
///   resolve-undo stages make, replayed, is what is staged.
pub(crate) fn annotate(repo: &Repository, entries: &mut [StatusEntry]) {
    let known = |entry: &StatusEntry| {
        (entry.kind == StatusKind::Conflicted || entry.staged) && !entry.non_utf8_path
    };
    if !entries.iter().any(known) {
        return;
    }
    let Some(workdir) = repo.workdir() else {
        return;
    };
    if settings(repo, false).is_none() {
        return;
    }
    let Some(session) = read_merge_rr(repo) else {
        return;
    };
    let Ok(mut index) = repo.index() else {
        return;
    };
    if index.read(false).is_err() {
        return;
    }
    let mut cache = Cache::new(repo);
    for entry in entries.iter_mut().filter(|entry| known(entry)) {
        if session.contains_key(entry.path.as_bytes()) {
            entry.recording_resolution = true;
            continue;
        }
        if entry.kind != StatusKind::Conflicted {
            entry.reused_resolution = staged_from_resolution(repo, &index, &mut cache, &entry.path);
            continue;
        }
        let size = marker_size(repo, &entry.path);
        let resolved = read_file(workdir, &entry.path)
            .is_some_and(|bytes| normalize(&bytes, size).scan == Scan::Clean);
        if !resolved {
            continue;
        }
        if let Some(conflict) = index_stages(&index, &entry.path)
            .and_then(|stages| conflict_of_stages(repo, &stages, &entry.path, size))
        {
            let hex = to_hex(&conflict.id);
            entry.reused_resolution = cache
                .status(&hex)
                .iter()
                .any(|&status| status & HAS_BOTH == HAS_BOTH);
        }
    }
}

/// rerere's settings: `Some(auto_update)` when it is on. `create`: make the `rr-cache` folder
/// that `rerere.enabled=true` asks for, as git's rerere does when it runs (never on a read).
fn settings(repo: &Repository, create: bool) -> Option<bool> {
    let config = repo.config().ok()?.snapshot().ok()?;
    let enabled = match config.get_bool("rerere.enabled") {
        Ok(enabled) => Some(enabled),
        Err(error) if error.code() == git2::ErrorCode::NotFound => None,
        // git refuses to go on with a value it can't read; the cache stays untouched.
        Err(_) => return None,
    };
    let cache = cache_path(repo);
    match enabled {
        Some(false) => return None,
        None if !cache.is_dir() => return None,
        Some(true) if create && !cache.is_dir() => std::fs::create_dir(&cache).ok()?,
        _ => {}
    }
    Some(config.get_bool("rerere.autoupdate").unwrap_or(false))
}

fn cache_path(repo: &Repository) -> PathBuf {
    repo.commondir().join("rr-cache")
}

fn merge_rr_path(repo: &Repository) -> PathBuf {
    repo.path().join("MERGE_RR")
}

/// `MERGE_RR.lock`, held while rerere works, as git holds it; dropped without committing, it is
/// removed and `MERGE_RR` stays as it was.
struct Lock {
    path: PathBuf,
    file: Option<std::fs::File>,
}

impl Lock {
    /// `None` when another rerere (git's) holds it: this pass is skipped.
    fn take(repo: &Repository) -> Option<Lock> {
        let path = repo.path().join("MERGE_RR.lock");
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .ok()?;
        Some(Lock {
            path,
            file: Some(file),
        })
    }

    /// Writes `bytes` as the new `MERGE_RR`.
    fn commit(mut self, repo: &Repository, bytes: &[u8]) -> std::io::Result<()> {
        let mut file = self.file.take().expect("an open lock");
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&self.path, merge_rr_path(repo))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if self.file.take().is_some() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A conflict id with its variant: `None` until one is assigned (git's `-1`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Id {
    hex: String,
    variant: Option<usize>,
}

/// The session as `MERGE_RR` lists it, by path. `None`: the file is corrupt (git stops).
fn read_merge_rr(repo: &Repository) -> Option<BTreeMap<Vec<u8>, Id>> {
    match std::fs::read(merge_rr_path(repo)) {
        Ok(bytes) => parse_merge_rr(&bytes),
        Err(_) => Some(BTreeMap::new()),
    }
}

/// `MERGE_RR`'s records: `<id>[.<variant>]`, a tab and the path, each ended by a NUL. A later
/// record of a path replaces an earlier one, as in git.
fn parse_merge_rr(bytes: &[u8]) -> Option<BTreeMap<Vec<u8>, Id>> {
    const HEX: usize = 40;
    let mut session = BTreeMap::new();
    for record in bytes.split_inclusive(|&byte| byte == 0) {
        let record = record.strip_suffix(&[0]).unwrap_or(record);
        if record.len() < HEX + 2 || !record[..HEX].iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let hex = String::from_utf8(record[..HEX].to_vec()).ok()?;
        let mut rest = &record[HEX..];
        let mut variant = 0;
        if let Some(after) = rest.strip_prefix(b".") {
            let digits = after
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if digits > 0 {
                variant = std::str::from_utf8(&after[..digits]).ok()?.parse().ok()?;
            }
            if variant > MAX_VARIANT {
                return None;
            }
            rest = &after[digits..];
        }
        let path = rest.strip_prefix(b"\t")?;
        session.insert(
            path.to_vec(),
            Id {
                hex,
                variant: Some(variant),
            },
        );
    }
    Some(session)
}

/// `MERGE_RR` as git writes it, by path; a conflict without a variant isn't listed.
fn merge_rr_bytes(session: &BTreeMap<Vec<u8>, Id>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (path, id) in session {
        let Some(variant) = id.variant else {
            continue;
        };
        bytes.extend_from_slice(id.hex.as_bytes());
        if variant > 0 {
            bytes.extend_from_slice(format!(".{variant}").as_bytes());
        }
        bytes.push(b'\t');
        bytes.extend_from_slice(path);
        bytes.push(0);
    }
    bytes
}

/// The `rr-cache` folder, with what each conflict id's folder holds per variant
/// (`HAS_PREIMAGE`, `HAS_POSTIMAGE`), read once per id.
struct Cache {
    root: PathBuf,
    dirs: HashMap<String, Vec<u8>>,
}

impl Cache {
    fn new(repo: &Repository) -> Self {
        Cache {
            root: cache_path(repo),
            dirs: HashMap::new(),
        }
    }

    fn status(&mut self, hex: &str) -> &mut Vec<u8> {
        let root = &self.root;
        self.dirs
            .entry(hex.to_string())
            .or_insert_with(|| scan(&root.join(hex)))
    }

    /// Makes room for `variant` in `hex`'s table.
    fn fit(&mut self, hex: &str, variant: usize) {
        let status = self.status(hex);
        if status.len() <= variant {
            status.resize(variant + 1, 0);
        }
    }

    /// `file` (`preimage`, `postimage`, `thisimage`) of `variant`: `file` for 0, else
    /// `file.<variant>`.
    fn path(&self, hex: &str, variant: usize, file: &str) -> PathBuf {
        let name = if variant == 0 {
            file.to_string()
        } else {
            format!("{file}.{variant}")
        };
        self.root.join(hex).join(name)
    }

    /// The first free variant of `id` (git's `assign_variant`), or the one it has.
    fn assign(&mut self, id: &Id) -> usize {
        let variant = id.variant.unwrap_or_else(|| {
            let status = self.status(&id.hex);
            status
                .iter()
                .position(|&bits| bits == 0)
                .unwrap_or(status.len())
        });
        self.fit(&id.hex, variant);
        variant
    }

    /// Removes a variant's preimage and postimage.
    fn remove_variant(&mut self, hex: &str, variant: usize) {
        let _ = std::fs::remove_file(self.path(hex, variant, "postimage"));
        let _ = std::fs::remove_file(self.path(hex, variant, "preimage"));
        self.fit(hex, variant);
        self.status(hex)[variant] = 0;
    }
}

/// What a conflict id's folder holds, per variant.
fn scan(dir: &Path) -> Vec<u8> {
    let mut status = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return status;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        for (file, bit) in [("postimage", HAS_POSTIMAGE), ("preimage", HAS_PREIMAGE)] {
            if let Some(variant) = rr_file_variant(name, file) {
                if status.len() <= variant {
                    status.resize(variant + 1, 0);
                }
                status[variant] |= bit;
            }
        }
    }
    status
}

/// The variant `name` is `file` of: `file` is 0, `file.<n>` is n (`file.` too is 0, as git's
/// `strtol` reads it).
fn rr_file_variant(name: &str, file: &str) -> Option<usize> {
    let rest = name.strip_prefix(file)?;
    if rest.is_empty() {
        return Some(0);
    }
    let digits = rest.strip_prefix('.')?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if digits.is_empty() {
        return Some(0);
    }
    digits
        .parse()
        .ok()
        .filter(|&variant| variant <= MAX_VARIANT)
}

/// git's `handle_path` result: no conflict hunk, conflict hunks, or hunks it can't read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scan {
    Clean,
    Conflicts,
    Broken,
}

/// A file's content with its conflict hunks normalized, and the conflict id of those hunks.
#[derive(Debug)]
struct Normalized {
    scan: Scan,
    text: Vec<u8>,
    id: [u8; 20],
}

/// git's `handle_path`: every conflict hunk rewritten as `<<<<<<<`, the side that sorts first,
/// `=======`, the other side, `>>>>>>>` (labels and a diff3 ancestor dropped, a nested conflict
/// normalized into its side), while the id hashes each hunk's two sides, each followed by a
/// NUL. The scan is that of the last hunk, `Broken` at the first that doesn't end properly.
fn normalize(content: &[u8], marker_size: usize) -> Normalized {
    let mut lines = content.split_inclusive(|&byte| byte == b'\n');
    let mut text = Vec::with_capacity(content.len());
    let mut hasher = Sha1::new();
    let mut scan = Scan::Clean;
    while let Some(line) = lines.next() {
        if marker(line, marker_size) == Some(b'<') {
            let mut hunk = Vec::new();
            scan = conflict(&mut lines, marker_size, &mut hunk, Some(&mut hasher));
            if scan == Scan::Broken {
                break;
            }
            text.extend_from_slice(&hunk);
        } else {
            text.extend_from_slice(line);
        }
    }
    Normalized {
        scan,
        text,
        id: hasher.finish(),
    }
}

/// git's `handle_conflict`: reads one conflict hunk after its `<<<<<<<` line into `out`.
fn conflict<'a>(
    lines: &mut impl Iterator<Item = &'a [u8]>,
    marker_size: usize,
    out: &mut Vec<u8>,
    hasher: Option<&mut Sha1>,
) -> Scan {
    #[derive(PartialEq)]
    enum Side {
        One,
        Original,
        Two,
    }
    let mut side = Side::One;
    let mut one = Vec::new();
    let mut two = Vec::new();
    while let Some(line) = lines.next() {
        match marker(line, marker_size) {
            Some(b'<') => {
                let mut nested = Vec::new();
                if conflict(lines, marker_size, &mut nested, None) == Scan::Broken {
                    break;
                }
                if side == Side::One {
                    one.extend_from_slice(&nested);
                } else {
                    two.extend_from_slice(&nested);
                }
            }
            Some(b'|') => {
                if side != Side::One {
                    break;
                }
                side = Side::Original;
            }
            Some(b'=') => {
                if side == Side::Two {
                    break;
                }
                side = Side::Two;
            }
            Some(_) => {
                if side != Side::Two {
                    break;
                }
                if one > two {
                    std::mem::swap(&mut one, &mut two);
                }
                put_marker(out, b'<', marker_size);
                out.extend_from_slice(&one);
                put_marker(out, b'=', marker_size);
                out.extend_from_slice(&two);
                put_marker(out, b'>', marker_size);
                if let Some(hasher) = hasher {
                    hasher.update(&one);
                    hasher.update(&[0]);
                    hasher.update(&two);
                    hasher.update(&[0]);
                }
                return Scan::Conflicts;
            }
            None => match side {
                Side::One => one.extend_from_slice(line),
                Side::Original => {}
                Side::Two => two.extend_from_slice(line),
            },
        }
    }
    Scan::Broken
}

fn put_marker(out: &mut Vec<u8>, marker: u8, size: usize) {
    out.extend(std::iter::repeat_n(marker, size));
    out.push(b'\n');
}

/// git's `is_conflict_marker_line`: `size` times one of `<`, `|`, `=`, `>`, then white space
/// (a space after `<` and `>`). The line keeps its newline; one without any character after the
/// marker isn't one.
fn marker(line: &[u8], size: usize) -> Option<u8> {
    let first = *line.first()?;
    if line.len() < size + 1 || !matches!(first, b'<' | b'|' | b'=' | b'>') {
        return None;
    }
    if line[1..size].iter().any(|&byte| byte != first) {
        return None;
    }
    let next = line[size];
    if matches!(first, b'<' | b'>') && next != b' ' {
        return None;
    }
    // git's own `isspace`: space, tab, newline and carriage return.
    matches!(next, b' ' | b'\t' | b'\n' | b'\r').then_some(first)
}

/// The `conflict-marker-size` attribute of `path`, else git's 7.
fn marker_size(repo: &Repository, path: &str) -> usize {
    repo.get_attr(
        Path::new(path),
        "conflict-marker-size",
        AttrCheckFlags::FILE_THEN_INDEX,
    )
    .ok()
    .flatten()
    .and_then(|value| value.trim_start().parse::<i64>().ok())
    .and_then(|size| usize::try_from(size).ok())
    .filter(|&size| size > 0 && size <= u16::MAX as usize)
    .unwrap_or(DEFAULT_MARKER_SIZE)
}

/// The work-tree file `rel`, never through a link; `None` when there is no file.
fn read_file(workdir: &Path, rel: &str) -> Option<Vec<u8>> {
    match crate::worktree_guard::read_beneath(workdir, rel).ok()?? {
        crate::worktree_guard::Leaf::File { bytes, .. } => Some(bytes),
        crate::worktree_guard::Leaf::Link { .. } => None,
    }
}

/// The paths rerere handles (git's `find_conflict`): a conflict with both our and their side a
/// regular file, in index order.
fn conflicted_files(index: &git2::Index) -> Vec<Vec<u8>> {
    let Ok(conflicts) = index.conflicts() else {
        return Vec::new();
    };
    conflicts
        .flatten()
        .filter_map(|conflict| match (conflict.our, conflict.their) {
            (Some(our), Some(their)) if is_file(our.mode) && is_file(their.mode) => Some(our.path),
            _ => None,
        })
        .collect()
}

fn is_file(mode: u32) -> bool {
    mode & 0o170000 == 0o100000
}

/// The pass: see [`run`].
fn pass(repo: &Repository) -> Option<()> {
    let workdir = repo.workdir()?;
    let auto_update = settings(repo, true)?;
    let lock = Lock::take(repo)?;
    let mut session = read_merge_rr(repo)?;
    let mut cache = Cache::new(repo);
    for id in session.values() {
        cache.fit(&id.hex, id.variant.unwrap_or(0));
    }
    let mut index = repo.index().ok()?;
    index.read(false).ok()?;
    // The conflicts as the operation left them. A file of the session that still (or again)
    // has conflict hunks is recorded afresh; one resolved by hand since the operation stopped
    // keeps the preimage recorded then, and its resolution is recorded below.
    for path in conflicted_files(&index) {
        let Ok(rel) = std::str::from_utf8(&path) else {
            continue;
        };
        let normalized =
            read_file(workdir, rel).map(|bytes| normalize(&bytes, marker_size(repo, rel)));
        let scan = normalized.as_ref().map_or(Scan::Broken, |found| found.scan);
        if scan != Scan::Clean {
            if let Some(old) = session.remove(&path) {
                cache.remove_variant(&old.hex, old.variant.unwrap_or(0));
            }
        }
        let Some(normalized) = normalized.filter(|found| found.scan == Scan::Conflicts) else {
            continue;
        };
        let hex = to_hex(&normalized.id);
        match std::fs::create_dir(cache.root.join(&hex)) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => continue,
            _ => {}
        }
        session.insert(path, Id { hex, variant: None });
    }
    let mut update = Vec::new();
    let paths: Vec<Vec<u8>> = session.keys().cloned().collect();
    for path in paths {
        let Ok(rel) = String::from_utf8(path.clone()) else {
            continue;
        };
        let id = session[&path].clone();
        match one_path(repo, workdir, &mut cache, &id, &rel) {
            Done::Recorded => {
                session.remove(&path);
            }
            Done::Replayed => {
                session.remove(&path);
                if auto_update {
                    update.push(rel);
                }
            }
            Done::Preimage(variant) => {
                session.insert(
                    path,
                    Id {
                        hex: id.hex,
                        variant: Some(variant),
                    },
                );
            }
        }
    }
    // `rerere.autoUpdate`: staged as `git add` would, which clears the conflict.
    for rel in &update {
        let _ = crate::merge::mark_resolved(repo, rel, true);
    }
    lock.commit(repo, &merge_rr_bytes(&session)).ok()
}

/// What [`one_path`] did with a file of the session.
#[derive(Debug, PartialEq, Eq)]
enum Done {
    /// Resolved by hand: its content is now the variant's postimage.
    Recorded,
    /// A recorded resolution resolved it in the work tree.
    Replayed,
    /// Still conflicted: its conflict is now this variant's preimage.
    Preimage(usize),
}

/// git's `do_rerere_one_path` for the file `rel` of the session, whose conflict is `id`.
fn one_path(repo: &Repository, workdir: &Path, cache: &mut Cache, id: &Id, rel: &str) -> Done {
    let size = marker_size(repo, rel);
    let current = read_file(workdir, rel);
    if let Some(variant) = id.variant {
        if let Some(bytes) = current.as_deref() {
            if normalize(bytes, size).scan == Scan::Clean {
                // git copies it only when there is no postimage yet (`copy_file`'s O_EXCL).
                let _ = write_new(&cache.path(&id.hex, variant, "postimage"), bytes);
                cache.fit(&id.hex, variant);
                cache.status(&id.hex)[variant] |= HAS_POSTIMAGE;
                return Done::Recorded;
            }
        }
    }
    let count = cache.status(&id.hex).len();
    for variant in 0..count {
        if cache.status(&id.hex)[variant] & HAS_BOTH != HAS_BOTH {
            continue;
        }
        if !replay(workdir, cache, &id.hex, variant, rel, size) {
            continue;
        }
        // Another variant resolves it: this file's own one is no longer needed.
        if let Some(own) = id.variant.filter(|&own| own != variant) {
            cache.remove_variant(&id.hex, own);
        }
        return Done::Replayed;
    }
    let variant = cache.assign(id);
    let preimage = cache.path(&id.hex, variant, "preimage");
    match current.map(|bytes| normalize(&bytes, size)) {
        Some(normalized) if normalized.scan != Scan::Broken => {
            let _ = std::fs::write(&preimage, &normalized.text);
        }
        Some(_) => {
            let _ = std::fs::remove_file(&preimage);
        }
        None => {}
    }
    // A stray postimage would pair with the new preimage (git unlinks it when it knows of one).
    let _ = std::fs::remove_file(cache.path(&id.hex, variant, "postimage"));
    cache.status(&id.hex)[variant] &= !HAS_POSTIMAGE;
    cache.status(&id.hex)[variant] |= HAS_PREIMAGE;
    Done::Preimage(variant)
}

/// git's `merge`: tries the resolution `variant` of `hex` on the file `rel`. Its normalized
/// conflict is written as `thisimage`, merged with the preimage as base and the postimage as
/// the other side; a clean merge replaces the file and marks the postimage as used (its
/// modification time, which `git rerere gc` reads).
fn replay(
    workdir: &Path,
    cache: &Cache,
    hex: &str,
    variant: usize,
    rel: &str,
    size: usize,
) -> bool {
    let Some(bytes) = read_file(workdir, rel) else {
        return false;
    };
    let this = normalize(&bytes, size);
    let thisimage = cache.path(hex, variant, "thisimage");
    if this.scan == Scan::Broken {
        let _ = std::fs::remove_file(&thisimage);
        return false;
    }
    if std::fs::write(&thisimage, &this.text).is_err() {
        return false;
    }
    let Some(merged) = resolved_by(cache, hex, variant, &this.text, rel) else {
        return false;
    };
    touch(&cache.path(hex, variant, "postimage"));
    matches!(
        crate::worktree_guard::write_beneath(workdir, rel, &merged),
        Ok(true)
    )
}

/// A three-way text merge of `ours` and `theirs` from `base`; `None` on a conflict. libgit2's
/// merge reports one when a side is binary, as git's text driver merges no binary file.
fn merge_text(base: &[u8], ours: &[u8], theirs: &[u8], path: &str) -> Option<Vec<u8>> {
    let mut base_input = git2::MergeFileInput::new();
    base_input.content(base).path(path);
    let mut ours_input = git2::MergeFileInput::new();
    ours_input.content(ours).path(path);
    let mut theirs_input = git2::MergeFileInput::new();
    theirs_input.content(theirs).path(path);
    let result = git2::merge_file(&base_input, &ours_input, &theirs_input, None).ok()?;
    result.is_automergeable().then(|| result.content().to_vec())
}

/// Sets a file's access and modification times to now (git's `utime(path, NULL)`).
fn touch(path: &Path) {
    if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
        let now = std::time::SystemTime::now();
        let _ = file.set_times(
            std::fs::FileTimes::new()
                .set_accessed(now)
                .set_modified(now),
        );
    }
}

/// Writes `bytes` to a new file; an existing one is left alone (an error).
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)
}

/// `rerere clear`: see [`clear`].
fn clear_session(repo: &Repository) -> Option<()> {
    settings(repo, true)?;
    let _lock = Lock::take(repo)?;
    let session = read_merge_rr(repo)?;
    let mut cache = Cache::new(repo);
    for id in session.values() {
        let variant = id.variant.unwrap_or(0);
        cache.fit(&id.hex, variant);
        if cache.status(&id.hex)[variant] & HAS_BOTH != HAS_BOTH {
            let _ = std::fs::remove_file(cache.path(&id.hex, variant, "thisimage"));
            cache.remove_variant(&id.hex, variant);
            // Only once the folder is empty, as git's `rmdir`.
            let _ = std::fs::remove_dir(cache.root.join(&id.hex));
        }
    }
    let _ = std::fs::remove_file(merge_rr_path(repo));
    Some(())
}

/// A conflict's blobs: the common ancestor's (when there is one), ours and theirs, each side a
/// regular file (git's `find_conflict`).
struct Stages {
    ancestor: Option<git2::Oid>,
    ours: git2::Oid,
    theirs: git2::Oid,
}

impl Stages {
    fn new(
        ancestor: Option<(u32, git2::Oid)>,
        ours: Option<(u32, git2::Oid)>,
        theirs: Option<(u32, git2::Oid)>,
    ) -> Option<Self> {
        let ((our_mode, ours), (their_mode, theirs)) = (ours?, theirs?);
        (is_file(our_mode) && is_file(their_mode)).then(|| Stages {
            ancestor: ancestor.map(|(_, id)| id),
            ours,
            theirs,
        })
    }
}

/// `path`'s conflict stages in the index.
fn index_stages(index: &git2::Index, path: &str) -> Option<Stages> {
    let conflict = index.conflict_get(Path::new(path)).ok()?;
    let side = |entry: Option<git2::IndexEntry>| entry.map(|entry| (entry.mode, entry.id));
    Stages::new(
        side(conflict.ancestor),
        side(conflict.our),
        side(conflict.their),
    )
}

/// libgit2's resolve-undo record (git's `REUC` index extension), which git2 doesn't wrap:
/// the stages a conflict had before it was resolved, a mode of 0 for a missing one.
#[repr(C)]
struct ReucEntry {
    mode: [u32; 3],
    oid: [libgit2_sys::git_oid; 3],
    path: *mut std::ffi::c_char,
}

extern "C" {
    fn git_index_reuc_get_bypath(
        index: *mut libgit2_sys::git_index,
        path: *const std::ffi::c_char,
    ) -> *const ReucEntry;
}

/// The stages `path` had before it was resolved, from the index's resolve-undo record, as git's
/// `unmerge_index` brings them back.
fn resolve_undo_stages(index: &git2::Index, path: &str) -> Option<Stages> {
    use git2::Binding;
    let path = std::ffi::CString::new(path).ok()?;
    // SAFETY: `index` is a live index; the entry it returns belongs to the index and is copied
    // out before the index can change.
    let entry = unsafe { git_index_reuc_get_bypath(index.raw(), path.as_ptr()).as_ref()? };
    let stage = |at: usize| {
        // SAFETY: a `git_oid` of the live entry.
        (entry.mode[at] != 0).then(|| {
            (entry.mode[at], unsafe {
                git2::Oid::from_raw(&entry.oid[at])
            })
        })
    };
    Stages::new(stage(0), stage(1), stage(2))
}

/// `path`'s conflict as git's `handle_cache` rebuilds it from `stages`: their text merge
/// (against an empty base without an ancestor), normalized. `None` unless that has conflict
/// hunks (a binary side merges without markers).
fn conflict_of_stages(
    repo: &Repository,
    stages: &Stages,
    path: &str,
    size: usize,
) -> Option<Normalized> {
    let base = match stages.ancestor {
        Some(ancestor) => repo.find_blob(ancestor).ok()?.content().to_vec(),
        None => Vec::new(),
    };
    let ours = repo.find_blob(stages.ours).ok()?;
    let theirs = repo.find_blob(stages.theirs).ok()?;
    let mut base_input = git2::MergeFileInput::new();
    base_input.content(&base).path(path);
    let mut ours_input = git2::MergeFileInput::new();
    ours_input.content(ours.content()).path(path);
    let mut theirs_input = git2::MergeFileInput::new();
    theirs_input.content(theirs.content()).path(path);
    let mut options = git2::MergeFileOptions::new();
    options.marker_size(u16::try_from(size).unwrap_or(u16::MAX));
    let merged =
        git2::merge_file(&base_input, &ours_input, &theirs_input, Some(&mut options)).ok()?;
    let normalized = normalize(merged.content(), size);
    (normalized.scan == Scan::Conflicts).then_some(normalized)
}

/// Whether the staged `path` is what a recorded resolution of the conflict it had (its
/// resolve-undo stages) gives: `rerere.autoUpdate` staged it, or it was staged as rerere left
/// it (#1421).
fn staged_from_resolution(
    repo: &Repository,
    index: &git2::Index,
    cache: &mut Cache,
    path: &str,
) -> bool {
    let Some(stages) = resolve_undo_stages(index, path) else {
        return false;
    };
    let size = marker_size(repo, path);
    let Some(conflict) = conflict_of_stages(repo, &stages, path, size) else {
        return false;
    };
    let Some(staged) = index
        .get_path(Path::new(path), 0)
        .and_then(|entry| repo.find_blob(entry.id).ok())
    else {
        return false;
    };
    let hex = to_hex(&conflict.id);
    let count = cache.status(&hex).len();
    (0..count).any(|variant| {
        cache.status(&hex)[variant] & HAS_BOTH == HAS_BOTH
            && resolved_by(cache, &hex, variant, &conflict.text, path)
                .is_some_and(|merged| merged == staged.content())
    })
}

/// git's `try_merge`: the normalized conflict `this` merged with `variant`'s preimage as the
/// base and its postimage as the other side; `None` when that conflicts or an image is missing.
fn resolved_by(
    cache: &Cache,
    hex: &str,
    variant: usize,
    this: &[u8],
    path: &str,
) -> Option<Vec<u8>> {
    let base = std::fs::read(cache.path(hex, variant, "preimage")).ok()?;
    let other = std::fs::read(cache.path(hex, variant, "postimage")).ok()?;
    merge_text(&base, this, &other, path)
}

fn to_hex(id: &[u8; 20]) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// SHA-1, which names a conflict (git's `the_hash_algo` of a SHA-1 repository, the only kind
/// libgit2 opens).
struct Sha1 {
    state: [u32; 5],
    block: Vec<u8>,
    length: u64,
}

impl Sha1 {
    fn new() -> Self {
        Sha1 {
            state: [
                0x6745_2301,
                0xEFCD_AB89,
                0x98BA_DCFE,
                0x1032_5476,
                0xC3D2_E1F0,
            ],
            block: Vec::with_capacity(64),
            length: 0,
        }
    }

    fn update(&mut self, data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        for &byte in data {
            self.block.push(byte);
            if self.block.len() == 64 {
                compress(&mut self.state, &self.block);
                self.block.clear();
            }
        }
    }

    fn finish(mut self) -> [u8; 20] {
        let bits = self.length.wrapping_mul(8);
        let mut tail = std::mem::take(&mut self.block);
        // 0x80, then zeros up to 8 bytes short of a block (the block holds at most 63 bytes);
        // computed, not looped, so it is always bounded.
        let zeros = (119 - tail.len()) % 64;
        tail.push(0x80);
        tail.resize(tail.len() + zeros, 0);
        tail.extend_from_slice(&bits.to_be_bytes());
        for block in tail.chunks(64) {
            compress(&mut self.state, block);
        }
        let mut id = [0; 20];
        for (bytes, word) in id.chunks_mut(4).zip(self.state) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        id
    }
}

fn compress(state: &mut [u32; 5], block: &[u8]) {
    let mut w = [0u32; 80];
    for (i, word) in block.chunks(4).enumerate() {
        w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
    }
    for i in 16..80 {
        w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *state;
    for (i, word) in w.iter().enumerate() {
        let (f, k) = match i {
            0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
            20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
            40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
            _ => (b ^ c ^ d, 0xCA62_C1D6),
        };
        let next = a
            .rotate_left(5)
            .wrapping_add(f)
            .wrapping_add(e)
            .wrapping_add(k)
            .wrapping_add(*word);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = next;
    }
    for (value, added) in state.iter_mut().zip([a, b, c, d, e]) {
        *value = value.wrapping_add(added);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha1_hex(pieces: &[&[u8]]) -> String {
        let mut hasher = Sha1::new();
        for piece in pieces {
            hasher.update(piece);
        }
        to_hex(&hasher.finish())
    }

    #[test]
    fn sha1_gives_the_standard_digests() {
        assert_eq!(sha1_hex(&[]), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            sha1_hex(&[b"abc"]),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        // 56 bytes: the length no longer fits the last block.
        assert_eq!(
            sha1_hex(&[b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"]),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            sha1_hex(&[&[b'a'; 1_000_000]]),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }

    #[test]
    fn sha1_of_pieces_is_that_of_the_whole() {
        let data: Vec<u8> = (0..=255u8).cycle().take(300).collect();
        let whole = sha1_hex(&[&data]);
        assert_eq!(
            sha1_hex(&[
                &data[..10],
                &data[10..64],
                &data[64..65],
                &data[65..200],
                &data[200..]
            ]),
            whole
        );
        assert_eq!(sha1_hex(&[&data[..128], &data[128..]]), whole);
    }

    /// git 2.56.1's id and preimage of the issue's conflict (`b` against `c`).
    const ISSUE_ID: &str = "eae74f9cbdbc2625377f9663e106ffe1dfbf8814";
    const ISSUE_PREIMAGE: &[u8] = b"<<<<<<<\nb\n=======\nc\n>>>>>>>\n";

    #[test]
    fn a_conflict_is_normalized_and_named_as_git_does() {
        let found = normalize(b"<<<<<<< HEAD\nc\n=======\nb\n>>>>>>> feat\n", 7);
        assert_eq!(found.scan, Scan::Conflicts);
        assert_eq!(found.text, ISSUE_PREIMAGE);
        assert_eq!(to_hex(&found.id), ISSUE_ID);
        // The sides in either order, and a diff3 ancestor, make the same conflict.
        let swapped = normalize(b"<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> feat\n", 7);
        assert_eq!(swapped.text, ISSUE_PREIMAGE);
        assert_eq!(to_hex(&swapped.id), ISSUE_ID);
        let diff3 = normalize(
            b"<<<<<<< ours\nc\n||||||| base\na\n=======\nb\n>>>>>>> theirs\n",
            7,
        );
        assert_eq!(diff3.scan, Scan::Conflicts);
        assert_eq!(diff3.text, ISSUE_PREIMAGE);
        assert_eq!(to_hex(&diff3.id), ISSUE_ID);
    }

    #[test]
    fn the_lines_around_a_conflict_are_kept_and_not_hashed() {
        let found = normalize(b"top\n<<<<<<< a\nc\n=======\nb\n>>>>>>> b\nend", 7);
        assert_eq!(found.scan, Scan::Conflicts);
        assert_eq!(found.text, b"top\n<<<<<<<\nb\n=======\nc\n>>>>>>>\nend");
        assert_eq!(to_hex(&found.id), ISSUE_ID);
    }

    #[test]
    fn every_conflict_counts_in_the_id() {
        let found = normalize(
            b"<<<<<<< a\nc\n=======\nb\n>>>>>>> b\nmid\n<<<<<<< a\nx\n=======\ny\n>>>>>>> b\n",
            7,
        );
        assert_eq!(found.scan, Scan::Conflicts);
        assert_eq!(to_hex(&found.id), sha1_hex(&[b"b\n\0c\n\0x\n\0y\n\0"]));
    }

    #[test]
    fn a_file_without_conflicts_is_clean_and_unchanged() {
        let found = normalize(b"one\n=======\ntwo", 7);
        assert_eq!(found.scan, Scan::Clean);
        assert_eq!(found.text, b"one\n=======\ntwo");
        assert_eq!(to_hex(&found.id), sha1_hex(&[]));
        assert_eq!(normalize(b"", 7).scan, Scan::Clean);
    }

    #[test]
    fn a_conflict_that_doesn_t_end_properly_is_broken() {
        for content in [
            &b"<<<<<<< a\nb\n"[..],
            b"<<<<<<< a\nb\n>>>>>>> c\n",
            b"<<<<<<< a\nb\n=======\nc\n|||||||\n",
            b"<<<<<<< a\nb\n=======\nc\n=======\n",
            b"<<<<<<< a\n=======\nc\n<<<<<<< d\n",
            // The last conflict decides.
            b"<<<<<<< a\nb\n=======\nc\n>>>>>>> d\n<<<<<<< e\n",
        ] {
            assert_eq!(
                normalize(content, 7).scan,
                Scan::Broken,
                "{}",
                String::from_utf8_lossy(content)
            );
        }
        // An ancestor section right after the first side is fine, a second one isn't.
        assert_eq!(
            normalize(b"<<<<<<< a\n||||||| o\nx\n=======\nc\n>>>>>>> d\n", 7).scan,
            Scan::Conflicts
        );
        assert_eq!(
            normalize(
                b"<<<<<<< a\n||||||| o\n||||||| p\n=======\nc\n>>>>>>> d\n",
                7
            )
            .scan,
            Scan::Broken
        );
    }

    #[test]
    fn a_nested_conflict_is_normalized_into_its_side() {
        let found = normalize(
            b"<<<<<<< a\n<<<<<<< b\nq\n=======\np\n>>>>>>> c\n=======\nz\n>>>>>>> d\n",
            7,
        );
        assert_eq!(found.scan, Scan::Conflicts);
        let one: &[u8] = b"<<<<<<<\np\n=======\nq\n>>>>>>>\n";
        let mut text = b"<<<<<<<\n".to_vec();
        text.extend_from_slice(one);
        text.extend_from_slice(b"=======\nz\n>>>>>>>\n");
        assert_eq!(found.text, text);
        assert_eq!(to_hex(&found.id), sha1_hex(&[one, b"\0z\n\0"]));
        // In the ancestor section or the second side, it belongs to the second side.
        let found = normalize(
            b"<<<<<<< a\ny\n||||||| o\n<<<<<<< b\nq\n=======\np\n>>>>>>> c\n=======\nz\n>>>>>>> d\n",
            7,
        );
        assert_eq!(
            found.text,
            b"<<<<<<<\n<<<<<<<\np\n=======\nq\n>>>>>>>\nz\n=======\ny\n>>>>>>>\n"
        );
        // A broken nested conflict breaks the outer one.
        assert_eq!(
            normalize(
                b"<<<<<<< a\n<<<<<<< b\nq\n>>>>>>> c\n=======\nz\n>>>>>>> d\n",
                7
            )
            .scan,
            Scan::Broken
        );
    }

    #[test]
    fn crlf_lines_keep_their_ends_and_markers_get_a_newline() {
        let found = normalize(b"<<<<<<< a\r\nc\r\n=======\r\nb\r\n>>>>>>> d\r\n", 7);
        assert_eq!(found.scan, Scan::Conflicts);
        assert_eq!(found.text, b"<<<<<<<\nb\r\n=======\nc\r\n>>>>>>>\n");
    }

    #[test]
    fn markers_are_read_as_git_reads_them() {
        let cases: &[(&[u8], usize, Option<u8>)] = &[
            (b"<<<<<<< x\n", 7, Some(b'<')),
            (b">>>>>>> x\n", 7, Some(b'>')),
            (b"=======\n", 7, Some(b'=')),
            (b"|||||||\n", 7, Some(b'|')),
            (b"||||||| base\n", 7, Some(b'|')),
            (b"=======\t\n", 7, Some(b'=')),
            (b"=======\r\n", 7, Some(b'=')),
            (b"======= \n", 7, Some(b'=')),
            (b"<<<<<<<\n", 7, None),
            (b">>>>>>>\r\n", 7, None),
            (b"=======", 7, None),
            (b"========\n", 7, None),
            (b"======\n", 7, None),
            (b"=======x\n", 7, None),
            (b"=======\x0b\n", 7, None),
            (b"=======\x0c\n", 7, None),
            (b"=====-=\n", 7, None),
            (b"abcdefg\n", 7, None),
            (b"", 7, None),
            (b"<<<<<<<<<< x\n", 10, Some(b'<')),
            (b"<<<<<<< x\n", 10, None),
            (b"= \n", 1, Some(b'=')),
        ];
        for (line, size, expected) in cases {
            assert_eq!(
                marker(line, *size),
                *expected,
                "{:?} at {size}",
                String::from_utf8_lossy(line)
            );
        }
    }

    fn id(hex: char, variant: usize) -> Id {
        Id {
            hex: hex.to_string().repeat(40),
            variant: Some(variant),
        }
    }

    #[test]
    fn merge_rr_is_read_as_git_writes_it() {
        let a = "a".repeat(40);
        let b = "B".repeat(40);
        let bytes = format!("{a}\tf\0{b}.12\tdir/g h\0{a}.0\tlast");
        let session = parse_merge_rr(bytes.as_bytes()).unwrap();
        let expected: BTreeMap<Vec<u8>, Id> = [
            (b"f".to_vec(), id('a', 0)),
            (b"dir/g h".to_vec(), id('B', 12)),
            (b"last".to_vec(), id('a', 0)),
        ]
        .into_iter()
        .collect();
        assert_eq!(session, expected);
        assert_eq!(parse_merge_rr(b"").unwrap(), BTreeMap::new());
        // A later record of a path wins.
        let twice = format!("{a}\tf\0{a}.3\tf\0");
        assert_eq!(
            parse_merge_rr(twice.as_bytes()).unwrap()[&b"f".to_vec()],
            id('a', 3)
        );
        // `<id>.` reads as variant 0, as git's `strtol` reads it.
        let dot = format!("{a}.\tf\0");
        assert_eq!(
            parse_merge_rr(dot.as_bytes()).unwrap()[&b"f".to_vec()],
            id('a', 0)
        );
    }

    #[test]
    fn a_corrupt_merge_rr_is_refused() {
        let a = "a".repeat(40);
        for bytes in [
            format!("{a}\t"),
            format!("{}\tf\0", "a".repeat(39)),
            format!("{}g\tf\0", "a".repeat(39)),
            format!("{a} f\0"),
            format!("{a}.1x\tf\0"),
            format!("{a}.1001\tf\0"),
            format!("{a}\tf\0\0"),
        ] {
            assert_eq!(parse_merge_rr(bytes.as_bytes()), None, "{bytes:?}");
        }
        assert!(parse_merge_rr(format!("{a}.1000\tf\0").as_bytes()).is_some());
        assert!(parse_merge_rr(format!("{a}\tf").as_bytes()).is_some());
    }

    #[test]
    fn merge_rr_is_written_as_git_writes_it() {
        let session: BTreeMap<Vec<u8>, Id> = [
            (b"z".to_vec(), id('a', 0)),
            (b"b".to_vec(), id('c', 2)),
            (
                b"m".to_vec(),
                Id {
                    hex: "d".repeat(40),
                    variant: None,
                },
            ),
        ]
        .into_iter()
        .collect();
        let a = "a".repeat(40);
        let c = "c".repeat(40);
        assert_eq!(
            merge_rr_bytes(&session),
            format!("{c}.2\tb\0{a}\tz\0").into_bytes()
        );
        assert_eq!(merge_rr_bytes(&BTreeMap::new()), b"");
    }

    #[test]
    fn rr_cache_file_names_give_their_variant() {
        let cases: &[(&str, Option<usize>)] = &[
            ("preimage", Some(0)),
            ("preimage.3", Some(3)),
            ("preimage.", Some(0)),
            ("preimage.1000", Some(1000)),
            ("preimage.1001", None),
            ("preimage.x", None),
            ("preimage.1x", None),
            ("preimagex", None),
            ("postimage", None),
            ("thisimage", None),
        ];
        for (name, expected) in cases {
            assert_eq!(rr_file_variant(name, "preimage"), *expected, "{name}");
        }
    }

    #[test]
    fn an_id_is_written_in_lowercase_hex() {
        let mut id = [0u8; 20];
        id[0] = 0xab;
        id[19] = 0x0f;
        assert_eq!(to_hex(&id), format!("ab{}0f", "0".repeat(36)));
    }
}

/// The pass and `rerere clear` in states the app's operations rarely leave, each compared with
/// `git rerere` (2.56.1) on a twin.
#[cfg(test)]
mod pass_tests {
    use super::*;
    use tempfile::TempDir;

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = test_support::git(dir, args);
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// `git <args>`, which may stop with conflicts.
    fn git_any(dir: &Path, args: &[&str]) {
        let _ = test_support::git(dir, args);
    }

    fn commit(dir: &Path, contents: &str, message: &str) {
        for name in ["f", "g"] {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        git(dir, &["add", "f", "g"]);
        git(dir, &["commit", "-q", "-m", message]);
    }

    /// `main` checked out and `feat`, whose merge conflicts in `f` and `g` alike (`b` against
    /// `c` below the line `top`), with `rerere.enabled`.
    fn repo() -> TempDir {
        let dir = TempDir::new().unwrap();
        let path = dir.path();
        git(path, &["init", "-q", "-b", "main"]);
        for (key, value) in [
            ("user.name", "Test User"),
            ("user.email", "test@example.com"),
            ("commit.gpgSign", "false"),
            ("maintenance.auto", "false"),
            ("core.hooksPath", ".git/hooks"),
            ("core.autocrlf", "false"),
            ("rerere.enabled", "true"),
        ] {
            git(path, &["config", key, value]);
        }
        commit(path, "top\na\n", "init");
        git(path, &["checkout", "-q", "-b", "feat"]);
        commit(path, "top\nb\n", "feat");
        git(path, &["checkout", "-q", "main"]);
        commit(path, "top\nc\n", "main");
        dir
    }

    /// git records `resolution` for both files, then the merge is undone.
    fn record(dir: &Path, resolution: &str) {
        git_any(dir, &["merge", "-q", "feat"]);
        commit(dir, resolution, "merged");
        git(dir, &["reset", "-q", "--hard", "HEAD~1"]);
    }

    /// The conflicts of merging `feat`, without rerere.
    fn conflict_without_rerere(dir: &Path) {
        git_any(dir, &["-c", "rerere.enabled=false", "merge", "-q", "feat"]);
    }

    fn twin(from: &Path) -> TempDir {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let target = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy(&entry.path(), &target);
                } else {
                    std::fs::copy(entry.path(), target).unwrap();
                }
            }
        }
        let dir = TempDir::new().unwrap();
        copy(from, dir.path());
        dir
    }

    type State = (
        Vec<(String, Vec<u8>)>,
        Option<Vec<u8>>,
        Vec<u8>,
        Vec<u8>,
        String,
    );

    /// Every file under `rr-cache`, `MERGE_RR`, `f`, `g` and the index.
    fn state(dir: &Path) -> State {
        fn walk(root: &Path, dir: &Path, files: &mut Vec<(String, Vec<u8>)>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, files);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_string_lossy();
                    files.push((name.replace('\\', "/"), std::fs::read(&path).unwrap()));
                }
            }
        }
        let root = dir.join(".git/rr-cache");
        let mut files = Vec::new();
        walk(&root, &root, &mut files);
        files.sort();
        (
            files,
            std::fs::read(dir.join(".git/MERGE_RR")).ok(),
            std::fs::read(dir.join("f")).unwrap(),
            std::fs::read(dir.join("g")).unwrap(),
            git(dir, &["ls-files", "-s"]),
        )
    }

    /// The pass (or `clear`) here, `git rerere <args>` on a twin: both leave the same.
    fn assert_as_git(dir: &Path, args: &[&str], ours: fn(&Repository)) -> State {
        let other = twin(dir);
        git(
            other.path(),
            &["rerere"]
                .into_iter()
                .chain(args.iter().copied())
                .collect::<Vec<_>>(),
        );
        ours(&Repository::open(dir).unwrap());
        let after = state(dir);
        assert_eq!(after, state(other.path()));
        after
    }

    /// The only conflict id in the cache.
    fn the_id(dir: &Path) -> String {
        let mut ids: Vec<String> = std::fs::read_dir(dir.join(".git/rr-cache"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(ids.len(), 1, "{ids:?}");
        ids.remove(0)
    }

    fn write(dir: &Path, name: &str, contents: &[u8]) {
        std::fs::write(dir.join(name), contents).unwrap();
    }

    #[test]
    fn a_file_resolved_by_hand_resolves_the_same_conflict_in_another_one() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        git_any(dir.path(), &["merge", "-q", "feat"]);
        write(dir.path(), "f", b"top\nresolved\n");

        let after = assert_as_git(dir.path(), &[], run);

        assert_eq!(after.3, b"top\nresolved\n");
    }

    #[test]
    fn a_conflict_that_changed_since_the_last_pass_is_recorded_afresh() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        git_any(dir.path(), &["merge", "-q", "feat"]);
        write(
            dir.path(),
            "f",
            b"top\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> feat\n",
        );

        assert_as_git(dir.path(), &[], run);
    }

    #[test]
    fn a_conflict_known_only_by_its_preimage_gets_another_variant() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        git_any(dir.path(), &["merge", "-q", "feat"]);
        std::fs::remove_file(dir.path().join(".git/MERGE_RR")).unwrap();

        let (files, ..) = assert_as_git(dir.path(), &[], run);

        assert!(
            !files.iter().any(|(name, _)| name.contains("thisimage")),
            "{files:?}"
        );
    }

    #[test]
    fn a_staged_conflict_whose_own_resolution_replays_keeps_it() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        record(dir.path(), "top\nresolved\n");
        conflict_without_rerere(dir.path());
        git(dir.path(), &["add", "f", "g"]);
        let id = the_id(dir.path());
        write(
            dir.path(),
            ".git/MERGE_RR",
            format!("{id}\tf\0{id}\tg\0").as_bytes(),
        );

        let (files, ..) = assert_as_git(dir.path(), &[], run);

        assert!(
            files.iter().any(|(name, _)| name.ends_with("/postimage")),
            "{files:?}"
        );
    }

    #[test]
    fn a_staged_file_with_a_broken_conflict_loses_its_preimage() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        git_any(dir.path(), &["merge", "-q", "feat"]);
        write(dir.path(), "f", b"top\n<<<<<<< HEAD\nx\n");
        git(dir.path(), &["add", "f"]);

        assert_as_git(dir.path(), &[], run);
    }

    #[test]
    fn a_resolution_that_no_longer_replays_on_its_own_file_is_dropped() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        record(dir.path(), "TOP\nresolved\n");
        conflict_without_rerere(dir.path());
        write(
            dir.path(),
            "f",
            b"other\n<<<<<<< HEAD\nc\n=======\nb\n>>>>>>> feat\n",
        );
        git(dir.path(), &["add", "f"]);
        let id = the_id(dir.path());
        write(dir.path(), ".git/MERGE_RR", format!("{id}\tf\0").as_bytes());

        assert_as_git(dir.path(), &[], run);
    }

    #[test]
    fn rerere_clear_keeps_a_recorded_resolution() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        record(dir.path(), "top\nresolved\n");
        let id = the_id(dir.path());
        write(dir.path(), ".git/MERGE_RR", format!("{id}\tf\0").as_bytes());

        let (files, session, ..) = assert_as_git(dir.path(), &["clear"], clear);

        // Both variants (one per file when it was recorded) keep their images.
        assert_eq!(files.len(), 4, "{files:?}");
        assert_eq!(session, None);
    }

    #[test]
    fn a_resolution_with_a_nul_byte_isn_t_replayed() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        record(dir.path(), "top\nres\0olved\n");
        conflict_without_rerere(dir.path());

        let after = assert_as_git(dir.path(), &[], run);

        assert!(after.2.starts_with(b"top\n<<<<<<<"));
    }

    #[test]
    fn a_replay_marks_its_postimage_as_used() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        record(dir.path(), "top\nresolved\n");
        conflict_without_rerere(dir.path());
        let postimage = dir
            .path()
            .join(".git/rr-cache")
            .join(the_id(dir.path()))
            .join("postimage");
        let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&postimage)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();

        run(&Repository::open(dir.path()).unwrap());

        assert_eq!(
            std::fs::read(dir.path().join("f")).unwrap(),
            b"top\nresolved\n"
        );
        let used = std::fs::metadata(&postimage).unwrap().modified().unwrap();
        assert!(used > long_ago + std::time::Duration::from_secs(86_400 * 365 * 20));
    }

    #[test]
    fn the_conflict_marker_size_attribute_is_honoured_as_git_honours_it() {
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        write(
            dir.path(),
            ".gitattributes",
            b"f conflict-marker-size=10\ng conflict-marker-size=0\n",
        );
        record(dir.path(), "top\nresolved\n");
        conflict_without_rerere(dir.path());
        assert!(std::fs::read(dir.path().join("f"))
            .unwrap()
            .starts_with(b"top\n<<<<<<<<<< "));

        let after = assert_as_git(dir.path(), &[], run);

        assert_eq!(after.2, b"top\nresolved\n");
        assert_eq!(after.3, b"top\nresolved\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_conflict_whose_folder_can_t_be_made_isn_t_listed() {
        use std::os::unix::fs::PermissionsExt;
        if !test_support::require_tool("git") {
            return;
        }
        let dir = repo();
        conflict_without_rerere(dir.path());
        let cache = dir.path().join(".git/rr-cache");
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o555)).unwrap();

        run(&Repository::open(dir.path()).unwrap());

        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o755)).unwrap();
        let session = std::fs::read(dir.path().join(".git/MERGE_RR")).unwrap_or_default();
        assert_eq!(session, b"");
    }
}
