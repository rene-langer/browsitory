//! Merging a tag or a commit into the current branch (#1393), compared with git on a twin:
//! `start_merge` takes a tag as `refs/tags/<name>` and a commit as its full id. The merge
//! message is `git merge <name>`'s (`Merge tag 'v1'`, with an annotated tag's message under
//! it and without its signature; `Merge commit '<id>'`), `merge.log` lists the commits under
//! `tag 'v1'` or `commit '<id>'`, and a fast-forward's reflog says `merge <name>: Fast-forward`
//! as git writes it for the name typed. The merge dialog's preview takes the same targets.

mod common;

use std::path::Path;
use std::time::Duration;

use git2::Repository;
use git_core::merge::{merge_preview, start_merge, FastForward, MergeOptions, MergeOutcome};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn commit_file(dir: &Path, name: &str, contents: &str, message: &str) {
    std::fs::write(dir.join(name), contents).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// `main` (init, dev) checked out, `feature` (init, feat, feat 2) with the lightweight tag
/// `light` at feat and the annotated tag `v1` ("Release one", a blank line, "More body") at
/// feat 2.
fn repo() -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("tag.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(path, &["config", key, value]);
    }
    commit_file(path, "a", "a\n", "init");
    git(path, &["checkout", "-q", "-b", "feature"]);
    commit_file(path, "b", "b\n", "feat");
    git(path, &["tag", "light"]);
    commit_file(path, "b", "b\nb2\n", "feat 2");
    git(
        path,
        &["tag", "-a", "-m", "Release one\n\nMore body\n", "v1"],
    );
    git(path, &["checkout", "-q", "main"]);
    commit_file(path, "c", "c\n", "dev");
    let repo = Repository::open(path).unwrap();
    (dir, repo)
}

fn merge_msg(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(".git/MERGE_MSG")).expect("MERGE_MSG")
}

fn no_ff() -> MergeOptions {
    MergeOptions {
        fast_forward: FastForward::Never,
        ..MergeOptions::default()
    }
}

/// Runs `git <args>` on a twin of `dir`, then `app` on `repo`; both must leave the same
/// `MERGE_MSG`. Returns it.
fn assert_message_as_git(
    dir: &Path,
    repo: &Repository,
    args: &[&str],
    app: impl FnOnce(&Repository),
) -> String {
    let (twin_dir, _twin) = common::twin(dir);
    let output = test_support::git(twin_dir.path(), args);
    assert!(
        twin_dir.path().join(".git/MERGE_HEAD").exists(),
        "git {args:?} left no merge: {output:?}"
    );
    app(repo);
    let ours = merge_msg(dir);
    assert_eq!(ours, merge_msg(twin_dir.path()), "after git {args:?}");
    ours
}

fn feature_tip(repo: &Repository) -> String {
    repo.revparse_single("feature").unwrap().id().to_string()
}

#[test]
fn a_lightweight_tag_is_merged_as_git_merges_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "light"],
        |repo| {
            let outcome = start_merge(repo, "refs/tags/light", MergeOptions::default());
            assert_eq!(outcome.unwrap(), MergeOutcome::Merged);
        },
    );
    assert_eq!(message, "Merge tag 'light'\n");
    let merge_head = std::fs::read_to_string(dir.path().join(".git/MERGE_HEAD")).unwrap();
    let light = repo.revparse_single("light^{commit}").unwrap().id();
    assert_eq!(merge_head.trim(), light.to_string());
}

#[test]
fn an_annotated_tag_brings_its_message_into_the_merge_message_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["switch", "-q", "-c", "topic"]);
    let message =
        assert_message_as_git(dir.path(), &repo, &["merge", "--no-commit", "v1"], |repo| {
            let outcome = start_merge(repo, "refs/tags/v1", MergeOptions::default());
            assert_eq!(outcome.unwrap(), MergeOutcome::Merged);
        });
    assert_eq!(
        message,
        "Merge tag 'v1' into topic\n\nRelease one\n\nMore body\n"
    );
}

#[test]
fn merge_log_lists_a_tag_s_commits_under_its_name_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.log", "true"]);
    let message =
        assert_message_as_git(dir.path(), &repo, &["merge", "--no-commit", "v1"], |repo| {
            let outcome = start_merge(repo, "refs/tags/v1", MergeOptions::default());
            assert_eq!(outcome.unwrap(), MergeOutcome::Merged);
        });
    assert_eq!(
        message,
        "Merge tag 'v1'\n\nRelease one\n\nMore body\n\n* tag 'v1':\n  feat 2\n  feat\n"
    );
}

#[test]
fn an_annotated_tag_without_a_message_adds_nothing_to_the_title() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let tip = feature_tip(&repo);
    let object = format!(
        "object {tip}\ntype commit\ntag empty\ntagger Test User <test@example.com> 1700000000 +0000\n\n"
    );
    let tag = repo
        .odb()
        .unwrap()
        .write(git2::ObjectType::Tag, object.as_bytes());
    repo.reference("refs/tags/empty", tag.unwrap(), false, "test")
        .unwrap();
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "empty"],
        |repo| {
            let outcome = start_merge(repo, "refs/tags/empty", MergeOptions::default());
            assert_eq!(outcome.unwrap(), MergeOutcome::Merged);
        },
    );
    assert_eq!(message, "Merge tag 'empty'\n");
}

