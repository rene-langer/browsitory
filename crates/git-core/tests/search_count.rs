//! The count-only commit search walk (#776): how many commits a query matches, in chunks that
//! resume through a cursor, cancellable like `search_commits`.
mod common;

use std::cell::Cell;
use std::path::Path;
use std::time::Duration;

use common::{init_repo, write_file};
use git2::{Repository, Signature, Time};
use git_core::graph::GraphSelection;
use git_core::search::{
    count_search_matches, parse_query, search_commits, PageLimits, SearchCount, SearchError,
};

const WHOLE: PageLimits = PageLimits {
    matches: usize::MAX,
    scan: usize::MAX,
    time: Duration::MAX,
};

/// One commit per `(author, message)` on HEAD, oldest first, each a second apart.
fn history(dir: &Path, repo: &Repository, commits: &[(&str, &str)]) {
    for (i, (author, message)) in commits.iter().enumerate() {
        write_file(dir, &format!("f{i}.txt"), message);
        let mut index = repo.index().unwrap();
        index
            .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
            .unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let when = Time::new(1_773_057_600 + i as i64, 0);
        let email = format!("{}@example.com", author.to_lowercase());
        let sig = Signature::new(author, &email, &when).unwrap();
        let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
        let parents: Vec<&git2::Commit> = parent.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parents)
            .unwrap();
    }
}

fn sample(dir: &Path, repo: &Repository) {
    history(
        dir,
        repo,
        &[
            ("Ada", "fix login"),
            ("Bob", "add feature"),
            ("Ada", "Fix typo"),
            ("Cy", "refactor"),
            ("Ada", "docs"),
            ("Bob", "fix crash"),
            ("Ada", "release"),
        ],
    );
}

fn count(repo: &Repository, query: &str, limits: PageLimits) -> SearchCount {
    count_search_matches(
        repo,
        &parse_query(query).unwrap(),
        &GraphSelection::default(),
        None,
        limits,
        &|| false,
    )
    .unwrap()
}

/// `git rev-list --count --branches -i <args>`: the commits of every local branch git matches.
fn git_count(dir: &Path, args: &[&str]) -> usize {
    let mut all = vec!["rev-list", "--count", "--branches", "-i"];
    all.extend_from_slice(args);
    let output = test_support::git(dir, &all);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn counts_every_match_like_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    sample(dir.path(), &repo);

    let by_ada = count(&repo, "author:ada", WHOLE);
    assert_eq!(
        (by_ada.matches, by_ada.next_cursor, by_ada.scanned),
        (4, None, 7)
    );
    assert_eq!(by_ada.matches, git_count(dir.path(), &["--author=ada"]));
    let fixes = count(&repo, "message:fix", WHOLE);
    assert_eq!(fixes.matches, 3);
    assert_eq!(fixes.matches, git_count(dir.path(), &["--grep=fix"]));
}

#[test]
fn chunks_resume_at_their_cursor_and_add_up_to_the_search_matches() {
    let (dir, repo) = init_repo();
    sample(dir.path(), &repo);
    let query = parse_query("author:ada").unwrap();
    let selection = GraphSelection::default();
    let small = PageLimits {
        matches: usize::MAX,
        scan: 2,
        time: Duration::MAX,
    };

    let mut chunks = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let chunk =
            count_search_matches(&repo, &query, &selection, cursor.as_deref(), small, &|| {
                false
            })
            .unwrap();
        chunks.push((chunk.matches, chunk.scanned));
        cursor = chunk.next_cursor;
        if cursor.is_none() {
            break;
        }
    }

    // Newest first: release (Ada), fix crash, docs (Ada), refactor, Fix typo (Ada), add
    // feature, fix login (Ada).
    assert_eq!(chunks, [(1, 2), (1, 4), (1, 6), (1, 7)]);
    let page = search_commits(&repo, &query, &selection, None, WHOLE, &|| false).unwrap();
    assert_eq!(page.commits.len(), 4);
}

#[test]
fn a_chunk_stops_at_the_match_limit() {
    let (dir, repo) = init_repo();
    sample(dir.path(), &repo);
    let limits = PageLimits {
        matches: 2,
        ..WHOLE
    };

    let chunk = count(&repo, "author:ada", limits);

    assert_eq!((chunk.matches, chunk.scanned), (2, 3));
    assert!(chunk.next_cursor.is_some());
}

#[test]
fn a_zero_time_budget_still_scans_one_commit() {
    let (dir, repo) = init_repo();
    sample(dir.path(), &repo);
    let limits = PageLimits {
        time: Duration::ZERO,
        ..WHOLE
    };

    let chunk = count(&repo, "author:ada", limits);

    assert_eq!((chunk.matches, chunk.scanned), (1, 1));
}

#[test]
fn a_count_is_cancelled_before_and_during_the_walk() {
    let (dir, repo) = init_repo();
    sample(dir.path(), &repo);
    let query = parse_query("author:ada").unwrap();
    let selection = GraphSelection::default();

    assert!(matches!(
        count_search_matches(&repo, &query, &selection, None, WHOLE, &|| true),
        Err(SearchError::Cancelled)
    ));
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        polls.get() >= 3
    };
    assert!(matches!(
        count_search_matches(&repo, &query, &selection, None, WHOLE, &cancel),
        Err(SearchError::Cancelled)
    ));
    assert_eq!(polls.get(), 3);
}

#[test]
fn a_cursor_from_another_history_is_stale() {
    let (dir, repo) = init_repo();
    sample(dir.path(), &repo);
    let query = parse_query("author:ada").unwrap();
    let selection = GraphSelection::default();
    let small = PageLimits { scan: 2, ..WHOLE };
    let first = count_search_matches(&repo, &query, &selection, None, small, &|| false).unwrap();
    let cursor = first.next_cursor.expect("more to count");
    history(dir.path(), &repo, &[("Ada", "later")]);

    assert!(matches!(
        count_search_matches(&repo, &query, &selection, Some(&cursor), small, &|| false),
        Err(SearchError::StaleCursor)
    ));
}

#[test]
fn an_invalid_query_is_refused_like_a_search() {
    let (dir, repo) = init_repo();
    sample(dir.path(), &repo);

    let query = parse_query("branch:nope").unwrap();
    let result = count_search_matches(
        &repo,
        &query,
        &GraphSelection::default(),
        None,
        WHOLE,
        &|| false,
    );

    assert!(matches!(result, Err(SearchError::InvalidQuery { .. })));
}
