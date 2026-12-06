//! #1320: stash selected lines or hunks of a tracked file's unstaged changes, compared with
//! `git stash push -p`.
mod common;

use std::io::Write;
use std::path::Path;

use common::{commit_all, git_ok, init_repo, read, twin, write_file};
use git2::Repository;
use git_core::diff::{working_diff, DiffHunk, DiffLineOrigin, DiffOptions};
use git_core::stash::{pop_stash, stash_lines, LineStash, StashApplyOutcome, StashError};

fn lines(range: std::ops::Range<u32>) -> String {
    range.map(|i| format!("line {i}\n")).collect()
}

fn hunks(repo: &Repository, path: &str) -> Vec<DiffHunk> {
    let opts = DiffOptions {
        ignore_whitespace: false,
        context_lines: 3,
        algorithm: git_core::diff::DiffAlgorithm::Default,
        max_file_bytes: None,
    };
    working_diff(repo, path, false, &opts).unwrap()
}

fn changed(hunk: &DiffHunk) -> Vec<u32> {
    (0..hunk.lines.len() as u32)
        .filter(|&i| hunk.lines[i as usize].origin != DiffLineOrigin::Context)
        .collect()
}

fn shown(hunk: &DiffHunk) -> Vec<String> {
    hunk.lines.iter().map(|l| l.content.clone()).collect()
}

/// Stashes `indices` of `hunk` in `path`, as the diff pane would send them.
fn stash(
    repo: &Repository,
    path: &str,
    hunk: &DiffHunk,
    indices: &[u32],
    message: Option<&str>,
) -> Result<(), StashError> {
    let expected = shown(hunk);
    stash_lines(
        repo,
        &LineStash {
            path,
            old_start: hunk.old_start,
            new_start: hunk.new_start,
            hunk: common::hunk_ctx(3),
            line_indices: indices,
            expected_lines: &expected,
            message,
        },
    )
}

fn rev_parse(dir: &Path, spec: &str) -> String {
    let output = test_support::git(dir, &["rev-parse", spec]);
    assert!(output.status.success(), "{spec}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn git_text(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn stash_count(repo: &Repository) -> usize {
    repo.reflog("refs/stash").map(|log| log.len()).unwrap_or(0)
}

/// `f.txt` with 30 lines committed, then lines 5 and 25 changed in the working tree.
fn two_unstaged_hunks() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", &lines(0..30));
    write_file(dir.path(), "other.txt", "other\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "f.txt", &two_changes());
    write_file(dir.path(), "other.txt", "other\nchanged\n");
    (dir, repo)
}

fn two_changes() -> String {
    lines(0..30)
        .replace("line 5\n", "line five\n")
        .replace("line 25\n", "line twenty-five\n")
}

#[test]
fn stashing_a_hunk_matches_git_stash_push_p() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = two_unstaged_hunks();
    let (twin_dir, _twin) = twin(dir.path());
    let first = &hunks(&repo, "f.txt")[0];

    stash(&repo, "f.txt", first, &changed(first), Some("first")).unwrap();

    let mut child = test_support::git_command(twin_dir.path())
        .args(["stash", "push", "-p", "-m", "first", "--", "f.txt"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"y\nn\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");

    for spec in ["stash^{tree}", "stash^2^{tree}", "stash^1", "HEAD^{tree}"] {
        assert_eq!(
            rev_parse(dir.path(), spec),
            rev_parse(twin_dir.path(), spec),
            "{spec}"
        );
    }
    assert_eq!(
        git_text(dir.path(), &["rev-list", "--parents", "-n", "1", "stash"])
            .split_whitespace()
            .count(),
        3
    );
    assert_eq!(
        git_text(dir.path(), &["log", "-g", "--format=%gs", "refs/stash"]),
        git_text(
            twin_dir.path(),
            &["log", "-g", "--format=%gs", "refs/stash"]
        )
    );
    assert_eq!(
        git_text(dir.path(), &["stash", "show", "-p"]),
        git_text(twin_dir.path(), &["stash", "show", "-p"])
    );
    assert_eq!(read(dir.path(), "f.txt"), read(twin_dir.path(), "f.txt"));
    assert_eq!(
        git_text(dir.path(), &["write-tree"]),
        git_text(twin_dir.path(), &["write-tree"])
    );
    // The other file's change stays where it was.
    assert_eq!(read(dir.path(), "other.txt"), "other\nchanged\n");
}

#[test]
fn stashing_selected_lines_keeps_the_others_in_the_working_tree() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "1\n2\n3\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "f.txt", "1\nA\nB\n2\n3\n");
    let hunk = &hunks(&repo, "f.txt")[0];
    let a = hunk.lines.iter().position(|l| l.content == "A\n").unwrap() as u32;

    stash(&repo, "f.txt", hunk, &[a], Some("just A")).unwrap();

    assert_eq!(read(dir.path(), "f.txt"), "1\nB\n2\n3\n");
    assert_eq!(
        git_text(dir.path(), &["show", "stash:f.txt"]),
        "1\nA\n2\n3\n"
    );
    assert_eq!(git_text(dir.path(), &["show", ":f.txt"]), "1\n2\n3\n");
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    assert_eq!(
        git_text(dir.path(), &["log", "-g", "--format=%gs", "refs/stash"]),
        format!("On {branch}: just A\n")
    );
}

