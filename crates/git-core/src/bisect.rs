//! Bisect from the app (#1278). libgit2 has no bisect API, so this module keeps git's own
//! state: the `BISECT_*` files in the worktree's git folder and the per-worktree refs
//! `refs/bisect/<bad>`, `refs/bisect/<good>-<id>` and `refs/bisect/skip-<id>`, written as
//! `git bisect` writes them. A bisect started here continues with `git bisect` in a terminal and
//! the other way round. The commit to test is chosen with git's own algorithm (`bisect.c`).

use std::collections::{HashMap, HashSet};
use std::io::Write;

use git2::{Oid, Repository};
use thiserror::Error;

use crate::branch::BranchError;
use crate::repo::{BisectInfo, BisectProgress};

/// What a commit is marked as, in the session's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BisectMark {
    Good,
    Bad,
    Skip,
}

#[derive(Debug, Error)]
pub enum BisectError {
    #[error("git operation failed: {0}")]
    Git(#[from] git2::Error),
    #[error("A bisect is already running. Reset it first.")]
    AlreadyBisecting,
    #[error("No bisect is running.")]
    NotBisecting,
    #[error("Bisect needs a work tree to check commits out in.")]
    NoWorkTree,
    #[error("There is no commit to bisect yet.")]
    NoCommits,
    #[error("Finish or abort the paused {0} first.")]
    OperationInProgress(&'static str),
    #[error("'{0}' is not a commit.")]
    NotACommit(String),
    #[error(
        "This bisect was started in a terminal with {0}, which Browsitory can't continue. \
         Continue it with git bisect in a terminal, or reset it."
    )]
    TerminalOnly(&'static str),
    #[error(
        "The merge base {base} is {term_bad}. This means the first '{term_good}' commit is \
         between {base} and [{goods}]."
    )]
    BadMergeBase {
        base: String,
        goods: String,
        term_bad: String,
        term_good: String,
    },
    #[error(
        "Some {term_good} commits are not ancestors of the {term_bad} commit, so bisect can't \
         work properly. Maybe you mistook {term_good} and {term_bad} commits?"
    )]
    GoodNotAncestor { term_bad: String, term_good: String },
    #[error("{commit} was both {term_good} and {term_bad}.")]
    BothGoodAndBad {
        commit: String,
        term_bad: String,
        term_good: String,
    },
    #[error(
        "Your local changes would be overwritten by checking out {0}. Commit or stash them first."
    )]
    LocalChanges(String),
    #[error(transparent)]
    Checkout(BranchError),
    #[error("The bisect started from '{0}', which can't be checked out any more.")]
    StartGone(String),
    #[error("could not write the bisect state: {0}")]
    Io(#[from] std::io::Error),
}

/// The files `git bisect reset` removes (`bisect_clean_state`), `BISECT_START` last.
const STATE_FILES: [&str; 9] = [
    "BISECT_HEAD",
    "BISECT_EXPECTED_REV",
    "BISECT_ANCESTORS_OK",
    "BISECT_LOG",
    "BISECT_NAMES",
    "BISECT_RUN",
    "BISECT_TERMS",
    "BISECT_FIRST_PARENT",
    "BISECT_START",
];

