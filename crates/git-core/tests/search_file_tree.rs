//! The `file:` and `tree:` search keys (#1257): `file:` matches the commits that changed the file
//! at exactly that path against their first parent, `tree:` the commits whose tree holds a file
//! matching a pattern. Both are checked against the git CLI: `file:` against
//! `git diff-tree --name-only` (first parent, or `--root`), `tree:` against `git diff-tree` from
//! the empty tree with the pattern as a pathspec.
mod common;

use std::path::Path;
use std::time::Duration;

use common::{commit_tree, init_repo};
use git2::{Oid, Repository, Signature, Time};
use git_core::graph::GraphSelection;
use git_core::search::{
    count_search_matches, parse_query, search_commits, PageLimits, SearchError,
};

const FILE: u32 = 0o100644;
const EXEC: u32 = 0o100755;
const T0: i64 = 1_773_057_600;

const WHOLE: PageLimits = PageLimits {
    matches: usize::MAX,
    scan: usize::MAX,
    time: Duration::MAX,
};

/// `commit_tree`, authored and committed at `seconds` after the epoch, on no branch.
fn commit_at(
    repo: &Repository,
    files: &[(&str, &str, u32)],
    parents: &[Oid],
    message: &str,
    seconds: i64,
) -> Oid {
    let tree = repo
        .find_commit(commit_tree(repo, files, parents, message))
        .unwrap()
        .tree()
        .unwrap();
    let sig = Signature::new("Test User", "test@example.com", &Time::new(seconds, 0)).unwrap();
    let parents: Vec<git2::Commit> = parents
        .iter()
        .map(|id| repo.find_commit(*id).unwrap())
        .collect();
    let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
    repo.commit(None, &sig, &sig, message, &tree, &parent_refs)
        .unwrap()
}

/// One linear history on `main`, oldest first:
///
/// 1. `root`: `src/lib.rs`, `docs/guide.md`, `docs/my notes.txt`, `README.md`
/// 2. `edit lib`: `src/lib.rs` changes
/// 3. `add library`: adds `src/library.rs`
/// 4. `lib executable`: `src/lib.rs` changes only its mode
/// 5. `bracket file`: adds `a[1].txt`
/// 6. `a1`: adds `a1.txt`, a name the pattern `a[1].txt` matches
/// 7. `both`: changes `src/lib.rs`, `a[1].txt` and `a1.txt`, adds `notes.txt`; only `a1.txt`'s
///    and `notes.txt`'s new lines say "needle"
/// 8. `remove lib`: deletes `src/lib.rs`
/// 9. `guide becomes folder`: `docs/guide.md` becomes `docs/guide.md/part.md`
fn history(repo: &Repository) {
    let mut files: Vec<(&str, &str, u32)> = vec![
        ("src/lib.rs", "l", FILE),
        ("docs/guide.md", "g", FILE),
        ("docs/my notes.txt", "n", FILE),
        ("README.md", "r", FILE),
    ];
    let set = |files: &mut Vec<(&'static str, &'static str, u32)>,
               path: &'static str,
               contents: &'static str,
               mode: u32| {
        files.retain(|(p, _, _)| *p != path);
        files.push((path, contents, mode));
    };
    let mut parent = commit_at(repo, &files, &[], "root", T0);
    let mut step = |files: &[(&str, &str, u32)], message: &str, n: i64| {
        parent = commit_at(repo, files, &[parent], message, T0 + n * 10);
        parent
    };
    set(&mut files, "src/lib.rs", "l2", FILE);
    step(&files, "edit lib", 1);
    set(&mut files, "src/library.rs", "x", FILE);
    step(&files, "add library", 2);
    set(&mut files, "src/lib.rs", "l2", EXEC);
    step(&files, "lib executable", 3);
    set(&mut files, "a[1].txt", "b", FILE);
    step(&files, "bracket file", 4);
    set(&mut files, "a1.txt", "one", FILE);
    step(&files, "a1", 5);
    set(&mut files, "src/lib.rs", "l3", EXEC);
    set(&mut files, "a[1].txt", "b2", FILE);
    set(&mut files, "a1.txt", "two needle", FILE);
    set(&mut files, "notes.txt", "needle", FILE);
    step(&files, "both", 6);
    files.retain(|(p, _, _)| *p != "src/lib.rs");
    step(&files, "remove lib", 7);
    files.retain(|(p, _, _)| *p != "docs/guide.md");
    set(&mut files, "docs/guide.md/part.md", "g", FILE);
    let tip = step(&files, "guide becomes folder", 8);
    repo.reference("refs/heads/main", tip, true, "test")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();
}