#[test]
fn without_a_message_the_stash_is_named_like_git_names_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = two_unstaged_hunks();
    let first = &hunks(&repo, "f.txt")[0];
    let short = git_text(dir.path(), &["rev-parse", "--short", "HEAD"]);
    let short = short.trim();
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();

    stash(&repo, "f.txt", first, &changed(first), Some("  ")).unwrap();

    assert_eq!(
        git_text(dir.path(), &["log", "-g", "--format=%gs", "refs/stash"]),
        format!("WIP on {branch}: {short} base\n")
    );
}

#[test]
fn pop_brings_the_stashed_hunk_back() {
    let (dir, mut repo) = two_unstaged_hunks();
    let second = &hunks(&repo, "f.txt")[1];

    stash(&repo, "f.txt", second, &changed(second), None).unwrap();
    assert_eq!(
        read(dir.path(), "f.txt"),
        lines(0..30).replace("line 5\n", "line five\n")
    );
    // The change left in the file goes first: the pop refuses over it, as git's does (below).
    write_file(dir.path(), "f.txt", &lines(0..30));

    let outcome = pop_stash(&mut repo, 0, None, false).unwrap();
    assert_eq!(outcome, StashApplyOutcome::Applied);
    assert_eq!(
        read(dir.path(), "f.txt"),
        lines(0..30).replace("line 25\n", "line twenty-five\n")
    );
    assert_eq!(stash_count(&repo), 0);
}

#[test]
fn pop_over_the_changes_left_in_the_file_is_refused_as_by_the_cli() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = two_unstaged_hunks();
    let second = &hunks(&repo, "f.txt")[1];
    stash(&repo, "f.txt", second, &changed(second), None).unwrap();
    let (twin_dir, _twin) = twin(dir.path());

    let result = pop_stash(&mut repo, 0, None, false);

    assert!(
        matches!(result, Err(StashError::WouldOverwrite)),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 1);
    assert_eq!(
        read(dir.path(), "f.txt"),
        lines(0..30).replace("line 5\n", "line five\n")
    );
    let cli_pop = test_support::git(twin_dir.path(), &["stash", "pop"]);
    assert!(!cli_pop.status.success(), "{cli_pop:?}");
    assert_eq!(read(twin_dir.path(), "f.txt"), read(dir.path(), "f.txt"));
}

#[test]
fn staged_changes_stay_staged_and_the_stash_holds_them_under_the_selection() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", &lines(0..30));
    commit_all(&repo, "base");
    let staged = lines(0..30).replace("line 5\n", "line five\n");
    write_file(dir.path(), "f.txt", &staged);
    git_ok(dir.path(), &["add", "f.txt"]);
    let index_tree = git_text(dir.path(), &["write-tree"]);
    write_file(dir.path(), "f.txt", &two_changes());
    let hunk = &hunks(&repo, "f.txt")[0];

    stash(&repo, "f.txt", hunk, &changed(hunk), None).unwrap();

    assert_eq!(git_text(dir.path(), &["write-tree"]), index_tree);
    assert_eq!(read(dir.path(), "f.txt"), staged);
    assert_eq!(
        git_text(dir.path(), &["show", "stash:f.txt"]),
        two_changes()
    );
    assert_eq!(git_text(dir.path(), &["show", "stash^2:f.txt"]), staged);
}