/// git's `bisect_start` with `<bad> [<good>]`: records where HEAD is (`BISECT_START`), marks the
/// commits, and checks out the first commit to test once both are known. Refused while a bisect
/// runs, without a work tree or a commit, or while an operation is paused. A start that fails
/// after that leaves no bisect, as git's does; one whose checkout meets local changes writes
/// nothing.
pub fn start(repo: &Repository, bad: &str, good: Option<&str>) -> Result<(), BisectError> {
    if repo.workdir().is_none() {
        return Err(BisectError::NoWorkTree);
    }
    if bisecting(repo) {
        return Err(BisectError::AlreadyBisecting);
    }
    refuse_paused_operation(repo)?;
    let head = match repo.head() {
        Ok(head) => head,
        Err(error) if error.code() == git2::ErrorCode::UnbornBranch => {
            return Err(BisectError::NoCommits)
        }
        Err(error) => return Err(error.into()),
    };
    let started_from = match head
        .name()
        .ok()
        .and_then(|name| name.strip_prefix("refs/heads/"))
    {
        Some(branch) => branch.to_string(),
        _ => head.peel_to_commit()?.id().to_string(),
    };
    let bad = resolve(repo, bad)?;
    let good = good.map(|good| resolve(repo, good)).transpose()?;
    let session = Session {
        terms: Terms::default(),
        bad: Some(bad),
        goods: good.into_iter().collect(),
        skipped: Vec::new(),
        expected: None,
        ancestors_ok: false,
    };
    let outcome = next(repo, &session)?;
    if let Ok(Next::Test { commit, .. }) = &outcome.next {
        check_out(repo, *commit)?;
    }

    let git_dir = repo.path();
    clean_state(repo)?;
    let written = (|| {
        std::fs::write(git_dir.join("BISECT_START"), format!("{started_from}\n"))?;
        std::fs::write(git_dir.join("BISECT_NAMES"), "\n")?;
        let terms = &session.terms;
        write_mark(repo, terms, &terms.bad, bad, false)?;
        if let Some(good) = good {
            write_mark(repo, terms, &terms.good, good, false)?;
        }
        std::fs::write(
            git_dir.join("BISECT_TERMS"),
            format!("{}\n{}\n", terms.bad, terms.good),
        )?;
        let quoted: String = std::iter::once(bad)
            .chain(good)
            .map(|id| format!(" '{id}'"))
            .collect();
        append_log(repo, &format!("git bisect start{quoted}\n"))?;
        finish(repo, &session, outcome)
    })();
    if written.is_err() {
        let _ = clean_state(repo);
    }
    written
}

/// git's `bisect_state`: marks `commit` good, bad or skipped (in the session's terms), then
/// checks out the next commit to test, or records the first bad commit. Unlike git, a mark whose
/// checkout meets local changes records nothing, so the same mark can simply be repeated.
pub fn mark(repo: &Repository, mark: BisectMark, commit: &str) -> Result<(), BisectError> {
    if !bisecting(repo) {
        return Err(BisectError::NotBisecting);
    }
    if let Some(option) = terminal_only(repo) {
        return Err(BisectError::TerminalOnly(option));
    }
    if repo.workdir().is_none() {
        return Err(BisectError::NoWorkTree);
    }
    refuse_paused_operation(repo)?;
    let oid = resolve(repo, commit)?;
    let mut session = Session::load(repo)?;
    let has_terms = !read_file(repo, "BISECT_TERMS").trim().is_empty();
    let term = match mark {
        BisectMark::Bad => session.terms.bad.clone(),
        BisectMark::Good => session.terms.good.clone(),
        BisectMark::Skip => "skip".to_string(),
    };
    match mark {
        BisectMark::Bad => session.bad = Some(oid),
        BisectMark::Good => insert_sorted(&mut session.goods, oid),
        BisectMark::Skip => insert_sorted(&mut session.skipped, oid),
    }
    let unexpected = session.expected.is_some_and(|expected| expected != oid);
    if unexpected {
        session.expected = None;
        session.ancestors_ok = false;
    }
    let outcome = next(repo, &session)?;
    if let Ok(Next::Test { commit, .. }) = &outcome.next {
        check_out(repo, *commit)?;
    }

    if !has_terms && mark != BisectMark::Skip {
        let terms = &session.terms;
        std::fs::write(
            repo.path().join("BISECT_TERMS"),
            format!("{}\n{}\n", terms.bad, terms.good),
        )?;
    }
    write_mark(repo, &session.terms, &term, oid, true)?;
    if unexpected {
        remove_file(repo, "BISECT_ANCESTORS_OK")?;
        remove_file(repo, "BISECT_EXPECTED_REV")?;
    }
    finish(repo, &session, outcome)
}

