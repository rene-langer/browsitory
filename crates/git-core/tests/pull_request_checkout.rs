//! Checking out a pull request (#1348): fetching its head from a temp bare "forge" that has
//! `refs/pull/<n>/head` (GitHub), from the remote's own branch (Bitbucket, same repository) or
//! from a fork's URL without adding a remote (Bitbucket fork); naming and making or updating
//! its local branch; and the fork's clone URL.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::branch::{pull_request_branch_name, set_pull_request_branch, PullRequestBranch};
use git_core::forge::fork_url;
use git_core::remote::{
    fetch_pull_request, CredentialProvider, PullRequestHead, PullRequestSource, TransferProgress,
    TransferReporter,
};

#[derive(Default)]
struct VecReporter {
    events: Vec<TransferProgress>,
}

impl TransferReporter for VecReporter {
    fn report(&mut self, event: TransferProgress) {
        self.events.push(event);
    }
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
            "credentials were not expected for a local remote",
        ))
    }
}

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn rev(dir: &Path, name: &str) -> String {
    let output = test_support::git(dir, &["rev-parse", name]);
    assert!(output.status.success(), "rev-parse {name}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn commit_file(dir: &Path, name: &str, contents: &str) {
    common::write_file(dir, name, contents);
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", name]);
}

/// A forge: a bare repository with `main` (a) and `fix` (a, f), and `refs/pull/12/head` at a
/// commit only the pull ref names (a, p: a pull request from a fork). A clone of it as `origin`
/// (fetched before the pull ref existed) is the local repository. Returns (forge, its work dir,
/// local dir, local repository).
struct Forge {
    _work: tempfile::TempDir,
    bare: tempfile::TempDir,
    local: tempfile::TempDir,
    repo: Repository,
    pull_head: String,
    fix_head: String,
}

fn forge() -> Forge {
    let (work, _repo) = common::init_repo();
    let path = work.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    commit_file(path, "a", "a\n");
    git(path, &["switch", "-q", "-c", "fix"]);
    commit_file(path, "f", "f\n");
    let fix_head = rev(path, "HEAD");
    git(path, &["switch", "-q", "-c", "fork", "main"]);
    commit_file(path, "p", "p\n");
    let pull_head = rev(path, "HEAD");
    git(path, &["switch", "-q", "main"]);
    let bare = tempfile::TempDir::new().unwrap();
    git(
        bare.path(),
        &["clone", "-q", "--bare", path.to_str().unwrap(), "."],
    );
    let local = tempfile::TempDir::new().unwrap();
    git(
        local.path(),
        &["clone", "-q", bare.path().to_str().unwrap(), "."],
    );
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
    ] {
        git(local.path(), &["config", key, value]);
    }
    // The pull ref appears after the clone, and the fork branch isn't a branch of the forge.
    git(
        bare.path(),
        &["update-ref", "refs/pull/12/head", &pull_head],
    );
    git(bare.path(), &["update-ref", "-d", "refs/heads/fork"]);
    git(local.path(), &["fetch", "-q", "--prune"]);
    let repo = Repository::open(local.path()).unwrap();
    Forge {
        _work: work,
        bare,
        local,
        repo,
        pull_head,
        fix_head,
    }
}

fn fetch(forge: &Forge, source: &PullRequestSource) -> Result<PullRequestHead, String> {
    let mut reporter = VecReporter::default();
    fetch_pull_request(
        &forge.repo,
        "origin",
        source,
        "fetch-pr".to_string(),
        &mut NoCredentials,
        &mut reporter,
        &|| false,
    )
    .map_err(|error| error.to_string())
}

fn target(repo: &Repository, refname: &str) -> Option<String> {
    repo.find_reference(refname)
        .ok()
        .and_then(|reference| reference.target())
        .map(|oid| oid.to_string())
}

#[test]
fn a_github_pull_request_from_a_fork_is_fetched_from_its_pull_ref() {
    if !test_support::require_tool("git") {
        return;
    }
    let forge = forge();

    let head = fetch(
        &forge,
        &PullRequestSource::PullRef {
            number: 12,
            branch: None,
        },
    )
    .unwrap();

    assert_eq!(
        head,
        PullRequestHead {
            commit_id: forge.pull_head.clone(),
            ref_name: "refs/remotes/origin/pr/12".into(),
            upstream: None,
        }
    );
    assert_eq!(
        target(&forge.repo, "refs/remotes/origin/pr/12"),
        Some(forge.pull_head.clone())
    );
}

