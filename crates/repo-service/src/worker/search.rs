use crate::wire::ErrorDto;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;

use git_core::graph::{GraphSelection, WalkCache};
use git_core::search::{PageLimits, SearchCount, SearchPage};

use super::{Command, ReadHandle, SearchGeneration, WorkerHandle};

/// Parses `query` and runs one page of the search. The walk stops with `Search cancelled.` as
/// soon as `current` no longer equals `generation` (a newer search or a cancel claimed it).
///
/// `PageLimits::DEFAULT` time-boxes the page's scan (~250 ms, after the walk reaches the
/// cursor), so a queued commit/stage command never waits long behind an expensive
/// `path:`/`contents:` scan; the frontend pages on through `next_cursor`.
#[allow(clippy::too_many_arguments)]
pub(super) fn search_commits(
    repo: &git2::Repository,
    cache: &mut WalkCache,
    current: &SearchGeneration,
    generation: u64,
    query: String,
    selection: GraphSelection,
    cursor: Option<String>,
    reply: Sender<Result<SearchPage, ErrorDto>>,
) {
    let result = git_core::search::parse_query(&query).and_then(|parsed| {
        git_core::search::search_commits_cached(
            repo,
            cache,
            &parsed,
            &selection,
            cursor.as_deref(),
            PageLimits::DEFAULT,
            &|| current.load(Ordering::SeqCst) != generation,
        )
    });
    let _ = reply.send(result.map_err(ErrorDto::from_error));
}

impl WorkerHandle {
    /// Runs one page of a commit search. Claims a new `SearchGeneration` before queueing, which
    /// cancels any older search through the shared counter — never through `self.tx`.
    pub fn search_commits(
        &self,
        query: String,
        selection: GraphSelection,
        cursor: Option<String>,
    ) -> Result<SearchPage, ErrorDto> {
        let generation = self.claim_search_generation();
        self.search_commits_claimed(generation, query, selection, cursor)
    }

    /// Claims a new `SearchGeneration`, cancelling any older search, without queueing anything.
    /// For a caller that waits before it reaches the worker (the desktop app's per-repository
    /// gate): claiming first keeps that search cancellable by a cancel or a newer search while
    /// it waits. Pass the result to `search_commits_claimed`.
    pub fn claim_search_generation(&self) -> u64 {
        self.search_generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Stops the in-flight (or queued) search, if any, by bumping the shared
    /// `SearchGeneration` — never through `self.tx`, which would queue behind the search.
    pub fn cancel_search(&self) {
        self.search_generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn count_search_matches(
        &self,
        _query: String,
        _selection: GraphSelection,
        _cursor: Option<String>,
    ) -> Result<SearchCount, ErrorDto> {
        Ok(SearchCount {
            matches: 0,
            next_cursor: None,
            scanned: 0,
        })
    }
}

impl ReadHandle {
    pub fn count_search_matches_claimed(
        &self,
        _generation: u64,
        _query: String,
        _selection: GraphSelection,
        _cursor: Option<String>,
    ) -> Result<SearchCount, ErrorDto> {
        Ok(SearchCount {
            matches: 0,
            next_cursor: None,
            scanned: 0,
        })
    }

    /// Runs one page of a commit search under a generation from `claim_search_generation`. A
    /// generation superseded since the claim replies `Search cancelled.`.
    pub fn search_commits_claimed(
        &self,
        generation: u64,
        query: String,
        selection: GraphSelection,
        cursor: Option<String>,
    ) -> Result<SearchPage, ErrorDto> {
        self.read(|tx| Command::SearchCommits {
            query,
            selection,
            cursor,
            generation,
            reply: tx,
        })
    }
}
