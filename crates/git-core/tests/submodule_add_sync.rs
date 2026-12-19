//! Add submodule (#1258) and the Submodules section's Sync, Initialize all and Update all
//! (#1262), each compared with the git CLI doing the same on a twin: `git submodule add`,
//! `git submodule sync [--recursive]`, `git submodule init` and `git submodule update
//! [--recursive]`.

mod common;

// Its tests clone submodules from local paths, which git and Browsitory allow only with
// `protocol.file.allow=always` (`submodule_file_transport.rs` tests without it). Whichever of
// this and `common`'s guard runs first, the global config ends up allowing it.
test_support::hermetic_git!(allow_file_transport);

use std::path::{Path, PathBuf};

use git2::Repository;
use git_core::remote::CredentialProvider;
use git_core::submodule::{
    add_submodule, init_all_submodules, sync_submodules, update_all_submodules,
    AddSubmoduleOptions, SubmoduleError,
};

struct NoCredentials;
impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("no credentials"))
    }
}

/// Local paths as submodule URLs need this since git 2.38.1; it reaches the clones git starts.
const FILE_ALLOWED: [&str; 2] = ["-c", "protocol.file.allow=always"];

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// stdout whatever the exit code: `symbolic-ref -q` on a detached HEAD, `config --get-regexp`
/// without a match.
fn git_text(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(test_support::git(dir, args).stdout).unwrap()
}

fn git_file_allowed(dir: &Path, args: &[&str]) -> String {
    let all: Vec<&str> = FILE_ALLOWED.iter().chain(args).copied().collect();
    git_ok(dir, &all)
}

