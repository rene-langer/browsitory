//! Bisect from the app (#1278). Each test runs the app's start, mark and reset on one copy of a
//! repository and `git bisect` on a twin, and compares what both leave on disk: the `BISECT_*`
//! files, the log (without git's `# status:` lines), `refs/bisect/*`, HEAD and the work tree.
//! Others hand a bisect between the app and the git CLI, both ways.
mod common;

use std::collections::BTreeMap;
use std::path::Path;

use git2::{Oid, Repository};
use git_core::bisect::{self, BisectError, BisectMark};
use git_core::repo::{head_info, BisectInfo, BisectProgress};
use tempfile::TempDir;
use test_support::git;

/// A commit whose tree holds only `f` = "<message>\n", so every checkout changes the work tree,
/// committed at `seconds`. Distinct times keep git's and libgit2's date order the same.
fn commit(repo: &Repository, parents: &[Oid], message: &str, seconds: i64) -> Oid {
    let blob = repo.blob(format!("{message}\n").as_bytes()).unwrap();
    let mut builder = repo.treebuilder(None).unwrap();
    builder.insert("f", blob, 0o100644).unwrap();
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let time = git2::Time::new(seconds, 0);
    let sig = git2::Signature::new("Test User", "test@example.com", &time).unwrap();
    let parents: Vec<git2::Commit> = parents
        .iter()
        .map(|id| repo.find_commit(*id).unwrap())
        .collect();
    let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
    repo.commit(
        None,
        &sig,
        &sig,
        &format!("{message}\n"),
        &tree,
        &parent_refs,
    )
    .unwrap()
}

type Shape = &'static [(&'static str, &'static [&'static str])];

/// c1 … c8, one after the other.
const LINEAR: Shape = &[
    ("c1", &[]),
    ("c2", &["c1"]),
    ("c3", &["c2"]),
    ("c4", &["c3"]),
    ("c5", &["c4"]),
    ("c6", &["c5"]),
    ("c7", &["c6"]),
    ("c8", &["c7"]),
];

/// A main line `r a1 a2 a3 m1 a5 m2 a7 m3 a8` with three side branches merged into it: `b1 b2`
/// from a1 (into m1), `c1 c2` from m1 (into m2), `d1` from a2 (into m3).
const MERGES: Shape = &[
    ("r", &[]),
    ("a1", &["r"]),
    ("b1", &["a1"]),
    ("a2", &["a1"]),
    ("b2", &["b1"]),
    ("a3", &["a2"]),
    ("m1", &["a3", "b2"]),
    ("c1", &["m1"]),
    ("a5", &["m1"]),
    ("c2", &["c1"]),
    ("m2", &["a5", "c2"]),
    ("d1", &["a2"]),
    ("a7", &["m2"]),
    ("m3", &["a7", "d1"]),
    ("a8", &["m3"]),
];

/// Two lines from `r`: main `a1 a2 a3 a4` and `side` `s1 s2`, never merged.
const FORKED: Shape = &[
    ("r", &[]),
    ("a1", &["r"]),
    ("s1", &["r"]),
    ("a2", &["a1"]),
    ("s2", &["s1"]),
    ("a3", &["a2"]),
    ("a4", &["a3"]),
];

/// The repository of `shape`, `main` at its last commit and checked out.
fn history(shape: Shape) -> (TempDir, Repository, BTreeMap<String, Oid>) {
    let (dir, repo) = common::init_repo();
    let mut ids = BTreeMap::new();
    let mut last = None;
    for (i, (name, parents)) in shape.iter().enumerate() {
        let parents: Vec<Oid> = parents.iter().map(|parent| ids[*parent]).collect();
        let id = commit(&repo, &parents, name, 1_700_000_000 + 60 * i as i64);
        ids.insert(name.to_string(), id);
        last = Some(id);
    }
    repo.reference("refs/heads/main", last.unwrap(), true, "test")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    (dir, repo, ids)
}

fn id(ids: &BTreeMap<String, Oid>, name: &str) -> String {
    ids[name].to_string()
}

/// Everything a bisect leaves on disk, as both sides are compared.
#[derive(Debug, PartialEq)]
struct State {
    files: BTreeMap<&'static str, Option<String>>,
    /// `BISECT_LOG` without git's `# status:` lines, whose wording differs between git versions,
    /// and without the quotes newer git versions put around the term in `# first 'bad' commit`
    /// and `# possible first 'bad' commit` (older ones write `# first bad commit`).
    log: Option<Vec<String>>,
    refs: String,
    head: String,
    head_ref: String,
    status: String,
}

fn git_text(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git(dir, args).stdout).unwrap()
}

