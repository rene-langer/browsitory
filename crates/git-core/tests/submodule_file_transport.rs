//! Submodule URLs that reach this computer's files: a path, a `file://` URL, or a relative URL
//! resolved against a remote that is a path. Since 2.38.1 (CVE-2022-39253) git clones such a
//! submodule, and fetches into a checked-out one for `git submodule update`, only when
//! `protocol.file.allow` (else `protocol.allow`) is `always`: in the user's config for a clone
//! (never the superproject's own), in the submodule's config for a fetch into it. A pull's fetch
//! into a checked-out submodule is the user's own, which git's default (`user`) allows.
//!
//! Each test compares Browsitory with the git CLI on a twin. The user's git config is a
//! global-level file of each test's own: the test points libgit2's global search path at it
//! while it holds `USER_CONFIG`, and its twin's git reads the same file.

test_support::hermetic_git!();

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use git2::Repository;
use git_core::clone::{clone_repo, CloneOptions};
use git_core::remote::{
    fetch_remote, pull_after_fetch, CredentialProvider, TransferProgress, TransferReporter,
};
use git_core::submodule::{
    add_submodule, init_submodule, list_submodules, update_submodule, AddSubmoduleOptions,
};

/// git's message, which Browsitory's says too.
const REFUSED: &str = "transport 'file' not allowed";
const ALWAYS: &str = "[protocol \"file\"]\n\tallow = always\n";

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

