mod common;

use common::{commit_all, commit_tree, init_repo, write_file};

#[test]
fn blame_file_attributes_all_lines_to_the_single_commit() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "line one\nline two\nline three\n");
    commit_all(&repo, "initial commit");

    let lines = git_core::blame::blame_file(&repo, "HEAD", "file.txt").unwrap();

    assert_eq!(lines.len(), 3);
    let first_commit_id = lines[0].commit_id.clone();
    assert!(lines.iter().all(|l| l.commit_id == first_commit_id));
    assert_eq!(lines[0].content, "line one");
    assert_eq!(lines[0].line_number, 1);
    assert_eq!(lines[0].author_name, "Test User");
    assert_eq!(lines[0].short_id.len(), 7);
}

#[test]
fn blame_file_reattributes_only_the_changed_lines_after_an_edit() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "line one\nline two\nline three\n");
    commit_all(&repo, "first commit");
    let first_commit_id = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();

    write_file(dir.path(), "file.txt", "line one\nCHANGED\nline three\n");
    commit_all(&repo, "second commit");
    let second_commit_id = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();

    let lines = git_core::blame::blame_file(&repo, "HEAD", "file.txt").unwrap();

    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].commit_id, first_commit_id);
    assert_eq!(lines[1].commit_id, second_commit_id);
    assert_eq!(lines[1].content, "CHANGED");
    assert_eq!(lines[2].commit_id, first_commit_id);
}

#[test]
fn blame_file_at_a_specific_historic_commit_only_sees_lines_up_to_that_point() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "line one\n");
    commit_all(&repo, "first commit");
    let first_commit_id = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();

    write_file(dir.path(), "file.txt", "line one\nline two\n");
    commit_all(&repo, "second commit");

    let lines = git_core::blame::blame_file(&repo, &first_commit_id, "file.txt").unwrap();

    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].content, "line one");
}

#[test]
fn blame_file_on_a_missing_path_returns_an_error() {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "file.txt", "content\n");
    commit_all(&repo, "initial commit");

    let result = git_core::blame::blame_file(&repo, "HEAD", "nonexistent.txt");

    assert!(result.is_err());
}

// #839: blame on top of the file's history walk. Each scenario lists the expected owner of
// every line and, when the git CLI is available, compares with `git blame --porcelain`.

const REGULAR: u32 = 0o100644;

fn set_head(repo: &git2::Repository, tip: git2::Oid) {
    repo.reference("refs/heads/main", tip, true, "test")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();
}

/// The owner of each line, as (commit id, content).
fn owners(lines: &[git_core::blame::BlameLine]) -> Vec<(String, String)> {
    lines
        .iter()
        .map(|l| (l.commit_id.clone(), l.content.clone()))
        .collect()
}

fn expect(rows: &[(git2::Oid, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(id, content)| (id.to_string(), (*content).to_string()))
        .collect()
}

/// When the git CLI is available, asserts that `git blame --porcelain` gives every line the
/// same commit as `lines`.
fn assert_matches_git(
    repo: &git2::Repository,
    revision: &str,
    path: &str,
    lines: &[git_core::blame::BlameLine],
) {
    if !test_support::require_tool("git") {
        return;
    }
    let output = test_support::git_command(repo.workdir().unwrap())
        .args(["blame", "--porcelain", revision, "--", path])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Each line's header is "<commit> <original line> <final line>[ <group size>]".
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut git = Vec::new();
    for line in stdout.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        let is_header = fields.len() >= 3
            && fields[0].len() == 40
            && fields[0].bytes().all(|b| b.is_ascii_hexdigit())
            && fields[1].parse::<usize>().is_ok()
            && fields[2].parse::<usize>().is_ok();
        if is_header {
            git.push(fields[0].to_string());
        }
    }
    let ours: Vec<String> = lines.iter().map(|l| l.commit_id.clone()).collect();
    assert_eq!(ours, git, "blame differs from git blame");
}