fn state(dir: &Path) -> State {
    let git_dir = dir.join(".git");
    let read = |name: &str| std::fs::read_to_string(git_dir.join(name)).ok();
    let files = [
        "BISECT_START",
        "BISECT_TERMS",
        "BISECT_NAMES",
        "BISECT_EXPECTED_REV",
        "BISECT_ANCESTORS_OK",
        "BISECT_FIRST_PARENT",
        "BISECT_HEAD",
        "BISECT_RUN",
    ]
    .into_iter()
    .map(|name| (name, read(name)))
    .collect();
    let log = read("BISECT_LOG").map(|text| {
        text.lines()
            .filter(|line| !line.starts_with("# status:"))
            .map(|line| {
                if line.starts_with("# first ") || line.starts_with("# possible first ") {
                    line.replacen('\'', "", 2)
                } else {
                    line.to_string()
                }
            })
            .collect()
    });
    State {
        files,
        log,
        refs: git_text(
            dir,
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/bisect",
            ],
        ),
        head: git_text(dir, &["rev-parse", "HEAD"]),
        head_ref: git_text(dir, &["symbolic-ref", "-q", "HEAD"]),
        status: git_text(dir, &["status", "--porcelain"]),
    }
}

/// `git bisect <args>` on `dir`; its exit code is not checked (git ends "only skipped commits
/// left" with 2, a refused mark with 1).
fn git_bisect(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut full = vec!["bisect"];
    full.extend_from_slice(args);
    git(dir, &full)
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// What git printed as "Bisecting: N revisions left to test after this (roughly M steps)".
fn git_progress(output: &str) -> Option<BisectProgress> {
    let line = output
        .lines()
        .find(|line| line.starts_with("Bisecting: ") && line.contains("left to test"))?;
    let words: Vec<&str> = line.split_whitespace().collect();
    let roughly = words.iter().position(|word| *word == "(roughly")?;
    Some(BisectProgress {
        revisions_left: words[1].parse().unwrap(),
        steps: words[roughly + 1].parse().unwrap(),
    })
}

/// git's "<id> is the first bad commit" (newer versions: "first 'bad' commit").
fn first_bad_line(line: &str) -> bool {
    line.ends_with(" is the first bad commit") || line.ends_with(" is the first 'bad' commit")
}

fn bisect_info(repo: &Repository) -> BisectInfo {
    head_info(repo).unwrap().bisect.expect("a bisect runs")
}

/// How a bisect ended.
#[derive(Debug, PartialEq)]
enum End {
    FirstBad(String),
    OnlySkipped,
}

fn git_term(mark: BisectMark) -> &'static str {
    match mark {
        BisectMark::Good => "good",
        BisectMark::Bad => "bad",
        BisectMark::Skip => "skip",
    }
}

/// Bisects with `bad` and `goods` in the app and with `git bisect start <bad> <goods>` on a
/// twin, answering each commit to test with `answer` (its name), and compares after every step
/// what both left on disk, and the app's `head_info` with what git printed. Returns the commits
/// tested, by name, and how the bisect ended.
fn bisect_both(
    shape: Shape,
    bad: &str,
    goods: &[&str],
    answer: impl Fn(&Repository, &BTreeMap<String, Oid>, &str) -> BisectMark,
) -> (Vec<String>, End) {
    let (dir, repo, ids) = history(shape);
    let (twin_dir, _twin) = common::twin(dir.path());
    let names: BTreeMap<String, String> = ids
        .iter()
        .map(|(name, id)| (id.to_string(), name.clone()))
        .collect();
    let good_ids: Vec<String> = goods.iter().map(|good| id(&ids, good)).collect();
    // The app starts with one good commit, so the twin marks any further ones after its start too.
    let mut start = vec![id(&ids, bad)];
    start.extend(good_ids.first().cloned());
    let start_args: Vec<&str> = std::iter::once("start")
        .chain(start.iter().map(String::as_str))
        .collect();

    bisect::start(&repo, &start[0], good_ids.first().map(String::as_str)).unwrap();
    let mut output = stdout(&git_bisect(twin_dir.path(), &start_args));
    for good in good_ids.iter().skip(1) {
        bisect::mark(&repo, BisectMark::Good, good).unwrap();
        output = stdout(&git_bisect(twin_dir.path(), &["good", good]));
    }
    let mut tested = Vec::new();
    for _ in 0..40 {
        assert_eq!(
            state(dir.path()),
            state(twin_dir.path()),
            "after testing {tested:?}"
        );
        let info = bisect_info(&repo);
        if let Some(line) = output.lines().find(|line| first_bad_line(line)) {
            let first = line.split_whitespace().next().unwrap().to_string();
            assert_eq!(info.first_bad.as_deref(), Some(first.as_str()));
            assert!(info.possible_first_bad.is_empty());
            assert_eq!(info.progress, None);
            return (tested, End::FirstBad(names[&first].clone()));
        }
        if output.contains("There are only 'skip'ped commits left to test.") {
            let listed: Vec<String> = state(twin_dir.path())
                .log
                .unwrap()
                .iter()
                .filter_map(|line| line.strip_prefix("# possible first bad commit: ["))
                .map(|rest| rest[..40].to_string())
                .collect();
            assert!(!listed.is_empty());
            assert_eq!(info.possible_first_bad, listed);
            assert_eq!(info.first_bad, None);
            assert_eq!(info.progress, None);
            return (tested, End::OnlySkipped);
        }
        assert_eq!(info.first_bad, None, "after testing {tested:?}");
        assert!(info.possible_first_bad.is_empty());
        assert_eq!(
            info.progress,
            git_progress(&output),
            "after testing {tested:?}: git said {output}"
        );
        let head = common::head_id(&repo).to_string();
        let name = names[&head].clone();
        let mark = answer(&repo, &ids, &name);
        tested.push(name);
        bisect::mark(&repo, mark, &head).unwrap();
        output = stdout(&git_bisect(twin_dir.path(), &[git_term(mark)]));
    }
    panic!("no end after testing {tested:?}");
}