fn commit(dir: &Path, message: &str) {
    git_ok(
        dir,
        &[
            "-c",
            "user.name=Test User",
            "-c",
            "user.email=test@example.com",
            "-c",
            "maintenance.auto=false",
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
}

/// A repository at `path` on `main` with `files` committed.
fn repo_with(path: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(path).unwrap();
    git_ok(path, &["init", "-q", "-b", "main"]);
    for (name, contents) in files {
        common::write_file(path, name, contents);
    }
    git_ok(path, &["add", "-A"]);
    commit(path, "initial");
}

/// `path` as a URL, `/`-separated: libgit2 writes a local path's backslashes as `/` when it
/// resolves a submodule's URL, while git keeps what it was given, so on Windows the twins'
/// configs would differ in separators only.
fn text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// `child` (`a.txt` on `main`, plus `dev.txt` on `dev`), `child2`, `grandchild`, `nested`
/// (holding `grandchild` as the submodule `deps/grandchild`) and `parent` (holding `nested` as
/// `a` and `child2` as `b`).
fn sources(d: &Path) {
    let child = d.join("child");
    repo_with(&child, &[("a.txt", "a\n")]);
    git_ok(&child, &["checkout", "-q", "-b", "dev"]);
    common::write_file(&child, "dev.txt", "dev\n");
    git_ok(&child, &["add", "-A"]);
    commit(&child, "dev");
    git_ok(&child, &["checkout", "-q", "main"]);

    repo_with(&d.join("child2"), &[("b.txt", "b\n")]);
    repo_with(&d.join("grandchild"), &[("g.txt", "g\n")]);

    let nested = d.join("nested");
    repo_with(&nested, &[("n.txt", "n\n")]);
    git_file_allowed(
        &nested,
        &[
            "submodule",
            "add",
            "-q",
            &text(&d.join("grandchild")),
            "deps/grandchild",
        ],
    );
    commit(&nested, "add grandchild");

    let parent = d.join("parent");
    repo_with(&parent, &[("README", "parent\n")]);
    git_file_allowed(&parent, &["submodule", "add", "-q", &text(&nested), "a"]);
    git_file_allowed(
        &parent,
        &["submodule", "add", "-q", &text(&d.join("child2")), "b"],
    );
    commit(&parent, "add submodules");
}

/// A clone of `parent` at `d/name`, its submodules not initialized.
fn checkout(d: &Path, name: &str) -> PathBuf {
    git_ok(d, &["clone", "-q", &text(&d.join("parent")), name]);
    d.join(name)
}

/// A superproject with one commit (`README`) at `d/name`, `origin` set to `d/upstream`.
fn superproject(d: &Path, name: &str) -> PathBuf {
    let path = d.join(name);
    repo_with(&path, &[("README", "super\n")]);
    git_ok(
        &path,
        &["remote", "add", "origin", &text(&d.join("upstream"))],
    );
    path
}

fn open(path: &Path) -> Repository {
    Repository::open(path).unwrap()
}

fn add(sup: &Path, url: &str, path: &str, branch: Option<&str>) -> Result<(), SubmoduleError> {
    let options = AddSubmoduleOptions {
        url: url.to_string(),
        path: path.to_string(),
        branch: branch.map(str::to_string),
    };
    add_submodule(&open(sup), &options, &mut |_| Box::new(NoCredentials))
}

/// What `git submodule add` leaves behind in `sup` for the submodule at `path`: `.gitmodules`,
/// the superproject's submodule config, index and status, and the submodule's HEAD, branches,
/// remote, files and git folder (from the superproject's root).
fn added_state(sup: &Path, path: &str) -> String {
    let sub = sup.join(path);
    // As git prints the git folder: `/`-separated, short names on Windows kept.
    let root = git_ok(sup, &["rev-parse", "--show-toplevel"])
        .trim()
        .to_string();
    [
        git_ok(sup, &["config", "-f", ".gitmodules", "--list"]),
        git_text(sup, &["config", "--local", "--get-regexp", r"^submodule\."]),
        git_ok(sup, &["ls-files", "-s"]),
        git_ok(sup, &["status", "--porcelain"]),
        git_ok(&sub, &["rev-parse", "HEAD"]),
        git_text(&sub, &["symbolic-ref", "-q", "HEAD"]),
        git_ok(
            &sub,
            &[
                "for-each-ref",
                "--format=%(refname) %(upstream)",
                "refs/heads",
            ],
        ),
        git_ok(&sub, &["config", "--get", "remote.origin.url"]),
        git_ok(&sub, &["ls-files"]),
        git_ok(&sub, &["status", "--porcelain"]),
        git_ok(&sub, &["rev-parse", "--absolute-git-dir"]).replace(&root, "<sup>"),
    ]
    .join("--\n")
}

/// Everything a refused or failed add must leave as it was.
fn untouched_state(sup: &Path) -> String {
    let modules = sup.join(".git/modules");
    [
        git_ok(sup, &["status", "--porcelain", "--ignored", "-uall"]),
        git_ok(sup, &["config", "--list", "--local"]),
        git_ok(sup, &["ls-files", "-s"]),
        std::fs::read_to_string(sup.join(".gitmodules")).unwrap_or_else(|_| "<none>".into()),
        format!("modules folder: {}", modules.exists()),
    ]
    .join("--\n")
}

#[test]
fn adds_a_submodule_as_git_submodule_add_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = superproject(d, "ours");
    let theirs = superproject(d, "theirs");
    let url = text(&d.join("child"));

    add(&ours, &url, "libs/child", None).unwrap();
    git_file_allowed(&theirs, &["submodule", "add", "-q", &url, "libs/child"]);

    assert_eq!(
        added_state(&ours, "libs/child"),
        added_state(&theirs, "libs/child")
    );
    assert_eq!(common::read(&ours, "libs/child/a.txt"), "a\n");
}

#[test]
fn adds_a_submodule_on_a_branch_as_git_submodule_add_b_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = superproject(d, "ours");
    let theirs = superproject(d, "theirs");
    let url = text(&d.join("child"));

    add(&ours, &url, "libs/child", Some("dev")).unwrap();
    git_file_allowed(
        &theirs,
        &["submodule", "add", "-q", "-b", "dev", &url, "libs/child"],
    );

    assert_eq!(
        added_state(&ours, "libs/child"),
        added_state(&theirs, "libs/child")
    );
    assert_eq!(common::read(&ours, "libs/child/dev.txt"), "dev\n");
}

/// `.gitmodules` keeps a relative URL; the config gets it resolved against `origin`.
#[test]
fn adds_a_submodule_with_a_relative_url_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = superproject(d, "ours");
    let theirs = superproject(d, "theirs");

    add(&ours, "../child", "child", None).unwrap();
    git_file_allowed(&theirs, &["submodule", "add", "-q", "../child", "child"]);

    assert_eq!(added_state(&ours, "child"), added_state(&theirs, "child"));
}

