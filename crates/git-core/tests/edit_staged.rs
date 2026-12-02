//! "Edit staged version…" (#1261): the staged (index) text of a file is read and saved straight
//! into the index as a new blob of the same mode, the working tree untouched, the outcome the
//! same as git's own `git update-index --cacheinfo`. Entries that aren't plain UTF-8 text files
//! with one line ending are refused, and so is a save over a staged version that changed since
//! it was read.

mod common;

use std::path::Path;

use git_core::stage::{read_staged_text, write_staged_text, StageError, STAGED_TEXT_LIMIT};

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn index_bytes(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join(".git/index")).unwrap()
}

/// A repository with `a.txt` committed as "one\ntwo\nthree\n".
fn committed() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    common::write_file(dir.path(), "a.txt", "one\ntwo\nthree\n");
    common::commit_all(&repo, "init");
    (dir, repo)
}

/// What git itself shows for the staged and unstaged state, to compare the app's save with.
fn git_view(dir: &Path) -> [String; 4] {
    [
        git_out(dir, &["ls-files", "-s"]),
        git_out(dir, &["diff", "--cached"]),
        git_out(dir, &["diff"]),
        git_out(dir, &["status", "--porcelain"]),
    ]
}

/// Saves `text` as `path`'s staged version with git's own plumbing.
fn git_cacheinfo(dir: &Path, mode: &str, path: &str, text: &str) {
    let blob_file = dir.join(".git/new-blob");
    std::fs::write(&blob_file, text).unwrap();
    let blob = git_out(dir, &["hash-object", "-w", blob_file.to_str().unwrap()]);
    std::fs::remove_file(&blob_file).unwrap();
    common::git_ok(
        dir,
        &[
            "update-index",
            "--cacheinfo",
            &format!("{mode},{},{path}", blob.trim()),
        ],
    );
}

#[test]
fn reads_the_staged_version_not_the_work_tree() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();
    common::write_file(dir.path(), "a.txt", "one\nTWO\nthree\n");
    common::git_ok(dir.path(), &["add", "a.txt"]);
    common::write_file(dir.path(), "a.txt", "one\nTWO\nthree\nfour\n");

    let text = read_staged_text(&repo, "a.txt").unwrap();

    assert_eq!(text, "one\nTWO\nthree\n");
    assert_eq!(text, git_out(dir.path(), &["cat-file", "-p", ":a.txt"]));
}

#[test]
fn saving_replaces_the_index_blob_as_git_update_index_does_and_leaves_the_work_tree() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();
    common::write_file(dir.path(), "a.txt", "one\nTWO\nthree\n");
    common::git_ok(dir.path(), &["add", "a.txt"]);
    common::write_file(dir.path(), "a.txt", "one\nTWO\nthree\nfour\n");
    let (twin, _twin_repo) = common::twin(dir.path());

    let staged = read_staged_text(&repo, "a.txt").unwrap();
    write_staged_text(&repo, "a.txt", &staged, "zero\none\nTWO\nthree\n").unwrap();
    git_cacheinfo(twin.path(), "100644", "a.txt", "zero\none\nTWO\nthree\n");

    assert_eq!(
        git_out(dir.path(), &["cat-file", "-p", ":a.txt"]),
        "zero\none\nTWO\nthree\n"
    );
    assert_eq!(common::read(dir.path(), "a.txt"), "one\nTWO\nthree\nfour\n");
    assert_eq!(git_view(dir.path()), git_view(twin.path()));
}

#[test]
fn saving_leaves_the_entry_with_no_cached_stat_as_git_update_index_does() {
    if !test_support::require_tool("git") {
        return;
    }
    // Staged by git itself, so the entry has every stat field git keeps (libgit2 leaves `dev` 0).
    let (dir, repo) = common::init_repo();
    common::write_file(dir.path(), "a.txt", "one\ntwo\nthree\n");
    common::git_ok(dir.path(), &["add", "a.txt"]);
    let (twin, _twin_repo) = common::twin(dir.path());
    common::git_ok(twin.path(), &["add", "a.txt"]);

    write_staged_text(&repo, "a.txt", "one\ntwo\nthree\n", "one\n").unwrap();
    git_cacheinfo(twin.path(), "100644", "a.txt", "one\n");

    // `ls-files` doesn't refresh the index: this is the entry as each one wrote it.
    let debug = |dir: &Path| git_out(dir, &["ls-files", "--debug", "a.txt"]);
    assert_eq!(debug(dir.path()), debug(twin.path()));
    assert!(
        debug(dir.path()).contains("size: 0\t"),
        "{}",
        debug(dir.path())
    );
}

