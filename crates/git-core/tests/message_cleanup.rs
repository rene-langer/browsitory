//! Commit and annotated tag messages are cleaned up as git cleans them (#1328): a commit as
//! `git commit -m` does (`commit.cleanup`, default `whitespace`; `commit.verbose` cuts at the
//! scissors line), an annotated tag as `git tag -a -m` (`strip`). Each case is compared with the
//! object git writes in the same repository.

mod common;

use common::{commit_all, init_repo, write_file};
use git_core::commit::CommitError;
use git_core::hooks::HookOptions;

fn repo_with(settings: &[(&str, &str)]) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base");
    let mut config = repo.config().unwrap();
    for (key, value) in settings {
        config.set_str(key, value).unwrap();
    }
    (dir, repo)
}

/// The message of `object` (`commit` or `tag`) as git stores it: what follows the header.
fn stored_message(dir: &std::path::Path, kind: &str, rev: &str) -> String {
    let output = test_support::git(dir, &["cat-file", kind, rev]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    text.split_once("\n\n")
        .map(|(_, message)| message.to_string())
        .unwrap_or_default()
}

/// Commits `message` with Browsitory, then with `git commit -m`; both stored messages, ours
/// `Err` when refused, git's `None` when it refused.
fn both_commits(
    settings: &[(&str, &str)],
    message: &str,
) -> (Result<String, CommitError>, Option<String>) {
    let (dir, mut repo) = repo_with(settings);
    let ours = git_core::commit::commit_with_options(
        &mut repo,
        message,
        common::allow_empty(),
        HookOptions::default(),
    )
    .map(|id| stored_message(dir.path(), "commit", &id));
    let output = test_support::git(
        dir.path(),
        &["commit", "--allow-empty", "-q", "-m", message],
    );
    let theirs = output
        .status
        .success()
        .then(|| stored_message(dir.path(), "commit", "HEAD"));
    (ours, theirs)
}

fn assert_commit(settings: &[(&str, &str)], message: &str, expected: &str) {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, git) = both_commits(settings, message);
    assert_eq!(ours.unwrap(), expected);
    assert_eq!(git.as_deref(), Some(expected), "git commit -m");
}

fn assert_commit_refused(settings: &[(&str, &str)], message: &str) {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, git) = both_commits(settings, message);
    assert!(matches!(ours, Err(CommitError::EmptyMessage)), "{ours:?}");
    assert_eq!(git, None, "git commit -m");
}

const MESSY: &str = "\n\nsubject   \n\n\n\nbody\t\n# note\n\n";
const CUT: &str = "subj\n# ------------------------ >8 ------------------------\nafter\n";

#[test]
fn a_commit_message_loses_extra_whitespace_by_default() {
    assert_commit(&[], MESSY, "subject\n\nbody\n# note\n");
}

#[test]
fn whitespace_mode_is_the_default_one() {
    assert_commit(
        &[("commit.cleanup", "whitespace")],
        MESSY,
        "subject\n\nbody\n# note\n",
    );
    assert_commit(
        &[("commit.cleanup", "default")],
        MESSY,
        "subject\n\nbody\n# note\n",
    );
}

#[test]
fn verbatim_keeps_the_message_as_typed() {
    assert_commit(&[("commit.cleanup", "verbatim")], MESSY, MESSY);
    // `git commit -m` completes the last line, also verbatim.
    assert_commit(&[("commit.cleanup", "verbatim")], "   ", "   \n");
}

#[test]
fn strip_also_drops_comment_lines() {
    assert_commit(
        &[("commit.cleanup", "strip")],
        "subj  \n# note\nbody",
        "subj\nbody\n",
    );
}

#[test]
fn strip_drops_the_lines_of_the_configured_comment_prefix() {
    assert_commit(
        &[("commit.cleanup", "strip"), ("core.commentChar", ";")],
        "s\n; c\n# k",
        "s\n# k\n",
    );
    assert_commit(
        &[("commit.cleanup", "strip"), ("core.commentString", "//")],
        "s\n// c\n/ d\n#e",
        "s\n/ d\n#e\n",
    );
}