/// `origin` written as the operating system writes the path, backslashes on Windows (#1290):
/// the relative URL resolves against it as `git submodule add ../child child` does there.
/// `.gitmodules` keeps the relative URL, the config gets the child's path, `/`-separated.
#[test]
fn adds_a_submodule_with_a_relative_url_against_an_origin_in_native_path_form() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = d.join("ours");
    repo_with(&ours, &[("README", "super\n")]);
    let upstream = d.join("upstream").to_string_lossy().into_owned();
    git_ok(&ours, &["remote", "add", "origin", &upstream]);

    add(&ours, "../child", "child", None).unwrap();

    let gitmodules = git_ok(
        &ours,
        &["config", "-f", ".gitmodules", "submodule.child.url"],
    );
    assert_eq!(gitmodules.trim(), "../child");
    let config = git_ok(&ours, &["config", "submodule.child.url"]);
    assert_eq!(config.trim(), text(&d.join("child")));
    assert_eq!(common::read(&ours, "child/a.txt"), "a\n");
    let status = git_ok(&ours, &["status", "--porcelain"]);
    assert_eq!(status, "A  .gitmodules\nA  child\n");
}

/// The same with `origin` written as a UNC path (`\\tmp\...\upstream`), which reaches the
/// backslash resolution (#1290) on Linux too: resolved, it is `//tmp/.../child`, a path there.
#[cfg(unix)]
#[test]
fn adds_a_submodule_with_a_relative_url_against_an_origin_written_with_backslashes() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = d.join("ours");
    repo_with(&ours, &[("README", "super\n")]);
    let upstream = format!("\\{}", text(&d.join("upstream")).replace('/', "\\"));
    git_ok(&ours, &["remote", "add", "origin", &upstream]);

    add(&ours, "../child", "child", None).unwrap();

    let gitmodules = git_ok(
        &ours,
        &["config", "-f", ".gitmodules", "submodule.child.url"],
    );
    assert_eq!(gitmodules.trim(), "../child");
    let config = git_ok(&ours, &["config", "submodule.child.url"]);
    assert_eq!(config.trim(), format!("/{}", text(&d.join("child"))));
    assert_eq!(common::read(&ours, "child/a.txt"), "a\n");
    let status = git_ok(&ours, &["status", "--porcelain"]);
    assert_eq!(status, "A  .gitmodules\nA  child\n");
}

/// A second submodule joins the first in `.gitmodules`.
#[test]
fn adds_a_second_submodule_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = checkout(d, "ours");
    let theirs = checkout(d, "theirs");
    let url = text(&d.join("child"));

    add(&ours, &url, "c", None).unwrap();
    git_file_allowed(&theirs, &["submodule", "add", "-q", &url, "c"]);

    assert_eq!(added_state(&ours, "c"), added_state(&theirs, "c"));
}

/// Asserts that `add` fails with an error `check` accepts and leaves `sup` as it was, the
/// folder `path` included.
fn assert_refused(
    sup: &Path,
    url: &str,
    path: &str,
    branch: Option<&str>,
    check: impl Fn(&SubmoduleError) -> bool,
) {
    let before = untouched_state(sup);
    let folder_before = std::fs::symlink_metadata(sup.join(path)).is_ok();
    let error = add(sup, url, path, branch).unwrap_err();
    assert!(check(&error), "unexpected error: {error:?}");
    assert_eq!(untouched_state(sup), before);
    assert_eq!(
        std::fs::symlink_metadata(sup.join(path)).is_ok(),
        folder_before
    );
}

/// A local URL's refusal is `submodule_file_transport.rs`'s: this binary allows the `file`
/// transport.
#[test]
fn refuses_urls_git_would_keep_secrets_in() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let sup = superproject(dir.path(), "sup");

    assert_refused(
        &sup,
        "https://user:secret@example.test/r.git",
        "c",
        None,
        |error| matches!(error, SubmoduleError::CredentialBearingUrl),
    );
    assert_refused(&sup, "ext::sh -c touch% /tmp/x", "c", None, |error| {
        matches!(error, SubmoduleError::InvalidUrl)
    });
    assert_refused(&sup, "  ", "c", None, |error| {
        matches!(error, SubmoduleError::InvalidUrl)
    });
}