#[test]
fn each_line_belongs_to_the_commit_that_last_changed_it() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(&repo, &[("f.txt", "a\nb\nc\nd\ne\n", REGULAR)], &[], "c1");
    let c2 = commit_tree(
        &repo,
        &[("f.txt", "a\nb\nX\nc\nd\ne\n", REGULAR)],
        &[c1],
        "insert",
    );
    let c3 = commit_tree(
        &repo,
        &[("f.txt", "a\nb\nX\nc\nD\ne\n", REGULAR)],
        &[c2],
        "edit",
    );
    let c4 = commit_tree(
        &repo,
        &[("f.txt", "b\nX\nc\nD\ne\n", REGULAR)],
        &[c3],
        "delete",
    );
    set_head(&repo, c4);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[(c1, "b"), (c2, "X"), (c1, "c"), (c3, "D"), (c1, "e")])
    );
    assert_eq!(
        lines.iter().map(|l| l.line_number).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    assert_matches_git(&repo, "HEAD", "f.txt", &lines);
}

#[test]
fn follows_a_rename_with_an_edit() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(
        &repo,
        &[("old.txt", "a\nb\nc\nd\ne\n", REGULAR)],
        &[],
        "add",
    );
    let c2 = commit_tree(
        &repo,
        &[("new.txt", "a\nB\nc\nd\ne\n", REGULAR)],
        &[c1],
        "rename and edit",
    );
    let c3 = commit_tree(
        &repo,
        &[("new.txt", "a\nB\nC\nd\ne\n", REGULAR)],
        &[c2],
        "edit",
    );
    set_head(&repo, c3);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "new.txt").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[(c1, "a"), (c2, "B"), (c3, "C"), (c1, "d"), (c1, "e")])
    );
    assert_matches_git(&repo, "HEAD", "new.txt", &lines);
}

#[test]
fn follows_a_file_whose_folder_was_renamed() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(&repo, &[("old/f.txt", "a\nb\nc\n", REGULAR)], &[], "add");
    let c2 = commit_tree(&repo, &[("new/f.txt", "a\nb\nc\n", REGULAR)], &[c1], "move");
    let c3 = commit_tree(&repo, &[("new/f.txt", "a\nB\nc\n", REGULAR)], &[c2], "edit");
    set_head(&repo, c3);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "new/f.txt").unwrap();

    assert_eq!(owners(&lines), expect(&[(c1, "a"), (c3, "B"), (c1, "c")]));
    assert_matches_git(&repo, "HEAD", "new/f.txt", &lines);
}

#[test]
fn a_merge_owns_only_its_resolution_and_each_side_keeps_its_lines() {
    let (_dir, repo) = init_repo();
    let base = commit_tree(&repo, &[("f.txt", "a\nb\nc\nd\ne\n", REGULAR)], &[], "base");
    let main = commit_tree(
        &repo,
        &[("f.txt", "A\nb\nc\nd\ne\n", REGULAR)],
        &[base],
        "main",
    );
    let side = commit_tree(
        &repo,
        &[("f.txt", "a\nb\nc\nd\nE\n", REGULAR)],
        &[base],
        "side",
    );
    let merge = commit_tree(
        &repo,
        &[("f.txt", "A\nb\nc\nM\nE\n", REGULAR)],
        &[main, side],
        "merge",
    );
    set_head(&repo, merge);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[
            (main, "A"),
            (base, "b"),
            (base, "c"),
            (merge, "M"),
            (side, "E")
        ])
    );
    assert_matches_git(&repo, "HEAD", "f.txt", &lines);
}

#[test]
fn a_merge_that_took_one_side_passes_every_line_to_that_side() {
    let (_dir, repo) = init_repo();
    let base = commit_tree(
        &repo,
        &[("f.txt", "a\nb\nc\n", REGULAR), ("k.txt", "1", REGULAR)],
        &[],
        "base",
    );
    let main = commit_tree(
        &repo,
        &[("f.txt", "a\nb\nc\n", REGULAR), ("k.txt", "2", REGULAR)],
        &[base],
        "main",
    );
    let side = commit_tree(
        &repo,
        &[("f.txt", "a\nB\nc\n", REGULAR), ("k.txt", "1", REGULAR)],
        &[base],
        "side",
    );
    let merge = commit_tree(
        &repo,
        &[("f.txt", "a\nB\nc\n", REGULAR), ("k.txt", "2", REGULAR)],
        &[main, side],
        "merge",
    );
    set_head(&repo, merge);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[(base, "a"), (side, "B"), (base, "c")])
    );
    assert_matches_git(&repo, "HEAD", "f.txt", &lines);
}

