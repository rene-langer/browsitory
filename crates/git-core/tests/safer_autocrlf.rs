//! git's "safer autocrlf" rule for regular files (#1229). With `core.autocrlf` on (or
//! `text=auto`), `git add` keeps a file's CRs only when the blob it replaces (the index entry,
//! stage 0, else "ours") holds a CRLF and isn't binary to git (`has_crlf_in_index`, binary by
//! `convert_is_binary`: a lone CR, a NUL, or more than one control character per 128 printable
//! ones). libgit2's CRLF filter keeps them for any CR in that entry (stage 0, else the base) and
//! whenever the entry isn't a regular file. Every path that cleans a file agrees with git; the
//! git CLI sets the repositories up and is the reference for the results.

mod common;

use std::path::Path;

use common::{git_ok, init_repo, twin, write_file};
use git_core::stash::StashOptions;

fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// `a.txt` and the regular file `f` holding `stored` committed, then `core.autocrlf` on.
fn stored_as(stored: &[u8]) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    let blob = repo.blob(stored).unwrap().to_string();
    git_ok(d, &["add", "a.txt"]);
    git_ok(
        d,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{blob},f"),
        ],
    );
    git_ok(d, &["commit", "-q", "-m", "one"]);
    git_ok(d, &["checkout", "--", "f"]);
    git_ok(d, &["config", "core.autocrlf", "true"]);
    drop(repo);
    let repo = git2::Repository::open(d).unwrap();
    (dir, repo)
}

/// `x\r\n` and `x\n` as blobs.
const RAW: &str = "db127bf6be70c2285b1d852d39387a37b01c3032";
const CLEANED: &str = "587be6b4c3f93f93c489c0111bba5596147a26cb";

/// Stages `x\r\n` into `f` stored as `stored`, in the app and with `git add` on a copy; returns
/// both index entries.
fn stage_crlf_over(stored: &[u8]) -> (String, String) {
    let (dir, repo) = stored_as(stored);
    let d = dir.path();
    std::fs::write(d.join("f"), "x\r\n").unwrap();
    let (twin_dir, _twin) = twin(d);
    git_ok(twin_dir.path(), &["add", "f"]);

    git_core::stage::stage_file(&repo, "f").unwrap();

    (
        git_out(d, &["ls-files", "-s", "f"]),
        git_out(twin_dir.path(), &["ls-files", "-s", "f"]),
    )
}

#[test]
fn a_file_whose_stored_blob_has_a_crlf_keeps_its_crs_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = stage_crlf_over(b"t\r\n");
    assert_eq!(git, format!("100644 {RAW} 0\tf"));
    assert_eq!(app, git);
}

#[test]
fn a_file_whose_stored_blob_has_a_lone_cr_is_cleaned_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = stage_crlf_over(b"a\r");
    assert_eq!(git, format!("100644 {CLEANED} 0\tf"));
    assert_eq!(app, git);
}

#[test]
fn a_file_whose_stored_blob_has_a_nul_is_cleaned_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = stage_crlf_over(b"t\r\n\0");
    assert_eq!(git, format!("100644 {CLEANED} 0\tf"));
    assert_eq!(app, git);
}

#[test]
fn a_file_whose_stored_blob_has_a_control_character_is_cleaned_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = stage_crlf_over(b"t\r\n\x01");
    assert_eq!(git, format!("100644 {CLEANED} 0\tf"));
    assert_eq!(app, git);
    let (app, git) = stage_crlf_over(b"t\r\n\x7f");
    assert_eq!(git, format!("100644 {CLEANED} 0\tf"));
    assert_eq!(app, git);
}

/// One control character per 128 printable ones is still text to git, one per 127 isn't.
#[test]
fn a_file_whose_stored_blob_has_one_control_character_per_128_printable_keeps_its_crs() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut text = vec![b'p'; 127];
    text.extend_from_slice(b"\r\n\x01");
    let (app, git) = stage_crlf_over(&text);
    assert_eq!(git, format!("100644 {CLEANED} 0\tf"));
    assert_eq!(app, git);
    let mut text = vec![b'p'; 128];
    text.extend_from_slice(b"\r\n\x01");
    let (app, git) = stage_crlf_over(&text);
    assert_eq!(git, format!("100644 {RAW} 0\tf"));
    assert_eq!(app, git);
}

