//! Adding, editing and removing a commit's note (#1352), compared with `git notes add -f`,
//! `git notes remove`, the notes commit git writes and the notes ref's reflog.

mod common;

use std::path::Path;

use common::{commit_all, head_id, init_repo, write_file};
use git2::{Oid, Repository};
use git_core::notes::{
    editable_notes_ref, read_note, remove_note, set_note, EditableNote, NotesError,
};
use git_core::undo::{capture, restore, SnapshotScope};

const COMMITS: &str = "refs/notes/commits";

fn commit(repo: &Repository, dir: &Path, name: &str) -> Oid {
    write_file(dir, name, name);
    commit_all(repo, name);
    head_id(repo)
}

fn git_stdout(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn ref_target(repo: &Repository, name: &str) -> Option<Oid> {
    repo.find_reference(name).ok().and_then(|r| r.target())
}

/// The notes commit's message, as `git log -1 --format=%B` prints it.
fn notes_commit_message(dir: &Path, notes_ref: &str) -> String {
    git_stdout(dir, &["log", "-1", "--format=%B", notes_ref])
}

/// The notes ref's reflog messages, newest first, as `git log -g --format=%gs` prints them.
fn reflog(dir: &Path, notes_ref: &str) -> Vec<String> {
    git_stdout(dir, &["log", "-g", "--format=%gs", notes_ref])
        .lines()
        .map(str::to_string)
        .collect()
}

/// The note blob git writes for `message` with `git notes add -f -m`, in a ref of its own.
fn git_note_blob(dir: &Path, id: Oid, message: &str) -> String {
    let id = id.to_string();
    let added = test_support::git(
        dir,
        &[
            "notes",
            "--ref",
            "refs/notes/git-twin",
            "add",
            "-f",
            "-m",
            message,
            &id,
        ],
    );
    assert!(added.status.success(), "{added:?}");
    git_stdout(dir, &["rev-parse", &format!("refs/notes/git-twin:{id}")])
}

#[test]
fn a_note_is_readable_by_git_notes_show_with_gits_commit_message_and_reflog() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");

    set_note(&repo, &id.to_string(), "Deployed to prod").unwrap();

    assert_eq!(
        git_stdout(dir.path(), &["notes", "show", &id.to_string()]),
        "Deployed to prod\n"
    );
    assert_eq!(
        notes_commit_message(dir.path(), COMMITS),
        "Notes added by 'git notes add'\n\n"
    );
    assert_eq!(
        reflog(dir.path(), COMMITS),
        vec!["notes: Notes added by 'git notes add'"]
    );
    let author = git_stdout(
        dir.path(),
        &["log", "-1", "--format=%an <%ae>|%cn <%ce>", COMMITS],
    );
    assert_eq!(
        author,
        "Test User <test@example.com>|Test User <test@example.com>\n"
    );
}

#[test]
fn the_note_is_cleaned_up_as_git_notes_add_cleans_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    let message = "\n\n  \nFirst line   \n\n\n\n# kept, not a comment\r\nlast\t\n\n";

    set_note(&repo, &id.to_string(), message).unwrap();

    let ours = git_stdout(dir.path(), &["rev-parse", &format!("{COMMITS}:{id}")]);
    assert_eq!(ours, git_note_blob(dir.path(), id, message));
    assert_eq!(
        git_stdout(dir.path(), &["notes", "show", &id.to_string()]),
        "First line\n\n# kept, not a comment\nlast\n"
    );
}

#[test]
fn saving_again_replaces_the_note_in_a_second_notes_commit() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    set_note(&repo, &id.to_string(), "one").unwrap();
    let first = ref_target(&repo, COMMITS).unwrap();

    set_note(&repo, &id.to_string(), "two").unwrap();

    assert_eq!(
        git_stdout(dir.path(), &["notes", "show", &id.to_string()]),
        "two\n"
    );
    assert_eq!(
        git_stdout(dir.path(), &["notes", "list"]).lines().count(),
        1
    );
    let second = repo
        .find_commit(ref_target(&repo, COMMITS).unwrap())
        .unwrap();
    assert_eq!(second.parent_ids().collect::<Vec<_>>(), vec![first]);
    assert_eq!(
        reflog(dir.path(), COMMITS),
        vec![
            "notes: Notes added by 'git notes add'",
            "notes: Notes added by 'git notes add'"
        ]
    );
}