#[test]
fn refuses_a_folder_outside_the_work_tree_or_already_taken() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = checkout(d, "sup");
    let url = text(&d.join("child"));
    common::write_file(&sup, "untracked/f.txt", "f\n");

    for path in [
        "", "../out", "/abs/c", "x/../c", ".git", "c/.git", "c/.GIT/x",
    ] {
        assert_refused(&sup, &url, path, None, |error| {
            matches!(error, SubmoduleError::InvalidPath)
        });
    }
    for (path, taken) in [
        ("README", "README"),
        ("b", "b"),
        ("b/inner", "b"),
        ("untracked", "untracked"),
        ("untracked/", "untracked"),
        ("untracked/f.txt", "untracked/f.txt"),
        ("untracked/f.txt/c", "untracked/f.txt"),
    ] {
        assert_refused(
            &sup,
            &url,
            path,
            None,
            |error| matches!(error, SubmoduleError::PathTaken(p) if p == taken),
        );
    }
}

#[test]
fn a_failed_clone_leaves_the_superproject_as_it_was() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = checkout(d, "sup");
    let empty = d.join("empty");
    std::fs::create_dir(&empty).unwrap();
    git_ok(&empty, &["init", "-q", "-b", "main"]);
    let url = text(&d.join("child"));

    assert_refused(&sup, &text(&d.join("missing")), "libs/c", None, |error| {
        matches!(error, SubmoduleError::Git(_))
    });
    assert_refused(
        &sup,
        &url,
        "libs/c",
        Some("nope"),
        |error| matches!(error, SubmoduleError::BranchNotFound(branch) if branch == "nope"),
    );
    // Not a valid branch name: no such branch either.
    assert_refused(
        &sup,
        &url,
        "libs/c",
        Some("bad..name"),
        |error| matches!(error, SubmoduleError::BranchNotFound(branch) if branch == "bad..name"),
    );
    assert_refused(&sup, &text(&empty), "libs/c", None, |error| {
        matches!(error, SubmoduleError::NoCommits)
    });
    assert!(!sup.join("libs").exists());
}

/// The last step, staging, fails while another program holds the index: everything before it
/// (the clone, `.gitmodules`, the config with `active`) is put back, and the repository's index
/// in memory holds nothing of the add either.
#[test]
fn a_failed_staging_leaves_the_superproject_and_its_index_as_they_were() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = superproject(d, "sup");
    let before = untouched_state(&sup);
    std::fs::write(sup.join(".git/index.lock"), "").unwrap();
    let repo = open(&sup);
    let options = AddSubmoduleOptions {
        url: text(&d.join("child")),
        path: "libs/c".into(),
        branch: None,
    };

    let error = add_submodule(&repo, &options, &mut |_| Box::new(NoCredentials)).unwrap_err();

    assert!(matches!(error, SubmoduleError::Git(_)), "{error:?}");
    let index = repo.index().unwrap();
    assert!(index.get_path(Path::new(".gitmodules"), 0).is_none());
    assert!(index.get_path(Path::new("libs/c"), 0).is_none());
    std::fs::remove_file(sup.join(".git/index.lock")).unwrap();
    assert_eq!(untouched_state(&sup), before);
    assert!(!sup.join("libs").exists());
}

/// An empty folder is taken as git takes it, and stays when the clone fails.
#[test]
fn adds_into_an_empty_folder_and_keeps_it_when_the_clone_fails() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = superproject(d, "sup");
    std::fs::create_dir_all(sup.join("libs/c")).unwrap();

    assert_refused(&sup, &text(&d.join("missing")), "libs/c", None, |error| {
        matches!(error, SubmoduleError::Git(_))
    });
    assert!(sup.join("libs/c").is_dir());

    add(&sup, &text(&d.join("child")), "libs/c", None).unwrap();
    assert_eq!(common::read(&sup, "libs/c/a.txt"), "a\n");
}