/// Setup: `git -c protocol.file.allow=always <args>` in `dir`, which must succeed; its trimmed
/// output.
fn git_ok(dir: &Path, args: &[&str]) -> String {
    let mut all = vec![
        "-c",
        "protocol.file.allow=always",
        "-c",
        "user.name=T",
        "-c",
        "user.email=t@example.com",
    ];
    all.extend_from_slice(args);
    let output = test_support::git(dir, &all);
    assert!(
        output.status.success(),
        "git {args:?} in {dir:?}: {output:?}"
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// The twin: `git <args>` in `dir` with `config` as the user's git config.
fn twin(dir: &Path, config: &UserConfig, args: &[&str]) -> std::process::Output {
    test_support::git_command(dir)
        .env("GIT_CONFIG_GLOBAL", &config.file)
        .args(args)
        .output()
        .unwrap()
}

fn twin_ok(dir: &Path, config: &UserConfig, args: &[&str]) {
    let output = twin(dir, config, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn twin_refused(dir: &Path, config: &UserConfig, args: &[&str]) {
    let output = twin(dir, config, args);
    assert!(!output.status.success(), "git {args:?}: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(REFUSED), "git {args:?}: {stderr}");
}

fn assert_refused<T: std::fmt::Debug, E: std::fmt::Display>(result: Result<T, E>) {
    let message = result.unwrap_err().to_string();
    assert!(message.contains(REFUSED), "{message}");
}

/// `path` as a URL, `/`-separated (libgit2 writes a resolved local path that way).
fn text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn file_url(path: &Path) -> String {
    let path = text(path);
    match path.starts_with('/') {
        true => format!("file://{path}"),
        false => format!("file:///{path}"),
    }
}

fn open(path: &Path) -> Repository {
    Repository::open(path).unwrap()
}

/// The submodule's checked-out commit, `None` when it isn't checked out.
fn checked_out(clone: &Path, path: &str) -> Option<String> {
    let sub = clone.join(path);
    sub.join(".git")
        .exists()
        .then(|| git_ok(&sub, &["rev-parse", "HEAD"]))
}

/// `child` (`a.txt`, commit `c1`) and `parent`, which holds it as `sub` (its path as the URL)
/// and as `rel` (`../child`).
struct Fixture {
    dir: tempfile::TempDir,
    c1: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    let child = d.join("child");
    std::fs::create_dir(&child).unwrap();
    git_ok(&child, &["init", "-q", "-b", "main"]);
    std::fs::write(child.join("a.txt"), "1\n").unwrap();
    git_ok(&child, &["add", "a.txt"]);
    git_ok(&child, &["commit", "-q", "-m", "c1"]);
    let c1 = git_ok(&child, &["rev-parse", "HEAD"]);

    let parent = d.join("parent");
    std::fs::create_dir(&parent).unwrap();
    git_ok(&parent, &["init", "-q", "-b", "main"]);
    std::fs::write(parent.join("README"), "parent\n").unwrap();
    git_ok(&parent, &["add", "README"]);
    git_ok(&parent, &["submodule", "add", "-q", &text(&child), "sub"]);
    git_ok(&parent, &["submodule", "add", "-q", "../child", "rel"]);
    git_ok(&parent, &["commit", "-q", "-m", "submodules"]);
    Fixture { dir, c1 }
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Two clones of `parent` (its path as `origin`), ours and git's, submodules not
    /// initialized.
    fn twins(&self) -> (PathBuf, PathBuf) {
        for name in ["ours", "theirs"] {
            git_ok(
                self.dir.path(),
                &["clone", "-q", &text(&self.path("parent")), name],
            );
        }
        (self.path("ours"), self.path("theirs"))
    }

    /// A new commit in `child`, recorded as `sub` in `parent`; its id.
    fn bump(&self) -> String {
        let child = self.path("child");
        std::fs::write(child.join("a.txt"), "2\n").unwrap();
        git_ok(&child, &["commit", "-q", "-am", "c2"]);
        let c2 = git_ok(&child, &["rev-parse", "HEAD"]);
        let parent = self.path("parent");
        git_ok(&parent.join("sub"), &["pull", "-q", "origin", "main"]);
        git_ok(&parent, &["commit", "-q", "-am", "bump"]);
        c2
    }
}

#[test]
fn update_refuses_a_local_path_and_a_relative_url_against_a_local_remote_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    let config = user_config("");
    git_ok(&ours, &["submodule", "init", "-q"]);
    git_ok(&theirs, &["submodule", "init", "-q"]);

    for path in ["sub", "rel"] {
        assert_refused(update_submodule(&open(&ours), path, false));
        assert_refused(update_submodule(&open(&ours), path, true));
        twin_refused(&theirs, &config, &["submodule", "update", "--", path]);
        twin_refused(
            &theirs,
            &config,
            &["submodule", "update", "--recursive", "--", path],
        );
        assert_eq!(checked_out(&ours, path), None);
        assert_eq!(checked_out(&theirs, path), None);
    }
}

#[test]
fn update_refuses_a_file_url_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    let config = user_config("");
    let url = file_url(&fixture.path("child"));
    for clone in [&ours, &theirs] {
        git_ok(
            clone,
            &["config", "-f", ".gitmodules", "submodule.sub.url", &url],
        );
        git_ok(clone, &["submodule", "init", "-q", "--", "sub"]);
    }

    assert_refused(update_submodule(&open(&ours), "sub", false));
    twin_refused(&theirs, &config, &["submodule", "update", "--", "sub"]);
    assert_eq!(checked_out(&ours, "sub"), None);
}

#[test]
fn update_follows_protocol_file_allow_and_protocol_allow_in_the_user_config_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let cases = [
        (ALWAYS, true),
        ("[protocol \"file\"]\n\tallow = ALWAYS\n", true),
        ("[protocol]\n\tallow = always\n", true),
        (
            "[protocol]\n\tallow = never\n[protocol \"file\"]\n\tallow = always\n",
            true,
        ),
        (
            "[protocol]\n\tallow = always\n[protocol \"file\"]\n\tallow = user\n",
            false,
        ),
        ("[protocol \"file\"]\n\tallow = user\n", false),
        ("[protocol \"file\"]\n\tallow = never\n", false),
    ];
    for (setting, allowed) in cases {
        let fixture = fixture();
        let (ours, theirs) = fixture.twins();
        let config = user_config(setting);
        git_ok(&ours, &["submodule", "init", "-q"]);
        git_ok(&theirs, &["submodule", "init", "-q"]);

        let result = update_submodule(&open(&ours), "rel", false);
        let args = ["submodule", "update", "--", "rel"];
        if allowed {
            result.unwrap();
            twin_ok(&theirs, &config, &args);
            assert_eq!(checked_out(&ours, "rel"), Some(fixture.c1.clone()));
            assert_eq!(checked_out(&theirs, "rel"), Some(fixture.c1.clone()));
        } else {
            assert_refused(result);
            twin_refused(&theirs, &config, &args);
            assert_eq!(checked_out(&ours, "rel"), None, "{setting}");
        }
    }
}

/// git's clone of the submodule reads the user's and the system's config only.
#[test]
fn the_superproject_s_own_config_doesn_t_allow_a_clone_as_git_s_doesn_t() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    let config = user_config("");
    for clone in [&ours, &theirs] {
        git_ok(clone, &["config", "protocol.file.allow", "always"]);
        git_ok(clone, &["submodule", "init", "-q"]);
    }

    assert_refused(update_submodule(&open(&ours), "sub", false));
    twin_refused(&theirs, &config, &["submodule", "update", "--", "sub"]);
    assert_eq!(checked_out(&ours, "sub"), None);
}

/// The recorded commit is missing from the checked-out submodule: `git submodule update`
/// fetches it in the submodule, which reads the submodule's own config.
#[test]
fn a_fetch_into_a_checked_out_submodule_follows_its_own_config_as_git_s_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    for clone in [&ours, &theirs] {
        git_ok(clone, &["submodule", "update", "-q", "--init", "--", "sub"]);
    }
    let c2 = fixture.bump();
    for clone in [&ours, &theirs] {
        git_ok(clone, &["pull", "-q", "--no-recurse-submodules"]);
    }
    let config = user_config("");

    assert_refused(update_submodule(&open(&ours), "sub", false));
    twin_refused(&theirs, &config, &["submodule", "update", "--", "sub"]);
    assert_eq!(checked_out(&ours, "sub"), Some(fixture.c1.clone()));
    assert_eq!(checked_out(&theirs, "sub"), Some(fixture.c1.clone()));

    for clone in [&ours, &theirs] {
        git_ok(
            &clone.join("sub"),
            &["config", "protocol.file.allow", "always"],
        );
    }
    update_submodule(&open(&ours), "sub", false).unwrap();
    twin_ok(&theirs, &config, &["submodule", "update", "--", "sub"]);
    assert_eq!(checked_out(&ours, "sub"), Some(c2.clone()));
    assert_eq!(checked_out(&theirs, "sub"), Some(c2));
}

