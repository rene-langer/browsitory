//! Author and committer identities mapped by `.mailmap` (#1275), compared with what the git CLI
//! shows (`%aN`/`%aE`, `git blame`, `git log --author`).

mod common;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::Duration;

use common::init_repo;
use git2::{Oid, Repository};
use git_core::graph::{GraphCommit, GraphSelection, LoadedGraph, WalkCache};
use git_core::search::{parse_query, search_commits, PageLimits};

const FILE: u32 = 0o100644;
const BUDGET: Duration = Duration::from_secs(10);
const NO_TIME_BUDGET: PageLimits = PageLimits {
    time: Duration::MAX,
    ..PageLimits::DEFAULT
};

/// A name and an email.
type Identity = (&'static str, &'static str);

/// (author, committer) of each commit [`history`] makes, oldest first.
const PEOPLE: [(Identity, Identity); 6] = [
    (("A", "old@example.com"), ("A", "old@example.com")),
    (("A Person", "new@example.com"), ("A", "old@example.com")),
    (
        ("Build Bot", "Bot@Example.com"),
        ("Build Bot", "Bot@Example.com"),
    ),
    (
        ("wrong name", "SHARED@example.com"),
        ("A Person", "new@example.com"),
    ),
    (
        ("Other Name", "shared@example.com"),
        ("Other Name", "shared@example.com"),
    ),
    (("J", "old-j@example.com"), ("J", "old-j@example.com")),
];

/// An email-keyed entry, an email-only one (written in another case than the commit), a
/// name-and-email-keyed one (the commit's name and email in another case), and a non-ASCII name.
const MAILMAP: &str = "\
# The team's identities
A Person <new@example.com> <old@example.com>
<proper@example.com> <bot@example.com>
Right Name <right@example.com> Wrong Name <shared@example.com>
J\u{f6}rg \u{dc} <j@example.com> <old-j@example.com>
";

/// One commit per [`PEOPLE`] entry on `main` (HEAD), each adding a line to `f.txt`, so each
/// owns one line for blame. Returns the ids, oldest first.
fn history(repo: &Repository) -> Vec<Oid> {
    history_of(repo, &PEOPLE)
}

/// [`history`] with other people.
fn history_of(repo: &Repository, people: &[(Identity, Identity)]) -> Vec<Oid> {
    let mut ids: Vec<Oid> = Vec::new();
    let mut text = String::new();
    for (index, ((author_name, author_email), (committer_name, committer_email))) in
        people.iter().enumerate()
    {
        text.push_str(&format!("line {index}\n"));
        let tree = tree_of(repo, &[("f.txt", text.as_str())]);
        let time = git2::Time::new(1_000 + index as i64 * 60, 0);
        let author = git2::Signature::new(author_name, author_email, &time).unwrap();
        let committer = git2::Signature::new(committer_name, committer_email, &time).unwrap();
        let parents: Vec<git2::Commit> = ids
            .last()
            .map(|id| repo.find_commit(*id).unwrap())
            .into_iter()
            .collect();
        let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
        let id = repo
            .commit(
                None,
                &author,
                &committer,
                &format!("commit {index}"),
                &tree,
                &parent_refs,
            )
            .unwrap();
        ids.push(id);
    }
    repo.reference("refs/heads/main", *ids.last().unwrap(), true, "test")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();
    ids
}

fn tree_of<'r>(repo: &'r Repository, files: &[(&str, &str)]) -> git2::Tree<'r> {
    let mut index = git2::Index::new().unwrap();
    for (path, contents) in files {
        let id = repo.blob(contents.as_bytes()).unwrap();
        index
            .add(&git2::IndexEntry {
                ctime: git2::IndexTime::new(0, 0),
                mtime: git2::IndexTime::new(0, 0),
                dev: 0,
                ino: 0,
                mode: FILE,
                uid: 0,
                gid: 0,
                file_size: contents.len() as u32,
                id,
                flags: 0,
                flags_extended: 0,
                path: path.as_bytes().to_vec(),
            })
            .unwrap();
    }
    repo.find_tree(index.write_tree_to(repo).unwrap()).unwrap()
}

