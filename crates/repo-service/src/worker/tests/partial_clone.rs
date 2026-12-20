//! #1472: in a partial clone (`git clone --filter`), a request that needs an object the clone
//! hasn't downloaded says so and how to get it, instead of libgit2's "object not found".
//! Elsewhere a missing object keeps libgit2's text: there it means a damaged repository.

use super::*;
use crate::wire::ErrorKind;

const NOT_DOWNLOADED: &str = "This partial clone hasn't downloaded an object this needs, and \
                              Browsitory can't download it. Run the same action with git in a \
                              terminal, which downloads what it needs, or download the missing \
                              files with git backfill (Git 2.49 or newer).";

/// Runs `git <args>` in `dir`; panics when it fails.
fn run(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// A `git clone --filter=blob:none` of a repository with two commits of `a.txt`: the second
/// commit's blob is downloaded (checked out), the first's isn't. Returns the clone's folder,
/// the first commit and its blob's id.
fn blobless_clone(root: &Path) -> (std::path::PathBuf, String, String) {
    let src = root.join("src");
    std::fs::create_dir(&src).unwrap();
    run(&src, &["init", "-q", "-b", "main"]);
    for text in ["one\n", "two\n"] {
        std::fs::write(src.join("a.txt"), text).unwrap();
        run(&src, &["add", "a.txt"]);
        run(
            &src,
            &[
                "-c",
                "user.name=Test User",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-q",
                "-m",
                text.trim(),
            ],
        );
    }
    run(&src, &["config", "uploadpack.allowFilter", "true"]);
    let first = run(&src, &["rev-parse", "main~1"]);
    let blob = run(&src, &["rev-parse", "main~1:a.txt"]);
    let url = format!("file://{}", src.display());
    run(root, &["clone", "-q", "--filter=blob:none", &url, "clone"]);
    (root.join("clone"), first, blob)
}

#[test]
fn a_diff_needing_an_object_not_downloaded_says_so() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = TempDir::new().unwrap();
    let (clone, first, blob) = blobless_clone(root.path());
    let worker = Worker::spawn(clone).unwrap();
    let handle = worker.handle();

    assert!(handle.get_head_info().unwrap().partial_clone);
    let error = handle
        .get_commit_diff(first, "a.txt".into(), Default::default())
        .unwrap_err();

    assert_eq!(error.kind, ErrorKind::MissingObject, "{}", error.message);
    assert!(
        error.message.starts_with(NOT_DOWNLOADED),
        "{}",
        error.message
    );
    // libgit2's own text follows, naming the object.
    assert!(error.message.contains(&blob), "{}", error.message);
}

#[test]
fn another_error_in_a_partial_clone_keeps_its_text() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = TempDir::new().unwrap();
    let (clone, _, _) = blobless_clone(root.path());
    let worker = Worker::spawn(clone).unwrap();
    let handle = worker.handle();

    let error = handle
        .get_blame("HEAD".into(), "nope.txt".into())
        .unwrap_err();

    assert_eq!(error.kind, ErrorKind::Other, "{}", error.message);
    assert!(
        !error.message.contains("partial clone"),
        "{}",
        error.message
    );
}

#[test]
fn blame_needing_an_object_not_downloaded_says_so() {
    if !test_support::require_tool("git") {
        return;
    }
    let root = TempDir::new().unwrap();
    let (clone, _, _) = blobless_clone(root.path());
    let worker = Worker::spawn(clone).unwrap();
    let handle = worker.handle();

    let error = handle.get_blame("HEAD".into(), "a.txt".into()).unwrap_err();

    assert_eq!(error.kind, ErrorKind::MissingObject, "{}", error.message);
    assert!(
        error.message.starts_with(NOT_DOWNLOADED),
        "{}",
        error.message
    );
}

#[test]
fn a_missing_object_outside_a_partial_clone_keeps_libgit2s_text() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "one\n");
    commit_all(&repo, "one");
    let first = repo.head().unwrap().target().unwrap().to_string();
    let blob = repo.revparse_single("HEAD:a.txt").unwrap().id().to_string();
    let object = repo
        .path()
        .join("objects")
        .join(&blob[..2])
        .join(&blob[2..]);
    std::fs::remove_file(object).unwrap();
    let worker = Worker::spawn(dir.path().to_path_buf()).unwrap();
    let handle = worker.handle();

    assert!(!handle.get_head_info().unwrap().partial_clone);
    let error = handle
        .get_commit_diff(first, "a.txt".into(), Default::default())
        .unwrap_err();

    assert_eq!(error.kind, ErrorKind::MissingObject, "{}", error.message);
    assert!(
        error
            .message
            .starts_with("failed to compute diff: object not found"),
        "{}",
        error.message
    );
}
