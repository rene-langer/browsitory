//! A switch, a detached checkout or a fast-forward whose target changes a file with a staged
//! change (#1548). libgit2's safe checkout compares only the work-tree file, so a change that is
//! only staged went without a word. git's rules (`twoway_merge` in `unpack-trees.c`) hold here:
//! each test runs the git CLI in a twin of the repository and compares the outcome.

mod common;

use std::path::Path;

use common::{git_ok, init_repo, state, twin, write_file, State};
use git2::{Oid, Repository};
use git_core::branch::{
    checkout_commit, create_branch, stash_and_switch, switch_branch, switch_conflicts, BranchError,
    StashSwitchOutcome,
};
use git_core::merge::{start_merge, MergeError, MergeOptions};
use git_core::remote::{pull_after_fetch, RemoteError};

const FILE: u32 = 0o100644;
const EXECUTABLE: u32 = 0o100755;

struct Fixture {
    dir: tempfile::TempDir,
    repo: Repository,
    topic: Oid,
}

impl Fixture {
    fn path(&self) -> &Path {
        self.dir.path()
    }

    /// The repository as another process sees it now.
    fn reopened(&self) -> Repository {
        Repository::open(self.dir.path()).unwrap()
    }
}

/// `main` (checked out) with the files `base`; `topic` and `origin/main`, main's upstream, one
/// commit ahead with the files `target`.
fn repo_with(base: &[(&str, &str, u32)], target: &[(&str, &str, u32)]) -> Fixture {
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    let base = common::commit_tree(&repo, base, &[], "base");
    let topic = common::commit_tree(&repo, target, &[base], "topic");
    for (name, id) in [
        ("refs/heads/main", base),
        ("refs/heads/topic", topic),
        ("refs/remotes/origin/main", topic),
    ] {
        repo.reference(name, id, true, "test").unwrap();
    }
    repo.remote("origin", "unused").unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("branch.main.remote", "origin").unwrap();
    config
        .set_str("branch.main.merge", "refs/heads/main")
        .unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    Fixture { dir, repo, topic }
}

/// `topic` changes `a.txt`, makes `run.sh` executable, deletes `gone.txt` and `dir/f.txt`, adds
/// `new.txt` and has a folder where `swap` was a file; `other.txt` stays.
fn fixture() -> Fixture {
    repo_with(
        &[
            (".gitignore", "*.log\n", FILE),
            ("a.txt", "a\n", FILE),
            ("dir/f.txt", "f\n", FILE),
            ("gone.txt", "gone\n", FILE),
            ("other.txt", "other\n", FILE),
            ("run.sh", "run\n", FILE),
            ("swap", "swap\n", FILE),
        ],
        &[
            (".gitignore", "*.log\n", FILE),
            ("a.txt", "a, topic\n", FILE),
            ("new.txt", "new\n", FILE),
            ("other.txt", "other\n", FILE),
            ("run.sh", "run\n", EXECUTABLE),
            ("swap/f.txt", "f\n", FILE),
        ],
    )
}

/// How an operation ended.
#[derive(Debug, PartialEq)]
enum Outcome {
    Done,
    /// Refused for local changes, with the files the error names (none for a switch, whose
    /// dialog asks `switch_conflicts`).
    LocalChanges(Vec<String>),
    Failed(String),
}

struct Operation {
    name: &'static str,
    git: &'static [&'static str],
    run: fn(&Fixture, &Repository) -> Outcome,
}

