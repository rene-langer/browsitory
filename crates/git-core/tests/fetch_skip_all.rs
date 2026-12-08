//! Fetch all and the background fetch leave out a remote marked `remote.<name>.skipFetchAll`
//! (or `skipDefaultUpdate`), as `git fetch --all` does (#1408); a fetch of that remote by name
//! still fetches it.

mod common;

use std::path::Path;

use git_core::remote::{
    fetch_all, fetch_all_as, fetch_remote, CredentialProvider, RemoteError, TransferOperation,
    TransferProgress, TransferReporter,
};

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
        Err(git2::Error::from_str("no credentials for a local remote"))
    }
}

fn no_credentials_for(_remote: &str) -> Result<Box<dyn CredentialProvider>, RemoteError> {
    Ok(Box::new(NoCredentials))
}

/// An upstream repository with one commit on `main`, and a repository with the remotes `names`,
/// each pointing at it, nothing fetched yet. `settings` are `git config` pairs for the latter.
fn repo_with_remotes(
    names: &[&str],
    settings: &[(&str, &str)],
) -> (tempfile::TempDir, tempfile::TempDir, git2::Repository) {
    let (up_dir, up) = common::init_repo();
    up.set_head("refs/heads/main").unwrap();
    common::write_file(up_dir.path(), "f", "one\n");
    common::commit_all(&up, "one");
    let (dir, repo) = common::init_repo();
    for name in names {
        repo.remote(name, up_dir.path().to_str().unwrap()).unwrap();
    }
    for (key, value) in settings {
        common::git_ok(dir.path(), &["config", "--add", key, value]);
    }
    (up_dir, dir, repo)
}

/// The remotes with a `refs/remotes/<name>/main` in the repository at `dir`, by name.
fn fetched_remotes(dir: &Path) -> Vec<String> {
    let output = test_support::git(
        dir,
        &["for-each-ref", "--format=%(refname)", "refs/remotes/"],
    );
    assert!(output.status.success(), "{output:?}");
    let mut names: Vec<String> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|name| name.strip_prefix("refs/remotes/"))
        .filter_map(|name| name.strip_suffix("/main"))
        .map(str::to_string)
        .collect();
    names.sort();
    names
}

/// Runs Fetch all here and `git fetch --all` in a twin; returns what each fetched.
fn fetch_all_and_git(dir: &Path, repo: &git2::Repository) -> (Vec<String>, Vec<String>) {
    let (twin_dir, _twin) = common::twin(dir);
    let outcome = fetch_all(
        repo,
        None,
        "all".into(),
        &mut no_credentials_for,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    let fetched = test_support::git(twin_dir.path(), &["fetch", "-q", "--all"]);
    assert!(fetched.status.success(), "git: {fetched:?}");
    let mut reported = outcome.fetched.clone();
    reported.sort();
    assert!(outcome.failed.is_empty(), "{outcome:?}");
    assert_eq!(reported, fetched_remotes(dir), "reported vs written");
    (fetched_remotes(dir), fetched_remotes(twin_dir.path()))
}

#[test]
fn fetch_all_leaves_out_a_remote_with_skip_fetch_all_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = repo_with_remotes(&["a", "b"], &[("remote.b.skipFetchAll", "true")]);

    let (ours, theirs) = fetch_all_and_git(dir.path(), &repo);

    assert_eq!(theirs, ["a"], "git");
    assert_eq!(ours, theirs);
}

#[test]
fn fetch_all_leaves_out_a_remote_with_skip_default_update_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = repo_with_remotes(&["a", "b"], &[("remote.b.skipDefaultUpdate", "yes")]);

    let (ours, theirs) = fetch_all_and_git(dir.path(), &repo);

    assert_eq!(theirs, ["a"], "git");
    assert_eq!(ours, theirs);
}

/// git reads both keys into one flag, the last one in the config deciding.
#[test]
fn the_last_of_skip_default_update_and_skip_fetch_all_decides_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = repo_with_remotes(
        &["a", "b", "c"],
        &[
            ("remote.b.skipDefaultUpdate", "true"),
            ("remote.b.skipFetchAll", "false"),
            ("remote.c.skipFetchAll", "false"),
            ("remote.c.skipDefaultUpdate", "on"),
        ],
    );

    let (ours, theirs) = fetch_all_and_git(dir.path(), &repo);

    assert_eq!(theirs, ["a", "b"], "git");
    assert_eq!(ours, theirs);
}

#[test]
fn the_background_fetch_leaves_out_a_remote_with_skip_fetch_all() {
    let (_up, dir, repo) = repo_with_remotes(&["a", "b"], &[("remote.b.skipFetchAll", "true")]);

    let outcome = fetch_all_as(
        TransferOperation::BackgroundFetch,
        &repo,
        None,
        "background".into(),
        &mut no_credentials_for,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    assert_eq!(outcome.fetched, ["a"]);
    assert!(outcome.failed.is_empty());
    assert_eq!(fetched_remotes(dir.path()), ["a"]);
}

#[test]
fn a_remote_with_skip_fetch_all_is_still_fetched_by_name() {
    let (_up, dir, repo) = repo_with_remotes(&["b"], &[("remote.b.skipFetchAll", "true")]);

    fetch_remote(
        &repo,
        "b",
        None,
        "one".into(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    assert_eq!(fetched_remotes(dir.path()), ["b"]);
}

/// `skipFetchAll` written without a value is true, as git reads a boolean.
#[test]
fn a_skip_fetch_all_without_a_value_is_true_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, dir, repo) = repo_with_remotes(&["a", "b"], &[]);
    let config = repo.path().join("config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("[remote \"b\"]\n\tskipFetchAll\n");
    std::fs::write(&config, text).unwrap();

    let (ours, theirs) = fetch_all_and_git(dir.path(), &repo);

    assert_eq!(theirs, ["a"], "git");
    assert_eq!(ours, theirs);
}
