//! Shallow and single-branch clones, and fetching more history into them (#1319), twinned
//! with the git CLI against a `git://` server on loopback (libgit2's local transport can't
//! fetch shallow).

mod common;

use std::path::{Path, PathBuf};

use git_core::clone::{clone_repo, CloneError, CloneOptions};
use git_core::graph::{
    graph_page_cached, graph_refresh_cached, GraphCommit, GraphSegment, GraphSelection,
    LoadedGraph, WalkCache,
};
use git_core::remote::{
    fetch_history, list_remotes, CredentialProvider, HistoryFetch, TransferProgress,
    TransferReporter,
};
use tempfile::TempDir;
use test_support::{git, git_command, GitServer};

struct NoCredentials;

impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("no credentials in this test"))
    }
}

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

/// Runs `git <args>` in `dir` and returns its trimmed output; panics when it fails.
fn run(dir: &Path, args: &[&str]) -> String {
    let output = git(dir, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// The source repository, served by a `git://` server: `main` is `c0`..`c9`, each adding a
/// line to `a.txt`; `side` is one commit on `c6`; `v1` (annotated) tags `c2`, `v2` `c8`.
struct Source {
    _root: TempDir,
    server: GitServer,
    work: TempDir,
}

impl Source {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        run(&src, &["init", "-q", "-b", "main"]);
        // `git tag -a` needs an identity, which the hermetic config doesn't give.
        run(&src, &["config", "user.name", "Test User"]);
        run(&src, &["config", "user.email", "test@example.com"]);
        let mut text = String::new();
        for n in 0..10 {
            text.push_str(&format!("line {n}\n"));
            std::fs::write(src.join("a.txt"), &text).unwrap();
            commit(&src, &format!("c{n}"), n);
            if n == 2 {
                run(&src, &["tag", "-a", "v1", "-m", "v1"]);
            }
            if n == 6 {
                run(&src, &["branch", "side"]);
            }
            if n == 8 {
                run(&src, &["tag", "v2"]);
            }
        }
        run(&src, &["checkout", "-q", "side"]);
        std::fs::write(src.join("s.txt"), "side\n").unwrap();
        commit(&src, "s1", 20);
        run(&src, &["checkout", "-q", "main"]);
        let server = GitServer::start(root.path());
        Self {
            _root: root,
            server,
            work: TempDir::new().unwrap(),
        }
    }

    fn url(&self) -> String {
        self.server.url("src/.git")
    }

    fn dest(&self, name: &str) -> PathBuf {
        self.work.path().join(name)
    }

    /// Clones with the app's clone.
    fn ours(
        &self,
        name: &str,
        depth: Option<u32>,
        single_branch: bool,
        branch: Option<&str>,
    ) -> git2::Repository {
        let options = CloneOptions {
            url: self.url(),
            dest: self.dest(name),
            branch: branch.map(str::to_string),
            recurse_submodules: false,
            depth,
            single_branch,
        };
        clone_repo(&options, &mut NoCredentials, &mut Quiet, &|| false).unwrap();
        git2::Repository::open(self.dest(name)).unwrap()
    }

    /// Clones with `git clone <args> <url> <name>`.
    fn theirs(&self, name: &str, args: &[&str]) -> PathBuf {
        let url = self.url();
        let mut all: Vec<&str> = vec!["clone", "-q"];
        all.extend_from_slice(args);
        all.push(&url);
        all.push(name);
        run(self.work.path(), &all);
        self.dest(name)
    }
}

fn commit(dir: &Path, message: &str, n: i64) {
    let date = format!("{} +0000", 1_700_000_000 + n * 60);
    let status = git_command(dir).args(["add", "-A"]).status().unwrap();
    assert!(status.success());
    let output = git_command(dir)
        .args([
            "-c",
            "user.name=Test User",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-q",
            "-m",
            message,
        ])
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// What a clone holds, for comparing two: its shallow commits, every commit, the
/// remote-tracking branches and tags with their targets, and origin's fetch refspecs.
#[derive(Debug, PartialEq, Eq)]
struct Holdings {
    shallow: Vec<String>,
    commits: Vec<String>,
    refs: Vec<String>,
    refspecs: Vec<String>,
}

fn holdings(dir: &Path) -> Holdings {
    let mut shallow: Vec<String> = std::fs::read_to_string(dir.join(".git").join("shallow"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    shallow.sort();
    let mut commits: Vec<String> = run(dir, &["rev-list", "--all"])
        .lines()
        .map(str::to_string)
        .collect();
    commits.sort();
    let refs = run(
        dir,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/remotes",
            "refs/tags",
        ],
    )
    .lines()
    .map(str::to_string)
    .collect();
    let refspecs = run(dir, &["config", "--get-all", "remote.origin.fetch"])
        .lines()
        .map(str::to_string)
        .collect();
    Holdings {
        shallow,
        commits,
        refs,
        refspecs,
    }
}

#[test]
fn a_depth_one_clone_holds_what_git_clone_depth_one_holds() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let ours = source.ours("ours", Some(1), true, None);
    let theirs = source.theirs("theirs", &["--depth", "1"]);

    assert!(ours.is_shallow());
    let held = holdings(&source.dest("ours"));
    assert_eq!(held.commits.len(), 1);
    assert_eq!(held, holdings(&theirs));
    assert_eq!(run(&source.dest("ours"), &["log", "--format=%s"]), "c9");
}

#[test]
fn a_depth_clone_of_every_branch_holds_what_git_clone_no_single_branch_holds() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    source.ours("ours", Some(2), false, None);
    let theirs = source.theirs("theirs", &["--depth", "2", "--no-single-branch"]);

    assert_eq!(holdings(&source.dest("ours")), holdings(&theirs));
}

#[test]
fn a_single_branch_clone_of_a_named_branch_holds_what_git_holds() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let ours = source.ours("ours", None, true, Some("side"));
    let theirs = source.theirs("theirs", &["--single-branch", "--branch", "side"]);

    assert!(!ours.is_shallow());
    assert_eq!(holdings(&source.dest("ours")), holdings(&theirs));
    assert_eq!(
        run(&source.dest("ours"), &["symbolic-ref", "HEAD"]),
        "refs/heads/side"
    );
}

