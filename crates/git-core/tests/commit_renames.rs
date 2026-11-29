//! Rename detection in a commit's file list and line counts (#709), checked against
//! `git diff --numstat -M` of the commit and its first parent.
mod common;

use std::path::Path;

use common::{commit_tree, init_repo};
use git2::Oid;
use git_core::commit_stats::{commit_stats, CommitStats};
use git_core::diff::{commit_changed_files, ChangedFile, CommitFiles};

const BLOB: u32 = 0o100644;

/// `count` lines that no other file of a test shares.
fn text(name: &str, count: u32) -> String {
    (1..=count).map(|n| format!("{name} line {n}\n")).collect()
}

fn renamed(old_path: &str, path: &str) -> ChangedFile {
    ChangedFile {
        path: path.into(),
        old_path: Some(old_path.into()),
    }
}

fn changed(path: &str) -> ChangedFile {
    ChangedFile {
        path: path.into(),
        old_path: None,
    }
}

fn files_of(repo: &git2::Repository, commit: Oid) -> CommitFiles {
    let mut listed = commit_changed_files(repo, &commit.to_string()).unwrap();
    listed.files.sort_by(|a, b| a.path.cmp(&b.path));
    listed
}

fn stats_of(repo: &git2::Repository, commit: Oid) -> CommitStats {
    commit_stats(repo, &commit.to_string(), true, 100, None)
        .unwrap()
        .expect("under the cap")
}

/// Each file of `stats` as git's numstat writes it: `+ins -del path` or `+ins -del old => new`,
/// sorted.
fn numstat(stats: &CommitStats) -> Vec<String> {
    let mut lines: Vec<String> = stats
        .files
        .iter()
        .map(|file| {
            let counts = if file.binary {
                "- -".to_string()
            } else {
                format!("+{} -{}", file.insertions, file.deletions)
            };
            match &file.old_path {
                Some(old) => format!("{counts} {old} => {}", file.path),
                None => format!("{counts} {}", file.path),
            }
        })
        .collect();
    lines.sort();
    lines
}

/// git's `diff --numstat -M` from `commit`'s first parent, in `numstat`'s form, and its stderr.
fn git_numstat(dir: &Path, commit: Oid) -> (Vec<String>, String) {
    let range = format!("{commit}^");
    let output = test_support::git(
        dir,
        &["diff", "--numstat", "-M", "-z", &range, &commit.to_string()],
    );
    assert!(output.status.success(), "{output:?}");
    let out = String::from_utf8(output.stdout).unwrap();
    let mut fields = out.split('\0');
    let mut lines = Vec::new();
    while let Some(field) = fields.next().filter(|f| !f.is_empty()) {
        let mut parts = field.splitn(3, '\t');
        let (ins, del) = (parts.next().unwrap(), parts.next().unwrap());
        let counts = if ins == "-" {
            "- -".to_string()
        } else {
            format!("+{ins} -{del}")
        };
        let path = parts.next().unwrap();
        lines.push(if path.is_empty() {
            let old = fields.next().unwrap();
            let new = fields.next().unwrap();
            format!("{counts} {old} => {new}")
        } else {
            format!("{counts} {path}")
        });
    }
    lines.sort();
    (lines, String::from_utf8(output.stderr).unwrap())
}

/// The stats' files are the listed files, renames included.
fn assert_stats_match_the_list(stats: &CommitStats, listed: &CommitFiles) {
    let mut from_stats: Vec<ChangedFile> = stats
        .files
        .iter()
        .map(|file| ChangedFile {
            path: file.path.clone(),
            old_path: file.old_path.clone(),
        })
        .collect();
    from_stats.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(from_stats, listed.files);
    assert_eq!(stats.files_changed, listed.files.len());
}

#[test]
fn a_pure_move_is_one_renamed_file_without_line_changes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let body = text("moved", 100);
    let base = commit_tree(&repo, &[("old.txt", &body, BLOB)], &[], "base");
    let moved = commit_tree(&repo, &[("dir/new.txt", &body, BLOB)], &[base], "move");

    let listed = files_of(&repo, moved);
    let stats = stats_of(&repo, moved);

    assert_eq!(listed.files, vec![renamed("old.txt", "dir/new.txt")]);
    assert!(!listed.renames_skipped);
    assert_eq!(
        (stats.files_changed, stats.insertions, stats.deletions),
        (1, 0, 0)
    );
    assert_eq!(numstat(&stats), ["+0 -0 old.txt => dir/new.txt"]);
    assert_eq!(numstat(&stats), git_numstat(dir.path(), moved).0);
    assert_stats_match_the_list(&stats, &listed);
}

