//! A clone names its remote after `clone.defaultRemoteName` from the user's git config (#1443),
//! as `git clone` does: the remote, its fetch refspec, the remote-tracking branches, the remote's
//! `HEAD` and the checked-out branch's upstream. The user's config is a global-level file of this
//! test binary's own; each test points libgit2's global search path at its own file while it
//! holds `USER_CONFIG`, and its twin `git clone` reads the same file.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use git_core::clone::{clone_repo, CloneError, CloneOptions};
use git_core::remote::{CredentialProvider, TransferProgress, TransferReporter};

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
        Err(git2::Error::from_str("no credentials for a local clone"))
    }
}

static USER_CONFIG: Mutex<()> = Mutex::new(());

/// The user's git config holding `text`, for libgit2 and for the twin, while the guard lives.
struct UserConfig {
    _dir: tempfile::TempDir,
    file: PathBuf,
    _guard: MutexGuard<'static, ()>,
}

fn user_config(text: &str) -> UserConfig {
    let guard = USER_CONFIG
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join(".gitconfig");
    std::fs::write(&file, text).unwrap();
    // SAFETY: every test of this binary sets the path while holding `USER_CONFIG`.
    unsafe {
        git2::opts::set_search_path(git2::ConfigLevel::Global, dir.path()).unwrap();
    }
    UserConfig {
        _dir: dir,
        file,
        _guard: guard,
    }
}

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

/// A bare `source.git` whose `main` has two commits and `feature` one more, with a tag on each
/// branch, addressed by `file://` URL.
fn source(root: &Path) -> String {
    let work = root.join("work");
    std::fs::create_dir(&work).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    git(&work, &["config", "user.name", "T"]);
    git(&work, &["config", "user.email", "t@example.com"]);
    common::write_file(&work, "a.txt", "one\n");
    git(&work, &["add", "a.txt"]);
    git(&work, &["commit", "-q", "-m", "one"]);
    git(&work, &["tag", "v1"]);
    git(&work, &["checkout", "-q", "-b", "feature"]);
    common::write_file(&work, "a.txt", "feature\n");
    git(&work, &["commit", "-q", "-am", "feature"]);
    git(&work, &["tag", "v-feature"]);
    git(&work, &["checkout", "-q", "main"]);
    common::write_file(&work, "a.txt", "two\n");
    git(&work, &["commit", "-q", "-am", "two"]);
    let bare = root.join("source.git");
    git(
        root,
        &["clone", "-q", "--bare", "work", bare.to_str().unwrap()],
    );
    url_for(&bare)
}

