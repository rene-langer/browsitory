//! #1228: Export as patch writes each mail's headers as `git format-patch` does: a non-ASCII
//! author name or subject RFC 2047 encoded (`=?UTF-8?q?…?=`), a name with RFC 822 specials
//! quoted, long headers folded, the MIME headers when the message isn't ASCII, numbers padded
//! to the series' width, and the signature after a `-- ` line. Every case is compared byte for
//! byte with `git format-patch --stdout` (given Browsitory's signature), and read back by
//! `git am` and Apply as commits.
mod common;

use std::path::Path;

use common::{commit_all, git_ok, init_repo, write_file};
use git2::Repository;
use git_core::patch::{apply_patch_as, commits_patch, PatchApply};

/// The signature line Browsitory's mails end with.
fn signature() -> String {
    let (major, minor, rev) = git2::Version::get().libgit2_version();
    format!("libgit2 {major}.{minor}.{rev}")
}

/// What `git format-patch --stdout` writes for `args`, with Browsitory's signature.
fn format_patch(dir: &Path, args: &[&str]) -> String {
    let signature = format!("--signature={}", signature());
    let mut all = vec!["format-patch", "--stdout", signature.as_str()];
    all.extend_from_slice(args);
    let output = test_support::git(dir, &all);
    assert!(output.status.success(), "git format-patch: {output:?}");
    String::from_utf8(output.stdout).expect("git's patch is UTF-8")
}

/// A base commit, then `git commit` of a change as `name` with `message`; returns the change's
/// id.
fn commit_change_as(name: &str, message: &str) -> (tempfile::TempDir, Repository, String) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "one\n");
    commit_all(&repo, "base");
    write_file(dir.path(), "f.txt", "two\n");
    git_ok(dir.path(), &["add", "-A"]);
    git_ok(
        dir.path(),
        &[
            "-c",
            &format!("user.name={name}"),
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
    let id = common::head_id(&repo).to_string();
    (dir, repo, id)
}

/// Browsitory's patch of the change committed as `name` with `message`, and git's.
fn both_patches(name: &str, message: &str) -> (String, String) {
    let (dir, repo, id) = commit_change_as(name, message);
    let ours = commits_patch(&repo, &[id]).unwrap();
    let ours = String::from_utf8(ours).expect("the patch is UTF-8");
    (ours, format_patch(dir.path(), &["-1"]))
}

fn assert_as_git_writes(name: &str, message: &str) {
    let (ours, git) = both_patches(name, message);
    assert_eq!(ours, git, "author {name:?}, message {message:?}");
}

#[test]
fn a_non_ascii_author_name_is_encoded_as_git_encodes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, _) = both_patches("Jürgen Müller", "change");
    assert!(
        ours.contains("\nFrom: =?UTF-8?q?J=C3=BCrgen=20M=C3=BCller?= <test@example.com>\n"),
        "{ours}"
    );
    assert_as_git_writes("Jürgen Müller", "change");
}

#[test]
fn a_non_ascii_name_with_specials_is_encoded_as_git_encodes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_as_git_writes("Jürgen \"J\" Müller, Jr.", "change");
}

#[test]
fn a_name_with_specials_is_quoted_as_git_quotes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_as_git_writes("Smith, John", "change");
    assert_as_git_writes("A \"q\" B", "change");
    assert_as_git_writes("Back\\slash", "change");
}

#[test]
fn a_long_ascii_name_is_folded_as_git_folds_it() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_as_git_writes(
        "A Very Long Author Name That Is Really Quite Excessively Long For Any Header Line",
        "change",
    );
}

#[test]
fn a_long_non_ascii_name_is_split_into_encoded_words_as_git_splits_it() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_as_git_writes(
        "Jürgen Müller-Lüdenscheidt von und zu Ober-Unter-Hinterwald-Sonnenberg",
        "change",
    );
}

#[test]
fn a_non_ascii_subject_is_encoded_and_marked_as_utf8_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, _) = both_patches("Plain Name", "Ünïcode subject\n\nbody ü");
    assert!(
        ours.contains("\nSubject: [PATCH] =?UTF-8?q?=C3=9Cn=C3=AFcode=20subject?=\n"),
        "{ours}"
    );
    assert!(
        ours.contains(
            "\nMIME-Version: 1.0\nContent-Type: text/plain; charset=UTF-8\n\
             Content-Transfer-Encoding: 8bit\n\n"
        ),
        "{ours}"
    );
    assert_as_git_writes("Plain Name", "Ünïcode subject\n\nbody ü");
}

