//! The `MERGE_MSG` a merge leaves for its commit (#1401), compared with `git merge --no-commit`
//! and `git pull --no-rebase --no-commit` run on a twin: `into <branch>` unless
//! `merge.suppressDest` matches (`main` and `master` by default), a remote-tracking branch by
//! its short name, `merge.log`'s list of the merged commits, a pull's `of <url>`, and git's
//! `# Conflicts:` list in the comment character `core.commentChar` sets, after a scissors line
//! with `commit.cleanup=scissors`.

mod common;

use std::path::Path;

use git2::Repository;
use git_core::merge::{start_merge, FastForward, MergeOptions, MergeOutcome};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn configure(path: &Path) {
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(path, &["config", key, value]);
    }
}

fn commit_file(dir: &Path, name: &str, contents: &str, message: &str) {
    std::fs::write(dir.join(name), contents).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// The issue's repository: `main` (init), `develop` (init, dev) checked out, `feature` (init,
/// feat, feat 2) and `refs/remotes/origin/feature` at `feature`.
fn repo() -> (TempDir, Repository) {
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    configure(path);
    commit_file(path, "a", "a\n", "init");
    git(path, &["checkout", "-q", "-b", "develop"]);
    git(path, &["checkout", "-q", "-b", "feature"]);
    commit_file(path, "b", "b\n", "feat");
    commit_file(path, "b", "b\nb2\n", "feat 2");
    git(path, &["checkout", "-q", "develop"]);
    commit_file(path, "c", "c\n", "dev");
    git(
        path,
        &["update-ref", "refs/remotes/origin/feature", "feature"],
    );
    let repo = Repository::open(path).unwrap();
    (dir, repo)
}

/// `develop` and `conflicting` both change `a`.
fn with_conflicting_branch(dir: &Path) {
    git(dir, &["checkout", "-q", "-b", "conflicting", "main"]);
    commit_file(dir, "a", "theirs\n", "conflicting change");
    git(dir, &["checkout", "-q", "develop"]);
    commit_file(dir, "a", "ours\n", "our change");
}

fn merge_msg(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(".git/MERGE_MSG")).expect("MERGE_MSG")
}

/// Runs `git <args>` (which may stop on conflicts) on a twin of `dir`, then `app` on `repo`,
/// and checks both leave the same `MERGE_MSG`. Returns it.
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

fn merge(repo: &Repository, target: &str) -> MergeOutcome {
    start_merge(repo, target, MergeOptions::default()).unwrap()
}

fn merge_no_ff(repo: &Repository, target: &str) -> MergeOutcome {
    let options = MergeOptions {
        fast_forward: FastForward::Never,
        ..MergeOptions::default()
    };
    start_merge(repo, target, options).unwrap()
}

#[test]
fn a_merge_into_another_branch_than_main_says_into_which() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "feature"],
        |repo| assert_eq!(merge(repo, "feature"), MergeOutcome::Merged),
    );
    assert_eq!(message, "Merge branch 'feature' into develop\n");
}

#[test]
fn a_remote_tracking_branch_is_named_by_its_short_name() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "origin/feature"],
        |repo| {
            assert_eq!(
                merge(repo, "refs/remotes/origin/feature"),
                MergeOutcome::Merged
            )
        },
    );
    assert_eq!(
        message,
        "Merge remote-tracking branch 'origin/feature' into develop\n"
    );
}

#[test]
fn a_merge_into_main_leaves_out_the_branch_as_git_does_by_default() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "main"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "--no-ff", "feature"],
        |repo| assert_eq!(merge_no_ff(repo, "feature"), MergeOutcome::Merged),
    );
    assert_eq!(message, "Merge branch 'feature'\n");
}

#[test]
fn merge_suppress_dest_patterns_decide_which_branches_go_unnamed() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.suppressDest", "dev*"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "feature"],
        |repo| assert_eq!(merge(repo, "feature"), MergeOutcome::Merged),
    );
    assert_eq!(message, "Merge branch 'feature'\n");
}

#[test]
fn an_empty_merge_suppress_dest_names_main_too() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "main"]);
    git(dir.path(), &["config", "merge.suppressDest", ""]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "--no-ff", "feature"],
        |repo| assert_eq!(merge_no_ff(repo, "feature"), MergeOutcome::Merged),
    );
    assert_eq!(message, "Merge branch 'feature' into main\n");
}