/// Backspace, tab, escape and form feed count as printable, and a final end-of-file character
/// (`^Z`) not at all.
#[test]
fn a_file_whose_stored_blob_has_printable_controls_or_a_final_eof_keeps_its_crs() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = stage_crlf_over(b"t\r\n\x08\t\x1b\x0c");
    assert_eq!(git, format!("100644 {RAW} 0\tf"));
    assert_eq!(app, git);
    let (app, git) = stage_crlf_over(b"t\r\n\x1a");
    assert_eq!(git, format!("100644 {RAW} 0\tf"));
    assert_eq!(app, git);
}

/// A lone CR or a NUL makes a blob binary however much text it holds.
#[test]
fn a_lone_cr_or_a_nul_in_a_long_stored_text_cleans_the_file_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for odd in [&b"\r"[..], b"\0"] {
        let mut stored = vec![b'p'; 300];
        stored.extend_from_slice(b"\r\n");
        stored.extend_from_slice(odd);
        stored.extend_from_slice(b"q");
        let (app, git) = stage_crlf_over(&stored);
        assert_eq!(git, format!("100644 {CLEANED} 0\tf"));
        assert_eq!(app, git);
    }
}

/// Line feeds count neither way.
#[test]
fn a_file_whose_stored_blob_is_mostly_line_feeds_keeps_its_crs() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = stage_crlf_over(b"t\r\n\n\n\n");
    assert_eq!(git, format!("100644 {RAW} 0\tf"));
    assert_eq!(app, git);
}

/// A tab counts as printable toward the 128.
#[test]
fn a_tab_counts_toward_the_128_printable_characters() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut stored = vec![b'p'; 127];
    stored.extend_from_slice(b"\t\r\n\x01");
    let (app, git) = stage_crlf_over(&stored);
    assert_eq!(git, format!("100644 {RAW} 0\tf"));
    assert_eq!(app, git);
}

/// Spaces and `~` are printable.
#[test]
fn a_file_whose_stored_blob_has_spaces_keeps_its_crs() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = stage_crlf_over(b"a b ~\r\n");
    assert_eq!(git, format!("100644 {RAW} 0\tf"));
    assert_eq!(app, git);
}

/// A regular file where the index has a link (`core.symlinks` on): git reads the link's target
/// for the CRLF check, libgit2 skips the conversion for an entry that isn't a regular file.
#[cfg(unix)]
#[test]
fn a_file_that_replaced_a_link_is_cleaned_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    std::os::unix::fs::symlink("a.txt", d.join("l")).unwrap();
    git_ok(d, &["add", "a.txt", "l"]);
    git_ok(d, &["commit", "-q", "-m", "one"]);
    git_ok(d, &["config", "core.autocrlf", "true"]);
    std::fs::remove_file(d.join("l")).unwrap();
    std::fs::write(d.join("l"), "x\r\n").unwrap();
    let (twin_dir, _twin) = twin(d);
    git_ok(twin_dir.path(), &["add", "l"]);

    git_core::stage::stage_file(&repo, "l").unwrap();

    let expected = format!("100644 {CLEANED} 0\tl");
    assert_eq!(git_out(twin_dir.path(), &["ls-files", "-s", "l"]), expected);
    assert_eq!(git_out(d, &["ls-files", "-s", "l"]), expected);
}

/// The stash's work-tree entry for `path`: `<mode> <blob>`.
fn stashed(dir: &Path, path: &str) -> String {
    git_out(dir, &["ls-tree", "stash@{0}", path])
        .split('\t')
        .next()
        .unwrap()
        .replace(" blob ", " ")
}

