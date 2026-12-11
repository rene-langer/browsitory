//! `GIT_NOTES_REWRITE_REF` (#1439): set in the environment, it names the notes refs a rewrite
//! copies notes in instead of `notes.rewriteRef`, as git reads it (`:`-separated, empty parts
//! skipped). The variable is set for this whole test binary, which has this one test.

mod common;

use std::path::Path;

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    String::from_utf8(output.stdout).unwrap()
}

const ENV_REFS: &str = "::refs/notes/review:";

#[test]
fn git_notes_rewrite_ref_names_the_refs_instead_of_the_config_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    // SAFETY: the only test of this binary, set before anything reads the environment.
    unsafe {
        std::env::set_var("GIT_NOTES_REWRITE_REF", ENV_REFS);
    }
    let (dir, repo) = common::init_repo();
    git(dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(dir.path(), "f", "one\n");
    git(dir.path(), &["add", "f"]);
    git(dir.path(), &["commit", "-q", "-m", "one"]);
    git(dir.path(), &["notes", "add", "-m", "commits note", "HEAD"]);
    git(
        dir.path(),
        &["notes", "--ref=review", "add", "-m", "review note", "HEAD"],
    );
    git(
        dir.path(),
        &["config", "notes.rewriteRef", "refs/notes/commits"],
    );
    let (twin_dir, _twin) = common::twin(dir.path());

    git_core::commit::amend_head(&repo, "amended", None, Default::default()).unwrap();
    let output = test_support::git_command(twin_dir.path())
        .env("GIT_NOTES_REWRITE_REF", ENV_REFS)
        .args(["commit", "-q", "--amend", "-m", "amended"])
        .output()
        .unwrap();
    assert!(output.status.success(), "git: {output:?}");

    let notes = |dir: &Path| {
        format!(
            "{}|{}",
            stdout(dir, &["log", "-1", "--notes=review", "--format=%N"]),
            stdout(dir, &["log", "-1", "--notes=commits", "--format=%N"]),
        )
    };
    assert_eq!(notes(twin_dir.path()), "review note\n\n|\n", "git");
    assert_eq!(notes(dir.path()), notes(twin_dir.path()));
}