#[test]
fn a_file_re_added_after_a_delete_starts_at_the_re_add() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(
        &repo,
        &[("f.txt", "a\nb\n", REGULAR), ("k.txt", "k", REGULAR)],
        &[],
        "add",
    );
    let c2 = commit_tree(&repo, &[("k.txt", "k", REGULAR)], &[c1], "delete");
    let c3 = commit_tree(
        &repo,
        &[("f.txt", "a\nb\nc\n", REGULAR), ("k.txt", "k", REGULAR)],
        &[c2],
        "re-add",
    );
    set_head(&repo, c3);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(owners(&lines), expect(&[(c3, "a"), (c3, "b"), (c3, "c")]));
    assert_matches_git(&repo, "HEAD", "f.txt", &lines);
}

#[test]
fn crlf_lines_and_a_last_line_without_a_newline() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(
        &repo,
        &[("f.txt", "one\r\ntwo\r\nthree", REGULAR)],
        &[],
        "add",
    );
    let c2 = commit_tree(
        &repo,
        &[("f.txt", "one\r\nTWO\r\nthree", REGULAR)],
        &[c1],
        "edit",
    );
    set_head(&repo, c2);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[(c1, "one"), (c2, "TWO"), (c1, "three")])
    );
    assert_matches_git(&repo, "HEAD", "f.txt", &lines);
}

#[test]
fn an_empty_file_has_no_lines() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(&repo, &[("f.txt", "", REGULAR)], &[], "add");
    set_head(&repo, c1);

    assert!(git_core::blame::blame_file(&repo, "HEAD", "f.txt")
        .unwrap()
        .is_empty());
}

/// libgit2's blame diffs the whole trees of every commit that changed the file, so it reads
/// every folder of both. Blame reads only the file's path: here an unrelated folder's objects
/// are gone from the object database and blame still answers.
#[test]
fn blame_reads_only_the_files_path_not_the_whole_tree() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(
        &repo,
        &[("f.txt", "a\nb\n", REGULAR), ("z/y.txt", "z\n", REGULAR)],
        &[],
        "add",
    );
    let c2 = commit_tree(
        &repo,
        &[("f.txt", "a\nB\n", REGULAR), ("z/y.txt", "z\n", REGULAR)],
        &[c1],
        "edit",
    );
    set_head(&repo, c2);
    let folder = repo
        .find_commit(c2)
        .unwrap()
        .tree()
        .unwrap()
        .get_name("z")
        .unwrap()
        .id();
    let file = repo.blob(b"z\n").unwrap();
    for id in [folder, file] {
        let hex = id.to_string();
        let path = repo.path().join("objects").join(&hex[..2]).join(&hex[2..]);
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).unwrap();
        std::fs::remove_file(path).unwrap();
    }
    let repo = git2::Repository::open(repo.path()).unwrap();

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(owners(&lines), expect(&[(c1, "a"), (c2, "B")]));
}

/// A commit reached through a short and a long path is examined only after every child on
/// both has passed it its lines (the walk is topological).
#[test]
fn a_commit_reached_by_paths_of_different_lengths_gets_the_lines_of_both() {
    let (_dir, repo) = init_repo();
    let base = commit_tree(&repo, &[("f.txt", "a\nb\nc\n", REGULAR)], &[], "base");
    let edit = commit_tree(&repo, &[("f.txt", "a\nB\nc\n", REGULAR)], &[base], "edit");
    let other = commit_tree(&repo, &[("f.txt", "a\nB\nC\n", REGULAR)], &[edit], "other");
    // The merge takes `c` back from `base` directly; `a` reaches `base` through `edit`.
    let merge = commit_tree(
        &repo,
        &[("f.txt", "a\nB\nc\n", REGULAR)],
        &[other, base],
        "merge",
    );
    set_head(&repo, merge);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[(base, "a"), (edit, "B"), (base, "c")])
    );
    assert_matches_git(&repo, "HEAD", "f.txt", &lines);
}