#[test]
fn the_stash_commits_carry_the_configured_identity() {
    let (_dir, repo) = two_unstaged_hunks();
    let first = &hunks(&repo, "f.txt")[0];

    stash(&repo, "f.txt", first, &changed(first), None).unwrap();

    let commit = repo
        .revparse_single("refs/stash")
        .unwrap()
        .peel_to_commit()
        .unwrap();
    assert_eq!(commit.author().email().unwrap(), "test@example.com");
    assert_eq!(commit.committer().name().unwrap(), "Test User");
}

#[test]
fn an_untracked_file_is_refused() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "new.txt", "one\ntwo\n");
    let hunk = &hunks(&repo, "new.txt")[0];

    let result = stash(&repo, "new.txt", hunk, &changed(hunk), None);

    assert!(
        matches!(&result, Err(StashError::WholeFileOnly { path, .. }) if path == "new.txt"),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 0);
    assert_eq!(read(dir.path(), "new.txt"), "one\ntwo\n");
}

#[test]
fn a_deleted_file_is_refused() {
    let (dir, repo) = two_unstaged_hunks();
    std::fs::remove_file(dir.path().join("other.txt")).unwrap();
    let hunk = &hunks(&repo, "other.txt")[0];

    let result = stash(&repo, "other.txt", hunk, &changed(hunk), None);

    assert!(
        matches!(&result, Err(StashError::WholeFileOnly { path, .. }) if path == "other.txt"),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 0);
}

#[test]
fn a_hunk_edited_since_it_was_shown_changes_nothing() {
    let (dir, repo) = two_unstaged_hunks();
    let first = hunks(&repo, "f.txt")[0].clone();
    let edited = two_changes().replace("line five\n", "line FIVE\n");
    write_file(dir.path(), "f.txt", &edited);

    let result = stash(&repo, "f.txt", &first, &changed(&first), None);

    assert!(matches!(result, Err(StashError::HunkChanged)), "{result:?}");
    assert_eq!(stash_count(&repo), 0);
    assert_eq!(read(dir.path(), "f.txt"), edited);
}

#[test]
fn a_hunk_that_is_gone_changes_nothing() {
    let (dir, repo) = two_unstaged_hunks();
    let first = hunks(&repo, "f.txt")[0].clone();
    write_file(dir.path(), "f.txt", &lines(0..30));

    let result = stash(&repo, "f.txt", &first, &changed(&first), None);

    assert!(matches!(result, Err(StashError::HunkChanged)), "{result:?}");
    assert_eq!(stash_count(&repo), 0);
}

#[test]
fn an_empty_selection_changes_nothing() {
    let (dir, repo) = two_unstaged_hunks();
    let first = &hunks(&repo, "f.txt")[0];

    let result = stash(&repo, "f.txt", first, &[], None);

    assert!(
        matches!(result, Err(StashError::LinesNotApplicable)),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 0);
    assert_eq!(read(dir.path(), "f.txt"), two_changes());
}

#[test]
fn an_index_with_conflicts_is_refused() {
    let (dir, repo) = two_unstaged_hunks();
    let first = hunks(&repo, "f.txt")[0].clone();
    let mut index = repo.index().unwrap();
    let entry = index.get_path(Path::new("other.txt"), 0).unwrap();
    index.remove_path(Path::new("other.txt")).unwrap();
    for stage in 1..=3u16 {
        let conflicted = git2::IndexEntry {
            ctime: entry.ctime,
            mtime: entry.mtime,
            dev: entry.dev,
            ino: entry.ino,
            mode: entry.mode,
            uid: entry.uid,
            gid: entry.gid,
            file_size: entry.file_size,
            id: entry.id,
            flags: (entry.flags & !0x3000) | (stage << 12),
            flags_extended: entry.flags_extended,
            path: entry.path.clone(),
        };
        index.add(&conflicted).unwrap();
    }
    index.write().unwrap();

    let result = stash(&repo, "f.txt", &first, &changed(&first), None);

    assert!(
        matches!(result, Err(StashError::ConflictsBeforeStash)),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 0);
    assert_eq!(read(dir.path(), "f.txt"), two_changes());
}