/// libgit2 would clone through a link standing at the folder or above it, out of the
/// repository.
#[cfg(unix)]
#[test]
fn refuses_a_folder_beneath_a_symbolic_link() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = superproject(d, "sup");
    let outside = tempfile::TempDir::new().unwrap();
    std::os::unix::fs::symlink(outside.path(), sup.join("libs")).unwrap();

    assert_refused(&sup, &text(&d.join("child")), "libs/c", None, |error| {
        matches!(error, SubmoduleError::LinkedFolder(_))
    });
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

/// `parent`'s checkout with `a` (and its own `deps/grandchild`) initialized and checked out by
/// git, `b` not initialized.
fn checkout_with_a(d: &Path, name: &str) -> PathBuf {
    let sup = checkout(d, name);
    git_file_allowed(
        &sup,
        &[
            "submodule",
            "update",
            "-q",
            "--init",
            "--recursive",
            "--",
            "a",
        ],
    );
    sup
}

/// Points every URL in the `.gitmodules` files elsewhere, the nested one in `a` too.
fn retarget(sup: &Path) {
    let set = |dir: &Path, key: &str, value: &str| {
        git_ok(dir, &["config", "-f", ".gitmodules", key, value]);
    };
    set(sup, "submodule.a.url", "/elsewhere/a");
    set(sup, "submodule.b.url", "/elsewhere/b");
    set(
        &sup.join("a"),
        "submodule.deps/grandchild.url",
        "/elsewhere/g",
    );
}

/// The URLs sync writes: the superproject's and `a`'s submodule config, and the remotes of `a`
/// and of its submodule.
fn synced_state(sup: &Path) -> String {
    let a = sup.join("a");
    [
        git_text(sup, &["config", "--local", "--get-regexp", r"^submodule\."]),
        git_text(&a, &["config", "--get", "remote.origin.url"]),
        git_text(&a, &["config", "--local", "--get-regexp", r"^submodule\."]),
        git_text(
            &a.join("deps/grandchild"),
            &["config", "--get", "remote.origin.url"],
        ),
    ]
    .join("--\n")
}

#[test]
fn syncs_urls_as_git_submodule_sync_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = checkout_with_a(d, "ours");
    let theirs = checkout_with_a(d, "theirs");
    retarget(&ours);
    retarget(&theirs);
    let before = synced_state(&ours);

    sync_submodules(&open(&ours), false).unwrap();
    git_ok(&theirs, &["submodule", "sync", "-q"]);

    assert_eq!(synced_state(&ours), synced_state(&theirs));
    assert_ne!(synced_state(&ours), before);
}

#[test]
fn syncs_recursively_as_git_submodule_sync_recursive_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = checkout_with_a(d, "ours");
    let theirs = checkout_with_a(d, "theirs");
    retarget(&ours);
    retarget(&theirs);

    sync_submodules(&open(&ours), true).unwrap();
    git_ok(&theirs, &["submodule", "sync", "-q", "--recursive"]);

    assert_eq!(synced_state(&ours), synced_state(&theirs));
    assert_eq!(
        git_ok(
            &ours.join("a/deps/grandchild"),
            &["config", "--get", "remote.origin.url"]
        ),
        "/elsewhere/g\n"
    );
}

/// A `file://` URL is copied as any other, as `git submodule sync` copies it: Update refuses
/// to clone or fetch from it unless git would (`submodule_file_transport.rs`).
#[test]
fn syncs_a_file_url_as_git_submodule_sync_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = checkout_with_a(d, "ours");
    let theirs = checkout_with_a(d, "theirs");
    for sup in [&ours, &theirs] {
        git_ok(sup, &["submodule", "init", "-q", "--", "b"]);
        git_ok(
            sup,
            &[
                "config",
                "-f",
                ".gitmodules",
                "submodule.a.url",
                "file:///etc",
            ],
        );
        git_ok(
            sup,
            &[
                "config",
                "-f",
                ".gitmodules",
                "submodule.b.url",
                "/elsewhere/b",
            ],
        );
    }

    sync_submodules(&open(&ours), false).unwrap();
    git_ok(&theirs, &["submodule", "sync", "-q"]);

    assert_eq!(synced_state(&ours), synced_state(&theirs));
    assert_eq!(
        git_ok(&ours, &["config", "--get", "submodule.a.url"]),
        "file:///etc\n"
    );
    assert_eq!(
        git_ok(&ours.join("a"), &["config", "--get", "remote.origin.url"]),
        "file:///etc\n"
    );
}