/// A pull request's fetch fetches its refs only: the remote's other branches stay as they
/// were, and nothing is pruned, also with `fetch.prune`.
#[test]
fn a_pull_request_fetch_fetches_only_its_refs_and_prunes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let forge = forge();
    let main_before = rev(forge.local.path(), "refs/remotes/origin/main");
    commit_file(forge._work.path(), "m", "m\n");
    git(
        forge._work.path(),
        &["push", "-q", forge.bare.path().to_str().unwrap(), "main"],
    );
    git(forge.local.path(), &["config", "fetch.prune", "true"]);
    git(
        forge.local.path(),
        &["update-ref", "refs/remotes/origin/gone", &main_before],
    );

    fetch(
        &forge,
        &PullRequestSource::PullRef {
            number: 12,
            branch: None,
        },
    )
    .unwrap();

    assert_eq!(
        target(&forge.repo, "refs/remotes/origin/main"),
        Some(main_before.clone())
    );
    assert_eq!(
        target(&forge.repo, "refs/remotes/origin/gone"),
        Some(main_before)
    );
}

/// A pull request from the same repository: its source branch is fetched too and is the
/// upstream, so pull and push work as on any branch.
#[test]
fn a_github_pull_request_from_the_same_repository_also_fetches_its_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let forge = forge();
    git(
        forge.bare.path(),
        &["update-ref", "refs/pull/12/head", &forge.fix_head],
    );
    commit_file(forge._work.path(), "m", "m\n");
    git(forge._work.path(), &["switch", "-q", "fix"]);
    commit_file(forge._work.path(), "f2", "f2\n");
    let new_fix = rev(forge._work.path(), "HEAD");
    git(
        forge._work.path(),
        &["push", "-q", forge.bare.path().to_str().unwrap(), "fix"],
    );
    git(
        forge.bare.path(),
        &["update-ref", "refs/pull/12/head", &new_fix],
    );

    let head = fetch(
        &forge,
        &PullRequestSource::PullRef {
            number: 12,
            branch: Some("fix".into()),
        },
    )
    .unwrap();

    assert_eq!(
        head,
        PullRequestHead {
            commit_id: new_fix.clone(),
            ref_name: "refs/remotes/origin/pr/12".into(),
            upstream: Some(("origin".into(), "fix".into())),
        }
    );
    assert_eq!(
        target(&forge.repo, "refs/remotes/origin/fix"),
        Some(new_fix)
    );
}

/// Bitbucket has no pull refs: a same-repository pull request's branch is fetched into its
/// remote-tracking ref, which the local branch then tracks.
#[test]
fn a_bitbucket_pull_request_from_the_same_repository_fetches_its_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let forge = forge();
    git(
        forge.local.path(),
        &["update-ref", "-d", "refs/remotes/origin/fix"],
    );

    let head = fetch(
        &forge,
        &PullRequestSource::Branch {
            number: 12,
            branch: "fix".into(),
        },
    )
    .unwrap();

    assert_eq!(
        head,
        PullRequestHead {
            commit_id: forge.fix_head.clone(),
            ref_name: "refs/remotes/origin/fix".into(),
            upstream: Some(("origin".into(), "fix".into())),
        }
    );
}

/// A Bitbucket pull request from a fork: the fork's URL is fetched once, without adding a
/// remote, into `refs/remotes/pr/<n>`.
#[test]
fn a_bitbucket_pull_request_from_a_fork_is_fetched_from_its_url() {
    if !test_support::require_tool("git") {
        return;
    }
    let forge = forge();
    let fork = tempfile::TempDir::new().unwrap();
    git(
        fork.path(),
        &[
            "clone",
            "-q",
            "--bare",
            forge._work.path().to_str().unwrap(),
            ".",
        ],
    );
    let remotes_before = forge.repo.remotes().unwrap().len();

    let head = fetch(
        &forge,
        &PullRequestSource::Fork {
            number: 12,
            url: fork.path().to_str().unwrap().into(),
            branch: "fork".into(),
        },
    )
    .unwrap();

    assert_eq!(
        head,
        PullRequestHead {
            commit_id: forge.pull_head.clone(),
            ref_name: "refs/remotes/pr/12".into(),
            upstream: None,
        }
    );
    assert_eq!(forge.repo.remotes().unwrap().len(), remotes_before);
}

#[test]
fn a_missing_pull_ref_fails_and_writes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let forge = forge();

    let result = fetch(
        &forge,
        &PullRequestSource::PullRef {
            number: 99,
            branch: None,
        },
    );

    assert!(result.is_err(), "{result:?}");
    assert_eq!(target(&forge.repo, "refs/remotes/origin/pr/99"), None);
}

