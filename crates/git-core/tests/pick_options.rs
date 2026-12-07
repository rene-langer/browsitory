// Cherry-pick and revert options (#1350): record the origin (`git cherry-pick -x`) and apply
// without committing (`git cherry-pick -n` / `git revert -n`). Each scenario runs the same
// operation with git on a copy of the repository and compares the outcome.
mod common;

use std::path::Path;

use common::{git_ok, head_id, init_repo, twin, write_file};
use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::pick::{
    apply_without_commit, cherry_pick_many_with, cherry_pick_with, continue_sequence, PickError,
    PickOptions, PickOutcome, SequenceKind, SequenceOutcome, StagedOutcome,
};
use tempfile::TempDir;

const RECORD: PickOptions = PickOptions {
    record_origin: true,
};

/// `f.txt` ("1\n2\n3\n") committed as "base" on the default branch, which stays checked out.
fn base_repo() -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "1\n2\n3\n");
    git_ok(dir.path(), &["add", "f.txt"]);
    git_ok(dir.path(), &["commit", "-q", "-m", "base"]);
    (dir, repo)
}

/// Writes `path` and commits it with `message` (`git commit -m`); returns the commit's id.
fn commit_file(dir: &Path, path: &str, contents: &str, message: &str) -> String {
    write_file(dir, path, contents);
    git_ok(dir, &["add", path]);
    git_ok(dir, &["commit", "-q", "-m", message]);
    rev_parse(dir, "HEAD")
}

fn rev_parse(dir: &Path, revision: &str) -> String {
    let output = test_support::git(dir, &["rev-parse", revision]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn message_of(dir: &Path, revision: &str) -> String {
    let output = test_support::git(dir, &["log", "-1", "--format=%B", revision]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The index as a tree (`git write-tree`).
fn index_tree(dir: &Path) -> String {
    let output = test_support::git(dir, &["write-tree"]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn merge_msg(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(".git/MERGE_MSG")).ok()
}

/// A branch `side` off base, with the commits `make` adds; the default branch is checked out
/// again afterwards.
fn with_side(dir: &Path, make: impl FnOnce(&Path)) {
    git_ok(dir, &["checkout", "-q", "-b", "side"]);
    make(dir);
    git_ok(dir, &["checkout", "-q", "-"]);
}

fn pick_with(repo: &Repository, id: &str, options: PickOptions) -> PickOutcome {
    cherry_pick_with(repo, id, None, options, HookOptions::default()).unwrap()
}

#[test]
fn a_pick_recording_its_origin_gets_gits_line_after_the_message() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        picked = commit_file(dir, "g.txt", "g\n", "add g");
    });
    let (git_dir, _git_repo) = twin(dir.path());

    let outcome = pick_with(&repo, &picked, RECORD);

    assert!(
        matches!(outcome, PickOutcome::Committed { .. }),
        "{outcome:?}"
    );
    git_ok(git_dir.path(), &["cherry-pick", "-x", "side"]);
    let ours = message_of(dir.path(), "HEAD");
    assert_eq!(ours, message_of(git_dir.path(), "HEAD"));
    assert_eq!(
        ours,
        format!("add g\n\n(cherry picked from commit {picked})\n\n")
    );
}

#[test]
fn without_record_origin_the_message_stays_as_it_was() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        picked = commit_file(dir, "g.txt", "g\n", "add g");
    });

    pick_with(&repo, &picked, PickOptions::default());

    assert!(!message_of(dir.path(), "HEAD").contains("cherry picked from"));
}

#[test]
fn the_line_joins_a_trailer_block_as_git_puts_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        write_file(dir, "g.txt", "g\n");
        git_ok(dir, &["add", "g.txt"]);
        git_ok(
            dir,
            &[
                "commit",
                "-q",
                "-m",
                "add g",
                "-m",
                "The body.",
                "-m",
                "Signed-off-by: A U Thor <author@example.com>",
            ],
        );
        picked = rev_parse(dir, "HEAD");
    });
    let (git_dir, _git_repo) = twin(dir.path());

    pick_with(&repo, &picked, RECORD);

    git_ok(git_dir.path(), &["cherry-pick", "-x", "side"]);
    let ours = message_of(dir.path(), "HEAD");
    assert_eq!(ours, message_of(git_dir.path(), "HEAD"));
    assert!(
        ours.ends_with(&format!(
            "Signed-off-by: A U Thor <author@example.com>\n(cherry picked from commit {picked})\n\n"
        )),
        "{ours:?}"
    );
}