#[test]
fn a_single_branch_clone_without_a_branch_takes_the_remote_s_default_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    source.ours("ours", None, true, None);
    let theirs = source.theirs("theirs", &["--single-branch"]);

    let held = holdings(&source.dest("ours"));
    assert_eq!(
        held.refspecs,
        vec!["+refs/heads/main:refs/remotes/origin/main"]
    );
    assert_eq!(held, holdings(&theirs));
}

/// libgit2's local transport can't fetch shallow: a shallow clone of a path or a `file://`
/// URL is refused before anything is made.
#[test]
fn a_shallow_clone_of_a_local_repository_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let local = source._root.path().join("src");
    let file_url = url::Url::from_file_path(&local).unwrap().to_string();
    for url in [local.to_string_lossy().into_owned(), file_url] {
        let dest = source.dest("refused");
        let options = CloneOptions {
            url,
            dest: dest.clone(),
            branch: None,
            recurse_submodules: false,
            depth: Some(1),
            single_branch: true,
        };
        let error = clone_repo(&options, &mut NoCredentials, &mut Quiet, &|| false).unwrap_err();
        assert!(matches!(error, CloneError::ShallowNeedsServer), "{error}");
        assert!(!dest.exists());
    }
}

fn fetch(repo: &git2::Repository, history: HistoryFetch) {
    fetch_history(
        repo,
        "origin",
        history,
        "op".to_string(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
}

#[test]
fn fetch_more_history_deepens_as_git_fetch_deepen_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let ours = source.ours("ours", Some(1), true, None);
    let theirs = source.theirs("theirs", &["--depth", "1"]);

    fetch(&ours, HistoryFetch::Deepen(3));
    run(&theirs, &["fetch", "-q", "--deepen=3"]);

    let held = holdings(&source.dest("ours"));
    assert_eq!(held.commits.len(), 4);
    assert_eq!(held, holdings(&theirs));

    fetch(&ours, HistoryFetch::Deepen(2));
    run(&theirs, &["fetch", "-q", "--deepen=2"]);
    assert_eq!(holdings(&source.dest("ours")), holdings(&theirs));
}

#[test]
fn fetch_full_history_unshallows_as_git_fetch_unshallow_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let ours = source.ours("ours", Some(2), true, None);
    let theirs = source.theirs("theirs", &["--depth", "2"]);

    fetch(&ours, HistoryFetch::Unshallow);
    run(&theirs, &["fetch", "-q", "--unshallow"]);

    let reopened = git2::Repository::open(source.dest("ours")).unwrap();
    assert!(!reopened.is_shallow());
    assert!(!source.dest("ours").join(".git").join("shallow").exists());
    let held = holdings(&source.dest("ours"));
    assert_eq!(held.commits.len(), 10);
    assert_eq!(held, holdings(&theirs));
}

