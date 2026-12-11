//! `notes.rewriteRef` (#1439): amend, reword, fold and rebase copy a rewritten commit's notes
//! to the new commit, as `git commit --amend` and `git rebase` do: in each ref
//! `notes.rewriteRef` names (none without it), unless `notes.rewrite.<amend|rebase>` is false,
//! combined by `notes.rewriteMode`. Each test runs the same rewrite on a twin with the git CLI
//! and compares the notes and the notes refs' history.

mod common;

use std::path::Path;

use git_core::hooks::HookOptions;
use git_core::rebase::{start_rebase, RebaseAction, RebasePlanEntry, RebaseStepResult};

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    String::from_utf8(output.stdout).unwrap()
}

/// `main` with `f` at "one", then `two` (`f` at "two") noted "my note"; `settings` applied.
fn repo(settings: &[(&str, &str)]) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    git(dir.path(), &["checkout", "-q", "-b", "main"]);
    common::write_file(dir.path(), "f", "one\n");
    git(dir.path(), &["add", "f"]);
    git(dir.path(), &["commit", "-q", "-m", "one"]);
    common::write_file(dir.path(), "f", "two\n");
    git(dir.path(), &["commit", "-q", "-am", "two"]);
    git(dir.path(), &["notes", "add", "-m", "my note", "HEAD"]);
    for (key, value) in settings {
        git(dir.path(), &["config", "--add", key, value]);
    }
    (dir, repo)
}

/// What a rewrite left in the notes: each commit's subject and its note in `notes_ref` on the
/// current branch, and the notes ref's reflog messages and commit subjects.
fn notes(dir: &Path, notes_ref: &str) -> String {
    format!(
        "log:\n{}reflog:\n{}commits:\n{}",
        stdout(
            dir,
            &[
                "log",
                &format!("--notes={notes_ref}"),
                "--format=%s: %N",
                "HEAD"
            ]
        ),
        stdout(dir, &["reflog", "show", "--format=%gs", notes_ref]),
        stdout(dir, &["log", "--format=%s", notes_ref]),
    )
}

const REWRITE: (&str, &str) = ("notes.rewriteRef", "refs/notes/commits");

#[test]
fn an_amend_copies_the_note_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[REWRITE]);
    let (twin_dir, _twin) = common::twin(dir.path());

    git_core::commit::amend_head(&repo, "two amended", None, HookOptions::default()).unwrap();
    git(
        twin_dir.path(),
        &["commit", "-q", "--amend", "-m", "two amended"],
    );

    let ours = notes(dir.path(), "refs/notes/commits");
    assert!(ours.starts_with("log:\ntwo amended: my note\n"), "{ours}");
    assert!(
        ours.contains("reflog:\nnotes: Notes added by 'git commit --amend'\n"),
        "{ours}"
    );
    assert_eq!(ours, notes(twin_dir.path(), "refs/notes/commits"));
}

#[test]
fn a_reword_copies_the_note_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[REWRITE]);
    let (twin_dir, _twin) = common::twin(dir.path());

    git_core::commit::reword_head(&repo, "two reworded", HookOptions::default()).unwrap();
    git(
        twin_dir.path(),
        &["commit", "-q", "--amend", "--only", "-m", "two reworded"],
    );

    let ours = notes(dir.path(), "refs/notes/commits");
    assert!(ours.starts_with("log:\ntwo reworded: my note\n"), "{ours}");
    assert_eq!(ours, notes(twin_dir.path(), "refs/notes/commits"));
}

/// Folding staged changes into the latest commit amends it.
#[test]
fn a_fold_into_the_latest_commit_copies_the_note_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[REWRITE]);
    common::write_file(dir.path(), "g", "staged\n");
    git(dir.path(), &["add", "g"]);
    let (twin_dir, _twin) = common::twin(dir.path());
    let head = stdout(dir.path(), &["rev-parse", "HEAD"]);

    git_core::fold::fold_staged_into(&repo, head.trim(), HookOptions::default()).unwrap();
    git(twin_dir.path(), &["commit", "-q", "--amend", "--no-edit"]);

    let ours = notes(dir.path(), "refs/notes/commits");
    assert!(ours.starts_with("log:\ntwo: my note\n"), "{ours}");
    assert_eq!(ours, notes(twin_dir.path(), "refs/notes/commits"));
}

/// Without `notes.rewriteRef` git copies nothing.
#[test]
fn without_notes_rewrite_ref_nothing_is_copied_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[]);
    let (twin_dir, _twin) = common::twin(dir.path());

    git_core::commit::amend_head(&repo, "two amended", None, HookOptions::default()).unwrap();
    git(
        twin_dir.path(),
        &["commit", "-q", "--amend", "-m", "two amended"],
    );

    let ours = notes(dir.path(), "refs/notes/commits");
    assert!(ours.starts_with("log:\ntwo amended: \n"), "{ours}");
    assert_eq!(ours, notes(twin_dir.path(), "refs/notes/commits"));
}