/// Two renames merged: the parent holds the lines under two paths at once, and each keeps
/// its own path's history.
#[test]
fn lines_reaching_one_commit_under_two_paths_keep_their_own_paths() {
    let (_dir, repo) = init_repo();
    let older = commit_tree(
        &repo,
        &[
            ("f.txt", "a\nb\nc\nd\ne\n", REGULAR),
            ("g.txt", "1\n2\n3\nX\n5\n", REGULAR),
        ],
        &[],
        "older",
    );
    let both = commit_tree(
        &repo,
        &[
            ("f.txt", "A\nb\nc\nd\ne\n", REGULAR),
            ("g.txt", "1\n2\n3\n4\n5\n", REGULAR),
        ],
        &[older],
        "both",
    );
    let rename_f = commit_tree(
        &repo,
        &[
            ("h.txt", "A\nb\nc\nd\ne\n", REGULAR),
            ("g.txt", "1\n2\n3\n4\n5\n", REGULAR),
        ],
        &[both],
        "rename f",
    );
    let rename_g = commit_tree(
        &repo,
        &[
            ("f.txt", "A\nb\nc\nd\ne\n", REGULAR),
            ("h.txt", "1\n2\n3\n4\n5\n", REGULAR),
        ],
        &[both],
        "rename g",
    );
    let merge = commit_tree(
        &repo,
        &[("h.txt", "A\nb\nc\n4\n5\n", REGULAR)],
        &[rename_f, rename_g],
        "merge",
    );
    set_head(&repo, merge);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "h.txt").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[
            (both, "A"),
            (older, "b"),
            (older, "c"),
            (both, "4"),
            (older, "5")
        ])
    );
    assert_matches_git(&repo, "HEAD", "h.txt", &lines);
}

// #1301: `blame.ignoreRevsFile`. Lines of an ignored commit pass to its parent: unchanged
// lines as always, changed ones to the parent's line they most resemble, or by position.

/// Sets `blame.ignoreRevsFile` to `values`, in order, in the repository's own config.
fn ignore_revs_files(repo: &git2::Repository, values: &[&str]) {
    let mut config = repo
        .config()
        .unwrap()
        .open_level(git2::ConfigLevel::Local)
        .unwrap();
    for value in values {
        // "a^" matches no existing value, so each one is added.
        config
            .set_multivar("blame.ignoreRevsFile", "a^", value)
            .unwrap();
    }
}

fn write_revs(repo: &git2::Repository, name: &str, text: &str) {
    std::fs::write(repo.workdir().unwrap().join(name), text).unwrap();
}

#[test]
fn lines_reformatted_by_an_ignored_commit_belong_to_the_commit_before() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(&repo, &[("f", "a\nb\n", REGULAR)], &[], "one");
    let format = commit_tree(&repo, &[("f", "a \nb \n", REGULAR)], &[one], "format");
    set_head(&repo, format);
    write_revs(&repo, ".git-blame-ignore-revs", &format!("{format}\n"));
    ignore_revs_files(&repo, &[".git-blame-ignore-revs"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(owners(&lines), expect(&[(one, "a "), (one, "b ")]));
    assert_matches_git(&repo, "HEAD", "f", &lines);
}

#[test]
fn an_ignored_commit_keeps_the_lines_it_added_that_resemble_nothing_before() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(
        &repo,
        &[("f", "alpha\nbeta\ngamma\ndelta\n", REGULAR)],
        &[],
        "one",
    );
    let format = commit_tree(
        &repo,
        &[("f", "alpha \nbeta\nGAMMA LONG\nzzz\nqqq\ndelta\n", REGULAR)],
        &[one],
        "format",
    );
    let later = commit_tree(
        &repo,
        &[(
            "f",
            "alpha \nbeta\nGAMMA LONG\nzzz\nqqq\ndelta\nx\n",
            REGULAR,
        )],
        &[format],
        "later",
    );
    set_head(&repo, later);
    write_revs(&repo, ".git-blame-ignore-revs", &format!("{format}\n"));
    ignore_revs_files(&repo, &[".git-blame-ignore-revs"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[
            (one, "alpha "),
            (one, "beta"),
            (one, "GAMMA LONG"),
            (format, "zzz"),
            (format, "qqq"),
            (one, "delta"),
            (later, "x"),
        ])
    );
    assert_matches_git(&repo, "HEAD", "f", &lines);
}