#[test]
fn a_root_commit_gets_the_line_too_as_git_adds_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let output = test_support::git(dir.path(), &["symbolic-ref", "--short", "HEAD"]);
    let default_branch = String::from_utf8(output.stdout).unwrap().trim().to_string();
    git_ok(dir.path(), &["checkout", "-q", "--orphan", "other"]);
    git_ok(dir.path(), &["rm", "-q", "-rf", "."]);
    let picked = commit_file(dir.path(), "g.txt", "g\n", "other root");
    git_ok(dir.path(), &["checkout", "-q", &default_branch]);
    let (git_dir, _git_repo) = twin(dir.path());

    pick_with(&repo, &picked, RECORD);

    git_ok(git_dir.path(), &["cherry-pick", "-x", "other"]);
    assert_eq!(
        message_of(dir.path(), "HEAD"),
        message_of(git_dir.path(), "HEAD")
    );
    assert!(message_of(dir.path(), "HEAD").contains(&picked));
}

#[test]
fn every_step_of_a_sequence_records_its_origin_as_git_cherry_pick_x_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut ids = Vec::new();
    with_side(dir.path(), |dir| {
        ids.push(commit_file(dir, "g.txt", "g\n", "add g"));
        ids.push(commit_file(dir, "h.txt", "h\n", "add h"));
    });
    let (git_dir, _git_repo) = twin(dir.path());

    let run = cherry_pick_many_with(&repo, &ids, RECORD, HookOptions::default());

    assert!(
        matches!(
            run.outcome,
            Ok(SequenceOutcome::Completed { applied: 2, .. })
        ),
        "{:?}",
        run.outcome
    );
    git_ok(git_dir.path(), &["cherry-pick", "-x", &ids[0], &ids[1]]);
    for revision in ["HEAD~1", "HEAD"] {
        assert_eq!(
            message_of(dir.path(), revision),
            message_of(git_dir.path(), revision),
            "{revision}"
        );
    }
    assert!(message_of(dir.path(), "HEAD").contains(&ids[1]));
}

/// main changes `f.txt`'s second line to "main"; side's commit `conflicting` to "side".
fn conflicting_side(dir: &Path) -> String {
    let mut picked = String::new();
    with_side(dir, |dir| {
        picked = commit_file(dir, "f.txt", "1\nside\n3\n", "side change");
    });
    commit_file(dir, "f.txt", "1\nmain\n3\n", "main change");
    picked
}

#[test]
fn a_conflicted_pick_keeps_the_line_for_the_commit_that_concludes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let picked = conflicting_side(dir.path());
    let (git_dir, _git_repo) = twin(dir.path());

    let outcome = pick_with(&repo, &picked, RECORD);

    assert!(
        matches!(outcome, PickOutcome::Conflicted { .. }),
        "{outcome:?}"
    );
    let message = merge_msg(dir.path()).expect("MERGE_MSG");
    assert!(
        message.starts_with(&format!(
            "side change\n\n(cherry picked from commit {picked})\n"
        )),
        "{message:?}"
    );
    // Resolved the same way in both; the concluding commit takes MERGE_MSG.
    let output = test_support::git(git_dir.path(), &["cherry-pick", "-x", "side"]);
    assert!(!output.status.success(), "{output:?}");
    for workdir in [dir.path(), git_dir.path()] {
        write_file(workdir, "f.txt", "1\nresolved\n3\n");
        git_ok(workdir, &["add", "f.txt"]);
    }
    let mut repo = Repository::open(dir.path()).unwrap();
    git_core::commit::commit(&mut repo, &message, HookOptions::default()).unwrap();
    git_ok(git_dir.path(), &["commit", "--no-edit"]);
    assert_eq!(
        message_of(dir.path(), "HEAD"),
        message_of(git_dir.path(), "HEAD")
    );
}

