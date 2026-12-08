//! Fetch, push and submodule updates over HTTP send the headers `http.extraHeader` and
//! `http.<url>.extraHeader` set, as git's `http.c` does (#1405): a server that lets a request
//! through only with the right header (header-based authentication) serves them. Which headers
//! go out is compared with what `git fetch` sends for the same config.

mod common;

use std::path::Path;

use git_core::remote::{
    fetch_remote, push_current_branch, CredentialProvider, TransferProgress, TransferReporter,
};
use test_support::HttpGitServer;

const REQUIRED: &str = "X-Test: yes";

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

struct NoCredentials;

impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str(
            "no credentials: the header should have been enough",
        ))
    }
}

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

/// A folder holding the bare `up.git` (`main`, one commit `one`), served over HTTP to requests
/// that carry `required`.
fn served(required: Option<&str>) -> (tempfile::TempDir, HttpGitServer) {
    let root = tempfile::TempDir::new().unwrap();
    let (work_dir, _work) = common::init_repo();
    git(work_dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(work_dir.path(), "f", "one\n");
    git(work_dir.path(), &["add", "f"]);
    git(work_dir.path(), &["commit", "-q", "-m", "one"]);
    let up = root.path().join("up.git");
    git(
        work_dir.path(),
        &["clone", "-q", "--bare", ".", up.to_str().unwrap()],
    );
    let server = HttpGitServer::start(root.path(), required);
    (root, server)
}

/// A repository with remote `origin` = the served `up.git`, and `settings` (`http` keys:
/// `extraHeader` or `<url>.extraHeader`, `{base}` replaced with the server's base URL) added to
/// its config file in this order, each under a section header of its own (`git config --add`
/// would put a key under an earlier header of its section).
fn repo_for(
    server: &HttpGitServer,
    settings: &[(&str, &str)],
) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    repo.remote("origin", &server.url("up.git")).unwrap();
    let mut text = String::new();
    for (key, value) in settings {
        let key = key.replace("{base}", &server.base);
        let rest = key.strip_prefix("http.").expect("an http key");
        let (header, name) = match rest.rsplit_once('.') {
            Some((url, name)) => (format!("[http \"{url}\"]"), name),
            None => ("[http]".to_string(), rest),
        };
        text.push_str(&format!("{header}\n\t{name} = \"{value}\"\n"));
    }
    let path = repo.path().join("config");
    let mut config = std::fs::read_to_string(&path).unwrap();
    config.push_str(&text);
    std::fs::write(&path, config).unwrap();
    (dir, repo)
}

fn fetch(repo: &git2::Repository) -> Result<(), git_core::remote::RemoteError> {
    fetch_remote(
        repo,
        "origin",
        None,
        "fetch".into(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
}

/// The `X-` header lines of each request, sorted within a request.
fn extra_headers(server: &HttpGitServer) -> Vec<Vec<String>> {
    server
        .requests()
        .into_iter()
        .map(|lines| {
            let mut extra: Vec<String> = lines
                .into_iter()
                .skip(1)
                .filter(|line| line.to_ascii_lowercase().starts_with("x-"))
                .collect();
            extra.sort();
            extra
        })
        .collect()
}

/// Fetches here from one server and with `git fetch` from another, both with `settings`;
/// returns the `X-` headers of the first request each sent.
fn headers_sent(settings: &[(&str, &str)]) -> (Vec<String>, Vec<String>) {
    let (_root, server) = served(None);
    let (_dir, repo) = repo_for(&server, settings);
    let (_git_root, git_server) = served(None);
    let (git_dir, _git_repo) = repo_for(&git_server, settings);

    fetch(&repo).unwrap();
    let fetched = test_support::git(git_dir.path(), &["fetch", "-q", "origin"]);

    assert!(fetched.status.success(), "git: {fetched:?}");
    let ours = extra_headers(&server).into_iter().next().unwrap();
    let theirs = extra_headers(&git_server).into_iter().next().unwrap();
    (ours, theirs)
}

#[test]
fn a_fetch_sends_http_extra_header_with_every_request() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_root, server) = served(Some(REQUIRED));
    let (_dir, repo) = repo_for(&server, &[("http.extraHeader", REQUIRED)]);

    fetch(&repo).unwrap();

    assert!(repo.find_reference("refs/remotes/origin/main").is_ok());
    let requests = extra_headers(&server);
    assert!(requests.len() >= 2, "{requests:?}");
    assert!(
        requests
            .iter()
            .all(|extra| extra == &[REQUIRED.to_string()]),
        "{requests:?}"
    );
}

#[test]
fn without_the_header_the_server_refuses_the_fetch() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_root, server) = served(Some(REQUIRED));
    let (_dir, repo) = repo_for(&server, &[]);

    assert!(fetch(&repo).is_err());
}

