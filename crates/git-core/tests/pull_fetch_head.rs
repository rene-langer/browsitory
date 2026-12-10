//! #1413: a branch whose upstream (`branch.<name>.merge`) no fetch refspec of its remote maps
//! is pulled as `git pull` pulls it: its fetch puts the merge ref into `FETCH_HEAD` (marked for
//! merge), and the pull fast-forwards to, merges or rebases onto `FETCH_HEAD`. Here `git fetch`
//! writes `FETCH_HEAD` (as `git pull` runs it); the pull's own fetch is covered by the worker's
//! tests. Each case is compared with `git pull` on a twin.

mod common;

use std::path::{Path, PathBuf};

use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::merge::{start_merge, MergeOptions, MergeOutcome};
use git_core::rebase::RebaseStepResult;
use git_core::remote::{pull_after_fetch, PullOutcome};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git_command(dir)
        .env("GIT_EDITOR", "true")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The issue's repositories in one folder: `up` (`main` with `i` and `i2`, `feature` moved to
/// `i2`) and `loc`, a clone made at `i` whose `origin` fetches only `main`, on `feature`
/// tracking `origin`'s `feature`. With `diverged`, `loc`'s `feature` has a commit of its own,
/// `l`. Returns the folder and `loc`.
fn repos(diverged: bool) -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::TempDir::new().unwrap();
    let up = root.path().join("up");
    let loc = root.path().join("loc");
    git(root.path(), &["init", "-q", "-b", "main", "up"]);
    configure(&up);
    std::fs::write(up.join("f"), "i\n").unwrap();
    git(&up, &["add", "f"]);
    git(&up, &["commit", "-q", "-m", "i"]);
    git(&up, &["branch", "feature"]);
    git(
        root.path(),
        &["clone", "-q", up.to_str().unwrap(), loc.to_str().unwrap()],
    );
    configure(&loc);
    git(
        &loc,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/main:refs/remotes/origin/main",
        ],
    );
    git(&loc, &["switch", "-q", "-c", "feature"]);
    git(&loc, &["config", "branch.feature.remote", "origin"]);
    git(
        &loc,
        &["config", "branch.feature.merge", "refs/heads/feature"],
    );
    std::fs::write(up.join("g"), "i2\n").unwrap();
    git(&up, &["add", "g"]);
    git(&up, &["commit", "-q", "-m", "i2"]);
    git(&up, &["branch", "-f", "feature", "main"]);
    if diverged {
        std::fs::write(loc.join("h"), "l\n").unwrap();
        git(&loc, &["add", "h"]);
        git(&loc, &["commit", "-q", "-m", "l"]);
    }
    (root, loc)
}

fn configure(dir: &Path) {
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
        ("pull.rebase", "false"),
    ] {
        git(dir, &["config", key, value]);
    }
}

/// A copy of `loc` beside it (`loc2`), so its `origin` (an absolute path) is the same `up`.
fn twin(root: &Path, loc: &Path) -> PathBuf {
    let twin = root.join("loc2");
    copy(loc, &twin);
    twin
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn rev(dir: &Path, revision: &str) -> String {
    git(dir, &["rev-parse", revision]).trim().to_string()
}

#[test]
fn a_pull_fast_forwards_to_fetch_head_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, loc) = repos(false);
    let theirs = twin(root.path(), &loc);
    // Without arguments: git's reflog message names them (`pull -q: Fast-forward`).
    git(&theirs, &["pull"]);
    git(&loc, &["fetch", "-q"]);
    let repo = Repository::open(&loc).unwrap();

    let outcome = pull_after_fetch(&repo, "origin", "feature").unwrap();

    assert_eq!(
        outcome,
        PullOutcome::FastForwarded {
            upstream_ref: "FETCH_HEAD".to_string()
        }
    );
    assert_eq!(rev(&loc, "HEAD"), rev(&theirs, "HEAD"));
    assert_eq!(rev(&loc, "HEAD"), rev(&root.path().join("up"), "feature"));
    assert_eq!(
        git(&loc, &["reflog", "-1", "--format=%gs"]),
        git(&theirs, &["reflog", "-1", "--format=%gs"])
    );
    assert_eq!(git(&loc, &["status", "--porcelain"]), "");
}