/// What `git log` shows for each commit: `(author name, author email, committer name,
/// committer email)` with `.mailmap` applied.
fn git_identities(dir: &Path) -> HashMap<String, [String; 4]> {
    let output = test_support::git(
        dir,
        &["log", "--all", "--format=%H%x00%aN%x00%aE%x00%cN%x00%cE"],
    );
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let parts: Vec<&str> = line.split('\0').collect();
            (
                parts[0].to_string(),
                [parts[1], parts[2], parts[3], parts[4]].map(str::to_string),
            )
        })
        .collect()
}

/// The ids `git log <args>` lists.
fn git_log_ids(dir: &Path, args: &[&str]) -> BTreeSet<String> {
    let mut full = vec!["log", "--all", "--format=%H"];
    full.extend_from_slice(args);
    let output = test_support::git(dir, &full);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn graph(repo: &Repository) -> Vec<GraphCommit> {
    git_core::graph::graph_log(repo, 100, &GraphSelection::default()).unwrap()
}

/// The graph rows' authors are git's, for every commit.
fn assert_graph_matches_git(repo: &Repository, dir: &Path) {
    let expected = git_identities(dir);
    let rows = graph(repo);
    assert_eq!(rows.len(), expected.len());
    for row in rows {
        let git = &expected[&row.id];
        assert_eq!(
            (row.author_name.as_str(), row.author_email.as_str()),
            (git[0].as_str(), git[1].as_str()),
            "{}",
            row.summary
        );
    }
}

fn search_ids(repo: &Repository, query: &str) -> BTreeSet<String> {
    search_commits(
        repo,
        &parse_query(query).unwrap(),
        &GraphSelection::default(),
        None,
        NO_TIME_BUDGET,
        &|| false,
    )
    .unwrap()
    .commits
    .into_iter()
    .map(|commit| commit.id)
    .collect()
}

fn require_git() -> bool {
    test_support::require_tool("git")
}

#[test]
fn graph_rows_show_the_authors_git_log_shows() {
    if !require_git() {
        return;
    }
    let (dir, repo) = init_repo();
    let ids = history(&repo);
    std::fs::write(dir.path().join(".mailmap"), MAILMAP).unwrap();

    assert_graph_matches_git(&repo, dir.path());
    let rows = graph(&repo);
    let by_id: HashMap<&str, &GraphCommit> =
        rows.iter().map(|row| (row.id.as_str(), row)).collect();
    let author = |index: usize| {
        let row = by_id[ids[index].to_string().as_str()];
        (row.author_name.clone(), row.author_email.clone())
    };
    assert_eq!(author(0), ("A Person".into(), "new@example.com".into()));
    assert_eq!(author(1), ("A Person".into(), "new@example.com".into()));
    assert_eq!(
        author(2),
        ("Build Bot".into(), "proper@example.com".into()),
        "emails match in any case"
    );
    assert_eq!(
        author(3),
        ("Right Name".into(), "right@example.com".into()),
        "names match in any case"
    );
    assert_eq!(
        author(4),
        ("Other Name".into(), "shared@example.com".into()),
        "another name keeps its identity"
    );
    assert_eq!(
        author(5),
        ("J\u{f6}rg \u{dc}".into(), "j@example.com".into())
    );
}

#[test]
fn without_a_mailmap_the_recorded_identities_show() {
    let (_dir, repo) = init_repo();
    let ids = history(&repo);
    let rows = graph(&repo);
    let first = rows
        .iter()
        .find(|row| row.id == ids[0].to_string())
        .unwrap();
    assert_eq!(
        (first.author_name.as_str(), first.author_email.as_str()),
        ("A", "old@example.com")
    );
}

#[test]
fn commit_details_map_the_author_and_the_committer() {
    if !require_git() {
        return;
    }
    let (dir, repo) = init_repo();
    let ids = history(&repo);
    std::fs::write(dir.path().join(".mailmap"), MAILMAP).unwrap();
    let expected = git_identities(dir.path());

    for id in &ids {
        let details =
            git_core::commit_details::commit_details(&repo, &id.to_string(), BUDGET).unwrap();
        let git = &expected[&id.to_string()];
        assert_eq!(
            [
                details.author.name,
                details.author.email,
                details.committer.name,
                details.committer.email
            ],
            *git
        );
    }
    let second =
        git_core::commit_details::commit_details(&repo, &ids[1].to_string(), BUDGET).unwrap();
    assert_eq!(
        (
            second.committer.name.as_str(),
            second.committer.email.as_str()
        ),
        ("A Person", "new@example.com")
    );
}

#[test]
fn blame_shows_the_authors_git_blame_shows() {
    if !require_git() {
        return;
    }
    let (dir, repo) = init_repo();
    history(&repo);
    std::fs::write(dir.path().join(".mailmap"), MAILMAP).unwrap();

    let output = test_support::git(dir.path(), &["blame", "--porcelain", "HEAD", "--", "f.txt"]);
    assert!(output.status.success(), "{output:?}");
    let mut git_authors: HashMap<String, String> = HashMap::new();
    let mut current = String::new();
    for line in String::from_utf8(output.stdout).unwrap().lines() {
        if let Some(name) = line.strip_prefix("author ") {
            git_authors.insert(current.clone(), name.to_string());
        } else if line.len() > 40 && line.as_bytes()[40] == b' ' {
            current = line[..40].to_string();
        }
    }

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();
    assert_eq!(lines.len(), PEOPLE.len());
    for line in &lines {
        assert_eq!(
            line.author_name, git_authors[&line.commit_id],
            "line {}",
            line.line_number
        );
    }
    assert_eq!(lines[0].author_name, "A Person");
}

#[test]
fn the_author_and_committer_filters_match_the_mapped_identities() {
    if !require_git() {
        return;
    }
    let (dir, repo) = init_repo();
    let ids = history(&repo);
    std::fs::write(dir.path().join(".mailmap"), MAILMAP).unwrap();

    let new = search_ids(&repo, "author:new@example.com");
    assert_eq!(
        new,
        [ids[0], ids[1]]
            .iter()
            .map(Oid::to_string)
            .collect::<BTreeSet<_>>()
    );
    assert_eq!(new, git_log_ids(dir.path(), &["--author=new@example.com"]));

    // The recorded identity is mapped away, as `git log --author` sees it.
    assert!(search_ids(&repo, "author:old@example.com").is_empty());
    assert!(git_log_ids(dir.path(), &["--author=old@example.com"]).is_empty());

    assert_eq!(
        search_ids(&repo, "author:\"Right Name\""),
        git_log_ids(dir.path(), &["--author=Right Name"])
    );
    assert_eq!(
        search_ids(&repo, "committer:new@example.com"),
        git_log_ids(dir.path(), &["--committer=new@example.com"])
    );
    assert_eq!(search_ids(&repo, "committer:new@example.com").len(), 3);
}

#[test]
fn the_rebase_plan_shows_mapped_authors() {
    if !require_git() {
        return;
    }
    let (dir, repo) = init_repo();
    let ids = history(&repo);
    std::fs::write(dir.path().join(".mailmap"), MAILMAP).unwrap();
    let expected = git_identities(dir.path());

    let plan = git_core::rebase::commits_since(&repo, &ids[0].to_string()).unwrap();
    assert_eq!(plan.len(), PEOPLE.len() - 1);
    for commit in &plan {
        assert_eq!(commit.author_name, expected[&commit.id][0]);
    }
    assert_eq!(plan[0].author_name, "A Person");
}

// git reads `.mailmap`, then `mailmap.blob`, then `mailmap.file`; a later entry for the same
// identity wins.
#[test]
fn mailmap_file_and_mailmap_blob_are_read_after_the_work_tree_file() {
    if !require_git() {
        return;
    }
    let (dir, repo) = init_repo();
    let ids = history(&repo);
    std::fs::write(
        dir.path().join(".mailmap"),
        "From Worktree <new@example.com> <old@example.com>\nFrom Worktree <bot@example.com> <bot@example.com>\n",
    )
    .unwrap();
    let blob = repo
        .blob(b"From Blob <bot@example.com> <bot@example.com>\nFrom Blob <j@example.com> <old-j@example.com>\n")
        .unwrap();
    std::fs::write(
        dir.path().join("people.map"),
        "From File <j@example.com> <old-j@example.com>\n",
    )
    .unwrap();
    {
        let mut config = repo.config().unwrap();
        config.set_str("mailmap.blob", &blob.to_string()).unwrap();
        config.set_str("mailmap.file", "people.map").unwrap();
    }

    assert_graph_matches_git(&repo, dir.path());
    let rows = graph(&repo);
    let name = |id: Oid| {
        rows.iter()
            .find(|row| row.id == id.to_string())
            .unwrap()
            .author_name
            .clone()
    };
    assert_eq!(name(ids[0]), "From Worktree");
    assert_eq!(name(ids[2]), "From Blob");
    assert_eq!(name(ids[5]), "From File");
}

// A bare repository has no work tree: git reads `HEAD:.mailmap` there unless `mailmap.blob`
// says otherwise.
#[test]
fn a_bare_repository_reads_the_mailmap_committed_at_head() {
    if !require_git() {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let repo = Repository::init_bare(dir.path()).unwrap();
    let time = git2::Time::new(1_000, 0);
    let old = git2::Signature::new("A", "old@example.com", &time).unwrap();
    let tree = tree_of(&repo, &[(".mailmap", MAILMAP)]);
    let id = repo
        .commit(None, &old, &old, "with mailmap", &tree, &[])
        .unwrap();
    repo.reference("refs/heads/main", id, true, "test").unwrap();
    repo.set_head("refs/heads/main").unwrap();

    assert_graph_matches_git(&repo, dir.path());
    assert_eq!(graph(&repo)[0].author_name, "A Person");
}

// git ignores a `.mailmap` in the work tree that is a symbolic link (since 2.32).
#[cfg(unix)]
#[test]
fn a_symlinked_work_tree_mailmap_is_ignored_as_git_does() {
    if !require_git() {
        return;
    }
    let (dir, repo) = init_repo();
    let ids = history(&repo);
    let elsewhere = tempfile::TempDir::new().unwrap();
    let target = elsewhere.path().join("mailmap");
    std::fs::write(&target, MAILMAP).unwrap();
    std::os::unix::fs::symlink(&target, dir.path().join(".mailmap")).unwrap();

    assert_graph_matches_git(&repo, dir.path());
    let rows = graph(&repo);
    let first = rows
        .iter()
        .find(|row| row.id == ids[0].to_string())
        .unwrap();
    assert_eq!(first.author_name, "A");
}

// A `.mailmap` edit changes rows without changing any commit or ref: a refresh that continues
// the loaded rows must not keep their old authors.
#[test]
fn a_refresh_after_a_mailmap_edit_shows_the_new_names() {
    let (dir, repo) = init_repo();
    history(&repo);
    std::fs::write(dir.path().join(".mailmap"), MAILMAP).unwrap();
    let selection = GraphSelection::default();
    let mut cache = WalkCache::default();
    let page =
        git_core::graph::graph_page_cached(&repo, &mut cache, &selection, None, 100).unwrap();
    let loaded = LoadedGraph {
        walk: page.walk.clone(),
        badges: page.badges.clone(),
        rows: page.commits.len(),
    };
    assert!(page.commits.iter().any(|row| row.author_name == "A Person"));

    std::fs::write(
        dir.path().join(".mailmap"),
        "Renamed <new@example.com> <old@example.com>\nRenamed <new@example.com> <new@example.com>\n",
    )
    .unwrap();
    let refreshed =
        git_core::graph::graph_refresh_cached(&repo, &mut cache, &selection, &loaded, 5).unwrap();
    let rows = apply_refresh(&page.commits, &refreshed);
    let whole = graph(&repo);
    assert_eq!(rows, whole[..rows.len()]);
    assert!(rows.iter().all(|row| row.author_name != "A Person"));
    assert_eq!(rows.len(), whole.len());
}

/// The rows a client holds after applying `page` to `loaded` (see `GraphPage::refresh`).
fn apply_refresh(loaded: &[GraphCommit], page: &git_core::graph::GraphPage) -> Vec<GraphCommit> {
    let Some(refresh) = &page.refresh else {
        return page.commits.clone();
    };
    let mut rows = Vec::new();
    let mut new = page.commits.iter();
    for segment in &refresh.layout {
        match segment {
            git_core::graph::GraphSegment::New { count } => {
                rows.extend(new.by_ref().take(*count).cloned());
            }
            git_core::graph::GraphSegment::Kept { from, count } => {
                rows.extend_from_slice(&loaded[*from..from + count]);
            }
        }
    }
    for badges in &refresh.badges {
        let row = rows.iter_mut().find(|row| row.id == badges.id).unwrap();
        row.branch_refs = badges.branch_refs.clone();
        row.remote_branch_refs = badges.remote_branch_refs.clone();
        row.tags = badges.tags.clone();
    }
    rows
}

// The frontend reloads history only when the stamp's `refs` part changes (#685).
#[test]
fn a_mailmap_edit_changes_the_history_part_of_the_change_stamp() {
    let (dir, repo) = init_repo();
    history(&repo);
    let before = git_core::change_stamp::change_stamp(&repo).unwrap();
    std::fs::write(dir.path().join(".mailmap"), MAILMAP).unwrap();
    let after = git_core::change_stamp::change_stamp(&repo).unwrap();
    assert_ne!(before.refs, after.refs);

    std::fs::write(dir.path().join("people.map"), MAILMAP).unwrap();
    repo.config()
        .unwrap()
        .set_str("mailmap.file", "people.map")
        .unwrap();
    let with_file = git_core::change_stamp::change_stamp(&repo).unwrap();
    std::fs::write(
        dir.path().join("people.map"),
        "X <x@example.com> <old@example.com>\n",
    )
    .unwrap();
    let file_edited = git_core::change_stamp::change_stamp(&repo).unwrap();
    assert_ne!(with_file.refs, file_edited.refs);
}

// The corners of git's `.mailmap` parser (`read_mailmap_line`, `add_mapping`, `map_user`).
#[test]
fn reads_the_corners_of_the_mailmap_format_as_git_does() {
    if !require_git() {
        return;
    }
    let (dir, repo) = init_repo();
    let people: Vec<(Identity, Identity)> = [
        ("A", "old@example.com"),
        ("Whoever", "only@example.com"),
        ("Tab", "tab-old@example.com"),
        ("Someone", "x@example.com"),
        ("Other", "any@example.com"),
        ("specific", "ANY@example.com"),
        ("Kept", "kept@example.com"),
    ]
    .into_iter()
    .map(|person| (person, person))
    .collect();
    let ids = history_of(&repo, &people);
    std::fs::write(
        dir.path().join(".mailmap"),
        "\
# Commented Out <new@example.com> <old@example.com>
Bad <> <old@example.com>
Only Name <only@example.com>
\tTabbed  Name\t <tab@example.com> <TAB-OLD@example.com>
Garbage <x@example.com> trailing
Any <any-new@example.com> <any@example.com>
Named <named@example.com> Specific <any@example.com>
Earlier <kept@example.com>
Later <kept@example.com>
no email here
",
    )
    .unwrap();

    assert_graph_matches_git(&repo, dir.path());
    let rows = graph(&repo);
    let identity = |index: usize| {
        let row = rows
            .iter()
            .find(|row| row.id == ids[index].to_string())
            .unwrap();
        (row.author_name.clone(), row.author_email.clone())
    };
    assert_eq!(identity(0), ("A".into(), "old@example.com".into()));
    assert_eq!(identity(1), ("Only Name".into(), "only@example.com".into()));
    assert_eq!(
        identity(2),
        ("Tabbed  Name".into(), "tab@example.com".into())
    );
    // Text after the identity that holds no second one is ignored.
    assert_eq!(identity(3), ("Garbage".into(), "x@example.com".into()));
    assert_eq!(identity(4), ("Any".into(), "any-new@example.com".into()));
    assert_eq!(identity(5), ("Named".into(), "named@example.com".into()));
    assert_eq!(identity(6), ("Later".into(), "kept@example.com".into()));
}
