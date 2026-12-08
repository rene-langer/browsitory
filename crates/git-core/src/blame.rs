//! Blame (#839): the commit that last changed each line of a file, the way `git blame` assigns
//! them. libgit2 has a blame (`git_blame_file`), but it diffs both commits' whole trees at every
//! commit of history, about a minute on a 130k-commit repository where git needs a second
//! (libgit2/libgit2#7472 is the upstream fix, unreleased). This one walks history with file
//! history's top-down path comparison ([`parent_path_entries`]), which reads about one root tree
//! per commit and nothing below a folder whose id didn't change, and diffs blobs only where the
//! file changed:
//!
//! - Every line still to be explained sits with a "suspect": a commit and the file's path and
//!   line number there. It starts with the blamed commit.
//! - Suspects are taken in topological order (children before parents). If a parent has the
//!   identical file, all the suspect's lines pass to the first such parent. Otherwise, for each
//!   parent in order that has the file (at the same path, or under the name libgit2's rename
//!   detection finds), the lines a zero-context diff of the two versions leaves unchanged pass to
//!   that parent; a parent with the same version as an earlier one is skipped. The lines left
//!   belong to the suspect's commit, and so do all of a root commit's.
//!
//! As in libgit2 and git (without `-M`/`-C`), lines moved or copied within or between files
//! aren't followed.
//!
//! Commits listed in the files `blame.ignoreRevsFile` names (#1301) are skipped as
//! `git blame --ignore-revs-file` skips them: the lines such a commit changed pass to its first
//! parent that has the file too, each to a line of the parent's version of the same diff hunk,
//! so the parent's line it most resembles, in order (see [`match_ignored`]). A line with
//! nothing to pass to stays with the ignored commit. The matching is this module's own, not a
//! port of git's; it agrees with git on reformatted lines and on lines a commit only added.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use git2::{DiffOptions, Oid, Patch, Repository, Sort};
use thiserror::Error;

use crate::history::{parent_path_entries, path_entries, rename_source, PathEntries};
use crate::line_history::line_count;

/// The largest file blame reads (#1158), the diff's limit: a bigger one is
/// [`BlameError::TooLarge`], judged from the object header, so nothing of it is read.
pub const BLAME_SIZE_LIMIT: u64 = crate::diff::DIFF_SIZE_LIMIT;

const MIB: u64 = 1024 * 1024;

