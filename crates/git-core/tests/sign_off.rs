//! Sign off (#1299): `append_signoff` adds the committer's `Signed-off-by` trailer where
//! `git commit -s` puts it, and not again when the trailer block already ends with it. Each
//! case is also compared with the message `git commit -s --cleanup=verbatim` writes.

mod common;

use common::init_repo;
use git_core::commit::{append_signoff, CommitError};

const SOB: &str = "Signed-off-by: Test User <test@example.com>";

/// The message `git commit -s` makes of `message` in `repo`, trailing newlines dropped.
fn git_signoff(repo: &git2::Repository, message: &str) -> Option<String> {
    if !test_support::require_tool("git") {
        return None;
    }
    let dir = repo.workdir().unwrap();
    let commit = test_support::git_command(dir)
        .args([
            "commit",
            "--allow-empty",
            "--no-verify",
            "--cleanup=verbatim",
            "-s",
            "-m",
            message,
        ])
        .output()
        .unwrap();
    assert!(
        commit.status.success(),
        "{}",
        String::from_utf8_lossy(&commit.stderr)
    );
    let object = test_support::git_command(dir)
        .args(["cat-file", "commit", "HEAD"])
        .output()
        .unwrap();
    let text = String::from_utf8(object.stdout).unwrap();
    let (_, body) = text.split_once("\n\n").unwrap();
    Some(body.trim_end_matches('\n').to_string())
}

/// Asserts that `message` signed off is `expected` (up to trailing newlines), and that
/// `git commit -s` agrees.
fn assert_signed_off(message: &str, expected: &str) {
    let (_dir, repo) = init_repo();
    let ours = append_signoff(&repo, message).unwrap();
    assert_eq!(ours.trim_end_matches('\n'), expected);
    if let Some(git) = git_signoff(&repo, message) {
        assert_eq!(
            ours.trim_end_matches('\n'),
            git,
            "differs from git commit -s"
        );
    }
}

#[test]
fn a_subject_alone_gets_a_trailer_block_of_its_own() {
    assert_signed_off("Fix the thing", &format!("Fix the thing\n\n{SOB}"));
}

#[test]
fn a_message_with_a_body_gets_a_new_paragraph() {
    assert_signed_off(
        "Fix the thing\n\nIt was broken.\n",
        &format!("Fix the thing\n\nIt was broken.\n\n{SOB}"),
    );
}

#[test]
fn the_sign_off_joins_an_existing_trailer_block_after_its_co_authors() {
    assert_signed_off(
        "Fix\n\nBody.\n\nCo-authored-by: Ada <ada@example.org>\n",
        &format!("Fix\n\nBody.\n\nCo-authored-by: Ada <ada@example.org>\n{SOB}"),
    );
}

#[test]
fn the_same_sign_off_as_the_last_trailer_is_not_added_again() {
    assert_signed_off(&format!("Fix\n\n{SOB}\n"), &format!("Fix\n\n{SOB}"));
}

#[test]
fn the_same_sign_off_earlier_in_the_block_is_added_again_at_the_end() {
    assert_signed_off(
        &format!("Fix\n\n{SOB}\nCo-authored-by: Ada <ada@example.org>\n"),
        &format!("Fix\n\n{SOB}\nCo-authored-by: Ada <ada@example.org>\n{SOB}"),
    );
}

#[test]
fn another_persons_sign_off_last_gets_this_one_after_it() {
    assert_signed_off(
        "Fix\n\nSigned-off-by: Ada <ada@example.org>\n",
        &format!("Fix\n\nSigned-off-by: Ada <ada@example.org>\n{SOB}"),
    );
}

/// git's trailer block: all trailers, or at least one git-generated trailer (a sign-off) and at
/// least a quarter trailers (`git interpret-trailers`).
#[test]
fn a_last_paragraph_with_a_sign_off_and_a_quarter_trailers_is_the_trailer_block() {
    assert_signed_off(
        "Fix\n\nSigned-off-by: Ada <ada@example.org>\nsome note\nmore\nyet more\n",
        &format!("Fix\n\nSigned-off-by: Ada <ada@example.org>\nsome note\nmore\nyet more\n{SOB}"),
    );
}

#[test]
fn a_last_paragraph_under_a_quarter_trailers_is_body_text() {
    assert_signed_off(
        "Fix\n\nSigned-off-by: Ada <ada@example.org>\nsome note\nmore\nyet more\nand more\n",
        &format!(
            "Fix\n\nSigned-off-by: Ada <ada@example.org>\nsome note\nmore\nyet more\nand more\n\n{SOB}"
        ),
    );
}

#[test]
fn a_paragraph_of_trailers_without_a_sign_off_and_text_is_body_text() {
    assert_signed_off(
        "Fix\n\nCo-authored-by: Ada <ada@example.org>\nsome note\n",
        &format!("Fix\n\nCo-authored-by: Ada <ada@example.org>\nsome note\n\n{SOB}"),
    );
}

#[test]
fn a_continuation_line_belongs_to_its_trailer() {
    assert_signed_off(
        "Fix\n\nReviewed-by: Ada\n  <ada@example.org>\n",
        &format!("Fix\n\nReviewed-by: Ada\n  <ada@example.org>\n{SOB}"),
    );
}

/// A continuation line counts neither as a trailer nor as other text towards the quarter:
/// two trailers and six other lines are a trailer block, with a continuation line or without.
#[test]
fn a_continuation_line_counts_neither_way() {
    let message = "Fix\n\nSigned-off-by: A <a@example.org>\n  continued\nSigned-off-by: B <b@example.org>\nn1\nn2\nn3\nn4\nn5\nn6\n";
    assert_signed_off(message, &format!("{}\n{SOB}", message.trim_end()));
    // One trailer, its continuation and five other lines: under a quarter.
    let message = "Fix\n\nSigned-off-by: A <a@example.org>\n  continued\nn1\nn2\nn3\nn4\nn5\n";
    assert_signed_off(message, &format!("{}\n\n{SOB}", message.trim_end()));
}

#[test]
fn a_blank_message_is_refused() {
    let (_dir, repo) = init_repo();
    assert!(matches!(
        append_signoff(&repo, "  \n"),
        Err(CommitError::EmptyMessage)
    ));
}

#[test]
fn without_an_identity_it_is_refused_as_a_commit_is() {
    let (_dir, repo) = init_repo();
    let mut config = repo.config().unwrap();
    config.remove("user.name").unwrap();
    config.remove("user.email").unwrap();
    assert!(matches!(
        append_signoff(&repo, "Fix"),
        Err(CommitError::MissingIdentity)
    ));
}
