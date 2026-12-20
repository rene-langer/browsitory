//! HTTPS sign-in through git's credential helpers (#1464): with no credential of Browsitory's
//! own, a fetch or push asks the helpers the user's config names (`credential.helper`,
//! `credential.<url>.helper`, `credential.useHttpPath`), as `git credential fill` does, and
//! tells them afterwards whether the server took the credential (`store`) or refused it
//! (`erase`). A helper set in the repository's own config never runs.
//!
//! The server is `test_support::HttpGitServer`, which lets a request through only with
//! `alice:s3cret` as Basic authentication. The helper is a script that notes each call (its
//! name, the operation and the request's protocol/host/path/username/password lines) and, for
//! `get`, answers with the `key=value` lines it was given. Every test that can compares the
//! notes of our transfer with those of `git fetch` (or `git push`) for the same config.

mod common;

use std::path::Path;

use git_core::remote::{
    fetch_all_as, fetch_remote, push_current_branch, BoxedCredentialProvider, CredentialProvider,
    RemoteError, TransferErrorKind, TransferOperation, TransferProgress, TransferReporter,
    MISSING_CREDENTIAL_ERROR,
};
use test_support::HttpGitServer;

const USER: &str = "alice";
const PASSWORD: &str = "s3cret";

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

/// Browsitory without a saved credential for the remote: what `RemoteCredentialProvider`
/// answers for an HTTPS remote then.
struct NoSavedCredential;

impl CredentialProvider for NoSavedCredential {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str(MISSING_CREDENTIAL_ERROR))
    }
}

/// A credential saved in Browsitory.
struct SavedCredential;