/// The answer of a bisect for a bug brought in by `culprit`: bad from it on.
fn bad_from(
    culprit: &'static str,
) -> impl Fn(&Repository, &BTreeMap<String, Oid>, &str) -> BisectMark {
    move |repo, ids, tested| {
        let (tested, culprit) = (ids[tested], ids[culprit]);
        if tested == culprit || repo.graph_descendant_of(tested, culprit).unwrap() {
            BisectMark::Bad
        } else {
            BisectMark::Good
        }
    }
}

/// `bad_from(culprit)`, but the commits in `skipped` are skipped.
fn bad_from_skipping(
    culprit: &'static str,
    skipped: &'static [&'static str],
) -> impl Fn(&Repository, &BTreeMap<String, Oid>, &str) -> BisectMark {
    let answer = bad_from(culprit);
    move |repo, ids, tested| {
        if skipped.contains(&tested) {
            BisectMark::Skip
        } else {
            answer(repo, ids, tested)
        }
    }
}

#[test]
fn a_linear_bisect_tests_the_commits_git_tests() {
    if !test_support::require_tool("git") {
        return;
    }
    for culprit in ["c2", "c3", "c4", "c5", "c6", "c7", "c8"] {
        let (tested, end) = bisect_both(LINEAR, "c8", &["c1"], bad_from(culprit));
        assert_eq!(end, End::FirstBad(culprit.to_string()), "tested {tested:?}");
    }
}

#[test]
fn a_bisect_through_merges_tests_the_commits_git_tests() {
    if !test_support::require_tool("git") {
        return;
    }
    let culprits = MERGES
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| *name != "r");
    for culprit in culprits {
        let (tested, end) = bisect_both(MERGES, "a8", &["r"], bad_from(culprit));
        assert_eq!(end, End::FirstBad(culprit.to_string()), "tested {tested:?}");
    }
}

/// git's `skip_away` moves away from a skipped commit by its own pseudo-random rule; the app
/// follows it.
#[test]
fn skipped_commits_are_passed_over_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (tested, end) = bisect_both(LINEAR, "c8", &["c1"], bad_from_skipping("c6", &["c4"]));
    assert_eq!(tested.first().map(String::as_str), Some("c4"));
    assert_eq!(end, End::FirstBad("c6".to_string()));

    for culprit in ["a3", "m1", "c2", "a7", "d1"] {
        bisect_both(
            MERGES,
            "a8",
            &["r"],
            bad_from_skipping(culprit, &["a3", "m1", "c1", "m2", "a5"]),
        );
    }
}

#[test]
fn only_skipped_commits_left_lists_the_possible_first_bad_commits() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_tested, end) = bisect_both(
        LINEAR,
        "c8",
        &["c1"],
        bad_from_skipping("c6", &["c4", "c5", "c6", "c3"]),
    );
    assert_eq!(end, End::OnlySkipped);
}

/// A good commit that isn't an ancestor of the bad one: git tests their merge base first.
#[test]
fn a_merge_base_is_tested_first_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (tested, end) = bisect_both(FORKED, "a4", &["s2"], bad_from("a2"));
    assert_eq!(tested.first().map(String::as_str), Some("r"));
    assert_eq!(end, End::FirstBad("a2".to_string()));
}