fn submodule_urls(dir: &Path) -> String {
    git_text(
        dir,
        &["config", "--local", "--get-regexp", r"^submodule\..*\.url$"],
    )
}

#[test]
fn initializes_all_submodules_as_git_submodule_init_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = checkout(d, "ours");
    let theirs = checkout(d, "theirs");

    init_all_submodules(&open(&ours), false).unwrap();
    git_ok(&theirs, &["submodule", "init", "-q"]);

    assert_eq!(submodule_urls(&ours), submodule_urls(&theirs));
    assert_eq!(submodule_urls(&ours).lines().count(), 2);
}

/// Recursively: also in each checked-out submodule, as `git submodule init` run there.
#[test]
fn initializes_all_submodules_recursively_in_the_checked_out_ones() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = checkout(d, "ours");
    let theirs = checkout(d, "theirs");
    for sup in [&ours, &theirs] {
        git_file_allowed(sup, &["submodule", "update", "-q", "--init", "--", "a"]);
    }

    init_all_submodules(&open(&ours), true).unwrap();
    git_ok(&theirs, &["submodule", "init", "-q"]);
    git_ok(&theirs.join("a"), &["submodule", "init", "-q"]);

    assert_eq!(submodule_urls(&ours), submodule_urls(&theirs));
    assert_eq!(
        submodule_urls(&ours.join("a")),
        submodule_urls(&theirs.join("a"))
    );
    assert_eq!(submodule_urls(&ours.join("a")).lines().count(), 1);
}

/// `path` written as a UNC path (`\\tmp\...`), which reaches the backslash resolution (#1290,
/// #1304) on Linux too.
#[cfg(unix)]
fn backslashed(path: &Path) -> String {
    format!("\\{}", text(path).replace('/', "\\"))
}

/// A clone at `d/name` of `up`, which holds `child` as the submodule `child` with the relative
/// URL `../child`, its `origin` then set to `origin` (#1304). Not initialized.
fn clone_with_relative_submodule(d: &Path, name: &str, origin: &str) -> PathBuf {
    let up = d.join("up");
    if !up.exists() {
        repo_with(&up, &[("README", "up\n")]);
        git_file_allowed(&up, &["submodule", "add", "-q", "../child", "child"]);
        commit(&up, "add child");
    }
    git_ok(d, &["clone", "-q", &text(&up), name]);
    let sup = d.join(name);
    git_ok(&sup, &["remote", "set-url", "origin", origin]);
    sup
}

#[cfg(unix)]
fn gitmodules_url(sup: &Path) -> String {
    git_ok(sup, &["config", "-f", ".gitmodules", "submodule.child.url"])
}

/// Initialize resolves `../child` against an `origin` written with backslashes as Add does
/// (#1304): the config gets `//tmp/.../child`, `.gitmodules` keeps the relative URL.
#[cfg(unix)]
#[test]
fn initializes_a_relative_url_against_an_origin_written_with_backslashes() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = clone_with_relative_submodule(d, "sup", &backslashed(&d.join("up")));

    git_core::submodule::init_submodule(&open(&sup), "child").unwrap();

    assert_eq!(
        git_ok(&sup, &["config", "submodule.child.url"]),
        format!("/{}\n", text(&d.join("child")))
    );
    assert_eq!(gitmodules_url(&sup), "../child\n");
}

/// The same through Initialize all.
#[cfg(unix)]
#[test]
fn initializes_all_with_a_relative_url_against_an_origin_written_with_backslashes() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = clone_with_relative_submodule(d, "sup", &backslashed(&d.join("up")));

    init_all_submodules(&open(&sup), false).unwrap();

    assert_eq!(
        git_ok(&sup, &["config", "submodule.child.url"]),
        format!("/{}\n", text(&d.join("child")))
    );
    assert_eq!(gitmodules_url(&sup), "../child\n");
}

