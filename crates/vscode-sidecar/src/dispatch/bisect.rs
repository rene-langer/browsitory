//! Bisect (#1278). `post-checkout` is relayed as `hookProgress` with `source: "Checkout"`, as
//! for `checkout_commit`.

use repo_service::wire::{BisectMarkDto, ErrorDto};
use serde::Deserialize;
use serde_json::Value;
use std::sync::{Arc, Mutex};

use super::{hook_relay, worker_handle, RepoPathParams, Repos};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BisectStartParams {
    repo_path: String,
    bad: String,
    good: Option<String>,
}

pub(super) fn bisect_start<W: std::io::Write + Send + 'static>(
    params: BisectStartParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let events = hook_relay(&params.repo_path, out);
    worker_handle(repos, &params.repo_path)?.bisect_start(params.bad, params.good, events)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BisectMarkParams {
    repo_path: String,
    mark: BisectMarkDto,
    commit_id: String,
}

pub(super) fn bisect_mark<W: std::io::Write + Send + 'static>(
    params: BisectMarkParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let events = hook_relay(&params.repo_path, out);
    worker_handle(repos, &params.repo_path)?.bisect_mark(
        params.mark.into(),
        params.commit_id,
        events,
    )?;
    Ok(Value::Null)
}

pub(super) fn bisect_reset<W: std::io::Write + Send + 'static>(
    params: RepoPathParams,
    repos: &Repos,
    out: &Arc<Mutex<W>>,
) -> Result<Value, ErrorDto> {
    let events = hook_relay(&params.repo_path, out);
    worker_handle(repos, &params.repo_path)?.bisect_reset(events)?;
    Ok(Value::Null)
}