#[test]
fn a_merge_on_a_detached_head_says_into_head() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "--detach", "develop"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "feature"],
        |repo| assert_eq!(merge(repo, "feature"), MergeOutcome::Merged),
    );
    assert_eq!(message, "Merge branch 'feature' into HEAD\n");
}

#[test]
fn merge_log_lists_the_merged_commits_newest_first() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.log", "true"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "origin/feature"],
        |repo| {
            assert_eq!(
                merge(repo, "refs/remotes/origin/feature"),
                MergeOutcome::Merged
            )
        },
    );
    assert_eq!(
        message,
        "Merge remote-tracking branch 'origin/feature' into develop\n\n\
         * origin/feature:\n  feat 2\n  feat\n"
    );
}

#[test]
fn a_merge_log_count_cuts_the_list_short_and_counts_the_commits() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.log", "1"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "feature"],
        |repo| assert_eq!(merge(repo, "feature"), MergeOutcome::Merged),
    );
    assert_eq!(
        message,
        "Merge branch 'feature' into develop\n\n* feature: (2 commits)\n  feat 2\n  ...\n"
    );
}

#[test]
fn merge_log_leaves_out_merge_commits() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "topic", "main"]);
    commit_file(path, "t", "t\n", "topic work");
    git(path, &["checkout", "-q", "feature"]);
    git(
        path,
        &["merge", "-q", "--no-ff", "-m", "Merge topic", "topic"],
    );
    git(path, &["checkout", "-q", "develop"]);
    git(path, &["config", "merge.log", "true"]);
    let message =
        assert_message_as_git(path, &repo, &["merge", "--no-commit", "feature"], |repo| {
            assert_eq!(merge(repo, "feature"), MergeOutcome::Merged)
        });
    assert!(!message.contains("Merge topic"), "{message}");
}

#[test]
fn a_conflicted_merge_lists_the_conflicts_under_git_s_heading() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    with_conflicting_branch(dir.path());
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "conflicting"],
        |repo| {
            assert!(matches!(
                merge(repo, "conflicting"),
                MergeOutcome::Conflicted { .. }
            ))
        },
    );
    assert_eq!(
        message,
        "Merge branch 'conflicting' into develop\n\n# Conflicts:\n#\ta\n"
    );
}

#[test]
fn the_conflict_list_uses_core_comment_char() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    with_conflicting_branch(dir.path());
    git(dir.path(), &["config", "core.commentChar", ";"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "conflicting"],
        |repo| {
            merge(repo, "conflicting");
        },
    );
    assert_eq!(
        message,
        "Merge branch 'conflicting' into develop\n\n; Conflicts:\n;\ta\n"
    );
}

#[test]
fn the_conflict_list_follows_a_scissors_line_with_commit_cleanup_scissors() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    with_conflicting_branch(dir.path());
    git(dir.path(), &["config", "commit.cleanup", "scissors"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "conflicting"],
        |repo| {
            merge(repo, "conflicting");
        },
    );
    assert!(
        message.contains("# ------------------------ >8 ------------------------\n"),
        "{message}"
    );
}

#[test]
fn a_conflicted_merge_with_merge_log_has_the_list_then_the_conflicts() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    with_conflicting_branch(dir.path());
    git(dir.path(), &["config", "merge.log", "true"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "conflicting"],
        |repo| {
            merge(repo, "conflicting");
        },
    );
    assert_eq!(
        message,
        "Merge branch 'conflicting' into develop\n\n* conflicting:\n  conflicting change\n\n\
         # Conflicts:\n#\ta\n"
    );
}

/// The file/folder conflict path writes its own `MERGE_MSG` (#410); its subject is the same.
#[test]
fn a_file_folder_conflict_names_the_merge_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    git(path, &["checkout", "-q", "-b", "side", "main"]);
    std::fs::create_dir(path.join("c")).unwrap();
    commit_file(path, "c/g", "g\n", "c becomes a folder");
    git(path, &["checkout", "-q", "develop"]);
    commit_file(path, "c", "file\n", "c is a file");
    let outcome = merge(&repo, "side");
    assert!(
        matches!(outcome, MergeOutcome::Conflicted { .. }),
        "{outcome:?}"
    );
    let message = merge_msg(path);
    assert_eq!(
        message.lines().next(),
        Some("Merge branch 'side' into develop"),
        "{message}"
    );
}

/// `up` with `main` (init) and `feature` (init, feat); `clone` of `up` (by `url`) on `develop`,
/// which tracks `origin/feature` and has its own commit `dev`; then `up`'s `feature` gets
/// `feat 2` and `clone` fetches it, so the pull has diverged.
struct PullFixture {
    _root: TempDir,
    clone: std::path::PathBuf,
}