#[test]
fn notes_on_two_commits_are_both_kept() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let a = commit(&repo, dir.path(), "a");
    let b = commit(&repo, dir.path(), "b");

    set_note(&repo, &a.to_string(), "on a").unwrap();
    set_note(&repo, &b.to_string(), "on b").unwrap();

    assert_eq!(
        git_stdout(dir.path(), &["notes", "show", &a.to_string()]),
        "on a\n"
    );
    assert_eq!(
        git_stdout(dir.path(), &["notes", "show", &b.to_string()]),
        "on b\n"
    );
}

#[test]
fn an_empty_note_removes_the_note_as_git_notes_add_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    set_note(&repo, &id.to_string(), "one").unwrap();

    set_note(&repo, &id.to_string(), " \n\t\n").unwrap();

    let shown = test_support::git(dir.path(), &["notes", "show", &id.to_string()]);
    assert!(!shown.status.success(), "{shown:?}");
    assert_eq!(
        notes_commit_message(dir.path(), COMMITS),
        "Notes removed by 'git notes add'\n\n"
    );
    assert_eq!(
        reflog(dir.path(), COMMITS)[0],
        "notes: Notes removed by 'git notes add'"
    );
}

#[test]
fn an_empty_note_without_a_note_writes_nothing() {
    let (dir, repo) = init_repo();
    let a = commit(&repo, dir.path(), "a");
    let b = commit(&repo, dir.path(), "b");

    set_note(&repo, &a.to_string(), "").unwrap();
    assert!(ref_target(&repo, COMMITS).is_none(), "no notes ref made");

    set_note(&repo, &b.to_string(), "on b").unwrap();
    let before = ref_target(&repo, COMMITS);
    set_note(&repo, &a.to_string(), "\n").unwrap();
    assert_eq!(ref_target(&repo, COMMITS), before);
}

#[test]
fn remove_note_writes_gits_commit_and_reflog() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    set_note(&repo, &id.to_string(), "one").unwrap();

    remove_note(&repo, &id.to_string()).unwrap();

    assert_eq!(git_stdout(dir.path(), &["notes", "list"]), "");
    assert_eq!(
        notes_commit_message(dir.path(), COMMITS),
        "Notes removed by 'git notes remove'\n\n"
    );
    assert_eq!(
        reflog(dir.path(), COMMITS)[0],
        "notes: Notes removed by 'git notes remove'"
    );
}

#[test]
fn remove_note_without_a_note_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let a = commit(&repo, dir.path(), "a");
    let b = commit(&repo, dir.path(), "b");
    set_note(&repo, &b.to_string(), "on b").unwrap();
    let before = ref_target(&repo, COMMITS);

    let error = remove_note(&repo, &a.to_string()).unwrap_err();

    assert!(matches!(error, NotesError::NoNote(_)), "{error}");
    assert_eq!(ref_target(&repo, COMMITS), before);
    let git = test_support::git(dir.path(), &["notes", "remove", &a.to_string()]);
    assert!(!git.status.success(), "git refuses it too: {git:?}");
}

#[test]
fn read_note_reports_the_ref_and_the_text_without_its_final_newline() {
    let (dir, repo) = init_repo();
    let a = commit(&repo, dir.path(), "a");
    let b = commit(&repo, dir.path(), "b");
    set_note(&repo, &a.to_string(), "line one\n\nline two").unwrap();

    assert_eq!(
        read_note(&repo, &a.to_string()).unwrap(),
        EditableNote {
            notes_ref: COMMITS.to_string(),
            message: Some("line one\n\nline two".to_string()),
        }
    );
    assert_eq!(
        read_note(&repo, &b.to_string()).unwrap(),
        EditableNote {
            notes_ref: COMMITS.to_string(),
            message: None,
        }
    );
}

#[test]
fn core_notes_ref_is_the_ref_written_and_read() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    repo.config()
        .unwrap()
        .set_str("core.notesRef", "refs/notes/review")
        .unwrap();

    set_note(&repo, &id.to_string(), "LGTM").unwrap();

    assert_eq!(editable_notes_ref(&repo), "refs/notes/review");
    assert!(ref_target(&repo, COMMITS).is_none());
    assert_eq!(
        git_stdout(
            dir.path(),
            &["notes", "--ref", "review", "show", &id.to_string()]
        ),
        "LGTM\n"
    );
    assert_eq!(
        read_note(&repo, &id.to_string()).unwrap().notes_ref,
        "refs/notes/review"
    );
    remove_note(&repo, &id.to_string()).unwrap();
    assert_eq!(
        notes_commit_message(dir.path(), "refs/notes/review"),
        "Notes removed by 'git notes remove'\n\n"
    );
}

