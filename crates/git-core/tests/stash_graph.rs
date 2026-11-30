//! Stashes in the commit graph (#1254): the stash list names the commit each stash was made
//! from, and the graph's walk never lists a stash's commits as rows of its own.

mod common;

use common::{commit_all, init_repo, write_file};
use git_core::graph::{graph_page, GraphSelection};
use git_core::stash::StashOptions;

fn rev_parse(dir: &std::path::Path, revision: &str) -> String {
    let output = test_support::git(dir, &["rev-parse", revision]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn each_stash_names_the_commit_it_was_made_from() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1\n");
    commit_all(&repo, "first");
    write_file(dir.path(), "file.txt", "v2\n");
    git_core::stash::save_stash(&mut repo, &StashOptions::default()).unwrap();
    write_file(dir.path(), "file.txt", "v3\n");
    commit_all(&repo, "second");
    write_file(dir.path(), "file.txt", "v4\n");
    write_file(dir.path(), "new.txt", "untracked\n");
    git_core::stash::save_stash(&mut repo, &StashOptions::default()).unwrap();

    let stashes = git_core::stash::list_stashes(&mut repo).unwrap();

    assert_eq!(
        stashes[0].base_id.as_deref(),
        Some(rev_parse(dir.path(), "stash@{0}^1").as_str())
    );
    assert_eq!(
        stashes[1].base_id.as_deref(),
        Some(rev_parse(dir.path(), "stash@{1}^1").as_str())
    );
    assert_ne!(stashes[0].base_id, stashes[1].base_id);
    assert_eq!(
        stashes[0].base_id.as_deref(),
        Some(rev_parse(dir.path(), "HEAD").as_str())
    );
}

#[test]
fn the_graph_lists_no_commit_of_a_stash() {
    let (dir, mut repo) = init_repo();
    write_file(dir.path(), "file.txt", "v1\n");
    commit_all(&repo, "first");
    write_file(dir.path(), "file.txt", "v2\n");
    write_file(dir.path(), "staged.txt", "staged\n");
    let mut index = repo.index().unwrap();
    index.add_path(std::path::Path::new("staged.txt")).unwrap();
    index.write().unwrap();
    write_file(dir.path(), "new.txt", "untracked\n");
    git_core::stash::save_stash(&mut repo, &StashOptions::default()).unwrap();
    let stash = repo
        .find_commit(repo.refname_to_id("refs/stash").unwrap())
        .unwrap();
    let base = stash.parent_id(0).unwrap().to_string();
    let stash_commits: Vec<String> = std::iter::once(stash.id())
        .chain(stash.parent_ids().skip(1))
        .map(|id| id.to_string())
        .collect();
    assert_eq!(
        stash_commits.len(),
        3,
        "the stash, its index and its untracked files"
    );

    let rows = graph_page(&repo, &GraphSelection::default(), None, 100)
        .unwrap()
        .commits;

    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, vec![base.as_str()]);
    for id in &stash_commits {
        assert!(!ids.contains(&id.as_str()), "{id}");
    }
}