#[derive(Debug, Error)]
pub enum BlameError {
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
    /// The file is over the size limit (#1158); `size` is its size in bytes.
    #[error(
        "This file is {:.1} MB, over the {} MB blame limit, so it isn't blamed.",
        *size as f64 / MIB as f64,
        limit / MIB
    )]
    TooLarge { size: u64, limit: u64 },
    /// The file is binary (#1158): it has no lines to blame.
    #[error("This file is binary, so it has no line-by-line blame.")]
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameLine {
    pub line_number: usize, // 1-indexed, matching git2's own blame line numbering
    pub content: String,
    pub commit_id: String,
    pub short_id: String,
    pub author_name: String,
    pub timestamp: i64, // Unix seconds, UTC — matches GraphCommit's existing convention
    /// The line's number (1-based) in its commit's version of the file.
    pub orig_line_number: usize,
    /// The file before the line's commit (#1302): its first parent and the file's path there,
    /// as `git blame --porcelain`'s `previous`. `None` when the commit added the file.
    pub previous: Option<BlamePrevious>,
    /// The line's commit is a shallow boundary (#1319): it has no parents here because they
    /// aren't downloaded, so the line may be older than it (`git blame`'s `boundary`).
    pub boundary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlamePrevious {
    pub commit_id: String,
    pub path: String,
}

fn resolve_commit_id(repo: &Repository, commit_id: &str) -> Result<Oid, BlameError> {
    if commit_id == "HEAD" {
        Ok(repo.head()?.peel_to_commit()?.id())
    } else {
        Ok(repo.revparse_single(commit_id)?.peel_to_commit()?.id())
    }
}

/// Each line of `path` as it is at `commit_id`, with the commit that last changed it. A file over
/// [`BLAME_SIZE_LIMIT`] or a binary file is refused.
pub fn blame_file(
    repo: &Repository,
    commit_id: &str,
    path: &str,
) -> Result<Vec<BlameLine>, BlameError> {
    blame_file_limited(repo, commit_id, path, BLAME_SIZE_LIMIT)
}

/// [`blame_file`] with a size limit other than [`BLAME_SIZE_LIMIT`]: a test seam, so tests need
/// no 20 MB files.
#[doc(hidden)]
pub fn blame_file_limited(
    repo: &Repository,
    commit_id: &str,
    path: &str,
    limit: u64,
) -> Result<Vec<BlameLine>, BlameError> {
    let oid = resolve_commit_id(repo, commit_id)?;
    let commit = repo.find_commit(oid)?;

    let entry = commit.tree()?.get_path(Path::new(path))?;
    let (size, _) = repo.odb()?.read_header(entry.id())?;
    let size = size as u64;
    if size > limit {
        return Err(BlameError::TooLarge { size, limit });
    }
    let blob = entry.to_object(repo)?.peel_to_blob()?;
    if blob.is_binary() {
        return Err(BlameError::Binary);
    }
    let content = String::from_utf8_lossy(blob.content()).into_owned();
    let ignored = ignored_revisions(repo);
    let (owners, paths) = line_owners(repo, oid, path, &ignored)?;
    let mailmap = crate::mailmap::Mailmap::load(repo);
    let shallow = crate::graph::shallow_commits(repo);

    let mut commits: HashMap<Oid, (String, String, i64)> = HashMap::new();
    let mut previous: HashMap<(Oid, usize), Option<BlamePrevious>> = HashMap::new();
    let mut lines = Vec::new();
    // `.lines()` drops a trailing empty "line" after a final `\n`, matching how the file
    // actually renders — a file ending in a newline has no dangling blank final line.
    for (index, line_content) in content.lines().enumerate() {
        let line_number = index + 1;
        // Both count lines the same way, so every line has an owner.
        let Owner {
            commit: owner,
            line: orig_line_number,
            path: path_index,
        } = owners[index];
        if let Entry::Vacant(slot) = previous.entry((owner, path_index)) {
            slot.insert(file_before(repo, owner, &paths[path_index])?);
        }
        if let Entry::Vacant(slot) = commits.entry(owner) {
            let commit = repo.find_commit(owner)?;
            let author = commit.author();
            slot.insert((
                owner.to_string(),
                mailmap.identity(&commit, &author).0,
                author.when().seconds(),
            ));
        }
        let (full_id, author_name, timestamp) = &commits[&owner];
        lines.push(BlameLine {
            line_number,
            content: line_content.to_string(),
            commit_id: full_id.clone(),
            short_id: full_id[..7].to_string(),
            author_name: author_name.clone(),
            timestamp: *timestamp,
            orig_line_number,
            previous: previous[&(owner, path_index)].clone(),
            boundary: shallow.contains(&owner),
        });
    }

    Ok(lines)
}

/// The file before `commit` changed it at `path`: its first parent and the file's path there,
/// the same path or the one libgit2's rename detection finds. `None` for a root commit and
/// where the commit added the file.
fn file_before(
    repo: &Repository,
    commit: Oid,
    path: &str,
) -> Result<Option<BlamePrevious>, git2::Error> {
    let commit = repo.find_commit(commit)?;
    let Ok(parent) = commit.parent(0) else {
        return Ok(None);
    };
    let parent_tree = parent.tree()?;
    let at_path = parent_tree
        .get_path(Path::new(path))
        .is_ok_and(|entry| entry.kind() == Some(git2::ObjectType::Blob));
    let parent_path = if at_path {
        Some(path.to_string())
    } else {
        rename_source(repo, &parent_tree, &commit.tree()?, path)?
    };
    Ok(parent_path.map(|path| BlamePrevious {
        commit_id: parent.id().to_string(),
        path,
    }))
}

/// The commits the files `blame.ignoreRevsFile` names list (#1301), as `git blame` reads them:
/// every value counts, a relative path is read from the top of the work tree, `~/` is the home
/// folder and a `:(optional)` prefix is dropped. A missing or unreadable file is skipped, where
/// git stops with an error unless the path is `:(optional)`: a global setting must not break
/// blame in every repository without the file. In a file, `#`
/// starts a comment and each other line is a full object name, peeled to its commit; a line
/// that isn't one is skipped, where git stops with an error. An empty value drops nothing:
/// git's docs say it resets the list, but git sorts the values, so it comes first.
pub fn ignored_revisions(repo: &Repository) -> HashSet<Oid> {
    let mut ignored = HashSet::new();
    let Ok(config) =
        crate::remote_url_includes::config(repo).and_then(|mut config| config.snapshot())
    else {
        return ignored;
    };
    let mut values: Vec<String> = Vec::new();
    if let Ok(entries) = config.multivar("blame.ignoreRevsFile", None) {
        entries
            .for_each(|entry| {
                if let Ok(value) = entry.value() {
                    values.push(value.to_string());
                }
            })
            .ok();
    }
    let base = repo.workdir().unwrap_or_else(|| repo.path());
    for value in values.iter().filter(|value| !value.is_empty()) {
        let value = value.strip_prefix(":(optional)").unwrap_or(value);
        // An absolute path replaces `base` in `join`.
        let Ok(text) = std::fs::read(base.join(crate::signing::expand_tilde(value))) else {
            continue;
        };
        for line in String::from_utf8_lossy(&text).lines() {
            let name = line.split('#').next().unwrap_or_default().trim();
            // `Oid::from_str` would also take a shortened name.
            if name.len() != 40 {
                continue;
            }
            let commit = Oid::from_str(name)
                .ok()
                .and_then(|oid| repo.find_object(oid, None).ok())
                .and_then(|object| object.peel_to_commit().ok());
            if let Some(commit) = commit {
                ignored.insert(commit.id());
            }
        }
    }
    ignored
}

/// Lines of a suspect: each line's number in the suspect's version (1-based) and its index in
/// the blamed file.
type Lines = Vec<(usize, usize)>;

/// Lines of the file still to be explained at one commit: the path there, its tree entries, and
/// for each line its number in this commit's version (1-based) and its index in the blamed file.
struct Suspect {
    path: String,
    entries: PathEntries,
    lines: Vec<(usize, usize)>,
}

/// The commit that last changed a line, the line's number in that commit's version (1-based)
/// and the file's path there (an index into [`line_owners`]' paths).
#[derive(Debug, Clone, Copy)]
struct Owner {
    commit: Oid,
    line: usize,
    path: usize,
}

/// The owner of each line of `path` as it is in `start` (one per line, in order), and the
/// paths the owners name. See the module docs.
fn line_owners(
    repo: &Repository,
    start: Oid,
    path: &str,
    ignored: &HashSet<Oid>,
) -> Result<(Vec<Owner>, Vec<String>), git2::Error> {
    let mut paths = vec![path.to_string()];
    let Some(entries) = path_entries(repo, repo.find_commit(start)?.tree_id(), path)? else {
        return Ok((Vec::new(), paths));
    };
    let count = line_count(repo.find_blob(entries.blob().0)?.content());
    let mut owners: Vec<Owner> = (1..=count)
        .map(|line| Owner {
            commit: start,
            line,
            path: 0,
        })
        .collect();
    if count == 0 {
        return Ok((owners, paths));
    }

    let mut walk = repo.revwalk()?;
    // Topological: every child passes its lines on before the walk reaches the parent.
    walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME)?;
    walk.push(start)?;
    let mut suspects: HashMap<Oid, Vec<Suspect>> = HashMap::from([(
        start,
        vec![Suspect {
            path: path.to_string(),
            entries,
            lines: (1..=count).map(|n| (n, n - 1)).collect(),
        }],
    )]);
    for oid in walk {
        if suspects.is_empty() {
            break;
        }
        let oid = oid?;
        let Some(at_commit) = suspects.remove(&oid) else {
            continue;
        };
        let commit = repo.find_commit(oid)?;
        for suspect in at_commit {
            let path = match paths.iter().position(|known| *known == suspect.path) {
                Some(index) => index,
                None => {
                    paths.push(suspect.path.clone());
                    paths.len() - 1
                }
            };
            let ignore = ignored.contains(&oid);
            let left = pass_to_parents(repo, &commit, suspect, ignore, &mut suspects)?;
            for (line, index) in left {
                owners[index] = Owner {
                    commit: oid,
                    line,
                    path,
                };
            }
        }
    }
    Ok((owners, paths))
}