fn branch_outcome(result: Result<(), BranchError>, target: &str) -> Outcome {
    match result {
        Ok(()) => Outcome::Done,
        Err(BranchError::LocalChanges(name)) if name == target => Outcome::LocalChanges(Vec::new()),
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

const OPERATIONS: [Operation; 4] = [
    Operation {
        name: "switch",
        git: &["switch", "topic"],
        run: |_, repo| branch_outcome(switch_branch(repo, "topic"), "topic"),
    },
    Operation {
        name: "detached checkout",
        git: &["checkout", "--detach", "topic"],
        run: |f, repo| {
            let id = f.topic.to_string();
            branch_outcome(checkout_commit(repo, &id), &id[..7])
        },
    },
    Operation {
        name: "fast-forward merge",
        git: &["merge", "--ff-only", "topic"],
        run: |_, repo| match start_merge(repo, "topic", MergeOptions::default()) {
            Ok(_) => Outcome::Done,
            Err(MergeError::Git(error)) if error.code() == git2::ErrorCode::Conflict => {
                Outcome::LocalChanges(vec![error.message().to_string()])
            }
            Err(error) => Outcome::Failed(error.to_string()),
        },
    },
    Operation {
        name: "fast-forward pull",
        git: &["merge", "--ff-only", "origin/main"],
        run: |_, repo| match pull_after_fetch(repo, "origin", "main") {
            Ok(_) => Outcome::Done,
            Err(RemoteError::DirtyWorktree { paths }) => Outcome::LocalChanges(paths),
            Err(error) => Outcome::Failed(error.to_string()),
        },
    },
];

type Change = (&'static str, &'static str, fn(&Path));

fn remove(dir: &Path, path: &str) {
    std::fs::remove_file(dir.join(path)).unwrap();
}

/// Each named change, the path it is about, and how it is made. git refuses them all.
const REFUSED: [Change; 13] = [
    ("an edit only staged", "a.txt", |dir| {
        write_file(dir, "a.txt", "staged only\n");
        git_ok(dir, &["add", "a.txt"]);
        write_file(dir, "a.txt", "a\n");
    }),
    ("a staged edit under the target's content", "a.txt", |dir| {
        write_file(dir, "a.txt", "staged only\n");
        git_ok(dir, &["add", "a.txt"]);
        write_file(dir, "a.txt", "a, topic\n");
    }),
    ("a staged edit", "a.txt", |dir| {
        write_file(dir, "a.txt", "staged\n");
        git_ok(dir, &["add", "a.txt"]);
    }),
    ("a staged edit whose file is gone", "a.txt", |dir| {
        write_file(dir, "a.txt", "staged only\n");
        git_ok(dir, &["add", "a.txt"]);
        remove(dir, "a.txt");
    }),
    (
        "a staged edit to a file the target deletes",
        "gone.txt",
        |dir| {
            write_file(dir, "gone.txt", "staged only\n");
            git_ok(dir, &["add", "gone.txt"]);
            write_file(dir, "gone.txt", "gone\n");
        },
    ),
    (
        "a staged deletion of a file the target changes",
        "a.txt",
        |dir| {
            git_ok(dir, &["rm", "-q", "a.txt"]);
        },
    ),
    ("the same, its file kept", "a.txt", |dir| {
        git_ok(dir, &["rm", "-q", "--cached", "a.txt"]);
    }),
    (
        "a staged deletion of a file the target deletes, its file kept",
        "gone.txt",
        |dir| git_ok(dir, &["rm", "-q", "--cached", "gone.txt"]),
    ),
    ("a staged mode", "a.txt", |dir| {
        git_ok(dir, &["update-index", "--chmod=+x", "a.txt"]);
    }),
    ("a file removed, then added with intent", "a.txt", |dir| {
        git_ok(dir, &["rm", "-q", "--cached", "a.txt"]);
        git_ok(dir, &["add", "-N", "a.txt"]);
    }),
    ("a staged new file whose file is gone", "new.txt", |dir| {
        write_file(dir, "new.txt", "mine\n");
        git_ok(dir, &["add", "new.txt"]);
        remove(dir, "new.txt");
    }),
    (
        "a staged rename of a file the target changes",
        "a.txt",
        |dir| {
            git_ok(dir, &["mv", "a.txt", "renamed.txt"]);
        },
    ),
    (
        "a staged edit to a file the target has a folder for",
        "swap",
        |dir| {
            write_file(dir, "swap", "staged only\n");
            git_ok(dir, &["add", "swap"]);
            write_file(dir, "swap", "swap\n");
        },
    ),
];

#[test]
fn a_staged_change_the_target_would_overwrite_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    for (name, path, change) in REFUSED {
        for operation in OPERATIONS {
            let label = format!("{}, {name}", operation.name);
            let f = fixture();
            change(f.path());
            let before = state(&f.repo);
            let (theirs, twin_repo) = twin(f.path());

            let refused = test_support::git(theirs.path(), operation.git);
            assert!(!refused.status.success(), "git: {label}");
            assert_eq!(state(&twin_repo), before, "git: {label}");

            let repo = f.reopened();
            match (operation.run)(&f, &repo) {
                Outcome::LocalChanges(named) => match operation.name {
                    "fast-forward pull" => assert_eq!(named, [path], "{label}"),
                    "fast-forward merge" if !name.ends_with("staged edit") => {
                        assert!(named[0].contains(path), "{label}: {named:?}");
                    }
                    _ => {}
                },
                other => panic!("{label}: {other:?}"),
            }
            assert_eq!(state(&f.repo), before, "{label}");
            assert_eq!(switch_conflicts(&repo, "topic").unwrap(), [path], "{label}");
        }
    }
}

/// A staged file in place of a folder the target deletes. git takes that file for an untracked one
/// in place of the folder's, unless `core.ignorecase` makes it look the name up in the index.
#[test]
fn a_staged_file_in_place_of_a_folder_the_target_deletes_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    for ignore_case in [false, true] {
        for operation in OPERATIONS {
            let label = format!("{}, ignorecase {ignore_case}", operation.name);
            let f = fixture();
            let mut config = f.repo.config().unwrap();
            config.set_bool("core.ignorecase", ignore_case).unwrap();
            git_ok(f.path(), &["rm", "-q", "dir/f.txt"]);
            write_file(f.path(), "dir", "mine\n");
            git_ok(f.path(), &["add", "dir"]);
            let before = state(&f.repo);
            let (theirs, _twin) = twin(f.path());
            let git = test_support::git(theirs.path(), operation.git);
            assert_eq!(git.status.success(), ignore_case, "{label}");

            let ours = (operation.run)(&f, &f.reopened());

            let refused = matches!(ours, Outcome::LocalChanges(_));
            assert!(refused, "{label}: {ours:?}");
            assert_eq!(state(&f.repo), before, "{label}");
        }
    }
}

/// The folder the target has where HEAD has a file, staged with other content: git takes the
/// target's without a word. Refused here, as any staged change the target would overwrite.
#[test]
fn a_staged_folder_in_place_of_a_file_is_refused_where_git_drops_it() {
    if !test_support::require_tool("git") {
        return;
    }
    for operation in OPERATIONS {
        let f = fixture();
        remove(f.path(), "swap");
        write_file(f.path(), "swap/f.txt", "mine\n");
        git_ok(f.path(), &["add", "-A", "swap"]);
        let before = state(&f.repo);
        let (theirs, _twin) = twin(f.path());
        git_ok(theirs.path(), operation.git);
        assert_eq!(common::read(theirs.path(), "swap/f.txt"), "f\n");

        let ours = (operation.run)(&f, &f.reopened());

        let refused = matches!(ours, Outcome::LocalChanges(_));
        assert!(refused, "{}: {ours:?}", operation.name);
        assert_eq!(state(&f.repo), before, "{}", operation.name);
    }
}

/// Changes at paths the target changes too that git leaves as they are, and changes elsewhere.
const ALLOWED: [Change; 13] = [
    ("the target's edit, staged", "a.txt", |dir| {
        write_file(dir, "a.txt", "a, topic\n");
        git_ok(dir, &["add", "a.txt"]);
    }),
    ("the target's edit staged, then edited", "a.txt", |dir| {
        write_file(dir, "a.txt", "a, topic\n");
        git_ok(dir, &["add", "a.txt"]);
        write_file(dir, "a.txt", "edited again\n");
    }),
    ("the target's edit staged, HEAD's file", "a.txt", |dir| {
        write_file(dir, "a.txt", "a, topic\n");
        git_ok(dir, &["add", "a.txt"]);
        write_file(dir, "a.txt", "a\n");
    }),
    ("the target's edit staged, the file gone", "a.txt", |dir| {
        write_file(dir, "a.txt", "a, topic\n");
        git_ok(dir, &["add", "a.txt"]);
        remove(dir, "a.txt");
    }),
    ("the target's deletion, staged", "gone.txt", |dir| {
        git_ok(dir, &["rm", "-q", "gone.txt"]);
    }),
    ("the target's new file, staged", "new.txt", |dir| {
        write_file(dir, "new.txt", "new\n");
        git_ok(dir, &["add", "new.txt"]);
    }),
    (
        "the target's new file staged, then edited",
        "new.txt",
        |dir| {
            write_file(dir, "new.txt", "new\n");
            git_ok(dir, &["add", "new.txt"]);
            write_file(dir, "new.txt", "edited again\n");
        },
    ),
    ("the target's mode, staged", "run.sh", |dir| {
        git_ok(dir, &["update-index", "--chmod=+x", "run.sh"]);
    }),
    // What "Stop tracking" leaves: the file stays, though the target deletes it too.
    ("a file no longer tracked, now ignored", "gone.txt", |dir| {
        git_ok(dir, &["rm", "-q", "--cached", "gone.txt"]);
        write_file(dir, ".git/info/exclude", "gone.txt\n");
    }),
    ("the same, then edited", "gone.txt", |dir| {
        git_ok(dir, &["rm", "-q", "--cached", "gone.txt"]);
        write_file(dir, ".git/info/exclude", "gone.txt\n");
        write_file(dir, "gone.txt", "mine\n");
    }),
    ("a change only staged elsewhere", "other.txt", |dir| {
        write_file(dir, "other.txt", "staged only\n");
        git_ok(dir, &["add", "other.txt"]);
        write_file(dir, "other.txt", "other\n");
    }),
    ("an untracked file elsewhere", "other.txt", |dir| {
        git_ok(dir, &["rm", "-q", "--cached", "other.txt"]);
    }),
    ("a rename and a new file elsewhere", "other.txt", |dir| {
        git_ok(dir, &["mv", "other.txt", "renamed.txt"]);
        write_file(dir, "mine.txt", "mine\n");
        git_ok(dir, &["add", "-N", "mine.txt"]);
    }),
];