fn search(repo: &Repository, query: &str) -> Result<Vec<String>, SearchError> {
    Ok(search_commits(
        repo,
        &parse_query(query)?,
        &GraphSelection::default(),
        None,
        WHOLE,
        &|| false,
    )?
    .commits
    .into_iter()
    .map(|c| c.summary)
    .collect())
}

fn summaries(repo: &Repository, query: &str) -> Vec<String> {
    search(repo, query).unwrap_or_else(|e| panic!("{query}: {e}"))
}

fn git_lines(dir: &Path, args: &[&str]) -> Vec<String> {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

/// Every commit of every branch as git lists them (`git rev-list --branches`), newest first,
/// with its summary and parents.
fn git_commits(dir: &Path) -> Vec<(String, String, Vec<String>)> {
    git_lines(dir, &["log", "--branches", "--format=%H%x09%s%x09%P"])
        .into_iter()
        .map(|line| {
            let mut parts = line.split('\t');
            let id = parts.next().unwrap().to_string();
            let summary = parts.next().unwrap().to_string();
            let parents = parts
                .next()
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_string)
                .collect();
            (id, summary, parents)
        })
        .collect()
}

/// The summaries of the commits git says changed exactly `path` against their first parent.
fn git_changed(dir: &Path, path: &str) -> Vec<String> {
    git_commits(dir)
        .into_iter()
        .filter(|(id, _, parents)| {
            let changed = match parents.first() {
                None => git_lines(
                    dir,
                    &[
                        "diff-tree",
                        "-r",
                        "--name-only",
                        "--no-commit-id",
                        "--root",
                        id,
                    ],
                ),
                Some(first) => git_lines(
                    dir,
                    &[
                        "diff-tree",
                        "-r",
                        "--name-only",
                        "--no-commit-id",
                        first,
                        id,
                    ],
                ),
            };
            changed.iter().any(|changed| changed == path)
        })
        .map(|(_, summary, _)| summary)
        .collect()
}

/// The summaries of the commits whose tree git says holds a file `pattern` (a pathspec) matches.
fn git_tree_holds(dir: &Path, repo: &Repository, pattern: &str) -> Vec<String> {
    let empty = repo.treebuilder(None).unwrap().write().unwrap().to_string();
    git_commits(dir)
        .into_iter()
        .filter(|(id, _, _)| {
            !git_lines(
                dir,
                &[
                    "diff-tree",
                    "-r",
                    "--name-only",
                    "--no-commit-id",
                    &empty,
                    id,
                    "--",
                    pattern,
                ],
            )
            .is_empty()
        })
        .map(|(_, summary, _)| summary)
        .collect()
}

