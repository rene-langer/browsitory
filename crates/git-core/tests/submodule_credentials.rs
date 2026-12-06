//! Submodule fetches ask the caller's credential provider (#1287): Update (fresh and checked
//! out, plain and recursive), Update all, Add submodule and a clone's submodules. The server is
//! `test_support::AuthServer`, which answers every request with a Basic challenge, as a private
//! repository over HTTP does.

mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use git2::Repository;
use git_core::clone::{clone_repo, CloneOptions};
use git_core::remote::{
    CredentialProvider, TransferProgress, TransferReporter, CREDENTIAL_STORE_FAILURE_ERROR,
    MISSING_CREDENTIAL_ERROR, SSH_AGENT_FAILURE_ERROR,
};
use git_core::submodule::{
    add_submodule, update_all_submodules_with_credentials, update_submodule_with_credentials,
    AddSubmoduleOptions, SubmoduleError,
};
use test_support::AuthServer;

/// Answers every ask with the error `error`, noting each URL it was asked for.
#[derive(Clone)]
struct Refusing {
    error: &'static str,
    asked: Rc<RefCell<Vec<String>>>,
}

impl Refusing {
    fn new(error: &'static str) -> Self {
        Self {
            error,
            asked: Rc::default(),
        }
    }

    fn first_asked(&self) -> Option<String> {
        self.asked.borrow().first().cloned()
    }
}

impl CredentialProvider for Refusing {
    fn credential(
        &mut self,
        url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        self.asked.borrow_mut().push(url.to_string());
        Err(git2::Error::from_str(self.error))
    }
}