/// Passes `suspect`'s lines that `commit`'s parents explain on to them; returns the rest. With
/// `ignore`, the lines `commit` changed go on to its first parent with the file as well, where
/// [`match_ignored`] finds them a line.
fn pass_to_parents(
    repo: &Repository,
    commit: &git2::Commit,
    suspect: Suspect,
    ignore: bool,
    suspects: &mut HashMap<Oid, Vec<Suspect>>,
) -> Result<Vec<(usize, usize)>, git2::Error> {
    let blob_id = suspect.entries.blob().0;
    let mut origins: Vec<(Oid, String, PathEntries)> = Vec::new();
    for parent in commit.parents() {
        let found =
            match parent_path_entries(repo, parent.tree_id(), &suspect.entries, &suspect.path)? {
                Some(entries) => Some((suspect.path.clone(), entries)),
                None => {
                    let parent_tree = parent.tree()?;
                    match rename_source(repo, &parent_tree, &commit.tree()?, &suspect.path)? {
                        Some(source) => path_entries(repo, parent_tree.id(), &source)?
                            .map(|entries| (source, entries)),
                        None => None,
                    }
                }
            };
        let Some((parent_path, parent_entries)) = found else {
            continue;
        };
        if parent_entries.blob().0 == blob_id {
            // The parent has this very version: every line comes from there.
            add_suspect(
                suspects,
                parent.id(),
                parent_path,
                parent_entries,
                suspect.lines,
            );
            return Ok(Vec::new());
        }
        if origins
            .iter()
            .all(|(_, _, seen)| seen.blob().0 != parent_entries.blob().0)
        {
            origins.push((parent.id(), parent_path, parent_entries));
        }
    }

    let mut left = suspect.lines;
    if origins.is_empty() {
        return Ok(left);
    }
    let new = repo.find_blob(blob_id)?;
    let mut first = None;
    for (parent, parent_path, parent_entries) in origins {
        if left.is_empty() {
            break;
        }
        let old = repo.find_blob(parent_entries.blob().0)?;
        let hunks = changed_hunks(old.content(), new.content())?;
        let (passed, kept) = split_unchanged(&hunks, left);
        left = kept;
        if !passed.is_empty() {
            add_suspect(
                suspects,
                parent,
                parent_path.clone(),
                parent_entries.clone(),
                passed,
            );
        }
        if ignore && first.is_none() {
            first = Some((parent, parent_path, parent_entries, old, hunks));
        }
    }
    if let Some((parent, parent_path, parent_entries, old, hunks)) = first {
        let (passed, kept) = match_ignored(&hunks, old.content(), new.content(), left);
        left = kept;
        if !passed.is_empty() {
            add_suspect(suspects, parent, parent_path, parent_entries, passed);
        }
    }
    Ok(left)
}