/// git's `bisect_reset`: back to where the bisect started (the branch, or the commit on a
/// detached HEAD; no checkout for a `--no-checkout` bisect), then removes the bisect's files and
/// refs. A checkout that fails keeps the bisect.
pub fn reset(repo: &Repository) -> Result<(), BisectError> {
    let started_from = read_file(repo, "BISECT_START").trim().to_string();
    if started_from.is_empty() {
        return Err(BisectError::NotBisecting);
    }
    if !repo.path().join("BISECT_HEAD").exists() {
        let branch = format!("refs/heads/{started_from}");
        if repo.find_reference(&branch).is_ok() {
            crate::branch::switch_branch(repo, &started_from).map_err(|error| match error {
                BranchError::LocalChanges(name) => BisectError::LocalChanges(name),
                error => BisectError::Checkout(error),
            })?;
        } else {
            let commit = Oid::from_str(&started_from)
                .ok()
                .filter(|id| repo.find_commit(*id).is_ok())
                .ok_or_else(|| BisectError::StartGone(started_from.clone()))?;
            check_out(repo, commit)?;
        }
    }
    clean_state(repo)
}

/// The bisect in this worktree, as the status strip shows it.
pub(crate) fn info(repo: &Repository) -> Option<BisectInfo> {
    if !repo.path().join("BISECT_LOG").exists() {
        return None;
    }
    let started_from = read_file(repo, "BISECT_START").trim().to_string();
    let terms = Terms::read(repo);
    let session = Session::load(repo).unwrap_or(Session {
        terms: terms.clone(),
        bad: None,
        goods: Vec::new(),
        skipped: Vec::new(),
        expected: None,
        ancestors_ok: false,
    });
    let terminal_only = terminal_only(repo).is_some();
    let mut info = BisectInfo {
        started_from,
        term_bad: terms.bad,
        term_good: terms.good,
        bad: session.bad.map(|id| id.to_string()),
        good: session.goods.iter().map(Oid::to_string).collect(),
        skipped: session.skipped.iter().map(Oid::to_string).collect(),
        first_bad: None,
        possible_first_bad: Vec::new(),
        progress: None,
        terminal_only,
    };
    if terminal_only {
        return Some(info);
    }
    let head = repo.head().ok().and_then(|head| head.target());
    match decided(repo, &session) {
        Some(Next::FirstBad(commit)) => info.first_bad = Some(commit.to_string()),
        Some(Next::OnlySkipped(commits)) => {
            info.possible_first_bad = commits.iter().map(Oid::to_string).collect()
        }
        Some(Next::Test { commit, progress }) if Some(commit) == head => info.progress = progress,
        _ => {}
    }
    Some(info)
}

/// What `session` decides, as `info` reads it on every refresh. The choice costs a walk per merge
/// among the candidates, so the last one is kept, keyed by everything it depends on (the
/// commits themselves never change).
fn decided(repo: &Repository, session: &Session) -> Option<Next> {
    type Key = (
        std::path::PathBuf,
        Option<Oid>,
        Vec<Oid>,
        Vec<Oid>,
        Option<Oid>,
        bool,
    );
    static LAST: std::sync::Mutex<Option<(Key, Next)>> = std::sync::Mutex::new(None);
    let key: Key = (
        repo.path().to_path_buf(),
        session.bad,
        session.goods.clone(),
        session.skipped.clone(),
        session.expected,
        session.ancestors_ok,
    );
    let lock = || LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((cached, next)) = lock().as_ref() {
        if *cached == key {
            return Some(next.clone());
        }
    }
    // Computed without the lock, so other repositories' refreshes don't wait for it.
    let next = next(repo, session).ok()?.next.ok()?;
    *lock() = Some((key, next.clone()));
    Some(next)
}

/// A bisect runs: `BISECT_START` isn't empty (git's `bisect_autostart` check).
fn bisecting(repo: &Repository) -> bool {
    !read_file(repo, "BISECT_START").trim().is_empty()
}

