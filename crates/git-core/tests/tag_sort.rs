//! `list_tags` order and sort keys compared with `git tag` (#1351): the list follows `tag.sort`
//! as `git tag -l` does, `version_rank` orders tags as `git tag --sort=v:refname` (with
//! `versionsort.suffix`), and `creator_timestamp` is git's `creatordate`.

mod common;

use git2::{Oid, Repository};
use git_core::remote::{list_tags, TagInfo};

/// Tags whose name, version and date orders all differ: lightweight and annotated, ties on the
/// date, leading zeros, pre-release suffixes, tags of a tree and a tag of a tag.
fn tagged_repo() -> (tempfile::TempDir, Repository) {
    let (dir, repo) = common::init_repo();
    let c1 = common::commit_at(&repo, &[], "one", 1_000);
    let c2 = common::commit_at(&repo, &[c1], "two", 2_000);
    let c3 = common::commit_at(&repo, &[c2], "three", 3_000);
    repo.reference("refs/heads/main", c3, true, "test").unwrap();
    repo.set_head("refs/heads/main").unwrap();
    let tree = repo.find_commit(c3).unwrap().tree_id();

    let light = |name: &str, target: Oid| {
        let object = repo.find_object(target, None).unwrap();
        repo.tag_lightweight(name, &object, false).unwrap();
    };
    let annotated = |name: &str, target: Oid, seconds: i64| {
        let object = repo.find_object(target, None).unwrap();
        let time = git2::Time::new(seconds, 0);
        let tagger = git2::Signature::new("Tagger", "tagger@example.com", &time).unwrap();
        repo.tag(name, &object, &tagger, "message", false).unwrap();
    };

    light("v1.9.0", c1);
    annotated("v1.10.0", c2, 2_500);
    light("v2.0.0", c3);
    annotated("v2.0.0-rc1", c2, 2_500);
    light("v2.0.0-rc2", c2);
    annotated("v2.0.0-beta1", c1, 1_500);
    light("v2.0.0-pre", c3);
    light("v1.0", c1);
    light("v1.0.0", c1);
    light("v01.2", c1);
    light("v1.02", c1);
    light("v1.10.0.1", c3);
    annotated("release", c3, 4_000);
    light("1.2.3", c3);
    light("Zeta", c2);
    light("tree-light", tree);
    annotated("tree-annotated", tree, 500);
    let inner = repo.refname_to_id("refs/tags/v1.10.0").unwrap();
    annotated("outer", inner, 3_500);
    (dir, repo)
}

fn git_lines(dir: &std::path::Path, args: &[&str]) -> Vec<String> {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn names(tags: &[TagInfo]) -> Vec<String> {
    tags.iter().map(|tag| tag.name.clone()).collect()
}

fn set_multivar(repo: &Repository, key: &str, values: &[&str]) {
    let mut config = repo.config().unwrap();
    let _ = config.remove_multivar(key, ".*");
    for value in values {
        // `^$` matches no existing value, so each call appends one.
        config.set_multivar(key, "^$", value).unwrap();
    }
}

const SUPPORTED_SORTS: &[&str] = &[
    "refname",
    "-refname",
    "v:refname",
    "-v:refname",
    "version:refname",
    "-version:refname",
    "creatordate",
    "-creatordate",
    "taggerdate",
    "-taggerdate",
];

#[test]
fn without_tag_sort_lists_tags_in_git_tag_order() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tagged_repo();

    let expected = git_lines(dir.path(), &["tag", "-l"]);

    assert_eq!(names(&list_tags(&repo).unwrap()), expected);
}

#[test]
fn follows_each_supported_tag_sort_like_git_tag() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tagged_repo();

    for sort in SUPPORTED_SORTS {
        set_multivar(&repo, "tag.sort", &[sort]);
        let expected = git_lines(dir.path(), &["tag", "-l"]);
        assert_eq!(
            names(&list_tags(&repo).unwrap()),
            expected,
            "tag.sort={sort}"
        );
    }
}

#[test]
fn follows_tag_sort_with_versionsort_suffix_like_git_tag() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tagged_repo();
    set_multivar(&repo, "versionsort.suffix", &["-pre", "-beta", "-rc"]);

    for sort in ["v:refname", "-v:refname", "version:refname"] {
        set_multivar(&repo, "tag.sort", &[sort]);
        let expected = git_lines(dir.path(), &["tag", "-l"]);
        assert_eq!(
            names(&list_tags(&repo).unwrap()),
            expected,
            "tag.sort={sort}"
        );
    }
}