/// `notes.rewrite.amend=false` turns it off for amend only.
#[test]
fn notes_rewrite_amend_false_copies_nothing_on_amend_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[REWRITE, ("notes.rewrite.amend", "false")]);
    let (twin_dir, _twin) = common::twin(dir.path());

    git_core::commit::amend_head(&repo, "two amended", None, HookOptions::default()).unwrap();
    git(
        twin_dir.path(),
        &["commit", "-q", "--amend", "-m", "two amended"],
    );

    let ours = notes(dir.path(), "refs/notes/commits");
    assert!(ours.starts_with("log:\ntwo amended: \n"), "{ours}");
    assert_eq!(ours, notes(twin_dir.path(), "refs/notes/commits"));
}

/// A ref outside `refs/notes/` is refused (git warns), the others are copied.
#[test]
fn a_rewrite_ref_outside_refs_notes_is_left_out_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[("notes.rewriteRef", "refs/heads/main"), REWRITE]);
    let (twin_dir, _twin) = common::twin(dir.path());

    git_core::commit::amend_head(&repo, "two amended", None, HookOptions::default()).unwrap();
    git(
        twin_dir.path(),
        &["commit", "-q", "--amend", "-m", "two amended"],
    );

    let ours = notes(dir.path(), "refs/notes/commits");
    assert!(ours.starts_with("log:\ntwo amended: my note\n"), "{ours}");
    assert_eq!(ours, notes(twin_dir.path(), "refs/notes/commits"));
    assert_eq!(
        stdout(dir.path(), &["log", "--format=%s", "main"]),
        stdout(twin_dir.path(), &["log", "--format=%s", "main"])
    );
}

/// A glob names every notes ref it matches.
#[test]
fn a_rewrite_ref_glob_copies_the_notes_of_every_matching_ref_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[("notes.rewriteRef", "refs/notes/*")]);
    git(
        dir.path(),
        &["notes", "--ref=review", "add", "-m", "looks good", "HEAD"],
    );
    let (twin_dir, _twin) = common::twin(dir.path());

    git_core::commit::amend_head(&repo, "two amended", None, HookOptions::default()).unwrap();
    git(
        twin_dir.path(),
        &["commit", "-q", "--amend", "-m", "two amended"],
    );

    for notes_ref in ["refs/notes/commits", "refs/notes/review"] {
        let ours = notes(dir.path(), notes_ref);
        assert!(!ours.starts_with("log:\ntwo amended: \n"), "{ours}");
        assert_eq!(ours, notes(twin_dir.path(), notes_ref), "{notes_ref}");
    }
}

/// A branch `topic` off `one` with `three` (noted "three note") and `four` (noted "four note");
/// `main` gains `two`. Returns the ids of `three` and `four`.
fn topic(dir: &Path) -> (String, String) {
    git(dir, &["checkout", "-q", "-b", "topic", "HEAD~1"]);
    common::write_file(dir, "t", "three\n");
    git(dir, &["add", "t"]);
    git(dir, &["commit", "-q", "-m", "three"]);
    git(dir, &["notes", "add", "-m", "three note", "HEAD"]);
    common::write_file(dir, "t", "four\n");
    git(dir, &["commit", "-q", "-am", "four"]);
    git(dir, &["notes", "add", "-m", "four note\nshared", "HEAD"]);
    let three = stdout(dir, &["rev-parse", "HEAD~1"]).trim().to_string();
    let four = stdout(dir, &["rev-parse", "HEAD"]).trim().to_string();
    (three, four)
}

fn entry(commit_id: &str, action: RebaseAction) -> RebasePlanEntry {
    RebasePlanEntry {
        commit_id: commit_id.to_string(),
        action,
        combined_message: None,
    }
}

#[test]
fn a_rebase_copies_the_notes_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[REWRITE]);
    let (three, four) = topic(dir.path());
    let (twin_dir, _twin) = common::twin(dir.path());

    let plan = vec![
        entry(&three, RebaseAction::Pick),
        entry(&four, RebaseAction::Pick),
    ];
    let (_state, result) = start_rebase(&repo, "main", plan).unwrap();
    git(twin_dir.path(), &["rebase", "-q", "main"]);

    assert_eq!(result, RebaseStepResult::Done);
    let ours = notes(dir.path(), "refs/notes/commits");
    assert!(
        ours.starts_with("log:\nfour: four note\nshared\n\nthree: three note\n"),
        "{ours}"
    );
    assert!(
        ours.contains("reflog:\nnotes: Notes added by 'git notes copy'\n"),
        "{ours}"
    );
    assert_eq!(ours, notes(twin_dir.path(), "refs/notes/commits"));
}

/// `notes.rewrite.rebase=false` turns it off for a rebase.
#[test]
fn notes_rewrite_rebase_false_copies_nothing_on_rebase_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[REWRITE, ("notes.rewrite.rebase", "false")]);
    let (three, four) = topic(dir.path());
    let (twin_dir, _twin) = common::twin(dir.path());

    let plan = vec![
        entry(&three, RebaseAction::Pick),
        entry(&four, RebaseAction::Pick),
    ];
    start_rebase(&repo, "main", plan).unwrap();
    git(twin_dir.path(), &["rebase", "-q", "main"]);

    let ours = notes(dir.path(), "refs/notes/commits");
    assert!(ours.starts_with("log:\nfour: \nthree: \n"), "{ours}");
    assert_eq!(ours, notes(twin_dir.path(), "refs/notes/commits"));
}