impl CredentialProvider for SavedCredential {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        git2::Cred::userpass_plaintext(USER, PASSWORD)
    }
}

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |acc, (i, byte)| {
            acc | (u32::from(*byte) << (16 - 8 * i))
        });
        for i in 0..4 {
            if i <= chunk.len() {
                text.push(TABLE[((value >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// A folder holding the bare `up.git` (`main`, one commit), served over HTTP to requests that
/// carry `alice:s3cret`.
fn served() -> (tempfile::TempDir, HttpGitServer) {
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
    let required = format!(
        "Authorization: Basic {}",
        base64(format!("{USER}:{PASSWORD}").as_bytes())
    );
    let server = HttpGitServer::start(root.path(), Some(&required));
    (root, server)
}

/// The helper script, in a folder of its own; it notes its calls in `log` next to it.
struct Helper {
    dir: tempfile::TempDir,
}

impl Helper {
    fn new() -> Self {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("helper.sh"),
            r#"#!/bin/sh
log="$(dirname "$0")/log"
name=$1
shift
for arg in "$@"; do op=$arg; done
echo "$name $op" >> "$log"
for arg in "$@"; do
  if [ "$arg" = env ]; then
    if [ -d .git ]; then in_repo=yes; else in_repo=no; fi
    echo "  env prompt=${GIT_TERMINAL_PROMPT-unset} gcm=${GCM_INTERACTIVE-unset} in-repo=$in_repo" >> "$log"
  fi
done
while IFS= read -r line; do
  case "$line" in
    protocol=*|host=*|path=*|username=*|password=*) echo "  $line" >> "$log" ;;
  esac
done
if [ "$op" = get ]; then
  for arg in "$@"; do
    case "$arg" in *=*) echo "$arg" ;; esac
  done
fi
"#,
        )
        .unwrap();
        Self { dir }
    }

    /// The `credential.helper` value that runs the script as `name`, answering `get` with
    /// `answers` (`key=value`; `env` notes the environment instead).
    fn command(&self, name: &str, answers: &[&str]) -> String {
        let script = self
            .dir
            .path()
            .join("helper.sh")
            .to_string_lossy()
            .replace('\\', "/");
        let mut command = format!("!sh '{script}' {name}");
        for answer in answers {
            command.push(' ');
            command.push_str(answer);
        }
        command
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }

    fn clear(&self) {
        let _ = std::fs::remove_file(self.dir.path().join("log"));
    }
}

/// `settings` (`credential` keys; `{base}` replaced with the server's base URL) as config file
/// text, each under a section header of its own, in this order.
fn config_text(server: &HttpGitServer, settings: &[(&str, &str)]) -> String {
    let mut text = String::new();
    for (key, value) in settings {
        let key = key.replace("{base}", &server.base);
        let rest = key.strip_prefix("credential.").expect("a credential key");
        let (header, name) = match rest.rsplit_once('.') {
            Some((url, name)) => (format!("[credential \"{url}\"]"), name),
            None => ("[credential]".to_string(), rest),
        };
        let value = value.replace('\\', "\\\\").replace('"', "\\\"");
        text.push_str(&format!("{header}\n\t{name} = \"{value}\"\n"));
    }
    text
}

/// A repository with remote `origin` = the served `up.git` and `settings` in the user's config
/// (`common::user_config`, which `git` reads as `GIT_CONFIG_GLOBAL`).
fn repo_for(
    server: &HttpGitServer,
    settings: &[(&str, &str)],
) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    repo.remote("origin", &server.url("up.git")).unwrap();
    std::fs::write(
        repo.path().join("user.gitconfig"),
        config_text(server, settings),
    )
    .unwrap();
    common::user_config(&repo);
    (dir, repo)
}

/// `git <args>` in `repo` with its user config as the global one and no terminal prompt.
fn git_with_user_config(repo: &git2::Repository, args: &[&str]) -> std::process::Output {
    test_support::git_command(repo.workdir().unwrap())
        .env("GIT_CONFIG_GLOBAL", repo.path().join("user.gitconfig"))
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .expect("run git")
}

fn fetch(
    repo: &git2::Repository,
    credentials: &mut dyn CredentialProvider,
) -> Result<(), RemoteError> {
    fetch_remote(
        repo,
        "origin",
        None,
        "fetch".into(),
        credentials,
        &mut Quiet,
        &|| false,
    )
}

/// Whether our fetch succeeded and the helper's notes of it, then the same for `git fetch`, each
/// from a server of its own, with `settings` in the user's config. The server's address reads
/// `{host}` in the notes.
fn notes_of_both_fetches(
    helper: &Helper,
    settings: &[(&str, &str)],
) -> ((bool, String), (bool, String)) {
    let (_root, server) = served();
    let (_dir, repo) = repo_for(&server, settings);
    let ours = fetch(&repo, &mut NoSavedCredential).is_ok();
    let our_notes = helper
        .log()
        .replace(&server.base, "{base}")
        .replace(server.base.trim_start_matches("http://"), "{host}");
    helper.clear();

    let (_git_root, git_server) = served();
    let (_git_dir, git_repo) = repo_for(&git_server, settings);
    let theirs = git_with_user_config(&git_repo, &["fetch", "-q", "origin"])
        .status
        .success();
    let their_notes = helper
        .log()
        .replace(&git_server.base, "{base}")
        .replace(git_server.base.trim_start_matches("http://"), "{host}");
    helper.clear();
    ((ours, our_notes), (theirs, their_notes))
}

#[test]
fn a_fetch_signs_in_with_the_user_s_credential_helper_as_git_fetch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=alice", "password=s3cret"]);

    let (ours, theirs) = notes_of_both_fetches(&helper, &[("credential.helper", &command)]);

    assert_eq!(
        ours,
        (
            true,
            "A get\n  protocol=http\n  host={host}\n\
             A store\n  protocol=http\n  host={host}\n  username=alice\n  password=s3cret\n"
                .to_string()
        )
    );
    assert_eq!(ours, theirs);
}

#[test]
fn the_fetched_branch_arrives() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=alice", "password=s3cret"]);
    let (_root, server) = served();
    let (_dir, repo) = repo_for(&server, &[("credential.helper", &command)]);

    fetch(&repo, &mut NoSavedCredential).unwrap();

    assert!(repo.find_reference("refs/remotes/origin/main").is_ok());
}

