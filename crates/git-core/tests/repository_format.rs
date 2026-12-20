//! #1472: a repository in a format libgit2 can't read (reftable refs, SHA-256 object names, a
//! newer repository format version, an unknown extension) is refused with a message that names
//! the format and what to do, not libgit2's raw error. The repositories come from the git CLI.

mod common;

use std::path::Path;

use git_core::repo::open;

const REFTABLE: &str = "This repository stores its branches and tags in the reftable format, \
                        which Browsitory can't read yet. Convert it to the files format with git \
                        refs migrate --ref-format=files (Git 2.46 or newer; it can't convert a \
                        repository that has linked worktrees), then open it again.";

const SHA256: &str = "This repository uses SHA-256 object names, which Browsitory can't read: it \
                      reads SHA-1 repositories only. Use git on the command line for this \
                      repository.";

/// Runs `git <args>` in `dir`; panics when it fails.
fn run(dir: &Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn commit(dir: &Path) {
    run(
        dir,
        &[
            "-c",
            "user.name=Test User",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "first",
        ],
    );
}

fn open_error(path: &Path) -> String {
    match open(path) {
        Ok(_) => panic!("{} opened", path.display()),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_reftable_repository_is_refused_with_how_to_convert_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", "-q", "--ref-format=reftable", "repo"]);
    commit(&repo);
    std::fs::create_dir(repo.join("sub")).unwrap();

    assert_eq!(open_error(&repo), REFTABLE);
    assert_eq!(open_error(&repo.join("sub")), REFTABLE);
    assert_eq!(open_error(&repo.join(".git")), REFTABLE);

    // The advice works: once converted, the repository opens.
    run(&repo, &["refs", "migrate", "--ref-format=files"]);
    open(&repo).unwrap();
}

#[test]
fn a_linked_worktree_of_a_reftable_repository_is_refused_the_same_way() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", "-q", "--ref-format=reftable", "repo"]);
    commit(&repo);
    run(&repo, &["worktree", "add", "-q", "../linked", "-b", "side"]);

    assert_eq!(open_error(&dir.path().join("linked")), REFTABLE);
}

#[test]
fn a_sha256_repository_is_refused_naming_its_object_format() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(
        dir.path(),
        &["init", "-q", "--object-format=sha256", "repo"],
    );

    assert_eq!(open_error(&dir.path().join("repo")), SHA256);
}

#[test]
fn sha256_with_reftable_names_sha256_which_no_conversion_helps() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(
        dir.path(),
        &[
            "init",
            "-q",
            "--object-format=sha256",
            "--ref-format=reftable",
            "repo",
        ],
    );

    assert_eq!(open_error(&dir.path().join("repo")), SHA256);
}

#[test]
fn a_newer_repository_format_version_is_refused_naming_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(dir.path(), &["init", "-q", "repo"]);
    let repo = dir.path().join("repo");
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "core.repositoryformatversion",
            "2",
        ],
    );
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "extensions.refStorage",
            "reftable",
        ],
    );

    assert_eq!(
        open_error(&repo),
        "This repository has format version 2, which Browsitory can't read: it reads versions \
         0 and 1 only."
    );
}

#[test]
fn an_unknown_extension_is_refused_naming_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(dir.path(), &["init", "-q", "repo"]);
    let repo = dir.path().join("repo");
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "core.repositoryformatversion",
            "1",
        ],
    );
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "extensions.someFutureThing",
            "true",
        ],
    );
    // Known to libgit2: not named.
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "extensions.worktreeConfig",
            "true",
        ],
    );

    assert_eq!(
        open_error(&repo),
        "This repository uses the Git extension extensions.somefuturething, which Browsitory \
         can't read. Use git on the command line for this repository."
    );

    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "extensions.anotherOne",
            "1",
        ],
    );
    assert_eq!(
        open_error(&repo),
        "This repository uses the Git extensions extensions.anotherone and \
         extensions.somefuturething, which Browsitory can't read. Use git on the command line \
         for this repository."
    );
}

#[test]
fn a_ref_storage_other_than_reftable_is_named_as_an_extension() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(dir.path(), &["init", "-q", "repo"]);
    let repo = dir.path().join("repo");
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "core.repositoryformatversion",
            "1",
        ],
    );
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "extensions.refStorage",
            "files",
        ],
    );

    assert_eq!(
        open_error(&repo),
        "This repository uses the Git extension extensions.refstorage, which Browsitory can't \
         read. Use git on the command line for this repository."
    );
}

/// Sets `pairs` in `repo`'s own config file, which git can't read once they make the format
/// unsupported.
fn set_config(repo: &Path, pairs: &[(&str, &str)]) {
    for (key, value) in pairs {
        run(repo, &["config", "--file", ".git/config", key, value]);
    }
}

#[test]
fn an_object_format_other_than_sha1_and_sha256_is_named_as_an_extension() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(dir.path(), &["init", "-q", "repo"]);
    let repo = dir.path().join("repo");
    set_config(
        &repo,
        &[
            ("core.repositoryformatversion", "1"),
            ("extensions.objectFormat", "sha512"),
        ],
    );

    assert_eq!(
        open_error(&repo),
        "This repository uses the Git extension extensions.objectformat, which Browsitory \
         can't read. Use git on the command line for this repository."
    );
}

#[test]
fn a_sha1_object_format_is_not_named_with_an_unknown_extension() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(dir.path(), &["init", "-q", "repo"]);
    let repo = dir.path().join("repo");
    set_config(
        &repo,
        &[
            ("core.repositoryformatversion", "1"),
            ("extensions.objectFormat", "sha1"),
            ("extensions.someFutureThing", "true"),
        ],
    );

    assert_eq!(
        open_error(&repo),
        "This repository uses the Git extension extensions.somefuturething, which Browsitory \
         can't read. Use git on the command line for this repository."
    );
}

#[test]
fn extensions_count_only_from_format_version_1_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    run(dir.path(), &["init", "-q", "repo"]);
    let repo = dir.path().join("repo");
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "core.repositoryformatversion",
            "0",
        ],
    );
    run(
        &repo,
        &[
            "config",
            "--file",
            ".git/config",
            "extensions.someFutureThing",
            "true",
        ],
    );

    open(&repo).unwrap();
}

#[test]
fn a_folder_outside_any_repository_keeps_libgit2s_error() {
    let dir = tempfile::TempDir::new().unwrap();
    let message = open_error(dir.path());
    assert!(
        message.starts_with("failed to open repository: could not find repository"),
        "{message}"
    );
}