/// Hunks bigger than this many (old × new) line pairs are matched by position alone, so an
/// ignored commit that rewrote a huge file costs no quadratic work.
const MATCH_LIMIT: usize = 1_000_000;

/// For an ignored commit (#1301): splits `lines` (changed lines in the new version, with their
/// blamed-file index) into those given a line of the old version, renumbered to it, and the
/// rest. Within each hunk, new and old lines are paired in order so that the pairs' summed
/// [`similarity`] is greatest; a new line left unpaired takes the old line at its own offset in
/// the hunk when that one is unpaired and keeps the order. A line with no such old line, such
/// as one of a hunk's added lines that resemble none of its removed ones, is kept.
fn match_ignored(hunks: &[Hunk], old: &[u8], new: &[u8], mut lines: Lines) -> (Lines, Lines) {
    lines.sort_unstable();
    let old_lines: Vec<&[u8]> = old.split_inclusive(|&b| b == b'\n').collect();
    let new_lines: Vec<&[u8]> = new.split_inclusive(|&b| b == b'\n').collect();
    let (mut passed, mut kept) = (Vec::new(), Vec::new());
    let mut hunk_index = 0;
    // The pairing of the current hunk, by offset in its new lines.
    let mut pairing: Option<(usize, Vec<Option<usize>>)> = None;
    for (line, index) in lines {
        hunk_index += hunks[hunk_index..]
            .iter()
            .take_while(|h| h.new_start + h.new_lines <= line)
            .count();
        // The hunk ends after `line`; it holds `line` when it starts at or before it (and so
        // has new lines).
        let Some(hunk) = hunks.get(hunk_index).filter(|h| h.new_start <= line) else {
            kept.push((line, index));
            continue;
        };
        if pairing.as_ref().is_none_or(|(at, _)| *at != hunk_index) {
            // Hunk numbers are 1-based; an empty side has none of its lines in range.
            let range = |lines: &[&[u8]], start: usize, count: usize| -> Vec<Vec<u16>> {
                (start.saturating_sub(1)..start.saturating_sub(1) + count)
                    .map(|n| fingerprint(lines.get(n).copied().unwrap_or_default()))
                    .collect()
            };
            let olds = range(&old_lines, hunk.old_start, hunk.old_lines);
            let news = range(&new_lines, hunk.new_start, hunk.new_lines);
            pairing = Some((hunk_index, pair_lines(&olds, &news)));
        }
        let (_, pairs) = pairing.as_ref().expect("set above");
        match pairs[line - hunk.new_start] {
            Some(offset) => passed.push((hunk.old_start + offset, index)),
            None => kept.push((line, index)),
        }
    }
    (passed, kept)
}