#[test]
fn a_helper_in_the_repository_s_own_config_never_runs() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=alice", "password=s3cret"]);
    let (_root, server) = served();
    let (_dir, repo) = repo_for(&server, &[]);
    repo.config()
        .unwrap()
        .set_str("credential.helper", &command)
        .unwrap();

    let error = fetch(&repo, &mut NoSavedCredential).unwrap_err();

    assert_eq!(
        error.transfer_error_kind(),
        TransferErrorKind::MissingCredential
    );
    assert_eq!(helper.log(), "");
}

#[test]
fn helpers_are_asked_in_order_until_one_completes_the_credential() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let first = helper.command("A", &["username=alice"]);
    let second = helper.command("B", &["password=s3cret"]);
    let third = helper.command("C", &["username=bob", "password=other"]);

    let (ours, theirs) = notes_of_both_fetches(
        &helper,
        &[
            ("credential.helper", &first),
            ("credential.helper", &second),
            ("credential.helper", &third),
        ],
    );

    assert!(ours.0, "our fetch: {}", ours.1);
    assert!(ours.1.starts_with(
        "A get\n  protocol=http\n  host={host}\n\
         B get\n  protocol=http\n  host={host}\n  username=alice\n\
         A store\n"
    ));
    assert!(!ours.1.contains("C get"), "{}", ours.1);
    assert_eq!(ours, theirs);
}

#[test]
fn an_empty_helper_value_drops_the_helpers_before_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let dropped = helper.command("A", &["username=bob", "password=other"]);
    let kept = helper.command("B", &["username=alice", "password=s3cret"]);

    let (ours, theirs) = notes_of_both_fetches(
        &helper,
        &[
            ("credential.helper", &dropped),
            ("credential.helper", ""),
            ("credential.helper", &kept),
        ],
    );

    assert!(ours.0, "our fetch: {}", ours.1);
    assert!(!ours.1.contains("A "), "{}", ours.1);
    assert_eq!(ours, theirs);
}

#[test]
fn a_url_specific_helper_runs_only_for_its_url() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let matching = helper.command("A", &["username=alice", "password=s3cret"]);
    let other = helper.command("B", &["username=bob", "password=other"]);

    let (ours, theirs) = notes_of_both_fetches(
        &helper,
        &[
            ("credential.http://other.invalid.helper", &other),
            ("credential.{base}.helper", &matching),
        ],
    );

    assert!(ours.0, "our fetch: {}", ours.1);
    assert!(ours.1.starts_with("A get\n"), "{}", ours.1);
    assert!(!ours.1.contains("B "), "{}", ours.1);
    assert_eq!(ours, theirs);
}

#[test]
fn use_http_path_hands_the_helper_the_repository_s_path() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=alice", "password=s3cret"]);

    let (ours, theirs) = notes_of_both_fetches(
        &helper,
        &[
            ("credential.helper", &command),
            ("credential.useHttpPath", "true"),
        ],
    );

    assert!(
        ours.1
            .starts_with("A get\n  protocol=http\n  host={host}\n  path=up.git\n"),
        "{}",
        ours.1
    );
    assert_eq!(ours, theirs);
}

#[test]
fn a_refused_credential_is_erased_and_the_fetch_fails() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=alice", "password=wrong"]);

    let (ours, theirs) = notes_of_both_fetches(&helper, &[("credential.helper", &command)]);

    assert_eq!(
        ours,
        (
            false,
            "A get\n  protocol=http\n  host={host}\n\
             A erase\n  protocol=http\n  host={host}\n  username=alice\n  password=wrong\n"
                .to_string()
        )
    );
    assert_eq!(ours, theirs);
}

#[test]
fn a_refused_credential_reports_a_missing_credential() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=alice", "password=wrong"]);
    let (_root, server) = served();
    let (_dir, repo) = repo_for(&server, &[("credential.helper", &command)]);

    let error = fetch(&repo, &mut NoSavedCredential).unwrap_err();

    assert_eq!(
        error.transfer_error_kind(),
        TransferErrorKind::MissingCredential
    );
}

