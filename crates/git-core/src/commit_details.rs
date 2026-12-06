//! What the commit details add to the graph row (#641): the author and the committer with their
//! own times, and the branches and tags that contain the commit.

use std::collections::{BinaryHeap, HashMap, HashSet};
use std::time::{Duration, Instant};

use git2::{BranchType, ObjectType, Oid, ReferenceType, Repository};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CommitDetailsError {
    #[error("failed to read commit details: {0}")]
    Git(#[from] git2::Error),
}

/// A name, an email and a Unix-seconds time, as git records them for the author and the committer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub email: String,
    pub timestamp: i64,
}

/// A git note on the commit (#1277).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitNote {
    /// The notes ref it is in, such as `refs/notes/commits`.
    pub notes_ref: String,
    /// The note's text, without its final newline.
    pub message: String,
}

/// The details of one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDetails {
    pub author: Person,
    pub committer: Person,
    /// Local branches whose tip is the commit or descends from it, sorted.
    pub branches: Vec<String>,
    /// Like `branches`, the remote-tracking branches as `<remote>/<branch>`; symbolic refs
    /// such as `origin/HEAD` are skipped.
    pub remote_branches: Vec<String>,
    /// Tags (lightweight or annotated) whose commit is the commit or descends from it, sorted.
    /// A tag that names no commit (a tree or a blob) is skipped.
    pub tags: Vec<String>,
    /// `false` when `budget` ran out before the walk that checks every branch and tag at once
    /// (#842) was done: the three lists are then empty.
    pub complete: bool,
    /// The commit's notes, in the order `git show` prints them.
    pub notes: Vec<CommitNote>,
    /// The nearest tag before the commit, as `git describe --tags` finds it (#1323); `None`
    /// when no tag is reachable, or when the walk ran out of its budget (`describe_complete`).
    pub describe: Option<Describe>,
    /// `false` when the budget ran out before `describe` was found: it is then `None`.
    pub describe_complete: bool,
}

/// What `git describe --tags --abbrev=7` says about a commit (#1323).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Describe {
    /// The tag's name, without `refs/tags/`.
    pub tag: String,
    /// The commit the tag names (peeled).
    pub tag_commit_id: String,
    /// How many commits the commit has that the tag hasn't; 0 when the tag is on the commit.
    pub distance: u64,
    /// `git describe`'s output: `<tag>-<distance>-g<abbreviated id>`, or the tag alone when the
    /// distance is 0.
    pub text: String,
}

/// The details of `commit_id`. Which refs contain the commit is answered by one walk over the
/// history above it (#842), so an old commit in a long history could take long: the walk
/// stops once `budget` has passed, and `complete` says so. The nearest tag before it
/// ([`describe_until`], #1323) is found with a `budget` of its own.
pub fn commit_details(
    repo: &Repository,
    commit_id: &str,
    budget: Duration,
) -> Result<CommitDetails, CommitDetailsError> {
    let deadline = Instant::now() + budget;
    let mut details = commit_details_until(repo, commit_id, || Instant::now() >= deadline)?;
    // The describe walk gets a budget of its own: it goes down from the commit, the
    // containment walk up from the refs, and either can be the long one.
    let deadline = Instant::now() + budget;
    let (describe, describe_complete) =
        describe_until(repo, commit_id, || Instant::now() >= deadline)?;
    details.describe = describe;
    details.describe_complete = describe_complete;
    Ok(details)
}

