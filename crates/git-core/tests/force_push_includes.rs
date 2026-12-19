//! Force push with a lease pinned to what the confirmation showed, and git's
//! `--force-if-includes` check (#1493): the remote-tracking tip must have been on the local
//! branch (its reflog) at some point, or the push is refused before anything is sent.
mod common;

use std::path::{Path, PathBuf};

use git_core::force_push::{
    check_shown, force_push_as_shown, force_push_preview, ForcePushPreview, ShownLease,
};
use git_core::remote::{CredentialProvider, RemoteError, TransferProgress, TransferReporter};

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

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn rev(dir: &Path, name: &str) -> String {
    let output = test_support::git(dir, &["rev-parse", name]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn commit(dir: &Path, file: &str, message: &str) {
    common::write_file(dir, file, message);
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", message]);
}

struct Fixture {
    _root: tempfile::TempDir,
    remote: PathBuf,
    me: PathBuf,
}

/// `me` pushed three commits to `main`. With `colleague`, someone else then pushed one more,
/// which `me` fetched; with `integrate`, `me` also fast-forwarded to it. Finally `me` amends its
/// last commit, so `main` and `origin/main` have diverged.
fn scenario(colleague: bool, integrate: bool) -> Fixture {
    let root = tempfile::TempDir::new().unwrap();
    let remote = root.path().join("remote.git");
    let me = root.path().join("me");
    git(
        root.path(),
        &["init", "-q", "--bare", "-b", "main", "remote.git"],
    );
    git(root.path(), &["clone", "-q", "remote.git", "me"]);
    for (name, value) in [("user.name", "Me"), ("user.email", "me@example.com")] {
        git(&me, &["config", name, value]);
    }
    git(&me, &["checkout", "-q", "-b", "main"]);
    for n in 1..=3 {
        commit(&me, &format!("f{n}"), &format!("mine {n}"));
    }
    git(&me, &["push", "-q", "-u", "origin", "main"]);
    if colleague {
        let col = root.path().join("col");
        git(root.path(), &["clone", "-q", "remote.git", "col"]);
        for (name, value) in [
            ("user.name", "Colleague"),
            ("user.email", "col@example.com"),
        ] {
            git(&col, &["config", name, value]);
        }
        commit(&col, "theirs", "their work");
        git(&col, &["push", "-q", "origin", "main"]);
        git(&me, &["fetch", "-q"]);
        if integrate {
            git(&me, &["merge", "-q", "--ff-only", "origin/main"]);
        }
    }
    git(&me, &["commit", "-q", "--amend", "-m", "mine, rewritten"]);
    Fixture {
        _root: root,
        remote,
        me,
    }
}

/// Whether git itself force-pushes `me`'s `main` with `--force-with-lease --force-if-includes`.
fn git_would_push(fixture: &Fixture) -> bool {
    let output = test_support::git(
        &fixture.me,
        &[
            "push",
            "--dry-run",
            "--force-with-lease",
            "--force-if-includes",
            "origin",
            "main",
        ],
    );
    output.status.success()
}

fn shown(preview: &ForcePushPreview) -> Vec<ShownLease> {
    preview
        .targets
        .iter()
        .map(|target| ShownLease {
            destination: target.destination.clone(),
            tip: target.tip.clone(),
        })
        .collect()
}

fn push(fixture: &Fixture, leases: &[ShownLease]) -> Result<(), RemoteError> {
    let repo = git2::Repository::open(&fixture.me).unwrap();
    force_push_as_shown(
        &repo,
        "origin",
        false,
        leases,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
}

fn remote_main(fixture: &Fixture) -> String {
    rev(&fixture.remote, "refs/heads/main")
}

#[test]
fn rewriting_your_own_pushed_commits_is_force_pushed_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = scenario(false, false);
    assert!(git_would_push(&fixture), "git's own verdict");
    let repo = git2::Repository::open(&fixture.me).unwrap();
    let preview = force_push_preview(&repo, "origin").unwrap();

    push(&fixture, &shown(&preview)).unwrap();

    assert_eq!(remote_main(&fixture), rev(&fixture.me, "HEAD"));
}

#[test]
fn a_fetched_commit_you_never_had_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = scenario(true, false);
    assert!(!git_would_push(&fixture), "git's own verdict");
    let before = remote_main(&fixture);
    let repo = git2::Repository::open(&fixture.me).unwrap();
    let preview = force_push_preview(&repo, "origin").unwrap();

    let error = push(&fixture, &shown(&preview)).unwrap_err();

    assert_eq!(
        error.to_string(),
        "origin/main has commits you never had locally (1 by Colleague). Pull or review them \
         first."
    );
    assert_eq!(remote_main(&fixture), before, "the remote is untouched");
}

#[test]
fn a_fetched_commit_you_integrated_is_force_pushed_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = scenario(true, true);
    assert!(git_would_push(&fixture), "git's own verdict");
    let repo = git2::Repository::open(&fixture.me).unwrap();
    let preview = force_push_preview(&repo, "origin").unwrap();

    push(&fixture, &shown(&preview)).unwrap();

    assert_eq!(remote_main(&fixture), rev(&fixture.me, "HEAD"));
}