#[test]
fn continue_records_the_origin_of_the_paused_step_and_the_ones_after_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let conflicting = conflicting_side(dir.path());
    git_ok(dir.path(), &["checkout", "-q", "side"]);
    let clean = commit_file(dir.path(), "g.txt", "g\n", "add g");
    git_ok(dir.path(), &["checkout", "-q", "-"]);
    let ids = vec![conflicting.clone(), clean.clone()];

    let run = cherry_pick_many_with(&repo, &ids, RECORD, HookOptions::default());
    assert!(
        matches!(run.outcome, Ok(SequenceOutcome::Conflicted { .. })),
        "{:?}",
        run.outcome
    );
    let state = run.state.expect("a stopped sequence");
    assert!(state.record_origin);
    write_file(dir.path(), "f.txt", "1\nresolved\n3\n");
    git_ok(dir.path(), &["add", "f.txt"]);
    let run = continue_sequence(&repo, state, HookOptions::default());

    assert!(
        matches!(run.outcome, Ok(SequenceOutcome::Completed { .. })),
        "{:?}",
        run.outcome
    );
    assert!(message_of(dir.path(), "HEAD~1")
        .contains(&format!("(cherry picked from commit {conflicting})")));
    assert!(
        message_of(dir.path(), "HEAD").contains(&format!("(cherry picked from commit {clean})"))
    );
}

#[test]
fn a_stored_sequence_keeps_its_record_origin() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let conflicting = conflicting_side(dir.path());
    let run = cherry_pick_many_with(&repo, &[conflicting], RECORD, HookOptions::default());
    let state = run.state.expect("a stopped sequence");

    let bytes = git_core::sequence_file::encode(&state).unwrap();
    let loaded = git_core::sequence_file::decode(&bytes, &repo).unwrap();

    assert!(loaded.record_origin);
    assert_eq!(loaded, state);
}

#[test]
fn without_committing_stages_the_change_and_keeps_head_as_git_cherry_pick_n() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        picked = commit_file(dir, "g.txt", "g\n", "add g");
    });
    let before = head_id(&repo);
    let (git_dir, _git_repo) = twin(dir.path());

    let outcome = apply_without_commit(
        &repo,
        SequenceKind::CherryPick,
        std::slice::from_ref(&picked),
        None,
        false,
    )
    .unwrap();

    assert_eq!(outcome, StagedOutcome::Staged);
    assert_eq!(head_id(&repo), before);
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    assert!(!dir.path().join(".git/CHERRY_PICK_HEAD").exists());
    assert_eq!(
        repo.status_file(Path::new("g.txt")).unwrap(),
        git2::Status::INDEX_NEW
    );
    git_ok(git_dir.path(), &["cherry-pick", "-n", "side"]);
    assert_eq!(index_tree(dir.path()), index_tree(git_dir.path()));
    assert_eq!(merge_msg(dir.path()), merge_msg(git_dir.path()));
    assert_eq!(merge_msg(dir.path()).as_deref(), Some("add g\n"));
}

#[test]
fn without_committing_and_recording_the_origin_merge_msg_has_gits_line() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        picked = commit_file(dir, "g.txt", "g\n", "add g");
    });
    let (git_dir, _git_repo) = twin(dir.path());

    apply_without_commit(
        &repo,
        SequenceKind::CherryPick,
        std::slice::from_ref(&picked),
        None,
        true,
    )
    .unwrap();

    git_ok(git_dir.path(), &["cherry-pick", "-n", "-x", "side"]);
    assert_eq!(merge_msg(dir.path()), merge_msg(git_dir.path()));
}

#[test]
fn several_picks_without_committing_combine_oldest_first_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut ids = Vec::new();
    with_side(dir.path(), |dir| {
        ids.push(commit_file(dir, "g.txt", "g\n", "add g"));
        ids.push(commit_file(dir, "g.txt", "g\ng2\n", "extend g"));
        ids.push(commit_file(dir, "f.txt", "1\n2\n3\n4\n", "extend f"));
    });
    let before = head_id(&repo);
    let (git_dir, _git_repo) = twin(dir.path());

    let outcome = apply_without_commit(&repo, SequenceKind::CherryPick, &ids, None, false).unwrap();

    assert_eq!(outcome, StagedOutcome::Staged);
    assert_eq!(head_id(&repo), before);
    let mut args = vec!["cherry-pick", "-n"];
    args.extend(ids.iter().map(String::as_str));
    git_ok(git_dir.path(), &args);
    assert_eq!(index_tree(dir.path()), index_tree(git_dir.path()));
    assert_eq!(merge_msg(dir.path()), merge_msg(git_dir.path()));
    assert_eq!(common::read(dir.path(), "g.txt"), "g\ng2\n");
}