#[test]
fn follows_the_older_versionsort_prerelease_suffix_like_git_tag() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tagged_repo();
    set_multivar(&repo, "versionsort.prereleaseSuffix", &["-rc", "-beta"]);
    set_multivar(&repo, "tag.sort", &["-v:refname"]);

    let expected = git_lines(dir.path(), &["tag", "-l"]);

    assert_eq!(names(&list_tags(&repo).unwrap()), expected);
}

#[test]
fn with_several_tag_sort_values_the_last_is_the_primary_key_like_git_tag() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tagged_repo();

    for values in [
        ["-v:refname", "creatordate"],
        ["-refname", "-taggerdate"],
        ["creatordate", "v:refname"],
    ] {
        set_multivar(&repo, "tag.sort", &values);
        let expected = git_lines(dir.path(), &["tag", "-l"]);
        assert_eq!(
            names(&list_tags(&repo).unwrap()),
            expected,
            "tag.sort={values:?}"
        );
    }
}

#[test]
fn an_unsupported_tag_sort_lists_tags_by_name() {
    let (_dir, repo) = tagged_repo();
    set_multivar(&repo, "tag.sort", &["no-such-key"]);

    let listed = names(&list_tags(&repo).unwrap());

    let mut by_name = listed.clone();
    by_name.sort();
    assert_eq!(listed, by_name);
}

#[test]
fn version_rank_orders_tags_like_git_tag_sort_v_refname() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tagged_repo();
    // The rank stays git's version order whatever order the list itself follows.
    set_multivar(&repo, "tag.sort", &["-creatordate"]);

    for suffixes in [&[][..], &["-rc"][..], &["-pre", "-beta", "-rc"][..]] {
        set_multivar(&repo, "versionsort.suffix", suffixes);
        let expected = git_lines(dir.path(), &["tag", "-l", "--sort=v:refname"]);

        let mut tags = list_tags(&repo).unwrap();
        tags.sort_by_key(|tag| tag.version_rank);

        assert_eq!(names(&tags), expected, "versionsort.suffix={suffixes:?}");
    }
}

#[test]
fn version_order_of_digit_runs_beside_other_characters_matches_git() {
    // Each pair meets a different cell of versioncmp's state table: an integer run ending in one
    // name where it goes on in the other ("v1.2"/"v12", "v1.0"/"v10"), leading zeros against a
    // letter or a dot ("v01"/"v0a"/"v0-1"), and fractional runs ("v1.01"/"v1.1", "v009"/"v09").
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let commit = common::commit_at(&repo, &[], "one", 1_000);
    let object = repo.find_object(commit, None).unwrap();
    for name in [
        "v1.2", "v12", "v1.0", "v10", "v01", "v0a", "v0-1", "v1a", "v1", "v001", "v0", "v00",
        "v1.01", "v1.1", "v009", "v09", "v1-2", "v1_0", "v2", "v0b1", "v00b", "v1999", "v200",
        "v19", "v99199", "v9929",
    ] {
        repo.tag_lightweight(name, &object, false).unwrap();
    }

    for sort in ["v:refname", "-v:refname"] {
        set_multivar(&repo, "tag.sort", &[sort]);
        let expected = git_lines(dir.path(), &["tag", "-l"]);
        assert_eq!(
            names(&list_tags(&repo).unwrap()),
            expected,
            "tag.sort={sort}"
        );
    }
    let mut tags = list_tags(&repo).unwrap();
    tags.sort_by_key(|tag| tag.version_rank);
    assert_eq!(
        names(&tags),
        git_lines(dir.path(), &["tag", "-l", "--sort=v:refname"])
    );
}

#[test]
fn creator_timestamp_is_git_s_creatordate() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = tagged_repo();

    let expected: Vec<(String, Option<i64>)> = git_lines(
        dir.path(),
        &[
            "for-each-ref",
            "refs/tags",
            "--format=%(refname:strip=2) %(creatordate:unix)",
        ],
    )
    .into_iter()
    .map(|line| {
        let (name, date) = line.split_once(' ').unwrap();
        let date = (!date.is_empty()).then(|| date.parse().unwrap());
        (name.to_string(), date)
    })
    .collect();

    let actual: Vec<(String, Option<i64>)> = list_tags(&repo)
        .unwrap()
        .into_iter()
        .map(|tag| (tag.name, tag.creator_timestamp))
        .collect();
    assert_eq!(actual, expected);
}