#[test]
fn a_non_ascii_body_alone_adds_the_mime_headers_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_as_git_writes("Plain Name", "ascii subject\n\nbody ü");
}

#[test]
fn a_non_ascii_name_alone_adds_no_mime_headers_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, _) = both_patches("Jürgen Müller", "ascii subject\n\nascii body");
    assert!(!ours.contains("MIME-Version"), "{ours}");
    assert_as_git_writes("Jürgen Müller", "ascii subject\n\nascii body");
}

#[test]
fn a_long_subject_is_folded_as_git_folds_it() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_as_git_writes(
        "Plain Name",
        "a very long ascii subject line that goes on and on and on and on well past \
         seventy-eight columns of text",
    );
    assert_as_git_writes(
        "Plain Name",
        "ein sehr langer Betreff mit Ümlauten, der über die Zeilenbreite hinausgeht und \
         gefaltet wird",
    );
}

#[test]
fn a_subject_that_looks_encoded_is_encoded_as_git_encodes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_as_git_writes("Plain Name", "a subject with =?utf-8?q?x?= in it");
}

#[test]
fn a_plain_commit_is_written_as_git_writes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    assert_as_git_writes("Plain Name", "multi\nline\nsubject\n\nbody");
    assert_as_git_writes("Plain Name", "tab\tin subject");
}

#[test]
fn a_series_of_ten_numbers_its_mails_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "base\n");
    commit_all(&repo, "base");
    let mut ids = Vec::new();
    for i in 0..10 {
        write_file(dir.path(), "f.txt", &format!("{i}\n"));
        commit_all(&repo, &format!("change {i}"));
        ids.push(common::head_id(&repo).to_string());
    }

    let ours = String::from_utf8(commits_patch(&repo, &ids).unwrap()).unwrap();

    assert!(
        ours.contains("\nSubject: [PATCH 01/10] change 0\n"),
        "{ours}"
    );
    assert_eq!(ours, format_patch(dir.path(), &["-10"]));
}

/// `text` repeated and cut to `len` characters, without trailing blanks.
fn cut(text: &str, len: usize) -> String {
    let repeated: String = text.chars().cycle().take(len).collect();
    repeated.trim_end().to_string()
}

/// One series with a commit per name (and email) and per subject, the shorter list repeated,
/// exported by Browsitory and by `git format-patch`; the two must be byte for byte the same.
fn assert_series_as_git_writes(people: &[(String, String)], subjects: &[String]) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "f.txt", "base\n");
    commit_all(&repo, "base");
    let count = people.len().max(subjects.len());
    let mut ids = Vec::new();
    for i in 0..count {
        let (name, email) = &people[i % people.len()];
        let subject = &subjects[i % subjects.len()];
        write_file(dir.path(), "f.txt", &format!("{i}\n"));
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("f.txt")).unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let author = git2::Signature::new(name, email, &git2::Time::new(1_000_000, 60)).unwrap();
        let parent = repo.head().unwrap().peel_to_commit().unwrap();
        let id = repo
            .commit(Some("HEAD"), &author, &author, subject, &tree, &[&parent])
            .unwrap();
        ids.push(id.to_string());
    }

    let ours = String::from_utf8(commits_patch(&repo, &ids).unwrap()).unwrap();

    let git = format_patch(dir.path(), &[&format!("-{count}")]);
    let (ours_lines, git_lines): (Vec<_>, Vec<_>) = (ours.lines().collect(), git.lines().collect());
    for (n, (a, b)) in ours_lines.iter().zip(&git_lines).enumerate() {
        assert_eq!(a, b, "line {n}");
    }
    assert_eq!(ours, git);
}

