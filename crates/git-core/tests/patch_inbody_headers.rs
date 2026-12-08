//! In-body `From:`, `Subject:` and `Date:` lines at the start of a mail's message (#1362), which
//! `git format-patch --from` and `git send-email` write when the sender isn't the author: Apply
//! as commits takes the author, subject and date from them, as `git am` does, and leaves them
//! out of the message. Each case is compared with `git am` applying the same file.

mod common;

use std::path::Path;

use common::{commit_all, git_ok, init_repo, write_file};
use git_core::patch::{apply_patch_as, preview_patch, PatchApply};

/// A base commit; then `x` added by "Real Author" with `message`, committed by git. Returns the
/// repository with that commit undone, and the commit's mail as `format-patch` writes it with
/// `args`.
fn mail_of_change(message: &str, args: &[&str]) -> (tempfile::TempDir, git2::Repository, String) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "x", "x\n");
    git_ok(dir.path(), &["add", "x"]);
    let output = test_support::git_command(dir.path())
        .env("GIT_AUTHOR_NAME", "Real Author")
        .env("GIT_AUTHOR_EMAIL", "real@example.com")
        .env("GIT_AUTHOR_DATE", "1112911993 +0200")
        .args(["commit", "-q", "-m", message])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut all = vec!["format-patch", "--stdout", "-1"];
    all.extend_from_slice(args);
    let output = test_support::git(dir.path(), &all);
    assert!(output.status.success(), "{output:?}");
    let mail = String::from_utf8(output.stdout).unwrap();
    git_ok(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    (dir, repo, mail)
}

/// Author, raw author date and message of HEAD, as git prints them.
fn head_commit(dir: &Path) -> String {
    let output = test_support::git(
        dir,
        &["log", "-1", "--format=%an <%ae>|%ad|%B", "--date=raw"],
    );
    String::from_utf8(output.stdout).unwrap()
}

/// The commit Apply as commits makes of `mail` in `repo`, and the one `git am` makes in a copy.
fn both(dir: &Path, repo: &git2::Repository, mail: &str) -> (String, String) {
    let (twin_dir, _twin) = common::twin(dir);
    let file = twin_dir.path().join(".git").join("change.patch");
    std::fs::write(&file, mail).unwrap();
    git_ok(twin_dir.path(), &["am", "-q", file.to_str().unwrap()]);
    apply_patch_as(repo, mail.as_bytes(), PatchApply::Commits).unwrap();
    (head_commit(dir), head_commit(twin_dir.path()))
}

#[test]
fn a_format_patch_from_mail_is_authored_by_the_in_body_author() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, mail) = mail_of_change(
        "add x\n\nbody line",
        &["--from=Sender <sender@example.com>"],
    );
    assert!(
        mail.contains("\nFrom: Real Author <real@example.com>\n\nbody line\n"),
        "{mail}"
    );
    let preview = preview_patch(&repo, mail.as_bytes()).unwrap();
    let previewed = preview.parts[0].mail.as_ref().unwrap();
    assert_eq!(
        (
            previewed.author_name.as_str(),
            previewed.author_email.as_str(),
            previewed.body.as_str()
        ),
        ("Real Author", "real@example.com", "body line")
    );

    let (ours, git) = both(dir.path(), &repo, &mail);
    assert_eq!(
        ours,
        "Real Author <real@example.com>|1112911993 +0200|add x\n\nbody line\n\n"
    );
    assert_eq!(ours, git);
}

/// The diff of the change in `mail` (what `format-patch` writes from its `diff --git` line on).
fn diff_of(mail: &str) -> &str {
    &mail[mail.find("\ndiff --git ").unwrap() + 1..]
}

#[test]
fn in_body_subject_and_date_win_over_the_mail_s_headers() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, gits) = mail_of_change("add x", &[]);
    // Blank lines before the in-body headers are skipped, a folded one is joined, names are
    // read in any case, and each header is read once: a second `From:` is message text.
    let mail = format!(
        "From: Sender <sender@example.com>\n\
         Date: Mon, 1 Jan 2024 00:00:00 +0000\n\
         Subject: [PATCH] the sender's subject\n\
         \n\
         \n\
         subject: [PATCH] the real\n \
         subject\n\
         DATE: Thu, 7 Apr 2005 22:13:13 +0200\n\
         from: =?UTF-8?q?J=C3=BCrgen?= <j@example.com>\n\
         \n\
         The message.\n\
         From: not a header any more\n\
         ---\n{}",
        diff_of(&gits)
    );
    let (ours, git) = both(dir.path(), &repo, &mail);
    assert_eq!(
        ours,
        "Jürgen <j@example.com>|1112904793 +0200|the real subject\n\n\
         The message.\nFrom: not a header any more\n\n"
    );
    assert_eq!(ours, git);
}

#[test]
fn the_message_ends_where_git_s_patchbreak_ends_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, gits) = mail_of_change("add x", &[]);
    // `---` followed by blanks only ends the message, as a bare `---` does; `---` with text
    // right after it doesn't.
    let mail = format!(
        "From: Real Author <real@example.com>\n\
         Date: Thu, 7 Apr 2005 22:13:13 +0200\n\
         Subject: [PATCH] add x\n\
         \n\
         ---text stays\n\
         ---   \n\
         \x20x | 1 +\n\
         \n\
         {}",
        diff_of(&gits)
    );
    let (ours, git) = both(dir.path(), &repo, &mail);
    assert_eq!(
        ours,
        "Real Author <real@example.com>|1112904793 +0200|add x\n\n---text stays\n\n"
    );
    assert_eq!(ours, git);
}

#[test]
fn a_second_in_body_author_and_patch_lines_are_read_as_git_reads_them() {
    if !test_support::require_tool("git") {
        return;
    }
    for start in [
        "From: Real <real@example.com>\nFrom: Other <other@example.com>\n\ntext\n",
        "From: Real <real@example.com>\n[PATCH]\n[PATCH] the subject\n\ntext\n",
    ] {
        let (dir, repo, gits) = mail_of_change("add x", &[]);
        let mail = format!(
            "From: Sender <sender@example.com>\n\
             Date: Thu, 7 Apr 2005 22:13:13 +0200\n\
             Subject: [PATCH] sent\n\
             \n\
             {start}---\n{}",
            diff_of(&gits)
        );
        let (ours, git) = both(dir.path(), &repo, &mail);
        assert_eq!(ours, git, "{start:?}");
    }
}

/// A `Date:` header in a format git's `parse_date` reads besides RFC 2822 (#1374): `git am`
/// hands it to that parser, so the commit is dated by the header, not now.
#[test]
fn a_date_header_in_another_git_format_dates_the_commit_as_git_am_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for (date, expected) in [
        ("2005-04-07T22:13:13Z", "1112911993 +0000"),
        ("@1112911993 +0200", "1112911993 +0200"),
        ("Thu, 7 Apr 2005 22:13:13 CEST", "1112904793 +0200"),
        ("2005-04-07 22:13:13 -0130", "1112917393 -0130"),
    ] {
        let (dir, repo, gits) = mail_of_change("add x", &[]);
        let mail = format!(
            "From: Real Author <real@example.com>\n\
             Date: {date}\n\
             Subject: [PATCH] add x\n\
             \n\
             ---\n{}",
            diff_of(&gits)
        );
        let (ours, git) = both(dir.path(), &repo, &mail);
        assert_eq!(
            ours,
            format!("Real Author <real@example.com>|{expected}|add x\n\n"),
            "{date}"
        );
        assert_eq!(ours, git, "{date}");
    }
}