#[test]
fn a_staged_change_git_carries_over_ends_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    for (name, path, change) in ALLOWED {
        for operation in OPERATIONS {
            let label = format!("{}, {name}", operation.name);
            let f = fixture();
            change(f.path());
            let (theirs, twin_repo) = twin(f.path());
            git_ok(theirs.path(), operation.git);

            let repo = f.reopened();
            assert_eq!(
                switch_conflicts(&repo, "topic").unwrap(),
                Vec::<String>::new(),
                "{label}"
            );
            assert_eq!((operation.run)(&f, &repo), Outcome::Done, "{label}");

            let (ours, theirs) = (state(&f.repo), state(&twin_repo));
            assert_eq!(ours, theirs, "{label} ({path})");
        }
    }
}

/// `p` in HEAD, the target, the index and the work tree: `None` for absent. The index also takes
/// `INTENT` (`git add -N`) and `MODE` (HEAD's content, or its own, executable).
const INTENT: &str = "intent";
const MODE: &str = "mode";

fn stage_entry(repo: &Repository, staged: Option<&str>, in_head: bool) {
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    let Some(staged) = staged else {
        if in_head {
            index.remove_path(Path::new("p")).unwrap();
        }
        index.write().unwrap();
        return;
    };
    let (content, mode) = match staged {
        INTENT => ("", FILE),
        MODE if in_head => ("head\n", EXECUTABLE),
        MODE => ("staged\n", EXECUTABLE),
        content => (content, FILE),
    };
    let intent = staged == INTENT;
    index
        .add(&git2::IndexEntry {
            ctime: git2::IndexTime::new(0, 0),
            mtime: git2::IndexTime::new(0, 0),
            dev: 0,
            ino: 0,
            mode,
            uid: 0,
            gid: 0,
            file_size: 0,
            id: repo.blob(content.as_bytes()).unwrap(),
            // CE_EXTENDED and CE_INTENT_TO_ADD.
            flags: if intent { 0x4000 } else { 0 },
            flags_extended: if intent { 1 << 13 } else { 0 },
            path: b"p".to_vec(),
        })
        .unwrap();
    index.write().unwrap();
}

/// Every combination of HEAD, target, index and work tree at one path ends as with git. Where
/// nothing is staged (the index has HEAD's version), libgit2's own rules stay, which differ in
/// two harmless ways: an edit equal to the target's is taken for the target's, and a deleted
/// file the target changes refuses.
#[test]
fn every_state_of_a_path_ends_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let (head, target, staged) = (Some("head\n"), Some("target\n"), Some("staged\n"));
    let mut differences = Vec::new();
    let mut refused = 0;
    let mut done = 0;
    for in_head in [None, head] {
        for in_target in [None, target] {
            for in_index in [None, head, target, staged, Some(INTENT), Some(MODE)] {
                for in_worktree in [None, head, target, staged, Some("edited\n")] {
                    for ignored in [false, true] {
                        let heads_own = [in_index, in_worktree].contains(&head);
                        if in_head == in_target || (in_head.is_none() && heads_own) {
                            continue;
                        }
                        let files = |p: Option<&'static str>| {
                            let mut files = vec![("keep", "keep\n", FILE)];
                            files.extend(p.map(|content| ("p", content, FILE)));
                            files
                        };
                        let f = repo_with(&files(in_head), &files(in_target));
                        stage_entry(&f.repo, in_index, in_head.is_some());
                        let _ = std::fs::remove_file(f.path().join("p"));
                        if let Some(content) = in_worktree {
                            write_file(f.path(), "p", content);
                        }
                        if ignored {
                            write_file(f.path(), ".git/info/exclude", "p\n");
                        }
                        let label = format!(
                            "head {in_head:?}, target {in_target:?}, index {in_index:?}, \
                             work tree {in_worktree:?}, ignored {ignored}"
                        );
                        let before = state(&f.repo);
                        let (theirs, twin_repo) = twin(f.path());
                        let git = test_support::git(theirs.path(), &["switch", "topic"]);

                        let repo = f.reopened();
                        let conflicts = switch_conflicts(&repo, "topic").unwrap();
                        let ours = branch_outcome(switch_branch(&repo, "topic"), "topic");
                        let after = state(&f.repo);

                        let git_done = git.status.success();
                        if in_index == in_head
                            && git_done != (ours == Outcome::Done)
                            && in_head.is_some()
                        {
                            differences.push((in_worktree, in_target, git_done));
                            continue;
                        }
                        if git_done {
                            done += 1;
                            assert_eq!(ours, Outcome::Done, "{label}");
                            assert_eq!(after, state(&twin_repo), "{label}");
                            if in_index != in_head {
                                assert_eq!(conflicts, Vec::<String>::new(), "{label}");
                            }
                        } else {
                            refused += 1;
                            assert_eq!(ours, Outcome::LocalChanges(Vec::new()), "{label}");
                            assert_eq!(after, before, "{label}");
                            assert_eq!(conflicts, ["p"], "{label}");
                        }
                    }
                }
            }
        }
    }
    let equal_edit = (target, target, false);
    let deleted = (None, target, true);
    differences.sort();
    assert_eq!(differences, [deleted, deleted, equal_edit, equal_edit]);
    assert!(refused > 50 && done > 30, "refused {refused}, done {done}");
}

