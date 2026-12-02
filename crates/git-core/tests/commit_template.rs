//! `commit.template` for the commit box (#1276): the text git starts `git commit`'s editor with,
//! without what git's cleanup would take out of it again (comment lines, a scissors line and
//! below), since the commit box commits its text as typed.

mod common;

use std::path::Path;

use common::{commit_all, init_repo};
use git2::Repository;
use git_core::commit::commit_template;

const TEMPLATE: &str = "\
# Summary in at most 50 characters

Why:

# Explain why, not how.
Refs: #
";

fn set(repo: &Repository, key: &str, value: &str) {
    repo.config().unwrap().set_str(key, value).unwrap();
}

/// The message `git commit` makes of the unchanged template (`--allow-empty-message` lets it
/// commit one). `commit.status=false` leaves out the help and status lines git adds below the
/// template in the editor, which `commit.cleanup=verbatim` would otherwise commit too.
fn git_commits_unchanged_template(dir: &Path) -> String {
    let output = test_support::git_command(dir)
        .args([
            "-c",
            "commit.status=false",
            "commit",
            "--allow-empty",
            "--allow-empty-message",
            "-q",
        ])
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = test_support::git(dir, &["log", "-1", "--format=%B"]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `text` after git's whitespace cleanup (`git stripspace`): what a commit made of it holds.
fn stripspace(dir: &Path, text: &str) -> String {
    use std::io::Write;
    let mut child = test_support::git_command(dir)
        .arg("stripspace")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The template the commit box gets holds what git commits from the unchanged template, up to
/// whitespace.
fn assert_matches_git(repo: &Repository, dir: &Path) -> String {
    let template = commit_template(repo).expect("a template");
    let expected = git_commits_unchanged_template(dir);
    assert_eq!(stripspace(dir, &template), stripspace(dir, &expected));
    template
}

fn git_ready(repo: &Repository) -> bool {
    if !test_support::require_tool("git") {
        return false;
    }
    std::fs::write(repo.workdir().unwrap().join("a.txt"), "a").unwrap();
    commit_all(repo, "first");
    true
}

#[test]
fn no_template_without_the_setting() {
    let (_dir, repo) = init_repo();
    assert_eq!(commit_template(&repo), None);
}

#[test]
fn a_missing_template_file_gives_none() {
    let (dir, repo) = init_repo();
    set(
        &repo,
        "commit.template",
        &dir.path().join("nope").to_string_lossy(),
    );
    assert_eq!(commit_template(&repo), None);
}

#[test]
fn strips_comment_lines_as_git_commit_does() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let file = dir.path().join("template.txt");
    std::fs::write(&file, TEMPLATE).unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());

    let template = assert_matches_git(&repo, dir.path());
    assert_eq!(template, "\nWhy:\n\nRefs: #");
}

#[test]
fn a_relative_path_is_read_from_the_top_of_the_work_tree() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    std::fs::create_dir(dir.path().join("team")).unwrap();
    std::fs::write(dir.path().join("team/message.txt"), "Ticket: \n").unwrap();
    set(&repo, "commit.template", "team/message.txt");

    assert_eq!(assert_matches_git(&repo, dir.path()), "Ticket:");
}

#[test]
fn a_tilde_path_is_read_from_the_home_folder() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let home = &test_support::paths().home;
    let name = format!(
        ".gitmessage-{}",
        dir.path().file_name().unwrap().to_string_lossy()
    );
    std::fs::write(home.join(&name), "From home\n").unwrap();
    set(&repo, "commit.template", &format!("~/{name}"));

    let template = assert_matches_git(&repo, dir.path());
    std::fs::remove_file(home.join(&name)).unwrap();
    assert_eq!(template, "From home");
}

#[test]
fn core_comment_char_names_the_comment_lines() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let file = dir.path().join("template.txt");
    std::fs::write(&file, "; a comment\n# not a comment\nBody\n").unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    set(&repo, "core.commentChar", ";");

    assert_eq!(
        assert_matches_git(&repo, dir.path()),
        "# not a comment\nBody"
    );
}

#[test]
fn verbatim_cleanup_keeps_the_comment_lines() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let file = dir.path().join("template.txt");
    std::fs::write(&file, "# kept\nBody\n").unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    set(&repo, "commit.cleanup", "verbatim");

    assert_eq!(assert_matches_git(&repo, dir.path()), "# kept\nBody");
}

#[test]
fn scissors_cleanup_cuts_at_the_scissors_line() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let file = dir.path().join("template.txt");
    std::fs::write(
        &file,
        "# kept\nBody\n# ------------------------ >8 ------------------------\nCut\n",
    )
    .unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    set(&repo, "commit.cleanup", "scissors");

    assert_eq!(assert_matches_git(&repo, dir.path()), "# kept\nBody");
}

#[test]
fn a_template_of_comments_only_gives_none() {
    let (dir, repo) = init_repo();
    let file = dir.path().join("template.txt");
    std::fs::write(&file, "# Write the summary\n#\n# and the body\n\n").unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    assert_eq!(commit_template(&repo), None);
}

#[test]
fn a_template_that_is_not_utf8_is_read_as_latin1() {
    let (dir, repo) = init_repo();
    let file = dir.path().join("template.txt");
    std::fs::write(&file, b"Gr\xfc\xdfe\n").unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    assert_eq!(commit_template(&repo).as_deref(), Some("Gr\u{fc}\u{df}e"));
}

#[test]
fn an_auto_comment_char_strips_nothing() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let file = dir.path().join("template.txt");
    std::fs::write(&file, "# kept, git picks another comment character\nBody\n").unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    set(&repo, "core.commentChar", "auto");

    assert_eq!(
        assert_matches_git(&repo, dir.path()),
        "# kept, git picks another comment character\nBody"
    );
}

#[test]
fn core_comment_string_names_the_comment_lines() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let file = dir.path().join("template.txt");
    std::fs::write(&file, "// a comment\n# not a comment\nBody\n").unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    set(&repo, "core.commentString", "//");

    assert_eq!(
        assert_matches_git(&repo, dir.path()),
        "# not a comment\nBody"
    );
}

#[test]
fn whitespace_cleanup_keeps_the_comment_lines() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let file = dir.path().join("template.txt");
    std::fs::write(&file, "# kept\nBody  \n\n\n").unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    set(&repo, "commit.cleanup", "whitespace");

    assert_eq!(assert_matches_git(&repo, dir.path()), "# kept\nBody");
}

#[test]
fn a_template_that_starts_with_the_scissors_line_is_cut_whole() {
    let (dir, repo) = init_repo();
    let file = dir.path().join("template.txt");
    std::fs::write(
        &file,
        "; ------------------------ >8 ------------------------\nAll cut\n",
    )
    .unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    set(&repo, "commit.cleanup", "scissors");
    set(&repo, "core.commentChar", ";");
    assert_eq!(commit_template(&repo), None);
}

#[test]
fn a_scissors_line_of_another_comment_character_is_kept() {
    let (dir, repo) = init_repo();
    if !git_ready(&repo) {
        return;
    }
    let file = dir.path().join("template.txt");
    std::fs::write(
        &file,
        "Body\n# ------------------------ >8 ------------------------\nKept\n",
    )
    .unwrap();
    set(&repo, "commit.template", &file.to_string_lossy());
    set(&repo, "commit.cleanup", "scissors");
    set(&repo, "core.commentChar", ";");

    assert_eq!(
        assert_matches_git(&repo, dir.path()),
        "Body\n# ------------------------ >8 ------------------------\nKept"
    );
}