/// [`commit_details`] without the describe (`describe` is `None`), with the budget as a check:
/// `spent` is asked once before the walk and once before each commit it hands on, and the walk
/// stops at the first `true`. A test counts the walk's steps with it instead of timing them
/// (#1234).
pub fn commit_details_until(
    repo: &Repository,
    commit_id: &str,
    mut spent: impl FnMut() -> bool,
) -> Result<CommitDetails, CommitDetailsError> {
    let commit = repo.find_commit(Oid::from_str(commit_id)?)?;
    let refs = containment_refs(repo)?;
    let tips: Vec<Oid> = refs.iter().map(|named| named.tip).collect();
    let (branches, remote_branches, tags, complete) =
        match containing_tips(repo, &commit, &tips, &mut spent)? {
            Some(contains) => {
                let mut lists = (Vec::new(), Vec::new(), Vec::new());
                for (named, _) in refs.into_iter().zip(contains).filter(|(_, hit)| *hit) {
                    match named.kind {
                        RefKind::Local => lists.0.push(named.name),
                        RefKind::Remote => lists.1.push(named.name),
                        RefKind::Tag => lists.2.push(named.name),
                    }
                }
                lists.0.sort();
                lists.1.sort();
                lists.2.sort();
                (lists.0, lists.1, lists.2, true)
            }
            None => (Vec::new(), Vec::new(), Vec::new(), false),
        };
    let mailmap = crate::mailmap::Mailmap::load(repo);
    let author = person(&mailmap, &commit, &commit.author());
    let committer = person(&mailmap, &commit, &commit.committer());
    Ok(CommitDetails {
        author,
        committer,
        branches,
        remote_branches,
        tags,
        complete,
        notes: notes(repo, commit.id()),
        describe: None,
        describe_complete: true,
    })
}

/// The nearest tag before `commit_id`, as `git describe --tags --abbrev=7` finds it (#1323),
/// and whether the walk was done: `spent` is asked before each commit the walk visits, and the
/// walk stops at the first `true` with `(None, false)`. A tagged commit needs no walk.
///
/// Follows git's `describe_commit` (builtin/describe.c): every tag under `refs/tags/` names
/// the commit it peels to, an annotated tag winning over a lightweight one on the same commit
/// and of two annotated ones the newer tagger date; the walk goes newest commit date first
/// (ties in the order reached), takes the first [`DESCRIBE_CANDIDATES`] tagged commits it meets
/// as candidates, counts for each how many walked commits it doesn't reach, and picks the
/// fewest (ties: the first met); the count is then finished as git's
/// `finish_depth_computation` does.
pub fn describe_until(
    repo: &Repository,
    commit_id: &str,
    mut spent: impl FnMut() -> bool,
) -> Result<(Option<Describe>, bool), CommitDetailsError> {
    let commit = repo.find_commit(Oid::from_str(commit_id)?)?;
    let names = describe_names(repo)?;
    if let Some(name) = names.commits.get(&commit.id()) {
        return Ok((
            Some(Describe {
                tag: name.name.clone(),
                tag_commit_id: commit.id().to_string(),
                distance: 0,
                text: name.name.clone(),
            }),
            true,
        ));
    }
    if names.commits.is_empty() {
        return Ok((None, true));
    }
    let Some(best) = describe_walk(repo, &commit, &names, &mut spent)? else {
        return Ok((None, false));
    };
    let Some((tag_commit, distance)) = best else {
        return Ok((None, true));
    };
    let name = &names.commits[&tag_commit].name;
    let text = format!(
        "{name}-{distance}-g{}",
        unique_abbreviation(repo, commit.id(), DESCRIBE_ABBREV)
    );
    Ok((
        Some(Describe {
            tag: name.clone(),
            tag_commit_id: tag_commit.to_string(),
            distance,
            text,
        }),
        true,
    ))
}

/// How many tagged commits `git describe` takes as candidates (`--candidates`' default).
const DESCRIBE_CANDIDATES: usize = 10;

/// The app's short SHA length, which `describe`'s abbreviated id starts from (`--abbrev=7`).
const DESCRIBE_ABBREV: usize = 7;

/// The tag `git describe` names a commit by.
struct DescribeName {
    name: String,
    /// git's `prio`: 2 for an annotated tag, 1 for a lightweight one.
    annotated: bool,
    /// An annotated tag's tagger date (0 without a tagger), which breaks a tie between two.
    tagger_time: i64,
}

