//! Git notes in the commit details (#1277), compared with what `git show` prints under
//! "Notes:".

mod common;

use std::path::Path;
use std::time::Duration;

use common::init_repo;
use git2::{Oid, Repository};
use git_core::commit_details::{commit_details, CommitNote};

const BUDGET: Duration = Duration::from_secs(10);

fn commit(repo: &Repository) -> Oid {
    common::commit_all(repo, "one");
    common::head_id(repo)
}

fn note(repo: &Repository, notes_ref: &str, id: Oid, message: &str) {
    let signature = repo.signature().unwrap();
    repo.note(&signature, &signature, Some(notes_ref), id, message, true)
        .unwrap();
}

fn notes(repo: &Repository, id: Oid) -> Vec<CommitNote> {
    commit_details(repo, &id.to_string(), BUDGET).unwrap().notes
}

/// The notes as `git show` prints them after the message: a `Notes:` heading for
/// `refs/notes/commits`, `Notes (<name>):` for any other ref, each line indented by four spaces.
fn as_git_shows(notes: &[CommitNote]) -> String {
    let mut out = String::new();
    for note in notes {
        let name = note
            .notes_ref
            .strip_prefix("refs/")
            .unwrap_or(&note.notes_ref);
        let name = name.strip_prefix("notes/").unwrap_or(name);
        if note.notes_ref == "refs/notes/commits" {
            out.push_str("\nNotes:\n");
        } else {
            out.push_str(&format!("\nNotes ({name}):\n"));
        }
        for line in note.message.split('\n') {
            out.push_str("    ");
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// What `git show -s` prints from the first notes heading on (empty without notes). It prints
/// notes only without `--format`, `--pretty` or `--oneline`.
fn git_show_notes(dir: &Path, id: Oid) -> String {
    let output = test_support::git(dir, &["show", "-s", &id.to_string()]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    match text.find("\nNotes") {
        Some(start) => text[start..].to_string(),
        None => String::new(),
    }
}

#[test]
fn a_commit_without_notes_has_none() {
    let (_dir, repo) = init_repo();
    let id = commit(&repo);
    assert!(notes(&repo, id).is_empty());
}

#[test]
fn shows_the_note_in_refs_notes_commits_as_git_show_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo);
    note(
        &repo,
        "refs/notes/commits",
        id,
        "Reviewed by CI: green\n\nSecond paragraph\n",
    );

    let found = notes(&repo, id);
    assert_eq!(
        found,
        vec![CommitNote {
            notes_ref: "refs/notes/commits".into(),
            message: "Reviewed by CI: green\n\nSecond paragraph".into(),
        }]
    );
    assert_eq!(as_git_shows(&found), git_show_notes(dir.path(), id));
}

#[test]
fn core_notes_ref_replaces_the_default_ref() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo);
    note(&repo, "refs/notes/commits", id, "default");
    note(&repo, "refs/notes/review", id, "review");
    repo.config()
        .unwrap()
        .set_str("core.notesRef", "refs/notes/review")
        .unwrap();

    let found = notes(&repo, id);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].notes_ref, "refs/notes/review");
    assert_eq!(as_git_shows(&found), git_show_notes(dir.path(), id));
}

#[test]
fn notes_display_ref_adds_refs_and_globs_as_git_show_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo);
    note(&repo, "refs/notes/commits", id, "default");
    note(&repo, "refs/notes/zeta", id, "zeta");
    note(&repo, "refs/notes/alpha", id, "alpha");
    note(&repo, "refs/notes/also", id, "also");
    note(&repo, "refs/notes/hidden", id, "not displayed");
    {
        let mut config = repo.config().unwrap();
        config
            .set_multivar("notes.displayRef", "^$", "refs/notes/zeta")
            .unwrap();
        config
            .set_multivar("notes.displayRef", "^$", "refs/notes/a*")
            .unwrap();
        // Listed twice: shown once.
        config
            .set_multivar("notes.displayRef", "^$", "refs/notes/commits")
            .unwrap();
    }

    let found = notes(&repo, id);
    let refs: Vec<&str> = found.iter().map(|note| note.notes_ref.as_str()).collect();
    assert_eq!(refs.len(), 4, "{refs:?}");
    assert!(!refs.contains(&"refs/notes/hidden"));
    assert_eq!(as_git_shows(&found), git_show_notes(dir.path(), id));
}

#[test]
fn a_notes_ref_without_a_note_for_the_commit_adds_nothing() {
    let (_dir, repo) = init_repo();
    let first = commit(&repo);
    let second = commit(&repo);
    note(&repo, "refs/notes/commits", first, "only on the first");
    assert!(notes(&repo, second).is_empty());
    assert_eq!(notes(&repo, first).len(), 1);
}

// git reads its config system first, then global, then local, and lists `notes.displayRef` refs
// in that order; libgit2 lists the most specific file first.
#[test]
fn display_refs_follow_git_s_config_order_across_files() {
    let (_dir, repo) = init_repo();
    let id = commit(&repo);
    note(&repo, "refs/notes/zeta", id, "zeta");
    note(&repo, "refs/notes/alpha", id, "alpha");
    common::user_config(&repo)
        .set_multivar("notes.displayRef", "^$", "refs/notes/zeta")
        .unwrap();
    repo.config()
        .unwrap()
        .set_multivar("notes.displayRef", "^$", "refs/notes/alpha")
        .unwrap();

    let refs: Vec<String> = notes(&repo, id)
        .into_iter()
        .map(|note| note.notes_ref)
        .collect();
    assert_eq!(refs, ["refs/notes/zeta", "refs/notes/alpha"]);
}
