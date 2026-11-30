//! The graph's order options (#1255): by commit date and by author date, as `git log
//! --date-order` and `--author-date-order` list the same walk, and the date a row carries.

mod common;

use std::time::Duration;

use common::init_repo;
use git2::{Oid, Repository};
use git_core::graph::{graph_page, GraphOrder, GraphSelection};
use git_core::locate::locate_commit;
use git_core::search::{parse_query, search_commits, PageLimits};

/// A commit of an empty tree with `parents`, authored at `author` and committed at `committer`
/// seconds after the epoch, without touching HEAD.
fn commit(repo: &Repository, parents: &[Oid], message: &str, author: i64, committer: i64) -> Oid {
    let tree = repo
        .find_tree(git2::Index::new().unwrap().write_tree_to(repo).unwrap())
        .unwrap();
    let signature = |seconds: i64| {
        git2::Signature::new(
            "Test User",
            "test@example.com",
            &git2::Time::new(seconds, 0),
        )
        .unwrap()
    };
    let parents: Vec<git2::Commit> = parents
        .iter()
        .map(|id| repo.find_commit(*id).unwrap())
        .collect();
    let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
    repo.commit(
        None,
        &signature(author),
        &signature(committer),
        message,
        &tree,
        &parent_refs,
    )
    .unwrap()
}

fn branch(repo: &Repository, name: &str, target: Oid) {
    repo.reference(&format!("refs/heads/{name}"), target, true, "test")
        .unwrap();
}

/// `main`: base → b → c → merge(c, e); `topic`: base → d → e; `side`: b → f. Author and commit
/// dates disagree, so the two date orders differ.
fn crossing_dates(repo: &Repository) {
    let base = commit(repo, &[], "base", 100, 100);
    let b = commit(repo, &[base], "b", 300, 200);
    let c = commit(repo, &[b], "c", 150, 400);
    let d = commit(repo, &[base], "d", 250, 300);
    let e = commit(repo, &[d], "e", 350, 250);
    let merge = commit(repo, &[c, e], "merge", 500, 500);
    let f = commit(repo, &[b], "f", 120, 450);
    branch(repo, "main", merge);
    branch(repo, "topic", e);
    branch(repo, "side", f);
}

/// Several branches whose commits all share one timestamp: only git's tie-breaking orders them.
fn equal_dates(repo: &Repository) {
    let base = commit(repo, &[], "base", 100, 100);
    let x1 = commit(repo, &[base], "x1", 200, 200);
    let x2 = commit(repo, &[x1], "x2", 200, 200);
    let y1 = commit(repo, &[base], "y1", 200, 200);
    let y2 = commit(repo, &[y1], "y2", 200, 200);
    let z1 = commit(repo, &[base], "z1", 200, 200);
    let merge = commit(repo, &[x2, y2], "merge", 200, 200);
    branch(repo, "x", merge);
    branch(repo, "y", y2);
    branch(repo, "z", z1);
}

/// The commits git lists with `flags`, from the same start points the graph walks: every local
/// branch, in the graph's order of start points (sorted ids).
fn git_order(repo: &Repository, flags: &[&str]) -> Vec<String> {
    let mut starts: Vec<Oid> = repo
        .references_glob("refs/heads/*")
        .unwrap()
        .map(|reference| reference.unwrap().target().unwrap())
        .collect();
    starts.sort();
    starts.dedup();
    let starts: Vec<String> = starts.iter().map(Oid::to_string).collect();
    let mut args = vec!["log", "--format=%H"];
    args.extend_from_slice(flags);
    args.extend(starts.iter().map(String::as_str));
    let output = test_support::git(repo.workdir().unwrap(), &args);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn ordered(order: GraphOrder, first_parent: bool) -> GraphSelection {
    GraphSelection {
        first_parent,
        order,
        ..GraphSelection::default()
    }
}

fn graph_ids(repo: &Repository, selection: &GraphSelection) -> Vec<String> {
    graph_page(repo, selection, None, 1000)
        .unwrap()
        .commits
        .into_iter()
        .map(|commit| commit.id)
        .collect()
}

#[test]
fn commit_date_order_lists_the_walk_as_git_log_date_order_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);

    let graph = graph_ids(&repo, &ordered(GraphOrder::CommitDate, false));

    assert_eq!(graph, git_order(&repo, &["--date-order"]));
}

#[test]
fn author_date_order_lists_the_walk_as_git_log_author_date_order_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);

    let graph = graph_ids(&repo, &ordered(GraphOrder::AuthorDate, false));

    assert_eq!(graph, git_order(&repo, &["--author-date-order"]));
    // The history is built so the two orders differ: each test above checks its own.
    assert_ne!(graph, git_order(&repo, &["--date-order"]));
}