/// Every commit a tag under `refs/tags/` peels to, with the tag `git describe --tags` picks
/// for it (git's `get_name` and `replace_name`): refs in name order, an annotated tag replacing
/// a lightweight one, and an annotated one replacing another only when its tagger date is newer.
fn describe_names(repo: &Repository) -> Result<DescribeNames, git2::Error> {
    let mut references: Vec<(String, Oid)> = Vec::new();
    for reference in repo.references_glob("refs/tags/*")? {
        let reference = reference?;
        let (Ok(name), Some(target)) = (reference.name(), reference.target()) else {
            continue;
        };
        references.push((name.to_string(), target));
    }
    references.sort();
    let mut names: HashMap<Oid, DescribeName> = HashMap::new();
    let mut peeled_objects: HashSet<Oid> = HashSet::new();
    for (refname, target) in references {
        let Ok(object) = repo.find_object(target, None) else {
            continue;
        };
        let mut peeled = object.clone();
        while let Some(tag) = peeled.as_tag() {
            let Ok(next) = tag.target() else {
                break;
            };
            peeled = next;
        }
        peeled_objects.insert(peeled.id());
        if peeled.kind() != Some(ObjectType::Commit) {
            continue;
        }
        let tag = object.as_tag();
        let annotated = tag.is_some();
        let tagger_time = tag
            .and_then(|tag| tag.tagger())
            .map_or(0, |tagger| tagger.when().seconds());
        let replace = match names.get(&peeled.id()) {
            None => true,
            Some(existing) if !existing.annotated && annotated => true,
            Some(existing) if existing.annotated && annotated => existing.tagger_time < tagger_time,
            Some(_) => false,
        };
        if replace {
            let name = refname["refs/tags/".len()..].to_string();
            names.insert(
                peeled.id(),
                DescribeName {
                    name,
                    annotated,
                    tagger_time,
                },
            );
        }
    }
    Ok(DescribeNames {
        commits: names,
        peeled_objects: peeled_objects.len(),
    })
}

/// The tags [`describe_until`] can name a commit by.
struct DescribeNames {
    /// Each tagged commit with its tag.
    commits: HashMap<Oid, DescribeName>,
    /// How many objects the tags peel to, commits or not: the size of git's `names` map, which
    /// ends the walk once that many candidates are found.
    peeled_objects: usize,
}

/// A max-heap entry of [`describe_walk`]: the newest commit date first, then the earliest
/// queued, as git's date-ordered commit list breaks ties.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct DescribeQueued {
    time: i64,
    queued: std::cmp::Reverse<usize>,
    id: Oid,
}