/// Staging in a sparse checkout, where the file outside the cone isn't on disk.
#[test]
fn a_change_staged_outside_a_sparse_checkout_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    for staged in ["staged only\n", "a, topic\n"] {
        for operation in OPERATIONS {
            let label = format!("{}, {staged:?}", operation.name);
            let f = fixture();
            git_ok(
                f.path(),
                &["sparse-checkout", "set", "--no-cone", "/other.txt"],
            );
            let id = f.repo.blob(staged.as_bytes()).unwrap();
            git_ok(
                f.path(),
                &["update-index", "--cacheinfo", &format!("100644,{id},a.txt")],
            );
            git_ok(f.path(), &["update-index", "--skip-worktree", "a.txt"]);
            assert!(!f.path().join("a.txt").exists());
            let before = state(&f.repo);
            let (theirs, twin_repo) = twin(f.path());
            let git = test_support::git(theirs.path(), operation.git);

            let ours = (operation.run)(&f, &f.reopened());

            let expected = if staged == "a, topic\n" {
                assert!(git.status.success(), "{label}: {git:?}");
                assert_eq!(ours, Outcome::Done, "{label}");
                state(&twin_repo)
            } else {
                assert!(!git.status.success(), "{label}: {git:?}");
                assert!(
                    matches!(ours, Outcome::LocalChanges(_)),
                    "{label}: {ours:?}"
                );
                before
            };
            assert_eq!(state(&f.repo), expected, "{label}");
        }
    }
}

/// A rename that only changes the case, staged, with `core.ignorecase` on: the target's deletion
/// of the old name must not take the file, which now has the new one.
#[test]
fn a_staged_case_only_rename_keeps_its_file() {
    if !test_support::require_tool("git") {
        return;
    }
    for (target, refused) in [
        (vec![("keep", "keep\n", FILE)], false),
        (
            vec![("keep", "keep\n", FILE), ("readme", "r\n", FILE)],
            false,
        ),
        (
            vec![("keep", "keep\n", FILE), ("README", "t\n", FILE)],
            true,
        ),
    ] {
        for operation in OPERATIONS {
            let label = format!("{}, {target:?}", operation.name);
            let base = [("README", "r\n", FILE), ("keep", "keep\n", FILE)];
            let f = repo_with(&base, &target);
            git_ok(f.path(), &["config", "core.ignorecase", "true"]);
            git_ok(f.path(), &["mv", "README", "readme"]);
            let before = state(&f.repo);
            let (theirs, twin_repo) = twin(f.path());
            let git = test_support::git(theirs.path(), operation.git);
            assert_eq!(git.status.success(), !refused, "{label}: {git:?}");

            let ours = (operation.run)(&f, &f.reopened());

            if refused {
                assert!(
                    matches!(ours, Outcome::LocalChanges(_)),
                    "{label}: {ours:?}"
                );
                assert_eq!(state(&f.repo), before, "{label}");
            } else {
                assert_eq!(ours, Outcome::Done, "{label}");
                assert_eq!(state(&f.repo), state(&twin_repo), "{label}");
            }
        }
    }
}

/// A submodule commit staged where the target records another one.
#[test]
fn a_staged_submodule_commit_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let commit = |digit: &str| digit.repeat(40);
    for operation in OPERATIONS {
        let f = fixture();
        let link = |digit: &str| format!("160000,{},sub", commit(digit));
        let stage = |digit: &str| {
            git_ok(
                f.path(),
                &["update-index", "--add", "--cacheinfo", &link(digit)],
            );
        };
        for (digit, branch) in [("1", "refs/heads/main"), ("2", "refs/heads/topic")] {
            stage(digit);
            let tree = {
                let mut index = f.repo.index().unwrap();
                index.read(true).unwrap();
                index.write_tree().unwrap()
            };
            let tree = f.repo.find_tree(tree).unwrap();
            let signature = f.repo.signature().unwrap();
            let main = common::head_id(&f.repo);
            let parent = f.repo.find_commit(main).unwrap();
            let id = f
                .repo
                .commit(None, &signature, &signature, "sub", &tree, &[&parent])
                .unwrap();
            f.repo.reference(branch, id, true, "test").unwrap();
            f.repo
                .reference("refs/remotes/origin/main", id, true, "test")
                .unwrap();
        }
        let f = Fixture {
            topic: f.repo.refname_to_id("refs/heads/topic").unwrap(),
            ..f
        };
        git_ok(
            f.path(),
            &[
                "update-index",
                "--cacheinfo",
                &format!("160000,{},sub", commit("3")),
            ],
        );
        let before = state(&f.repo);
        let (theirs, _twin) = twin(f.path());
        let git = test_support::git(theirs.path(), operation.git);
        assert!(!git.status.success(), "{}: {git:?}", operation.name);

        let ours = (operation.run)(&f, &f.reopened());

        assert!(
            matches!(ours, Outcome::LocalChanges(_)),
            "{}: {ours:?}",
            operation.name
        );
        assert_eq!(state(&f.repo), before, "{}", operation.name);
    }
}

/// A branch without commits: git compares with an empty tree.
#[test]
fn a_merge_or_pull_into_a_branch_without_commits_keeps_what_is_staged_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for pull in [false, true] {
        for (staged, on_disk, refused) in [
            ("mine\n", None, true),
            ("mine\n", Some("mine\n"), true),
            ("a, topic\n", Some("a, topic\n"), false),
            ("a, topic\n", Some("edited\n"), false),
        ] {
            let label = format!("pull {pull}, staged {staged:?}, on disk {on_disk:?}");
            let f = fixture();
            git_ok(f.path(), &["switch", "-q", "--orphan", "fresh"]);
            write_file(f.path(), "a.txt", staged);
            git_ok(f.path(), &["add", "a.txt"]);
            match on_disk {
                Some(content) => write_file(f.path(), "a.txt", content),
                None => remove(f.path(), "a.txt"),
            }
            let before = state(&f.repo);
            let (theirs, twin_repo) = twin(f.path());
            let git = test_support::git(theirs.path(), &["merge", "topic"]);
            assert_eq!(git.status.success(), !refused, "{label}: {git:?}");

            let repo = f.reopened();
            let done = match pull {
                true => pull_after_fetch(&repo, "origin", "main").is_ok(),
                false => start_merge(&repo, "topic", MergeOptions::default()).is_ok(),
            };

            assert_eq!(done, !refused, "{label}");
            let expected = if refused { before } else { state(&twin_repo) };
            assert_eq!(state(&f.repo), expected, "{label}");
        }
    }
}