#[test]
fn a_changed_line_of_an_ignored_commit_goes_to_the_line_it_resembles_not_the_one_at_its_place() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(
        &repo,
        &[("f", "start\nfoo(alpha, beta)\nbar(gamma)\nend\n", REGULAR)],
        &[],
        "one",
    );
    let format = commit_tree(
        &repo,
        &[(
            "f",
            "start\n// a comment here\nfoo(alpha,beta)\nbar( gamma )\nend\n",
            REGULAR,
        )],
        &[one],
        "format",
    );
    set_head(&repo, format);
    write_revs(&repo, "revs", &format!("{format}\n"));
    ignore_revs_files(&repo, &["revs"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[
            (one, "start"),
            (format, "// a comment here"),
            (one, "foo(alpha,beta)"),
            (one, "bar( gamma )"),
            (one, "end"),
        ])
    );
    assert_matches_git(&repo, "HEAD", "f", &lines);
}

/// The matched line further down the parent's hunk keeps its own owner.
#[test]
fn a_line_an_ignored_commit_changed_keeps_the_owner_of_the_line_it_matches() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(
        &repo,
        &[("f", "start\nfoo(alpha, beta)\nbar(gamma)\nend\n", REGULAR)],
        &[],
        "one",
    );
    let two = commit_tree(
        &repo,
        &[(
            "f",
            "start\nfoo(alpha, beta)\nbar(gamma, delta)\nend\n",
            REGULAR,
        )],
        &[one],
        "two",
    );
    let format = commit_tree(
        &repo,
        &[(
            "f",
            "start\n// a comment here\nfoo(alpha,beta)\nbar( gamma, delta )\nend\n",
            REGULAR,
        )],
        &[two],
        "format",
    );
    set_head(&repo, format);
    write_revs(&repo, "revs", &format!("{format}\n"));
    ignore_revs_files(&repo, &["revs"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[
            (one, "start"),
            (format, "// a comment here"),
            (one, "foo(alpha,beta)"),
            (two, "bar( gamma, delta )"),
            (one, "end"),
        ])
    );
    assert_matches_git(&repo, "HEAD", "f", &lines);
}

/// Each of an ignored commit's hunks is matched on its own.
#[test]
fn every_hunk_of_an_ignored_commit_passes_its_lines_on() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(&repo, &[("f", "alpha\nbeta\ngamma\n", REGULAR)], &[], "one");
    let two = commit_tree(
        &repo,
        &[("f", "alpha\nBETA\ngamma\n", REGULAR)],
        &[one],
        "two",
    );
    let format = commit_tree(
        &repo,
        &[("f", "alpha \nBETA\ngamma \n", REGULAR)],
        &[two],
        "format",
    );
    set_head(&repo, format);
    write_revs(&repo, "revs", &format!("{format}\n"));
    ignore_revs_files(&repo, &["revs"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[(one, "alpha "), (two, "BETA"), (one, "gamma ")])
    );
    assert_matches_git(&repo, "HEAD", "f", &lines);
}