#[test]
fn fetch_all_branches_widens_a_single_branch_remote_as_git_remote_set_branches_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let ours = source.ours("ours", None, true, None);
    let theirs = source.theirs("theirs", &["--single-branch"]);

    fetch(&ours, HistoryFetch::AllBranches);
    run(&theirs, &["remote", "set-branches", "origin", "*"]);
    run(&theirs, &["fetch", "-q", "origin"]);

    let held = holdings(&source.dest("ours"));
    assert_eq!(held.refspecs, vec!["+refs/heads/*:refs/remotes/origin/*"]);
    assert!(held
        .refs
        .iter()
        .any(|line| line.starts_with("refs/remotes/origin/side ")));
    assert_eq!(held, holdings(&theirs));
}

#[test]
fn a_remote_that_fetches_one_branch_is_listed_as_single_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let single = source.ours("single", Some(1), true, None);
    let every = source.ours("every", None, false, None);

    assert!(list_remotes(&single).unwrap()[0].single_branch);
    assert!(!list_remotes(&every).unwrap()[0].single_branch);

    fetch(&single, HistoryFetch::AllBranches);
    assert!(!list_remotes(&single).unwrap()[0].single_branch);
}

#[test]
fn head_info_says_whether_the_repository_is_shallow() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let shallow = source.ours("shallow", Some(1), true, None);
    let full = source.ours("full", None, false, None);

    assert!(git_core::repo::head_info(&shallow).unwrap().shallow);
    assert!(!git_core::repo::head_info(&full).unwrap().shallow);

    fetch(&shallow, HistoryFetch::Unshallow);
    let reopened = git2::Repository::open(source.dest("shallow")).unwrap();
    assert!(!git_core::repo::head_info(&reopened).unwrap().shallow);
}

fn every_branch() -> GraphSelection {
    GraphSelection {
        local: None,
        remote: vec!["origin/main".to_string()],
        first_parent: false,
        order: Default::default(),
    }
}

/// `git log --format=%H %P` of every commit the graph walks: each commit with the parents git
/// shows for it (none on a shallow boundary).
fn parents_as_git_shows_them(dir: &Path) -> Vec<(String, Vec<String>)> {
    run(dir, &["log", "--format=%H %P", "--all"])
        .lines()
        .map(|line| {
            let mut ids = line.split(' ').filter(|id| !id.is_empty());
            let id = ids.next().unwrap().to_string();
            (id, ids.map(str::to_string).collect())
        })
        .collect()
}

#[test]
fn graph_rows_mark_the_shallow_boundary_and_show_git_s_parents() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let repo = source.ours("ours", Some(3), true, None);
    let boundary = run(&source.dest("ours"), &["rev-parse", "HEAD~2"]);

    let page =
        graph_page_cached(&repo, &mut WalkCache::default(), &every_branch(), None, 100).unwrap();
    assert_eq!(page.commits.len(), 3);
    for row in &page.commits {
        assert_eq!(row.shallow, row.id == boundary, "{}", row.summary);
    }
    let mut ours: Vec<(String, Vec<String>)> = page
        .commits
        .iter()
        .map(|row| (row.id.clone(), row.parent_ids.clone()))
        .collect();
    let mut theirs = parents_as_git_shows_them(&source.dest("ours"));
    ours.sort();
    theirs.sort();
    assert_eq!(ours, theirs);
}

/// The rows a client shows after applying `page` to the rows it had loaded.
fn applied(page: &git_core::graph::GraphPage, loaded: &[GraphCommit]) -> Vec<GraphCommit> {
    let Some(refresh) = &page.refresh else {
        return page.commits.clone();
    };
    let mut rows = Vec::new();
    let mut new = page.commits.iter();
    for segment in &refresh.layout {
        match segment {
            GraphSegment::New { count } => rows.extend(new.by_ref().take(*count).cloned()),
            GraphSegment::Kept { from, count } => {
                rows.extend(loaded[*from..from + count].iter().cloned())
            }
        }
    }
    rows
}