#[test]
fn the_preview_separates_your_earlier_versions_from_commits_you_never_had() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = scenario(true, false);
    let repo = git2::Repository::open(&fixture.me).unwrap();

    let preview = force_push_preview(&repo, "origin").unwrap();

    assert_eq!(preview.targets.len(), 1);
    let target = &preview.targets[0];
    assert_eq!(target.destination, "refs/heads/main");
    assert_eq!(target.tracking.as_deref(), Some("origin/main"));
    assert_eq!(
        target.tip.as_deref(),
        Some(rev(&fixture.me, "origin/main").as_str())
    );
    let summaries = |commits: &[git_core::force_push::LostCommit]| {
        commits
            .iter()
            .map(|c| (c.summary.clone(), c.author.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(target.rewritten.count, 1);
    assert_eq!(
        summaries(&target.rewritten.commits),
        vec![("mine 3".to_string(), "Me".to_string())]
    );
    assert_eq!(target.foreign.count, 1);
    assert_eq!(
        summaries(&target.foreign.commits),
        vec![("their work".to_string(), "Colleague".to_string())]
    );
}

#[test]
fn the_preview_of_a_rewrite_of_your_own_commits_lists_no_foreign_ones() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = scenario(false, false);
    let repo = git2::Repository::open(&fixture.me).unwrap();

    let preview = force_push_preview(&repo, "origin").unwrap();

    let target = &preview.targets[0];
    assert_eq!(target.rewritten.count, 1);
    assert_eq!(target.foreign.count, 0);
    assert!(target.foreign.commits.is_empty());
}

#[test]
fn a_fetch_after_the_confirmation_was_shown_refuses_the_push() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = scenario(false, false);
    let repo = git2::Repository::open(&fixture.me).unwrap();
    let preview = force_push_preview(&repo, "origin").unwrap();
    // A background fetch lands while the confirmation is open.
    let col = fixture._root.path().join("col");
    git(fixture._root.path(), &["clone", "-q", "remote.git", "col"]);
    for (name, value) in [
        ("user.name", "Colleague"),
        ("user.email", "col@example.com"),
    ] {
        git(&col, &["config", name, value]);
    }
    commit(&col, "theirs", "their work");
    git(&col, &["push", "-q", "origin", "main"]);
    git(&fixture.me, &["fetch", "-q"]);
    let before = remote_main(&fixture);

    let error = push(&fixture, &shown(&preview)).unwrap_err();

    assert_eq!(
        error.to_string(),
        "origin/main changed since the force push was shown to you (a fetch brought new \
         commits). Review it and force push again."
    );
    assert_eq!(remote_main(&fixture), before, "the remote is untouched");
}

/// `check_shown` alone (the worker's up-front refusal) refuses what `force_push_as_shown` does:
/// a tip never had locally, and a lease that isn't the one shown.
#[test]
fn check_shown_refuses_a_tip_never_had_and_a_lease_not_shown() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = scenario(true, false);
    let repo = git2::Repository::open(&fixture.me).unwrap();
    let preview = force_push_preview(&repo, "origin").unwrap();

    let never_had = check_shown(&repo, "origin", &shown(&preview)).unwrap_err();
    assert!(
        matches!(never_had, RemoteError::NotIntegrated { .. }),
        "{never_had:?}"
    );
    let stale = check_shown(&repo, "origin", &[]).unwrap_err();
    assert!(
        matches!(stale, RemoteError::LeaseMovedSinceShown { .. }),
        "{stale:?}"
    );

    let own = scenario(false, false);
    let repo = git2::Repository::open(&own.me).unwrap();
    let preview = force_push_preview(&repo, "origin").unwrap();
    check_shown(&repo, "origin", &shown(&preview)).unwrap();
}

/// A branch that contains the remote-tracking tip is pushed whatever its reflog says: the remote
/// loses nothing. Here it has no reflog at all (`core.logAllRefUpdates=false`), where git's
/// `--force-if-includes` refuses even this fast-forward; Browsitory deliberately doesn't (#1493).
#[test]
fn a_branch_that_contains_the_tip_is_pushed_without_a_reflog_unlike_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = scenario(false, false);
    git(&fixture.me, &["reset", "-q", "--hard", "origin/main"]);
    git(&fixture.me, &["config", "core.logAllRefUpdates", "false"]);
    std::fs::remove_file(fixture.me.join(".git/logs/refs/heads/main")).unwrap();
    commit(&fixture.me, "f4", "mine 4");
    assert!(!git_would_push(&fixture), "git's own verdict");
    let repo = git2::Repository::open(&fixture.me).unwrap();
    let preview = force_push_preview(&repo, "origin").unwrap();

    push(&fixture, &shown(&preview)).unwrap();

    assert_eq!(remote_main(&fixture), rev(&fixture.me, "HEAD"));
}
