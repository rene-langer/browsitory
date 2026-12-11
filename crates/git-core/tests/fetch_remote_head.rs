//! A fetch sets `refs/remotes/<remote>/HEAD` to the branch the remote's HEAD names, as
//! `git fetch` does since git 2.48 (#1437), under `remote.<name>.followRemoteHEAD` (else
//! `fetch.followRemoteHEAD`): `create` (the default) only when it is missing, `always` also when
//! it names another branch, `never` not at all. Each test runs the same fetch on a twin with the
//! git CLI and compares the outcome.

mod common;

use std::path::Path;

use git_core::remote::{
    fetch_all, fetch_remote, CredentialProvider, RemoteError, TransferProgress, TransferReporter,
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

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    String::from_utf8(output.stdout).unwrap()
}

/// The remote: `develop` (its HEAD) and `main`, at one commit.
fn upstream() -> tempfile::TempDir {
    let (dir, repo) = common::init_repo();
    common::write_file(dir.path(), "f", "one\n");
    common::commit_all(&repo, "one");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("develop", &head, true).unwrap();
    repo.branch("main", &head, true).unwrap();
    repo.set_head("refs/heads/develop").unwrap();
    dir
}

/// A repository with the remote `origin` at `up`, nothing fetched yet, and `settings`.
fn ours(up: &Path, settings: &[(&str, &str)]) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    repo.remote("origin", up.to_str().unwrap()).unwrap();
    for (key, value) in settings {
        git(dir.path(), &["config", key, value]);
    }
    (dir, repo)
}

fn fetch(repo: &git2::Repository) {
    fetch_remote(
        repo,
        "origin",
        None,
        "fetch".into(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
}

/// What `refs/remotes/origin/HEAD` is: the ref it names, else its commit, else nothing; and its
/// reflog messages.
fn remote_head(dir: &Path) -> String {
    let symbolic = stdout(dir, &["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]);
    let direct = stdout(
        dir,
        &["rev-parse", "-q", "--verify", "refs/remotes/origin/HEAD"],
    );
    let log = stdout(
        dir,
        &["reflog", "show", "--format=%gs", "refs/remotes/origin/HEAD"],
    );
    format!("symbolic: {symbolic}direct: {direct}log: {log}")
}

/// Fetches here and `git fetch origin` in a twin made before; returns both remote HEADs.
fn fetch_and_git(dir: &Path, repo: &git2::Repository) -> (String, String) {
    let (twin_dir, _twin) = common::twin(dir);
    fetch(repo);
    git(twin_dir.path(), &["fetch", "-q", "origin"]);
    (remote_head(dir), remote_head(twin_dir.path()))
}

#[test]
fn a_fetch_creates_the_missing_remote_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[]);

    let (ours, theirs) = fetch_and_git(dir.path(), &repo);

    assert!(
        theirs.starts_with("symbolic: refs/remotes/origin/develop\n"),
        "git: {theirs}"
    );
    assert_eq!(ours, theirs);
}

/// The default branch then comes from the remote (#1437): Clean up branches measures "merged"
/// against `origin/develop`, not a local `main`.
#[test]
fn after_a_fetch_the_default_branch_is_the_remote_s() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[]);
    common::write_file(dir.path(), "g", "local\n");
    common::commit_all(&repo, "local");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("main", &head, true).unwrap();

    fetch(&repo);

    let cleanup = git_core::branch::branch_cleanup(&repo, None).unwrap();
    assert_eq!(
        cleanup.target.as_deref(),
        Some("refs/remotes/origin/develop")
    );
}

#[test]
fn a_fetch_leaves_a_remote_head_that_names_another_branch_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[]);
    fetch(&repo);
    git(
        dir.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );

    let (ours, theirs) = fetch_and_git(dir.path(), &repo);

    assert!(
        theirs.starts_with("symbolic: refs/remotes/origin/main\n"),
        "git: {theirs}"
    );
    assert_eq!(ours, theirs);
}

