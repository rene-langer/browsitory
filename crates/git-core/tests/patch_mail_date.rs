//! #1410: Apply as commits refuses a mail whose `Date:` header git's `parse_date` can't read, as
//! `git am` does (`fatal: invalid date format: …`), before anything of the patch is applied. A
//! mail without a `Date:` header is still dated now, as `git am` dates it.
mod common;

use std::path::Path;

use common::{git_ok, init_repo, read, write_file};
use git2::Repository;
use git_core::patch::{apply_patch_as, PatchApply};

/// A base commit, then `add b` and `add c`; their `git format-patch` series, with HEAD reset to
/// the base. Returns the base's id.
fn series() -> (tempfile::TempDir, Repository, String, String) {
    let (dir, repo) = init_repo();
    let path = dir.path();
    write_file(path, "a", "a\n");
    git_ok(path, &["add", "a"]);
    git_ok(path, &["commit", "-q", "-m", "base"]);
    let base = common::head_id(&repo).to_string();
    for name in ["b", "c"] {
        write_file(path, name, &format!("{name}\n"));
        git_ok(path, &["add", name]);
        git_ok(path, &["commit", "-q", "-m", &format!("add {name}")]);
    }
    let output = test_support::git(path, &["format-patch", "-q", "--stdout", "-2"]);
    assert!(output.status.success(), "git format-patch: {output:?}");
    let patch = String::from_utf8(output.stdout).unwrap();
    git_ok(path, &["reset", "-q", "--hard", &base]);
    (dir, repo, base, patch)
}

/// `patch` with the `Date:` header of its `index`th mail (0-based) replaced by `date`, or
/// removed when `date` is `None`.
fn with_date(patch: &str, index: usize, date: Option<&str>) -> String {
    let mut seen = 0;
    let mut out = String::new();
    for line in patch.split_inclusive('\n') {
        if line.starts_with("Date: ") {
            seen += 1;
            if seen - 1 == index {
                if let Some(date) = date {
                    out.push_str(&format!("Date: {date}\n"));
                }
                continue;
            }
        }
        out.push_str(line);
    }
    assert_eq!(seen, 2, "{patch}");
    out
}

/// `git am` of `patch` on a copy of `dir`: whether it succeeded, its stderr, and HEAD after it.
fn git_am(dir: &Path, patch: &str) -> (bool, String, String) {
    let (twin, _repo) = common::twin(dir);
    let file = twin.path().join(".git").join("patch.mbox");
    std::fs::write(&file, patch).unwrap();
    let output = test_support::git(twin.path(), &["am", "-q", file.to_str().unwrap()]);
    let head = test_support::git(twin.path(), &["rev-parse", "HEAD"]);
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        String::from_utf8_lossy(&head.stdout).trim().to_string(),
    )
}

#[test]
fn a_mail_whose_date_git_can_t_read_is_refused_as_git_am_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, base, patch) = series();
    let patch = with_date(&patch, 0, Some("not a date"));
    let (applied, stderr, head) = git_am(dir.path(), &patch);
    assert!(!applied, "git am applied it");
    assert!(
        stderr.contains("invalid date format: not a date"),
        "{stderr}"
    );
    assert_eq!(head, base);

    let err = apply_patch_as(&repo, patch.as_bytes(), PatchApply::Commits).unwrap_err();
    assert!(
        err.to_string().contains("invalid date format: not a date"),
        "{err}"
    );
    assert_eq!(common::head_id(&repo).to_string(), base);
    assert!(!dir.path().join("b").exists());
    assert!(git_core::status::status(&repo).unwrap().is_empty());
}

/// Nothing of the series is applied, also the mails before the one refused.
#[test]
fn a_later_mail_whose_date_git_can_t_read_refuses_the_whole_series() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, base, patch) = series();
    let patch = with_date(&patch, 1, Some("not a date"));

    let err = apply_patch_as(&repo, patch.as_bytes(), PatchApply::Commits).unwrap_err();
    assert!(
        err.to_string().contains("invalid date format: not a date"),
        "{err}"
    );
    assert_eq!(common::head_id(&repo).to_string(), base);
    assert!(!dir.path().join("b").exists());
    assert!(!dir.path().join("c").exists());
    assert!(git_core::status::status(&repo).unwrap().is_empty());
}

#[test]
fn a_mail_without_a_date_is_dated_now_as_git_am_dates_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, base, patch) = series();
    let patch = with_date(&patch, 0, None);
    let (applied, stderr, head) = git_am(dir.path(), &patch);
    assert!(applied, "{stderr}");
    assert_ne!(head, base);

    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let ids = apply_patch_as(&repo, patch.as_bytes(), PatchApply::Commits).unwrap();
    assert_eq!(ids.len(), 2);
    let first = repo
        .find_commit(git2::Oid::from_str(&ids[0]).unwrap())
        .unwrap();
    assert!(first.author().when().seconds() >= before);
    assert_eq!(read(dir.path(), "c"), "c\n");
}
