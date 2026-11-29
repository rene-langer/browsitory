use super::*;
use git_core::graph::GraphSelection;

fn two_commit_repo() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a");
    commit_all(&repo, "alpha commit");
    write_file(dir.path(), "b.txt", "b");
    commit_all(&repo, "beta commit");
    (dir, repo)
}

/// Every page of a search, following `next_cursor` the way the frontend does: the worker's
/// pages are time-boxed (`PageLimits::DEFAULT`, 250 ms), so on a slow runner the first page
/// can end after the newest commit, before the match (#182). Returns the matches' summaries
/// and the last page's `scanned`.
fn search_all_pages(handle: &super::super::WorkerHandle, query: &str) -> (Vec<String>, usize) {
    let mut summaries = Vec::new();
    let mut cursor = None;
    loop {
        let page = handle
            .search_commits(query.into(), GraphSelection::default(), cursor.take())
            .unwrap();
        summaries.extend(page.commits.into_iter().map(|c| c.summary));
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return (summaries, page.scanned),
        }
    }
}

#[test]
fn search_commits_round_trips_through_the_worker() {
    let (dir, _repo) = two_commit_repo();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    let (summaries, scanned) = search_all_pages(&worker.handle(), "alpha");

    assert_eq!(summaries, ["alpha commit"]);
    assert_eq!(scanned, 2);
}

#[test]
fn an_invalid_search_query_replies_its_message() {
    let (dir, _repo) = two_commit_repo();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    assert_eq!(
        worker
            .handle()
            .search_commits("author:".into(), GraphSelection::default(), None)
            .unwrap_err(),
        crate::wire::ErrorDto::new(
            crate::wire::ErrorKind::InvalidSearchQuery,
            "Invalid search: author: needs a value."
        )
    );
}

#[test]
fn a_search_superseded_before_it_runs_replies_cancelled() {
    let (dir, _repo) = two_commit_repo();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    // Claim a generation the way `search_commits` does, then let a newer search/cancel
    // supersede it before the command is even queued.
    let stale = handle.claim_search_generation();
    handle.cancel_search();

    assert_eq!(
        handle
            .search_commits_claimed(stale, "alpha".into(), GraphSelection::default(), None)
            .unwrap_err(),
        crate::wire::ErrorDto::from("Search cancelled.")
    );
    // A fresh search after the cancel runs normally.
    assert_eq!(search_all_pages(&handle, "alpha").0, ["alpha commit"]);
}

/// Every chunk of a match count (#776), following `next_cursor` as the frontend does; the
/// total and the last chunk's `scanned`.
fn count_all_chunks(handle: &super::super::WorkerHandle, query: &str) -> (usize, usize) {
    let mut total = 0;
    let mut cursor = None;
    loop {
        let chunk = handle
            .count_search_matches(query.into(), GraphSelection::default(), cursor.take())
            .unwrap();
        total += chunk.matches;
        match chunk.next_cursor {
            Some(next) => cursor = Some(next),
            None => return (total, chunk.scanned),
        }
    }
}

#[test]
fn a_match_count_round_trips_through_the_worker() {
    let (dir, _repo) = two_commit_repo();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    assert_eq!(count_all_chunks(&worker.handle(), "commit"), (2, 2));
    assert_eq!(count_all_chunks(&worker.handle(), "beta"), (1, 2));
}

#[test]
fn an_invalid_query_count_replies_its_message() {
    let (dir, _repo) = two_commit_repo();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    assert_eq!(
        worker
            .handle()
            .count_search_matches("author:".into(), GraphSelection::default(), None)
            .unwrap_err(),
        crate::wire::ErrorDto::new(
            crate::wire::ErrorKind::InvalidSearchQuery,
            "Invalid search: author: needs a value."
        )
    );
}

/// A count chunk is time- and scan-boxed like a page, but its matches don't end it: a chunk that
/// stopped at 100 matches would need more round trips for the same total.
#[test]
fn a_count_chunk_has_the_page_limits_without_a_match_limit() {
    use git_core::search::PageLimits;
    let limits = super::super::search::COUNT_LIMITS;

    assert_eq!(limits.matches, usize::MAX);
    assert_eq!(limits.scan, PageLimits::DEFAULT.scan);
    assert_eq!(limits.time, PageLimits::DEFAULT.time);
}

/// A count shares the search generation: a newer search page, or a cancel, stops it.
#[test]
fn a_count_superseded_by_a_search_replies_cancelled() {
    let (dir, _repo) = two_commit_repo();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    let stale = handle.claim_search_generation();
    assert_eq!(search_all_pages(&handle, "alpha").0, ["alpha commit"]);

    assert_eq!(
        handle
            .count_search_matches_claimed(stale, "commit".into(), GraphSelection::default(), None)
            .unwrap_err(),
        crate::wire::ErrorDto::from("Search cancelled.")
    );
    let stale = handle.claim_search_generation();
    handle.cancel_search();
    assert_eq!(
        handle
            .count_search_matches_claimed(stale, "commit".into(), GraphSelection::default(), None)
            .unwrap_err(),
        crate::wire::ErrorDto::from("Search cancelled.")
    );
}