/// After Fetch more history the old boundary commit has its parents and is no longer marked,
/// also in a refresh of rows loaded before (#835).
#[test]
fn a_graph_refresh_after_fetch_more_history_shows_the_new_parents() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let repo = source.ours("ours", Some(2), true, None);
    let old_boundary = run(&source.dest("ours"), &["rev-parse", "HEAD~1"]);
    let mut cache = WalkCache::default();
    let first = graph_page_cached(&repo, &mut cache, &every_branch(), None, 100).unwrap();
    let loaded = LoadedGraph {
        walk: first.walk.clone(),
        badges: first.badges.clone(),
        rows: first.commits.len(),
    };

    fetch(&repo, HistoryFetch::Deepen(2));
    let repo = git2::Repository::open(source.dest("ours")).unwrap();
    let page = graph_refresh_cached(&repo, &mut cache, &every_branch(), &loaded, 100).unwrap();
    let rows = applied(&page, &first.commits);

    assert_eq!(rows.len(), 4);
    let row = rows.iter().find(|row| row.id == old_boundary).unwrap();
    assert!(!row.shallow);
    assert_eq!(row.parent_ids.len(), 1);
    assert_eq!(rows.iter().filter(|row| row.shallow).count(), 1);
}

/// Blame lines whose commit is a shallow boundary say so, as `git blame --porcelain` marks
/// them `boundary`.
#[test]
fn blame_marks_the_lines_of_a_shallow_boundary_commit_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let repo = source.ours("ours", Some(3), true, None);
    let lines = git_core::blame::blame_file(&repo, "HEAD", "a.txt").unwrap();

    let porcelain = run(&source.dest("ours"), &["blame", "--porcelain", "a.txt"]);
    let mut boundary_commits = std::collections::HashSet::new();
    let mut current = String::new();
    for line in porcelain.lines() {
        let first = line.split(' ').next().unwrap_or_default();
        if first.len() == 40 && first.chars().all(|c| c.is_ascii_hexdigit()) {
            current = first.to_string();
        } else if line == "boundary" {
            boundary_commits.insert(current.clone());
        }
    }
    assert_eq!(boundary_commits.len(), 1);
    assert_eq!(lines.len(), 10);
    for line in &lines {
        assert_eq!(
            line.boundary,
            boundary_commits.contains(&line.commit_id),
            "line {}",
            line.line_number
        );
    }
    assert_eq!(lines.iter().filter(|line| line.boundary).count(), 8);
}

/// Fetch more history in a complete repository whose remote has since grown by more commits
/// than it asks for: a plain fetch, so the repository stays complete (a depth counted from the
/// new tips would cut the old history off).
#[test]
fn fetch_more_history_in_a_complete_repository_is_a_plain_fetch() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let repo = source.ours("ours", None, true, None);
    let src = source._root.path().join("src");
    for n in 0..5 {
        std::fs::write(src.join("b.txt"), format!("{n}\n")).unwrap();
        commit(&src, &format!("later {n}"), 30 + n);
    }

    fetch(&repo, HistoryFetch::Deepen(1));

    let reopened = git2::Repository::open(source.dest("ours")).unwrap();
    assert!(!reopened.is_shallow());
    assert_eq!(
        run(
            &source.dest("ours"),
            &["rev-list", "--count", "origin/main"]
        ),
        "15"
    );
}

/// A remote without fetch refspecs (only a URL in the config) gets the every-branch one.
#[test]
fn fetch_all_branches_gives_a_remote_without_refspecs_every_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let source = Source::new();
    let dir = source.dest("bare-remote");
    let repo = git2::Repository::init(&dir).unwrap();
    repo.config()
        .unwrap()
        .set_str("remote.origin.url", &source.url())
        .unwrap();
    assert!(!list_remotes(&repo).unwrap()[0].single_branch);

    fetch(&repo, HistoryFetch::AllBranches);

    assert_eq!(
        run(&dir, &["config", "--get-all", "remote.origin.fetch"]),
        "+refs/heads/*:refs/remotes/origin/*"
    );
    let branches = run(
        &dir,
        &["for-each-ref", "--format=%(refname)", "refs/remotes/origin"],
    );
    assert!(branches
        .lines()
        .any(|line| line == "refs/remotes/origin/side"));
}