/// With `auto`, git picks a comment character no line starts with.
#[test]
fn strip_with_an_automatic_comment_character_drops_nothing() {
    assert_commit(
        &[("commit.cleanup", "strip"), ("core.commentChar", "auto")],
        "s\n# c\n; d",
        "s\n# c\n; d\n",
    );
}

/// Without the editor, `scissors` is `whitespace`.
#[test]
fn scissors_keeps_the_cut_line_of_a_message_not_edited() {
    assert_commit(&[("commit.cleanup", "scissors")], CUT, CUT);
}

#[test]
fn commit_verbose_cuts_the_message_at_the_scissors_line() {
    assert_commit(&[("commit.verbose", "true")], CUT, "subj\n");
    assert_commit(&[("commit.verbose", "2")], CUT, "subj\n");
    assert_commit(&[("commit.verbose", "false")], CUT, CUT);
    assert_commit(&[("commit.verbose", "0")], CUT, CUT);
    assert_commit(&[("commit.verbose", "-1")], CUT, CUT);
    assert_commit(
        &[("commit.verbose", "true"), ("commit.cleanup", "verbatim")],
        CUT,
        "subj\n",
    );
    assert_commit(
        &[("commit.verbose", "true"), ("core.commentString", "//")],
        "subj\n# ------------------------ >8 ------------------------\nx\n// ------------------------ >8 ------------------------\ny",
        "subj\n# ------------------------ >8 ------------------------\nx\n",
    );
}

#[test]
fn a_message_left_empty_by_the_cleanup_is_refused() {
    assert_commit_refused(&[("commit.cleanup", "strip")], "# only");
    assert_commit_refused(&[], "   \n\n");
    assert_commit_refused(&[("commit.verbose", "true")], &CUT[5..]);
    // git counts a message of sign-offs alone as empty.
    assert_commit_refused(&[], "Signed-off-by: A <a@x>");
}

#[test]
fn whitespace_mode_keeps_a_message_of_comment_lines() {
    assert_commit(&[], "# only", "# only\n");
}

#[test]
fn an_amend_and_a_reword_clean_their_message_too() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(&[("commit.cleanup", "strip")]);
    let amended =
        git_core::commit::amend_head(&repo, "amended  \n# c\n\n\n", None, HookOptions::default())
            .unwrap();
    assert_eq!(stored_message(dir.path(), "commit", &amended), "amended\n");
    let reworded =
        git_core::commit::reword_head(&repo, "\nreworded\n# c", HookOptions::default()).unwrap();
    assert_eq!(
        stored_message(dir.path(), "commit", &reworded),
        "reworded\n"
    );
    common::git_ok(
        dir.path(),
        &["commit", "--amend", "-q", "-m", "\nreworded\n# c"],
    );
    assert_eq!(stored_message(dir.path(), "commit", "HEAD"), "reworded\n");
}

/// The message hooks see the message with its whitespace cleaned (not its comments), and what
/// they add is cleaned after them, as in `git commit -m`.
#[cfg(unix)]
#[test]
fn the_hooks_see_the_whitespace_cleaned_message_and_their_additions_are_cleaned() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo_with(&[("commit.cleanup", "strip")]);
    let hooks = repo.path().join("hooks");
    let seen = dir.path().join("seen");
    common::install_hook(
        &hooks,
        "commit-msg",
        &format!(
            "cat \"$1\" >> '{}'\nprintf '\\n\\n# hook\\nadded   \\n\\n' >> \"$1\"",
            seen.display()
        ),
    );
    let message = "\n\nsubj  \n# c\n";
    let ours = git_core::commit::commit_with_options(
        &mut repo,
        message,
        common::allow_empty(),
        HookOptions::default(),
    )
    .unwrap();
    assert_eq!(
        stored_message(dir.path(), "commit", &ours),
        "subj\n\nadded\n"
    );
    let ours_seen = std::fs::read_to_string(&seen).unwrap();
    assert_eq!(ours_seen, "subj\n# c\n");
    std::fs::remove_file(&seen).unwrap();
    common::git_ok(
        dir.path(),
        &["commit", "--allow-empty", "-q", "-m", message],
    );
    assert_eq!(
        stored_message(dir.path(), "commit", "HEAD"),
        "subj\n\nadded\n"
    );
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), ours_seen);
}

