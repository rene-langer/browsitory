//! #1352: a commit's note set, read, removed and undone through the worker.
use super::*;

use git_core::notes::EditableNote;

fn notes_tip(repo: &Repository) -> Option<git2::Oid> {
    repo.find_reference("refs/notes/commits")
        .ok()
        .and_then(|reference| reference.target())
}

#[test]
fn set_get_remove_and_undo_a_note_through_the_worker() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "initial");
    let id = repo.head().unwrap().target().unwrap().to_string();
    let short = &id[..7];
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    assert_eq!(
        handle.get_note(id.clone()).unwrap(),
        EditableNote {
            notes_ref: "refs/notes/commits".into(),
            message: None
        }
    );

    handle
        .set_note(id.clone(), Some("Deployed  \n\n".into()))
        .unwrap();
    assert_eq!(
        handle.get_note(id.clone()).unwrap().message.as_deref(),
        Some("Deployed")
    );
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some(format!("Set note on {short}"))
    );
    let first = notes_tip(&repo);

    handle.set_note(id.clone(), None).unwrap();
    assert_eq!(handle.get_note(id.clone()).unwrap().message, None);
    assert_eq!(
        handle.get_undo_state().unwrap().undo,
        Some(format!("Remove note from {short}"))
    );

    handle.undo().unwrap();
    assert_eq!(notes_tip(&repo), first);
    assert_eq!(
        handle.get_note(id.clone()).unwrap().message.as_deref(),
        Some("Deployed")
    );
    handle.undo().unwrap();
    assert_eq!(notes_tip(&repo), None);
    handle.redo().unwrap();
    assert_eq!(notes_tip(&repo), first);
}

#[test]
fn removing_a_missing_note_says_so() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "initial");
    let id = repo.head().unwrap().target().unwrap().to_string();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();

    let error = worker.handle().set_note(id.clone(), None).unwrap_err();

    assert_eq!(error.message, format!("Commit {} has no note.", &id[..7]));
}

/// #1439: an amend copies the note under `notes.rewriteRef`, and one Undo takes back both the
/// amend and the copied note.
#[test]
fn an_amend_copies_the_note_and_one_undo_takes_both_back() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "initial");
    repo.config()
        .unwrap()
        .set_str("notes.rewriteRef", "refs/notes/commits")
        .unwrap();
    let id = repo.head().unwrap().target().unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();
    handle
        .set_note(id.to_string(), Some("Deployed".into()))
        .unwrap();
    let noted = notes_tip(&repo);

    handle
        .amend_commit("amended".into(), false, None, vec![], mpsc::channel().0)
        .unwrap();
    let amended = repo.head().unwrap().target().unwrap();
    assert_ne!(amended, id);
    assert_eq!(
        handle
            .get_note(amended.to_string())
            .unwrap()
            .message
            .as_deref(),
        Some("Deployed")
    );

    handle.undo().unwrap();
    assert_eq!(repo.head().unwrap().target().unwrap(), id);
    assert_eq!(notes_tip(&repo), noted);
}