/// The app's start with a bad commit only, then a good mark, write what `git bisect start
/// <bad>` and `git bisect good <good>` write; the start waits for a good commit, HEAD stays.
#[test]
fn starting_with_a_bad_commit_waits_for_a_good_one() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let (twin_dir, _twin) = common::twin(dir.path());

    bisect::start(&repo, &id(&ids, "c8"), None).unwrap();
    git_bisect(twin_dir.path(), &["start", &id(&ids, "c8")]);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
    let info = bisect_info(&repo);
    assert_eq!(
        info,
        BisectInfo {
            started_from: "main".to_string(),
            term_bad: "bad".to_string(),
            term_good: "good".to_string(),
            bad: Some(id(&ids, "c8")),
            good: Vec::new(),
            skipped: Vec::new(),
            first_bad: None,
            possible_first_bad: Vec::new(),
            progress: None,
            terminal_only: false,
        }
    );
    assert_eq!(repo.head().unwrap().name().unwrap(), "refs/heads/main");

    bisect::mark(&repo, BisectMark::Good, &id(&ids, "c1")).unwrap();
    let output = stdout(&git_bisect(twin_dir.path(), &["good", &id(&ids, "c1")]));
    assert_eq!(state(dir.path()), state(twin_dir.path()));
    let info = bisect_info(&repo);
    assert_eq!(info.good, vec![id(&ids, "c1")]);
    assert_eq!(info.progress, git_progress(&output));
    assert!(info.progress.is_some());
}

/// A bisect started in the app is continued with `git bisect good/bad` and ended with
/// `git bisect reset`; its log replays with `git bisect replay`.
#[test]
fn a_bisect_started_in_the_app_continues_and_resets_in_a_terminal() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let (twin_dir, _twin) = common::twin(dir.path());
    bisect::start(&repo, &id(&ids, "c8"), Some(&id(&ids, "c1"))).unwrap();
    let head = common::head_id(&repo);
    bisect::mark(&repo, BisectMark::Good, &head.to_string()).unwrap();

    // The app's log replays in git to the same state.
    let log = dir.path().join(".git/BISECT_LOG");
    let replay = git_bisect(twin_dir.path(), &["replay", log.to_str().unwrap()]);
    assert!(replay.status.success(), "{replay:?}");
    assert_eq!(state(dir.path()), state(twin_dir.path()));

    let answer = bad_from("c6");
    let mut found = None;
    for _ in 0..10 {
        let head = git_text(dir.path(), &["rev-parse", "HEAD"]);
        let name = ids
            .iter()
            .find(|(_, id)| id.to_string() == head.trim())
            .map(|(name, _)| name.clone())
            .unwrap();
        let output = stdout(&git_bisect(
            dir.path(),
            &[git_term(answer(&repo, &ids, &name))],
        ));
        if let Some(line) = output.lines().find(|line| first_bad_line(line)) {
            found = Some(line.split_whitespace().next().unwrap().to_string());
            break;
        }
    }
    assert_eq!(found, Some(id(&ids, "c6")));
    assert_eq!(bisect_info(&repo).first_bad, Some(id(&ids, "c6")));

    let reset = git_bisect(dir.path(), &["reset"]);
    assert!(reset.status.success(), "{reset:?}");
    let after = state(dir.path());
    assert_eq!(after.head_ref, "refs/heads/main\n");
    assert_eq!(after.refs, "");
    assert_eq!(after.log, None);
    assert!(after.files.values().all(Option::is_none), "{after:?}");
    assert_eq!(head_info(&repo).unwrap().bisect, None);
}

/// A bisect started with `git bisect start; bad; good <c1>` is continued and reset in the app,
/// and leaves what git leaves doing the same on a twin.
#[test]
fn a_bisect_started_in_a_terminal_continues_and_resets_in_the_app() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let (twin_dir, _twin) = common::twin(dir.path());
    for side in [dir.path(), twin_dir.path()] {
        git_bisect(side, &["start"]);
        git_bisect(side, &["bad"]);
        git_bisect(side, &["good", &id(&ids, "c1")]);
    }
    let repo = Repository::open(repo.path()).unwrap();

    let answer = bad_from("c3");
    for _ in 0..10 {
        if bisect_info(&repo).first_bad.is_some() {
            break;
        }
        let head = common::head_id(&repo).to_string();
        let name = ids
            .iter()
            .find(|(_, id)| id.to_string() == head)
            .map(|(name, _)| name.clone())
            .unwrap();
        let mark = answer(&repo, &ids, &name);
        bisect::mark(&repo, mark, &head).unwrap();
        git_bisect(twin_dir.path(), &[git_term(mark)]);
        assert_eq!(state(dir.path()), state(twin_dir.path()));
    }
    assert_eq!(bisect_info(&repo).first_bad, Some(id(&ids, "c3")));

    bisect::reset(&repo).unwrap();
    git_bisect(twin_dir.path(), &["reset"]);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
    assert_eq!(state(dir.path()).head_ref, "refs/heads/main\n");
    assert_eq!(head_info(&repo).unwrap().bisect, None);
}