/// The option of a bisect started in a terminal that the app can't continue.
fn terminal_only(repo: &Repository) -> Option<&'static str> {
    if repo.path().join("BISECT_HEAD").exists() {
        Some("--no-checkout")
    } else if repo.path().join("BISECT_FIRST_PARENT").exists() {
        Some("--first-parent")
    } else if !read_file(repo, "BISECT_NAMES").trim().is_empty() {
        Some("paths")
    } else {
        None
    }
}

fn refuse_paused_operation(repo: &Repository) -> Result<(), BisectError> {
    use git2::RepositoryState as S;
    let noun = match repo.state() {
        S::Clean | S::Bisect => return Ok(()),
        S::Merge => "merge",
        S::Revert | S::RevertSequence => "revert",
        S::CherryPick | S::CherryPickSequence => "cherry-pick",
        S::ApplyMailbox | S::ApplyMailboxOrRebase => "git am",
        S::Rebase | S::RebaseInteractive | S::RebaseMerge => "rebase",
    };
    Err(BisectError::OperationInProgress(noun))
}

fn resolve(repo: &Repository, commit: &str) -> Result<Oid, BisectError> {
    repo.revparse_single(commit)
        .and_then(|object| object.peel_to_commit())
        .map(|commit| commit.id())
        .map_err(|_| BisectError::NotACommit(commit.to_string()))
}

fn read_file(repo: &Repository, name: &str) -> String {
    std::fs::read_to_string(repo.path().join(name)).unwrap_or_default()
}