/// Tags `HEAD` with Browsitory and with `git tag -a -m`; both stored messages.
fn both_tags(settings: &[(&str, &str)], message: &str) -> (String, String) {
    let (dir, repo) = repo_with(settings);
    git_core::remote::create_tag(&repo, "ours", Some(message), None).unwrap();
    common::git_ok(dir.path(), &["tag", "-a", "theirs", "-m", message]);
    (
        stored_message(dir.path(), "tag", "ours"),
        stored_message(dir.path(), "tag", "theirs"),
    )
}

fn assert_tag(settings: &[(&str, &str)], message: &str, expected: &str) {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, git) = both_tags(settings, message);
    assert_eq!(ours, expected);
    assert_eq!(git, expected, "git tag -a -m");
}

#[test]
fn an_annotated_tag_message_is_stripped_whatever_commit_cleanup_says() {
    let message = "rel  \n# c\n\n\nmore";
    assert_tag(&[], message, "rel\n\nmore\n");
    assert_tag(&[("commit.cleanup", "verbatim")], message, "rel\n\nmore\n");
    assert_tag(&[("commit.verbose", "true")], CUT, "subj\nafter\n");
}

#[test]
fn an_annotated_tag_drops_the_lines_of_the_comment_prefix() {
    assert_tag(&[("core.commentString", "//")], "a\n// c\n# d", "a\n# d\n");
    // Only a message edited in the editor picks a character for `auto`.
    assert_tag(&[("core.commentChar", "auto")], "a\n# c", "a\n");
}

#[test]
fn an_annotated_tag_with_nothing_left_has_an_empty_message() {
    assert_tag(&[], "# only", "");
}

/// With `commit.cleanup=strip`, a co-author joins the trailer block before the comment lines
/// that end the message, as `git commit --trailer` puts it; in the default mode it goes after
/// them (they stay message text).
#[test]
fn trailers_go_before_the_comment_lines_strip_drops() {
    if !test_support::require_tool("git") {
        return;
    }
    let trailer = git_core::commit::Trailer {
        key: "Co-authored-by".to_string(),
        value: "Ada <ada@x.org>".to_string(),
    };
    let message = "Add a\n\nKey: v\n# note\n";
    let (dir, repo) = repo_with(&[("commit.cleanup", "strip")]);
    let ours =
        git_core::commit::append_trailers_for(&repo, message, std::slice::from_ref(&trailer))
            .unwrap();
    assert_eq!(
        ours,
        "Add a\n\nKey: v\nCo-authored-by: Ada <ada@x.org>\n# note\n"
    );
    common::git_ok(
        dir.path(),
        &[
            "commit",
            "--allow-empty",
            "-q",
            "--trailer=Co-authored-by: Ada <ada@x.org>",
            "-m",
            message,
        ],
    );
    assert_eq!(
        stored_message(dir.path(), "commit", "HEAD"),
        "Add a\n\nKey: v\nCo-authored-by: Ada <ada@x.org>\n"
    );

    // With `commit.verbose`, before the scissors line, whatever the mode.
    let (_dir, repo) = repo_with(&[("commit.verbose", "true")]);
    let cut = "Add a\n\nKey: v\n# ------------------------ >8 ------------------------\ncut\n";
    assert_eq!(
        git_core::commit::append_trailers_for(&repo, cut, std::slice::from_ref(&trailer)).unwrap(),
        "Add a\n\nKey: v\nCo-authored-by: Ada <ada@x.org>\n\
         # ------------------------ >8 ------------------------\ncut\n"
    );

    let (_dir, repo) = repo_with(&[]);
    assert_eq!(
        git_core::commit::append_trailers_for(&repo, message, &[trailer]).unwrap(),
        "Add a\n\nKey: v\n# note\n\nCo-authored-by: Ada <ada@x.org>\n"
    );
}