#[test]
fn a_move_with_edits_counts_only_the_edits() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let body = text("moved", 20);
    let edited = body.replace("moved line 5\n", "moved line five\n") + "an added line\n";
    let base = commit_tree(
        &repo,
        &[("old.txt", &body, BLOB), ("same.txt", "same\n", BLOB)],
        &[],
        "base",
    );
    let next = commit_tree(
        &repo,
        &[
            ("new.txt", &edited, BLOB),
            ("same.txt", "same\nmore\n", BLOB),
            ("added.txt", "added\n", BLOB),
        ],
        &[base],
        "move and edit",
    );

    let listed = files_of(&repo, next);
    let stats = stats_of(&repo, next);

    assert_eq!(
        listed.files,
        vec![
            changed("added.txt"),
            renamed("old.txt", "new.txt"),
            changed("same.txt")
        ]
    );
    assert_eq!(
        (stats.files_changed, stats.insertions, stats.deletions),
        (3, 4, 1)
    );
    assert_eq!(numstat(&stats), git_numstat(dir.path(), next).0);
    assert_stats_match_the_list(&stats, &listed);
}

/// A rewrite below git's 50% similarity is a removed and an added file, as in git.
#[test]
fn a_file_mostly_rewritten_under_a_new_name_is_removed_and_added() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    let base = commit_tree(&repo, &[("old.txt", &text("old", 10), BLOB)], &[], "base");
    let body = text("old", 2) + &text("new", 8);
    let next = commit_tree(&repo, &[("new.txt", &body, BLOB)], &[base], "rewrite");

    let listed = files_of(&repo, next);
    let stats = stats_of(&repo, next);

    assert_eq!(listed.files, vec![changed("new.txt"), changed("old.txt")]);
    assert_eq!(numstat(&stats), git_numstat(dir.path(), next).0);
    assert_stats_match_the_list(&stats, &listed);
}

/// base: a1..a3 and x; next: b1..b3 (a1..a3 with one line changed each) and y (x unchanged).
fn three_edited_moves_and_one_exact(repo: &git2::Repository) -> (Oid, Oid) {
    let originals: Vec<String> = (1..=3).map(|n| text(&format!("file{n}"), 20)).collect();
    let edited: Vec<String> = originals
        .iter()
        .map(|body| body.replacen("line 3\n", "line three\n", 1))
        .collect();
    let exact = text("exact", 20);
    let base = commit_tree(
        repo,
        &[
            ("a1.txt", &originals[0], BLOB),
            ("a2.txt", &originals[1], BLOB),
            ("a3.txt", &originals[2], BLOB),
            ("x.txt", &exact, BLOB),
        ],
        &[],
        "base",
    );
    let next = commit_tree(
        repo,
        &[
            ("b1.txt", &edited[0], BLOB),
            ("b2.txt", &edited[1], BLOB),
            ("b3.txt", &edited[2], BLOB),
            ("y.txt", &exact, BLOB),
        ],
        &[base],
        "move everything",
    );
    (base, next)
}

/// Over `diff.renameLimit` (git's rule: after exact renames, more removed × added files than
/// the limit squared), only exact renames are paired, as git does, and the list says so.
#[test]
fn over_the_rename_limit_only_exact_moves_pair() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    repo.config()
        .unwrap()
        .set_i32("diff.renameLimit", 2)
        .unwrap();
    let (_base, next) = three_edited_moves_and_one_exact(&repo);

    let listed = files_of(&repo, next);
    let stats = stats_of(&repo, next);

    assert_eq!(
        listed.files,
        vec![
            changed("a1.txt"),
            changed("a2.txt"),
            changed("a3.txt"),
            changed("b1.txt"),
            changed("b2.txt"),
            changed("b3.txt"),
            renamed("x.txt", "y.txt"),
        ]
    );
    assert!(listed.renames_skipped);
    let (git_lines, git_stderr) = git_numstat(dir.path(), next);
    assert!(
        git_stderr.contains("rename detection was skipped"),
        "{git_stderr}"
    );
    assert_eq!(numstat(&stats), git_lines);
    assert_stats_match_the_list(&stats, &listed);
}

#[test]
fn within_the_rename_limit_every_move_pairs() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    repo.config()
        .unwrap()
        .set_i32("diff.renameLimit", 3)
        .unwrap();
    let (_base, next) = three_edited_moves_and_one_exact(&repo);

    let listed = files_of(&repo, next);
    let stats = stats_of(&repo, next);

    assert_eq!(
        listed.files,
        vec![
            renamed("a1.txt", "b1.txt"),
            renamed("a2.txt", "b2.txt"),
            renamed("a3.txt", "b3.txt"),
            renamed("x.txt", "y.txt"),
        ]
    );
    assert!(!listed.renames_skipped);
    let (git_lines, git_stderr) = git_numstat(dir.path(), next);
    assert!(git_stderr.is_empty(), "{git_stderr}");
    assert_eq!(numstat(&stats), git_lines);
    assert_stats_match_the_list(&stats, &listed);
}