#[test]
fn several_reverts_without_committing_combine_newest_first_and_leave_no_revert() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let ids = vec![
        commit_file(dir.path(), "g.txt", "g\n", "add g"),
        commit_file(dir.path(), "g.txt", "g\ng2\n", "extend g"),
        commit_file(dir.path(), "f.txt", "1\n2\n3\n4\n", "extend f"),
    ];
    let before = head_id(&repo);
    let (git_dir, _git_repo) = twin(dir.path());

    let outcome = apply_without_commit(&repo, SequenceKind::Revert, &ids, None, true).unwrap();

    assert_eq!(outcome, StagedOutcome::Staged);
    assert_eq!(head_id(&repo), before);
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    assert!(!dir.path().join(".git/REVERT_HEAD").exists());
    git_ok(git_dir.path(), &["revert", "-n", "HEAD~3..HEAD"]);
    assert_eq!(index_tree(dir.path()), index_tree(git_dir.path()));
    // The last revert's message, without a `-x` line (git's `-x` is cherry-pick only).
    assert_eq!(merge_msg(dir.path()), merge_msg(git_dir.path()));
    assert!(!merge_msg(dir.path()).unwrap().contains("cherry picked"));
    assert!(!dir.path().join("g.txt").exists());
}

#[test]
fn staged_changes_are_refused_without_committing_too() {
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        picked = commit_file(dir, "g.txt", "g\n", "add g");
    });
    write_file(dir.path(), "f.txt", "staged\n");
    git_ok(dir.path(), &["add", "f.txt"]);

    let error =
        apply_without_commit(&repo, SequenceKind::CherryPick, &[picked], None, false).unwrap_err();

    assert!(matches!(error, PickError::DirtyIndex), "{error:?}");
    assert!(!dir.path().join("g.txt").exists());
    assert_eq!(merge_msg(dir.path()), None);
}

#[test]
fn an_unstaged_edit_in_the_way_is_refused_and_kept() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        picked = commit_file(dir, "f.txt", "1\nside\n3\n", "side change");
    });
    let before_index = index_tree(dir.path());
    write_file(dir.path(), "f.txt", "1\n2\n3\nlocal\n");

    let result = apply_without_commit(&repo, SequenceKind::CherryPick, &[picked], None, false);

    assert!(result.is_err(), "{result:?}");
    assert_eq!(common::read(dir.path(), "f.txt"), "1\n2\n3\nlocal\n");
    assert_eq!(index_tree(dir.path()), before_index);
    assert_eq!(merge_msg(dir.path()), None);
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
}

#[test]
fn a_conflict_stops_at_that_commit_without_a_pick_in_progress() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut ids = Vec::new();
    with_side(dir.path(), |dir| {
        ids.push(commit_file(dir, "g.txt", "g\n", "add g"));
        ids.push(commit_file(dir, "f.txt", "1\nside\n3\n", "side change"));
        ids.push(commit_file(dir, "h.txt", "h\n", "add h"));
    });
    commit_file(dir.path(), "f.txt", "1\nmain\n3\n", "main change");
    let before = head_id(&repo);

    let outcome = apply_without_commit(&repo, SequenceKind::CherryPick, &ids, None, false).unwrap();

    assert_eq!(
        outcome,
        StagedOutcome::Conflicted {
            files: vec!["f.txt".to_string()],
            conflicted_commit: ids[1].clone(),
            not_applied: vec![ids[2].clone()],
        }
    );
    assert_eq!(head_id(&repo), before);
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    assert!(!dir.path().join(".git/CHERRY_PICK_HEAD").exists());
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    assert!(index.has_conflicts());
    assert_eq!(
        repo.status_file(Path::new("g.txt")).unwrap(),
        git2::Status::INDEX_NEW
    );
    assert!(!dir.path().join("h.txt").exists());
    assert!(common::read(dir.path(), "f.txt").contains("<<<<<<<"));
    assert!(merge_msg(dir.path()).unwrap().starts_with("side change\n"));
    // git's list of the conflicts after one blank line, as `git cherry-pick -n` writes it.
    assert_eq!(
        merge_msg(dir.path()).as_deref(),
        Some("side change\n\n# Conflicts:\n#\tf.txt\n")
    );
}

