//! #1409: the settings libgit2 applies itself come from a file that
//! `[includeIf "hasconfig:remote.*.url:<pattern>"]` includes, as in git, which libgit2 1.9
//! skips: `url.<base>.insteadOf` and `pushInsteadOf` (Fetch, Push, the listed URLs), and, once
//! `repo::reload_core_settings` ran (the worker runs it before every command), the settings
//! libgit2 reads from the repository's config (`core.excludesFile`, `core.autocrlf`, …), while
//! writes still go to the repository's own config. An include in the repository's own config
//! still isn't seen by libgit2 itself (pinned below).
//!
//! The includes are in the user's global config, which this test binary alone points to a file
//! of its own (libgit2's search path, `GIT_CONFIG_GLOBAL` for git). Each case is compared with
//! git.

mod common;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use git2::Repository;
use git_core::remote::{
    fetch_remote, list_remotes, push_current_branch, CredentialProvider, TransferProgress,
    TransferReporter,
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
        Err(git2::Error::from_str("no credentials in this test"))
    }
}

/// The URL every remote of the included settings starts with; `.invalid` never resolves, so
/// a fetch that isn't redirected fails at once.
const WORK: &str = "https://browsitory-test.invalid/work/";

/// The folder of this binary's global config, its included file and the repositories the
/// included `insteadOf`/`pushInsteadOf` point to; `push-mirror/` is served over HTTP, as
/// libgit2 pushes to a path through the remote's URL, never its push URL.
struct Fixture {
    dir: PathBuf,
    server: test_support::HttpGitServer,
}

impl Fixture {
    fn global(&self) -> PathBuf {
        self.dir.join(".gitconfig")
    }
    fn mirror(&self) -> PathBuf {
        self.dir.join("mirror").join("x.git")
    }
    fn push_mirror(&self) -> PathBuf {
        self.dir.join("push-mirror").join("x.git")
    }
}

fn slashed(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

/// The global config (`includeIf "hasconfig:remote.*.url:<WORK>**"` → `work.inc`: an
/// `insteadOf` to `mirror/`, a `pushInsteadOf` to `push-mirror/` served over HTTP,
/// `core.excludesFile` (which
/// ignores `*.work-ignored`) and `core.autocrlf = true`), `mirror/x.git` with one commit on
/// `main`, and an empty `push-mirror/x.git`. Made once per run of this binary.
fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let root = test_support::paths().home.parent().unwrap().to_path_buf();
        let dir = root.join("hasconfig-libgit2");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("push-mirror")).unwrap();
        let server = test_support::HttpGitServer::start(&dir.join("push-mirror"), None);
        let fixture = Fixture { dir, server };
        let dir = &fixture.dir;
        std::fs::write(dir.join("work.ignore"), "*.work-ignored\n").unwrap();
        std::fs::write(
            dir.join("work.inc"),
            format!(
                "[url \"{mirror}/\"]\n\tinsteadOf = {WORK}\n\
                 [url \"{push}/\"]\n\tpushInsteadOf = {WORK}\n\
                 [core]\n\texcludesFile = {ignore}\n\tautocrlf = true\n",
                mirror = slashed(&dir.join("mirror")),
                push = fixture.server.base,
                ignore = slashed(&dir.join("work.ignore")),
            ),
        )
        .unwrap();
        std::fs::write(
            fixture.global(),
            format!(
                "[includeIf \"hasconfig:remote.*.url:{WORK}**\"]\n\tpath = {}\n",
                slashed(&dir.join("work.inc"))
            ),
        )
        .unwrap();
        // SAFETY: before this binary's tests open a repository; every test calls `fixture`
        // first and they all want this global config.
        unsafe {
            git2::opts::set_search_path(git2::ConfigLevel::Global, dir.to_str().unwrap()).unwrap();
        }
        let seed = dir.join("seed");
        git(dir, &["init", "-q", "-b", "main", seed.to_str().unwrap()]);
        configure(&seed);
        std::fs::write(seed.join("f"), "f\n").unwrap();
        git(&seed, &["add", "f"]);
        git(&seed, &["commit", "-q", "-m", "mirrored"]);
        git(
            dir,
            &[
                "clone",
                "-q",
                "--bare",
                seed.to_str().unwrap(),
                fixture.mirror().to_str().unwrap(),
            ],
        );
        git(
            dir,
            &[
                "init",
                "-q",
                "--bare",
                fixture.push_mirror().to_str().unwrap(),
            ],
        );
        fixture
    })
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git_command(dir)
        .env("GIT_CONFIG_GLOBAL", fixture_global())
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The global config's path, without making the fixture (which runs `git` itself).
fn fixture_global() -> PathBuf {
    test_support::paths()
        .home
        .parent()
        .unwrap()
        .join("hasconfig-libgit2")
        .join(".gitconfig")
}

fn configure(dir: &Path) {
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(dir, &["config", key, value]);
    }
}

/// A repository on `main` with `origin` at `<url>`.
fn repo_with_origin(url: &str) -> (tempfile::TempDir, Repository) {
    fixture();
    let dir = tempfile::TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    configure(dir.path());
    git(dir.path(), &["remote", "add", "origin", url]);
    let repo = Repository::open(dir.path()).unwrap();
    (dir, repo)
}

fn work_repo() -> (tempfile::TempDir, Repository) {
    repo_with_origin(&format!("{WORK}x.git"))
}

fn rev(dir: &Path, revision: &str) -> String {
    git(dir, &["rev-parse", revision]).trim().to_string()
}