/// A bisect started on a detached HEAD returns to that commit.
#[test]
fn reset_returns_to_a_detached_start() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    repo.set_head_detached(ids["c7"]).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let (twin_dir, _twin) = common::twin(dir.path());

    bisect::start(&repo, &id(&ids, "c8"), Some(&id(&ids, "c1"))).unwrap();
    git_bisect(
        twin_dir.path(),
        &["start", &id(&ids, "c8"), &id(&ids, "c1")],
    );
    assert_eq!(bisect_info(&repo).started_from, id(&ids, "c7"));
    assert_eq!(state(dir.path()), state(twin_dir.path()));

    bisect::reset(&repo).unwrap();
    git_bisect(twin_dir.path(), &["reset"]);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
    assert_eq!(common::head_id(&repo), ids["c7"]);
    assert!(repo.head_detached().unwrap());
}

/// `git bisect start --term-old=old --term-new=new`: the app marks in those terms.
#[test]
fn marks_use_the_bisect_terms() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let (twin_dir, _twin) = common::twin(dir.path());
    for side in [dir.path(), twin_dir.path()] {
        git_bisect(side, &["start", "--term-old=old", "--term-new=new"]);
        git_bisect(side, &["new", &id(&ids, "c8")]);
    }
    let repo = Repository::open(repo.path()).unwrap();
    bisect::mark(&repo, BisectMark::Good, &id(&ids, "c1")).unwrap();
    git_bisect(twin_dir.path(), &["old", &id(&ids, "c1")]);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
    let info = bisect_info(&repo);
    assert_eq!(
        (info.term_bad.as_str(), info.term_good.as_str()),
        ("new", "old")
    );
    assert_eq!(info.good, vec![id(&ids, "c1")]);

    let head = common::head_id(&repo).to_string();
    bisect::mark(&repo, BisectMark::Bad, &head).unwrap();
    git_bisect(twin_dir.path(), &["new"]);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
}

/// Marking the tested merge base bad ends as git does: the mark is recorded, and the error says
/// the bug was fixed rather than brought in.
#[test]
fn a_bad_merge_base_is_reported_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(FORKED);
    let (twin_dir, _twin) = common::twin(dir.path());
    bisect::start(&repo, &id(&ids, "a4"), Some(&id(&ids, "s2"))).unwrap();
    git_bisect(
        twin_dir.path(),
        &["start", &id(&ids, "a4"), &id(&ids, "s2")],
    );
    assert_eq!(common::head_id(&repo), ids["r"]);

    let error = bisect::mark(&repo, BisectMark::Bad, &id(&ids, "r")).unwrap_err();
    let git_mark = git_bisect(twin_dir.path(), &["bad"]);
    assert!(!git_mark.status.success());
    assert!(
        matches!(&error, BisectError::BadMergeBase { base, .. } if *base == id(&ids, "r")),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), state(twin_dir.path()));
}

/// A good commit that descends from the bad one: refused as git refuses it, at the start (which
/// then leaves no bisect) and as a mark (which is recorded).
#[test]
fn a_good_commit_after_the_bad_one_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let (twin_dir, _twin) = common::twin(dir.path());

    let error = bisect::start(&repo, &id(&ids, "c4"), Some(&id(&ids, "c6"))).unwrap_err();
    let git_start = git_bisect(
        twin_dir.path(),
        &["start", &id(&ids, "c4"), &id(&ids, "c6")],
    );
    assert!(!git_start.status.success());
    assert!(
        matches!(error, BisectError::GoodNotAncestor { .. }),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), state(twin_dir.path()));
    assert_eq!(head_info(&repo).unwrap().bisect, None);

    bisect::start(&repo, &id(&ids, "c4"), None).unwrap();
    git_bisect(twin_dir.path(), &["start", &id(&ids, "c4")]);
    let error = bisect::mark(&repo, BisectMark::Good, &id(&ids, "c6")).unwrap_err();
    git_bisect(twin_dir.path(), &["good", &id(&ids, "c6")]);
    assert!(
        matches!(error, BisectError::GoodNotAncestor { .. }),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), state(twin_dir.path()));
}

/// The bad commit marked good too: "was both good and bad", recorded as git records it.
#[test]
fn a_commit_both_good_and_bad_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let (twin_dir, _twin) = common::twin(dir.path());
    bisect::start(&repo, &id(&ids, "c4"), None).unwrap();
    git_bisect(twin_dir.path(), &["start", &id(&ids, "c4")]);

    let error = bisect::mark(&repo, BisectMark::Good, &id(&ids, "c4")).unwrap_err();
    git_bisect(twin_dir.path(), &["good", &id(&ids, "c4")]);
    assert!(
        matches!(&error, BisectError::BothGoodAndBad { commit, .. } if *commit == id(&ids, "c4")),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), state(twin_dir.path()));
}