/// For each of `news` (in order), the offset in `olds` it is paired with, if any. See
/// [`match_ignored`].
fn pair_lines(olds: &[Vec<u16>], news: &[Vec<u16>]) -> Vec<Option<usize>> {
    let (n, m) = (news.len(), olds.len());
    let mut pairs = vec![None; n];
    if m == 0 {
        return pairs;
    }
    if n.saturating_mul(m) <= MATCH_LIMIT {
        let sim = |i: usize, j: usize| similarity(&news[i], &olds[j]);
        // best[i][j]: the greatest summed similarity pairing the first i new lines with the
        // first j old lines.
        let width = m + 1;
        let mut best = vec![0usize; (n + 1) * width];
        for i in 1..=n {
            for j in 1..=m {
                // A pair of no similarity adds nothing: the table never decreases along a row,
                // so skipping a line is at least as good, and the walk back skips such pairs.
                let pair = best[(i - 1) * width + j - 1] + sim(i - 1, j - 1);
                best[i * width + j] = best[(i - 1) * width + j]
                    .max(best[i * width + j - 1])
                    .max(pair);
            }
        }
        let (mut i, mut j) = (n, m);
        // Each step leaves a row or a column: at most n + m of them.
        for _ in 0..n + m {
            if i == 0 || j == 0 {
                break;
            }
            let s = sim(i - 1, j - 1);
            if s > 0 && best[i * width + j] == best[(i - 1) * width + j - 1] + s {
                pairs[i - 1] = Some(j - 1);
                i -= 1;
                j -= 1;
            } else if best[i * width + j] == best[(i - 1) * width + j] {
                i -= 1;
            } else {
                j -= 1;
            }
        }
    }
    let paired_old: Vec<bool> = (0..m).map(|j| pairs.contains(&Some(j))).collect();
    for k in 0..n.min(m) {
        if pairs[k].is_some() || paired_old[k] {
            continue;
        }
        let before_ok = pairs[..k].iter().flatten().all(|&j| j < k);
        let after_ok = pairs[k + 1..].iter().flatten().all(|&j| j > k);
        if before_ok && after_ok {
            pairs[k] = Some(k);
        }
    }
    pairs
}

/// A line's pairs of neighbouring bytes, ASCII lowercased, leaving out pairs with whitespace
/// (the line end included), sorted: lines that differ only in spacing or case share them all.
fn fingerprint(line: &[u8]) -> Vec<u16> {
    let mut pairs: Vec<u16> = line
        .windows(2)
        .filter(|pair| !pair[0].is_ascii_whitespace() && !pair[1].is_ascii_whitespace())
        .map(|pair| {
            u16::from(pair[0].to_ascii_lowercase()) << 8 | u16::from(pair[1].to_ascii_lowercase())
        })
        .collect();
    pairs.sort_unstable();
    pairs
}