#[test]
fn a_same_size_edit_of_a_clean_file_shows_in_git_diff() {
    if !test_support::require_tool("git") {
        return;
    }
    // The index entry's cached stat matches the work tree file: kept, git would take the file
    // as unchanged against the new blob of the same size. The file is an hour old, so the
    // index written by `git status` isn't racily clean (git would then compare by content).
    let (dir, repo) = committed();
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(dir.path().join("a.txt"))
        .unwrap()
        .set_modified(hour_ago)
        .unwrap();
    common::git_ok(dir.path(), &["status"]);

    write_staged_text(&repo, "a.txt", "one\ntwo\nthree\n", "one\ntwo\nthreE\n").unwrap();

    assert_eq!(
        git_out(dir.path(), &["diff", "--name-only"]),
        "a.txt\n",
        "git diff should compare the work tree with the new staged blob"
    );
    assert_eq!(
        git_out(dir.path(), &["diff", "--cached", "--name-only"]),
        "a.txt\n"
    );
    assert_eq!(
        git_out(dir.path(), &["status", "--porcelain"]),
        "MM a.txt\n"
    );
}

#[test]
fn saving_the_work_tree_text_leaves_nothing_unstaged() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();
    common::write_file(dir.path(), "a.txt", "one\ntwo\nthree\nfour\n");

    write_staged_text(
        &repo,
        "a.txt",
        "one\ntwo\nthree\n",
        "one\ntwo\nthree\nfour\n",
    )
    .unwrap();

    assert_eq!(git_out(dir.path(), &["diff"]), "");
    assert_eq!(
        git_out(dir.path(), &["status", "--porcelain"]),
        "M  a.txt\n"
    );
}

#[cfg(unix)]
#[test]
fn saving_keeps_the_executable_mode() {
    use std::os::unix::fs::PermissionsExt;
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    common::write_file(dir.path(), "run.sh", "echo hi\n");
    std::fs::set_permissions(
        dir.path().join("run.sh"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    common::git_ok(dir.path(), &["add", "run.sh"]);
    common::git_ok(dir.path(), &["commit", "-qm", "init"]);
    let (twin, _twin_repo) = common::twin(dir.path());

    write_staged_text(&repo, "run.sh", "echo hi\n", "echo bye\n").unwrap();
    git_cacheinfo(twin.path(), "100755", "run.sh", "echo bye\n");

    assert!(git_out(dir.path(), &["ls-files", "-s"]).starts_with("100755 "));
    assert_eq!(git_view(dir.path()), git_view(twin.path()));
}

#[test]
fn a_crlf_file_is_read_with_lf_and_saved_with_crlf() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    common::write_file(dir.path(), "w.txt", "a\r\nb\r\n");
    common::commit_all(&repo, "init");

    let text = read_staged_text(&repo, "w.txt").unwrap();
    assert_eq!(text, "a\nb\n");
    write_staged_text(&repo, "w.txt", &text, "a\nc\n").unwrap();

    assert_eq!(
        git_out(dir.path(), &["cat-file", "-p", ":w.txt"]),
        "a\r\nc\r\n"
    );
}

#[test]
fn a_crlf_text_saved_into_an_lf_file_keeps_lf() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();

    write_staged_text(&repo, "a.txt", "one\ntwo\nthree\n", "one\r\ntwo\r\n").unwrap();

    assert_eq!(
        git_out(dir.path(), &["cat-file", "-p", ":a.txt"]),
        "one\ntwo\n"
    );
}

#[test]
fn an_empty_staged_file_reads_as_empty_and_saves_with_lf() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    common::write_file(dir.path(), "e.txt", "");
    common::commit_all(&repo, "init");

    assert_eq!(read_staged_text(&repo, "e.txt").unwrap(), "");
    write_staged_text(&repo, "e.txt", "", "x\ny\n").unwrap();

    assert_eq!(git_out(dir.path(), &["cat-file", "-p", ":e.txt"]), "x\ny\n");
}