#[test]
fn start_refuses_while_a_bisect_runs() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    git_bisect(dir.path(), &["start"]);
    let before = state(dir.path());

    let error = bisect::start(&repo, &id(&ids, "c8"), None).unwrap_err();

    assert!(matches!(error, BisectError::AlreadyBisecting), "{error:?}");
    assert_eq!(state(dir.path()), before);
}

#[test]
fn mark_and_reset_refuse_without_a_bisect() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let before = state(dir.path());

    let mark = bisect::mark(&repo, BisectMark::Good, &id(&ids, "c1")).unwrap_err();
    let reset = bisect::reset(&repo).unwrap_err();

    assert!(matches!(mark, BisectError::NotBisecting), "{mark:?}");
    assert!(matches!(reset, BisectError::NotBisecting), "{reset:?}");
    assert_eq!(state(dir.path()), before);
}

#[test]
fn marking_something_that_is_not_a_commit_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    bisect::start(&repo, &id(&ids, "c8"), None).unwrap();
    let before = state(dir.path());

    let error = bisect::mark(&repo, BisectMark::Good, "no-such-commit").unwrap_err();

    assert!(matches!(error, BisectError::NotACommit(_)), "{error:?}");
    assert_eq!(state(dir.path()), before);
}

/// A mark whose checkout would overwrite a local change records nothing (the app's deliberate
/// difference from git, which records the mark and leaves the checkout to `git bisect next`).
#[test]
fn a_mark_whose_checkout_meets_local_changes_records_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    bisect::start(&repo, &id(&ids, "c8"), None).unwrap();
    common::write_file(dir.path(), "f", "local\n");
    let before = state(dir.path());

    let error = bisect::mark(&repo, BisectMark::Good, &id(&ids, "c1")).unwrap_err();

    assert!(matches!(error, BisectError::LocalChanges(_)), "{error:?}");
    assert_eq!(state(dir.path()), before);
    assert_eq!(common::read(dir.path(), "f"), "local\n");
}

/// A start whose first checkout meets a local change leaves no bisect behind, as git's start
/// removes its state when it fails.
#[test]
fn a_start_whose_checkout_meets_local_changes_leaves_no_bisect() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    common::write_file(dir.path(), "f", "local\n");
    let before = state(dir.path());

    let error = bisect::start(&repo, &id(&ids, "c8"), Some(&id(&ids, "c1"))).unwrap_err();

    assert!(matches!(error, BisectError::LocalChanges(_)), "{error:?}");
    assert_eq!(state(dir.path()), before);
    assert_eq!(head_info(&repo).unwrap().bisect, None);
}

/// A local change the checkout doesn't touch goes along, as with `git checkout`.
#[test]
fn an_untouched_local_change_goes_along() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    common::write_file(dir.path(), "notes.txt", "mine\n");
    bisect::start(&repo, &id(&ids, "c8"), Some(&id(&ids, "c1"))).unwrap();
    assert_ne!(common::head_id(&repo), ids["c8"]);
    assert_eq!(common::read(dir.path(), "notes.txt"), "mine\n");
}

#[test]
fn start_refuses_while_a_merge_is_paused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let side = commit(&repo, &[ids["c7"]], "side", 1_800_000_000);
    repo.reference("refs/heads/side", side, true, "test")
        .unwrap();
    assert!(!git(dir.path(), &["merge", "side"]).status.success());
    let repo = Repository::open(repo.path()).unwrap();
    let before = state(dir.path());

    let error = bisect::start(&repo, &id(&ids, "c8"), Some(&id(&ids, "c1"))).unwrap_err();

    assert!(
        matches!(error, BisectError::OperationInProgress(_)),
        "{error:?}"
    );
    assert_eq!(state(dir.path()), before);
}

#[test]
fn a_bare_repository_is_refused() {
    let dir = TempDir::new().unwrap();
    let repo = Repository::init_bare(dir.path()).unwrap();
    let id = commit(&repo, &[], "c1", 1_700_000_000);

    let error = bisect::start(&repo, &id.to_string(), None).unwrap_err();

    assert!(matches!(error, BisectError::NoWorkTree), "{error:?}");
    assert!(!dir.path().join("BISECT_START").exists());
}