/// As `git submodule init`, a URL already in the config stays, whatever `origin` looks like.
#[cfg(unix)]
#[test]
fn initialize_keeps_a_configured_url_against_an_origin_written_with_backslashes() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = clone_with_relative_submodule(d, "sup", &backslashed(&d.join("up")));
    git_ok(&sup, &["config", "submodule.child.url", "/elsewhere/child"]);

    git_core::submodule::init_submodule(&open(&sup), "child").unwrap();
    init_all_submodules(&open(&sup), false).unwrap();

    assert_eq!(
        git_ok(&sup, &["config", "submodule.child.url"]),
        "/elsewhere/child\n"
    );
}

/// Sync resolves it the same way, into the config and the checked-out submodule's remote.
#[cfg(unix)]
#[test]
fn syncs_a_relative_url_against_an_origin_written_with_backslashes() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = clone_with_relative_submodule(d, "sup", &text(&d.join("up")));
    git_file_allowed(&sup, &["submodule", "update", "-q", "--init"]);
    git_ok(
        &sup,
        &["remote", "set-url", "origin", &backslashed(&d.join("up"))],
    );

    sync_submodules(&open(&sup), false).unwrap();

    let expected = format!("/{}\n", text(&d.join("child")));
    assert_eq!(git_ok(&sup, &["config", "submodule.child.url"]), expected);
    assert_eq!(
        git_ok(&sup.join("child"), &["config", "remote.origin.url"]),
        expected
    );
    assert_eq!(gitmodules_url(&sup), "../child\n");
}

/// In a submodule on a branch that tracks another remote, Sync writes that remote's URL, as
/// libgit2 and git do.
#[cfg(unix)]
#[test]
fn syncs_into_the_remote_of_the_submodules_branch_against_an_origin_written_with_backslashes() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = clone_with_relative_submodule(d, "sup", &text(&d.join("up")));
    git_file_allowed(&sup, &["submodule", "update", "-q", "--init"]);
    let sub = sup.join("child");
    git_ok(&sub, &["checkout", "-q", "-B", "main"]);
    git_ok(&sub, &["remote", "add", "mirror", "/elsewhere/mirror"]);
    git_ok(&sub, &["config", "branch.main.remote", "mirror"]);
    let origin_before = git_ok(&sub, &["config", "remote.origin.url"]);
    git_ok(
        &sup,
        &["remote", "set-url", "origin", &backslashed(&d.join("up"))],
    );

    sync_submodules(&open(&sup), false).unwrap();

    assert_eq!(
        git_ok(&sub, &["config", "remote.mirror.url"]),
        format!("/{}\n", text(&d.join("child")))
    );
    assert_eq!(
        git_ok(&sub, &["config", "remote.origin.url"]),
        origin_before
    );
}

/// With a plain `origin`, Sync of a relative URL writes what `git submodule sync` does.
#[test]
fn syncs_a_relative_url_as_git_submodule_sync_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let origin = text(&d.join("up"));
    let ours = clone_with_relative_submodule(d, "ours", &origin);
    let theirs = clone_with_relative_submodule(d, "theirs", &origin);
    for sup in [&ours, &theirs] {
        git_file_allowed(sup, &["submodule", "update", "-q", "--init"]);
        git_ok(sup, &["config", "submodule.child.url", "/elsewhere/child"]);
    }

    sync_submodules(&open(&ours), false).unwrap();
    git_ok(&theirs, &["submodule", "sync", "-q"]);

    let urls = |sup: &Path| {
        [
            git_ok(sup, &["config", "submodule.child.url"]),
            git_ok(&sup.join("child"), &["config", "remote.origin.url"]),
        ]
        .join("--\n")
    };
    assert_eq!(urls(&ours), urls(&theirs));
    assert_ne!(
        git_ok(&ours, &["config", "submodule.child.url"]),
        "/elsewhere/child\n"
    );
}

/// The commit checked out in the submodule at `path`, or `-` when it isn't checked out (an
/// empty folder would show the superproject's).
fn checked_out(sup: &Path, path: &str) -> String {
    let folder = sup.join(path);
    // A checked-out submodule is the top of its own work tree; an empty folder lies inside the
    // superproject's.
    if !folder.join(".git").exists()
        || git_text(&folder, &["rev-parse", "--show-cdup"]).trim() != ""
    {
        return "-".into();
    }
    git_ok(&folder, &["rev-parse", "HEAD"]).trim().to_string()
}