/// A source branch name the API sent that isn't a valid branch name never reaches a refspec.
#[test]
fn a_source_branch_that_is_not_a_branch_name_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let forge = forge();
    for branch in ["a..b", "x:refs/heads/main", "-x", "a b"] {
        let result = fetch(
            &forge,
            &PullRequestSource::Branch {
                number: 12,
                branch: branch.into(),
            },
        );
        assert!(result.is_err(), "{branch}: {result:?}");
    }
    assert_eq!(
        target(&forge.repo, "refs/heads/main"),
        Some(rev(forge.local.path(), "main"))
    );
}

#[test]
fn the_branch_name_is_pr_number_and_source_branch() {
    assert_eq!(pull_request_branch_name(12, "fix"), "pr/12-fix");
    assert_eq!(
        pull_request_branch_name(7, "feature/login"),
        "pr/7-feature/login"
    );
    assert_eq!(pull_request_branch_name(3, "a..b"), "pr/3-a-b");
    assert_eq!(pull_request_branch_name(4, "x~1^2:y"), "pr/4-x-1-2-y");
    assert_eq!(pull_request_branch_name(5, "ends.lock"), "pr/5-ends-lock");
    assert_eq!(pull_request_branch_name(6, "trailing/"), "pr/6-trailing");
    for (number, source) in [(3, "a..b"), (4, "x~1^2:y"), (8, "a b\\c"), (9, "@{x}")] {
        let name = pull_request_branch_name(number, source);
        assert!(
            git2::Reference::is_valid_name(&format!("refs/heads/{name}")),
            "{name}"
        );
    }
}

/// Dashes and dots at the ends of what is left are trimmed, both of them.
#[test]
fn the_branch_name_trims_dashes_and_dots_at_its_ends() {
    assert_eq!(pull_request_branch_name(1, "-x-"), "pr/1-x");
    assert_eq!(pull_request_branch_name(1, ".x."), "pr/1-x");
}

/// A source branch with nothing usable left gives `pr/<number>` alone, not a trailing dash.
#[test]
fn a_source_branch_with_nothing_usable_gives_pr_and_the_number() {
    assert_eq!(pull_request_branch_name(2, "---"), "pr/2");
    assert_eq!(pull_request_branch_name(2, ""), "pr/2");
    assert_eq!(pull_request_branch_name(2, ".."), "pr/2");
}

/// `main` at a, `pr` at a, `ahead` at a, b, `other` at a, c; HEAD on `main`.
fn branches() -> (tempfile::TempDir, Repository, String, String, String) {
    let (dir, repo) = common::init_repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "main"]);
    commit_file(path, "a", "a\n");
    let a = rev(path, "HEAD");
    git(path, &["switch", "-q", "-c", "ahead"]);
    commit_file(path, "b", "b\n");
    let b = rev(path, "HEAD");
    git(path, &["switch", "-q", "-c", "other", "main"]);
    commit_file(path, "c", "c\n");
    let c = rev(path, "HEAD");
    git(path, &["switch", "-q", "main"]);
    git(
        path,
        &[
            "remote",
            "add",
            "origin",
            "https://example.com/acme/widget.git",
        ],
    );
    (dir, repo, a, b, c)
}

fn config(dir: &Path, key: &str) -> Option<String> {
    let output = test_support::git(dir, &["config", "--get", key]);
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap().trim().to_string())
}

#[test]
fn a_new_pull_request_branch_is_made_with_its_upstream() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, _a, b, _c) = branches();

    let outcome =
        set_pull_request_branch(&repo, "pr/12-fix", &b, Some(("origin", "fix")), false).unwrap();

    assert_eq!(outcome, PullRequestBranch::Created);
    assert_eq!(target(&repo, "refs/heads/pr/12-fix"), Some(b));
    assert_eq!(
        config(dir.path(), "branch.pr/12-fix.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(dir.path(), "branch.pr/12-fix.merge").as_deref(),
        Some("refs/heads/fix")
    );
    assert_eq!(
        rev(dir.path(), "HEAD"),
        rev(dir.path(), "main"),
        "no switch"
    );
}

#[test]
fn a_new_pull_request_branch_from_a_fork_has_no_upstream() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, _a, b, _c) = branches();

    let outcome = set_pull_request_branch(&repo, "pr/12-fix", &b, None, false).unwrap();

    assert_eq!(outcome, PullRequestBranch::Created);
    assert_eq!(config(dir.path(), "branch.pr/12-fix.remote"), None);
}