#[test]
fn a_push_sends_http_extra_header() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, server) = served(Some(REQUIRED));
    let (dir, repo) = repo_for(&server, &[("http.extraHeader", REQUIRED)]);
    fetch(&repo).unwrap();
    git(dir.path(), &["checkout", "-q", "-b", "main", "origin/main"]);
    common::write_file(dir.path(), "f", "two\n");
    git(dir.path(), &["commit", "-q", "-am", "two"]);

    push_current_branch(
        &repo,
        "origin",
        true,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    let up = git2::Repository::open_bare(root.path().join("up.git")).unwrap();
    assert_eq!(
        up.find_reference("refs/heads/main")
            .unwrap()
            .peel_to_commit()
            .unwrap()
            .id(),
        common::head_id(&repo)
    );
    let requests = extra_headers(&server);
    assert!(
        requests
            .iter()
            .all(|extra| extra == &[REQUIRED.to_string()]),
        "{requests:?}"
    );
}

/// Several values are all sent, and an empty one clears those before it, as in git.
#[test]
fn an_empty_extra_header_clears_the_ones_before_it_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = headers_sent(&[
        ("http.extraHeader", "X-Old: 1"),
        ("http.extraHeader", ""),
        ("http.extraHeader", "X-A: 1"),
        ("http.extraHeader", "X-B: 2"),
    ]);

    assert_eq!(theirs, ["X-A: 1", "X-B: 2"], "git");
    assert_eq!(ours, theirs);
}

/// `http.<url>.extraHeader` applies to a matching URL after the plain ones, and a plain entry
/// after it is less specific and ignored, as git's `urlmatch` does it.
#[test]
fn url_specific_extra_headers_apply_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = headers_sent(&[
        ("http.extraHeader", "X-Plain: 1"),
        ("http.{base}/.extraHeader", "X-Host: 1"),
        ("http.{base}/up.git.extraHeader", "X-Path: 1"),
        ("http.{base}/other.git.extraHeader", "X-Other-Path: 1"),
        ("http.https://example.com/.extraHeader", "X-Other-Host: 1"),
        ("http.extraHeader", "X-Late-Plain: 1"),
    ]);

    assert_eq!(theirs, ["X-Host: 1", "X-Path: 1", "X-Plain: 1"], "git");
    assert_eq!(ours, theirs);
}

/// A header libgit2 can't send (one it sets itself, or one without a name) is left out instead
/// of failing the transfer; the others still go.
#[test]
fn a_header_libgit2_cannot_send_is_left_out_and_the_others_go() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_root, server) = served(Some(REQUIRED));
    let (_dir, repo) = repo_for(
        &server,
        &[
            ("http.extraHeader", "User-Agent: custom"),
            ("http.extraHeader", "no colon here"),
            ("http.extraHeader", REQUIRED),
        ],
    );

    fetch(&repo).unwrap();

    assert!(repo.find_reference("refs/remotes/origin/main").is_ok());
}

/// An existing submodule's update fetches with the headers of the submodule's own config, as
/// `git submodule update` does.
#[test]
fn a_submodule_update_sends_the_submodule_s_extra_header() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, server) = served(Some(REQUIRED));
    let (dir, repo) = common::init_repo();
    let header = format!("http.extraHeader={REQUIRED}");
    git(
        dir.path(),
        &[
            "-c",
            &header,
            "submodule",
            "add",
            "-q",
            &server.url("up.git"),
            "sub",
        ],
    );
    git(
        &dir.path().join("sub"),
        &["config", "http.extraHeader", REQUIRED],
    );
    git(dir.path(), &["commit", "-q", "-m", "add sub"]);
    // A new commit upstream, which the superproject then records.
    let (other_dir, _other) = common::init_repo();
    git(
        other_dir.path(),
        &["-c", &header, "clone", "-q", &server.url("up.git"), "w"],
    );
    let work = other_dir.path().join("w");
    git(&work, &["config", "user.name", "Test User"]);
    git(&work, &["config", "user.email", "test@example.com"]);
    common::write_file(&work, "f", "two\n");
    git(&work, &["commit", "-q", "-am", "two"]);
    git(&work, &["-c", &header, "push", "-q", "origin", "HEAD"]);
    let new_tip = git2::Repository::open_bare(root.path().join("up.git"))
        .unwrap()
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id();
    git(
        dir.path(),
        &[
            "update-index",
            "--cacheinfo",
            &format!("160000,{new_tip},sub"),
        ],
    );
    git(dir.path(), &["commit", "-q", "-m", "bump sub"]);

    git_core::submodule::update_submodule(&repo, "sub", false).unwrap();

    let sub = git2::Repository::open(dir.path().join("sub")).unwrap();
    assert_eq!(common::head_id(&sub), new_tip);
}
