//! The commit details' "Follows" row (#1323): the nearest tag before a commit, as
//! `git describe --tags --abbrev=7` finds it, twinned with the git CLI.

mod common;

use std::time::Duration;

use common::init_repo;
use git_core::commit_details::{commit_details, describe_until, Describe};

const BUDGET: Duration = Duration::from_secs(10);

/// A commit with an empty tree at `time` (Unix seconds) on `parents`, written without moving
/// any ref; `message` makes each commit distinct.
fn commit_at(
    repo: &git2::Repository,
    parents: &[git2::Oid],
    time: i64,
    message: &str,
) -> git2::Oid {
    let tree = {
        let builder = repo.treebuilder(None).unwrap();
        let id = builder.write().unwrap();
        repo.find_tree(id).unwrap()
    };
    let signature =
        git2::Signature::new("Test User", "test@example.com", &git2::Time::new(time, 0)).unwrap();
    let parents: Vec<git2::Commit> = parents
        .iter()
        .map(|id| repo.find_commit(*id).unwrap())
        .collect();
    let parents: Vec<&git2::Commit> = parents.iter().collect();
    repo.commit(None, &signature, &signature, message, &tree, &parents)
        .unwrap()
}

fn lightweight(repo: &git2::Repository, name: &str, target: git2::Oid) {
    repo.tag_lightweight(name, &repo.find_object(target, None).unwrap(), false)
        .unwrap();
}

/// An annotated tag whose tagger date is `time`.
fn annotated(repo: &git2::Repository, name: &str, target: git2::Oid, time: i64) {
    let tagger =
        git2::Signature::new("Tagger", "tagger@example.com", &git2::Time::new(time, 0)).unwrap();
    repo.tag(
        name,
        &repo.find_object(target, None).unwrap(),
        &tagger,
        "release",
        false,
    )
    .unwrap();
}

/// What `git describe --tags --abbrev=7 <id>` prints, `None` when it fails (no tag reachable).
fn git_describe(repo: &git2::Repository, id: git2::Oid) -> Option<String> {
    let output = test_support::git(
        repo.workdir().unwrap(),
        &["describe", "--tags", "--abbrev=7", &id.to_string()],
    );
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap().trim().to_string())
}

fn describe(repo: &git2::Repository, id: git2::Oid) -> Option<Describe> {
    let (found, complete) = describe_until(repo, &id.to_string(), || false).unwrap();
    assert!(complete);
    found
}

#[test]
fn a_commit_after_a_tag_follows_it_by_its_distance() {
    let (_dir, repo) = init_repo();
    let base = commit_at(&repo, &[], 1_000, "base");
    let middle = commit_at(&repo, &[base], 1_100, "middle");
    let tip = commit_at(&repo, &[middle], 1_200, "tip");
    annotated(&repo, "v1.0", base, 1_050);

    let found = describe(&repo, tip).unwrap();
    assert_eq!(
        found,
        Describe {
            tag: "v1.0".to_string(),
            tag_commit_id: base.to_string(),
            distance: 2,
            text: format!("v1.0-2-g{}", &tip.to_string()[..7]),
        }
    );
}

#[test]
fn a_tagged_commit_is_described_by_the_tag_alone() {
    let (_dir, repo) = init_repo();
    let base = commit_at(&repo, &[], 1_000, "base");
    lightweight(&repo, "v2", base);

    let found = describe(&repo, base).unwrap();
    assert_eq!(found.tag, "v2");
    assert_eq!(found.distance, 0);
    assert_eq!(found.text, "v2");
    assert_eq!(found.tag_commit_id, base.to_string());
}

#[test]
fn no_reachable_tag_describes_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    let base = commit_at(&repo, &[], 1_000, "base");
    let tip = commit_at(&repo, &[base], 1_100, "tip");
    lightweight(&repo, "later", tip);

    assert_eq!(describe(&repo, base), None);
    assert_eq!(git_describe(&repo, base), None);
}

/// Several tags on one commit: an annotated one wins over a lightweight one, of two annotated
/// ones the newer tagger date, and of lightweight ones the first by name, as git picks.
#[test]
fn of_several_tags_on_one_commit_git_s_choice_is_shown() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    let base = commit_at(&repo, &[], 1_000, "base");
    let tip = commit_at(&repo, &[base], 1_100, "tip");
    lightweight(&repo, "a-light", base);
    annotated(&repo, "z-old", base, 1_010);
    annotated(&repo, "m-new", base, 1_020);
    let other = commit_at(&repo, &[], 2_000, "other");
    let other_tip = commit_at(&repo, &[other], 2_100, "other tip");
    lightweight(&repo, "b-light", other);
    lightweight(&repo, "a-light2", other);

    for id in [base, tip, other, other_tip] {
        assert_eq!(
            describe(&repo, id).map(|found| found.text),
            git_describe(&repo, id),
            "{id}"
        );
    }
    assert_eq!(describe(&repo, tip).unwrap().tag, "m-new");
    assert_eq!(describe(&repo, other_tip).unwrap().tag, "a-light2");
}