#[test]
fn an_existing_branch_at_the_commit_is_up_to_date() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo, a, _b, _c) = branches();
    let main = target(&repo, "refs/heads/main").unwrap();
    assert_eq!(main, a);
    repo.branch(
        "pr/1-x",
        &repo.find_commit(git2::Oid::from_str(&a).unwrap()).unwrap(),
        false,
    )
    .unwrap();

    let outcome = set_pull_request_branch(&repo, "pr/1-x", &a, None, false).unwrap();

    assert_eq!(outcome, PullRequestBranch::UpToDate);
}

#[test]
fn an_existing_branch_behind_the_pull_request_is_fast_forwarded() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, a, b, _c) = branches();
    git(dir.path(), &["branch", "pr/1-x", &a]);

    let outcome = set_pull_request_branch(&repo, "pr/1-x", &b, None, false).unwrap();

    assert_eq!(outcome, PullRequestBranch::FastForwarded);
    assert_eq!(target(&repo, "refs/heads/pr/1-x"), Some(b));
}

#[test]
fn a_diverged_branch_is_left_alone_unless_reset() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, _a, b, c) = branches();
    git(dir.path(), &["branch", "pr/1-x", &c]);

    let kept = set_pull_request_branch(&repo, "pr/1-x", &b, None, false).unwrap();
    assert_eq!(kept, PullRequestBranch::Diverged);
    assert_eq!(target(&repo, "refs/heads/pr/1-x"), Some(c));

    let reset = set_pull_request_branch(&repo, "pr/1-x", &b, None, true).unwrap();
    assert_eq!(reset, PullRequestBranch::Reset);
    assert_eq!(target(&repo, "refs/heads/pr/1-x"), Some(b));
}

/// The checked-out branch never moves under the work tree: nothing changes, also with reset.
#[test]
fn the_checked_out_branch_is_left_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, a, b, _c) = branches();
    git(dir.path(), &["switch", "-q", "-c", "pr/1-x", &a]);

    for reset in [false, true] {
        let outcome = set_pull_request_branch(&repo, "pr/1-x", &b, None, reset).unwrap();
        assert_eq!(outcome, PullRequestBranch::CheckedOut);
        assert_eq!(target(&repo, "refs/heads/pr/1-x"), Some(a.clone()));
    }
}

/// The same for a branch another worktree has checked out.
#[test]
fn a_branch_checked_out_in_another_worktree_is_left_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, a, b, _c) = branches();
    git(dir.path(), &["branch", "pr/1-x", &a]);
    let other = tempfile::TempDir::new().unwrap();
    let worktree = other.path().join("wt");
    git(
        dir.path(),
        &[
            "worktree",
            "add",
            "-q",
            worktree.to_str().unwrap(),
            "pr/1-x",
        ],
    );

    let outcome = set_pull_request_branch(&repo, "pr/1-x", &b, None, true).unwrap();

    assert_eq!(outcome, PullRequestBranch::CheckedOut);
    assert_eq!(target(&repo, "refs/heads/pr/1-x"), Some(a));
}

#[test]
fn an_unknown_commit_is_an_error() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo, _a, _b, _c) = branches();
    let missing = "0123456789012345678901234567890123456789";
    assert!(set_pull_request_branch(&repo, "pr/1-x", missing, None, false).is_err());
    assert_eq!(target(&repo, "refs/heads/pr/1-x"), None);
}

#[test]
fn the_fork_url_is_spelled_like_the_remote_url() {
    for (remote, expected) in [
        (
            "https://bitbucket.org/acme/widget.git",
            "https://bitbucket.org/ada/widget-fork.git",
        ),
        (
            "https://rene@bitbucket.org/acme/widget.git",
            "https://rene@bitbucket.org/ada/widget-fork.git",
        ),
        (
            "https://bitbucket.org/acme/widget",
            "https://bitbucket.org/ada/widget-fork",
        ),
        (
            "git@bitbucket.org:acme/widget.git",
            "git@bitbucket.org:ada/widget-fork.git",
        ),
        (
            "ssh://git@bitbucket.org:22/acme/widget.git",
            "ssh://git@bitbucket.org:22/ada/widget-fork.git",
        ),
    ] {
        assert_eq!(
            fork_url(remote, "ada/widget-fork").as_deref(),
            Some(expected),
            "{remote}"
        );
    }
}

#[test]
fn a_fork_name_that_is_not_owner_and_name_gives_no_url() {
    for full_name in [
        "ada",
        "ada/widget/extra",
        "../widget",
        "ada/..",
        "ada/wid get",
        "ada/widget?x=1",
        "/widget",
        "",
    ] {
        assert_eq!(
            fork_url("https://bitbucket.org/acme/widget.git", full_name),
            None,
            "{full_name}"
        );
    }
    assert_eq!(fork_url("not a url", "ada/widget"), None);
}