#[test]
fn every_ignore_revs_file_counts_and_comments_are_skipped() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(&repo, &[("f", "a\nb\nc\n", REGULAR)], &[], "one");
    let two = commit_tree(&repo, &[("f", "a \nb\nc\n", REGULAR)], &[one], "two");
    let three = commit_tree(&repo, &[("f", "a \nb\nc \n", REGULAR)], &[two], "three");
    set_head(&repo, three);
    write_revs(
        &repo,
        "first",
        &format!("# formatting\n\n{two}  # rustfmt\n"),
    );
    write_revs(&repo, "second", &format!("{three}\n"));
    ignore_revs_files(&repo, &["first", "second"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(
        owners(&lines),
        expect(&[(one, "a "), (one, "b"), (one, "c ")])
    );
    assert_matches_git(&repo, "HEAD", "f", &lines);
}

/// git stops with "could not open object name list" on a missing file unless its path starts
/// with `:(optional)`. Blame skips it either way: a global
/// `blame.ignoreRevsFile = .git-blame-ignore-revs` must not break blame in every repository
/// without one. Not compared with git, which fails here.
#[test]
fn a_missing_ignore_revs_file_is_skipped() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(&repo, &[("f", "a\nb\n", REGULAR)], &[], "one");
    let two = commit_tree(&repo, &[("f", "a \nb \n", REGULAR)], &[one], "two");
    set_head(&repo, two);
    write_revs(&repo, "revs", &format!("{two}\n"));
    ignore_revs_files(&repo, &["missing", ":(optional)also-missing", "revs"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(owners(&lines), expect(&[(one, "a "), (one, "b ")]));
}

#[test]
fn an_optional_ignore_revs_file_is_read_when_it_exists() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(&repo, &[("f", "a\nb\n", REGULAR)], &[], "one");
    let two = commit_tree(&repo, &[("f", "a \nb \n", REGULAR)], &[one], "two");
    set_head(&repo, two);
    write_revs(&repo, "revs", &format!("{two}\n"));
    ignore_revs_files(&repo, &[":(optional)revs"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(owners(&lines), expect(&[(one, "a "), (one, "b ")]));
}

/// git's docs say an empty value resets the list, but git keeps the config values in a sorted
/// list, where the empty one comes first and so drops nothing.
#[test]
fn an_empty_ignore_revs_file_value_drops_nothing() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(&repo, &[("f", "a\nb\n", REGULAR)], &[], "one");
    let two = commit_tree(&repo, &[("f", "a \nb \n", REGULAR)], &[one], "two");
    set_head(&repo, two);
    write_revs(&repo, "revs", &format!("{two}\n"));
    ignore_revs_files(&repo, &["revs", ""]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(owners(&lines), expect(&[(one, "a "), (one, "b ")]));
    assert_matches_git(&repo, "HEAD", "f", &lines);
}

#[test]
fn an_ignored_root_commit_keeps_its_lines() {
    let (_dir, repo) = init_repo();
    let one = commit_tree(&repo, &[("f", "a\nb\n", REGULAR)], &[], "one");
    let two = commit_tree(&repo, &[("f", "a\nB\n", REGULAR)], &[one], "two");
    set_head(&repo, two);
    write_revs(&repo, "revs", &format!("{one}\n"));
    ignore_revs_files(&repo, &["revs"]);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f").unwrap();

    assert_eq!(owners(&lines), expect(&[(one, "a"), (two, "B")]));
    assert_matches_git(&repo, "HEAD", "f", &lines);
}

// #1302: each line's number in its own commit and the file before that commit, as
// `git blame --porcelain` gives them (`<commit> <orig line> <final line>` and `previous`).

/// (orig line number, previous commit and path) of each line.
type Origins = Vec<(usize, Option<(String, String)>)>;

fn origins(lines: &[git_core::blame::BlameLine]) -> Origins {
    lines
        .iter()
        .map(|l| {
            (
                l.orig_line_number,
                l.previous
                    .as_ref()
                    .map(|p| (p.commit_id.clone(), p.path.clone())),
            )
        })
        .collect()
}

/// When the git CLI is available, asserts that `git blame --porcelain` gives every line the
/// same original line number and `previous` as `lines`.
fn assert_origins_match_git(
    repo: &git2::Repository,
    path: &str,
    lines: &[git_core::blame::BlameLine],
) {
    if !test_support::require_tool("git") {
        return;
    }
    let output = test_support::git_command(repo.workdir().unwrap())
        .args(["blame", "--porcelain", "HEAD", "--", path])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    // A commit's `previous` follows its first header; later headers of it repeat none.
    let mut previous_of = std::collections::HashMap::new();
    let mut current = String::new();
    let mut rows: Vec<(String, usize)> = Vec::new();
    for line in stdout.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        let is_header = fields.len() >= 3
            && fields[0].len() == 40
            && fields[0].bytes().all(|b| b.is_ascii_hexdigit())
            && fields[1].parse::<usize>().is_ok()
            && fields[2].parse::<usize>().is_ok();
        if is_header {
            current = fields[0].to_string();
            previous_of.entry(current.clone()).or_insert(None);
            rows.push((current.clone(), fields[1].parse().unwrap()));
        } else if let Some(rest) = line.strip_prefix("previous ") {
            let (commit, file) = rest.split_once(' ').unwrap();
            previous_of.insert(
                current.clone(),
                Some((commit.to_string(), file.to_string())),
            );
        }
    }
    let git: Origins = rows
        .into_iter()
        .map(|(commit, orig)| (orig, previous_of[&commit].clone()))
        .collect();
    assert_eq!(origins(lines), git, "origins differ from git blame");
}

fn previous(commit: git2::Oid, path: &str) -> Option<(String, String)> {
    Some((commit.to_string(), path.to_string()))
}

#[test]
fn each_line_knows_its_number_in_its_commit_and_the_file_before_that_commit() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(&repo, &[("f.txt", "a\nb\nc\n", REGULAR)], &[], "c1");
    let c2 = commit_tree(&repo, &[("f.txt", "X\na\nb\nc\n", REGULAR)], &[c1], "c2");
    let c3 = commit_tree(&repo, &[("f.txt", "X\na\nb\nC\n", REGULAR)], &[c2], "c3");
    set_head(&repo, c3);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(
        origins(&lines),
        vec![
            (1, previous(c1, "f.txt")),
            (1, None),
            (2, None),
            (4, previous(c2, "f.txt")),
        ]
    );
    assert_origins_match_git(&repo, "f.txt", &lines);
}

#[test]
fn the_file_before_a_rename_with_an_edit_is_at_its_old_path() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(
        &repo,
        &[("old.txt", "a\nb\nc\nd\ne\n", REGULAR)],
        &[],
        "add",
    );
    let c2 = commit_tree(
        &repo,
        &[("new.txt", "a\nB\nc\nd\ne\n", REGULAR)],
        &[c1],
        "rename and edit",
    );
    let c3 = commit_tree(
        &repo,
        &[("new.txt", "a\nB\nC\nd\ne\n", REGULAR)],
        &[c2],
        "edit",
    );
    set_head(&repo, c3);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "new.txt").unwrap();

    assert_eq!(
        origins(&lines),
        vec![
            (1, None),
            (2, previous(c1, "old.txt")),
            (3, previous(c2, "new.txt")),
            (4, None),
            (5, None),
        ]
    );
    assert_origins_match_git(&repo, "new.txt", &lines);
}