#[test]
fn an_update_that_fetches_nothing_isn_t_refused_as_git_s_isn_t() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    for clone in [&ours, &theirs] {
        git_ok(clone, &["submodule", "update", "-q", "--init", "--", "sub"]);
    }
    let c2 = fixture.bump();
    for clone in [&ours, &theirs] {
        git_ok(clone, &["pull", "-q", "--no-recurse-submodules"]);
        git_ok(&clone.join("sub"), &["fetch", "-q", "origin"]);
    }
    let config = user_config("");

    update_submodule(&open(&ours), "sub", false).unwrap();
    twin_ok(&theirs, &config, &["submodule", "update", "--", "sub"]);
    assert_eq!(checked_out(&ours, "sub"), Some(c2.clone()));
    assert_eq!(checked_out(&theirs, "sub"), Some(c2));
}

/// `child` holding `grandchild` (its path as the URL) as `deps/g`, recorded in `parent` as
/// `sub` with `deps/g` initialized but not checked out.
#[test]
fn a_recursive_update_refuses_a_nested_submodule_with_a_local_path_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let grandchild = fixture.path("grandchild");
    std::fs::create_dir(&grandchild).unwrap();
    git_ok(&grandchild, &["init", "-q", "-b", "main"]);
    std::fs::write(grandchild.join("g.txt"), "g\n").unwrap();
    git_ok(&grandchild, &["add", "g.txt"]);
    git_ok(&grandchild, &["commit", "-q", "-m", "g"]);
    let child = fixture.path("child");
    git_ok(
        &child,
        &["submodule", "add", "-q", &text(&grandchild), "deps/g"],
    );
    git_ok(&child, &["commit", "-q", "-m", "add g"]);
    let parent = fixture.path("parent");
    git_ok(&parent.join("sub"), &["pull", "-q", "origin", "main"]);
    git_ok(&parent, &["commit", "-q", "-am", "bump"]);
    let (ours, theirs) = fixture.twins();
    for clone in [&ours, &theirs] {
        git_ok(clone, &["submodule", "update", "-q", "--init", "--", "sub"]);
        git_ok(&clone.join("sub"), &["submodule", "init", "-q"]);
    }
    let config = user_config("");

    assert_refused(update_submodule(&open(&ours), "sub", true));
    twin_refused(
        &theirs,
        &config,
        &["submodule", "update", "--recursive", "--", "sub"],
    );
    assert_eq!(checked_out(&ours, "sub/deps/g"), None);
    assert_eq!(checked_out(&theirs, "sub/deps/g"), None);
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

struct Quiet;
impl TransferReporter for Quiet {
    fn report(&mut self, _: TransferProgress) {}
}