fn pull_fixture(url_of: impl FnOnce(&Path) -> String, branch: &str) -> PullFixture {
    let root = TempDir::new().unwrap();
    let up = root.path().join("up");
    std::fs::create_dir(&up).unwrap();
    git(&up, &["init", "-q", "-b", "main"]);
    configure(&up);
    commit_file(&up, "a", "a\n", "init");
    git(&up, &["checkout", "-q", "-b", "feature"]);
    commit_file(&up, "b", "b\n", "feat");
    git(&up, &["checkout", "-q", "main"]);
    let url = url_of(&up);
    let clone = root.path().join("clone");
    git(root.path(), &["clone", "-q", &url, clone.to_str().unwrap()]);
    configure(&clone);
    git(
        &clone,
        &["checkout", "-q", "-b", branch, "--track", "origin/feature"],
    );
    commit_file(&clone, "c", "c\n", "dev");
    git(&up, &["checkout", "-q", "feature"]);
    commit_file(&up, "b", "b\nb2\n", "feat 2");
    git(&up, &["checkout", "-q", "main"]);
    git(&clone, &["fetch", "-q"]);
    PullFixture { _root: root, clone }
}

fn pull_merge(repo: &Repository) -> MergeOutcome {
    let options = MergeOptions {
        pull: true,
        ..MergeOptions::default()
    };
    start_merge(repo, "refs/remotes/origin/feature", options).unwrap()
}

/// The URL as git writes it into `FETCH_HEAD`: trailing slashes, then one `.git`, taken off.
#[test]
fn a_pull_names_the_remote_branch_and_url_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = pull_fixture(|up| format!("{}/.git/", up.to_str().unwrap()), "develop");
    let repo = Repository::open(&fixture.clone).unwrap();
    let message = assert_message_as_git(
        &fixture.clone,
        &repo,
        &["pull", "-q", "--no-rebase", "--no-commit"],
        |repo| assert_eq!(pull_merge(repo), MergeOutcome::Merged),
    );
    assert!(
        message.starts_with("Merge branch 'feature' of ")
            && message.ends_with("up/ into develop\n"),
        "{message}"
    );
}

#[test]
fn a_pull_into_main_with_merge_log_lists_the_commits_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = pull_fixture(|up| up.to_str().unwrap().to_string(), "main-work");
    git(&fixture.clone, &["branch", "-q", "-m", "main", "old-main"]);
    git(&fixture.clone, &["branch", "-q", "-m", "main-work", "main"]);
    git(&fixture.clone, &["config", "merge.log", "true"]);
    let repo = Repository::open(&fixture.clone).unwrap();
    let message = assert_message_as_git(
        &fixture.clone,
        &repo,
        &["pull", "-q", "--no-rebase", "--no-commit"],
        |repo| assert_eq!(pull_merge(repo), MergeOutcome::Merged),
    );
    assert!(message.contains("\n\n* 'feature' of "), "{message}");
    assert!(
        !message.lines().next().unwrap().contains(" into "),
        "{message}"
    );
}