#[test]
fn stash_file_of_a_file_whose_stored_blob_has_a_lone_cr_cleans_it_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = stored_as(b"a\r");
    let d = dir.path();
    std::fs::write(d.join("f"), "x\r\n").unwrap();
    let (twin_dir, _twin) = twin(d);
    git_ok(twin_dir.path(), &["stash", "push", "-q", "--", "f"]);

    let options = StashOptions {
        paths: vec!["f".to_string()],
        ..StashOptions::default()
    };
    git_core::stash::save_stash(&mut repo, &options).unwrap();

    assert_eq!(stashed(twin_dir.path(), "f"), format!("100644 {CLEANED}"));
    assert_eq!(stashed(d, "f"), stashed(twin_dir.path(), "f"));
}

#[test]
fn stash_all_of_a_file_whose_stored_blob_has_a_lone_cr_cleans_it_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = stored_as(b"a\r");
    let d = dir.path();
    std::fs::write(d.join("f"), "x\r\n").unwrap();
    let (twin_dir, _twin) = twin(d);
    git_ok(twin_dir.path(), &["stash", "push", "-q"]);

    git_core::stash::save_stash(&mut repo, &StashOptions::default()).unwrap();

    assert_eq!(stashed(twin_dir.path(), "f"), format!("100644 {CLEANED}"));
    assert_eq!(stashed(d, "f"), stashed(twin_dir.path(), "f"));
}

/// `f` stored as `base`, then as `ours` on `main` and `theirs` on `side`, merged with `git merge
/// side` (`f` conflicts), then `core.autocrlf` on.
fn conflicted(base: &[u8], ours: &[u8], theirs: &[u8]) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    let d = dir.path();
    write_file(d, "a.txt", "a\n");
    git_ok(d, &["add", "a.txt"]);
    let set = |content: &[u8], message: &str| {
        let blob = repo.blob(content).unwrap();
        git_ok(
            d,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{blob},f"),
            ],
        );
        git_ok(d, &["commit", "-q", "-m", message]);
        git_ok(d, &["checkout", "--", "f"]);
    };
    set(base, "base");
    git_ok(d, &["branch", "side"]);
    set(ours, "ours");
    git_ok(d, &["checkout", "-q", "side"]);
    set(theirs, "theirs");
    git_ok(d, &["checkout", "-q", "-"]);
    let merge = test_support::git(d, &["merge", "side"]);
    assert!(!merge.status.success(), "{merge:?}");
    assert_eq!(git_out(d, &["ls-files", "-u", "f"]).lines().count(), 3);
    git_ok(d, &["config", "core.autocrlf", "true"]);
    drop(repo);
    let repo = git2::Repository::open(d).unwrap();
    (dir, repo)
}

/// Marks `f` of [`conflicted`] resolved with `x\r\n`, in the app and with `git add` on a copy;
/// returns both index entries.
fn resolve_with_crlf(base: &[u8], ours: &[u8], theirs: &[u8]) -> (String, String) {
    let (dir, repo) = conflicted(base, ours, theirs);
    let d = dir.path();
    std::fs::write(d.join("f"), "x\r\n").unwrap();
    let (twin_dir, _twin) = twin(d);
    git_ok(twin_dir.path(), &["add", "f"]);

    git_core::merge::mark_resolved(&repo, "f", true).unwrap();

    (
        git_out(d, &["ls-files", "-s", "f"]),
        git_out(twin_dir.path(), &["ls-files", "-s", "f"]),
    )
}

/// git looks at "ours" (stage 2) during a merge, libgit2 at the base (stage 1).
#[test]
fn mark_resolved_keeps_the_crs_when_ours_has_a_crlf_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = resolve_with_crlf(b"b\n", b"o\r\n", b"t\n");
    assert_eq!(git, format!("100644 {RAW} 0\tf"));
    assert_eq!(app, git);
}

#[test]
fn mark_resolved_cleans_the_file_when_ours_is_binary_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (app, git) = resolve_with_crlf(b"b\r\n", b"o\r", b"t\n");
    assert_eq!(git, format!("100644 {CLEANED} 0\tf"));
    assert_eq!(app, git);
}
