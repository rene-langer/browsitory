use repo_service::wire::ErrorDto;
use repo_service::wire::{GraphSelectionDto, SearchCountDto, SearchPageDto};
use serde::Deserialize;
use serde_json::Value;

use super::{worker_handle, RepoPathParams, Repos, Route};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SearchCommitsParams {
    repo_path: String,
    query: String,
    selection: GraphSelectionDto,
    cursor: Option<String>,
}

/// Runs under the generation `route` claimed when the request arrived, if it waited in the
/// repository's lane (#221), else under one claimed now.
pub(super) fn search_commits(
    params: SearchCommitsParams,
    repos: &Repos,
    route: &Route,
) -> Result<Value, ErrorDto> {
    let page = match route.claimed_search() {
        Some((handle, generation)) => handle.search_commits_claimed(
            generation,
            params.query,
            params.selection.into(),
            params.cursor,
        ),
        None => worker_handle(repos, &params.repo_path)?.search_commits(
            params.query,
            params.selection.into(),
            params.cursor,
        ),
    }?;
    serde_json::to_value(SearchPageDto::from(page)).map_err(ErrorDto::from_error)
}

/// One chunk of a search's match count (#776), under the generation `route` claimed when the
/// request arrived, as `search_commits`, else under one claimed now.
pub(super) fn count_search_matches(
    params: SearchCommitsParams,
    repos: &Repos,
    route: &Route,
) -> Result<Value, ErrorDto> {
    let count = match route.claimed_search() {
        Some((handle, generation)) => handle.count_search_matches_claimed(
            generation,
            params.query,
            params.selection.into(),
            params.cursor,
        ),
        None => worker_handle(repos, &params.repo_path)?.count_search_matches(
            params.query,
            params.selection.into(),
            params.cursor,
        ),
    }?;
    serde_json::to_value(SearchCountDto::from(count)).map_err(ErrorDto::from_error)
}

/// Stops the repo's in-flight search, if any. It runs at once (no lane, see `main.rs`), and the
/// cancel goes through the worker's side channel, so it never waits for the search it stops.
pub(super) fn cancel_search(params: RepoPathParams, repos: &Repos) -> Result<Value, ErrorDto> {
    worker_handle(repos, &params.repo_path)?.cancel_search();
    Ok(Value::Null)
}