#[test]
fn follow_remote_head_always_moves_it_to_the_remote_s_branch_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[("remote.origin.followRemoteHEAD", "always")]);
    fetch(&repo);
    git(
        dir.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );

    let (ours, theirs) = fetch_and_git(dir.path(), &repo);

    assert!(
        theirs.starts_with("symbolic: refs/remotes/origin/develop\n"),
        "git: {theirs}"
    );
    assert_eq!(ours, theirs);
}

#[test]
fn follow_remote_head_never_creates_nothing_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[("remote.origin.followRemoteHEAD", "never")]);

    let (ours, theirs) = fetch_and_git(dir.path(), &repo);

    assert_eq!(theirs, "symbolic: direct: log: ", "git");
    assert_eq!(ours, theirs);
}

/// `fetch.followRemoteHEAD` is the default for every remote; the remote's own setting wins.
#[test]
fn fetch_follow_remote_head_is_the_default_the_remote_s_setting_wins_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[("fetch.followRemoteHEAD", "never")]);
    let (never_ours, never_theirs) = fetch_and_git(dir.path(), &repo);
    git(
        dir.path(),
        &["config", "remote.origin.followRemoteHEAD", "create"],
    );

    let (create_ours, create_theirs) = fetch_and_git(dir.path(), &repo);

    assert_eq!(never_theirs, "symbolic: direct: log: ", "git");
    assert_eq!(never_ours, never_theirs);
    assert!(
        create_theirs.starts_with("symbolic: refs/remotes/origin/develop\n"),
        "git: {create_theirs}"
    );
    assert_eq!(create_ours, create_theirs);
}

/// A value git doesn't know is ignored: the default, `create`.
#[test]
fn an_unknown_follow_remote_head_value_is_ignored_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(
        up.path(),
        &[
            ("fetch.followRemoteHEAD", "never"),
            ("remote.origin.followRemoteHEAD", "Always"),
        ],
    );

    let (ours, theirs) = fetch_and_git(dir.path(), &repo);

    assert_eq!(theirs, "symbolic: direct: log: ", "git");
    assert_eq!(ours, theirs);
}

/// A remote HEAD that names a branch the fetch refspecs don't bring in leaves nothing to point
/// at.
#[test]
fn a_remote_head_outside_the_fetched_branches_is_not_created_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(
        up.path(),
        &[(
            "remote.origin.fetch",
            "+refs/heads/main:refs/remotes/origin/main",
        )],
    );

    let (ours, theirs) = fetch_and_git(dir.path(), &repo);

    assert_eq!(theirs, "symbolic: direct: log: ", "git");
    assert_eq!(ours, theirs);
}

/// Fetch all sets each remote's HEAD.
#[test]
fn fetch_all_creates_each_remote_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[]);
    repo.remote("second", up.path().to_str().unwrap()).unwrap();
    let (twin_dir, _twin) = common::twin(dir.path());

    fetch_all(
        &repo,
        None,
        "all".into(),
        &mut no_credentials_for,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    git(twin_dir.path(), &["fetch", "-q", "--all"]);

    let heads = |dir: &Path| {
        stdout(
            dir,
            &[
                "for-each-ref",
                "--format=%(refname) %(symref)",
                "refs/remotes/*/HEAD",
            ],
        )
    };
    assert_eq!(
        heads(twin_dir.path()),
        "refs/remotes/origin/HEAD refs/remotes/origin/develop\n\
         refs/remotes/second/HEAD refs/remotes/second/develop\n",
        "git"
    );
    assert_eq!(heads(dir.path()), heads(twin_dir.path()));
}

/// Keeps what the fetch would have the operation log say.
#[derive(Default)]
struct Notes(Vec<String>);

impl TransferReporter for Notes {
    fn report(&mut self, _event: TransferProgress) {}
    fn note(&mut self, text: &str) {
        self.0.push(text.to_string());
    }
}