#[test]
fn a_diverged_pull_merges_fetch_head_with_git_pull_s_message() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, loc) = repos(true);
    let theirs = twin(root.path(), &loc);
    // Browsitory's merge leaves its commit to the commit box, as `--no-commit`.
    git(&theirs, &["pull", "-q", "--no-rebase", "--no-commit"]);
    git(&loc, &["fetch", "-q"]);
    let repo = Repository::open(&loc).unwrap();

    let outcome = pull_after_fetch(&repo, "origin", "feature").unwrap();
    assert_eq!(
        outcome,
        PullOutcome::Diverged {
            upstream_ref: "FETCH_HEAD".to_string()
        }
    );
    let merged = start_merge(
        &repo,
        "FETCH_HEAD",
        MergeOptions {
            pull: true,
            ..MergeOptions::default()
        },
    )
    .unwrap();
    assert_eq!(merged, MergeOutcome::Merged);

    let read =
        |dir: &Path, file: &str| std::fs::read_to_string(dir.join(".git").join(file)).unwrap();
    assert_eq!(read(&loc, "MERGE_MSG"), read(&theirs, "MERGE_MSG"));
    assert!(
        read(&loc, "MERGE_MSG").starts_with("Merge branch 'feature' of "),
        "{}",
        read(&loc, "MERGE_MSG")
    );
    assert_eq!(read(&loc, "MERGE_HEAD"), read(&theirs, "MERGE_HEAD"));
    assert_eq!(git(&loc, &["write-tree"]), git(&theirs, &["write-tree"]));
}

#[test]
fn a_diverged_pull_rebases_onto_fetch_head_as_git_pull_rebase_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, loc) = repos(true);
    let theirs = twin(root.path(), &loc);
    git(&theirs, &["pull", "-q", "--rebase"]);
    git(&loc, &["fetch", "-q"]);
    let repo = Repository::open(&loc).unwrap();

    let outcome = pull_after_fetch(&repo, "origin", "feature").unwrap();
    assert_eq!(
        outcome,
        PullOutcome::Diverged {
            upstream_ref: "FETCH_HEAD".to_string()
        }
    );
    let (_, step) =
        git_core::pull_rebase::start_pull_rebase(&repo, "FETCH_HEAD", HookOptions::default())
            .unwrap();
    assert_eq!(step, RebaseStepResult::Done);

    assert_eq!(rev(&loc, "HEAD~1"), rev(&theirs, "HEAD~1"));
    assert_eq!(rev(&loc, "HEAD^{tree}"), rev(&theirs, "HEAD^{tree}"));
    assert_eq!(
        git(&loc, &["log", "--format=%s"]),
        git(&theirs, &["log", "--format=%s"])
    );
}

struct Quiet;

impl git_core::remote::TransferReporter for Quiet {
    fn report(&mut self, _event: git_core::remote::TransferProgress) {}
}

struct NoCredentials;

impl git_core::remote::CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("no credentials for a local remote"))
    }
}

/// The entries of `dir`'s `FETCH_HEAD` marked for merge: each commit and the remote ref its
/// description names, without the URL.
fn for_merge(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join(".git").join("FETCH_HEAD"))
        .unwrap()
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let id = fields.next()?;
            let marked = fields.next()?.is_empty();
            let description = fields.next()?.split(" of ").next()?;
            marked.then(|| format!("{id} {description}"))
        })
        .collect()
}

/// Browsitory's own fetch for the pull writes `FETCH_HEAD` as git's does: only the merge ref
/// marked for merge, and the pull then fast-forwards to it.
#[test]
fn the_pull_s_fetch_marks_only_the_merge_ref_for_merge_as_git_fetch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (root, loc) = repos(false);
    // A refspec for a branch `up` doesn't have, whose tracking ref the fetch prunes.
    git(
        &loc,
        &[
            "config",
            "--add",
            "remote.origin.fetch",
            "+refs/heads/gone/*:refs/remotes/origin/gone/*",
        ],
    );
    git(&loc, &["config", "fetch.prune", "true"]);
    git(&loc, &["update-ref", "refs/remotes/origin/gone/x", "HEAD"]);
    let theirs = twin(root.path(), &loc);
    git(&theirs, &["fetch", "-q"]);
    let repo = Repository::open(&loc).unwrap();

    git_core::remote::fetch_for_pull(
        &repo,
        "origin",
        "feature",
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    let marked = for_merge(&loc);
    let outcome = pull_after_fetch(&repo, "origin", "feature").unwrap();

    assert_eq!(marked, for_merge(&theirs));
    assert_eq!(marked.len(), 1, "{marked:?}");
    // The remote's own refspecs are fetched and pruned too.
    let main = "refs/remotes/origin/main";
    assert_eq!(rev(&loc, main), rev(&theirs, main));
    assert_eq!(rev(&loc, main), rev(&root.path().join("up"), "main"));
    assert!(repo.find_reference("refs/remotes/origin/gone/x").is_err());
    assert!(Repository::open(&theirs)
        .unwrap()
        .find_reference("refs/remotes/origin/gone/x")
        .is_err());
    assert_eq!(
        outcome,
        PullOutcome::FastForwarded {
            upstream_ref: "FETCH_HEAD".to_string()
        }
    );
    assert_eq!(rev(&loc, "HEAD"), rev(&root.path().join("up"), "feature"));
}
