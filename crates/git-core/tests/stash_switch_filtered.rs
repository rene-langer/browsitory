//! Stash and switch with a changed file under a filter driver Browsitory can't run (#1232). The
//! file is left out of the stash, as Stash all leaves it out (#1107), and the switch carries it
//! over exactly when `git switch` carries over an unstashed local change: when the target
//! branch has the same version of it as HEAD (for an untracked file: none). When the switch
//! would have to overwrite it, Stash and switch refuses before anything is stashed, naming the
//! file. Nothing under the driver is written. The same goes for a file with a
//! `working-tree-encoding` Browsitory can't convert (#1156). Each case is compared with `git
//! stash push -u -- <the other paths>` and `git switch` on a copy, whose driver commands git can
//! run.
mod common;

use std::path::Path;

use common::{git_ok, init_repo, twin, write_file};
use git2::{Oid, Repository};
use git_core::branch::{stash_and_switch, StashSwitchOutcome};
use tempfile::TempDir;

const SECRET: &str = "secret.env";
const PLAIN: &str = "plain.txt";
const UNTRACKED: &str = "new/u.txt";
const SCRIPT: &str = "s.ps1";

/// `text` as UTF-16LE with a byte order mark, as git writes `s.ps1` into the work tree.
fn utf16(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend(unit.to_le_bytes());
    }
    bytes
}

/// `secret.env` (under the `crypt` driver, as is `new/**`), `s.ps1` (UTF-16 in the work tree)
/// and `plain.txt` committed with git on `main`, then `other` from there with `changes` (path,
/// content as stored) committed on it, and the driver configured with commands that fail if
/// anything runs them.
fn fixture(changes: &[(&str, &str)]) -> (TempDir, Repository) {
    let (dir, repo) = init_repo();
    write_file(
        dir.path(),
        ".gitattributes",
        "secret.env filter=crypt\nnew/** filter=crypt\n\
         *.ps1 text working-tree-encoding=UTF-16LE-BOM eol=lf\n",
    );
    write_file(dir.path(), SECRET, "v1\n");
    write_file(dir.path(), PLAIN, "p1\n");
    std::fs::write(dir.path().join(SCRIPT), utf16("one\n")).unwrap();
    git_ok(dir.path(), &["add", "-A"]);
    git_ok(dir.path(), &["commit", "-q", "-m", "base"]);
    git_ok(dir.path(), &["branch", "-M", "main"]);
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    let mut update = git2::build::TreeUpdateBuilder::new();
    for (path, content) in changes {
        let blob = repo.blob(content.as_bytes()).unwrap();
        update.upsert(*path, blob, git2::FileMode::Blob);
    }
    let tree_id = update.create_updated(&repo, &base.tree().unwrap()).unwrap();
    let tree = repo.find_tree(tree_id).unwrap();
    let signature = repo.signature().unwrap();
    repo.commit(
        Some("refs/heads/other"),
        &signature,
        &signature,
        "change on other",
        &tree,
        &[&base],
    )
    .unwrap();
    drop((tree, base));
    let mut config = repo.config().unwrap();
    config.set_str("filter.crypt.clean", "false").unwrap();
    config.set_str("filter.crypt.smudge", "false").unwrap();
    (dir, repo)
}

/// A copy of `dir` whose driver git can run (it passes the content through).
fn git_twin(dir: &Path) -> TempDir {
    let (twin_dir, _twin) = twin(dir);
    git_ok(twin_dir.path(), &["config", "filter.crypt.clean", "cat"]);
    git_ok(twin_dir.path(), &["config", "filter.crypt.smudge", "cat"]);
    twin_dir
}

/// `git stash push -u -q -- <paths>`, then `git switch -q other`; the switch's output.
fn git_stash_and_switch(dir: &Path, paths: &[&str]) -> std::process::Output {
    let mut push = vec!["stash", "push", "-u", "-q", "--"];
    push.extend_from_slice(paths);
    git_ok(dir, &push);
    test_support::git(dir, &["switch", "-q", "other"])
}

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    branch: String,
    secret: Option<Vec<u8>>,
    plain: Option<Vec<u8>>,
    untracked: Option<Vec<u8>>,
    script: Option<Vec<u8>>,
    stashes: usize,
    /// The newest stash's work-tree tree's `secret.env` and `plain.txt`.
    stashed: Option<(Option<Oid>, Option<Oid>)>,
}

fn outcome(dir: &Path) -> Outcome {
    let repo = Repository::open(dir).unwrap();
    let stashed = repo.revparse_single("stash@{0}").ok().map(|stash| {
        let tree = stash.peel_to_commit().unwrap().tree().unwrap();
        let blob = |path: &str| tree.get_path(Path::new(path)).ok().map(|entry| entry.id());
        (blob(SECRET), blob(PLAIN))
    });
    let branch = repo.head().unwrap().shorthand().unwrap().to_string();
    Outcome {
        branch,
        secret: std::fs::read(dir.join(SECRET)).ok(),
        plain: std::fs::read(dir.join(PLAIN)).ok(),
        untracked: std::fs::read(dir.join(UNTRACKED)).ok(),
        script: std::fs::read(dir.join(SCRIPT)).ok(),
        stashes: repo.reflog("refs/stash").map(|log| log.len()).unwrap_or(0),
        stashed,
    }
}