#[test]
fn quit_stops_asking_helpers() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let quitting = helper.command("A", &["quit=1"]);
    let later = helper.command("B", &["username=alice", "password=s3cret"]);

    let (ours, theirs) = notes_of_both_fetches(
        &helper,
        &[
            ("credential.helper", &quitting),
            ("credential.helper", &later),
        ],
    );

    assert_eq!(
        ours,
        (false, "A get\n  protocol=http\n  host={host}\n".to_string())
    );
    assert_eq!(ours, theirs);
}

#[test]
fn a_credential_saved_in_browsitory_wins_over_the_helpers() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=bob", "password=other"]);
    let (_root, server) = served();
    let (_dir, repo) = repo_for(&server, &[("credential.helper", &command)]);

    fetch(&repo, &mut SavedCredential).unwrap();

    assert_eq!(helper.log(), "");
}

#[test]
fn a_push_signs_in_with_the_helper_and_stores_the_credential() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=alice", "password=s3cret"]);
    let (root, server) = served();
    let (dir, repo) = repo_for(&server, &[("credential.helper", &command)]);
    fetch(&repo, &mut NoSavedCredential).unwrap();
    git(dir.path(), &["checkout", "-q", "-b", "main", "origin/main"]);
    common::write_file(dir.path(), "f", "two\n");
    git(dir.path(), &["commit", "-q", "-am", "two"]);
    helper.clear();

    push_current_branch(
        &repo,
        "origin",
        true,
        &mut NoSavedCredential,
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
    let host = server.base.trim_start_matches("http://");
    assert_eq!(
        helper.log(),
        format!(
            "A get\n  protocol=http\n  host={host}\n\
             A store\n  protocol=http\n  host={host}\n  username=alice\n  password=s3cret\n"
        )
    );
}

fn background_fetch(repo: &git2::Repository) -> Vec<(String, TransferErrorKind)> {
    fetch_all_as(
        TransferOperation::BackgroundFetch,
        repo,
        None,
        "background".into(),
        &mut |_name: &str| -> Result<BoxedCredentialProvider<'static>, RemoteError> {
            Ok(Box::new(NoSavedCredential))
        },
        &mut Quiet,
        &|| false,
    )
    .unwrap()
    .failed
}

/// As a saved token (`CredentialSession`), a helper may make the system ask to unlock its
/// store (a keychain, a keyring): the background fetch asks only a helper that already answered
/// a transfer the user started in this process.
#[test]
fn a_background_fetch_never_asks_a_helper_first() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["username=alice", "password=s3cret"]);
    let (_root, server) = served();
    let (_dir, repo) = repo_for(&server, &[("credential.helper", &command)]);

    let failed = background_fetch(&repo);

    assert_eq!(
        failed,
        [("origin".to_string(), TransferErrorKind::MissingCredential)]
    );
    assert_eq!(helper.log(), "");
}

#[test]
fn a_background_fetch_asks_a_helper_that_answered_before_not_to_prompt() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["env", "username=alice", "password=s3cret"]);
    let (_root, server) = served();
    let (_dir, repo) = repo_for(&server, &[("credential.helper", &command)]);
    fetch(&repo, &mut NoSavedCredential).unwrap();
    helper.clear();

    let failed = background_fetch(&repo);

    assert_eq!(failed, []);
    let log = helper.log();
    assert!(
        log.starts_with("A get\n  env prompt=0 gcm=never in-repo=no\n"),
        "{log}"
    );
}

#[test]
fn a_fetch_the_user_started_leaves_prompts_to_the_helper_and_runs_it_outside_the_repository() {
    if !test_support::require_tool("git") {
        return;
    }
    let helper = Helper::new();
    let command = helper.command("A", &["env", "username=alice", "password=s3cret"]);
    let (_root, server) = served();
    let (_dir, repo) = repo_for(&server, &[("credential.helper", &command)]);

    fetch(&repo, &mut NoSavedCredential).unwrap();

    let log = helper.log();
    assert!(
        log.starts_with("A get\n  env prompt=unset gcm=unset in-repo=no\n"),
        "{log}"
    );
}