fn add(sup: &Path, url: &str, path: &str) -> Result<(), git_core::submodule::SubmoduleError> {
    let options = AddSubmoduleOptions {
        url: url.to_string(),
        path: path.to_string(),
        branch: None,
    };
    add_submodule(&open(sup), &options, &mut |_| Box::new(NoCredentials))
}

/// What a refused add must leave as it was.
fn untouched_state(sup: &Path) -> String {
    [
        git_ok(sup, &["status", "--porcelain", "--ignored", "-uall"]),
        git_ok(sup, &["config", "--list", "--local"]),
        git_ok(sup, &["ls-files", "-s"]),
        std::fs::read_to_string(sup.join(".gitmodules")).unwrap(),
        format!("new folder: {}", sup.join("new").exists()),
        format!("modules: {}", sup.join(".git/modules/new").exists()),
    ]
    .join("--\n")
}

#[test]
fn add_refuses_a_local_path_a_file_url_and_a_relative_url_against_a_local_remote_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    let config = user_config("");
    let child = fixture.path("child");

    let urls = [text(&child), file_url(&child), "../child".to_string()];
    for (url, twin_path) in urls.iter().zip(["new1", "new2", "new3"]) {
        let before = untouched_state(&ours);
        assert_refused(add(&ours, url, "new"));
        assert_eq!(untouched_state(&ours), before, "{url}");
        twin_refused(&theirs, &config, &["submodule", "add", url, twin_path]);
    }
}

/// `../child` against a remote on a server is a server URL: not the `file` transport's to
/// refuse (the clone then fails to connect, for git too).
#[test]
fn add_checks_a_relative_url_once_resolved_against_the_remote_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    let config = user_config("");
    let remote = "https://127.0.0.1:9/org/parent.git";
    for clone in [&ours, &theirs] {
        git_ok(clone, &["remote", "set-url", "origin", remote]);
    }

    let message = add(&ours, "../child", "new").unwrap_err().to_string();
    let output = twin(&theirs, &config, &["submodule", "add", "../child", "new"]);
    assert!(!message.contains(REFUSED), "{message}");
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("127.0.0.1"), "{stderr}");
    assert!(!stderr.contains(REFUSED), "{stderr}");
}

#[test]
fn add_clones_a_local_path_when_the_user_config_allows_it_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    let config = user_config(ALWAYS);

    add(&ours, "../child", "new").unwrap();
    twin_ok(
        &theirs,
        &config,
        &["submodule", "add", "-q", "../child", "new"],
    );
    assert_eq!(checked_out(&ours, "new"), Some(fixture.c1.clone()));
    assert_eq!(checked_out(&theirs, "new"), Some(fixture.c1.clone()));
    assert_eq!(
        git_ok(&ours, &["config", "-f", ".gitmodules", "--list"]),
        git_ok(&theirs, &["config", "-f", ".gitmodules", "--list"])
    );
}

fn clone_options(source: &Path, dest: PathBuf) -> CloneOptions {
    CloneOptions {
        url: text(source),
        dest,
        branch: None,
        recurse_submodules: true,
        depth: None,
        single_branch: false,
    }
}

#[test]
fn a_clone_with_submodules_leaves_out_local_ones_as_git_s_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let parent = fixture.path("parent");
    let config = user_config("");

    let outcome = clone_repo(
        &clone_options(&parent, fixture.path("ours")),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    twin_refused(
        fixture.dir.path(),
        &config,
        &[
            "clone",
            "-q",
            "--recurse-submodules",
            &text(&parent),
            "theirs",
        ],
    );

    assert_eq!(outcome.submodule_failures, vec!["rel", "sub"]);
    let ours = fixture.path("ours");
    assert_eq!(checked_out(&ours, "sub"), None);
    assert_eq!(checked_out(&ours, "rel"), None);
    let rows = list_submodules(&open(&ours)).unwrap();
    assert!(rows.iter().all(|row| row.head_id.is_none()), "{rows:?}");
}

#[test]
fn a_clone_with_submodules_clones_local_ones_when_the_user_config_allows_it_as_git_s_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let parent = fixture.path("parent");
    let config = user_config(ALWAYS);

    let outcome = clone_repo(
        &clone_options(&parent, fixture.path("ours")),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    twin_ok(
        fixture.dir.path(),
        &config,
        &[
            "clone",
            "-q",
            "--recurse-submodules",
            &text(&parent),
            "theirs",
        ],
    );

    assert!(outcome.submodule_failures.is_empty(), "{outcome:?}");
    for clone in [fixture.path("ours"), fixture.path("theirs")] {
        for path in ["sub", "rel"] {
            assert_eq!(checked_out(&clone, path), Some(fixture.c1.clone()));
        }
    }
}