#[test]
fn a_notes_ref_outside_refs_notes_is_refused_as_git_refuses_it() {
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    repo.config()
        .unwrap()
        .set_str("core.notesRef", "refs/heads/notes")
        .unwrap();

    let error = set_note(&repo, &id.to_string(), "x").unwrap_err();
    assert!(matches!(error, NotesError::OutsideNotes(ref name) if name == "refs/heads/notes"));
    let error = remove_note(&repo, &id.to_string()).unwrap_err();
    assert!(matches!(error, NotesError::OutsideNotes(_)), "{error}");
    assert!(repo.find_reference("refs/heads/notes").is_err());
}

#[test]
fn a_note_without_an_identity_is_refused_and_writes_nothing() {
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    repo.config()
        .unwrap()
        .open_level(git2::ConfigLevel::Local)
        .unwrap()
        .remove("user.name")
        .unwrap();

    let error = set_note(&repo, &id.to_string(), "x").unwrap_err();

    assert!(matches!(error, NotesError::MissingIdentity), "{error}");
    assert!(ref_target(&repo, COMMITS).is_none());
}

/// A notes tree with git's fanout (`ab/cdef…`), as git writes it once a ref holds many notes.
fn fanout_notes(repo: &Repository, notes: &[(Oid, &str)]) {
    let mut root = repo.treebuilder(None).unwrap();
    let mut subtrees: std::collections::BTreeMap<String, git2::TreeBuilder> = Default::default();
    for (id, text) in notes {
        let hex = id.to_string();
        let blob = repo.blob(text.as_bytes()).unwrap();
        subtrees
            .entry(hex[..2].to_string())
            .or_insert_with(|| repo.treebuilder(None).unwrap())
            .insert(&hex[2..], blob, 0o100644)
            .unwrap();
    }
    for (name, builder) in subtrees {
        root.insert(&name, builder.write().unwrap(), 0o040000)
            .unwrap();
    }
    let tree = repo.find_tree(root.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(Some(COMMITS), &signature, &signature, "fanout", &tree, &[])
        .unwrap();
}

#[test]
fn a_note_in_a_fanout_tree_is_replaced_and_removed_where_it_is() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let a = commit(&repo, dir.path(), "a");
    let b = commit(&repo, dir.path(), "b");
    fanout_notes(&repo, &[(a, "old a\n"), (b, "old b\n")]);

    set_note(&repo, &a.to_string(), "new a").unwrap();

    assert_eq!(
        git_stdout(dir.path(), &["notes", "show", &a.to_string()]),
        "new a\n"
    );
    assert_eq!(
        git_stdout(dir.path(), &["notes", "show", &b.to_string()]),
        "old b\n"
    );
    assert_eq!(
        git_stdout(dir.path(), &["notes", "list"]).lines().count(),
        2
    );
    assert_eq!(
        read_note(&repo, &a.to_string()).unwrap().message.as_deref(),
        Some("new a")
    );

    remove_note(&repo, &b.to_string()).unwrap();

    assert_eq!(
        git_stdout(dir.path(), &["notes", "list"]),
        format!(
            "{} {a}\n",
            git_stdout(dir.path(), &["notes", "list", &a.to_string()]).trim()
        )
    );
}

#[test]
fn a_new_note_goes_into_the_fanout_folder_its_prefix_has() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let a = commit(&repo, dir.path(), "a");
    // A blob whose id shares `a`'s first two hex digits, noted in a fanout folder.
    let prefix = &a.to_string()[..2];
    let mut n = 0;
    let neighbour = loop {
        let id = repo.blob(format!("neighbour {n}").as_bytes()).unwrap();
        if id.to_string().starts_with(prefix) {
            break id;
        }
        n += 1;
    };
    fanout_notes(&repo, &[(neighbour, "neighbour\n")]);

    set_note(&repo, &a.to_string(), "on a").unwrap();

    let tree = repo
        .find_reference(COMMITS)
        .unwrap()
        .peel_to_tree()
        .unwrap();
    assert!(tree.get_name(&a.to_string()).is_none(), "not at the root");
    assert!(tree
        .get_path(Path::new(&format!("{prefix}/{}", &a.to_string()[2..])))
        .is_ok());
    assert_eq!(
        git_stdout(dir.path(), &["notes", "show", &a.to_string()]),
        "on a\n"
    );
    assert_eq!(
        git_stdout(dir.path(), &["notes", "list"]).lines().count(),
        2
    );
}