struct Quiet;
impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let all: Vec<&str> = ["-c", "protocol.file.allow=always"]
        .iter()
        .chain(args)
        .copied()
        .collect();
    let output = test_support::git(dir, &all);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn commit(dir: &Path, message: &str) {
    git_ok(
        dir,
        &[
            "-c",
            "user.name=Test User",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
}

fn repo_with(path: &Path, name: &str, contents: &str) {
    std::fs::create_dir_all(path).unwrap();
    git_ok(path, &["init", "-q", "-b", "main"]);
    common::write_file(path, name, contents);
    git_ok(path, &["add", "-A"]);
    commit(path, "initial");
}

/// `d/child` (`a.txt`), and `d/super` holding it as the submodule `child` with the URL `url` in
/// `.gitmodules`.
fn superproject(d: &Path, url: &str) -> PathBuf {
    repo_with(&d.join("child"), "a.txt", "a\n");
    let sup = d.join("super");
    repo_with(&sup, "README", "super\n");
    git_ok(
        &sup,
        &["submodule", "add", "-q", &text(&d.join("child")), "child"],
    );
    git_ok(
        &sup,
        &["config", "-f", ".gitmodules", "submodule.child.url", url],
    );
    git_ok(&sup, &["add", ".gitmodules"]);
    commit(&sup, "add child");
    sup
}

/// `d/ours`, a clone of [`superproject`] with the submodule initialized (its URL `url` in the
/// config), not checked out.
fn fresh(d: &Path, url: &str) -> PathBuf {
    superproject(d, url);
    git_ok(d, &["clone", "-q", &text(&d.join("super")), "ours"]);
    let ours = d.join("ours");
    git_ok(&ours, &["submodule", "init"]);
    ours
}

/// `d/ours` with the submodule checked out from the local `child`, then its gitlink moved to a
/// commit only `child` has, and the submodule's `origin` pointed at `url`: an update must fetch
/// that commit from `url`.
fn checked_out_behind(d: &Path, url: &str) -> PathBuf {
    let ours = fresh(d, &text(&d.join("child")));
    git_ok(&ours, &["submodule", "update", "-q"]);
    let child = d.join("child");
    common::write_file(&child, "b.txt", "b\n");
    git_ok(&child, &["add", "-A"]);
    commit(&child, "second");
    let target = git_ok(&child, &["rev-parse", "HEAD"]);
    let cacheinfo = format!("160000,{},child", target.trim());
    git_ok(&ours, &["update-index", "--cacheinfo", &cacheinfo]);
    git_ok(&ours.join("child"), &["remote", "set-url", "origin", url]);
    ours
}

fn open(path: &Path) -> Repository {
    Repository::open(path).unwrap()
}

#[test]
fn updating_a_fresh_submodule_asks_the_provider_for_its_url() {
    if !test_support::require_tool("git") {
        return;
    }
    let server = AuthServer::start();
    let url = server.url("child.git");
    for recursive in [false, true] {
        let dir = tempfile::TempDir::new().unwrap();
        let ours = fresh(dir.path(), &url);
        let mut provider = Refusing::new(MISSING_CREDENTIAL_ERROR);

        let error =
            update_submodule_with_credentials(&open(&ours), "child", recursive, &mut provider)
                .unwrap_err();

        assert!(
            matches!(error, SubmoduleError::MissingCredential),
            "recursive {recursive}: {error:?}"
        );
        assert_eq!(
            provider.first_asked(),
            Some(url.clone()),
            "recursive {recursive}"
        );
    }
}

#[test]
fn updating_a_checked_out_submodule_asks_the_provider_for_its_origin() {
    if !test_support::require_tool("git") {
        return;
    }
    let server = AuthServer::start();
    let url = server.url("child.git");
    for recursive in [false, true] {
        let dir = tempfile::TempDir::new().unwrap();
        let ours = checked_out_behind(dir.path(), &url);
        let mut provider = Refusing::new(MISSING_CREDENTIAL_ERROR);

        let error =
            update_submodule_with_credentials(&open(&ours), "child", recursive, &mut provider)
                .unwrap_err();

        assert!(
            matches!(error, SubmoduleError::MissingCredential),
            "recursive {recursive}: {error:?}"
        );
        assert_eq!(
            provider.first_asked(),
            Some(url.clone()),
            "recursive {recursive}"
        );
    }
}

/// The provider's SSH agent and credential store failures keep their kind; any other error is
/// libgit2's.
#[test]
fn a_provider_failure_is_reported_by_its_kind() {
    if !test_support::require_tool("git") {
        return;
    }
    let server = AuthServer::start();
    let url = server.url("child.git");
    let dir = tempfile::TempDir::new().unwrap();
    let ours = fresh(dir.path(), &url);
    let update = |error: &'static str| {
        update_submodule_with_credentials(&open(&ours), "child", false, &mut Refusing::new(error))
            .unwrap_err()
    };

    let error = update(SSH_AGENT_FAILURE_ERROR);
    assert!(
        matches!(error, SubmoduleError::SshAgentFailure),
        "{error:?}"
    );
    let error = update(CREDENTIAL_STORE_FAILURE_ERROR);
    assert!(
        matches!(error, SubmoduleError::CredentialStoreFailure),
        "{error:?}"
    );
    let error = update("something else");
    assert!(matches!(error, SubmoduleError::Git(_)), "{error:?}");
}

#[test]
fn update_all_asks_the_provider_and_reports_the_failure_by_kind() {
    if !test_support::require_tool("git") {
        return;
    }
    let server = AuthServer::start();
    let url = server.url("child.git");
    let dir = tempfile::TempDir::new().unwrap();
    let ours = fresh(dir.path(), &url);
    let mut provider = Refusing::new(MISSING_CREDENTIAL_ERROR);

    let error =
        update_all_submodules_with_credentials(&open(&ours), false, &mut provider).unwrap_err();

    let SubmoduleError::Failures(failures) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(failures.failures.len(), 1);
    assert_eq!(failures.failures[0].path, "child");
    assert!(
        matches!(
            failures.failures[0].error,
            SubmoduleError::MissingCredential
        ),
        "{error:?}"
    );
    assert_eq!(provider.first_asked(), Some(url.clone()));
}

/// Add submodule asks for the provider of the URL it clones from, a relative one resolved
/// against `origin`, then uses it; a missing credential leaves the superproject as it was.
#[test]
fn add_submodule_asks_for_the_provider_of_the_resolved_url() {
    if !test_support::require_tool("git") {
        return;
    }
    let server = AuthServer::start();
    let child = server.url("org/child.git");
    for given in [child.as_str(), "../child.git"] {
        let dir = tempfile::TempDir::new().unwrap();
        let sup = dir.path().join("super");
        repo_with(&sup, "README", "super\n");
        git_ok(
            &sup,
            &["remote", "add", "origin", &server.url("org/super.git")],
        );
        let options = AddSubmoduleOptions {
            url: given.to_string(),
            path: "child".to_string(),
            branch: None,
        };
        let provider = Refusing::new(MISSING_CREDENTIAL_ERROR);
        let mut resolved = Vec::new();

        let error = {
            let mut credentials_for = |url: &str| {
                resolved.push(url.to_string());
                Box::new(provider.clone()) as git_core::remote::BoxedCredentialProvider<'static>
            };
            add_submodule(&open(&sup), &options, &mut credentials_for).unwrap_err()
        };

        assert!(
            matches!(error, SubmoduleError::MissingCredential),
            "{given}: {error:?}"
        );
        assert_eq!(resolved, vec![child.clone()], "{given}");
        assert_eq!(provider.first_asked(), Some(child.clone()), "{given}");
        assert!(!sup.join(".gitmodules").exists(), "{given}");
        assert!(!sup.join("child").exists(), "{given}");
    }
}

/// A clone's submodules are fetched with the clone's provider.
#[test]
fn a_clone_updates_its_submodules_with_its_provider() {
    if !test_support::require_tool("git") {
        return;
    }
    let server = AuthServer::start();
    let url = server.url("child.git");
    let dir = tempfile::TempDir::new().unwrap();
    let sup = superproject(dir.path(), &url);
    let mut provider = Refusing::new(MISSING_CREDENTIAL_ERROR);
    let options = CloneOptions {
        url: text(&sup),
        dest: dir.path().join("clone"),
        branch: None,
        recurse_submodules: true,
        depth: None,
        single_branch: false,
    };

    let outcome = clone_repo(&options, &mut provider, &mut Quiet, &|| false).unwrap();

    assert_eq!(outcome.submodule_failures, vec!["child".to_string()]);
    assert_eq!(provider.first_asked(), Some(url.clone()));
}