/// git puts the signature and gpg's verdict under the message as comment lines, which the
/// commit's cleanup drops; the app leaves both out. Compared after `git stripspace -s`.
#[test]
fn a_signed_tag_s_signature_stays_out_of_the_merge_message() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let tip = feature_tip(&repo);
    let object = format!(
        "object {tip}\ntype commit\ntag signed\ntagger Test User <test@example.com> 1700000000 +0000\n\nSigned release\n\nbody line\n-----BEGIN PGP SIGNATURE-----\n\niQEzBAABCAAdFiEE\n-----END PGP SIGNATURE-----\n"
    );
    let tag = repo
        .odb()
        .unwrap()
        .write(git2::ObjectType::Tag, object.as_bytes());
    repo.reference("refs/tags/signed", tag.unwrap(), false, "test")
        .unwrap();
    let (twin_dir, _twin) = common::twin(dir.path());
    let _ = test_support::git(twin_dir.path(), &["merge", "--no-commit", "signed"]);
    assert!(twin_dir.path().join(".git/MERGE_HEAD").exists());
    let outcome = start_merge(&repo, "refs/tags/signed", MergeOptions::default());
    assert_eq!(outcome.unwrap(), MergeOutcome::Merged);

    let ours = merge_msg(dir.path());
    assert_eq!(ours, "Merge tag 'signed'\n\nSigned release\n\nbody line\n");
    let stripped = |text: &str| {
        let mut child = std::process::Command::new("git")
            .args(["stripspace", "-s"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };
    assert_eq!(stripped(&ours), stripped(&merge_msg(twin_dir.path())));
}

#[test]
fn a_commit_is_merged_by_its_id_as_git_merges_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let tip = feature_tip(&repo);
    let message =
        assert_message_as_git(dir.path(), &repo, &["merge", "--no-commit", &tip], |repo| {
            let outcome = start_merge(repo, &tip, MergeOptions::default());
            assert_eq!(outcome.unwrap(), MergeOutcome::Merged);
        });
    assert_eq!(message, format!("Merge commit '{tip}'\n"));
    let merge_head = std::fs::read_to_string(dir.path().join(".git/MERGE_HEAD")).unwrap();
    assert_eq!(merge_head.trim(), tip);
}

#[test]
fn merge_log_lists_a_commit_s_commits_under_its_id_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.log", "true"]);
    git(dir.path(), &["switch", "-q", "-c", "topic"]);
    let tip = feature_tip(&repo);
    let message =
        assert_message_as_git(dir.path(), &repo, &["merge", "--no-commit", &tip], |repo| {
            let outcome = start_merge(repo, &tip, MergeOptions::default());
            assert_eq!(outcome.unwrap(), MergeOutcome::Merged);
        });
    assert_eq!(
        message,
        format!("Merge commit '{tip}' into topic\n\n* commit '{tip}':\n  feat 2\n  feat\n")
    );
}

#[test]
fn a_merge_commit_of_a_tag_or_commit_without_fast_forward_names_it_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    // `main` at init: both could fast-forward.
    git(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "--no-ff", "v1"],
        |repo| {
            assert_eq!(
                start_merge(repo, "refs/tags/v1", no_ff()).unwrap(),
                MergeOutcome::Merged
            )
        },
    );
    assert_eq!(message, "Merge tag 'v1'\n\nRelease one\n\nMore body\n");
}

/// The newest reflog message of `refname`.
fn newest(dir: &Path, refname: &str) -> String {
    git(dir, &["reflog", "show", "-n", "1", "--format=%gs", refname])
}