/// A tag on a tree names no commit and is skipped; a tag on an annotated tag counts by the
/// commit it finally names.
#[test]
fn a_tag_on_a_tree_is_skipped_and_a_tag_on_a_tag_counts() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, repo) = init_repo();
    let base = commit_at(&repo, &[], 1_000, "base");
    let tip = commit_at(&repo, &[base], 1_100, "tip");
    annotated(&repo, "inner", base, 1_010);
    let inner = repo.refname_to_id("refs/tags/inner").unwrap();
    let tagger =
        git2::Signature::new("Tagger", "tagger@example.com", &git2::Time::new(1_020, 0)).unwrap();
    repo.tag(
        "outer",
        &repo.find_object(inner, None).unwrap(),
        &tagger,
        "outer",
        false,
    )
    .unwrap();
    let tree = repo.find_commit(tip).unwrap().tree_id();
    lightweight(&repo, "a-tree", tree);

    assert_eq!(
        describe(&repo, tip).map(|found| found.text),
        git_describe(&repo, tip)
    );
    assert_eq!(
        describe(&repo, tip).unwrap().tag_commit_id,
        base.to_string()
    );
}

/// A small deterministic generator, so a failing seed can be replayed.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Every commit of random histories (merges, clocks that run back, more than ten tags so git's
/// candidate limit is reached, annotated and lightweight tags, several on one commit) is
/// described as `git describe --tags --abbrev=7` describes it.
#[test]
fn every_commit_of_random_histories_is_described_as_git_describes_it() {
    if !test_support::require_tool("git") {
        return;
    }
    for seed in 1..=12_u64 {
        let (_dir, repo) = init_repo();
        let mut random = Lcg(seed);
        let mut commits: Vec<git2::Oid> = Vec::new();
        let mut tags = 0;
        for n in 0..70_i64 {
            let mut parents = Vec::new();
            if !commits.is_empty() && random.below(12) != 0 {
                let len = commits.len() as u64;
                // Mostly a recent commit, sometimes an old one (a long-lived branch).
                let back = if random.below(4) == 0 {
                    random.below(len)
                } else {
                    random.below(len.min(4))
                };
                parents.push(commits[(len - 1 - back) as usize]);
                if random.below(5) == 0 {
                    let other = commits[random.below(len) as usize];
                    if !parents.contains(&other) {
                        parents.push(other);
                    }
                }
            }
            // Mostly forward in time, sometimes a clock that ran back.
            let skew = if random.below(8) == 0 {
                -(random.below(500) as i64)
            } else {
                random.below(50) as i64
            };
            let id = commit_at(&repo, &parents, 100_000 + n * 100 + skew, &format!("c{n}"));
            commits.push(id);
            for _ in 0..random.below(3).div_ceil(2) + u64::from(random.below(6) == 0) {
                let name = format!("t{tags:03}-{}", random.below(1000));
                tags += 1;
                if random.below(2) == 0 {
                    annotated(&repo, &name, id, 100_000 + random.below(10_000) as i64);
                } else {
                    lightweight(&repo, &name, id);
                }
            }
        }
        for id in &commits {
            assert_eq!(
                describe(&repo, *id).map(|found| found.text),
                git_describe(&repo, *id),
                "seed {seed}, commit {id}"
            );
        }
    }
}

/// The walk asks `spent` before each commit it visits and stops at the first `true`, without a
/// tag; a tagged commit needs no walk.
#[test]
fn a_spent_budget_stops_the_walk_without_a_tag() {
    let (_dir, repo) = init_repo();
    let base = commit_at(&repo, &[], 1_000, "base");
    let tip = commit_at(&repo, &[base], 1_100, "tip");
    lightweight(&repo, "v1", base);

    let (found, complete) = describe_until(&repo, &tip.to_string(), || true).unwrap();
    assert_eq!(found, None);
    assert!(!complete);

    let (found, complete) = describe_until(&repo, &base.to_string(), || true).unwrap();
    assert_eq!(found.unwrap().text, "v1");
    assert!(complete);

    let mut checks = 0;
    let (found, complete) = describe_until(&repo, &tip.to_string(), || {
        checks += 1;
        false
    })
    .unwrap();
    assert!(complete);
    assert_eq!(found.unwrap().distance, 1);
    assert!(checks >= 1);
}

/// A long history below the commit: the walk to a tag 3,000 commits down finishes within a
/// budget that counts its checks, one per commit (as the containment walk's, #1234).
#[test]
fn a_tag_far_below_is_found_within_a_budget_of_one_check_per_commit() {
    let (_dir, repo) = init_repo();
    let root = commit_at(&repo, &[], 1_000_000, "root");
    lightweight(&repo, "v0", root);
    let mut tip = root;
    for n in 1..3_000_i64 {
        tip = commit_at(&repo, &[tip], 1_000_000 + n, &format!("c{n}"));
    }
    let mut checks = 0;
    let (found, complete) = describe_until(&repo, &tip.to_string(), || {
        checks += 1;
        checks > 3_001
    })
    .unwrap();
    assert!(complete, "the walk ran out of its budget");
    let found = found.unwrap();
    assert_eq!(found.tag, "v0");
    assert_eq!(found.distance, 2_999);
}

#[test]
fn the_commit_details_carry_the_describe() {
    let (_dir, repo) = init_repo();
    let base = commit_at(&repo, &[], 1_000, "base");
    let tip = commit_at(&repo, &[base], 1_100, "tip");
    lightweight(&repo, "v1", base);

    let details = commit_details(&repo, &tip.to_string(), BUDGET).unwrap();
    assert!(details.describe_complete);
    assert_eq!(
        details.describe.unwrap().text,
        format!("v1-1-g{}", &tip.to_string()[..7])
    );
    let details = commit_details(&repo, &tip.to_string(), Duration::ZERO).unwrap();
    assert!(!details.describe_complete);
    assert_eq!(details.describe, None);
}

#[test]
fn an_unknown_commit_is_an_error() {
    let (_dir, repo) = init_repo();
    assert!(describe_until(&repo, &"1".repeat(40), || false).is_err());
    assert!(describe_until(&repo, "not-a-sha", || false).is_err());
}