/// git's `describe_commit` walk from `commit` (untagged): `Some(None)` when no tag is
/// reachable, `None` when `spent` said so first, else the best candidate's commit and depth.
#[allow(clippy::type_complexity)]
fn describe_walk(
    repo: &Repository,
    commit: &git2::Commit<'_>,
    names: &DescribeNames,
    spent: &mut dyn FnMut() -> bool,
) -> Result<Option<Option<(Oid, u64)>>, git2::Error> {
    const SEEN: u32 = 1;
    struct Candidate {
        commit: Oid,
        depth: u64,
        flag_within: u32,
        found_order: usize,
    }
    let mut flags: HashMap<Oid, u32> = HashMap::new();
    let mut queue: BinaryHeap<DescribeQueued> = BinaryHeap::new();
    let mut queued = 0;
    let mut push = |queue: &mut BinaryHeap<DescribeQueued>, time: i64, id: Oid| {
        queue.push(DescribeQueued {
            time,
            queued: std::cmp::Reverse(queued),
            id,
        });
        queued += 1;
    };
    flags.insert(commit.id(), SEEN);
    push(&mut queue, commit.time().seconds(), commit.id());
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut annotated_count = 0;
    let mut seen_commits: u64 = 0;
    let mut gave_up_on: Option<(i64, Oid)> = None;
    while let Some(entry) = queue.pop() {
        if spent() {
            return Ok(None);
        }
        let id = entry.id;
        seen_commits += 1;
        if candidates.len() == DESCRIBE_CANDIDATES || candidates.len() == names.peeled_objects {
            gave_up_on = Some((entry.time, id));
            break;
        }
        if let Some(name) = names.commits.get(&id) {
            {
                let flag_within = 1u32 << (candidates.len() + 1);
                candidates.push(Candidate {
                    commit: id,
                    depth: seen_commits - 1,
                    flag_within,
                    found_order: candidates.len() + 1,
                });
                *flags.entry(id).or_default() |= flag_within;
                if name.annotated {
                    annotated_count += 1;
                }
            }
        }
        let own = flags.get(&id).copied().unwrap_or_default();
        for candidate in &mut candidates {
            if own & candidate.flag_within == 0 {
                candidate.depth += 1;
            }
        }
        // Stop when the last remaining path is already covered by the best candidates.
        if annotated_count > 0 && queue.is_empty() {
            let mut best_depth = u64::MAX;
            let mut best_within = 0;
            for candidate in &candidates {
                if candidate.depth < best_depth {
                    best_depth = candidate.depth;
                    best_within = candidate.flag_within;
                } else if candidate.depth == best_depth {
                    best_within |= candidate.flag_within;
                }
            }
            if own & best_within == best_within {
                break;
            }
        }
        let parents: Vec<(Oid, i64)> = repo
            .find_commit(id)?
            .parents()
            .map(|parent| (parent.id(), parent.time().seconds()))
            .collect();
        for (parent, time) in parents {
            let parent_flags = flags.entry(parent).or_default();
            if *parent_flags & SEEN == 0 {
                push(&mut queue, time, parent);
            }
            *parent_flags |= own;
        }
    }
    if candidates.is_empty() {
        return Ok(Some(None));
    }
    candidates.sort_by_key(|candidate| (candidate.depth, candidate.found_order));
    let best = &mut candidates[0];
    if let Some((time, id)) = gave_up_on {
        push(&mut queue, time, id);
    }
    // git's `finish_depth_computation`: walk on until every queued commit is reached from the
    // best candidate, counting the commits it doesn't reach.
    while let Some(entry) = queue.pop() {
        if spent() {
            return Ok(None);
        }
        let id = entry.id;
        let own = flags.get(&id).copied().unwrap_or_default();
        if own & best.flag_within != 0 {
            let all_within = queue.iter().all(|queued| {
                flags.get(&queued.id).copied().unwrap_or_default() & best.flag_within != 0
            });
            if all_within {
                break;
            }
        } else {
            best.depth += 1;
        }
        let parents: Vec<(Oid, i64)> = repo
            .find_commit(id)?
            .parents()
            .map(|parent| (parent.id(), parent.time().seconds()))
            .collect();
        for (parent, time) in parents {
            let parent_flags = flags.entry(parent).or_default();
            if *parent_flags & SEEN == 0 {
                push(&mut queue, time, parent);
            }
            *parent_flags |= own;
        }
    }
    Ok(Some(Some((best.commit, best.depth))))
}

/// `id`'s shortest abbreviation of at least `min` hex digits that names no other object, as
/// git's `find_unique_abbrev` makes it.
fn unique_abbreviation(repo: &Repository, id: Oid, min: usize) -> String {
    let hex = id.to_string();
    for len in min..hex.len() {
        let prefix = &hex[..len];
        if repo
            .find_object_by_prefix(prefix, None)
            .is_ok_and(|found| found.id() == id)
        {
            return prefix.to_string();
        }
    }
    hex
}