/// `main` reset to init, so it can fast-forward; `what` gives the name `git merge` gets and the
/// target the app gets. Runs git on a twin and the app; the reflogs of `main` and HEAD must
/// match. Returns `main`'s newest message and the name.
fn assert_fast_forward_reflog_as_git(
    what: impl FnOnce(&Repository) -> (String, String),
) -> (String, String) {
    let (dir, repo) = repo();
    git(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    let (name, target) = what(&repo);
    let (twin_dir, _twin) = common::twin(dir.path());
    git(twin_dir.path(), &["merge", &name]);
    assert_eq!(
        start_merge(&repo, &target, MergeOptions::default()).unwrap(),
        MergeOutcome::FastForwarded
    );
    let twin = Repository::open(twin_dir.path()).unwrap();
    assert_eq!(repo.head().unwrap().target(), twin.head().unwrap().target());
    for refname in ["refs/heads/main", "HEAD"] {
        assert_eq!(
            newest(dir.path(), refname),
            newest(twin_dir.path(), refname),
            "{refname} after git merge {name}"
        );
    }
    (newest(dir.path(), "refs/heads/main"), name)
}

#[test]
fn a_fast_forward_to_a_tag_writes_the_reflog_message_git_writes_for_its_name() {
    if !test_support::require_tool("git") {
        return;
    }
    let (message, _) =
        assert_fast_forward_reflog_as_git(|_| ("v1".to_string(), "refs/tags/v1".to_string()));
    assert_eq!(message, "merge v1: Fast-forward\n");
}

#[test]
fn a_fast_forward_to_a_commit_writes_the_reflog_message_git_writes_for_its_id() {
    if !test_support::require_tool("git") {
        return;
    }
    let (message, tip) = assert_fast_forward_reflog_as_git(|repo| {
        let tip = feature_tip(repo);
        (tip.clone(), tip)
    });
    assert_eq!(message, format!("merge {tip}: Fast-forward\n"));
}

#[test]
fn fast_forward_only_names_the_tag_it_refuses() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = repo();
    let options = MergeOptions {
        fast_forward: FastForward::Only,
        ..MergeOptions::default()
    };
    let error = start_merge(&repo, "refs/tags/v1", options).unwrap_err();
    assert!(
        matches!(&error, git_core::merge::MergeError::NotFastForward(name) if name == "v1"),
        "{error:?}"
    );
}

#[test]
fn an_unknown_commit_id_is_refused_without_a_merge() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let missing = "0123456789abcdef0123456789abcdef01234567";
    assert!(start_merge(&repo, missing, MergeOptions::default()).is_err());
    assert!(!dir.path().join(".git/MERGE_HEAD").exists());
}

#[test]
fn the_merge_preview_takes_a_tag_or_a_commit() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = repo();
    let budget = Duration::from_secs(30);
    let tag = merge_preview(&repo, "refs/tags/light", budget).unwrap();
    assert_eq!(tag.incoming, Some(1));
    assert!(!tag.up_to_date);
    let tip = feature_tip(&repo);
    let commit = merge_preview(&repo, &tip, budget).unwrap();
    assert_eq!(commit.incoming, Some(2));
    let init = repo.revparse_single("main~1").unwrap().id().to_string();
    assert!(merge_preview(&repo, &init, budget).unwrap().up_to_date);
}

#[test]
fn a_tag_merged_into_a_branch_without_commits_moves_it_to_the_tag_s_commit() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["switch", "-q", "--orphan", "fresh"]);
    let outcome = start_merge(&repo, "refs/tags/v1", MergeOptions::default()).unwrap();
    assert_eq!(outcome, MergeOutcome::FastForwarded);
    let fresh = repo.find_reference("refs/heads/fresh").unwrap().target();
    assert_eq!(fresh.map(|id| id.to_string()), Some(feature_tip(&repo)));
}

/// git takes 40 hex characters as the object id, even when a branch has that name (it warns
/// "refname is ambiguous"), and still names the merge after the branch.
#[test]
fn a_branch_named_like_a_commit_id_merges_the_commit_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let feat = repo.revparse_single("feature~1").unwrap().id().to_string();
    // A branch named like `feat` (feature~1), pointing at feature's tip.
    git(
        dir.path(),
        &["update-ref", &format!("refs/heads/{feat}"), "feature"],
    );
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", &feat],
        |repo| {
            let outcome = start_merge(repo, &feat, MergeOptions::default());
            assert_eq!(outcome.unwrap(), MergeOutcome::Merged);
        },
    );
    assert_eq!(message, format!("Merge branch '{feat}'\n"));
    let merge_head = std::fs::read_to_string(dir.path().join(".git/MERGE_HEAD")).unwrap();
    assert_eq!(merge_head.trim(), feat);
}

#[test]
fn an_annotated_tag_message_without_a_final_newline_gets_one_as_git_gives_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let tip = feature_tip(&repo);
    let object = format!(
        "object {tip}\ntype commit\ntag nonl\ntagger Test User <test@example.com> 1700000000 +0000\n\nno newline at end"
    );
    let tag = repo
        .odb()
        .unwrap()
        .write(git2::ObjectType::Tag, object.as_bytes());
    repo.reference("refs/tags/nonl", tag.unwrap(), false, "test")
        .unwrap();
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "nonl"],
        |repo| {
            let outcome = start_merge(repo, "refs/tags/nonl", MergeOptions::default());
            assert_eq!(outcome.unwrap(), MergeOutcome::Merged);
        },
    );
    assert_eq!(message, "Merge tag 'nonl'\n\nno newline at end\n");
}

#[test]
fn a_missing_branch_tag_or_commit_is_not_found() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = repo();
    for target in [
        "nope",
        "deadbeef",
        "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
        "refs/tags/nope",
        "0123456789abcdef0123456789abcdef01234567",
    ] {
        match start_merge(&repo, target, MergeOptions::default()) {
            Err(git_core::merge::MergeError::Git(error)) => {
                assert_eq!(error.code(), git2::ErrorCode::NotFound, "{target}: {error}")
            }
            other => panic!("{target}: {other:?}"),
        }
    }
}