/// Fetches here, noting what the fetch says, and `git fetch origin` in a twin made before;
/// returns both remote HEADs, the notes and git's output.
fn fetch_noting_and_git(
    dir: &Path,
    repo: &git2::Repository,
) -> (String, String, Vec<String>, Vec<String>) {
    let (twin_dir, _twin) = common::twin(dir);
    let mut notes = Notes::default();
    fetch_remote(
        repo,
        "origin",
        None,
        "fetch".into(),
        &mut NoCredentials,
        &mut notes,
        &|| false,
    )
    .unwrap();
    let output = test_support::git(twin_dir.path(), &["fetch", "origin"]);
    assert!(output.status.success(), "{output:?}");
    let printed = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    (
        remote_head(dir),
        remote_head(twin_dir.path()),
        notes.0,
        printed,
    )
}

/// `warn` leaves the ref as `create` does and says that the remote's HEAD names another branch,
/// in git's words.
#[test]
fn follow_remote_head_warn_says_that_the_remote_head_moved_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[("remote.origin.followRemoteHEAD", "warn")]);
    fetch(&repo);
    git(
        dir.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );

    let (ours, theirs, notes, printed) = fetch_noting_and_git(dir.path(), &repo);

    assert_eq!(
        printed,
        ["'HEAD' at 'origin' is 'develop', but we have 'main' locally."],
        "git"
    );
    assert_eq!(notes, printed);
    assert_eq!(ours, theirs);
}

/// `warn` on a remote HEAD that names no branch (a commit) says so, in git's words.
#[test]
fn follow_remote_head_warn_names_a_detached_remote_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[("remote.origin.followRemoteHEAD", "warn")]);
    fetch(&repo);
    git(
        dir.path(),
        &[
            "update-ref",
            "--no-deref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );

    let (ours, theirs, notes, printed) = fetch_noting_and_git(dir.path(), &repo);

    let commit = stdout(dir.path(), &["rev-parse", "refs/remotes/origin/main"]);
    assert_eq!(
        printed,
        [format!(
            "'HEAD' at 'origin' is 'develop', but we have a detached HEAD pointing to '{}' \
             locally.",
            commit.trim()
        )],
        "git"
    );
    assert_eq!(notes, printed);
    assert_eq!(ours, theirs);
}

/// `warn` says nothing when the ref names the remote's branch, nor when it creates it, nor with
/// `warn-if-not-<branch>` for the branch the remote's HEAD names.
#[test]
fn follow_remote_head_warn_says_nothing_otherwise_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[("remote.origin.followRemoteHEAD", "warn")]);
    let (created_ours, created_theirs, created_notes, created_printed) =
        fetch_noting_and_git(dir.path(), &repo);
    let (same_ours, same_theirs, same_notes, same_printed) =
        fetch_noting_and_git(dir.path(), &repo);
    git(
        dir.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    git(
        dir.path(),
        &[
            "config",
            "remote.origin.followRemoteHEAD",
            "warn-if-not-develop",
        ],
    );
    let (except_ours, except_theirs, except_notes, except_printed) =
        fetch_noting_and_git(dir.path(), &repo);

    let none: [String; 0] = [];
    assert_eq!(created_printed, none, "git");
    assert_eq!(same_printed, none, "git");
    assert_eq!(except_printed, none, "git");
    assert_eq!(created_notes, none);
    assert_eq!(same_notes, none);
    assert_eq!(except_notes, none);
    assert!(created_theirs.starts_with("symbolic: refs/remotes/origin/develop\n"));
    assert_eq!(created_ours, created_theirs);
    assert_eq!(same_ours, same_theirs);
    assert_eq!(except_ours, except_theirs);
}

/// `always` writes its reflog entry also when the ref already named the remote's branch.
#[test]
fn follow_remote_head_always_logs_an_unchanged_ref_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[("remote.origin.followRemoteHEAD", "always")]);
    fetch(&repo);

    let (ours, theirs) = fetch_and_git(dir.path(), &repo);

    assert!(theirs.ends_with("log: fetch\nfetch\n"), "git: {theirs}");
    assert_eq!(ours, theirs);
}

/// Without `core.logAllRefUpdates` no reflog is written.
#[test]
fn without_log_all_ref_updates_no_reflog_is_written_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(up.path(), &[("core.logAllRefUpdates", "false")]);

    let (ours, theirs) = fetch_and_git(dir.path(), &repo);

    assert!(theirs.ends_with("log: "), "git: {theirs}");
    assert_eq!(ours, theirs);
}