/// `--first-parent` and paths: the app shows the bisect, refuses marks, and resets it as git
/// does.
#[test]
fn a_bisect_with_options_the_app_lacks_is_continued_in_a_terminal() {
    if !test_support::require_tool("git") {
        return;
    }
    for options in [&["--first-parent"][..], &["--", "f"][..]] {
        let (dir, repo, ids) = history(LINEAR);
        let (twin_dir, _twin) = common::twin(dir.path());
        for side in [dir.path(), twin_dir.path()] {
            let mut args = vec!["start".to_string()];
            let (flags, paths) = match options.iter().position(|option| *option == "--") {
                Some(at) => (&options[..at], &options[at..]),
                None => (options, &[][..]),
            };
            args.extend(flags.iter().map(|flag| flag.to_string()));
            args.push(id(&ids, "c8"));
            args.push(id(&ids, "c1"));
            args.extend(paths.iter().map(|path| path.to_string()));
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            assert!(git_bisect(side, &args).status.success());
        }
        let repo = Repository::open(repo.path()).unwrap();
        assert!(bisect_info(&repo).terminal_only, "{options:?}");
        let before = state(dir.path());

        let error = bisect::mark(&repo, BisectMark::Good, &id(&ids, "c2")).unwrap_err();
        assert!(matches!(error, BisectError::TerminalOnly(_)), "{error:?}");
        assert_eq!(state(dir.path()), before);

        bisect::reset(&repo).unwrap();
        git_bisect(twin_dir.path(), &["reset"]);
        assert_eq!(state(dir.path()), state(twin_dir.path()), "{options:?}");
    }
}

/// A reset whose switch back meets a local change keeps the bisect.
#[test]
fn a_reset_that_meets_local_changes_keeps_the_bisect() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    bisect::start(&repo, &id(&ids, "c8"), Some(&id(&ids, "c1"))).unwrap();
    common::write_file(dir.path(), "f", "local\n");
    let before = state(dir.path());

    assert!(bisect::reset(&repo).is_err());

    assert_eq!(state(dir.path()), before);
}

/// `git bisect start` alone writes no terms; a first skip writes none either, a first bad mark
/// writes `bad`/`good`, as git's `check_and_set_terms` does.
#[test]
fn the_first_good_or_bad_mark_writes_the_terms_and_a_skip_does_not() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let (twin_dir, _twin) = common::twin(dir.path());
    for side in [dir.path(), twin_dir.path()] {
        git_bisect(side, &["start"]);
    }
    let repo = Repository::open(repo.path()).unwrap();

    bisect::mark(&repo, BisectMark::Skip, &id(&ids, "c4")).unwrap();
    git_bisect(twin_dir.path(), &["skip", &id(&ids, "c4")]);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
    assert!(!dir.path().join(".git/BISECT_TERMS").exists());

    bisect::mark(&repo, BisectMark::Bad, &id(&ids, "c8")).unwrap();
    git_bisect(twin_dir.path(), &["bad", &id(&ids, "c8")]);
    assert_eq!(state(dir.path()), state(twin_dir.path()));
    assert!(dir.path().join(".git/BISECT_TERMS").exists());
}

/// Progress is git's count for the commit to test, so a HEAD moved elsewhere has none.
#[test]
fn no_progress_while_head_is_not_the_commit_to_test() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo, ids) = history(LINEAR);
    bisect::start(&repo, &id(&ids, "c8"), Some(&id(&ids, "c1"))).unwrap();
    assert!(bisect_info(&repo).progress.is_some());

    git_core::branch::checkout_commit(&repo, &id(&ids, "c2")).unwrap();

    assert_eq!(bisect_info(&repo).progress, None);
}

/// An empty `BISECT_TERMS` reads as git's default terms.
#[test]
fn an_empty_terms_file_means_bad_and_good() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, _ids) = history(LINEAR);
    git_bisect(dir.path(), &["start"]);
    std::fs::write(dir.path().join(".git/BISECT_TERMS"), "").unwrap();

    let info = bisect_info(&repo);

    assert_eq!(
        (info.term_bad.as_str(), info.term_good.as_str()),
        ("bad", "good")
    );
}

/// A start on a branch without commits yet is refused.
#[test]
fn a_start_on_an_unborn_branch_is_refused() {
    let (dir, repo) = common::init_repo();
    let loose = commit(&repo, &[], "c1", 1_700_000_000);

    let error = bisect::start(&repo, &loose.to_string(), None).unwrap_err();

    assert!(matches!(error, BisectError::NoCommits), "{error:?}");
    assert!(!dir.path().join(".git/BISECT_START").exists());
}

/// The bad-merge-base error names the merge base and the good commits, as git's does.
#[test]
fn a_bad_merge_base_error_names_the_commits() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo, ids) = history(FORKED);
    bisect::start(&repo, &id(&ids, "a4"), Some(&id(&ids, "s2"))).unwrap();

    let error = bisect::mark(&repo, BisectMark::Bad, &id(&ids, "r")).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "The merge base {r} is bad. This means the first 'good' commit is between {r} and [{s2}].",
            r = id(&ids, "r"),
            s2 = id(&ids, "s2"),
        )
    );
}