/// How many byte pairs two [`fingerprint`]s share, each pair as often as both have it.
fn similarity(a: &[u16], b: &[u16]) -> usize {
    let (mut i, mut j, mut shared) = (0, 0, 0);
    // Each step moves past a pair of one of the two: at most both lengths of them.
    for _ in 0..a.len() + b.len() {
        if i >= a.len() || j >= b.len() {
            break;
        }
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                i += 1;
                j += 1;
            }
        }
    }
    shared
}

fn add_suspect(
    suspects: &mut HashMap<Oid, Vec<Suspect>>,
    commit: Oid,
    path: String,
    entries: PathEntries,
    lines: Vec<(usize, usize)>,
) {
    let at_commit = suspects.entry(commit).or_default();
    match at_commit.iter_mut().find(|s| s.path == path) {
        Some(existing) => existing.lines.extend(lines),
        None => at_commit.push(Suspect {
            path,
            entries,
            lines,
        }),
    }
}

/// One hunk of a zero-context diff, in libgit2's numbering (see `line_history`'s `Hunk`).
#[derive(Debug, Clone, Copy)]
struct Hunk {
    old_start: usize,
    old_lines: usize,
    new_start: usize,
    new_lines: usize,
}

/// The hunks of a zero-context diff from `old` to `new`, both read as text, after trimming
/// their common tail as libgit2's and git's blame do (it decides where an ambiguous change,
/// such as one of two equal lines, lands).
fn changed_hunks(old: &[u8], new: &[u8]) -> Result<Vec<Hunk>, git2::Error> {
    let (old, new) = trim_common_tail(old, new);
    let mut opts = DiffOptions::new();
    opts.context_lines(0).interhunk_lines(0).force_text(true);
    let patch = Patch::from_buffers(old, None, new, None, Some(&mut opts))?;
    (0..patch.num_hunks())
        .map(|index| {
            let (hunk, _) = patch.hunk(index)?;
            Ok(Hunk {
                old_start: hunk.old_start() as usize,
                old_lines: hunk.old_lines() as usize,
                new_start: hunk.new_start() as usize,
                new_lines: hunk.new_lines() as usize,
            })
        })
        .collect()
}

/// Drops the 1 KiB blocks both versions end with, then gives back the dropped part up to and
/// including its first newline, or all of it without one (xdiff's `trim_common_tail`, which
/// blame applies before diffing).
fn trim_common_tail<'a>(old: &'a [u8], new: &'a [u8]) -> (&'a [u8], &'a [u8]) {
    const BLOCK: usize = 1024;
    let smaller = old.len().min(new.len());
    let mut trimmed = 0;
    while trimmed + BLOCK <= smaller
        && old[old.len() - trimmed - BLOCK..old.len() - trimmed]
            == new[new.len() - trimmed - BLOCK..new.len() - trimmed]
    {
        trimmed += BLOCK;
    }
    let tail = &old[old.len() - trimmed..];
    let recovered = tail
        .iter()
        .position(|&b| b == b'\n')
        .map_or(trimmed, |newline| newline + 1);
    (
        &old[..old.len() - trimmed + recovered],
        &new[..new.len() - trimmed + recovered],
    )
}

