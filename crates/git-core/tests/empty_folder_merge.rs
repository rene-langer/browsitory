//! A merge, squash, cherry-pick, revert and rebase where a folder becomes a file (#1556): over
//! empty folders as with git, over a file git doesn't track refused before anything is written.
//! The operations that only check a tree out are in `file_folder_checkout.rs`.

mod common;

use std::path::Path;

use common::{git_ok, init_repo, state, twin, write_file, State};
use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::merge::{start_merge, FastForward, MergeOptions, MergeOutcome};
use git_core::pick::{cherry_pick, PickOutcome};
use git_core::rebase::{start_rebase, RebaseAction, RebasePlanEntry, RebaseStepResult};

type Error = Box<dyn std::error::Error>;

struct Operation {
    name: &'static str,
    /// Whether it stopped at a conflict.
    ours: fn(&Repository) -> Result<bool, Error>,
    git: &'static [&'static str],
}

fn id(repo: &Repository, name: &str) -> String {
    repo.revparse_single(name).unwrap().id().to_string()
}

fn merge(repo: &Repository, options: MergeOptions) -> Result<bool, Error> {
    let outcome = start_merge(repo, "topic", options)?;
    Ok(matches!(outcome, MergeOutcome::Conflicted { .. }))
}

fn rebase(repo: &Repository, onto: &str) -> Result<bool, Error> {
    let plan = git_core::rebase::commits_since(repo, onto)?
        .into_iter()
        .map(|commit| RebasePlanEntry {
            commit_id: commit.id,
            action: RebaseAction::Pick,
            combined_message: None,
        })
        .collect();
    let (_, step) = start_rebase(repo, onto, plan)?;
    Ok(matches!(step, RebaseStepResult::Conflicted { .. }))
}

const OPERATIONS: [Operation; 5] = [
    Operation {
        name: "merge commit",
        ours: |repo| {
            let options = MergeOptions {
                fast_forward: FastForward::Never,
                ..MergeOptions::default()
            };
            merge(repo, options)
        },
        git: &["merge", "--no-ff", "--no-commit", "topic"],
    },
    Operation {
        name: "squash merge",
        ours: |repo| {
            let options = MergeOptions {
                squash: true,
                ..MergeOptions::default()
            };
            merge(repo, options)
        },
        git: &["merge", "--squash", "topic"],
    },
    Operation {
        name: "cherry-pick",
        ours: |repo| {
            let outcome = cherry_pick(repo, &id(repo, "topic"), None, HookOptions::default())?;
            Ok(matches!(outcome, PickOutcome::Conflicted { .. }))
        },
        git: &["cherry-pick", "topic"],
    },
    Operation {
        name: "cherry-pick without a commit",
        ours: |repo| {
            let kind = git_core::pick::SequenceKind::CherryPick;
            let ids = [id(repo, "topic")];
            let outcome = git_core::pick::apply_without_commit(repo, kind, &ids, None, false)?;
            let staged = git_core::pick::StagedOutcome::Staged;
            Ok(outcome != staged)
        },
        git: &["cherry-pick", "--no-commit", "topic"],
    },
    Operation {
        name: "rebase",
        ours: |repo| rebase(repo, "topic"),
        git: &["rebase", "topic"],
    },
];

/// `topic` replaces the folder `folder` by a file and adds the file `new`; with `conflict` it
/// also changes `both` as `main` doesn't. `main` is checked out, one commit ahead.
fn fixture(conflict: bool) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = init_repo();
    repo.set_head("refs/heads/main").unwrap();
    let path = dir.path();
    write_file(path, "folder/x", "x\n");
    write_file(path, "folder/deep/y", "y\n");
    write_file(path, "both", "base\n");
    write_file(path, "zlast", "base\n");
    let commit = |message: &str| {
        git_ok(path, &["add", "-A"]);
        git_ok(path, &["commit", "-q", "-m", message]);
    };
    commit("base");
    git_ok(path, &["switch", "-q", "-c", "topic"]);
    std::fs::remove_dir_all(path.join("folder")).unwrap();
    write_file(path, "folder", "a file\n");
    write_file(path, "new", "new\n");
    write_file(path, "zlast", "theirs\n");
    if conflict {
        write_file(path, "both", "theirs\n");
    }
    commit("topic");
    git_ok(path, &["switch", "-q", "main"]);
    if conflict {
        write_file(path, "both", "ours\n");
    }
    write_file(path, "mine", "mine\n");
    commit("main");
    write_file(path, ".git/info/exclude", "*.log\n");
    (dir, repo)
}

