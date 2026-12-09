//! Pushing up to a commit (#1398) and pushing notes (#1377), as `git push <remote>
//! <commit>:<branch>` and `git push <remote> refs/notes/commits` do: the remote branch moves to
//! the commit and the remote-tracking ref follows it while the local branch stays; a commit
//! goes where Push sends the current branch (its `remote.<name>.push` mapping included) or to a
//! named branch; the notes ref (`core.notesRef`, else `refs/notes/commits`) goes to the same
//! ref. Never forced, `pre-push` gets git's lines, and the progress names the operation.

mod common;

use std::path::{Path, PathBuf};

use git2::Repository;
use git_core::remote::{
    current_upstream, push_commit, push_notes, CredentialProvider, RemoteError, TransferOperation,
    TransferProgress, TransferReporter,
};
use tempfile::TempDir;

#[derive(Default)]
struct Events(Vec<TransferProgress>);
impl TransferReporter for Events {
    fn report(&mut self, event: TransferProgress) {
        self.0.push(event);
    }
}

struct NoCredentials;
impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _: &str,
        _: Option<&str>,
        _: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("no credentials for a local remote"))
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

struct Fixture {
    _root: TempDir,
    bare: PathBuf,
    local_dir: PathBuf,
    local: Repository,
    /// `main`'s commits: first (pushed), second, third (local only).
    first: String,
    second: String,
    third: String,
}

/// `bare` and `local`, whose `main` tracks `origin/main` at first; second and third are local.
fn fixture() -> Fixture {
    let root = TempDir::new().unwrap();
    let bare = root.path().join("bare.git");
    let local_dir = root.path().join("local");
    git(
        root.path(),
        &["init", "-q", "--bare", "-b", "main", "bare.git"],
    );
    git(root.path(), &["init", "-q", "-b", "main", "local"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(&local_dir, &["config", key, value]);
    }
    let mut ids = Vec::new();
    for name in ["first", "second", "third"] {
        std::fs::write(local_dir.join(name), name).unwrap();
        git(&local_dir, &["add", name]);
        git(&local_dir, &["commit", "-q", "-m", name]);
        ids.push(git(&local_dir, &["rev-parse", "HEAD"]).trim().to_string());
        if name == "first" {
            git(
                &local_dir,
                &["remote", "add", "origin", bare.to_str().unwrap()],
            );
            git(&local_dir, &["push", "-q", "-u", "origin", "main"]);
        }
    }
    let local = Repository::open(&local_dir).unwrap();
    Fixture {
        _root: root,
        bare,
        local_dir,
        local,
        first: ids[0].clone(),
        second: ids[1].clone(),
        third: ids[2].clone(),
    }
}

fn bare_ref(fixture: &Fixture, name: &str) -> Option<String> {
    Repository::open_bare(&fixture.bare)
        .unwrap()
        .refname_to_id(name)
        .ok()
        .map(|id| id.to_string())
}

fn local_ref(fixture: &Fixture, name: &str) -> Option<String> {
    fixture
        .local
        .refname_to_id(name)
        .ok()
        .map(|id| id.to_string())
}

fn push_commit_of(
    fixture: &Fixture,
    commit: &str,
    branch: Option<&str>,
    events: &mut Events,
) -> Result<(), RemoteError> {
    push_commit(
        &fixture.local,
        "origin",
        commit,
        branch,
        false,
        &mut NoCredentials,
        events,
        &|| false,
    )
}

fn push_notes_of(fixture: &Fixture, events: &mut Events) -> Result<(), RemoteError> {
    push_notes(
        &fixture.local,
        "origin",
        false,
        &mut NoCredentials,
        events,
        &|| false,
    )
}

#[test]
fn a_commit_goes_to_the_upstream_branch_and_the_local_branch_stays() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let mut events = Events::default();

    push_commit_of(&fixture, &fixture.second, None, &mut events).unwrap();

    assert_eq!(
        bare_ref(&fixture, "refs/heads/main"),
        Some(fixture.second.clone())
    );
    // git moves the remote-tracking ref to what it pushed.
    assert_eq!(
        local_ref(&fixture, "refs/remotes/origin/main"),
        Some(fixture.second.clone())
    );
    assert_eq!(
        local_ref(&fixture, "refs/heads/main"),
        Some(fixture.third.clone())
    );
    let upstream = current_upstream(&fixture.local).unwrap().unwrap();
    assert_eq!((upstream.ahead, upstream.behind), (Some(1), Some(0)));
    assert!(events
        .0
        .iter()
        .all(|event| event.operation == TransferOperation::PushCommit));
    assert!(!events.0.is_empty());
}

