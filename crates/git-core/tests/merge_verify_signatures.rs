//! `merge.verifySignatures` (#1440): a merge, and a pull that merges or fast-forwards, refuses
//! a tip commit without a good, trusted signature before it changes anything, with git's
//! message, as `git merge` does (also for a fast-forward, a squash and into a branch without
//! commits; not when there is nothing to merge). `branch.<name>.mergeOptions` may turn it on or
//! off. Signatures are verified as Browsitory verifies them elsewhere (`signing::verify_commit`).
//! Each test runs the same merge or pull on a twin with the git CLI where git has it.

mod common;

use std::path::Path;

use git_core::merge::{merge_defaults, merge_preview, start_merge, MergeOptions, MergeOutcome};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    String::from_utf8(output.stdout).unwrap()
}

/// What git said when it refused: its `fatal:` line without the prefix.
fn refusal(output: &std::process::Output) -> String {
    assert!(!output.status.success(), "git did not refuse: {output:?}");
    String::from_utf8(output.stderr.clone())
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("fatal: "))
        .unwrap_or_else(|| panic!("no fatal line: {output:?}"))
        .to_string()
}

/// `main` with `f`, and `side` one unsigned commit ahead (`g`); `merge.verifySignatures` on.
fn repo() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    git(dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(dir.path(), "f", "one\n");
    git(dir.path(), &["add", "f"]);
    git(dir.path(), &["commit", "-q", "-m", "one"]);
    git(dir.path(), &["checkout", "-q", "-b", "side"]);
    common::write_file(dir.path(), "g", "side\n");
    git(dir.path(), &["add", "g"]);
    git(dir.path(), &["commit", "-q", "-m", "side"]);
    git(dir.path(), &["checkout", "-q", "main"]);
    git(dir.path(), &["config", "merge.verifySignatures", "true"]);
    (dir, repo)
}

fn head(dir: &Path) -> String {
    stdout(dir, &["rev-parse", "HEAD"])
}

fn side_short(dir: &Path) -> String {
    stdout(dir, &["rev-parse", "--short", "side"])
        .trim()
        .to_string()
}

#[test]
fn a_fast_forward_to_an_unsigned_commit_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());
    let before = head(dir.path());

    let error = start_merge(&repo, "side", merge_defaults(&repo)).unwrap_err();
    let theirs = refusal(&test_support::git(
        twin_dir.path(),
        &["merge", "--no-edit", "side"],
    ));

    assert_eq!(
        theirs,
        format!(
            "Commit {} does not have a GPG signature.",
            side_short(dir.path())
        ),
        "git"
    );
    assert_eq!(error.to_string(), theirs);
    assert_eq!(head(dir.path()), before);
    assert!(!dir.path().join("g").exists());
    assert_eq!(
        dir.path().join(".git/ORIG_HEAD").exists(),
        twin_dir.path().join(".git/ORIG_HEAD").exists()
    );
}

#[test]
fn a_merge_of_an_unsigned_commit_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    common::write_file(dir.path(), "f", "two\n");
    git(dir.path(), &["commit", "-q", "-am", "two"]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let before = head(dir.path());

    let error = start_merge(&repo, "side", merge_defaults(&repo)).unwrap_err();
    let theirs = refusal(&test_support::git(
        twin_dir.path(),
        &["merge", "--no-edit", "side"],
    ));

    assert_eq!(error.to_string(), theirs);
    assert_eq!(head(dir.path()), before);
    assert!(!dir.path().join(".git/MERGE_HEAD").exists());
}

#[test]
fn a_squash_merge_of_an_unsigned_commit_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    let (twin_dir, _twin) = common::twin(dir.path());

    let options = MergeOptions {
        squash: true,
        ..merge_defaults(&repo)
    };
    let error = start_merge(&repo, "side", options).unwrap_err();
    let theirs = refusal(&test_support::git(
        twin_dir.path(),
        &["merge", "--squash", "side"],
    ));

    assert_eq!(error.to_string(), theirs);
    assert!(!dir.path().join(".git/SQUASH_MSG").exists());
}