#[test]
fn a_filtered_change_the_switch_leaves_alone_is_carried_over_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = fixture(&[(PLAIN, "p2\n")]);
    let d = dir.path();
    write_file(d, SECRET, "plaintext\n");
    write_file(d, PLAIN, "mine\n");
    write_file(d, UNTRACKED, "untracked plaintext\n");
    let git_dir = git_twin(d);
    let switched = git_stash_and_switch(git_dir.path(), &[PLAIN]);
    assert!(switched.status.success(), "{switched:?}");

    let result = stash_and_switch(&mut repo, "other", false);

    assert_eq!(result.unwrap(), StashSwitchOutcome::Stashed);
    let ours = outcome(d);
    assert_eq!(ours.branch, "other");
    assert_eq!(ours.secret.as_deref(), Some(&b"plaintext\n"[..]));
    assert_eq!(ours.plain.as_deref(), Some(&b"p2\n"[..]));
    assert_eq!(
        ours.untracked.as_deref(),
        Some(&b"untracked plaintext\n"[..])
    );
    assert_eq!(ours, outcome(git_dir.path()));
}

#[test]
fn a_filtered_change_is_carried_over_and_the_rest_reapplied_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = fixture(&[("o.txt", "o\n")]);
    let d = dir.path();
    write_file(d, SECRET, "plaintext\n");
    write_file(d, PLAIN, "mine\n");
    let git_dir = git_twin(d);
    let switched = git_stash_and_switch(git_dir.path(), &[PLAIN]);
    assert!(switched.status.success(), "{switched:?}");
    git_ok(git_dir.path(), &["stash", "pop", "-q"]);

    let result = stash_and_switch(&mut repo, "other", true);

    assert_eq!(result.unwrap(), StashSwitchOutcome::Reapplied);
    let ours = outcome(d);
    assert_eq!(ours.branch, "other");
    assert_eq!(ours.secret.as_deref(), Some(&b"plaintext\n"[..]));
    assert_eq!(ours.plain.as_deref(), Some(&b"mine\n"[..]));
    assert_eq!(ours.stashes, 0);
    assert_eq!(ours, outcome(git_dir.path()));
}

/// The refusal names the file and its driver; nothing changed.
fn assert_refused_before_stashing(changes: &[(&str, &str)], path: &str) {
    let (dir, mut repo) = fixture(changes);
    let d = dir.path();
    write_file(d, SECRET, "plaintext\n");
    write_file(d, PLAIN, "mine\n");
    write_file(d, UNTRACKED, "untracked plaintext\n");
    let git_dir = git_twin(d);
    let switched = git_stash_and_switch(git_dir.path(), &[PLAIN]);
    assert!(!switched.status.success(), "{switched:?}");
    assert!(
        String::from_utf8_lossy(&switched.stderr).contains(path),
        "{switched:?}"
    );
    let before = outcome(d);

    let result = stash_and_switch(&mut repo, "other", true);

    let message = result.expect_err("refused").to_string();
    assert!(message.contains(&format!("'{path}'")), "{message}");
    assert!(message.contains("'crypt'"), "{message}");
    assert_eq!(outcome(d), before);
    assert_eq!(before.stashes, 0);
    assert_eq!(before.branch, "main");
}

#[test]
fn a_filtered_change_the_switch_would_overwrite_refuses_before_stashing() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_refused_before_stashing(&[(SECRET, "v2\n"), (PLAIN, "p2\n")], SECRET);
}

#[test]
fn an_untracked_filtered_file_the_switch_would_overwrite_refuses_before_stashing() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_refused_before_stashing(&[(UNTRACKED, "theirs\n"), (PLAIN, "p2\n")], UNTRACKED);
}

#[test]
fn an_encoded_change_the_switch_leaves_alone_is_carried_over_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = fixture(&[(PLAIN, "p2\n")]);
    let d = dir.path();
    std::fs::write(d.join(SCRIPT), utf16("one\ntwo\n")).unwrap();
    write_file(d, PLAIN, "mine\n");
    let git_dir = git_twin(d);
    let switched = git_stash_and_switch(git_dir.path(), &[PLAIN]);
    assert!(switched.status.success(), "{switched:?}");

    let result = stash_and_switch(&mut repo, "other", false);

    assert_eq!(result.unwrap(), StashSwitchOutcome::Stashed);
    let ours = outcome(d);
    assert_eq!(ours.branch, "other");
    assert_eq!(ours.script, Some(utf16("one\ntwo\n")));
    assert_eq!(ours.plain.as_deref(), Some(&b"p2\n"[..]));
    assert_eq!(ours, outcome(git_dir.path()));
}

#[test]
fn an_encoded_change_the_switch_would_overwrite_refuses_before_stashing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = fixture(&[(SCRIPT, "theirs\n"), (PLAIN, "p2\n")]);
    let d = dir.path();
    std::fs::write(d.join(SCRIPT), utf16("one\ntwo\n")).unwrap();
    write_file(d, PLAIN, "mine\n");
    let git_dir = git_twin(d);
    let switched = git_stash_and_switch(git_dir.path(), &[PLAIN]);
    assert!(!switched.status.success(), "{switched:?}");
    assert!(
        String::from_utf8_lossy(&switched.stderr).contains(SCRIPT),
        "{switched:?}"
    );
    let before = outcome(d);

    let result = stash_and_switch(&mut repo, "other", true);

    let message = result.expect_err("refused").to_string();
    assert!(message.contains(&format!("'{SCRIPT}'")), "{message}");
    assert!(message.contains("UTF-16LE-BOM"), "{message}");
    assert_eq!(outcome(d), before);
    assert_eq!(before.stashes, 0);
}