fn updated_state(sup: &Path) -> String {
    [
        checked_out(sup, "a"),
        checked_out(sup, "b"),
        checked_out(sup, "a/deps/grandchild"),
        git_ok(sup, &["status", "--porcelain"]),
    ]
    .join("--\n")
}

/// Only the initialized submodules, as `git submodule update`.
#[test]
fn updates_all_initialized_submodules_as_git_submodule_update_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = checkout(d, "ours");
    let theirs = checkout(d, "theirs");
    for sup in [&ours, &theirs] {
        git_ok(sup, &["submodule", "init", "-q", "--", "a"]);
    }

    update_all_submodules(&open(&ours), false).unwrap();
    git_file_allowed(&theirs, &["submodule", "update", "-q"]);

    assert_eq!(updated_state(&ours), updated_state(&theirs));
    assert_ne!(checked_out(&ours, "a"), "-");
    assert_eq!(checked_out(&ours, "b"), "-");
}

#[test]
fn updates_all_submodules_recursively_as_git_submodule_update_recursive_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let ours = checkout(d, "ours");
    let theirs = checkout(d, "theirs");
    for sup in [&ours, &theirs] {
        git_ok(sup, &["submodule", "init", "-q"]);
        git_file_allowed(sup, &["submodule", "update", "-q", "--", "a"]);
        git_ok(&sup.join("a"), &["submodule", "init", "-q"]);
    }

    update_all_submodules(&open(&ours), true).unwrap();
    git_file_allowed(&theirs, &["submodule", "update", "-q", "--recursive"]);

    assert_eq!(updated_state(&ours), updated_state(&theirs));
    assert_ne!(checked_out(&ours, "a/deps/grandchild"), "-");
    assert_ne!(checked_out(&ours, "b"), "-");
}

/// One submodule's failure doesn't stop the others; it is reported by path, with its error.
#[test]
fn update_all_reports_a_failed_submodule_and_updates_the_others() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = checkout(d, "sup");
    git_ok(&sup, &["submodule", "init", "-q"]);
    git_ok(&sup, &["config", "submodule.a.update", "!true"]);

    let error = update_all_submodules(&open(&sup), false).unwrap_err();

    let SubmoduleError::Failures(failures) = error else {
        panic!("unexpected error: {error:?}");
    };
    assert_eq!(failures.failures.len(), 1);
    assert_eq!(failures.failures[0].path, "a");
    assert!(matches!(
        failures.failures[0].error,
        SubmoduleError::UpdateCommand { .. }
    ));
    assert_eq!(checked_out(&sup, "a"), "-");
    let gitlink = git_ok(&sup, &["rev-parse", "HEAD:b"]);
    assert_eq!(checked_out(&sup, "b"), gitlink.trim());
}

/// The message names each failed submodule; the first one's error is the source, so the
/// reply's error kind can come from it.
#[test]
fn failures_name_each_submodule_and_keep_the_first_error_as_their_source() {
    if !test_support::require_tool("git") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let d = dir.path();
    sources(d);
    let sup = checkout(d, "sup");
    git_ok(&sup, &["submodule", "init", "-q"]);
    git_ok(&sup, &["config", "submodule.a.update", "!true"]);
    let refused = |name: &str| {
        format!(
            "Submodule '{name}' is set to update by running a command (submodule.{name}.update = \
             !true). Browsitory doesn't run commands from git settings; update it with git \
             submodule update in a terminal if you trust the command."
        )
    };

    let one = update_all_submodules(&open(&sup), false).unwrap_err();
    assert_eq!(one.to_string(), format!("Submodule a: {}", refused("a")));
    let source = std::error::Error::source(&one)
        .and_then(std::error::Error::source)
        .and_then(|error| error.downcast_ref::<SubmoduleError>());
    assert!(
        matches!(source, Some(SubmoduleError::UpdateCommand { .. })),
        "{source:?}"
    );

    git_ok(&sup, &["config", "submodule.b.update", "!true"]);
    let two = update_all_submodules(&open(&sup), false).unwrap_err();
    assert_eq!(
        two.to_string(),
        format!(
            "2 submodules failed. a: {}; b: {}",
            refused("a"),
            refused("b")
        )
    );
}