/// `core.logAllRefUpdates=always` logs, and so does a repository that doesn't set it (outside a
/// bare repository git logs `refs/remotes/` by default).
#[test]
fn log_all_ref_updates_always_or_unset_writes_the_reflog_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for always in [true, false] {
        let up = upstream();
        let (dir, repo) = ours(up.path(), &[]);
        match always {
            true => git(dir.path(), &["config", "core.logAllRefUpdates", "always"]),
            false => git(dir.path(), &["config", "--unset", "core.logAllRefUpdates"]),
        }

        let (ours, theirs) = fetch_and_git(dir.path(), &repo);

        assert!(theirs.ends_with("log: fetch\n"), "git ({always}): {theirs}");
        assert_eq!(ours, theirs, "{always}");
    }
}

/// `warn-if-not-<branch>` keeps quiet only for that branch: the remote's HEAD naming another
/// one still gets the note.
#[test]
fn warn_if_not_another_branch_still_says_so_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    let (dir, repo) = ours(
        up.path(),
        &[("remote.origin.followRemoteHEAD", "warn-if-not-main")],
    );
    fetch(&repo);
    git(
        dir.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );

    let (ours, theirs, notes, printed) = fetch_noting_and_git(dir.path(), &repo);

    assert_eq!(
        printed,
        ["'HEAD' at 'origin' is 'develop', but we have 'main' locally."],
        "git"
    );
    assert_eq!(notes, printed);
    assert_eq!(ours, theirs);
}

/// A pull's fetch is `git fetch <remote>`: it sets the remote's HEAD too, also when the upstream
/// branch is one no fetch refspec maps (then fetched through `FETCH_HEAD`), as `git pull` does.
#[test]
fn a_pull_s_fetch_creates_the_remote_head_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for mapped in [true, false] {
        let up = upstream();
        let settings: &[(&str, &str)] = match mapped {
            true => &[],
            false => &[(
                "remote.origin.fetch",
                "+refs/heads/develop:refs/remotes/origin/develop",
            )],
        };
        let (dir, repo) = ours(up.path(), settings);
        git(dir.path(), &["fetch", "-q", "origin", "main"]);
        git(dir.path(), &["checkout", "-q", "-b", "local", "FETCH_HEAD"]);
        git(dir.path(), &["config", "branch.local.remote", "origin"]);
        git(
            dir.path(),
            &["config", "branch.local.merge", "refs/heads/main"],
        );
        let (twin_dir, _twin) = common::twin(dir.path());

        git_core::remote::fetch_for_pull(
            &repo,
            "origin",
            "main",
            "pull".into(),
            &mut NoCredentials,
            &mut Quiet,
            &|| false,
        )
        .unwrap();
        git(twin_dir.path(), &["pull", "-q", "--no-rebase"]);

        let theirs = remote_head(twin_dir.path());
        assert!(
            theirs.starts_with("symbolic: refs/remotes/origin/develop\n"),
            "git ({mapped}): {theirs}"
        );
        assert_eq!(remote_head(dir.path()), theirs, "{mapped}");
    }
}

/// A fetch of given refspecs only (a pull request's branch) leaves the remote's HEAD alone, as
/// `git fetch <remote> <refspec>` does.
#[test]
fn a_fetch_of_given_refspecs_leaves_the_remote_head_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let up = upstream();
    // The branch fetched is the one the remote's HEAD names: only the kind of fetch decides.
    git(up.path(), &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let (dir, repo) = ours(up.path(), &[]);
    let (twin_dir, _twin) = common::twin(dir.path());

    git_core::remote::fetch_pull_request(
        &repo,
        "origin",
        &git_core::remote::PullRequestSource::Branch {
            number: 1,
            branch: "main".to_string(),
        },
        "fetch-pr".into(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    git(
        twin_dir.path(),
        &[
            "fetch",
            "-q",
            "origin",
            "+refs/heads/main:refs/remotes/origin/main",
        ],
    );

    let theirs = remote_head(twin_dir.path());
    assert_eq!(theirs, "symbolic: direct: log: ", "git");
    assert_eq!(remote_head(dir.path()), theirs);
}