/// Without an index file git takes the files for untracked ones.
#[test]
fn a_missing_index_file_is_refused_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    for operation in OPERATIONS {
        let f = repo_with(&[("a.txt", "a\n", FILE)], &[("a.txt", "a, topic\n", FILE)]);
        // An index read before the file went missing doesn't count.
        let repo = f.reopened();
        assert_eq!(repo.index().unwrap().len(), 1);
        std::fs::remove_file(repo.path().join("index")).unwrap();
        let (theirs, _twin) = twin(f.path());
        let git = test_support::git(theirs.path(), operation.git);
        assert!(!git.status.success(), "{}", operation.name);

        let ours = (operation.run)(&f, &repo);

        let refused = matches!(ours, Outcome::LocalChanges(_));
        assert!(refused, "{}: {ours:?}", operation.name);
        assert_eq!(common::read(f.path(), "a.txt"), "a\n");
    }
}

fn stage_only(f: &Fixture) -> State {
    REFUSED[0].2(f.path());
    state(&f.repo)
}

/// The branch is made and stays, as after any refused `git switch -c`'s checkout here.
#[test]
fn a_new_branch_is_not_switched_to_over_a_staged_change() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture();
    let before = stage_only(&f);

    let error = create_branch(&f.reopened(), "fresh", "topic").unwrap_err();

    assert!(matches!(error, BranchError::LocalChanges(name) if name == "fresh"));
    let mut after = state(&f.repo);
    assert_eq!(after.refs.remove("refs/heads/fresh"), Some(Some(f.topic)));
    assert_eq!(after, before);
}

/// Stash and switch is the way on the refusal offers. The new branch's version of the file is
/// another one, so the staged change can't be staged there; it stays in the stash list.
#[test]
fn stash_and_switch_keeps_a_change_only_staged() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture();
    stage_only(&f);
    let mut repo = f.reopened();

    let outcome = stash_and_switch(&mut repo, "topic", true).unwrap();

    assert!(
        matches!(outcome, StashSwitchOutcome::NotReapplied { .. }),
        "{outcome:?}"
    );
    assert_eq!(state(&f.repo).head, "refs/heads/topic");
    assert_eq!(state(&f.repo).status, []);
    let stashes = git_core::stash::list_stashes(&mut repo).unwrap();
    assert_eq!(stashes.len(), 1);
    let staged = test_support::git(f.path(), &["show", "stash@{0}^2:a.txt"]);
    assert_eq!(String::from_utf8_lossy(&staged.stdout), "staged only\n");
}

/// A staged change that is in the file too is applied unstaged when it can't be staged.
#[test]
fn stash_and_switch_leaves_a_conflicting_staged_change_to_resolve() {
    let f = fixture();
    write_file(f.path(), "a.txt", "staged\n");
    let mut index = f.repo.index().unwrap();
    index.add_path(Path::new("a.txt")).unwrap();
    index.write().unwrap();

    let outcome = stash_and_switch(&mut f.reopened(), "topic", true).unwrap();

    let files = vec!["a.txt".to_string()];
    assert_eq!(outcome, StashSwitchOutcome::Conflicted { files });
}

/// A staged change that merges with the target's comes along.
#[test]
fn stash_and_switch_still_brings_a_staged_change_along() {
    if !test_support::require_tool("git") {
        return;
    }
    let lines = |first: &str, last: &str| format!("{first}\n2\n3\n4\n5\n6\n7\n{last}\n");
    let (base, target, mine) = (lines("1", "8"), lines("1", "topic"), lines("mine", "8"));
    let f = repo_with(&[("a.txt", &base, FILE)], &[("a.txt", &target, FILE)]);
    write_file(f.path(), "a.txt", &mine);
    git_ok(f.path(), &["add", "a.txt"]);

    let outcome = stash_and_switch(&mut f.reopened(), "topic", true).unwrap();

    assert_eq!(outcome, StashSwitchOutcome::Reapplied);
    assert_eq!(common::read(f.path(), "a.txt"), lines("mine", "topic"));
}

/// Abort of a stopped sequence rewinds the branch with a checkout.
#[test]
fn an_aborted_sequence_keeps_a_change_only_staged_as_git_does() {
    use git_core::pick::{abort_sequence, cherry_pick_many};
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    let tree = |files: &[(&str, &str)], parents: &[Oid]| {
        let files: Vec<_> = files.iter().map(|(p, c)| (*p, *c, FILE)).collect();
        common::commit_tree(&repo, &files, parents, "step")
    };
    let base = tree(&[("s.txt", "base\n"), ("one.txt", "0\n")], &[]);
    let one = tree(&[("s.txt", "base\n"), ("one.txt", "1\n")], &[base]);
    let two = tree(&[("s.txt", "two\n"), ("one.txt", "1\n")], &[one]);
    let ours = tree(&[("s.txt", "ours\n"), ("one.txt", "0\n")], &[base]);
    repo.reference("refs/heads/main", ours, true, "test")
        .unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let (theirs, twin_repo) = twin(dir.path());
    let picked = [one.to_string(), two.to_string()];
    let run = cherry_pick_many(&repo, &picked, git_core::hooks::HookOptions::default());
    let sequence = run.state.expect("stopped at the conflict");
    let git = test_support::git(theirs.path(), &["cherry-pick", &picked[0], &picked[1]]);
    assert!(!git.status.success());
    for dir in [dir.path(), theirs.path()] {
        write_file(dir, "s.txt", "resolved\n");
        write_file(dir, "one.txt", "staged only\n");
        git_ok(dir, &["add", "s.txt", "one.txt"]);
        write_file(dir, "one.txt", "1\n");
    }
    let git = test_support::git(theirs.path(), &["cherry-pick", "--abort"]);
    assert!(!git.status.success(), "{git:?}");
    let staged = state(&twin_repo).index;

    let repo = Repository::open(dir.path()).unwrap();
    abort_sequence(&repo, &sequence).unwrap_err();

    let one_txt = |index: &[(String, Oid, u32, u16)]| {
        index
            .iter()
            .find(|entry| entry.0 == "one.txt")
            .map(|entry| entry.1)
    };
    assert_eq!(one_txt(&state(&repo).index), one_txt(&staged));
    assert_eq!(common::read(dir.path(), "one.txt"), "1\n");
}