#[test]
fn equal_dates_are_ordered_as_git_breaks_the_ties() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    equal_dates(&repo);

    assert_eq!(
        graph_ids(&repo, &ordered(GraphOrder::CommitDate, false)),
        git_order(&repo, &["--date-order"])
    );
    assert_eq!(
        graph_ids(&repo, &ordered(GraphOrder::AuthorDate, false)),
        git_order(&repo, &["--author-date-order"])
    );
}

#[test]
fn collapse_merges_orders_the_first_parent_walk_as_git_log_first_parent_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);

    assert_eq!(
        graph_ids(&repo, &ordered(GraphOrder::CommitDate, true)),
        git_order(&repo, &["--first-parent", "--date-order"])
    );
    assert_eq!(
        graph_ids(&repo, &ordered(GraphOrder::AuthorDate, true)),
        git_order(&repo, &["--first-parent", "--author-date-order"])
    );
}

#[test]
fn the_default_order_is_the_graph_walk_it_always_was() {
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);

    let default = graph_ids(&repo, &GraphSelection::default());
    let mut revwalk = repo.revwalk().unwrap();
    revwalk
        .set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
        .unwrap();
    let mut starts: Vec<Oid> = repo
        .references_glob("refs/heads/*")
        .unwrap()
        .map(|reference| reference.unwrap().target().unwrap())
        .collect();
    starts.sort();
    for start in starts {
        revwalk.push(start).unwrap();
    }
    let libgit2: Vec<String> = revwalk.map(|oid| oid.unwrap().to_string()).collect();

    assert_eq!(GraphSelection::default().order, GraphOrder::Default);
    assert_eq!(default, libgit2);
}

#[test]
fn pages_of_a_date_order_continue_where_the_last_one_ended() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);
    let selection = ordered(GraphOrder::AuthorDate, false);

    let mut ids = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = graph_page(&repo, &selection, cursor.as_deref(), 2).unwrap();
        assert!(!page.stale);
        ids.extend(page.commits.into_iter().map(|commit| commit.id));
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }

    assert_eq!(ids, git_order(&repo, &["--author-date-order"]));
}

#[test]
fn a_cursor_of_another_order_is_stale() {
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);
    let first = graph_page(&repo, &GraphSelection::default(), None, 2).unwrap();
    let cursor = first.next_cursor.unwrap();

    for order in [GraphOrder::CommitDate, GraphOrder::AuthorDate] {
        let page = graph_page(&repo, &ordered(order, false), Some(&cursor), 2).unwrap();
        assert!(page.stale, "{order:?}");
        assert!(page.commits.is_empty(), "{order:?}");
    }
    let commit_date = graph_page(&repo, &ordered(GraphOrder::CommitDate, false), None, 2).unwrap();
    let page = graph_page(
        &repo,
        &ordered(GraphOrder::AuthorDate, false),
        commit_date.next_cursor.as_deref(),
        2,
    )
    .unwrap();
    assert!(page.stale);
}

#[test]
fn go_to_finds_the_row_of_the_order_shown() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);
    let expected = git_order(&repo, &["--author-date-order"]);

    for (row, id) in expected.iter().enumerate() {
        let location = locate_commit(&repo, id, &ordered(GraphOrder::AuthorDate, false))
            .unwrap()
            .unwrap();
        assert_eq!(location.position, Some(row), "{id}");
    }
}

#[test]
fn search_lists_its_matches_in_the_order_shown() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);
    let limits = PageLimits {
        time: Duration::MAX,
        ..PageLimits::DEFAULT
    };

    let page = search_commits(
        &repo,
        &parse_query("author:Test").unwrap(),
        &ordered(GraphOrder::AuthorDate, false),
        None,
        limits,
        &|| false,
    )
    .unwrap();

    let ids: Vec<String> = page.commits.into_iter().map(|commit| commit.id).collect();
    assert_eq!(ids, git_order(&repo, &["--author-date-order"]));
}

#[test]
fn a_row_carries_its_author_date_next_to_its_commit_date() {
    let (_dir, repo) = init_repo();
    crossing_dates(&repo);

    let commits = graph_page(&repo, &GraphSelection::default(), None, 100)
        .unwrap()
        .commits;
    let c = commits.iter().find(|commit| commit.summary == "c").unwrap();

    assert_eq!(c.timestamp, 400);
    assert_eq!(c.author_timestamp, 150);
}