#[test]
fn a_fetch_goes_where_an_included_insteadof_points_as_git_fetch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = work_repo();
    let (twin, _) = common::twin(dir.path());
    git(twin.path(), &["fetch", "-q", "origin"]);

    let fetched = fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    );

    assert!(fetched.is_ok(), "{fetched:?}");
    let ours = rev(dir.path(), "refs/remotes/origin/main");
    assert_eq!(ours, rev(twin.path(), "refs/remotes/origin/main"));
    assert_eq!(ours, rev(&fixture().mirror(), "main"));
}

#[test]
fn the_listed_urls_are_rewritten_by_included_insteadof_as_git_remote_get_url_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = work_repo();

    let remotes = list_remotes(&repo).unwrap();

    let fetch_url = git(dir.path(), &["remote", "get-url", "origin"]);
    let push_url = git(dir.path(), &["remote", "get-url", "--push", "origin"]);
    assert_eq!(fetch_url.trim(), slashed(&fixture().mirror()), "git");
    assert_eq!(push_url.trim(), fixture().server.url("x.git"), "git");
    assert_eq!(remotes[0].fetch_url, fetch_url.trim());
    assert_eq!(remotes[0].push_url.as_deref(), Some(push_url.trim()));
}

#[test]
fn a_push_goes_where_an_included_pushinsteadof_points() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = work_repo();
    std::fs::write(dir.path().join("p"), "p\n").unwrap();
    git(dir.path(), &["add", "p"]);
    git(dir.path(), &["commit", "-q", "-m", "pushed"]);
    git(dir.path(), &["config", "push.default", "current"]);

    let pushed = push_current_branch(
        &repo,
        "origin",
        false,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    );

    assert!(pushed.is_ok(), "{pushed:?}");
    assert_eq!(
        rev(&fixture().push_mirror(), "main"),
        rev(dir.path(), "HEAD")
    );
}

#[test]
fn an_included_excludes_file_hides_files_from_status_as_git_status_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = work_repo();
    std::fs::write(dir.path().join("a.work-ignored"), "a\n").unwrap();
    std::fs::write(dir.path().join("b.txt"), "b\n").unwrap();

    git_core::repo::reload_core_settings(&repo).unwrap();
    let paths: Vec<String> = git_core::status::status(&repo)
        .unwrap()
        .into_iter()
        .map(|entry| entry.path)
        .collect();

    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "?? b.txt\n");
    assert_eq!(paths, ["b.txt"]);
}

#[test]
fn an_included_autocrlf_converts_a_checkout_as_git_switch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = work_repo();
    std::fs::write(dir.path().join("g"), "g\n").unwrap();
    git(dir.path(), &["add", "g"]);
    git(dir.path(), &["commit", "-q", "-m", "init"]);
    git(dir.path(), &["switch", "-q", "-c", "other"]);
    std::fs::write(dir.path().join("f"), "a\nb\n").unwrap();
    git(dir.path(), &["add", "f"]);
    git(dir.path(), &["commit", "-q", "-m", "add f"]);
    git(dir.path(), &["switch", "-q", "main"]);
    let (twin, _) = common::twin(dir.path());
    git(twin.path(), &["switch", "-q", "other"]);

    git_core::repo::reload_core_settings(&repo).unwrap();
    git_core::branch::switch_branch(&repo, "other").unwrap();

    let theirs = std::fs::read(twin.path().join("f")).unwrap();
    assert_eq!(theirs, b"a\r\nb\r\n", "git");
    assert_eq!(std::fs::read(dir.path().join("f")).unwrap(), theirs);
}

/// libgit2's own reads see the included files; Browsitory's writes still go to the
/// repository's config, and the global config is left as it was.
#[test]
fn writes_go_to_the_repository_s_config_once_libgit2_sees_the_includes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = work_repo();
    let global = std::fs::read(fixture().global()).unwrap();

    git_core::repo::reload_core_settings(&repo).unwrap();
    repo.config()
        .unwrap()
        .set_str("browsitory.written", "yes")
        .unwrap();
    git_core::repo::reload_core_settings(&repo).unwrap();

    assert_eq!(
        git(dir.path(), &["config", "--local", "browsitory.written"]),
        "yes\n"
    );
    assert_eq!(std::fs::read(fixture().global()).unwrap(), global);
    assert_eq!(
        repo.config()
            .unwrap()
            .get_string("browsitory.written")
            .unwrap(),
        "yes"
    );
}

/// The gap left (#1409): an include in the repository's own config isn't one libgit2's reads
/// see, as that level must stay the file Browsitory writes to. git hides the ignored file;
/// Browsitory's status still lists it.
#[test]
fn an_include_in_the_repository_s_own_config_is_not_seen_by_libgit2() {
    if !test_support::require_tool("git") {
        return;
    }
    let local = "https://browsitory-test.invalid/local/";
    let (dir, repo) = repo_with_origin(&format!("{local}x.git"));
    let inc = dir.path().join(".git").join("local.inc");
    std::fs::write(
        &inc,
        format!(
            "[core]\n\texcludesFile = {}\n",
            slashed(&fixture().dir.join("work.ignore"))
        ),
    )
    .unwrap();
    git(
        dir.path(),
        &[
            "config",
            &format!("includeIf.hasconfig:remote.*.url:{local}**.path"),
            &slashed(&inc),
        ],
    );
    std::fs::write(dir.path().join("a.work-ignored"), "a\n").unwrap();

    git_core::repo::reload_core_settings(&repo).unwrap();
    let paths: Vec<String> = git_core::status::status(&repo)
        .unwrap()
        .into_iter()
        .map(|entry| entry.path)
        .collect();

    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "", "git");
    assert_eq!(paths, ["a.work-ignored"]);
}