/// The notes on `id` from each ref [`display_notes_refs`] lists.
fn notes(repo: &Repository, id: Oid) -> Vec<CommitNote> {
    display_notes_refs(repo)
        .into_iter()
        .filter_map(|notes_ref| {
            let note = repo.find_note(Some(&notes_ref), id).ok()?;
            let text = crate::message_text::text(note.message_bytes());
            // git prints the note without its final newline.
            let message = text.strip_suffix('\n').unwrap_or(&text).to_string();
            Some(CommitNote { notes_ref, message })
        })
        .collect()
}

/// The notes refs `git show` reads, in its order (`load_display_notes`): `core.notesRef`
/// (`refs/notes/commits` when unset), then every `notes.displayRef` in config order, a glob
/// expanded to the refs it matches (sorted by name), each ref once. The `GIT_NOTES_REF` and
/// `GIT_NOTES_DISPLAY_REF` environment variables are not read.
fn display_notes_refs(repo: &Repository) -> Vec<String> {
    let mut refs = vec![repo
        .note_default_ref()
        .unwrap_or_else(|_| "refs/notes/commits".to_string())];
    let Ok(config) = repo.config().and_then(|mut config| config.snapshot()) else {
        return refs;
    };
    // libgit2 lists a multivar's values in git's order: system, global, then local.
    let mut values: Vec<String> = Vec::new();
    if let Ok(entries) = config.multivar("notes.displayRef", None) {
        entries
            .for_each(|entry| {
                if let Ok(value) = entry.value() {
                    values.push(value.to_string());
                }
            })
            .ok();
    }
    let mut add = |name: String| {
        if !refs.contains(&name) {
            refs.push(name);
        }
    };
    for value in values {
        if value.contains(['?', '*', '[', '\\']) {
            let mut matched: Vec<String> = repo
                .references_glob(&value)
                .map(|found| {
                    found
                        .filter_map(|reference| Some(reference.ok()?.name().ok()?.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            matched.sort();
            matched.into_iter().for_each(&mut add);
        } else {
            add(value);
        }
    }
    refs
}

/// The name and email as `git log` shows them, with `.mailmap` applied (#1275).
fn person(
    mailmap: &crate::mailmap::Mailmap,
    commit: &git2::Commit<'_>,
    signature: &git2::Signature<'_>,
) -> Person {
    let (name, email) = mailmap.identity(commit, signature);
    Person {
        name,
        email,
        timestamp: signature.when().seconds(),
    }
}

#[derive(Clone, Copy)]
enum RefKind {
    Local,
    Remote,
    Tag,
}

/// A ref the details list when it contains the commit, with the commit it names.
struct NamedTip {
    kind: RefKind,
    name: String,
    tip: Oid,
}

/// The local branches, the remote-tracking branches (without symbolic ones such as
/// `origin/HEAD`) and the tags that name a commit, each peeled to that commit.
fn containment_refs(repo: &Repository) -> Result<Vec<NamedTip>, git2::Error> {
    let mut refs = Vec::new();
    for (kind, ref_kind) in [
        (BranchType::Local, RefKind::Local),
        (BranchType::Remote, RefKind::Remote),
    ] {
        let mut names = Vec::new();
        for entry in repo.branches(Some(kind))? {
            let (branch, _) = entry?;
            if branch.get().kind() != Some(ReferenceType::Direct) {
                continue;
            }
            let Ok(Some(name)) = branch.name() else {
                continue;
            };
            let Ok(tip) = branch.get().peel_to_commit() else {
                continue;
            };
            names.push((name.to_string(), tip.id()));
        }
        refs.extend(names.into_iter().map(|(name, tip)| NamedTip {
            kind: ref_kind,
            name,
            tip,
        }));
    }
    let tag_names = repo.tag_names(None)?;
    for name in tag_names.iter() {
        let Ok(Some(name)) = name else {
            continue;
        };
        let Ok(reference) = repo.find_reference(&format!("refs/tags/{name}")) else {
            continue;
        };
        let Ok(tip) = reference.peel_to_commit() else {
            continue;
        };
        refs.push(NamedTip {
            kind: RefKind::Tag,
            name: name.to_string(),
            tip: tip.id(),
        });
    }
    Ok(refs)
}

/// How far before the target's commit time the walk still follows parents: commits dated
/// more than this before it are taken to be older than it, as `git name-rev` does
/// (`CUTOFF_DATE_SLOP`). Only a history whose clock ran back by more than this between the
/// target and a descendant could make a ref that contains the target look like it doesn't.
const CLOCK_SKEW_SLOP: i64 = 24 * 60 * 60;

/// For each of `tips`, whether it is `target` or descends from it; `None` when `spent` said
/// so first.
///
/// One walk for all tips (#842) instead of one reachability walk per tip. Every commit carries
/// the set of tips it is reached from (a bitset, one bit per distinct tip) and hands it on to
/// its parents; the target's set is the answer. The walk goes newest commit first and stops
/// below the target's commit time (less [`CLOCK_SKEW_SLOP`]): a commit older than the target
/// can't descend from it, so a recent target costs a few commits, and an old one the history
/// above it. A commit that gets more tips after it was handed on (a clock that ran back) is
/// handed on again with them, so the order only costs time, never a tip.
pub(crate) fn containing_tips(
    repo: &Repository,
    target: &git2::Commit<'_>,
    tips: &[Oid],
    spent: &mut dyn FnMut() -> bool,
) -> Result<Option<Vec<bool>>, git2::Error> {
    if tips.is_empty() {
        return Ok(Some(Vec::new()));
    }
    if spent() {
        return Ok(None);
    }
    let target_id = target.id();
    let cutoff = target.time().seconds().saturating_sub(CLOCK_SKEW_SLOP);
    // Refs often share a tip: one bit per distinct tip commit.
    let mut bit_of_tip: HashMap<Oid, usize> = HashMap::new();
    let tip_bits: Vec<usize> = tips
        .iter()
        .map(|tip| {
            let next = bit_of_tip.len();
            *bit_of_tip.entry(*tip).or_insert(next)
        })
        .collect();
    let words = bit_of_tip.len().div_ceil(64);

    // The tips not yet handed on, per commit queued, newest first by commit time. An entry is
    // taken when its commit is handed on, so only the walk's frontier is held.
    let mut pending: HashMap<Oid, Vec<u64>> = HashMap::new();
    let mut queue: BinaryHeap<(i64, Oid)> = BinaryHeap::new();
    let mut reached = vec![0u64; words];
    for (&tip, &bit) in &bit_of_tip {
        let time = repo.find_commit(tip)?.time().seconds();
        // The target itself is never older than the cut-off.
        if time < cutoff {
            continue;
        }
        let bits = pending.entry(tip).or_insert_with(|| {
            queue.push((time, tip));
            vec![0; words]
        });
        bits[bit / 64] |= 1 << (bit % 64);
    }
    while let Some((_, oid)) = queue.pop() {
        if spent() {
            return Ok(None);
        }
        let Some(bits) = pending.remove(&oid) else {
            continue;
        };
        if oid == target_id {
            for (word, add) in reached.iter_mut().zip(&bits) {
                *word |= add;
            }
            continue;
        }
        let commit = repo.find_commit(oid)?;
        for parent in commit.parents() {
            let time = parent.time().seconds();
            let id = parent.id();
            if time < cutoff {
                continue;
            }
            let into = pending.entry(id).or_insert_with(|| {
                queue.push((time, id));
                vec![0; words]
            });
            for (word, add) in into.iter_mut().zip(&bits) {
                *word |= add;
            }
        }
    }
    Ok(Some(
        tip_bits
            .into_iter()
            .map(|bit| reached[bit / 64] & (1 << (bit % 64)) != 0)
            .collect(),
    ))
}