/// Asserts that reading and saving `path` are both refused with an error `matches` accepts, and
/// that the index file stays byte for byte as it was.
fn assert_refused(
    dir: &Path,
    repo: &git2::Repository,
    path: &str,
    matches: impl Fn(&StageError) -> bool,
) {
    let before = index_bytes(dir);
    let read = read_staged_text(repo, path);
    assert!(
        read.as_ref().is_err_and(&matches),
        "read of {path}: {read:?}"
    );
    let write = write_staged_text(repo, path, "", "new\n");
    assert!(
        write.as_ref().is_err_and(&matches),
        "save of {path}: {write:?}"
    );
    assert_eq!(index_bytes(dir), before, "the index changed");
}

#[test]
fn mixed_line_endings_are_refused() {
    let (dir, repo) = common::init_repo();
    common::write_file(dir.path(), "m.txt", "a\r\nb\n");
    common::write_file(dir.path(), "r.txt", "a\rb\r");
    common::write_file(dir.path(), "cr.txt", "a\r\nb\r");
    common::commit_all(&repo, "init");

    for path in ["m.txt", "r.txt", "cr.txt"] {
        assert_refused(
            dir.path(),
            &repo,
            path,
            |e| matches!(e, StageError::MixedLineEndings(p) if p == path),
        );
    }
}

#[test]
fn a_binary_or_non_utf8_file_is_refused() {
    let (dir, repo) = common::init_repo();
    std::fs::write(dir.path().join("zero.bin"), b"a\0b\n").unwrap();
    std::fs::write(dir.path().join("latin1.txt"), b"caf\xe9\n").unwrap();
    common::commit_all(&repo, "init");

    for path in ["zero.bin", "latin1.txt"] {
        assert_refused(
            dir.path(),
            &repo,
            path,
            |e| matches!(e, StageError::NotText(p) if p == path),
        );
    }
}

#[test]
fn a_file_over_the_limit_is_refused_and_one_at_the_limit_is_read() {
    let (dir, repo) = common::init_repo();
    let limit = usize::try_from(STAGED_TEXT_LIMIT).unwrap();
    std::fs::write(dir.path().join("at.txt"), "x".repeat(limit)).unwrap();
    std::fs::write(dir.path().join("over.txt"), "x".repeat(limit + 1)).unwrap();
    common::commit_all(&repo, "init");

    assert_eq!(read_staged_text(&repo, "at.txt").unwrap().len(), limit);
    assert_refused(
        dir.path(),
        &repo,
        "over.txt",
        |e| matches!(e, StageError::StagedTooLarge(p) if p == "over.txt"),
    );
}

#[test]
fn the_limit_is_two_mebibytes() {
    assert_eq!(STAGED_TEXT_LIMIT, 2 * 1024 * 1024);
}

#[test]
fn a_symbolic_link_and_a_submodule_are_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();
    let blob = repo.blob(b"a.txt").unwrap();
    let head = common::head_id(&repo).to_string();
    common::git_ok(
        dir.path(),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("120000,{blob},link"),
        ],
    );
    common::git_ok(
        dir.path(),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head},sub"),
        ],
    );

    assert_refused(
        dir.path(),
        &repo,
        "link",
        |e| matches!(e, StageError::NotAFileStaged(p) if p == "link"),
    );
    assert_refused(
        dir.path(),
        &repo,
        "sub",
        |e| matches!(e, StageError::NotAFileStaged(p) if p == "sub"),
    );
}

#[test]
fn a_conflicted_path_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, _repo) = committed();
    common::git_ok(dir.path(), &["checkout", "-qb", "side"]);
    common::write_file(dir.path(), "a.txt", "one\nSIDE\nthree\n");
    common::git_ok(dir.path(), &["commit", "-qam", "side"]);
    common::git_ok(dir.path(), &["checkout", "-q", "-"]);
    common::write_file(dir.path(), "a.txt", "one\nMAIN\nthree\n");
    common::git_ok(dir.path(), &["commit", "-qam", "main"]);
    let merge = test_support::git(dir.path(), &["merge", "side"]);
    assert!(!merge.status.success(), "the merge should conflict");
    let repo = git2::Repository::open(dir.path()).unwrap();

    assert_refused(
        dir.path(),
        &repo,
        "a.txt",
        |e| matches!(e, StageError::StagedConflicted(p) if p == "a.txt"),
    );
}

