//! Whole-hunk stage, unstage and discard act on the hunk as it was shown (#1494): a file that
//! changed since is refused with `HunkNotFound`, and nothing changes.
mod common;

use common::{init_repo, write_file};
use git_core::commit::commit;
use git_core::diff::{working_diff, DiffHunk, DiffOptions};
use git_core::stage::{
    discard_shown_hunk, stage_file, stage_shown_hunk, unstage_shown_hunk, StageError,
};

fn shown(hunk: &DiffHunk) -> Vec<String> {
    hunk.lines.iter().map(|line| line.content.clone()).collect()
}

/// A repository with `f` committed as `a b c d` and edited to `A b c d` in the work tree.
fn edited() -> (tempfile::TempDir, git2::Repository) {
    let (dir, mut repo) = init_repo();
    write_file(dir.path(), "f", "a\nb\nc\nd\n");
    stage_file(&repo, "f").unwrap();
    commit(&mut repo, "init", git_core::hooks::HookOptions::default()).unwrap();
    write_file(dir.path(), "f", "A\nb\nc\nd\n");
    (dir, repo)
}

fn staged_text(repo: &git2::Repository) -> String {
    let index = repo.index().unwrap();
    let entry = index.get_path(std::path::Path::new("f"), 0).unwrap();
    String::from_utf8(repo.find_blob(entry.id).unwrap().content().to_vec()).unwrap()
}

#[test]
fn staging_a_hunk_as_shown_stages_it() {
    let (_dir, repo) = edited();
    let hunks = working_diff(&repo, "f", false, &DiffOptions::default()).unwrap();

    let h = &hunks[0];
    stage_shown_hunk(
        &repo,
        "f",
        h.old_start,
        h.new_start,
        common::hunk_ctx(3),
        &shown(h),
    )
    .unwrap();

    assert_eq!(staged_text(&repo), "A\nb\nc\nd\n");
}

#[test]
fn staging_a_hunk_whose_file_changed_since_it_was_shown_is_refused() {
    let (dir, repo) = edited();
    let hunks = working_diff(&repo, "f", false, &DiffOptions::default()).unwrap();
    write_file(dir.path(), "f", "A\ntoken=SECRET\nb\nc\nd\n");

    let h = &hunks[0];
    let result = stage_shown_hunk(
        &repo,
        "f",
        h.old_start,
        h.new_start,
        common::hunk_ctx(3),
        &shown(h),
    );

    assert!(
        matches!(result, Err(StageError::HunkNotFound)),
        "{result:?}"
    );
    assert_eq!(staged_text(&repo), "a\nb\nc\nd\n");
}

#[test]
fn unstaging_a_hunk_whose_staged_side_changed_since_it_was_shown_is_refused() {
    let (dir, repo) = edited();
    stage_file(&repo, "f").unwrap();
    let hunks = working_diff(&repo, "f", true, &DiffOptions::default()).unwrap();
    write_file(dir.path(), "f", "A\ntoken=SECRET\nb\nc\nd\n");
    stage_file(&repo, "f").unwrap();

    let h = &hunks[0];
    let result = unstage_shown_hunk(
        &repo,
        "f",
        h.old_start,
        h.new_start,
        common::hunk_ctx(3),
        &shown(h),
    );

    assert!(
        matches!(result, Err(StageError::HunkNotFound)),
        "{result:?}"
    );
    assert_eq!(staged_text(&repo), "A\ntoken=SECRET\nb\nc\nd\n");
}

#[test]
fn unstaging_a_hunk_as_shown_unstages_it() {
    let (_dir, repo) = edited();
    stage_file(&repo, "f").unwrap();
    let hunks = working_diff(&repo, "f", true, &DiffOptions::default()).unwrap();

    let h = &hunks[0];
    unstage_shown_hunk(
        &repo,
        "f",
        h.old_start,
        h.new_start,
        common::hunk_ctx(3),
        &shown(h),
    )
    .unwrap();

    assert_eq!(staged_text(&repo), "a\nb\nc\nd\n");
}

#[test]
fn discarding_a_hunk_whose_file_changed_since_it_was_shown_is_refused() {
    let (dir, repo) = edited();
    let hunks = working_diff(&repo, "f", false, &DiffOptions::default()).unwrap();
    write_file(dir.path(), "f", "A\nunseen edit\nb\nc\nd\n");

    let h = &hunks[0];
    let result = discard_shown_hunk(
        &repo,
        "f",
        h.old_start,
        h.new_start,
        common::hunk_ctx(3),
        &shown(h),
    );

    assert!(
        matches!(result, Err(StageError::HunkNotFound)),
        "{result:?}"
    );
    let on_disk = std::fs::read_to_string(dir.path().join("f")).unwrap();
    assert_eq!(on_disk, "A\nunseen edit\nb\nc\nd\n");
}

#[test]
fn discarding_a_hunk_as_shown_reverts_it() {
    let (dir, repo) = edited();
    let hunks = working_diff(&repo, "f", false, &DiffOptions::default()).unwrap();

    let h = &hunks[0];
    discard_shown_hunk(
        &repo,
        "f",
        h.old_start,
        h.new_start,
        common::hunk_ctx(3),
        &shown(h),
    )
    .unwrap();

    let on_disk = std::fs::read_to_string(dir.path().join("f")).unwrap();
    assert_eq!(on_disk, "a\nb\nc\nd\n");
}