/// Starting a bisect checks a commit in the middle out; Reset goes back.
#[test]
fn a_bisect_keeps_a_change_only_staged() {
    use git_core::bisect::{reset, start, BisectError};
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    let mut commits = Vec::new();
    for content in ["1\n", "2\n", "3\n"] {
        let parents: Vec<Oid> = commits.last().copied().into_iter().collect();
        commits.push(common::commit_tree(
            &repo,
            &[("a.txt", content, FILE)],
            &parents,
            content,
        ));
    }
    repo.reference("refs/heads/main", commits[2], true, "test")
        .unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let stage_only = |head: &str| {
        write_file(dir.path(), "a.txt", "staged only\n");
        git_ok(dir.path(), &["add", "a.txt"]);
        write_file(dir.path(), "a.txt", head);
    };
    let (bad, good) = (commits[2].to_string(), commits[0].to_string());

    stage_only("3\n");
    let before = state(&repo).index;
    let error = start(&repo, &bad, Some(&good)).unwrap_err();
    assert!(matches!(&error, BisectError::LocalChanges(id) if *id == commits[1].to_string()[..7]));
    assert_eq!(state(&repo).index, before);

    git_ok(dir.path(), &["reset", "-q", "--hard"]);
    start(&repo, &bad, Some(&good)).unwrap();
    stage_only("2\n");
    let before = state(&repo);
    let error = reset(&repo).unwrap_err();
    assert!(matches!(&error, BisectError::LocalChanges(name) if name == "main"));
    assert_eq!(state(&repo), before);
}

/// The other operations that check out over HEAD refuse a change only staged too.
#[test]
fn merges_picks_and_rebases_refuse_a_change_only_staged() {
    if !test_support::require_tool("git") {
        return;
    }
    type Refuses = fn(&Repository, &Fixture) -> bool;
    let refuses: [(&str, Refuses); 4] = [
        ("merge", |repo, _| {
            let no_ff = MergeOptions {
                fast_forward: git_core::merge::FastForward::Never,
                ..MergeOptions::default()
            };
            start_merge(repo, "topic", no_ff).is_err()
        }),
        ("squash merge", |repo, _| {
            let squash = MergeOptions {
                squash: true,
                ..MergeOptions::default()
            };
            start_merge(repo, "topic", squash).is_err()
        }),
        ("cherry-pick", |repo, f| {
            git_core::pick::cherry_pick(
                repo,
                &f.topic.to_string(),
                None,
                git_core::hooks::HookOptions::default(),
            )
            .is_err()
        }),
        ("rebase", |repo, _| {
            matches!(
                git_core::rebase::start_rebase(repo, "topic", Vec::new()),
                Err(git_core::rebase::RebaseError::LocalChanges { .. })
            )
        }),
    ];
    for (name, refuses) in refuses {
        let f = fixture();
        let before = stage_only(&f);
        assert!(refuses(&f.reopened(), &f), "{name}");
        assert_eq!(state(&f.repo), before, "{name}");
    }
}

/// `main` has the files `file` and `gone` and the folders `folder`, `up/folder` and `pair`; the
/// target has the folders `file` and `fresh`, the files `folder`, `up/folder` and `new`, and
/// neither `gone` nor `pair/y`.
fn swapping() -> Fixture {
    repo_with(
        &[
            (".gitignore", "*.log\n", FILE),
            ("file", "file\n", FILE),
            ("folder/x", "x\n", FILE),
            ("gone", "gone\n", FILE),
            ("pair/x", "x\n", FILE),
            ("pair/y", "y\n", FILE),
            ("up/folder/x", "x\n", FILE),
        ],
        &[
            (".gitignore", "*.log\n", FILE),
            ("file/x", "x, topic\n", FILE),
            ("file/y", "y, topic\n", FILE),
            ("folder", "a file\n", FILE),
            ("fresh/x", "x\n", FILE),
            ("new", "new\n", FILE),
            ("pair/x", "x\n", FILE),
            ("up/folder", "a file\n", FILE),
        ],
    )
}

fn remove_folder(dir: &Path, path: &str) {
    std::fs::remove_dir_all(dir.join(path)).unwrap();
}

/// `state` without the empty folders, which git doesn't record.
fn without_empty_folders(mut state: State) -> State {
    let paths: Vec<String> = state.files.keys().cloned().collect();
    state.files.retain(|path, content| {
        let below = format!("{path}/");
        content.is_some() || paths.iter().any(|other| other.starts_with(&below))
    });
    state
}

/// Where a file and a folder want one name (#1551), and nothing is lost.
const SWAPPED: [Change; 10] = [
    (
        "a part of the folder and a new file staged",
        "file",
        |dir| {
            remove(dir, "file");
            write_file(dir, "file/x", "x, topic\n");
            write_file(dir, "new", "new\n");
            git_ok(dir, &["add", "-A", "file", "new"]);
            write_file(dir, "new", "edited again\n");
        },
    ),
    ("the folder deleted", "folder", |dir| {
        remove_folder(dir, "folder");
    }),
    ("the folder's file deleted", "folder", |dir| {
        remove(dir, "folder/x");
    }),
    ("the folder's deletion staged", "folder", |dir| {
        git_ok(dir, &["rm", "-q", "-r", "folder"]);
    }),
    (
        "a folder and the one above it deleted",
        "up/folder",
        |dir| {
            remove_folder(dir, "up");
        },
    ),
    ("the file's deletion staged", "file", |dir| {
        git_ok(dir, &["rm", "-q", "file"]);
    }),
    ("the target's folder staged", "file", |dir| {
        remove(dir, "file");
        write_file(dir, "file/x", "x, topic\n");
        write_file(dir, "file/y", "y, topic\n");
        git_ok(dir, &["add", "-A", "file"]);
        write_file(dir, "file/z.log", "ignored\n");
    }),
    ("a part of the target's folder staged", "file", |dir| {
        remove(dir, "file");
        write_file(dir, "file/x", "x, topic\n");
        git_ok(dir, &["add", "-A", "file"]);
    }),
    ("that part staged, its file gone", "file", |dir| {
        remove(dir, "file");
        write_file(dir, "file/x", "x, topic\n");
        git_ok(dir, &["add", "-A", "file"]);
        remove_folder(dir, "file");
    }),
    ("the target's folder staged, a file gone", "file", |dir| {
        remove(dir, "file");
        write_file(dir, "file/x", "x, topic\n");
        write_file(dir, "file/y", "y, topic\n");
        git_ok(dir, &["add", "-A", "file"]);
        remove(dir, "file/y");
    }),
];