#[cfg(unix)]
#[test]
fn a_file_below_a_linked_folder_is_refused() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "d/f.txt", "1\n2\n3\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "d/f.txt", "1\nA\n2\n3\n");
    let hunk = hunks(&repo, "d/f.txt")[0].clone();
    let outside = common::outside_dir();
    std::fs::write(outside.path().join("f.txt"), "1\nA\n2\n3\n").unwrap();
    std::fs::rename(dir.path().join("d"), dir.path().join("d-moved")).unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("d")).unwrap();

    let result = stash(&repo, "d/f.txt", &hunk, &changed(&hunk), None);

    assert!(
        matches!(&result, Err(StashError::BeyondSymlink(path)) if path == "d/f.txt"),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 0);
    assert_eq!(
        std::fs::read_to_string(outside.path().join("f.txt")).unwrap(),
        "1\nA\n2\n3\n"
    );
}

fn refused_whole(result: &Result<(), StashError>, expected: &str, reason: &str) -> bool {
    matches!(result, Err(StashError::WholeFileOnly { path, why }) if path == expected && *why == reason)
}

#[cfg(unix)]
#[test]
fn a_retargeted_symbolic_link_is_refused() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    std::os::unix::fs::symlink("a.txt", dir.path().join("l")).unwrap();
    commit_all(&repo, "base");
    std::fs::remove_file(dir.path().join("l")).unwrap();
    std::os::unix::fs::symlink("b.txt", dir.path().join("l")).unwrap();
    let hunk = hunks(&repo, "l")[0].clone();

    let result = stash(&repo, "l", &hunk, &changed(&hunk), None);

    assert!(
        refused_whole(&result, "l", "is a symbolic link"),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 0);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_replaced_by_a_file_is_refused() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    std::os::unix::fs::symlink("a.txt", dir.path().join("l")).unwrap();
    commit_all(&repo, "base");
    std::fs::remove_file(dir.path().join("l")).unwrap();
    write_file(dir.path(), "l", "a.txt\nmore\n");
    let hunk = hunks(&repo, "l")[0].clone();

    let result = stash(&repo, "l", &hunk, &changed(&hunk), None);

    assert!(
        refused_whole(&result, "l", "is a symbolic link"),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 0);
    assert_eq!(read(dir.path(), "l"), "a.txt\nmore\n");
}

#[cfg(unix)]
#[test]
fn a_file_replaced_by_a_symbolic_link_is_refused() {
    let (dir, repo) = two_unstaged_hunks();
    let first = hunks(&repo, "f.txt")[0].clone();
    std::fs::remove_file(dir.path().join("f.txt")).unwrap();
    std::os::unix::fs::symlink("other.txt", dir.path().join("f.txt")).unwrap();

    let result = stash(&repo, "f.txt", &first, &changed(&first), None);

    assert!(result.is_err(), "{result:?}");
    assert_eq!(stash_count(&repo), 0);
    assert!(common::is_link(dir.path(), "f.txt"));
}

#[test]
fn a_submodule_entry_is_refused() {
    let (dir, repo) = two_unstaged_hunks();
    let first = hunks(&repo, "f.txt")[0].clone();
    let mut index = repo.index().unwrap();
    let id = common::head_id(&repo);
    index
        .add(&git2::IndexEntry {
            ctime: git2::IndexTime::new(0, 0),
            mtime: git2::IndexTime::new(0, 0),
            dev: 0,
            ino: 0,
            mode: 0o160000,
            uid: 0,
            gid: 0,
            file_size: 0,
            id,
            flags: 3,
            flags_extended: 0,
            path: b"sub".to_vec(),
        })
        .unwrap();
    index.write().unwrap();

    let result = stash(&repo, "sub", &first, &changed(&first), None);

    assert!(
        refused_whole(&result, "sub", "is a submodule"),
        "{result:?}"
    );
    assert_eq!(stash_count(&repo), 0);
    assert_eq!(read(dir.path(), "f.txt"), two_changes());
}