#[test]
fn an_intent_to_add_entry_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();
    common::write_file(dir.path(), "new.txt", "new\n");
    common::git_ok(dir.path(), &["add", "-N", "new.txt"]);

    assert_refused(
        dir.path(),
        &repo,
        "new.txt",
        |e| matches!(e, StageError::IntentToAdd(p) if p == "new.txt"),
    );
}

#[test]
fn a_skip_worktree_entry_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();
    common::git_ok(dir.path(), &["update-index", "--skip-worktree", "a.txt"]);

    assert_refused(
        dir.path(),
        &repo,
        "a.txt",
        |e| matches!(e, StageError::SkipWorktree(p) if p == "a.txt"),
    );
}

#[test]
fn a_path_without_a_staged_version_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();
    common::write_file(dir.path(), "untracked.txt", "u\n");
    common::git_ok(dir.path(), &["rm", "-q", "--cached", "a.txt"]);

    for path in ["untracked.txt", "a.txt"] {
        assert_refused(
            dir.path(),
            &repo,
            path,
            |e| matches!(e, StageError::NotStaged(p) if p == path),
        );
    }
}

#[test]
fn a_path_outside_the_repository_is_refused() {
    let (dir, repo) = committed();
    for path in ["../a.txt", "/etc/passwd", ""] {
        assert_refused(dir.path(), &repo, path, |e| {
            matches!(e, StageError::InvalidPath)
        });
    }
}

#[test]
fn a_save_over_a_staged_version_that_changed_since_it_was_read_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = committed();
    let read = read_staged_text(&repo, "a.txt").unwrap();
    common::write_file(dir.path(), "a.txt", "changed elsewhere\n");
    common::git_ok(dir.path(), &["add", "a.txt"]);
    let before = index_bytes(dir.path());

    let result = write_staged_text(&repo, "a.txt", &read, "mine\n");

    assert!(
        matches!(&result, Err(StageError::StagedChanged(p)) if p == "a.txt"),
        "{result:?}"
    );
    assert_eq!(index_bytes(dir.path()), before);
    assert_eq!(
        git_out(dir.path(), &["cat-file", "-p", ":a.txt"]),
        "changed elsewhere\n"
    );
}

#[test]
fn the_expected_text_of_a_crlf_file_may_be_given_with_crlf_or_lf() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    common::write_file(dir.path(), "w.txt", "a\r\nb\r\n");
    common::commit_all(&repo, "init");

    write_staged_text(&repo, "w.txt", "a\r\nb\r\n", "a\nB\n").unwrap();
    write_staged_text(&repo, "w.txt", "a\nB\n", "a\nC\n").unwrap();

    assert_eq!(
        git_out(dir.path(), &["cat-file", "-p", ":w.txt"]),
        "a\r\nC\r\n"
    );
}

#[test]
fn a_failed_save_leaves_the_shared_index_object_as_on_disk() {
    if !test_support::require_tool("git") {
        return;
    }
    // The worker keeps one `Repository` open: a save that fails at the index write must not
    // leave its entry in the shared index object for a later write to save.
    let (dir, repo) = committed();
    let lock = dir.path().join(".git/index.lock");
    std::fs::write(&lock, "").unwrap();

    let result = write_staged_text(&repo, "a.txt", "one\ntwo\nthree\n", "locked\n");
    std::fs::remove_file(&lock).unwrap();

    assert!(matches!(result, Err(StageError::Index(_))), "{result:?}");
    let mut index = repo.index().unwrap();
    let entry = index.get_path(Path::new("a.txt"), 0).unwrap();
    assert_eq!(
        repo.find_blob(entry.id).unwrap().content(),
        b"one\ntwo\nthree\n"
    );
    index.write().unwrap();
    assert_eq!(
        git_out(dir.path(), &["cat-file", "-p", ":a.txt"]),
        "one\ntwo\nthree\n"
    );
}