#[test]
fn a_merge_into_a_branch_without_commits_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["checkout", "-q", "--orphan", "empty"]);
    git(dir.path(), &["rm", "-rfq", "."]);
    let (twin_dir, _twin) = common::twin(dir.path());

    let error = start_merge(&repo, "side", merge_defaults(&repo)).unwrap_err();
    let theirs = refusal(&test_support::git(twin_dir.path(), &["merge", "side"]));

    assert_eq!(error.to_string(), theirs);
    assert!(repo.head().is_err());
}

/// Nothing to merge: nothing is checked.
#[test]
fn an_up_to_date_merge_checks_nothing_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "merge.verifySignatures", "false"]);
    git(dir.path(), &["merge", "-q", "side"]);
    git(dir.path(), &["config", "merge.verifySignatures", "true"]);
    let (twin_dir, _twin) = common::twin(dir.path());

    let outcome = start_merge(&repo, "side", merge_defaults(&repo)).unwrap();
    let theirs = test_support::git(twin_dir.path(), &["merge", "--no-edit", "side"]);

    assert!(theirs.status.success(), "git: {theirs:?}");
    assert_eq!(outcome, MergeOutcome::UpToDate);
}

/// `branch.<name>.mergeOptions` turns it on, and its last `--[no-]verify-signatures` wins over
/// `merge.verifySignatures`.
#[test]
fn branch_merge_options_turn_it_on_and_off_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();
    git(dir.path(), &["config", "--unset", "merge.verifySignatures"]);
    git(
        dir.path(),
        &["config", "branch.main.mergeOptions", "--verify-signatures"],
    );
    let (twin_dir, _twin) = common::twin(dir.path());

    let refused = start_merge(&repo, "side", merge_defaults(&repo)).unwrap_err();
    let theirs = refusal(&test_support::git(
        twin_dir.path(),
        &["merge", "--no-edit", "side"],
    ));
    assert_eq!(refused.to_string(), theirs);

    git(dir.path(), &["config", "merge.verifySignatures", "true"]);
    git(
        dir.path(),
        &[
            "config",
            "branch.main.mergeOptions",
            "--verify-signatures --no-verify-signatures",
        ],
    );
    let outcome = start_merge(&repo, "side", merge_defaults(&repo)).unwrap();
    assert_eq!(outcome, MergeOutcome::FastForwarded);
}

/// The merge dialog says why before the merge starts.
#[test]
fn the_merge_preview_says_why_the_merge_would_be_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo();

    let preview = merge_preview(&repo, "side", std::time::Duration::from_secs(10)).unwrap();

    assert_eq!(
        preview.refusal,
        Some(format!(
            "Commit {} does not have a GPG signature.",
            side_short(dir.path())
        ))
    );
}

/// An upstream `up` with `f` on `main`, and its clone `ours` that fetched one unsigned commit
/// more (`g`); `merge.verifySignatures` on in `ours`.
fn pulled() -> (tempfile::TempDir, tempfile::TempDir, git2::Repository) {
    let (up_dir, _up) = common::init_repo();
    git(up_dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(up_dir.path(), "f", "one\n");
    git(up_dir.path(), &["add", "f"]);
    git(up_dir.path(), &["commit", "-q", "-m", "one"]);
    let ours_dir = tempfile::TempDir::new().unwrap();
    let ours_path = ours_dir.path().join("ours");
    git(
        up_dir.path(),
        &["clone", "-q", ".", ours_path.to_str().unwrap()],
    );
    common::write_file(up_dir.path(), "g", "up\n");
    git(up_dir.path(), &["add", "g"]);
    git(up_dir.path(), &["commit", "-q", "-m", "up"]);
    git(&ours_path, &["config", "user.name", "Test User"]);
    git(&ours_path, &["config", "user.email", "test@example.com"]);
    git(&ours_path, &["config", "merge.verifySignatures", "true"]);
    git(&ours_path, &["fetch", "-q", "origin"]);
    let repo = git2::Repository::open(&ours_path).unwrap();
    (up_dir, ours_dir, repo)
}

fn pull_refused_as_git(rebase: &str) {
    let (_up, ours_dir, repo) = pulled();
    let ours = ours_dir.path().join("ours");
    git(&ours, &["config", "pull.rebase", rebase]);
    let (twin_dir, _twin) = common::twin(&ours);
    let before = head(&ours);

    let error = git_core::remote::pull_after_fetch(&repo, "origin", "main").unwrap_err();
    let theirs = refusal(&test_support::git(twin_dir.path(), &["pull"]));

    let up_short = stdout(&ours, &["rev-parse", "--short", "origin/main"]);
    assert_eq!(
        theirs,
        format!("Commit {} does not have a GPG signature.", up_short.trim()),
        "git"
    );
    assert_eq!(error.to_string(), theirs);
    assert_eq!(head(&ours), before);
}

/// A pull that fast-forwards merges `--ff-only`, also when it would rebase.
#[test]
fn a_pull_that_fast_forwards_to_an_unsigned_commit_is_refused_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    pull_refused_as_git("false");
    pull_refused_as_git("true");
}