/// Splits `lines` (line numbers in the new version, with their blamed-file index) into those
/// the diff leaves unchanged, renumbered to the old version, and those it changed.
fn split_unchanged(hunks: &[Hunk], mut lines: Lines) -> (Lines, Lines) {
    lines.sort_unstable();
    let (mut passed, mut kept) = (Vec::new(), Vec::new());
    // Lines added minus lines removed by the hunks wholly before the current line.
    let mut shift: isize = 0;
    let mut next = 0;
    for (line, index) in lines {
        while let Some(hunk) = hunks.get(next) {
            // A pure deletion (no new lines) sits after new line `new_start`.
            let before = if hunk.new_lines == 0 {
                hunk.new_start < line
            } else {
                hunk.new_start + hunk.new_lines - 1 < line
            };
            if !before {
                break;
            }
            shift += hunk.new_lines as isize - hunk.old_lines as isize;
            next += 1;
        }
        let changed = hunks.get(next).is_some_and(|hunk| {
            hunk.new_lines > 0 && hunk.new_start <= line && line < hunk.new_start + hunk.new_lines
        });
        if changed {
            kept.push((line, index));
        } else {
            passed.push(((line as isize - shift) as usize, index));
        }
    }
    (passed, kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prints(lines: &[&str]) -> Vec<Vec<u16>> {
        lines
            .iter()
            .map(|line| fingerprint(line.as_bytes()))
            .collect()
    }

    #[test]
    fn a_new_line_pairs_with_the_old_line_it_resembles_past_an_unlike_one() {
        // `X` matches the second old line; `Y` resembles nothing and has no free old line at its
        // offset.
        let pairs = pair_lines(
            &prints(&["zzz", "foo(alpha)"]),
            &prints(&["foo( alpha )", "qqq"]),
        );
        assert_eq!(pairs, [Some(1), None]);
    }

    #[test]
    fn pairs_skip_old_lines_on_both_sides_of_a_match() {
        let pairs = pair_lines(
            &prints(&["zzz", "foo(alpha)", "www", "bar(beta)"]),
            &prints(&["foo( alpha )", "bar( beta )"]),
        );
        assert_eq!(pairs, [Some(1), Some(3)]);
    }

    #[test]
    fn lines_without_pairs_go_by_position_while_the_order_holds() {
        // No byte pairs to compare: by position.
        assert_eq!(
            pair_lines(&prints(&["a", "b"]), &prints(&["a ", "b "])),
            [Some(0), Some(1)]
        );
        // The second new line is paired with the first old line, so the first can't take it.
        assert_eq!(
            pair_lines(
                &prints(&["foo(alpha)", "x"]),
                &prints(&["y", "foo( alpha )"])
            ),
            [None, Some(0)]
        );
    }

    /// The greatest summed similarity of any order-keeping pairing of `news` with `olds`.
    fn best_sum(olds: &[Vec<u16>], news: &[Vec<u16>]) -> usize {
        let Some((first, rest)) = news.split_first() else {
            return 0;
        };
        let skip = best_sum(olds, rest);
        (0..olds.len())
            .map(|j| similarity(first, &olds[j]) + best_sum(&olds[j + 1..], rest))
            .fold(skip, usize::max)
    }

    #[test]
    fn the_pairing_has_the_greatest_summed_similarity_of_any_in_order() {
        const WORDS: [&str; 6] = ["foo", "bar", "bazz", "qux", "alpha", "beta"];
        // A fixed pseudo-random sequence, so every run checks the same cases.
        fn next(state: &mut u32, bound: usize) -> usize {
            *state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (*state >> 16) as usize % bound
        }
        fn lines(state: &mut u32, count: usize) -> Vec<Vec<u16>> {
            (0..count)
                .map(|_| {
                    let words = 1 + next(state, 2);
                    let line: Vec<&str> = (0..words)
                        .map(|_| WORDS[next(state, WORDS.len())])
                        .collect();
                    fingerprint(line.join(" ").as_bytes())
                })
                .collect()
        }
        let mut state: u32 = 12345;
        for _ in 0..300 {
            let old_count = 1 + next(&mut state, 4);
            let olds = lines(&mut state, old_count);
            let new_count = 1 + next(&mut state, 4);
            let news = lines(&mut state, new_count);

            let pairs = pair_lines(&olds, &news);

            let sum: usize = pairs
                .iter()
                .enumerate()
                .filter_map(|(i, pair)| pair.map(|j| similarity(&news[i], &olds[j])))
                .sum();
            assert_eq!(sum, best_sum(&olds, &news), "{pairs:?}");
            let paired: Vec<usize> = pairs.iter().flatten().copied().collect();
            assert!(paired.windows(2).all(|w| w[0] < w[1]), "{pairs:?}");
        }
    }

    #[test]
    fn a_byte_next_to_whitespace_makes_no_pair() {
        assert_eq!(similarity(&fingerprint(b"a b"), &fingerprint(b"a c")), 0);
        // Both bytes of a pair count, the first as much as the second.
        assert_eq!(similarity(&fingerprint(b"ab"), &fingerprint(b"cb")), 0);
        assert_eq!(similarity(&fingerprint(b"ab"), &fingerprint(b"ac")), 0);
        assert!(fingerprint(b" a ").is_empty());
    }

    /// A line goes by position when every pair after it is further down the old lines.
    #[test]
    fn a_line_before_a_pair_takes_the_old_line_at_its_place() {
        assert_eq!(
            pair_lines(
                &prints(&["x", "y", "foo(alpha)"]),
                &prints(&["q", "foo( alpha )"])
            ),
            [Some(0), Some(2)]
        );
    }

    /// A pair of no similarity is no pair: the first new line takes the old one by position.
    #[test]
    fn lines_that_share_nothing_are_not_paired_by_similarity() {
        assert_eq!(
            pair_lines(&prints(&["zzz"]), &prints(&["qqq", "www"])),
            [Some(0), None]
        );
    }

    #[test]
    fn a_huge_hunk_goes_by_position_only() {
        let olds = vec![fingerprint(b"other"); 1001];
        let mut news = vec![fingerprint(b"zzzz"); 1000];
        news[0] = fingerprint(b"other line");
        let pairs = pair_lines(&olds, &news);
        // Similarity would pair the first new line with some old line; position pairs each with
        // its own offset.
        assert!(pairs.iter().enumerate().all(|(k, pair)| *pair == Some(k)));
    }

    #[test]
    fn similarity_counts_each_shared_pair_as_often_as_both_have_it() {
        assert_eq!(similarity(&fingerprint(b"abab"), &fingerprint(b"ab")), 1);
        assert_eq!(similarity(&fingerprint(b"abab"), &fingerprint(b"abab")), 3);
        assert_eq!(similarity(&fingerprint(b"a b"), &fingerprint(b"ab")), 0);
        assert_eq!(similarity(&fingerprint(b"AB"), &fingerprint(b"ab")), 1);
        // Pairs only one of the two has, before and after the shared one, on either side.
        assert_eq!(similarity(&fingerprint(b"aa zz"), &fingerprint(b"zz")), 1);
        assert_eq!(
            similarity(&fingerprint(b"zz"), &fingerprint(b"aa zz yy")),
            1
        );
    }

    #[test]
    fn a_line_outside_every_hunk_is_kept() {
        let hunks = [Hunk {
            old_start: 2,
            old_lines: 1,
            new_start: 5,
            new_lines: 1,
        }];
        let (passed, kept) =
            match_ignored(&hunks, b"a\nb\n", b"1\n2\n3\n4\nb \n", vec![(1, 0), (6, 1)]);
        assert!(passed.is_empty());
        assert_eq!(kept, [(1, 0), (6, 1)]);
    }

    #[test]
    fn a_common_tail_under_a_block_is_kept() {
        assert_eq!(
            trim_common_tail(b"a\nsame\n", b"b\nsame\n"),
            (&b"a\nsame\n"[..], &b"b\nsame\n"[..])
        );
    }

    #[test]
    fn whole_common_blocks_are_trimmed_back_to_the_first_newline_in_them() {
        // 410 lines of 5 bytes: two 1 KiB blocks of it are common to both versions.
        let tail = "line\n".repeat(410);
        let old = format!("A\n{tail}");
        let new = format!("B\nB\n{tail}");

        let (old, new) = trim_common_tail(old.as_bytes(), new.as_bytes());

        // The trimmed part starts 2 bytes into the tail, at "ne\n": its first newline is kept.
        assert_eq!(old, b"A\nline\n");
        assert_eq!(new, b"B\nB\nline\n");
    }

    #[test]
    fn a_tail_that_differs_in_its_last_block_is_kept() {
        let tail = "line\n".repeat(410);
        let old = format!("A\n{tail}x");
        let new = format!("B\n{tail}y");

        let (trimmed_old, trimmed_new) = trim_common_tail(old.as_bytes(), new.as_bytes());

        assert_eq!(trimmed_old, old.as_bytes());
        assert_eq!(trimmed_new, new.as_bytes());
    }

    #[test]
    fn a_common_block_without_a_newline_is_given_back_whole() {
        // xdiff gives the trimmed blocks back up to their first newline; with none, all of it.
        let tail = "x".repeat(1024);
        let old = format!("A\n{tail}");
        let new = format!("B\n{tail}");

        let (trimmed_old, trimmed_new) = trim_common_tail(old.as_bytes(), new.as_bytes());

        assert_eq!(trimmed_old, old.as_bytes());
        assert_eq!(trimmed_new, new.as_bytes());
    }
}