/// Without `diff.renameLimit`, git's default of 1000 applies: 1001 × 1001 moved files is over
/// it (exact moves don't count).
#[test]
fn the_default_rename_limit_is_gits() {
    let (_dir, repo) = init_repo();
    let mut old = repo.treebuilder(None).unwrap();
    let mut new = repo.treebuilder(None).unwrap();
    for n in 0..1001 {
        let body = text(&format!("f{n}"), 3);
        let edited = format!("{body}more\n");
        old.insert(
            format!("old{n}.txt"),
            repo.blob(body.as_bytes()).unwrap(),
            BLOB as i32,
        )
        .unwrap();
        new.insert(
            format!("new{n}.txt"),
            repo.blob(edited.as_bytes()).unwrap(),
            BLOB as i32,
        )
        .unwrap();
    }
    let sig = repo.signature().unwrap();
    let old_tree = repo.find_tree(old.write().unwrap()).unwrap();
    let base = repo
        .commit(None, &sig, &sig, "base", &old_tree, &[])
        .unwrap();
    let new_tree = repo.find_tree(new.write().unwrap()).unwrap();
    let parent = repo.find_commit(base).unwrap();
    let next = repo
        .commit(None, &sig, &sig, "next", &new_tree, &[&parent])
        .unwrap();

    let listed = files_of(&repo, next);

    assert!(listed.renames_skipped);
    assert_eq!(listed.files.len(), 2002);
}

/// `count` files each moved unchanged to a new name, in one commit.
fn exact_moves(repo: &git2::Repository, count: usize) -> Oid {
    let mut old = repo.treebuilder(None).unwrap();
    let mut new = repo.treebuilder(None).unwrap();
    for n in 0..count {
        let blob = repo.blob(format!("{n}\n").as_bytes()).unwrap();
        old.insert(format!("old{n}.txt"), blob, BLOB as i32)
            .unwrap();
        new.insert(format!("new{n}.txt"), blob, BLOB as i32)
            .unwrap();
    }
    let sig = repo.signature().unwrap();
    let old_tree = repo.find_tree(old.write().unwrap()).unwrap();
    let base = repo
        .commit(None, &sig, &sig, "base", &old_tree, &[])
        .unwrap();
    let new_tree = repo.find_tree(new.write().unwrap()).unwrap();
    let parent = repo.find_commit(base).unwrap();
    repo.commit(None, &sig, &sig, "move", &new_tree, &[&parent])
        .unwrap()
}

/// Files moved unchanged pair whatever `diff.renameLimit` says, as in git, up to exactly
/// 5000 × 5000 removed and added files.
#[test]
fn up_to_five_thousand_files_moved_unchanged_all_pair() {
    let (_dir, repo) = init_repo();
    repo.config()
        .unwrap()
        .set_i32("diff.renameLimit", 2)
        .unwrap();
    for count in [150, 5000] {
        let listed = files_of(&repo, exact_moves(&repo, count));

        assert!(!listed.renames_skipped, "{count}");
        assert_eq!(listed.files.len(), count);
        assert!(listed.files.iter().all(|file| file.old_path.is_some()));
    }
}

/// libgit2 pairs files moved unchanged by comparing every removed with every added file, so a
/// commit with more than 5000 × 5000 of them pairs none (git hashes them and would): its list
/// says rename detection was skipped.
#[test]
fn past_five_thousand_removed_and_added_files_nothing_pairs() {
    let (_dir, repo) = init_repo();
    let mut old = repo.treebuilder(None).unwrap();
    let mut new = repo.treebuilder(None).unwrap();
    for n in 0..5001 {
        let blob = repo.blob(format!("{n}\n").as_bytes()).unwrap();
        old.insert(format!("old{n}.txt"), blob, BLOB as i32)
            .unwrap();
        new.insert(format!("new{n}.txt"), blob, BLOB as i32)
            .unwrap();
    }
    let sig = repo.signature().unwrap();
    let old_tree = repo.find_tree(old.write().unwrap()).unwrap();
    let base = repo
        .commit(None, &sig, &sig, "base", &old_tree, &[])
        .unwrap();
    let new_tree = repo.find_tree(new.write().unwrap()).unwrap();
    let parent = repo.find_commit(base).unwrap();
    let next = repo
        .commit(None, &sig, &sig, "next", &new_tree, &[&parent])
        .unwrap();

    let listed = files_of(&repo, next);

    assert!(listed.renames_skipped);
    assert_eq!(listed.files.len(), 10002);
}

/// `diff.renameLimit = 0` means no limit in git (it then uses 32767).
#[test]
fn a_rename_limit_of_zero_is_no_limit() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    repo.config()
        .unwrap()
        .set_i32("diff.renameLimit", 0)
        .unwrap();
    let (_base, next) = three_edited_moves_and_one_exact(&repo);

    let listed = files_of(&repo, next);
    let stats = stats_of(&repo, next);

    assert_eq!(listed.files.len(), 4);
    assert!(listed.files.iter().all(|file| file.old_path.is_some()));
    assert!(!listed.renames_skipped);
    assert_eq!(numstat(&stats), git_numstat(dir.path(), next).0);
}