fn pull(clone: &Path) -> Result<git_core::remote::PullOutcome, git_core::remote::RemoteError> {
    let repo = open(clone);
    fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    pull_after_fetch(&repo, "origin", "main")
}

/// With `submodule.recurse`, `git pull` fetches the recorded commit into a checked-out
/// submodule as the user's own fetch (`git fetch --recurse-submodules`), which git's default
/// `user` allows.
#[test]
fn a_pull_fetches_into_a_checked_out_submodule_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    for clone in [&ours, &theirs] {
        git_ok(clone, &["submodule", "update", "-q", "--init", "--", "sub"]);
        git_ok(clone, &["config", "submodule.recurse", "true"]);
    }
    let c2 = fixture.bump();
    let config = user_config("");

    pull(&ours).unwrap();
    twin_ok(&theirs, &config, &["pull", "-q"]);
    assert_eq!(checked_out(&ours, "sub"), Some(c2.clone()));
    assert_eq!(checked_out(&theirs, "sub"), Some(c2));
}

/// The pull's fetch reads the submodule's config: `user` allows the user's own fetch, `never`
/// refuses it.
#[test]
fn a_pull_s_fetch_into_a_submodule_follows_user_and_never_in_its_config_as_git_s_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for (setting, allowed) in [("user", true), ("never", false)] {
        let fixture = fixture();
        let (ours, theirs) = fixture.twins();
        for clone in [&ours, &theirs] {
            git_ok(clone, &["submodule", "update", "-q", "--init", "--", "sub"]);
            git_ok(clone, &["config", "submodule.recurse", "true"]);
            git_ok(
                &clone.join("sub"),
                &["config", "protocol.file.allow", setting],
            );
        }
        let c2 = fixture.bump();
        let config = user_config("");

        let result = pull(&ours);
        let theirs_pull = twin(&theirs, &config, &["pull", "-q"]);
        let expected = match allowed {
            true => c2,
            false => fixture.c1.clone(),
        };
        assert_eq!(
            checked_out(&ours, "sub"),
            Some(expected.clone()),
            "{setting}"
        );
        assert_eq!(checked_out(&theirs, "sub"), Some(expected), "{setting}");
        if allowed {
            result.unwrap();
            assert!(theirs_pull.status.success(), "{theirs_pull:?}");
        } else {
            assert_refused(result);
            let stderr = String::from_utf8_lossy(&theirs_pull.stderr);
            assert!(stderr.contains(REFUSED), "{stderr}");
        }
    }
}

/// The update after `git pull` clones an initialized submodule that isn't checked out yet, as
/// `git submodule update` does: refused.
#[test]
fn a_pull_doesn_t_clone_a_submodule_from_a_local_path_as_git_pull_doesn_t() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    for clone in [&ours, &theirs] {
        git_ok(clone, &["submodule", "update", "-q", "--init", "--", "sub"]);
        git_ok(clone, &["submodule", "init", "-q", "--", "rel"]);
        git_ok(clone, &["config", "submodule.recurse", "true"]);
    }
    let c2 = fixture.bump();
    let config = user_config("");

    let message = pull(&ours).unwrap_err().to_string();
    twin_refused(&theirs, &config, &["pull", "-q"]);
    assert!(message.contains("rel"), "{message}");
    assert_eq!(checked_out(&ours, "rel"), None);
    assert_eq!(checked_out(&theirs, "rel"), None);
    // Browsitory still moves the other submodules (git stops at the failed clone).
    assert_eq!(checked_out(&ours, "sub"), Some(c2));
}

/// `init_submodule` writes the URL without cloning: nothing to refuse, as `git submodule
/// init`.
#[test]
fn initializing_a_submodule_with_a_local_path_isn_t_refused_as_git_s_isn_t() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins();
    let config = user_config("");

    init_submodule(&open(&ours), "sub").unwrap();
    twin_ok(&theirs, &config, &["submodule", "init", "-q", "--", "sub"]);
    assert_eq!(
        git_ok(&ours, &["config", "submodule.sub.url"]),
        git_ok(&theirs, &["config", "submodule.sub.url"])
    );
}