fn empty_source(root: &Path) -> String {
    let bare = root.join("empty.git");
    git(
        root,
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    url_for(&bare)
}

fn url_for(path: &Path) -> String {
    let path = path.to_str().unwrap().replace('\\', "/");
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

fn options(url: &str, dest: PathBuf) -> CloneOptions {
    CloneOptions {
        url: url.to_string(),
        dest,
        branch: None,
        recurse_submodules: false,
        depth: None,
        single_branch: false,
    }
}

fn clone(opts: &CloneOptions) -> Result<git_core::clone::CloneOutcome, CloneError> {
    clone_repo(opts, &mut NoCredentials, &mut Quiet, &|| false)
}

/// `git clone <extra> <url> <dest>` reading `config` as the user's git config.
fn twin_clone(config: &UserConfig, extra: &[&str], url: &str, dest: &Path) {
    let output = test_support::git_command(dest.parent().unwrap())
        .env("GIT_CONFIG_GLOBAL", &config.file)
        .arg("clone")
        .arg("-q")
        .args(extra)
        .arg(url)
        .arg(dest)
        .output()
        .unwrap();
    assert!(output.status.success(), "twin clone: {output:?}");
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// What a clone set up: its remotes, its remote and branch settings, and every ref with the ref
/// a symbolic one names.
fn setup(dir: &Path) -> String {
    let settings: Vec<String> = stdout(dir, &["config", "--local", "--list"])
        .lines()
        .filter(|line| line.starts_with("remote.") || line.starts_with("branch."))
        .map(str::to_string)
        .collect();
    format!(
        "remotes:\n{}settings:\n{}\nrefs:\n{}HEAD: {}",
        stdout(dir, &["remote"]),
        settings.join("\n"),
        stdout(
            dir,
            &[
                "for-each-ref",
                "--format=%(refname) %(symref) %(objectname)"
            ]
        ),
        stdout(dir, &["symbolic-ref", "HEAD"]),
    )
}

const UPSTREAM: &str = "[clone]\n\tdefaultRemoteName = upstream\n";

#[test]
fn a_clone_names_its_remote_after_clone_default_remote_name_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let config = user_config(UPSTREAM);
    let root = tempfile::TempDir::new().unwrap();
    let url = source(root.path());
    let ours = root.path().join("ours");
    let theirs = root.path().join("theirs");

    clone(&options(&url, ours.clone())).unwrap();
    twin_clone(&config, &[], &url, &theirs);

    let ours_setup = setup(&ours);
    assert!(
        ours_setup.starts_with("remotes:\nupstream\n"),
        "{ours_setup}"
    );
    assert!(
        ours_setup.contains("branch.main.remote=upstream"),
        "{ours_setup}"
    );
    assert_eq!(ours_setup, setup(&theirs));
}

#[test]
fn a_clone_of_another_branch_tracks_it_on_the_named_remote_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let config = user_config(UPSTREAM);
    let root = tempfile::TempDir::new().unwrap();
    let url = source(root.path());
    let ours = root.path().join("ours");
    let theirs = root.path().join("theirs");
    let mut opts = options(&url, ours.clone());
    opts.branch = Some("feature".to_string());

    clone(&opts).unwrap();
    twin_clone(&config, &["--branch", "feature"], &url, &theirs);

    let ours_setup = setup(&ours);
    assert!(
        ours_setup.contains("branch.feature.remote=upstream"),
        "{ours_setup}"
    );
    assert_eq!(ours_setup, setup(&theirs));
}

#[test]
fn a_single_branch_clone_fetches_into_the_named_remote_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let config = user_config(UPSTREAM);
    let root = tempfile::TempDir::new().unwrap();
    let url = source(root.path());
    let ours = root.path().join("ours");
    let theirs = root.path().join("theirs");
    let mut opts = options(&url, ours.clone());
    opts.single_branch = true;

    clone(&opts).unwrap();
    twin_clone(&config, &["--single-branch"], &url, &theirs);

    let ours_setup = setup(&ours);
    assert!(
        ours_setup.contains("remote.upstream.fetch=+refs/heads/main:refs/remotes/upstream/main"),
        "{ours_setup}"
    );
    assert!(!ours_setup.contains("refs/tags/v-feature"), "{ours_setup}");
    assert_eq!(ours_setup, setup(&theirs));
}

#[test]
fn a_clone_of_an_empty_repository_tracks_the_named_remote_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let config = user_config(UPSTREAM);
    let root = tempfile::TempDir::new().unwrap();
    let url = empty_source(root.path());
    let ours = root.path().join("ours");
    let theirs = root.path().join("theirs");

    clone(&options(&url, ours.clone())).unwrap();
    twin_clone(&config, &[], &url, &theirs);

    // Which branch the empty clone is on is another matter: only the remote's name is compared.
    let remote_settings = |dir: &Path| {
        let remotes = stdout(dir, &["remote"]);
        let branch = stdout(dir, &["symbolic-ref", "--short", "HEAD"]);
        let tracked = stdout(
            dir,
            &[
                "config",
                "--get",
                &format!("branch.{}.remote", branch.trim()),
            ],
        );
        format!("{remotes}{tracked}")
    };
    assert_eq!(remote_settings(&ours), "upstream\nupstream\n");
    assert_eq!(remote_settings(&ours), remote_settings(&theirs));
}

/// git refuses a name no remote can have, before it makes anything: `fatal: 'a b' is not a
/// valid remote name`.
#[test]
fn an_invalid_clone_default_remote_name_refuses_the_clone_and_makes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let _config = user_config("[clone]\n\tdefaultRemoteName = a b\n");
    let root = tempfile::TempDir::new().unwrap();
    let url = empty_source(root.path());
    let dest = root.path().join("ours");

    let error = clone(&options(&url, dest.clone())).unwrap_err();

    assert_eq!(
        error.to_string(),
        "'a b' is not a valid remote name. Check clone.defaultRemoteName in your git config."
    );
    assert!(!dest.exists());
}

/// Without the setting the remote is `origin`, as before.
#[test]
fn without_the_setting_the_remote_is_origin() {
    if !test_support::require_tool("git") {
        return;
    }
    let _config = user_config("");
    let root = tempfile::TempDir::new().unwrap();
    let url = source(root.path());
    let dest = root.path().join("ours");

    clone(&options(&url, dest.clone())).unwrap();

    let repo = git2::Repository::open(&dest).unwrap();
    let remotes = repo.remotes().unwrap();
    assert_eq!(
        remotes.iter().flatten().collect::<Vec<_>>(),
        [Some("origin")]
    );
    assert_eq!(
        repo.config()
            .unwrap()
            .get_string("branch.main.remote")
            .unwrap(),
        "origin"
    );
}