#[test]
fn undo_moves_the_notes_ref_back_and_removes_a_ref_the_note_made() {
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    let empty = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    set_note(&repo, &id.to_string(), "one").unwrap();
    let first = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
    let one = ref_target(&repo, COMMITS);
    set_note(&repo, &id.to_string(), "two").unwrap();
    let second = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();

    restore(&repo, &second, &first, "undo").unwrap();
    assert_eq!(ref_target(&repo, COMMITS), one);
    assert_eq!(
        read_note(&repo, &id.to_string())
            .unwrap()
            .message
            .as_deref(),
        Some("one")
    );

    restore(&repo, &first, &empty, "undo").unwrap();
    assert!(ref_target(&repo, COMMITS).is_none());
}

#[test]
fn a_note_on_an_unknown_commit_is_an_error() {
    let (dir, repo) = init_repo();
    commit(&repo, dir.path(), "a");
    let missing = "0123456789012345678901234567890123456789";
    assert!(set_note(&repo, missing, "x").is_err());
    assert!(ref_target(&repo, COMMITS).is_none());
}

/// A file in the notes tree named like a fanout folder is no folder: the note goes beside it.
#[test]
fn a_file_named_like_a_fanout_folder_is_not_descended_into() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    let hex = id.to_string();
    let mut root = repo.treebuilder(None).unwrap();
    let stray = repo.blob(b"stray\n").unwrap();
    root.insert(&hex[..2], stray, 0o100644).unwrap();
    let tree = repo.find_tree(root.write().unwrap()).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(Some(COMMITS), &signature, &signature, "stray", &tree, &[])
        .unwrap();

    set_note(&repo, &hex, "on a").unwrap();

    assert_eq!(git_stdout(dir.path(), &["notes", "show", &hex]), "on a\n");
    let tree = repo
        .find_reference(COMMITS)
        .unwrap()
        .peel_to_tree()
        .unwrap();
    assert!(tree.get_name(&hex).is_some());
    assert_eq!(tree.get_name(&hex[..2]).unwrap().id(), stray);
}

/// An identity git can't write (a name with `<`) is git's error, not "set your name".
#[test]
fn an_unwritable_identity_is_not_reported_as_a_missing_one() {
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    repo.config()
        .unwrap()
        .set_str("user.name", "Ada <Lovelace>")
        .unwrap();

    let error = set_note(&repo, &id.to_string(), "x").unwrap_err();

    assert!(matches!(error, NotesError::Git(_)), "{error}");
    assert!(ref_target(&repo, COMMITS).is_none());
}

/// A notes ref git can't create (a ref below its name exists) is git's error, not a ref that
/// moved meanwhile.
#[test]
fn a_notes_ref_that_cant_be_created_is_not_reported_as_changed() {
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    repo.reference(&format!("{COMMITS}/below"), id, false, "test")
        .unwrap();

    let error = set_note(&repo, &id.to_string(), "x").unwrap_err();

    assert!(matches!(error, NotesError::Git(_)), "{error}");
}

/// A notes ref that can't be read is an error, not "no note": reading it says so, and writing
/// leaves it alone rather than taking it for a ref that doesn't exist yet.
#[test]
fn an_unreadable_notes_ref_is_an_error_not_a_missing_note() {
    let (dir, repo) = init_repo();
    let id = commit(&repo, dir.path(), "a");
    let blob = repo.blob(b"not a notes commit\n").unwrap();
    repo.reference(COMMITS, blob, true, "test").unwrap();
    assert!(read_note(&repo, &id.to_string()).is_err());

    std::fs::write(repo.path().join(COMMITS), "garbage\n").unwrap();
    let error = set_note(&repo, &id.to_string(), "x").unwrap_err();
    assert!(matches!(error, NotesError::Git(_)), "{error}");
    assert_eq!(
        std::fs::read_to_string(repo.path().join(COMMITS)).unwrap(),
        "garbage\n"
    );
}