#[test]
fn an_empty_result_is_refused_and_leaves_nothing_behind() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        picked = commit_file(dir, "g.txt", "g\n", "add g");
    });
    commit_file(dir.path(), "g.txt", "g\n", "add g here too");
    let before_index = index_tree(dir.path());

    let error =
        apply_without_commit(&repo, SequenceKind::CherryPick, &[picked], None, false).unwrap_err();

    assert!(matches!(error, PickError::EmptyResult), "{error:?}");
    assert_eq!(merge_msg(dir.path()), None);
    assert_eq!(index_tree(dir.path()), before_index);
}

/// A merge commit on `side` that brings in `topic`'s `t.txt`; returns its id.
fn merge_commit(dir: &Path) -> String {
    let base = rev_parse(dir, "HEAD");
    let output = test_support::git(dir, &["symbolic-ref", "--short", "HEAD"]);
    let default_branch = String::from_utf8(output.stdout).unwrap().trim().to_string();
    git_ok(dir, &["checkout", "-q", "-b", "topic"]);
    commit_file(dir, "t.txt", "t\n", "add t");
    git_ok(dir, &["checkout", "-q", "-b", "side", &base]);
    commit_file(dir, "s.txt", "s\n", "add s");
    git_ok(
        dir,
        &["merge", "-q", "--no-ff", "-m", "Merge topic", "topic"],
    );
    let merge = rev_parse(dir, "HEAD");
    // By name: `-` would name `topic` here.
    git_ok(dir, &["checkout", "-q", &default_branch]);
    merge
}

#[test]
fn a_merge_commit_needs_a_parent_and_applies_against_it_as_git_cherry_pick_n_m() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let merge = merge_commit(dir.path());
    let (git_dir, _git_repo) = twin(dir.path());

    let refused = apply_without_commit(
        &repo,
        SequenceKind::CherryPick,
        std::slice::from_ref(&merge),
        None,
        false,
    )
    .unwrap_err();
    assert!(
        matches!(refused, PickError::MainlineRequired),
        "{refused:?}"
    );

    let outcome = apply_without_commit(
        &repo,
        SequenceKind::CherryPick,
        std::slice::from_ref(&merge),
        Some(1),
        false,
    )
    .unwrap();

    assert_eq!(outcome, StagedOutcome::Staged);
    git_ok(git_dir.path(), &["cherry-pick", "-n", "-m", "1", &merge]);
    assert_eq!(index_tree(dir.path()), index_tree(git_dir.path()));
    assert_eq!(merge_msg(dir.path()), merge_msg(git_dir.path()));
}

#[test]
fn a_merge_commit_among_several_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let merge = merge_commit(dir.path());
    git_ok(dir.path(), &["checkout", "-q", "side"]);
    let after = commit_file(dir.path(), "u.txt", "u\n", "add u");
    git_ok(dir.path(), &["checkout", "-q", "-"]);

    let error = apply_without_commit(
        &repo,
        SequenceKind::CherryPick,
        &[merge, after],
        None,
        false,
    )
    .unwrap_err();

    assert!(matches!(error, PickError::MainlineRequired), "{error:?}");
    assert_eq!(merge_msg(dir.path()), None);
}

#[test]
fn nothing_selected_is_refused() {
    let (_dir, repo) = base_repo();

    let error = apply_without_commit(&repo, SequenceKind::Revert, &[], None, false).unwrap_err();

    assert!(matches!(error, PickError::NothingSelected), "{error:?}");
}

#[test]
fn committing_the_staged_change_clears_merge_msg_and_makes_an_ordinary_commit_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = base_repo();
    let mut picked = String::new();
    with_side(dir.path(), |dir| {
        picked = commit_file(dir, "g.txt", "g\n", "add g");
    });
    let before = head_id(&repo);
    apply_without_commit(&repo, SequenceKind::CherryPick, &[picked], None, false).unwrap();
    let (git_dir, _git_repo) = twin(dir.path());
    let message = merge_msg(dir.path()).unwrap();
    drop(repo);
    let mut repo = Repository::open(dir.path()).unwrap();

    git_core::commit::commit(&mut repo, &message, HookOptions::default()).unwrap();

    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.parent_ids().collect::<Vec<_>>(), vec![before]);
    assert_eq!(merge_msg(dir.path()), None);
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    git_ok(git_dir.path(), &["commit", "--no-edit"]);
    assert_eq!(merge_msg(git_dir.path()), None);
    assert_eq!(
        message_of(dir.path(), "HEAD"),
        message_of(git_dir.path(), "HEAD")
    );
}