fn remove_file(repo: &Repository, name: &str) -> std::io::Result<()> {
    match std::fs::remove_file(repo.path().join(name)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn insert_sorted(ids: &mut Vec<Oid>, id: Oid) {
    if let Err(at) = ids.binary_search_by_key(&id.to_string(), Oid::to_string) {
        ids.insert(at, id);
    }
}

/// Checks `commit` out detached, with `checkout_commit`'s guards.
fn check_out(repo: &Repository, commit: Oid) -> Result<(), BisectError> {
    crate::branch::checkout_commit(repo, &commit.to_string()).map_err(|error| match error {
        BranchError::Git(error) if error.code() == git2::ErrorCode::Conflict => {
            BisectError::LocalChanges(commit.to_string()[..7].to_string())
        }
        error => BisectError::Checkout(error),
    })
}

/// git's `bisect_clean_state`: every `refs/bisect/*` ref and the bisect's files.
fn clean_state(repo: &Repository) -> Result<(), BisectError> {
    let names: Vec<String> = repo
        .references_glob("refs/bisect/*")?
        .filter_map(|reference| reference.ok()?.name().map(str::to_string).ok())
        .collect();
    for name in names {
        repo.find_reference(&name)?.delete()?;
    }
    for name in STATE_FILES {
        remove_file(repo, name)?;
    }
    Ok(())
}

fn append_log(repo: &Repository, text: &str) -> std::io::Result<()> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(repo.path().join("BISECT_LOG"))?
        .write_all(text.as_bytes())
}

/// git's `%s`: the subject, the first paragraph on one line.
fn subject(repo: &Repository, id: Oid) -> Result<String, BisectError> {
    let commit = repo.find_commit(id)?;
    let summary = commit
        .summary_bytes()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
    Ok(summary.unwrap_or_default())
}

/// git's `bisect_write`: the ref, then `# <term>: [<id>] <subject>`, and unless `start`ing, the
/// command `git bisect <term> <id>`.
fn write_mark(
    repo: &Repository,
    terms: &Terms,
    term: &str,
    id: Oid,
    command: bool,
) -> Result<(), BisectError> {
    let name = if term == terms.bad {
        format!("refs/bisect/{term}")
    } else {
        format!("refs/bisect/{term}-{id}")
    };
    repo.reference(&name, id, true, "bisect")?;
    let mut text = format!("# {term}: [{id}] {}\n", subject(repo, id)?);
    if command {
        text.push_str(&format!("git bisect {term} {id}\n"));
    }
    append_log(repo, &text)?;
    Ok(())
}

/// Writes what the next step leaves: `BISECT_ANCESTORS_OK` once the goods passed git's check,
/// then the commit to test (`BISECT_EXPECTED_REV`), the first bad commit or the possible ones
/// (log lines), or a status line while good or bad is missing.
fn finish(repo: &Repository, session: &Session, outcome: Outcome) -> Result<(), BisectError> {
    if outcome.ancestors_ok && !session.ancestors_ok {
        std::fs::write(repo.path().join("BISECT_ANCESTORS_OK"), "")?;
    }
    let terms = &session.terms;
    match outcome.next? {
        Next::Waiting => {
            let status = match (session.bad, session.goods.len()) {
                (None, 0) => format!(
                    "waiting for both '{}' and '{}' commits",
                    terms.good, terms.bad
                ),
                (None, 1) => format!(
                    "waiting for '{}' commit, 1 '{}' commit known",
                    terms.bad, terms.good
                ),
                (None, count) => format!(
                    "waiting for '{}' commit, {count} '{}' commits known",
                    terms.bad, terms.good
                ),
                (Some(_), _) => format!(
                    "waiting for '{}' commit(s), '{}' commit known",
                    terms.good, terms.bad
                ),
            };
            append_log(repo, &format!("# status: {status}\n"))?;
        }
        Next::Test { commit, .. } => {
            std::fs::write(
                repo.path().join("BISECT_EXPECTED_REV"),
                format!("{commit}\n"),
            )?;
        }
        Next::FirstBad(commit) => {
            let line = format!(
                "# first {} commit: [{commit}] {}\n",
                terms.bad,
                subject(repo, commit)?
            );
            append_log(repo, &line)?;
        }
        Next::OnlySkipped(commits) => {
            let mut text = "# only skipped commits left to test\n".to_string();
            for commit in commits {
                text.push_str(&format!(
                    "# possible first {} commit: [{commit}] {}\n",
                    terms.bad,
                    subject(repo, commit)?
                ));
            }
            append_log(repo, &text)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct Terms {
    bad: String,
    good: String,
}

impl Default for Terms {
    fn default() -> Self {
        Terms {
            bad: "bad".to_string(),
            good: "good".to_string(),
        }
    }
}

impl Terms {
    /// git's `read_bisect_terms`: the first two lines of `BISECT_TERMS`, else bad/good.
    fn read(repo: &Repository) -> Terms {
        match std::fs::read_to_string(repo.path().join("BISECT_TERMS")) {
            Ok(text) if !text.trim().is_empty() => {
                let mut lines = text.lines();
                Terms {
                    bad: lines.next().unwrap_or_default().to_string(),
                    good: lines.next().unwrap_or_default().to_string(),
                }
            }
            _ => Terms::default(),
        }
    }
}

/// The marks and files `bisect_next_all` reads.
struct Session {
    terms: Terms,
    bad: Option<Oid>,
    /// By ref name, as git reads them.
    goods: Vec<Oid>,
    skipped: Vec<Oid>,
    expected: Option<Oid>,
    ancestors_ok: bool,
}

impl Session {
    fn load(repo: &Repository) -> Result<Session, BisectError> {
        let terms = Terms::read(repo);
        let good_prefix = format!("{}-", terms.good);
        let mut refs: Vec<(String, Oid)> = Vec::new();
        for reference in repo.references_glob("refs/bisect/*")? {
            let reference = reference?;
            let (Ok(name), Ok(resolved)) = (reference.name(), reference.resolve()) else {
                continue;
            };
            if let Some(id) = resolved.target() {
                refs.push((name.trim_start_matches("refs/bisect/").to_string(), id));
            }
        }
        refs.sort();
        let mut session = Session {
            terms,
            bad: None,
            goods: Vec::new(),
            skipped: Vec::new(),
            expected: read_file(repo, "BISECT_EXPECTED_REV").trim().parse().ok(),
            ancestors_ok: repo.path().join("BISECT_ANCESTORS_OK").is_file(),
        };
        for (name, id) in refs {
            if name == session.terms.bad {
                session.bad = Some(id);
            } else if name.starts_with(&good_prefix) {
                session.goods.push(id);
            } else if name.starts_with("skip-") {
                session.skipped.push(id);
            }
        }
        Ok(session)
    }
}

/// What `bisect_next_all` decides.
#[derive(Debug, Clone)]
enum Next {
    /// Good or bad isn't known yet.
    Waiting,
    /// Check out `commit`; `progress` is what git prints for it (none for a merge base).
    Test {
        commit: Oid,
        progress: Option<BisectProgress>,
    },
    FirstBad(Oid),
    /// Only skipped commits are left: the possible first bad commits, newest first.
    OnlySkipped(Vec<Oid>),
}

struct Outcome {
    /// git's goods-are-ancestors check passed (`BISECT_ANCESTORS_OK`).
    ancestors_ok: bool,
    next: Result<Next, BisectError>,
}

/// git's `bisect_next_all` on `session`, without writing anything.
fn next(repo: &Repository, session: &Session) -> Result<Outcome, git2::Error> {
    let (Some(bad), false) = (session.bad, session.goods.is_empty()) else {
        return Ok(Outcome {
            ancestors_ok: session.ancestors_ok,
            next: Ok(Next::Waiting),
        });
    };
    let terms = &session.terms;
    let fail = |error| Outcome {
        ancestors_ok: false,
        next: Err(error),
    };
    // git's `check_good_are_ancestors_of_bad`.
    if !session.ancestors_ok {
        let mut not_ancestor = false;
        for good in &session.goods {
            if *good != bad && !repo.graph_descendant_of(bad, *good)? {
                not_ancestor = true;
            }
        }
        if not_ancestor {
            for base in merge_bases(repo, bad, &session.goods)? {
                if base == bad {
                    return Ok(fail(if session.expected == Some(bad) {
                        BisectError::BadMergeBase {
                            base: bad.to_string(),
                            goods: joined(&session.goods),
                            term_bad: terms.bad.clone(),
                            term_good: terms.good.clone(),
                        }
                    } else {
                        BisectError::GoodNotAncestor {
                            term_bad: terms.bad.clone(),
                            term_good: terms.good.clone(),
                        }
                    }));
                }
                if session.goods.contains(&base) || session.skipped.contains(&base) {
                    continue;
                }
                return Ok(Outcome {
                    ancestors_ok: false,
                    next: Ok(Next::Test {
                        commit: base,
                        progress: None,
                    }),
                });
            }
        }
    }
    let outcome = |next| Outcome {
        ancestors_ok: true,
        next,
    };
    let candidates = candidates(repo, bad, &session.goods)?;
    if candidates.is_empty() {
        return Ok(outcome(Err(BisectError::BothGoodAndBad {
            commit: bad.to_string(),
            term_bad: terms.bad.clone(),
            term_good: terms.good.clone(),
        })));
    }
    let skipped: HashSet<Oid> = session.skipped.iter().copied().collect();
    let all = candidates.len() as i64;
    let (list, reaches) = find_bisection(repo, &candidates, !skipped.is_empty())?;
    let (chosen, tried) = managed_skipped(&list, &skipped, bad);
    let Some(chosen) = chosen else {
        return Ok(outcome(Ok(Next::OnlySkipped(possible(
            repo,
            bad,
            &session.goods,
        )?))));
    };
    if chosen == bad {
        return Ok(outcome(Ok(if tried {
            Next::OnlySkipped(possible(repo, bad, &session.goods)?)
        } else {
            Next::FirstBad(bad)
        })));
    }
    Ok(outcome(Ok(Next::Test {
        commit: chosen,
        progress: Some(BisectProgress {
            revisions_left: (all - reaches - 1).max(0) as u32,
            steps: estimate_bisect_steps(all) as u32,
        }),
    })))
}

fn joined(ids: &[Oid]) -> String {
    ids.iter().map(Oid::to_string).collect::<Vec<_>>().join(" ")
}

/// The merge bases of `bad` with any of `goods`, without one that is an ancestor of another
/// (git's `get_merge_bases_many`), newest first.
fn merge_bases(repo: &Repository, bad: Oid, goods: &[Oid]) -> Result<Vec<Oid>, git2::Error> {
    let mut bases: Vec<Oid> = Vec::new();
    for good in goods {
        match repo.merge_bases(bad, *good) {
            Ok(found) => {
                for base in found.iter() {
                    if !bases.contains(base) {
                        bases.push(*base);
                    }
                }
            }
            Err(error) if error.code() == git2::ErrorCode::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let mut reduced = Vec::new();
    for base in &bases {
        let mut redundant = false;
        for other in &bases {
            if other != base && repo.graph_descendant_of(*other, *base)? {
                redundant = true;
            }
        }
        if !redundant {
            reduced.push(*base);
        }
    }
    let mut dated = Vec::new();
    for base in reduced {
        dated.push((repo.find_commit(base)?.time().seconds(), base));
    }
    dated.sort_by_key(|(seconds, _)| std::cmp::Reverse(*seconds));
    Ok(dated.into_iter().map(|(_, base)| base).collect())
}

/// The commits reachable from `bad` and from no good, newest commit time first: the order of
/// git's limited revision walk.
fn candidates(repo: &Repository, bad: Oid, goods: &[Oid]) -> Result<Vec<Oid>, git2::Error> {
    let mut walk = repo.revwalk()?;
    walk.set_sorting(git2::Sort::TIME)?;
    walk.push(bad)?;
    for good in goods {
        walk.hide(*good)?;
    }
    walk.collect()
}

/// The possible first bad commits git lists when only skipped ones are left: every candidate.
fn possible(repo: &Repository, bad: Oid, goods: &[Oid]) -> Result<Vec<Oid>, git2::Error> {
    candidates(repo, bad, goods)
}

/// git's `find_bisection` over `candidates` (newest first): the best commit (`all` false), or
/// every commit sorted by distance (`all`, when commits are skipped), with the weight git
/// reports as reached by the first.
fn find_bisection(
    repo: &Repository,
    candidates: &[Oid],
    all: bool,
) -> Result<(Vec<Oid>, i64), git2::Error> {
    // git reverses the walk's list: oldest first.
    let list: Vec<Oid> = candidates.iter().rev().copied().collect();
    let index: HashMap<Oid, usize> = list.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut parents: Vec<Vec<usize>> = Vec::with_capacity(list.len());
    for id in &list {
        let commit = repo.find_commit(*id)?;
        parents.push(
            commit
                .parent_ids()
                .filter_map(|parent| index.get(&parent).copied())
                .collect(),
        );
    }
    let nr = list.len() as i64;
    let weights = match do_find_bisection(&parents, nr, all) {
        Ok(halfway) => return Ok((vec![list[halfway.0]], halfway.1)),
        Err(weights) => weights,
    };
    let distance = |i: usize| weights[i].min(nr - weights[i]);
    if !all {
        let mut best = 0;
        let mut best_distance = -1;
        for i in 0..list.len() {
            if distance(i) > best_distance {
                best = i;
                best_distance = distance(i);
            }
        }
        return Ok((vec![list[best]], weights[best]));
    }
    let mut order: Vec<usize> = (0..list.len()).collect();
    order.sort_by(|a, b| {
        distance(*b)
            .cmp(&distance(*a))
            .then_with(|| list[*a].as_bytes().cmp(list[*b].as_bytes()))
    });
    let reaches = weights[order[0]];
    Ok((order.into_iter().map(|i| list[i]).collect(), reaches))
}

/// git's `do_find_bisection` over the commits' candidate parents (oldest first): `Ok` with a
/// commit found halfway and its weight (only when not `all`), else `Err` with every weight (the
/// number of candidates each reaches, itself included).
// Indexed as git walks its list: a weight set in one step is read by later ones.
#[allow(clippy::needless_range_loop)]
fn do_find_bisection(parents: &[Vec<usize>], nr: i64, all: bool) -> Result<(usize, i64), Vec<i64>> {
    let mut weight: Vec<i64> = parents
        .iter()
        .map(|parents| match parents.len() {
            0 => 1,
            1 => -1,
            _ => -2,
        })
        .collect();
    // Merges: count what they reach the expensive way.
    for i in 0..parents.len() {
        if weight[i] != -2 {
            continue;
        }
        weight[i] = reach(parents, i);
        if !all && approx_halfway(weight[i], nr) {
            return Ok((i, weight[i]));
        }
    }
    // Single-parent commits: one more than their parent. git passes over its list until every
    // commit is counted; passing until one pass counts nothing more is the same, and ends even
    // where a parent is missing.
    loop {
        let mut counted = false;
        for i in 0..parents.len() {
            if weight[i] >= 0 {
                continue;
            }
            let Some(parent) = parents[i].iter().find(|parent| weight[**parent] >= 0) else {
                continue;
            };
            weight[i] = weight[*parent] + 1;
            counted = true;
            if !all && approx_halfway(weight[i], nr) {
                return Ok((i, weight[i]));
            }
        }
        if !counted {
            return Err(weight);
        }
    }
}

/// How many candidates `from` reaches, itself included (git's `count_distance`).
fn reach(parents: &[Vec<usize>], from: usize) -> i64 {
    let mut seen = vec![false; parents.len()];
    let mut stack = vec![from];
    let mut count = 0;
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        count += 1;
        stack.extend(parents[i].iter().copied());
    }
    count
}

/// git's `approx_halfway`.
fn approx_halfway(weight: i64, nr: i64) -> bool {
    let diff = 2 * weight - nr;
    (-1..=1).contains(&diff) || diff.abs() < nr / 1024
}

/// git's `managed_skipped`: the first of `list` unless it is skipped; then a commit away from it
/// (`skip_away`). Also whether skipped commits were passed over (git's `tried` list). `None`
/// when every commit is skipped.
fn managed_skipped(list: &[Oid], skipped: &HashSet<Oid>, bad: Oid) -> (Option<Oid>, bool) {
    if skipped.is_empty() || !skipped.contains(&list[0]) {
        return (Some(list[0]), false);
    }
    let filtered: Vec<Oid> = list
        .iter()
        .filter(|id| !skipped.contains(id))
        .copied()
        .collect();
    if filtered.is_empty() {
        return (None, true);
    }
    let count = filtered.len() as i64;
    let prn = i64::from(get_prn(count as u32));
    let index = (count * prn / PRN_MODULO) * sqrti(prn) / sqrti(PRN_MODULO);
    let chosen = match usize::try_from(index).ok().filter(|i| *i < filtered.len()) {
        Some(i) if filtered[i] != bad => filtered[i],
        Some(i) if i > 0 => filtered[i - 1],
        _ => filtered[0],
    };
    (Some(chosen), true)
}

const PRN_MODULO: i64 = 32768;

/// git's `get_prn`.
fn get_prn(count: u32) -> u32 {
    let count = count.wrapping_mul(1_103_515_245).wrapping_add(12345);
    (count / 65536) % PRN_MODULO as u32
}

/// git's `sqrti`, in `float` as git computes it.
fn sqrti(value: i64) -> i64 {
    if value == 0 {
        return 0;
    }
    let val = value as f32;
    let mut x = val;
    // git loops until it converges, which takes under 20 steps for any count; the bound only
    // keeps a broken computation from spinning forever.
    for _ in 0..64 {
        let y = (x + val / x) / 2.0;
        let d = (y - x).abs();
        x = y;
        if d < 0.5 {
            break;
        }
    }
    x as i64
}

/// git's `estimate_bisect_steps`.
fn estimate_bisect_steps(all: i64) -> i64 {
    if all < 3 {
        return 0;
    }
    let n = 63 - i64::from(all.leading_zeros());
    let e = 1 << n;
    let x = all - e;
    if e < 3 * x {
        n
    } else {
        n - 1
    }
}