/// An scp-like URL loses its user name, as git's `transport_anonymize_url` takes it off. The
/// "ssh" program runs `git-upload-pack` here.
#[cfg(unix)]
#[test]
fn a_pull_over_ssh_leaves_the_user_name_out_of_the_url_as_git_does() {
    use std::os::unix::fs::PermissionsExt;
    if !test_support::require_tool("git") {
        return;
    }
    let ssh = TempDir::new().unwrap();
    let program = ssh.path().join("fake-ssh");
    // The last argument is the command git wants run on the "server".
    std::fs::write(
        &program,
        "#!/bin/sh\nfor last; do :; done\nexec sh -c \"$last\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ssh_command = program.to_str().unwrap().to_string();
    let root = TempDir::new().unwrap();
    let up = root.path().join("up");
    std::fs::create_dir(&up).unwrap();
    git(&up, &["init", "-q", "-b", "main"]);
    configure(&up);
    commit_file(&up, "a", "a\n", "init");
    git(&up, &["checkout", "-q", "-b", "feature"]);
    commit_file(&up, "b", "b\n", "feat");
    git(&up, &["checkout", "-q", "main"]);
    let clone = root.path().join("clone");
    let url = format!("someone@localhost:{}", up.to_str().unwrap());
    let run = |dir: &Path, args: &[&str]| {
        let output = test_support::git_command(dir)
            .env("GIT_SSH_COMMAND", &ssh_command)
            .env("GIT_SSH_VARIANT", "simple")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    };
    run(root.path(), &["clone", "-q", &url, clone.to_str().unwrap()]);
    configure(&clone);
    git(
        &clone,
        &[
            "checkout",
            "-q",
            "-b",
            "develop",
            "--track",
            "origin/feature",
        ],
    );
    commit_file(&clone, "c", "c\n", "dev");
    git(&up, &["checkout", "-q", "feature"]);
    commit_file(&up, "b", "b\nb2\n", "feat 2");
    git(&up, &["checkout", "-q", "main"]);
    run(&clone, &["fetch", "-q"]);

    let (twin_dir, _twin) = common::twin(&clone);
    run(
        twin_dir.path(),
        &["pull", "-q", "--no-rebase", "--no-commit"],
    );
    let repo = Repository::open(&clone).unwrap();
    assert_eq!(pull_merge(&repo), MergeOutcome::Merged);
    let message = merge_msg(&clone);
    assert_eq!(message, merge_msg(twin_dir.path()));
    assert_eq!(
        message,
        format!(
            "Merge branch 'feature' of localhost:{} into develop\n",
            up.to_str().unwrap()
        )
    );
}

#[test]
fn merge_log_zero_lists_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.log", "0"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "feature"],
        |repo| assert_eq!(merge(repo, "feature"), MergeOutcome::Merged),
    );
    assert_eq!(message, "Merge branch 'feature' into develop\n");
}

#[test]
fn a_merge_log_count_of_exactly_the_commits_lists_them_all_without_a_count() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.log", "2"]);
    let message = assert_message_as_git(
        dir.path(),
        &repo,
        &["merge", "--no-commit", "feature"],
        |repo| assert_eq!(merge(repo, "feature"), MergeOutcome::Merged),
    );
    assert_eq!(
        message,
        "Merge branch 'feature' into develop\n\n* feature:\n  feat 2\n  feat\n"
    );
}

/// Commits of the same second come in the order git's walk finds them: first parents first.
/// The dates are fixed, so the commit ids (which a wrong tie-break would order by) are too.
#[test]
fn merge_log_orders_commits_of_the_same_second_as_git_s_walk() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let path = dir.path();
    let commit = |name: &str| {
        std::fs::write(path.join(name), name).unwrap();
        git(path, &["add", name]);
        let output = test_support::git_command(path)
            .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
            .args(["commit", "-q", "-m", name])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    git(path, &["checkout", "-q", "-b", "topic", "main"]);
    for name in ["t1", "t2", "t3"] {
        commit(name);
    }
    git(path, &["checkout", "-q", "-b", "wide", "main"]);
    for name in ["w1", "w2", "w3"] {
        commit(name);
    }
    let output = test_support::git_command(path)
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .args(["merge", "-q", "--no-ff", "-m", "Merge topic", "topic"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    git(path, &["checkout", "-q", "develop"]);
    git(path, &["config", "merge.log", "true"]);
    let message = assert_message_as_git(path, &repo, &["merge", "--no-commit", "wide"], |repo| {
        assert_eq!(merge(repo, "wide"), MergeOutcome::Merged)
    });
    assert_eq!(
        message,
        "Merge branch 'wide' into develop\n\n* wide:\n  w3\n  t3\n  w2\n  t2\n  w1\n  t1\n"
    );
}

/// Only fetch refspecs say where a remote-tracking branch comes from: another remote's push
/// refspec onto the same ref is not one.
#[test]
fn a_pull_ignores_push_refspecs_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = pull_fixture(|up| up.to_str().unwrap().to_string(), "develop");
    let clone = &fixture.clone;
    let other = format!("{}/elsewhere", fixture._root.path().to_str().unwrap());
    git(clone, &["remote", "add", "aaa", &other]);
    git(
        clone,
        &[
            "config",
            "remote.aaa.push",
            "refs/heads/other:refs/remotes/origin/feature",
        ],
    );
    let repo = Repository::open(clone).unwrap();
    let message = assert_message_as_git(
        clone,
        &repo,
        &["pull", "-q", "--no-rebase", "--no-commit"],
        |repo| assert_eq!(pull_merge(repo), MergeOutcome::Merged),
    );
    assert!(
        message.starts_with("Merge branch 'feature' of "),
        "{message}"
    );
}