#[test]
fn a_file_and_a_folder_swap_as_with_git_after_a_deletion() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut wrong = Vec::new();
    for (name, _, change) in SWAPPED {
        for operation in OPERATIONS {
            let label = format!("{}, {name}", operation.name);
            let f = swapping();
            change(f.path());
            let (theirs, twin_repo) = twin(f.path());
            git_ok(theirs.path(), operation.git);

            let outcome = (operation.run)(&f, &f.reopened());

            let ours = without_empty_folders(state(&f.repo));
            let theirs = without_empty_folders(state(&twin_repo));
            if outcome != Outcome::Done || ours != theirs {
                wrong.push(format!("{label}: {outcome:?}, {:?}", ours.status));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Changes a checkout would lose, or leave an index with a file and a folder of one name for,
/// and the path of the change. git refuses some, and goes over the file or leaves such an index
/// for the others.
const LOST_IN_A_SWAP: [Change; 17] = [
    ("a staged folder for a new file, gone", "new/x", |dir| {
        write_file(dir, "new/x", "mine\n");
        git_ok(dir, &["add", "new/x"]);
        remove_folder(dir, "new");
    }),
    ("the same, its folder kept", "new/x", |dir| {
        write_file(dir, "new/x", "mine\n");
        git_ok(dir, &["add", "new/x"]);
        remove(dir, "new/x");
    }),
    ("a staged folder for a file", "file/z", |dir| {
        remove(dir, "file");
        write_file(dir, "file/z", "mine\n");
        git_ok(dir, &["add", "-A", "file"]);
    }),
    ("the same, edited after staging", "file/z", |dir| {
        remove(dir, "file");
        write_file(dir, "file/z", "mine\n");
        git_ok(dir, &["add", "-A", "file"]);
        write_file(dir, "file/z", "edited again\n");
    }),
    ("the same, with a file of the target's", "file/z", |dir| {
        remove(dir, "file");
        write_file(dir, "file/x", "x, topic\n");
        write_file(dir, "file/z", "mine\n");
        git_ok(dir, &["add", "-A", "file"]);
    }),
    ("a staged file for a new folder, gone", "fresh", |dir| {
        write_file(dir, "fresh", "mine\n");
        git_ok(dir, &["add", "fresh"]);
        remove(dir, "fresh");
    }),
    ("an untracked folder for a file", "file/z", |dir| {
        remove(dir, "file");
        write_file(dir, "file/z", "mine\n");
    }),
    ("the same, with a name of the target's", "file/x", |dir| {
        remove(dir, "file");
        write_file(dir, "file/x", "mine\n");
    }),
    ("the file's deletion staged", "file/z", |dir| {
        git_ok(dir, &["rm", "-q", "file"]);
        write_file(dir, "file/deep/z", "mine\n");
        write_file(dir, "file/z", "mine\n");
    }),
    ("the target's file staged, then edited", "file/x", |dir| {
        remove(dir, "file");
        write_file(dir, "file/x", "x, topic\n");
        git_ok(dir, &["add", "-A", "file"]);
        write_file(dir, "file/x", "edited again\n");
    }),
    ("an ignored file for a file", "file/z.log", |dir| {
        git_ok(dir, &["rm", "-q", "file"]);
        write_file(dir, "file/z.log", "mine\n");
    }),
    ("an untracked file in the folder", "folder/z", |dir| {
        write_file(dir, "folder/z", "mine\n");
    }),
    ("an ignored file in the folder", "folder/z.log", |dir| {
        write_file(dir, "folder/z.log", "mine\n");
    }),
    ("a staged file in the folder", "folder/z", |dir| {
        write_file(dir, "folder/z", "mine\n");
        git_ok(dir, &["add", "folder/z"]);
    }),
    ("the same, all files gone", "folder/z", |dir| {
        write_file(dir, "folder/z", "mine\n");
        git_ok(dir, &["add", "folder/z"]);
        remove_folder(dir, "folder");
    }),
    ("a file for a folder losing a file", "pair", |dir| {
        remove_folder(dir, "pair");
        write_file(dir, "pair", "mine\n");
    }),
    ("a folder for a file the target deletes", "gone", |dir| {
        remove(dir, "gone");
        write_file(dir, "gone/z", "mine\n");
    }),
];

#[test]
fn a_file_and_a_folder_of_one_name_refuse_before_anything_is_lost() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut wrong = Vec::new();
    for ignore_case in [false, true] {
        for (name, path, change) in LOST_IN_A_SWAP {
            for operation in OPERATIONS {
                let label = format!("{}, {name}, ignorecase {ignore_case}", operation.name);
                let f = swapping();
                let mut config = f.repo.config().unwrap();
                config.set_bool("core.ignorecase", ignore_case).unwrap();
                change(f.path());
                let before = state(&f.repo);
                let repo = f.reopened();

                let outcome = (operation.run)(&f, &repo);

                let named = match &outcome {
                    Outcome::LocalChanges(named) => match operation.name {
                        "fast-forward pull" => named.iter().any(|name| name == path),
                        "fast-forward merge" => {
                            named[0].contains(path) || named[0].contains(" other file")
                        }
                        _ => true,
                    },
                    _ => false,
                };
                let after = state(&f.repo);
                if !named || after != before {
                    wrong.push(format!("{label}: {outcome:?}, {:?}", after.files));
                    continue;
                }
                let conflicts = switch_conflicts(&repo, "topic").unwrap();
                if !conflicts.iter().any(|name| name == path) {
                    wrong.push(format!("{label}: conflicts {conflicts:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Create branch, and the way on that a refusal offers: Stash and switch.
#[test]
fn a_new_branch_and_stash_and_switch_lose_nothing_in_a_swap() {
    let untracked_folder = |f: &Fixture| {
        remove(f.path(), "file");
        write_file(f.path(), "file/z", "mine\n");
    };
    let f = swapping();
    untracked_folder(&f);
    let before = state(&f.repo);
    let error = create_branch(&f.reopened(), "fresh-branch", "topic").unwrap_err();
    assert!(matches!(error, BranchError::LocalChanges(name) if name == "fresh-branch"));
    let mut after = state(&f.repo);
    after.refs.remove("refs/heads/fresh-branch");
    assert_eq!(after, before);

    let outcome = stash_and_switch(&mut f.reopened(), "topic", false).unwrap();
    assert_eq!(outcome, StashSwitchOutcome::Stashed);
    let switched = state(&f.repo);
    assert_eq!(switched.head, "refs/heads/topic");
    assert_eq!(switched.status, []);
    switch_branch(&f.reopened(), "main").unwrap();
    git_core::stash::pop_stash(&mut f.reopened(), 0, None, true).unwrap();
    let back = state(&f.repo);
    assert_eq!((back.files, back.status), (before.files, before.status));

    let f = swapping();
    remove_folder(f.path(), "folder");
    create_branch(&f.reopened(), "fresh-branch", "topic").unwrap();
    assert_eq!(common::read(f.path(), "folder"), "a file\n");
    assert_eq!(state(&f.repo).status, []);
}

/// A branch without commits: every file staged is new.
#[test]
fn a_merge_or_pull_into_a_branch_without_commits_never_mixes_a_file_and_a_folder() {
    for pull in [false, true] {
        for (path, staged) in [("new/x", true), ("fresh", true), ("file", false)] {
            let label = format!("pull {pull}, {path}");
            let f = swapping();
            f.repo.set_head("refs/heads/unborn").unwrap();
            let mut index = f.repo.index().unwrap();
            index.clear().unwrap();
            for name in ["file", "gone"] {
                remove(f.path(), name);
            }
            for name in ["folder", "pair", "up"] {
                remove_folder(f.path(), name);
            }
            remove(f.path(), ".gitignore");
            write_file(f.path(), path, "mine\n");
            if staged {
                index.add_path(Path::new(path)).unwrap();
                remove(f.path(), path);
            }
            index.write().unwrap();
            let before = state(&f.repo);
            let repo = f.reopened();

            let done = match pull {
                true => pull_after_fetch(&repo, "origin", "main").is_ok(),
                false => start_merge(&repo, "topic", MergeOptions::default()).is_ok(),
            };

            assert!(!done, "{label}");
            assert_eq!(state(&f.repo), before, "{label}");
        }
    }
}

/// Abort of a stopped sequence rewinds the branch over a step that made a file of a folder.
#[test]
fn an_aborted_sequence_swaps_back_and_loses_nothing() {
    use git_core::pick::{abort_sequence, cherry_pick_many};
    for untracked in [false, true] {
        let (dir, repo) = init_repo();
        repo.set_head("refs/heads/main").unwrap();
        let tree = |files: &[(&str, &str)], parents: &[Oid]| {
            let files: Vec<_> = files.iter().map(|(p, c)| (*p, *c, FILE)).collect();
            common::commit_tree(&repo, &files, parents, "step")
        };
        let base = tree(&[("s", "base\n"), ("p/x", "x\n")], &[]);
        let one = tree(&[("s", "base\n"), ("p", "a file\n")], &[base]);
        let two = tree(&[("s", "two\n"), ("p", "a file\n")], &[one]);
        let ours = tree(&[("s", "ours\n"), ("p/x", "x\n")], &[base]);
        repo.reference("refs/heads/main", ours, true, "test")
            .unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let picked = [one.to_string(), two.to_string()];
        let run = cherry_pick_many(&repo, &picked, git_core::hooks::HookOptions::default());
        let sequence = run.state.expect("stopped at the conflict");
        assert_eq!(common::read(dir.path(), "p"), "a file\n");
        remove(dir.path(), "p");
        if untracked {
            write_file(dir.path(), "p/mine", "mine\n");
        }

        let aborted = abort_sequence(&Repository::open(dir.path()).unwrap(), &sequence);

        if untracked {
            aborted.unwrap_err();
            assert_eq!(common::read(dir.path(), "p/mine"), "mine\n");
            assert!(!dir.path().join("p/x").exists());
        } else {
            assert!(aborted.unwrap().rewound);
            assert_eq!(common::read(dir.path(), "p/x"), "x\n");
            assert_eq!(state(&repo).status, []);
        }
    }
}

/// Bisect checks out commits; its Reset goes back.
#[test]
fn a_bisect_over_a_swap_loses_nothing() {
    use git_core::bisect::{reset, start, BisectError};
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    let mut commits: Vec<Oid> = Vec::new();
    for files in [
        [("p/x", "1\n", FILE)],
        [("p", "2\n", FILE)],
        [("p/x", "3\n", FILE)],
    ] {
        let parents: Vec<Oid> = commits.last().copied().into_iter().collect();
        commits.push(common::commit_tree(&repo, &files, &parents, "step"));
    }
    repo.reference("refs/heads/main", commits[2], true, "test")
        .unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let (bad, good) = (commits[2].to_string(), commits[0].to_string());
    write_file(dir.path(), "p/mine", "mine\n");
    let before = state(&repo);

    let error = start(&repo, &bad, Some(&good)).unwrap_err();

    assert!(matches!(error, BisectError::LocalChanges(_)), "{error}");
    let after = state(&repo);
    assert_eq!((after.files, after.index), (before.files, before.index));

    remove(dir.path(), "p/mine");
    start(&repo, &bad, Some(&good)).unwrap();
    assert_eq!(common::read(dir.path(), "p"), "2\n");
    remove(dir.path(), "p");
    reset(&repo).unwrap();
    assert_eq!(common::read(dir.path(), "p/x"), "3\n");
    assert_eq!(state(&repo).status, []);
}

/// A refusal of libgit2's own comes after the folders it needs are made or removed.
#[test]
fn a_refused_swap_leaves_the_folders_as_they_were() {
    for operation in OPERATIONS {
        let f = swapping();
        remove_folder(f.path(), "folder");
        remove(f.path(), "up/folder/x");
        std::fs::create_dir_all(f.path().join("up/folder/empty/deep")).unwrap();
        write_file(f.path(), "gone", "edited\n");
        let before = state(&f.repo);

        let outcome = (operation.run)(&f, &f.reopened());

        let refused = matches!(outcome, Outcome::LocalChanges(_));
        assert!(refused, "{}: {outcome:?}", operation.name);
        assert_eq!(state(&f.repo), before, "{}", operation.name);
    }
}

#[test]
fn the_refusal_of_a_swap_says_whether_all_changes_are_staged() {
    if !test_support::require_tool("git") {
        return;
    }
    for (staged, expected) in [
        (
            true,
            "your staged changes to file/z would be overwritten; commit or stash them first",
        ),
        (
            false,
            "your local changes to file/z would be overwritten; commit, stash or move them first",
        ),
    ] {
        let f = swapping();
        remove(f.path(), "file");
        write_file(f.path(), "file/z", "mine\n");
        if staged {
            git_ok(f.path(), &["add", "-A", "file"]);
        }

        let outcome = (OPERATIONS[2].run)(&f, &f.reopened());

        assert_eq!(outcome, Outcome::LocalChanges(vec![expected.to_string()]));
    }
}

/// Nothing to do for the target's whole folder, already staged: no empty folder is left either.
#[test]
fn a_staged_folder_whose_files_are_gone_leaves_no_folder() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = swapping();
    remove(f.path(), "file");
    write_file(f.path(), "file/x", "x, topic\n");
    write_file(f.path(), "file/y", "y, topic\n");
    git_ok(f.path(), &["add", "-A", "file"]);
    remove_folder(f.path(), "file");

    switch_branch(&f.reopened(), "topic").unwrap();

    assert!(!f.path().join("file").exists());
}