#[test]
fn the_remote_tracking_ref_ends_where_git_push_of_the_commit_leaves_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let spec = format!("{}:main", fixture.second);
    git(&fixture.local_dir, &["push", "-q", "origin", &spec]);
    let by_git = (
        bare_ref(&fixture, "refs/heads/main"),
        local_ref(&fixture, "refs/remotes/origin/main"),
    );
    git(
        &fixture.local_dir,
        &[
            "push",
            "-q",
            "-f",
            "origin",
            &format!("{}:main", fixture.first),
        ],
    );
    assert_eq!(
        local_ref(&fixture, "refs/remotes/origin/main"),
        Some(fixture.first.clone())
    );

    push_commit_of(&fixture, &fixture.second, None, &mut Events::default()).unwrap();

    let by_app = (
        bare_ref(&fixture, "refs/heads/main"),
        local_ref(&fixture, "refs/remotes/origin/main"),
    );
    assert_eq!(by_app, by_git);
}

#[test]
fn a_commit_can_go_to_a_named_remote_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();

    push_commit_of(
        &fixture,
        &fixture.second,
        Some("review"),
        &mut Events::default(),
    )
    .unwrap();

    assert_eq!(
        bare_ref(&fixture, "refs/heads/review"),
        Some(fixture.second.clone())
    );
    assert_eq!(
        bare_ref(&fixture, "refs/heads/main"),
        Some(fixture.first.clone())
    );
    assert_eq!(
        local_ref(&fixture, "refs/remotes/origin/review"),
        Some(fixture.second.clone())
    );
}

#[test]
fn a_commit_follows_the_remote_s_push_refspec_as_push_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    git(
        &fixture.local_dir,
        &[
            "config",
            "remote.origin.push",
            "refs/heads/main:refs/for/main",
        ],
    );

    push_commit_of(&fixture, &fixture.second, None, &mut Events::default()).unwrap();

    assert_eq!(
        bare_ref(&fixture, "refs/for/main"),
        Some(fixture.second.clone())
    );
    assert_eq!(
        bare_ref(&fixture, "refs/heads/main"),
        Some(fixture.first.clone())
    );
}

#[test]
fn a_commit_that_is_not_a_fast_forward_is_refused_and_the_remote_stays() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    push_commit_of(&fixture, &fixture.third, None, &mut Events::default()).unwrap();

    let error =
        push_commit_of(&fixture, &fixture.second, None, &mut Events::default()).unwrap_err();

    assert!(matches!(error, RemoteError::NonFastForward), "{error:?}");
    assert_eq!(
        bare_ref(&fixture, "refs/heads/main"),
        Some(fixture.third.clone())
    );
}

#[test]
fn an_invalid_remote_branch_name_is_refused_before_connecting() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    for name in ["", "refs/heads/x", "+main", "a..b"] {
        let result = push_commit_of(
            &fixture,
            &fixture.second,
            Some(name),
            &mut Events::default(),
        );
        assert!(result.is_err(), "{name:?} was accepted");
    }
    assert_eq!(
        bare_ref(&fixture, "refs/heads/main"),
        Some(fixture.first.clone())
    );
}

#[test]
fn an_unknown_commit_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let missing = "0123456789abcdef0123456789abcdef01234567";
    assert!(push_commit_of(&fixture, missing, None, &mut Events::default()).is_err());
    assert!(push_commit_of(&fixture, "main~1", None, &mut Events::default()).is_err());
    assert_eq!(
        bare_ref(&fixture, "refs/heads/main"),
        Some(fixture.first.clone())
    );
}