/// Names and subjects around every length where git folds or splits a header, with words,
/// specials, tabs and characters outside ASCII, compared with git in one series.
#[test]
fn headers_of_every_length_are_written_as_git_writes_them() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut people = Vec::new();
    for len in 40..=82 {
        people.push((cut("Abcdefg ", len), format!("e{len}@example.com")));
        people.push((cut("Jürgen Ö ", len), "j@example.com".to_string()));
        people.push((cut("Smith, J. (Jr) ", len), "s@example.com".to_string()));
        people.push((
            cut("Ann-Marie! *+/ x_y=z? ", len),
            "a@example.com".to_string(),
        ));
        people.push((
            cut("Abcdefghijklmnopqrstuvwxyz", len),
            "w@example.com".to_string(),
        ));
    }
    let mut subjects = Vec::new();
    for len in 50..=100 {
        subjects.push(cut("a subject line ", len));
        subjects.push(cut("ein Betreff über Ärger ", len));
        subjects.push(cut("tabs\tand words ", len));
        subjects.push(cut("x_y=z? (a) [b] <c> ", len));
        subjects.push(cut("abcdefghijklmnopqrstuvwxyz", len));
    }
    assert_series_as_git_writes(&people, &subjects);
}

/// Folded names meeting their address at every length, subjects folded or split over several
/// lines, and subjects with colour escapes (no columns) and control characters (minus one
/// column each, to git), compared with git in one series.
#[test]
fn folded_lines_escapes_and_controls_are_written_as_git_writes_them() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut people = Vec::new();
    for len in 8..=48 {
        let email = format!("{}@example.com", cut("e", len));
        people.push((cut("Abcdefg hijk ", 120), email.clone()));
        people.push((cut("Jürgen Ö Müller ", 90), email.clone()));
        people.push((cut("Smith, J. (Jr) ", 110), email));
    }
    let mut subjects = Vec::new();
    for len in 100..=230 {
        subjects.push(cut("ü Ärger Öl ", len));
        subjects.push(cut("word words ", len + 60));
    }
    for len in 50..=110 {
        subjects.push(cut(
            "\x1b[31mred\x1b[0m and \x1b[1;32mgreen\x1b[m text ",
            len,
        ));
        subjects.push(cut("a\x01b\x7fc and \x02 words ", len));
    }
    assert_series_as_git_writes(&people, &subjects);
}

/// The author `git am` records for `patch` applied on the change's parent in a copy of `dir`.
fn git_am_author(dir: &Path, patch: &str) -> String {
    let (twin_dir, _twin) = common::twin(dir);
    git_ok(twin_dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    let file = twin_dir.path().join(".git").join("change.patch");
    std::fs::write(&file, patch).unwrap();
    git_ok(twin_dir.path(), &["am", "-q", file.to_str().unwrap()]);
    let output = test_support::git(twin_dir.path(), &["log", "-1", "--format=%an <%ae>|%s"]);
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn git_am_reads_the_author_and_subject_back_unchanged() {
    if !test_support::require_tool("git") {
        return;
    }
    for name in ["Jürgen Müller", "Back\\slash", "Smith, John"] {
        let (dir, repo, id) = commit_change_as(name, "Ünïcode subject");
        let ours = String::from_utf8(commits_patch(&repo, &[id]).unwrap()).unwrap();

        assert_eq!(
            git_am_author(dir.path(), &ours),
            format!("{name} <test@example.com>|Ünïcode subject")
        );
    }
}

// `git mailinfo` drops the double quotes of an encoded name, from git's own patch too.

#[test]
fn git_am_reads_an_encoded_name_with_quotes_as_from_gits_own_patch() {
    if !test_support::require_tool("git") {
        return;
    }
    let name = "Jürgen \"J\" Müller, Jr.";
    let (dir, repo, id) = commit_change_as(name, "Ünïcode subject");
    let ours = String::from_utf8(commits_patch(&repo, &[id]).unwrap()).unwrap();
    let gits = format_patch(dir.path(), &["-1"]);

    assert_eq!(
        git_am_author(dir.path(), &ours),
        git_am_author(dir.path(), &gits)
    );
}

#[test]
fn apply_as_commits_reads_the_author_and_subject_back_unchanged() {
    if !test_support::require_tool("git") {
        return;
    }
    for name in ["Jürgen \"J\" Müller, Jr.", "Back\\slash", "Smith, John"] {
        let (_dir, repo, id) = commit_change_as(name, "Ünïcode subject\n\nbody ü");
        let patch = commits_patch(&repo, std::slice::from_ref(&id)).unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.reset(
            head.parent(0).unwrap().as_object(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();

        apply_patch_as(&repo, &patch, PatchApply::Commits).unwrap();

        let applied = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(applied.author().name().unwrap(), name);
        assert_eq!(applied.message().unwrap(), "Ünïcode subject\n\nbody ü\n");
    }
}