/// A line last changed before a rename: its commit's file is at the old path, and so is the
/// file before it.
#[test]
fn a_line_changed_before_a_rename_has_the_old_path_before_it() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(&repo, &[("old.txt", "a\nb\nc\nd\n", REGULAR)], &[], "add");
    let c2 = commit_tree(
        &repo,
        &[("old.txt", "a\nB\nc\nd\n", REGULAR)],
        &[c1],
        "edit",
    );
    let c3 = commit_tree(
        &repo,
        &[("new.txt", "a\nB\nc\nd\n", REGULAR)],
        &[c2],
        "rename",
    );
    set_head(&repo, c3);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "new.txt").unwrap();

    assert_eq!(
        origins(&lines),
        vec![
            (1, None),
            (2, previous(c1, "old.txt")),
            (3, None),
            (4, None),
        ]
    );
    assert_origins_match_git(&repo, "new.txt", &lines);
}

#[test]
fn a_file_added_after_the_root_commit_has_nothing_before_it() {
    let (_dir, repo) = init_repo();
    let c1 = commit_tree(&repo, &[("k.txt", "k\n", REGULAR)], &[], "c1");
    let c2 = commit_tree(
        &repo,
        &[("k.txt", "k\n", REGULAR), ("f.txt", "a\nb\n", REGULAR)],
        &[c1],
        "add f",
    );
    set_head(&repo, c2);

    let lines = git_core::blame::blame_file(&repo, "HEAD", "f.txt").unwrap();

    assert_eq!(origins(&lines), vec![(1, None), (2, None)]);
    assert_origins_match_git(&repo, "f.txt", &lines);
}
