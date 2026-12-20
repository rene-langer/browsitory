use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod dispatch;
mod lanes;
mod protocol;

use protocol::{JsonRpcRequest, JsonRpcResponse};

/// `exit_grace`'s default, the extension's `SIDECAR_EXIT_GRACE_MS`.
const EXIT_GRACE: Duration = Duration::from_secs(5);

/// One JSON-RPC request in, one response line out — but each request runs off this loop.
/// `dispatch::dispatch` blocks the calling thread on a per-repo `Worker`'s reply channel for the
/// whole duration of the underlying git operation (`get_blame`, a big `get_commit_graph`, etc.);
/// if that happened on *this* thread, the next line of stdin wouldn't be read again until it
/// returned, so one slow request against one open repo would stall every other request against
/// every other open repo — exactly the freeze the desktop app's async-command design (see
/// `docs/ARCHITECTURE.md`) exists to avoid. This loop only parses a line, routes it
/// (`dispatch::route`) and hands it on, so it's always ready to read the next one.
///
/// A request that waits for its repository's worker goes to that repository's lane
/// (`lanes::Lanes`, #221): one queue per repository and lane (`dispatch::Lane`, as the desktop
/// app's gates, #181, #734), run in arrival order on one thread while it has work. A busy
/// repository (a long hook) then holds at most one thread per lane however many requests queue
/// behind it, and its changes reach the worker in the order they were sent (#411). Everything
/// else (a cancel, settings, the operation log, a request for a repository that isn't open) runs
/// at once on a thread of its own.
///
/// `repos` is therefore an `Arc<WorkerRegistry>` (`dispatch::Repos`), shared by every in-flight
/// request thread. The registry holds its lock only long enough to update its maps or clone a
/// `WorkerHandle` out of them (see `worker_handle`'s doc comment) — never across the blocking
/// reply-wait — so the lock itself can't reintroduce the same serialization.
///
/// Responses (and the transfer-progress notifications `spawn_progress_relay` emits) are written
/// through the shared `stdout` mutex, which is what keeps concurrent writers from interleaving a
/// line; see that function's doc comment in `dispatch/remote.rs`.
fn main() {
    // The backend's warnings to stderr, which the extension's output channel shows (#1491). The
    // panic hook writes there too, so Rust's default one would repeat the panic.
    repo_service::diagnostics::init_stderr_logger();
    repo_service::diagnostics::install_panic_hook(false);
    // The crate's version isn't the release's: the extension passes its own.
    let version = std::env::var("BROWSITORY_VERSION").unwrap_or_else(|_| "(unknown)".into());
    repo_service::diagnostics::log_startup("VSCode extension", &version);
    // Before any repository is opened: process-wide libgit2 settings (#840).
    git_core::repo::configure_libgit2();
    // SSH remotes use the SSH program from Preferences, if any (#1264).
    config::use_ssh_program_setting();
    // TLS to the forge APIs with post-quantum key exchange (#1311).
    repo_service::pull_requests::install_crypto_provider();
    dispatch::canonicalize_saved_repo_paths();

    let stdin = io::stdin();
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let repos: dispatch::Repos = Arc::default();
    // Set once an answer can't be written: nothing reads stdout any more.
    let reader_gone = Arc::new(AtomicBool::new(false));
    let lanes: Arc<lanes::Lanes<(String, dispatch::Lane)>> = Arc::default();
    // The request and lane threads still running, finished ones dropped as new requests arrive.
    let mut running: Vec<thread::JoinHandle<()>> = Vec::new();

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }

        let request: JsonRpcRequest = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(error) => {
                eprintln!("vscode-sidecar: dropping malformed request: {error}");
                continue;
            }
        };

        if dispatch::runs_inline(&request.method) {
            answer(
                request,
                &dispatch::Route::default(),
                &repos,
                &stdout,
                &reader_gone,
            );
            continue;
        }
        let route = dispatch::route(&request.method, &request.params, &repos);
        let lane = route.lane.clone();
        let repos = Arc::clone(&repos);
        let stdout = Arc::clone(&stdout);
        let reader_gone = Arc::clone(&reader_gone);
        let job: lanes::Job =
            Box::new(move || answer(request, &route, &repos, &stdout, &reader_gone));
        running.retain(|request| !request.is_finished());
        match lane {
            Some(lane) => running.extend(lanes.run(lane, job)),
            None => running.push(thread::spawn(job)),
        }
    }

    // Stdin ended: the extension closes it when its panel closes (#961), and it ends when the
    // extension host exits. Returning from `main` would end the process at once, cutting a
    // running request off wherever it is; in the middle of a libgit2 index write that leaves
    // `.git/index.lock` behind, and every later git command in the repository fails on it. So
    // the running requests finish (and are answered) first, for at most the grace period. The
    // extension's own kill after its grace period is a timer in the extension host, which never
    // fires when the host itself exits (#1129).
    let deadline = Instant::now() + exit_grace();
    loop {
        running.retain(|request| !request.is_finished());
        if running.is_empty() {
            return;
        }
        if Instant::now() >= deadline {
            eprintln!(
                "vscode-sidecar: {} request(s) still running after the exit grace period; exiting",
                running.len()
            );
            std::process::exit(1);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Dispatches `request` and writes its answer, unless nothing reads stdout any more.
fn answer(
    request: JsonRpcRequest,
    route: &dispatch::Route,
    repos: &dispatch::Repos,
    stdout: &Arc<Mutex<io::Stdout>>,
    reader_gone: &AtomicBool,
) {
    let response = match dispatch::dispatch(&request.method, request.params, repos, stdout, route) {
        Ok(result) => JsonRpcResponse::ok(request.id, result),
        Err(error) => JsonRpcResponse::err(request.id, error),
    };

    if reader_gone.load(Ordering::Relaxed) {
        return;
    }
    let serialized = serde_json::to_string(&response).expect("response always serializes");
    let mut out = stdout.lock().unwrap_or_else(|error| error.into_inner());
    if writeln!(out, "{serialized}")
        .and_then(|()| out.flush())
        .is_err()
    {
        // The extension host has gone away (a window reload or close). The other requests keep
        // running to their end (#1129): exiting here would cut a checkout or an index write off
        // halfway. Stdin ends with the host too, and `main` then returns below.
        reader_gone.store(true, Ordering::Relaxed);
    }
}

/// How long the running requests may take after stdin ended: the extension's
/// `SIDECAR_EXIT_GRACE_MS`. Only the tests set `BROWSITORY_SIDECAR_TEST_EXIT_GRACE_MS`.
fn exit_grace() -> Duration {
    std::env::var("BROWSITORY_SIDECAR_TEST_EXIT_GRACE_MS")
        .ok()
        .and_then(|millis| millis.parse().ok())
        .map_or(EXIT_GRACE, Duration::from_millis)
}

// Hide the developer's / CI runner's global and system git config from every test (#111).
#[cfg(test)]
test_support::hermetic_git!();