/// A good commit from an unrelated history has no merge base with the bad one: git goes on with
/// every commit of the bad one's history, and so does the app.
#[test]
fn a_good_commit_from_an_unrelated_history_is_bisected_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    let other = commit(&repo, &[], "other", 1_600_000_000);
    let (twin_dir, _twin) = common::twin(dir.path());

    bisect::start(&repo, &id(&ids, "c8"), Some(&other.to_string())).unwrap();
    git_bisect(
        twin_dir.path(),
        &["start", &id(&ids, "c8"), &other.to_string()],
    );

    assert_eq!(state(dir.path()), state(twin_dir.path()));
}

/// A bisect file that can't be removed (a folder in its place) fails the reset instead of
/// leaving part of the bisect behind unnoticed.
#[cfg(unix)]
#[test]
fn a_reset_that_cannot_remove_a_bisect_file_fails() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, ids) = history(LINEAR);
    bisect::start(&repo, &id(&ids, "c8"), Some(&id(&ids, "c1"))).unwrap();
    std::fs::create_dir(dir.path().join(".git/BISECT_RUN")).unwrap();

    assert!(bisect::reset(&repo).is_err());
}

/// Three chains of three commits from `r`, joined by one octopus merge `m`: of its ten
/// candidates none is halfway (git's `approx_halfway`), so git falls back to the commit that
/// splits them best (`best_bisection`).
const OCTOPUS: Shape = &[
    ("r", &[]),
    ("x1", &["r"]),
    ("y1", &["r"]),
    ("z1", &["r"]),
    ("x2", &["x1"]),
    ("y2", &["y1"]),
    ("z2", &["z1"]),
    ("x3", &["x2"]),
    ("y3", &["y2"]),
    ("z3", &["z2"]),
    ("m", &["x3", "y3", "z3"]),
];

#[test]
fn an_octopus_merge_is_bisected_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for culprit in ["x1", "y2", "z3", "m"] {
        let (tested, end) = bisect_both(OCTOPUS, "m", &["r"], bad_from(culprit));
        assert_eq!(end, End::FirstBad(culprit.to_string()), "tested {tested:?}");
    }
}

/// Main `r a1 a2 a3 a4`, `s1 s2` from `r`, `t1` from `a1`. With `s2` and `t1` good, the merge
/// bases with `a4` are `r` and `a1`; git keeps only `a1` (`r` is its ancestor) and tests it, and
/// once `a1` is good it tests no merge base again.
const TWO_FORKS: Shape = &[
    ("r", &[]),
    ("a1", &["r"]),
    ("s1", &["r"]),
    ("t1", &["a1"]),
    ("a2", &["a1"]),
    ("s2", &["s1"]),
    ("a3", &["a2"]),
    ("a4", &["a3"]),
];

#[test]
fn merge_bases_of_several_good_commits_are_reduced_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (tested, end) = bisect_both(TWO_FORKS, "a4", &["s2", "t1"], bad_from("a3"));
    assert!(!tested.contains(&"r".to_string()), "tested {tested:?}");
    assert_eq!(end, End::FirstBad("a3".to_string()));
}

/// From `r`: `c1 c2 c3` and a root `s1` merged with `c1` into `m`, both under the merge `t`. Of
/// the six candidates `c3` and `m` each reach three, halfway; git weighs merges first and tests
/// `m`.
const HALFWAY_MERGE: Shape = &[
    ("r", &[]),
    ("c1", &["r"]),
    ("c2", &["c1"]),
    ("c3", &["c2"]),
    ("s1", &["r"]),
    ("m", &["c1", "s1"]),
    ("t", &["c3", "m"]),
];

#[test]
fn a_halfway_merge_is_tested_before_a_halfway_commit_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (tested, _end) = bisect_both(HALFWAY_MERGE, "t", &["r"], bad_from("c2"));
    assert_eq!(tested.first().map(String::as_str), Some("m"));
}

/// Over 1024 candidates git takes a commit within `nr / 1024` of halfway: with 2048 the first
/// one 2 away doesn't count, the one at exactly half does.
#[test]
fn a_long_history_tests_the_commit_git_tests_first() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let mut ids = Vec::new();
    for i in 0..2050 {
        let parents: Vec<Oid> = ids.last().copied().into_iter().collect();
        ids.push(commit(&repo, &parents, &format!("c{i}"), 1_700_000_000 + i));
    }
    let tip = *ids.last().unwrap();
    repo.reference("refs/heads/main", tip, true, "test")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let (twin_dir, _twin) = common::twin(dir.path());

    bisect::start(&repo, &tip.to_string(), Some(&ids[1].to_string())).unwrap();
    let output = stdout(&git_bisect(
        twin_dir.path(),
        &["start", &tip.to_string(), &ids[1].to_string()],
    ));

    assert_eq!(state(dir.path()), state(twin_dir.path()));
    assert_eq!(bisect_info(&repo).progress, git_progress(&output));
}