#[test]
fn file_matches_changes_to_exactly_that_file() {
    let (_dir, repo) = init_repo();
    history(&repo);

    assert_eq!(
        summaries(&repo, "file:src/lib.rs"),
        ["remove lib", "both", "lib executable", "edit lib", "root"]
    );
    assert!(
        summaries(&repo, "file:src").is_empty(),
        "a folder is no file"
    );
    assert!(!summaries(&repo, "path:src").is_empty());
    assert!(
        summaries(&repo, "file:src/lib").is_empty(),
        "a name prefix is no match"
    );
    assert!(
        summaries(&repo, "file:SRC/lib.rs").is_empty(),
        "paths are case-sensitive"
    );
    assert_eq!(
        summaries(&repo, "file:a[1].txt"),
        ["both", "bracket file"],
        "no pattern: [1] is part of the name"
    );
    assert_eq!(
        summaries(&repo, "path:a[1].txt"),
        ["both", "a1", "bracket file"]
    );
    assert_eq!(
        summaries(&repo, "file:docs/guide.md"),
        ["guide becomes folder", "root"]
    );
    assert_eq!(
        summaries(&repo, "file:docs/guide.md/part.md"),
        ["guide becomes folder"]
    );
    assert_eq!(summaries(&repo, r#"file:"docs/my notes.txt""#), ["root"]);
    assert_eq!(
        summaries(&repo, "FILE:src/library.rs"),
        ["add library"],
        "keys ignore case"
    );
    assert!(summaries(&repo, "file:nowhere").is_empty());
    assert_eq!(summaries(&repo, "-file:src/lib.rs file:a1.txt"), ["a1"]);
    assert_eq!(
        summaries(&repo, "file:src/library.rs or file:notes.txt"),
        ["both", "add library"]
    );
}

#[test]
fn file_agrees_with_git_diff_tree() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    history(&repo);
    for path in [
        "src/lib.rs",
        "src/library.rs",
        "a[1].txt",
        "a1.txt",
        "notes.txt",
        "docs/guide.md",
        "docs/guide.md/part.md",
        "docs/my notes.txt",
        "README.md",
        "src",
        "docs",
    ] {
        let query = format!("file:\"{path}\"");
        assert_eq!(
            summaries(&repo, &query),
            git_changed(dir.path(), path),
            "{query}"
        );
    }
}

/// A `file:` term's `contents:` scope is that file alone: not a folder of the same name the
/// commit puts in its place, and a `path:` term next to it still adds its own files.
#[test]
fn contents_of_a_file_term_skips_a_folder_of_the_same_name() {
    let (_dir, repo) = init_repo();
    let file = commit_at(&repo, &[("x", "plain\n", FILE)], &[], "file", T0);
    let folder = commit_at(
        &repo,
        &[("x/y", "needle\n", FILE), ("z", "needle\n", FILE)],
        &[file],
        "folder",
        T0 + 10,
    );
    repo.reference("refs/heads/main", folder, true, "test")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();

    assert_eq!(summaries(&repo, "file:x"), ["folder", "file"]);
    assert!(summaries(&repo, "file:x contents:needle").is_empty());
    assert_eq!(
        summaries(&repo, "file:x contents:plain"),
        ["folder", "file"]
    );
    assert_eq!(summaries(&repo, "path:x contents:needle"), ["folder"]);
    assert_eq!(
        summaries(&repo, "path:z file:x contents:needle"),
        ["folder"],
        "z, a path: term's file, says needle"
    );
}

#[test]
fn contents_looks_only_at_the_files_of_top_level_file_terms() {
    let (_dir, repo) = init_repo();
    history(&repo);

    assert_eq!(summaries(&repo, "contents:needle"), ["both"]);
    assert!(summaries(&repo, "file:src/lib.rs contents:needle").is_empty());
    assert!(
        summaries(&repo, "file:a[1].txt contents:needle").is_empty(),
        "a[1].txt is not a pattern that takes in a1.txt"
    );
    assert_eq!(summaries(&repo, "path:a[1].txt contents:needle"), ["both"]);
    assert_eq!(summaries(&repo, "file:a1.txt contents:needle"), ["both"]);
    assert_eq!(
        summaries(&repo, "file:src/lib.rs file:notes.txt contents:needle"),
        ["both"],
        "the scope is the files of every top-level file: term"
    );
    assert!(
        summaries(&repo, "file:src/lib.rs file:a[1].txt contents:needle").is_empty(),
        "neither file says needle; a1.txt, which does, is not in the scope"
    );
    assert_eq!(
        summaries(&repo, "file:notes.txt path:src contents:needle"),
        ["both"],
        "the scope is the files of every top-level path: and file: term"
    );
    assert_eq!(
        summaries(&repo, "path:src (file:notes.txt or file:x) contents:needle"),
        Vec::<String>::new(),
        "a file: term under or does not scope contents:"
    );
    assert_eq!(
        summaries(&repo, "file:src/lib.rs contents:l3"),
        ["remove lib", "both"],
        "added in both, removed with the file"
    );
}

#[test]
fn tree_matches_commits_whose_tree_holds_a_matching_file() {
    let (_dir, repo) = init_repo();
    history(&repo);
    let all = [
        "guide becomes folder",
        "remove lib",
        "both",
        "a1",
        "bracket file",
        "lib executable",
        "add library",
        "edit lib",
        "root",
    ];

    assert_eq!(summaries(&repo, "tree:src/lib.rs"), all[2..]);
    assert_eq!(summaries(&repo, "tree:src/library.rs"), all[..7]);
    assert_eq!(summaries(&repo, "tree:src"), all);
    assert_eq!(summaries(&repo, "tree:src/"), all);
    assert!(summaries(&repo, "tree:src/lib").is_empty());
    assert!(summaries(&repo, "tree:SRC").is_empty());
    assert_eq!(summaries(&repo, "tree:docs/guide.md"), all);
    assert_eq!(summaries(&repo, "tree:docs/guide.md/part.md"), all[..1]);
    assert_eq!(summaries(&repo, "tree:*.md"), all);
    assert_eq!(summaries(&repo, "tree:docs/*.md"), all);
    assert_eq!(summaries(&repo, "tree:*/part.md"), all[..1]);
    assert_eq!(summaries(&repo, "tree:a[1].txt"), all[..5]);
    assert_eq!(summaries(&repo, "tree:notes.txt"), all[..3]);
    assert_eq!(summaries(&repo, "tree:*.txt"), all);
    assert_eq!(summaries(&repo, r#"tree:"docs/my notes.txt""#), all);
    assert_eq!(summaries(&repo, "Tree:*.rs"), all);
    assert!(summaries(&repo, "tree:*.java").is_empty());
    assert_eq!(summaries(&repo, "-tree:src/lib.rs"), all[..2]);
    assert_eq!(summaries(&repo, "tree:src/lib.rs -tree:a1.txt"), all[4..]);
    assert_eq!(
        summaries(&repo, "tree:notes.txt or file:src/library.rs"),
        ["guide becomes folder", "remove lib", "both", "add library"]
    );
    assert_eq!(summaries(&repo, "tree:a1.txt edit"), Vec::<String>::new());
}

#[test]
fn tree_agrees_with_git_diff_tree_from_the_empty_tree() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    history(&repo);
    for pattern in [
        "src/lib.rs",
        "src/library.rs",
        "src",
        "src/lib",
        "docs/guide.md",
        "docs/guide.md/part.md",
        "*.md",
        "docs/*.md",
        "*/part.md",
        "a[1].txt",
        "notes.txt",
        "*.txt",
        "*.rs",
        "docs/my notes.txt",
        "*.java",
    ] {
        let query = format!("tree:\"{pattern}\"");
        assert_eq!(
            summaries(&repo, &query),
            git_tree_holds(dir.path(), &repo, pattern),
            "{query}"
        );
    }
}

/// `trunk`: base → direct → merge(direct, side) → after; `side`: base → side. The merge takes
/// `b.txt` from `side`.
fn merged_side_branch(repo: &Repository) {
    let base = commit_at(
        repo,
        &[("a.txt", "a", FILE), ("b.txt", "b", FILE)],
        &[],
        "base",
        T0,
    );
    let side = commit_at(
        repo,
        &[
            ("a.txt", "a", FILE),
            ("b.txt", "s", FILE),
            ("c.txt", "c", FILE),
        ],
        &[base],
        "side",
        T0 + 10,
    );
    let direct = commit_at(
        repo,
        &[("a.txt", "d", FILE), ("b.txt", "b", FILE)],
        &[base],
        "direct",
        T0 + 20,
    );
    let merge = commit_at(
        repo,
        &[
            ("a.txt", "d", FILE),
            ("b.txt", "s", FILE),
            ("c.txt", "c", FILE),
        ],
        &[direct, side],
        "merge",
        T0 + 30,
    );
    let after = commit_at(
        repo,
        &[
            ("a.txt", "x", FILE),
            ("b.txt", "s", FILE),
            ("c.txt", "c", FILE),
        ],
        &[merge],
        "after",
        T0 + 40,
    );
    repo.reference("refs/heads/trunk", after, true, "test")
        .unwrap();
    repo.reference("refs/heads/side", side, true, "test")
        .unwrap();
    repo.set_head("refs/heads/trunk").unwrap();
}

#[test]
fn file_judges_a_merge_against_its_first_parent_like_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    merged_side_branch(&repo);

    assert_eq!(summaries(&repo, "file:b.txt"), ["merge", "side", "base"]);
    assert_eq!(summaries(&repo, "file:a.txt"), ["after", "direct", "base"]);
    assert_eq!(summaries(&repo, "tree:c.txt"), ["after", "merge", "side"]);
    for path in ["a.txt", "b.txt", "c.txt"] {
        let query = format!("file:{path}");
        let mut ours = summaries(&repo, &query);
        let mut git = git_changed(dir.path(), path);
        ours.sort();
        git.sort();
        assert_eq!(ours, git, "{query}");
    }
}

#[test]
fn file_takes_a_plain_path_from_the_repository_root() {
    let message =
        "Invalid search: file: expects a file's path from the repository root, like src/main.rs.";
    for query in [
        "file:/src/lib.rs",
        "file:src/",
        "file:./src/lib.rs",
        "file:src/../lib.rs",
        "file:src//lib.rs",
        "file:.",
        "file:src/.",
    ] {
        assert_eq!(
            parse_query(query).unwrap_err().to_string(),
            message,
            "{query}"
        );
    }
    assert_eq!(
        parse_query("tree:").unwrap_err().to_string(),
        "Invalid search: tree: needs a value."
    );
    assert_eq!(
        parse_query("file:").unwrap_err().to_string(),
        "Invalid search: file: needs a value."
    );
}

/// Paging and the match count (#776) give the same matches with the new keys as one page does.
#[test]
fn file_and_tree_page_and_count_like_any_term() {
    let (_dir, repo) = init_repo();
    history(&repo);
    let selection = GraphSelection::default();
    for query in [
        "file:src/lib.rs",
        "tree:*.txt",
        "tree:src/library.rs",
        "tree:src/lib.rs -file:src/lib.rs",
        "file:a1.txt contents:needle",
    ] {
        let parsed = parse_query(query).unwrap();
        let whole = summaries(&repo, query);

        let small = PageLimits {
            matches: 1,
            scan: 2,
            time: Duration::MAX,
        };
        let mut paged = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let page = search_commits(
                &repo,
                &parsed,
                &selection,
                cursor.as_deref(),
                small,
                &|| false,
            )
            .unwrap();
            paged.extend(page.commits.into_iter().map(|c| c.summary));
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(paged, whole, "{query} paged");

        let mut counted = 0;
        let mut cursor: Option<String> = None;
        loop {
            let chunk = count_search_matches(
                &repo,
                &parsed,
                &selection,
                cursor.as_deref(),
                PageLimits {
                    matches: usize::MAX,
                    ..small
                },
                &|| false,
            )
            .unwrap();
            counted += chunk.matches;
            match chunk.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(counted, whole.len(), "{query} counted");
    }
}

/// A folder `file:` or a plain-path `tree:` can't read (here a corrupt object) fails the search
/// instead of counting as "no file there", which would leave matches out without a word.
#[test]
fn file_reports_a_folder_it_cannot_read() {
    let (dir, repo) = init_repo();
    let root = commit_at(
        &repo,
        &[("src/lib.rs", "l", FILE), ("README.md", "r", FILE)],
        &[],
        "root",
        T0,
    );
    repo.reference("refs/heads/main", root, true, "test")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();
    let folder = repo
        .find_commit(root)
        .unwrap()
        .tree()
        .unwrap()
        .get_name("src")
        .unwrap()
        .id()
        .to_string();
    let object = dir
        .path()
        .join(".git/objects")
        .join(&folder[..2])
        .join(&folder[2..]);
    let mut permissions = std::fs::metadata(&object).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&object, permissions).unwrap();
    std::fs::write(&object, b"not a zlib stream").unwrap();
    drop(repo);
    let repo = Repository::open(dir.path()).unwrap();

    for query in ["file:src/lib.rs", "tree:src/lib.rs"] {
        match search(&repo, query) {
            Err(SearchError::Git(_)) => {}
            other => panic!("{query}: expected a git error, got {other:?}"),
        }
    }
}