/// git's pull into a branch without commits doesn't merge, so it checks nothing.
#[test]
fn a_pull_into_a_branch_without_commits_checks_nothing_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_up, ours_dir, repo) = pulled();
    let ours = ours_dir.path().join("ours");
    git(&ours, &["checkout", "-q", "--orphan", "fresh"]);
    git(&ours, &["rm", "-rfq", "."]);
    git(&ours, &["config", "branch.fresh.remote", "origin"]);
    git(&ours, &["config", "branch.fresh.merge", "refs/heads/main"]);
    let (twin_dir, _twin) = common::twin(&ours);

    let outcome = git_core::remote::pull_after_fetch(&repo, "origin", "main");
    let theirs = test_support::git(twin_dir.path(), &["pull"]);

    assert!(theirs.status.success(), "git: {theirs:?}");
    assert!(outcome.is_ok(), "{outcome:?}");
}

/// SSH-signed `side` tip: `key` signs it; `allowed` names the keys the user trusts.
struct Signed {
    dir: tempfile::TempDir,
    keys: tempfile::TempDir,
    repo: git2::Repository,
}

fn signed(allowed: Option<&str>) -> Option<Signed> {
    if !test_support::require_tool("git") || !test_support::require_tool("ssh-keygen") {
        return None;
    }
    let keys = tempfile::TempDir::new().unwrap();
    let key = common::ssh_key_fixture(keys.path());
    let (dir, repo) = common::init_repo();
    git(dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(dir.path(), "f", "one\n");
    git(dir.path(), &["add", "f"]);
    git(dir.path(), &["commit", "-q", "-m", "one"]);
    git(dir.path(), &["checkout", "-q", "-b", "side"]);
    common::write_file(dir.path(), "g", "side\n");
    git(dir.path(), &["add", "g"]);
    git(
        dir.path(),
        &[
            "-c",
            "gpg.format=ssh",
            "-c",
            &format!("user.signingKey={}", key.private.to_str().unwrap()),
            "commit",
            "-q",
            "-S",
            "-m",
            "side",
        ],
    );
    git(dir.path(), &["checkout", "-q", "main"]);
    git(dir.path(), &["config", "merge.verifySignatures", "true"]);
    let user = common::user_config(&repo);
    if let Some(allowed) = allowed {
        let file = keys.path().join("trusted_signers");
        std::fs::write(&file, allowed.replace("{key}", &key.public_line)).unwrap();
        let mut user = user;
        user.set_str("gpg.ssh.allowedSignersFile", file.to_str().unwrap())
            .unwrap();
    }
    Some(Signed { dir, keys, repo })
}

/// The twin's `git merge` with the same user config as the app's.
fn twin_merge(signed: &Signed, target: &str) -> (tempfile::TempDir, std::process::Output) {
    let (twin_dir, _twin) = common::twin(signed.dir.path());
    let output = test_support::git_command(twin_dir.path())
        .env(
            "GIT_CONFIG_GLOBAL",
            twin_dir.path().join(".git/user.gitconfig"),
        )
        .args(["merge", "--no-edit", target])
        .output()
        .unwrap();
    let _ = &signed.keys;
    (twin_dir, output)
}

#[test]
fn a_commit_signed_by_an_allowed_signer_is_merged_as_git_does() {
    let Some(signed) = signed(Some("test@example.com {key}\n")) else {
        return;
    };

    let outcome = start_merge(&signed.repo, "side", merge_defaults(&signed.repo)).unwrap();
    let (_twin_dir, theirs) = twin_merge(&signed, "side");

    assert!(theirs.status.success(), "git: {theirs:?}");
    assert_eq!(outcome, MergeOutcome::FastForwarded);
}

/// Without `gpg.ssh.allowedSignersFile` git can't check an SSH signature: it is as good as none.
#[test]
fn an_ssh_signature_without_allowed_signers_is_refused_as_git_does() {
    let Some(signed) = signed(None) else {
        return;
    };

    let error = start_merge(&signed.repo, "side", merge_defaults(&signed.repo)).unwrap_err();
    let (_twin_dir, theirs) = twin_merge(&signed, "side");

    let theirs = refusal(&theirs);
    assert_eq!(
        theirs,
        format!(
            "Commit {} does not have a GPG signature.",
            side_short(signed.dir.path())
        ),
        "git"
    );
    assert_eq!(error.to_string(), theirs);
}

/// git prints its unknown signer with the C library's `printf("%s", NULL)`: glibc's `(null)`,
/// the Windows CRT's `(NULL)`.
fn null_signer(message: &str) -> String {
    message.replace("(NULL)", "(null)")
}

/// A key the allowed signers don't list: git says the signature is untrusted, "allegedly by
/// (null)"; the app leaves out the signer it doesn't know.
#[test]
fn a_commit_signed_by_an_unlisted_key_is_refused_as_untrusted() {
    let Some(signed) = signed(Some(
        "someone@example.com ssh-ed25519 \
         AAAAC3NzaC1lZDI1NTE5AAAAIGq2pQ0lYkTzUuWQnqf8NYvU0bS7u9a8m2g5Yb2G8b9h\n",
    )) else {
        return;
    };

    let error = start_merge(&signed.repo, "side", merge_defaults(&signed.repo)).unwrap_err();
    let (_twin_dir, theirs) = twin_merge(&signed, "side");

    let short = side_short(signed.dir.path());
    assert_eq!(
        null_signer(&refusal(&theirs)),
        format!("Commit {short} has an untrusted GPG signature, allegedly by (null)."),
        "git"
    );
    assert_eq!(
        error.to_string(),
        format!("Commit {short} has an untrusted GPG signature.")
    );
}

/// A signature that doesn't match the commit: git says it is bad, "allegedly by (null)"; the app
/// names the allowed signer whose key made it.
#[test]
fn a_commit_with_a_bad_signature_is_refused_as_bad() {
    let Some(signed) = signed(Some("test@example.com {key}\n")) else {
        return;
    };
    let side = signed.repo.revparse_single("side").unwrap().id();
    let (signature, data) = signed.repo.extract_signature(&side, None).unwrap();
    let tampered = std::str::from_utf8(&data).unwrap().replace("side", "s1de");
    let forged = signed
        .repo
        .commit_signed(&tampered, std::str::from_utf8(&signature).unwrap(), None)
        .unwrap();
    signed
        .repo
        .reference("refs/heads/forged", forged, true, "test")
        .unwrap();

    let error = start_merge(&signed.repo, "forged", merge_defaults(&signed.repo)).unwrap_err();
    let (_twin_dir, theirs) = twin_merge(&signed, "forged");

    let short = stdout(signed.dir.path(), &["rev-parse", "--short", "forged"]);
    let short = short.trim();
    assert_eq!(
        null_signer(&refusal(&theirs)),
        format!("Commit {short} has a bad GPG signature allegedly by (null)."),
        "git"
    );
    assert_eq!(
        error.to_string(),
        format!("Commit {short} has a bad GPG signature allegedly by test@example.com.")
    );
}