/// Index, status and files: the commits' ids hold the time they were made.
fn ends(state: State) -> impl PartialEq + std::fmt::Debug {
    let index = state.index.into_iter().map(|entry| (entry.0, entry.1));
    (index.collect::<Vec<_>>(), state.status, state.files)
}

#[test]
fn empty_folders_where_a_file_comes_go_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    type Change = (&'static str, fn(&Path));
    let changes: [Change; 4] = [
        ("an empty folder", |dir| {
            std::fs::create_dir(dir.join("folder/e")).unwrap();
        }),
        ("empty folders in each other", |dir| {
            std::fs::create_dir_all(dir.join("folder/deep/e/f")).unwrap();
        }),
        ("empty folders where nothing was", |dir| {
            std::fs::create_dir_all(dir.join("new/e/f")).unwrap();
        }),
        ("both", |dir| {
            std::fs::create_dir_all(dir.join("new/e/f")).unwrap();
            std::fs::create_dir_all(dir.join("folder/e/f")).unwrap();
        }),
    ];
    let mut wrong = Vec::new();
    for conflict in [false, true] {
        let (template, _repo) = fixture(conflict);
        for (change, make) in changes {
            for operation in &OPERATIONS {
                let (ours_dir, ours) = twin(template.path());
                make(ours_dir.path());
                let (theirs_dir, theirs) = twin(ours_dir.path());

                let result = (operation.ours)(&ours);

                let output = test_support::git(theirs_dir.path(), operation.git);
                assert_eq!(output.status.success(), !conflict, "{output:?}");
                let (after, git) = (ends(state(&ours)), ends(state(&theirs)));
                let stopped = result.as_ref().is_ok_and(|stopped| *stopped == conflict);
                // The rebased commit's side of a conflict has its id in its label.
                let as_git = conflict && operation.name != "merge commit"
                    || format!("{after:?}") == format!("{git:?}");
                if !stopped || !as_git || ours_dir.path().join("new").is_dir() {
                    wrong.push(format!(
                        "{change}, conflict {conflict}, {}: {result:?}\n    {after:?}\n    {git:?}",
                        operation.name
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// A file git doesn't track in the folder: every operation refuses, says so the same way, and
/// has written nothing. The empty folders beside it stay too.
#[test]
fn a_file_in_the_folder_refuses_before_anything_is_written() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut wrong = Vec::new();
    for conflict in [false, true] {
        let (template, _repo) = fixture(conflict);
        for file in ["folder/mine", "folder/deep/mine", "folder/mine.log"] {
            for operation in &OPERATIONS {
                let (dir, repo) = twin(template.path());
                write_file(dir.path(), file, "mine\n");
                std::fs::create_dir_all(dir.path().join("folder/e/f")).unwrap();
                let before = state(&repo);

                let result = (operation.ours)(&repo);

                let mut after = state(&repo);
                // Written before a rebase checks anything out, as git does.
                after.refs.remove("ORIG_HEAD");
                let said = result.as_ref().is_err_and(|error| {
                    let error = error.to_string();
                    error.contains("would be overwritten") && error.contains(file)
                });
                if !said || after != before {
                    wrong.push(format!(
                        "{file}, conflict {conflict}, {}: {result:?}, {:?}",
                        operation.name, after.status
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