/// Squashing `four` into `three` gives the result both notes, combined by
/// `notes.rewriteMode` (`concatenate` when unset) as git's rebase combines them.
fn squash_as_git(mode: Option<&str>) -> String {
    let mut settings = vec![REWRITE];
    if let Some(mode) = mode {
        settings.push(("notes.rewriteMode", mode));
    }
    let (dir, repo) = repo(&settings);
    let (three, four) = topic(dir.path());
    let (twin_dir, _twin) = common::twin(dir.path());

    let plan = vec![
        entry(&three, RebaseAction::Pick),
        RebasePlanEntry {
            combined_message: Some("three\n\nfour\n".to_string()),
            ..entry(&four, RebaseAction::Squash)
        },
    ];
    let (_state, result) = start_rebase(&repo, "main", plan).unwrap();
    let output = test_support::git_command(twin_dir.path())
        .env("GIT_SEQUENCE_EDITOR", "sed -i -e '2s/^pick/squash/'")
        .env("GIT_EDITOR", "true")
        .args(["rebase", "-q", "-i", "main"])
        .output()
        .unwrap();
    assert!(output.status.success(), "git: {output:?}");

    assert_eq!(result, RebaseStepResult::Done);
    let note = |dir: &Path| stdout(dir, &["notes", "show", "HEAD"]);
    assert_eq!(note(dir.path()), note(twin_dir.path()), "{mode:?}");
    note(dir.path())
}

#[test]
fn a_squash_combines_the_notes_by_rewrite_mode_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_eq!(
        squash_as_git(None),
        "three note\n\nfour note\nshared\n",
        "concatenate"
    );
    assert_eq!(
        squash_as_git(Some("concatenate")),
        "three note\n\nfour note\nshared\n"
    );
    assert_eq!(squash_as_git(Some("overwrite")), "four note\nshared\n");
    assert_eq!(squash_as_git(Some("ignore")), "three note\n");
    assert_eq!(
        squash_as_git(Some("cat_sort_uniq")),
        "four note\nshared\nthree note\n"
    );
}

/// `notes.rewriteMode` is read as git reads it: the last value wins.
#[test]
fn the_last_rewrite_mode_wins_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[
        REWRITE,
        ("notes.rewriteMode", "overwrite"),
        ("notes.rewriteMode", "concatenate"),
    ]);
    let (three, four) = topic(dir.path());
    let (twin_dir, _twin) = common::twin(dir.path());
    let plan = vec![
        entry(&three, RebaseAction::Pick),
        RebasePlanEntry {
            combined_message: Some("three\n\nfour\n".to_string()),
            ..entry(&four, RebaseAction::Squash)
        },
    ];

    start_rebase(&repo, "main", plan).unwrap();
    let output = test_support::git_command(twin_dir.path())
        .env("GIT_SEQUENCE_EDITOR", "sed -i -e '2s/^pick/squash/'")
        .env("GIT_EDITOR", "true")
        .args(["rebase", "-q", "-i", "main"])
        .output()
        .unwrap();
    assert!(output.status.success(), "git: {output:?}");

    let note = |dir: &Path| stdout(dir, &["notes", "show", "HEAD"]);
    assert_eq!(
        note(twin_dir.path()),
        "three note\n\nfour note\nshared\n",
        "git"
    );
    assert_eq!(note(dir.path()), note(twin_dir.path()));
}

/// Two squashed commits with the same note: git doesn't join a note with itself.
#[test]
fn a_squash_of_commits_with_the_same_note_keeps_it_once_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo(&[REWRITE]);
    let (three, four) = topic(dir.path());
    git(
        dir.path(),
        &["notes", "add", "-f", "-m", "three note", &four],
    );
    let (twin_dir, _twin) = common::twin(dir.path());
    let plan = vec![
        entry(&three, RebaseAction::Pick),
        RebasePlanEntry {
            combined_message: Some("three\n\nfour\n".to_string()),
            ..entry(&four, RebaseAction::Squash)
        },
    ];

    start_rebase(&repo, "main", plan).unwrap();
    let output = test_support::git_command(twin_dir.path())
        .env("GIT_SEQUENCE_EDITOR", "sed -i -e '2s/^pick/squash/'")
        .env("GIT_EDITOR", "true")
        .args(["rebase", "-q", "-i", "main"])
        .output()
        .unwrap();
    assert!(output.status.success(), "git: {output:?}");

    let note = |dir: &Path| stdout(dir, &["notes", "show", "HEAD"]);
    assert_eq!(note(twin_dir.path()), "three note\n", "git");
    assert_eq!(note(dir.path()), note(twin_dir.path()));
}