/// Installs a `pre-push` that writes its arguments and input to `record`.
#[cfg(unix)]
fn record_pre_push(fixture: &Fixture, record: &Path) {
    common::install_hook(
        &fixture.local_dir.join(".git/hooks"),
        "pre-push",
        &format!(r#"echo "$1 $2" > '{0}'; cat >> '{0}'"#, record.display()),
    );
}

#[cfg(unix)]
#[test]
fn pre_push_gets_the_lines_git_gives_it_for_a_commit() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let record = fixture.local_dir.join("pre-push.txt");
    record_pre_push(&fixture, &record);
    let spec = format!("{}:main", fixture.second);
    git(&fixture.local_dir, &["push", "-q", "origin", &spec]);
    let by_git = std::fs::read_to_string(&record).unwrap();
    let back = format!("{}:main", fixture.first);
    git(
        &fixture.local_dir,
        &["push", "-q", "-f", "--no-verify", "origin", &back],
    );

    push_commit_of(&fixture, &fixture.second, None, &mut Events::default()).unwrap();

    assert_eq!(std::fs::read_to_string(&record).unwrap(), by_git);
    assert!(by_git.contains(&format!("{0} {0} refs/heads/main", fixture.second)));
}

#[test]
fn notes_go_to_the_same_ref_on_the_remote() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    git(
        &fixture.local_dir,
        &["notes", "add", "-m", "deployed", "HEAD"],
    );
    let mut events = Events::default();

    push_notes_of(&fixture, &mut events).unwrap();

    assert_eq!(
        bare_ref(&fixture, "refs/notes/commits"),
        local_ref(&fixture, "refs/notes/commits")
    );
    assert!(bare_ref(&fixture, "refs/notes/commits").is_some());
    assert_eq!(
        bare_ref(&fixture, "refs/heads/main"),
        Some(fixture.first.clone())
    );
    assert!(!events.0.is_empty());
    assert!(events
        .0
        .iter()
        .all(|event| event.operation == TransferOperation::PushNotes));
}

#[test]
fn notes_push_the_ref_core_notes_ref_names() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    git(
        &fixture.local_dir,
        &["config", "core.notesRef", "refs/notes/review"],
    );
    git(
        &fixture.local_dir,
        &["notes", "add", "-m", "looks good", "HEAD"],
    );

    push_notes_of(&fixture, &mut Events::default()).unwrap();

    assert_eq!(
        bare_ref(&fixture, "refs/notes/review"),
        local_ref(&fixture, "refs/notes/review")
    );
    assert!(bare_ref(&fixture, "refs/notes/review").is_some());
    assert_eq!(bare_ref(&fixture, "refs/notes/commits"), None);
}

#[test]
fn notes_that_are_not_a_fast_forward_are_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    git(&fixture.local_dir, &["notes", "add", "-m", "one", "HEAD"]);
    push_notes_of(&fixture, &mut Events::default()).unwrap();
    let pushed = bare_ref(&fixture, "refs/notes/commits");
    git(
        &fixture.local_dir,
        &["update-ref", "-d", "refs/notes/commits"],
    );
    git(&fixture.local_dir, &["notes", "add", "-m", "two", "HEAD"]);

    let error = push_notes_of(&fixture, &mut Events::default()).unwrap_err();

    assert!(matches!(error, RemoteError::NonFastForward), "{error:?}");
    assert_eq!(bare_ref(&fixture, "refs/notes/commits"), pushed);
}

#[test]
fn without_notes_there_is_nothing_to_push() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();

    let error = push_notes_of(&fixture, &mut Events::default()).unwrap_err();

    assert!(
        matches!(&error, RemoteError::NoNotes(name) if name == "refs/notes/commits"),
        "{error:?}"
    );
}

#[cfg(unix)]
#[test]
fn pre_push_gets_the_lines_git_gives_it_for_notes() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    git(
        &fixture.local_dir,
        &["notes", "add", "-m", "deployed", "HEAD"],
    );
    let record = fixture.local_dir.join("pre-push.txt");
    record_pre_push(&fixture, &record);
    git(
        &fixture.local_dir,
        &["push", "-q", "origin", "refs/notes/commits"],
    );
    let by_git = std::fs::read_to_string(&record).unwrap();
    git(
        &fixture.local_dir,
        &["push", "-q", "--no-verify", "origin", ":refs/notes/commits"],
    );

    push_notes_of(&fixture, &mut Events::default()).unwrap();

    assert_eq!(std::fs::read_to_string(&record).unwrap(), by_git);
}

#[test]
fn an_invalid_notes_ref_is_an_error_not_missing_notes() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    git(
        &fixture.local_dir,
        &["config", "core.notesRef", "refs/notes/a..b"],
    );

    let error = push_notes_of(&fixture, &mut Events::default()).unwrap_err();

    assert!(matches!(error, RemoteError::Git(_)), "{error:?}");
}
