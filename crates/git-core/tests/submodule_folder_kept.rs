//! A submodule the target of an operation doesn't have (#1557): git takes it out of the index and
//! leaves its folder, untracked, with the repository and every file in it. Every operation that
//! checks a tree out, from every state of the submodule, and the way back, next to the git CLI.

mod common;

use std::path::Path;

use common::{git_ok, init_repo, state, twin, write_file, State};
use git2::Repository;
use git_core::hooks::HookOptions;
use git_core::merge::{start_merge, FastForward, MergeOptions};

type Error = Box<dyn std::error::Error>;

/// Runs git in `dir` and returns its output; also when it fails.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn commit(dir: &Path, message: &str) {
    git_ok(dir, &["add", "-A"]);
    git_ok(dir, &["commit", "-q", "-m", message]);
}

/// A repository of its own in the folder `path`, with a tracked, an ignoring and a nested part.
fn repository(dir: &Path, path: &str) {
    let sub = dir.join(path);
    std::fs::create_dir_all(&sub).unwrap();
    git_ok(&sub, &["init", "-q"]);
    git_ok(&sub, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    for (key, value) in [
        ("user.name", "t"),
        ("user.email", "t@example.com"),
        ("core.autocrlf", "false"),
        ("maintenance.auto", "false"),
    ] {
        git_ok(&sub, &["config", key, value]);
    }
    write_file(&sub, ".gitignore", "*.log\n");
    write_file(&sub, "f", "1\n");
}

/// The submodule's repository moved to `.git/modules`, as `git submodule add` leaves it.
fn move_to_modules(dir: &Path) {
    let modules = dir.join(".git/modules/s");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::rename(dir.join("s/sub/.git"), modules.join("sub")).unwrap();
    write_file(dir, "s/sub/.git", "gitdir: ../../.git/modules/s/sub\n");
    git_ok(
        dir,
        &[
            "config",
            "-f",
            ".git/modules/s/sub/config",
            "core.worktree",
            "../../../../s/sub",
        ],
    );
}

/// Whether the submodule's repository is in its folder or in `.git/modules`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Inside,
    Modules,
}
use Place::{Inside, Modules};

/// The state the submodule is in.
type Change = (&'static str, fn(&Path));

const CHANGES: [Change; 9] = [
    ("clean", |_| {}),
    ("ignored file", |sub| write_file(sub, "x.log", "mine\n")),
    ("untracked file", |sub| write_file(sub, "u", "mine\n")),
    ("modified file", |sub| write_file(sub, "f", "mine\n")),
    ("staged file", |sub| {
        write_file(sub, "f", "mine\n");
        git_ok(sub, &["add", "f"]);
    }),
    ("moved HEAD", |sub| {
        write_file(sub, "f", "2\n");
        commit(sub, "two");
    }),
    ("another branch", |sub| {
        git_ok(sub, &["switch", "-q", "-c", "work"]);
        write_file(sub, "f", "2\n");
        commit(sub, "two");
        git_ok(sub, &["switch", "-q", "main"]);
    }),
    ("not checked out", |sub| {
        std::fs::remove_dir_all(sub).unwrap();
        std::fs::create_dir(sub).unwrap();
    }),
    ("folder deleted", |sub| {
        std::fs::remove_dir_all(sub).unwrap()
    }),
];

/// `base`, then on `main` the submodule `s/sub` (its commit records the nested repository
/// `s/sub/nested`), on `without` a commit after that without it, on `aside` one that never had
/// it. `main` is checked out.
fn fixture(place: Place) -> (tempfile::TempDir, Repository) {
    let (dir, repo) = init_repo();
    let path = dir.path();
    repo.set_head("refs/heads/main").unwrap();
    write_file(path, "a", "base\n");
    write_file(path, "b", "base\n");
    commit(path, "base");
    git_ok(path, &["branch", "aside"]);

    repository(path, "s/sub");
    repository(path, "s/sub/nested");
    commit(&path.join("s/sub/nested"), "nested");
    commit(&path.join("s/sub"), "one");
    if place == Modules {
        move_to_modules(path);
    }
    write_file(
        path,
        ".gitmodules",
        "[submodule \"s/sub\"]\n\tpath = s/sub\n\turl = https://example.invalid/sub\n",
    );
    git_ok(
        path,
        &[
            "config",
            "submodule.s/sub.url",
            "https://example.invalid/sub",
        ],
    );
    commit(path, "sub");

    // The other commits, with HEAD's index and files left alone.
    let commit_on = |branch: &str, files: &[(&str, &str)], message: &str| {
        let parent = repo.revparse_single(branch).unwrap().id();
        let files: Vec<_> = files.iter().map(|(p, c)| (*p, *c, 0o100644)).collect();
        common::commit_tree(&repo, &files, &[parent], message)
    };
    let without = commit_on("main", &[("a", "without\n"), ("b", "base\n")], "without");
    let aside = commit_on("aside", &[("a", "base\n"), ("b", "aside\n")], "aside");
    for (name, id) in [("without", without), ("aside", aside)] {
        repo.reference(&format!("refs/heads/{name}"), id, true, "test")
            .unwrap();
    }
    (dir, repo)
}

/// What is in the submodule: its HEAD, branches and status, as git sees them there.
fn inside(dir: &Path) -> Vec<String> {
    let mut all = Vec::new();
    for sub in ["s/sub", "s/sub/nested"] {
        let sub = dir.join(sub);
        // Without a repository of its own, git would report the superproject.
        if sub.join(".git").exists() {
            all.push(git(&sub, &["rev-parse", "HEAD"]));
            all.push(git(&sub, &["for-each-ref"]));
            all.push(git(&sub, &["status", "--porcelain", "--ignored"]));
        }
    }
    all
}

/// Without the ids of commits, which hold the time they were made.
type Ends = (
    Vec<(String, git2::Oid, u32)>,
    Vec<(String, git2::Status)>,
    std::collections::BTreeMap<String, Option<Vec<u8>>>,
    Vec<String>,
);

fn ends(dir: &Path) -> Ends {
    let State {
        index,
        status,
        mut files,
        ..
    } = state(&Repository::open(dir).unwrap());
    // libgit2 names a picked commit in another way than git after a conflict's last marker.
    for content in files.values_mut().flatten() {
        if let Some(at) = content.windows(8).position(|part| part == b">>>>>>> ") {
            content.truncate(at);
        }
    }
    let index = index.into_iter().map(|entry| (entry.0, entry.1, entry.2));
    let mut inside = inside(dir);
    // The skip-worktree marks as git reads them: it drops one whose folder is there.
    inside.push(git(dir, &["ls-files", "-t"]));
    (index.collect(), status, files, inside)
}

fn difference(ours: &Ends, theirs: &Ends) -> String {
    let index = |ends: &Ends| -> Vec<String> { ends.0.iter().map(|e| e.0.clone()).collect() };
    let files = |ends: &Ends| -> Vec<String> { ends.2.keys().cloned().collect() };
    format!(
        "\n    ours:   index {:?}, status {:?}, files {:?}, submodule {:?}\n    git's:  index \
         {:?}, status {:?}, files {:?}, submodule {:?}",
        index(ours),
        ours.1,
        files(ours),
        ours.3,
        index(theirs),
        theirs.1,
        files(theirs),
        theirs.3
    )
}

/// One step, here and with git, whose arguments start with `!` where it stops with an error.
struct Step {
    name: &'static str,
    ours: fn(&mut Repository) -> Result<(), Error>,
    git: &'static [&'static [&'static str]],
}

/// An operation that takes the submodule away, and the way back to it.
struct Operation {
    there: Step,
    back: Step,
}

fn id(repo: &Repository, name: &str) -> String {
    repo.revparse_single(name).unwrap().id().to_string()
}

fn hooks() -> HookOptions<'static> {
    HookOptions::default()
}

fn merge(repo: &Repository, target: &str, options: MergeOptions) -> Result<(), Error> {
    start_merge(repo, target, options)?;
    Ok(())
}

fn no_ff() -> MergeOptions {
    MergeOptions {
        fast_forward: FastForward::Never,
        ..MergeOptions::default()
    }
}

fn hard_reset(repo: &Repository, to: &str) -> Result<(), Error> {
    let to = id(repo, to);
    Ok(git_core::reset::reset_to(
        repo,
        &to,
        git_core::reset::ResetMode::Hard,
    )?)
}

const SWITCH_BACK: Step = Step {
    name: "switch back",
    ours: |repo| Ok(git_core::branch::switch_branch(repo, "main")?),
    git: &[&["switch", "main"]],
};

const RESET_BACK: Step = Step {
    name: "hard reset back",
    ours: |repo| hard_reset(repo, "main@{1}"),
    git: &[&["reset", "--hard", "main@{1}"]],
};

const ABORT_MERGE: Step = Step {
    name: "abort",
    ours: |repo| Ok(git_core::merge::abort_merge(repo)?),
    git: &[&["merge", "--abort"]],
};

const OPERATIONS: [Operation; 15] = [
    Operation {
        there: Step {
            name: "switch",
            ours: |repo| Ok(git_core::branch::switch_branch(repo, "without")?),
            git: &[&["switch", "without"]],
        },
        back: SWITCH_BACK,
    },
    Operation {
        there: Step {
            name: "switch to a branch that never had it",
            ours: |repo| Ok(git_core::branch::switch_branch(repo, "aside")?),
            git: &[&["switch", "aside"]],
        },
        back: Step {
            name: "merge the submodule in",
            ours: |repo| merge(repo, "main", MergeOptions::default()),
            git: &[&["merge", "--no-commit", "main"]],
        },
    },
    Operation {
        there: Step {
            name: "detached checkout",
            ours: |repo| {
                let id = id(repo, "without");
                Ok(git_core::branch::checkout_commit(repo, &id)?)
            },
            git: &[&["checkout", "--detach", "without"]],
        },
        back: Step {
            name: "detached checkout back",
            ours: |repo| {
                let id = id(repo, "main");
                Ok(git_core::branch::checkout_commit(repo, &id)?)
            },
            git: &[&["checkout", "--detach", "main"]],
        },
    },
    Operation {
        there: Step {
            name: "create branch",
            ours: |repo| Ok(git_core::branch::create_branch(repo, "new", "without")?),
            git: &[&["switch", "-c", "new", "without"]],
        },
        back: Step {
            name: "create branch back",
            ours: |repo| Ok(git_core::branch::create_branch(repo, "newer", "main")?),
            git: &[&["switch", "-c", "newer", "main"]],
        },
    },
    Operation {
        there: Step {
            name: "fast-forward merge",
            ours: |repo| merge(repo, "without", MergeOptions::default()),
            git: &[&["merge", "without"]],
        },
        back: RESET_BACK,
    },
    Operation {
        there: Step {
            name: "fast-forward pull",
            ours: |repo| {
                let id = repo.revparse_single("without")?.id();
                repo.reference("refs/remotes/origin/main", id, true, "test")?;
                git_core::remote::pull_after_fetch(repo, "origin", "main")?;
                Ok(())
            },
            git: &[&["merge", "--ff-only", "without"]],
        },
        back: Step {
            name: "revert",
            ours: |repo| {
                let id = id(repo, "HEAD");
                git_core::pick::revert(repo, &id, None, hooks())?;
                Ok(())
            },
            git: &[&["revert", "--no-edit", "HEAD"]],
        },
    },
    Operation {
        there: Step {
            name: "merge commit",
            ours: |repo| merge(repo, "without", no_ff()),
            git: &[&["merge", "--no-ff", "--no-commit", "without"]],
        },
        back: ABORT_MERGE,
    },
    Operation {
        there: Step {
            name: "squash merge",
            ours: |repo| {
                let squash = MergeOptions {
                    squash: true,
                    ..MergeOptions::default()
                };
                merge(repo, "without", squash)
            },
            git: &[&["merge", "--squash", "without"]],
        },
        back: Step {
            name: "hard reset to HEAD",
            ours: |repo| hard_reset(repo, "HEAD"),
            git: &[&["reset", "--hard"]],
        },
    },
    Operation {
        there: Step {
            name: "cherry-pick",
            ours: |repo| {
                let id = id(repo, "without");
                git_core::pick::cherry_pick(repo, &id, None, hooks())?;
                Ok(())
            },
            git: &[&["cherry-pick", "without"]],
        },
        back: RESET_BACK,
    },
    Operation {
        there: Step {
            name: "revert the commit that added it",
            ours: |repo| {
                let id = id(repo, "HEAD");
                git_core::pick::revert(repo, &id, None, hooks())?;
                Ok(())
            },
            git: &[&["revert", "--no-edit", "HEAD"]],
        },
        back: Step {
            name: "cherry-pick back",
            ours: |repo| {
                let id = id(repo, "HEAD~1");
                git_core::pick::cherry_pick(repo, &id, None, hooks())?;
                Ok(())
            },
            git: &[&["cherry-pick", "HEAD~1"]],
        },
    },
    Operation {
        there: Step {
            name: "revert without a commit",
            ours: |repo| {
                let id = id(repo, "HEAD");
                let kind = git_core::pick::SequenceKind::Revert;
                git_core::pick::apply_without_commit(repo, kind, &[id], None, false)?;
                Ok(())
            },
            git: &[&["revert", "--no-commit", "HEAD"], &["revert", "--quit"]],
        },
        back: Step {
            name: "hard reset to HEAD",
            ours: |repo| hard_reset(repo, "HEAD"),
            git: &[&["reset", "--hard"]],
        },
    },
    Operation {
        there: Step {
            name: "hard reset",
            ours: |repo| hard_reset(repo, "without"),
            git: &[&["reset", "--hard", "without"]],
        },
        back: RESET_BACK,
    },
    Operation {
        there: Step {
            name: "stash and switch",
            ours: |repo| {
                write_file(repo.workdir().unwrap(), "b", "mine\n");
                git_core::branch::stash_and_switch(repo, "without", true)?;
                Ok(())
            },
            git: &[
                &["config", "alias.edit", "!echo mine > b"],
                &["edit"],
                &["config", "--unset", "alias.edit"],
                &["switch", "without"],
            ],
        },
        back: Step {
            name: "stash and switch back",
            ours: |repo| {
                git_core::branch::stash_and_switch(repo, "main", true)?;
                Ok(())
            },
            git: &[&["switch", "main"]],
        },
    },
    Operation {
        there: Step {
            name: "rebase onto a branch without it",
            // Its commit puts it back.
            ours: |repo| {
                let plan = git_core::rebase::commits_since(repo, "aside")?
                    .into_iter()
                    .map(|commit| git_core::rebase::RebasePlanEntry {
                        commit_id: commit.id,
                        action: git_core::rebase::RebaseAction::Pick,
                        combined_message: None,
                    })
                    .collect();
                git_core::rebase::start_rebase(repo, "aside", plan)?;
                Ok(())
            },
            git: &[&["rebase", "aside"]],
        },
        back: RESET_BACK,
    },
    Operation {
        there: Step {
            name: "bisect",
            ours: |repo| {
                git_core::branch::checkout_commit(repo, &id(repo, "aside~1"))?;
                git_core::branch::switch_branch(repo, "main")?;
                let (bad, good) = (id(repo, "without"), id(repo, "aside~1"));
                // The only commit between them is `main`'s; its skip tests `good`'s child.
                git_core::bisect::start(repo, &bad, Some(&good))?;
                Ok(git_core::bisect::reset(repo)?)
            },
            git: &[
                &["checkout", "--detach", "aside~1"],
                &["switch", "main"],
                &["bisect", "start", "without", "aside~1"],
                &["bisect", "reset"],
            ],
        },
        back: Step {
            name: "switch away again",
            ours: |repo| Ok(git_core::branch::switch_branch(repo, "aside")?),
            git: &[&["switch", "aside"]],
        },
    },
];

/// Runs `step` in `ours` and with git in `theirs`; says how they differ.
fn compare(step: &Step, ours: &Path, theirs: &Path) -> Result<(), String> {
    let result = (step.ours)(&mut Repository::open(ours).unwrap());
    for args in step.git {
        let (stops, args) = match args {
            ["!", args @ ..] => (true, args),
            args => (false, *args),
        };
        let output = test_support::git(theirs, args);
        assert!(output.status.success() != stops, "git {args:?}: {output:?}");
    }
    let (ours, theirs) = (ends(ours), ends(theirs));
    match (result, ours == theirs) {
        (Ok(()), true) => Ok(()),
        (result, _) => Err(format!(
            "{}: {}{}",
            step.name,
            result
                .err()
                .map_or("done".into(), |error| error.to_string()),
            difference(&ours, &theirs)
        )),
    }
}

/// Every operation, from every state of the submodule, there and back.
#[test]
fn a_submodule_that_goes_away_keeps_its_folder_as_with_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut wrong = Vec::new();
    let mut ran = 0;
    std::thread::scope(|scope| {
        let cases: Vec<_> = [Inside, Modules]
            .into_iter()
            .map(|place| {
                scope.spawn(move || {
                    let mut wrong = Vec::new();
                    let mut ran = 0;
                    let (template, _repo) = fixture(place);
                    for (change, make) in CHANGES {
                        for operation in &OPERATIONS {
                            let (ours, _) = twin(template.path());
                            make(&ours.path().join("s/sub"));
                            let (theirs, _) = twin(ours.path());
                            ran += 1;
                            if let Err(how) = compare(&operation.there, ours.path(), theirs.path())
                                .and_then(|()| compare(&operation.back, ours.path(), theirs.path()))
                            {
                                wrong.push(format!("{place:?}, {change}, {how}"));
                            }
                        }
                    }
                    (wrong, ran)
                })
            })
            .collect();
        for case in cases {
            let (its_wrong, its_ran) = case.join().unwrap();
            wrong.extend(its_wrong);
            ran += its_ran;
        }
    });
    assert_eq!(ran, 2 * CHANGES.len() * OPERATIONS.len());
    assert!(
        wrong.is_empty(),
        "{} of {ran} end wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Steps from a state `prepare` makes.
struct Scenario {
    name: &'static str,
    prepare: fn(&Path),
    steps: &'static [Step],
}

/// `clash` is `without` with another change to `b`, `main` one more commit that changes it too.
fn clashing(dir: &Path) {
    write_file(dir, "b", "ours\n");
    commit(dir, "ours");
    git_ok(dir, &["switch", "-q", "without"]);
    write_file(dir, "b", "theirs\n");
    git_ok(dir, &["commit", "-q", "-a", "-m", "theirs"]);
    git_ok(dir, &["branch", "clash"]);
    git_ok(dir, &["switch", "-q", "main"]);
}

/// `main` records the submodule's second commit.
fn record_second(dir: &Path) {
    write_file(&dir.join("s/sub"), "f", "2\n");
    commit(&dir.join("s/sub"), "two");
    git_ok(dir, &["commit", "-q", "-a", "-m", "second"]);
}

/// `other` records another commit of the submodule's than `main` does.
fn both_moved(dir: &Path) {
    let sub = dir.join("s/sub");
    git_ok(dir, &["switch", "-q", "-c", "other"]);
    git_ok(&sub, &["switch", "-q", "-c", "work"]);
    write_file(&sub, "f", "3\n");
    commit(&sub, "three");
    git_ok(dir, &["commit", "-q", "-a", "-m", "third"]);
    git_ok(dir, &["switch", "-q", "main"]);
    git_ok(&sub, &["switch", "-q", "main"]);
    record_second(dir);
}

fn unborn(dir: &Path) {
    git_ok(dir, &["symbolic-ref", "HEAD", "refs/heads/unborn"]);
    git_ok(dir, &["rm", "-q", "-r", "-f", "--cached", "."]);
    for file in ["a", "b", ".gitmodules"] {
        std::fs::remove_file(dir.join(file)).unwrap();
    }
}

fn no_submodule_yet(dir: &Path) {
    git_ok(dir, &["switch", "-q", "aside"]);
    git_ok(dir, &["add", "s/sub"]);
}

fn only_unstaged(dir: &Path) {
    git_ok(dir, &["rm", "-q", "--cached", "s/sub"]);
}

/// The submodule's removal in a stash, whose folder stayed.
fn stash_the_removal(dir: &Path) {
    git_ok(dir, &["rm", "-q", "--cached", "s/sub", ".gitmodules"]);
    std::fs::remove_file(dir.join(".gitmodules")).unwrap();
    let tree = git(dir, &["write-tree"]);
    let head = git(dir, &["rev-parse", "HEAD"]);
    let index = git(dir, &["commit-tree", "-p", &head, "-m", "index", &tree]);
    let args = [
        "commit-tree",
        "-p",
        &head,
        "-p",
        &index,
        "-m",
        "stash",
        &tree,
    ];
    let stash = git(dir, &args);
    git_ok(dir, &["stash", "store", "-m", "stash", &stash]);
    git_ok(dir, &["reset", "-q", "--hard"]);
}

/// A sparse checkout without the folder `s`.
fn leave_out(dir: &Path) {
    git_ok(dir, &["sparse-checkout", "set", "--cone", "x"]);
}

fn picks(repo: &Repository, onto: &str) -> Vec<git_core::rebase::RebasePlanEntry> {
    git_core::rebase::commits_since(repo, onto)
        .unwrap()
        .into_iter()
        .map(|commit| git_core::rebase::RebasePlanEntry {
            commit_id: commit.id,
            action: git_core::rebase::RebaseAction::Pick,
            combined_message: None,
        })
        .collect()
}

fn rebase_and_abort(repo: &mut Repository) -> Result<(), Error> {
    let plan = picks(repo, "aside");
    let (state, _) = git_core::rebase::start_rebase(repo, "aside", plan)?;
    git_core::rebase::abort_rebase(repo, &state)?;
    Ok(())
}

const REBASE_AND_ABORT: Step = Step {
    name: "rebase and abort",
    ours: rebase_and_abort,
    git: &[&["!", "rebase", "aside"], &["rebase", "--abort"]],
};

const MERGE_CLASH: Step = Step {
    name: "merge",
    ours: |repo| merge(repo, "clash", MergeOptions::default()),
    git: &[&["!", "merge", "clash"]],
};

const UPDATE: Step = Step {
    name: "update",
    ours: |repo| Ok(git_core::submodule::update_submodule(repo, "s/sub", false)?),
    git: &[&["submodule", "update", "s/sub"]],
};

const PICK_WITHOUT: Step = Step {
    name: "cherry-pick",
    ours: |repo| {
        let id = id(repo, "without");
        git_core::pick::cherry_pick(repo, &id, None, hooks())?;
        Ok(())
    },
    git: &[&["!", "cherry-pick", "without"]],
};

const ABORT_PICK: Step = Step {
    name: "abort",
    ours: |repo| Ok(git_core::merge::abort_merge(repo)?),
    git: &[&["cherry-pick", "--abort"]],
};

const SCENARIOS: [Scenario; 29] = [
    Scenario {
        name: "a submodule moved here, deleted by a cherry-pick",
        prepare: record_second,
        steps: &[PICK_WITHOUT, ABORT_PICK],
    },
    Scenario {
        name: "a submodule moved here, with a change, deleted by a cherry-pick",
        prepare: |dir| {
            record_second(dir);
            write_file(dir, "s/sub/f", "mine\n");
        },
        steps: &[PICK_WITHOUT, ABORT_PICK],
    },
    Scenario {
        name: "a merge stopped at a conflict",
        prepare: clashing,
        steps: &[MERGE_CLASH, ABORT_MERGE],
    },
    Scenario {
        name: "a merge stopped at a conflict, the submodule with a change",
        prepare: |dir| {
            clashing(dir);
            write_file(dir, "s/sub/f", "mine\n");
        },
        steps: &[MERGE_CLASH, ABORT_MERGE],
    },
    Scenario {
        name: "a cherry-pick stopped at a conflict",
        prepare: |dir| {
            clashing(dir);
            // One commit that takes the submodule away and conflicts.
            git_ok(dir, &["switch", "-q", "clash"]);
            git_ok(dir, &["reset", "-q", "--soft", "main~1"]);
            git_ok(dir, &["commit", "-q", "-m", "clash"]);
            git_ok(dir, &["switch", "-q", "main"]);
        },
        steps: &[
            Step {
                name: "cherry-pick",
                ours: |repo| {
                    let id = id(repo, "clash");
                    git_core::pick::cherry_pick(repo, &id, None, hooks())?;
                    Ok(())
                },
                git: &[&["!", "cherry-pick", "clash"]],
            },
            Step {
                name: "abort",
                ours: |repo| Ok(git_core::merge::abort_merge(repo)?),
                git: &[&["cherry-pick", "--abort"]],
            },
        ],
    },
    Scenario {
        name: "a sequence that took the submodule away, aborted",
        prepare: clashing,
        steps: &[Step {
            name: "cherry-pick two and abort",
            ours: |repo| {
                let ids = [id(repo, "without~1"), id(repo, "clash")];
                let run = git_core::pick::cherry_pick_many(repo, &ids, hooks());
                let state = run.state.ok_or("didn't stop at the conflict")?;
                git_core::pick::abort_sequence(repo, &state)?;
                Ok(())
            },
            git: &[
                &["!", "cherry-pick", "without~1", "clash"],
                &["cherry-pick", "--abort"],
            ],
        }],
    },
    Scenario {
        name: "a sequence that brought the submodule in, aborted",
        prepare: |dir| {
            clashing(dir);
            git_ok(dir, &["switch", "-q", "aside"]);
        },
        steps: &[Step {
            name: "cherry-pick two and abort",
            ours: |repo| {
                let ids = [id(repo, "main~1"), id(repo, "main")];
                let run = git_core::pick::cherry_pick_many(repo, &ids, hooks());
                let state = run.state.ok_or("didn't stop at the conflict")?;
                git_core::pick::abort_sequence(repo, &state)?;
                Ok(())
            },
            git: &[
                &["!", "cherry-pick", "main~1", "main"],
                &["cherry-pick", "--abort"],
            ],
        }],
    },
    Scenario {
        name: "a merge that brings the submodule in, aborted",
        prepare: |dir| git_ok(dir, &["switch", "-q", "aside"]),
        steps: &[
            Step {
                name: "merge",
                ours: |repo| merge(repo, "main", no_ff()),
                git: &[&["merge", "--no-ff", "--no-commit", "main"]],
            },
            ABORT_MERGE,
        ],
    },
    Scenario {
        name: "a rebase that puts the submodule back and stops, aborted",
        prepare: |dir| {
            write_file(dir, "b", "ours\n");
            commit(dir, "ours");
        },
        steps: &[REBASE_AND_ABORT],
    },
    Scenario {
        name: "a rebase that takes the submodule away and stops, aborted",
        prepare: |dir| {
            // Conflicts before the submodule comes back.
            git_ok(dir, &["switch", "-q", "-c", "late", "aside~1"]);
            write_file(dir, "b", "ours\n");
            git_ok(dir, &["commit", "-q", "-a", "-m", "ours"]);
            git_ok(dir, &["cherry-pick", "main"]);
        },
        steps: &[REBASE_AND_ABORT],
    },
    Scenario {
        name: "a rebase that stops, aborted, the submodule moved",
        prepare: |dir| {
            write_file(dir, "b", "ours\n");
            commit(dir, "ours");
            write_file(&dir.join("s/sub"), "f", "2\n");
            commit(&dir.join("s/sub"), "two");
        },
        steps: &[REBASE_AND_ABORT],
    },
    Scenario {
        name: "a submodule moved here and deleted there",
        prepare: record_second,
        steps: &[
            Step {
                name: "merge",
                ours: |repo| merge(repo, "without", MergeOptions::default()),
                git: &[&["!", "merge", "without"]],
            },
            ABORT_MERGE,
        ],
    },
    Scenario {
        name: "a submodule deleted here and moved there",
        prepare: |dir| {
            record_second(dir);
            git_ok(dir, &["switch", "-q", "without"]);
        },
        steps: &[
            Step {
                name: "merge",
                ours: |repo| merge(repo, "main", MergeOptions::default()),
                git: &[&["!", "merge", "main"]],
            },
            ABORT_MERGE,
        ],
    },
    Scenario {
        name: "a submodule moved to different commits",
        prepare: both_moved,
        steps: &[
            Step {
                name: "merge",
                ours: |repo| merge(repo, "other", MergeOptions::default()),
                git: &[&["!", "merge", "other"]],
            },
            ABORT_MERGE,
        ],
    },
    Scenario {
        name: "a branch without commits, the submodule's folder there",
        prepare: unborn,
        steps: &[Step {
            name: "merge",
            ours: |repo| merge(repo, "main", MergeOptions::default()),
            git: &[&["merge", "main"]],
        }],
    },
    Scenario {
        name: "a branch without commits, the submodule staged",
        prepare: |dir| {
            unborn(dir);
            git_ok(dir, &["add", "s/sub"]);
        },
        steps: &[Step {
            name: "merge",
            ours: |repo| merge(repo, "aside", MergeOptions::default()),
            git: &[&["merge", "aside"]],
        }],
    },
    Scenario {
        name: "a new submodule, staged",
        prepare: no_submodule_yet,
        steps: &[Step {
            name: "hard reset",
            ours: |repo| hard_reset(repo, "HEAD"),
            git: &[&["reset", "--hard"]],
        }],
    },
    Scenario {
        name: "a new submodule, staged, that the target has",
        prepare: no_submodule_yet,
        steps: &[Step {
            name: "hard reset",
            ours: |repo| hard_reset(repo, "main"),
            git: &[&["reset", "--hard", "main"]],
        }],
    },
    Scenario {
        name: "the submodule's removal staged",
        prepare: only_unstaged,
        steps: &[Step {
            name: "switch",
            ours: |repo| Ok(git_core::branch::switch_branch(repo, "without")?),
            git: &[&["switch", "without"]],
        }],
    },
    Scenario {
        name: "the submodule's removal staged",
        prepare: only_unstaged,
        steps: &[Step {
            name: "hard reset to HEAD",
            ours: |repo| hard_reset(repo, "HEAD"),
            git: &[&["reset", "--hard"]],
        }],
    },
    Scenario {
        name: "the submodule's removal staged",
        prepare: only_unstaged,
        steps: &[Step {
            name: "hard reset to a commit without it",
            ours: |repo| hard_reset(repo, "without"),
            git: &[&["reset", "--hard", "without"]],
        }],
    },
    Scenario {
        name: "the submodule's removal stashed",
        prepare: stash_the_removal,
        steps: &[Step {
            name: "stash apply",
            ours: |repo| {
                git_core::stash::apply_stash(repo, 0, None, true)?;
                Ok(())
            },
            git: &[&["stash", "apply", "--index"]],
        }],
    },
    Scenario {
        name: "the submodule's removal stashed, applied without the index",
        prepare: stash_the_removal,
        steps: &[Step {
            name: "stash apply",
            ours: |repo| {
                git_core::stash::apply_stash(repo, 0, None, false)?;
                Ok(())
            },
            git: &[&["stash", "apply"]],
        }],
    },
    Scenario {
        name: "the submodule outside a sparse checkout",
        prepare: leave_out,
        steps: &[
            Step {
                name: "switch",
                ours: |repo| Ok(git_core::branch::switch_branch(repo, "without")?),
                git: &[&["switch", "without"]],
            },
            SWITCH_BACK,
            Step {
                name: "hard reset",
                ours: |repo| hard_reset(repo, "HEAD"),
                git: &[&["reset", "--hard"]],
            },
        ],
    },
    Scenario {
        name: "the submodule outside a sparse checkout, not there",
        prepare: |dir| {
            std::fs::remove_dir_all(dir.join("s/sub")).unwrap();
            leave_out(dir);
        },
        steps: &[
            Step {
                name: "hard reset",
                ours: |repo| hard_reset(repo, "HEAD"),
                git: &[&["reset", "--hard"]],
            },
            Step {
                name: "switch",
                ours: |repo| Ok(git_core::branch::switch_branch(repo, "without")?),
                git: &[&["switch", "without"]],
            },
            SWITCH_BACK,
        ],
    },
    Scenario {
        name: "an aborted merge beside a deleted submodule",
        prepare: |dir| {
            clashing(dir);
            // `clash` with the submodule, so the merge doesn't touch it.
            git_ok(dir, &["switch", "-q", "-c", "beside", "main~1"]);
            write_file(dir, "b", "theirs\n");
            git_ok(dir, &["commit", "-q", "-a", "-m", "theirs"]);
            git_ok(dir, &["branch", "-f", "clash"]);
            git_ok(dir, &["switch", "-q", "main"]);
            std::fs::remove_dir_all(dir.join("s/sub")).unwrap();
        },
        steps: &[MERGE_CLASH, ABORT_MERGE],
    },
    Scenario {
        name: "an update of the submodule that takes its own submodule away",
        prepare: |dir| {
            let sub = dir.join("s/sub");
            let first = git(&sub, &["rev-parse", "HEAD"]);
            git_ok(&sub, &["rm", "-q", "--cached", "nested"]);
            write_file(&sub, "f", "changed too\n");
            git_ok(&sub, &["add", "f"]);
            git_ok(&sub, &["commit", "-q", "-m", "without nested"]);
            git_ok(dir, &["commit", "-q", "-a", "-m", "second"]);
            git_ok(&sub, &["checkout", "-q", "--detach", &first]);
        },
        steps: &[UPDATE],
    },
    Scenario {
        name: "an update of the submodule that brings its own submodule back",
        prepare: |dir| {
            let sub = dir.join("s/sub");
            git_ok(&sub, &["rm", "-q", "--cached", "nested"]);
            write_file(&sub, "f", "changed too\n");
            git_ok(&sub, &["add", "f"]);
            git_ok(&sub, &["commit", "-q", "-m", "without nested"]);
        },
        steps: &[UPDATE],
    },
    Scenario {
        name: "other files where the target has the submodule",
        prepare: |dir| {
            git_ok(dir, &["switch", "-q", "aside"]);
            std::fs::remove_dir_all(dir.join("s/sub")).unwrap();
            write_file(dir, "s/sub/mine", "mine\n");
        },
        steps: &[SWITCH_BACK],
    },
];

/// What stops half-way, conflicts on the submodule itself, a branch without commits, staged
/// submodules, and the submodules of submodules.
#[test]
fn a_submodule_ends_as_with_git_in_every_other_case() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut wrong = Vec::new();
    for place in [Inside, Modules] {
        let (template, _repo) = fixture(place);
        for scenario in &SCENARIOS {
            let (ours, _) = twin(template.path());
            (scenario.prepare)(ours.path());
            let (theirs, _) = twin(ours.path());
            for step in scenario.steps {
                if let Err(how) = compare(step, ours.path(), theirs.path()) {
                    wrong.push(format!("{place:?}, {}, {how}", scenario.name));
                    break;
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} end wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// What a checkout that is refused, or that can't finish, must leave as it was.
fn everything(dir: &Path) -> (State, Vec<String>) {
    let mut state = state(&Repository::open(dir).unwrap());
    // Written before a rebase checks anything out, as git does.
    state.refs.remove("ORIG_HEAD");
    (state, inside(dir))
}

type Run = fn(&mut Repository) -> Result<(), Error>;

/// The operations that check out over HEAD, with the target `target`, one commit after it.
const TO_TARGET: [(&str, Run); 7] = [
    ("switch", |repo| {
        Ok(git_core::branch::switch_branch(repo, "target")?)
    }),
    ("fast-forward merge", |repo| {
        merge(repo, "target", MergeOptions::default())
    }),
    ("merge commit", |repo| merge(repo, "target", no_ff())),
    ("squash merge", |repo| {
        let squash = MergeOptions {
            squash: true,
            ..MergeOptions::default()
        };
        merge(repo, "target", squash)
    }),
    ("cherry-pick", |repo| {
        let id = id(repo, "target");
        git_core::pick::cherry_pick(repo, &id, None, hooks())?;
        Ok(())
    }),
    ("cherry-pick without a commit", |repo| {
        let id = id(repo, "target");
        let kind = git_core::pick::SequenceKind::CherryPick;
        git_core::pick::apply_without_commit(repo, kind, &[id], None, false)?;
        Ok(())
    }),
    ("rebase", |repo| {
        let plan = picks(repo, "target");
        git_core::rebase::start_rebase(repo, "target", plan)?;
        Ok(())
    }),
];

/// Something for a rebase to replay, so it checks its target out.
fn add_a_commit(dir: &Path) {
    write_file(dir, "c", "c\n");
    git_ok(dir, &["add", "c"]);
    git_ok(dir, &["commit", "-q", "-m", "c"]);
}

/// The target has a file or a folder at the submodule's path: all refuse, nothing goes.
#[test]
fn a_submodule_replaced_by_a_file_or_folder_loses_nothing() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut wrong = Vec::new();
    let (template, repo) = fixture(Inside);
    for (kind, path) in [
        ("file", "s/sub"),
        ("folder", "s/sub/x"),
        ("file above", "s"),
    ] {
        let main = repo.revparse_single("main").unwrap().id();
        let files = [("a", "new\n"), ("b", "base\n"), (path, "new\n")];
        let files = files.map(|(path, content)| (path, content, 0o100644));
        let target = common::commit_tree(&repo, &files, &[main], "target");
        repo.reference("refs/heads/target", target, true, "test")
            .unwrap();
        for (change, make) in &CHANGES[..7] {
            for (name, run) in TO_TARGET {
                let (ours, _) = twin(template.path());
                if name == "rebase" {
                    add_a_commit(ours.path());
                }
                make(&ours.path().join("s/sub"));
                let before = everything(ours.path());

                let result = run(&mut Repository::open(ours.path()).unwrap());

                if result.is_ok() || everything(ours.path()) != before {
                    wrong.push(format!("{kind}, {change}, {name}: {result:?}"));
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

/// The reverse: a submodule in place of an ordinary folder. HEAD's files go; one git doesn't track
/// refuses, before anything is written.
#[test]
fn a_submodule_takes_the_place_of_a_folder_only_when_nothing_is_lost() {
    if !test_support::require_tool("git") {
        return;
    }
    let (template, repo) = fixture(Modules);
    let path = template.path();
    git_ok(path, &["switch", "-q", "aside"]);
    std::fs::remove_dir_all(path.join("s")).unwrap();
    write_file(path, "s/sub/x", "x\n");
    git_ok(path, &["add", "s"]);
    git_ok(path, &["commit", "-q", "-m", "folder"]);
    // One commit over HEAD, with `main`'s files.
    let args = ["commit-tree", "-p", "HEAD", "-m", "target", "main^{tree}"];
    let target = git(path, &args);
    git_ok(path, &["branch", "target", &target]);
    let tree = repo.revparse_single("main").unwrap().peel_to_tree();
    let recorded = tree.unwrap().get_path(Path::new("s/sub")).unwrap().id();
    let mut wrong = Vec::new();
    for mine in [false, true] {
        for (name, run) in TO_TARGET {
            let (ours, _) = twin(path);
            let dir = ours.path();
            if name == "rebase" {
                add_a_commit(dir);
            }
            if mine {
                write_file(dir, "s/sub/mine", "mine\n");
            }
            let before = everything(dir);

            let result = run(&mut Repository::open(dir).unwrap());

            let after = everything(dir);
            let right = match mine {
                true => result.is_err() && after == before,
                false => {
                    let staged = after
                        .0
                        .index
                        .iter()
                        .filter(|entry| entry.0.starts_with('s'));
                    let staged: Vec<_> = staged.map(|entry| (entry.0.as_str(), entry.1)).collect();
                    result.is_ok()
                        && staged == [("s/sub", recorded)]
                        && !dir.join("s/sub/x").exists()
                }
            };
            if !right {
                wrong.push(format!(
                    "{mine}, {name}: {result:?}, {:?}, {:?}",
                    after.0.status,
                    after.0.files.keys().collect::<Vec<_>>()
                ));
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

/// A submodule that isn't checked out holds nothing: a file or a folder takes its place.
#[test]
fn a_file_or_folder_takes_the_place_of_an_empty_submodule() {
    if !test_support::require_tool("git") {
        return;
    }
    let (template, repo) = fixture(Modules);
    let mut wrong = Vec::new();
    for path in ["s/sub", "s/sub/x", "s"] {
        let main = repo.revparse_single("main").unwrap().id();
        let files = [("a", "new\n"), ("b", "base\n"), (path, "new\n")];
        let files = files.map(|(path, content)| (path, content, 0o100644));
        let target = common::commit_tree(&repo, &files, &[main], "target");
        repo.reference("refs/heads/target", target, true, "test")
            .unwrap();
        for (change, make) in &CHANGES[7..] {
            for (name, run) in TO_TARGET {
                let (ours, _) = twin(template.path());
                let dir = ours.path();
                if name == "rebase" {
                    add_a_commit(dir);
                }
                make(&dir.join("s/sub"));

                let result = run(&mut Repository::open(dir).unwrap());

                let after = everything(dir).0;
                let index: Vec<&str> = after.index.iter().map(|entry| entry.0.as_str()).collect();
                let index: Vec<_> = index.iter().filter(|path| path.starts_with('s')).collect();
                let written =
                    std::fs::read(dir.join(path)).is_ok_and(|content| content == b"new\n");
                if result.is_err() || index != [&path] || !written {
                    wrong.push(format!("{path}, {change}, {name}: {result:?}, {index:?}"));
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

/// A folder in place of a submodule: a clean one whose repository, and its submodules', are in
/// `.git/modules` goes, as nothing is lost; any other one refuses.
#[test]
fn a_folder_takes_the_place_of_a_submodule_only_when_nothing_is_lost() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = fixture(Modules);
    let path = dir.path();
    let sub = path.join("s/sub");
    let main = repo.revparse_single("main").unwrap().id();
    let files = [("a", "new\n"), ("b", "base\n"), ("s/sub/x", "new\n")];
    let target = |parent| {
        let files = files.map(|(path, content)| (path, content, 0o100644));
        let id = common::commit_tree(&repo, &files, &[parent], "target");
        repo.reference("refs/heads/target", id, true, "test")
            .unwrap();
    };
    target(main);
    // The repository of the submodule's own submodule is in its folder.
    let before = everything(path);
    for (name, run) in TO_TARGET {
        if name != "rebase" {
            assert!(run(&mut Repository::open(path).unwrap()).is_err(), "{name}");
            assert_eq!(everything(path), before, "{name}");
        }
    }

    // Not checked out, it holds nothing.
    std::fs::remove_dir_all(sub.join("nested")).unwrap();
    std::fs::create_dir(sub.join("nested")).unwrap();
    for (name, run) in TO_TARGET {
        let (ours, _) = twin(path);
        if name == "rebase" {
            add_a_commit(ours.path());
        }

        run(&mut Repository::open(ours.path()).unwrap()).unwrap();

        let after = everything(ours.path()).0;
        let in_sub = |files: &mut dyn Iterator<Item = &String>| -> Vec<String> {
            files.filter(|f| f.starts_with("s/sub/")).cloned().collect()
        };
        let index: Vec<String> = after.index.iter().map(|entry| entry.0.clone()).collect();
        assert_eq!(in_sub(&mut index.iter()), ["s/sub/x"], "{name}");
        assert_eq!(in_sub(&mut after.files.keys()), ["s/sub/x"], "{name}");
    }

    // At another commit than the recorded one.
    write_file(&sub, "f", "2\n");
    commit(&sub, "two");
    let before = everything(path);
    for (name, run) in TO_TARGET {
        if name != "rebase" {
            assert!(run(&mut Repository::open(path).unwrap()).is_err(), "{name}");
            assert_eq!(everything(path), before, "{name}");
        }
    }
}

/// HEAD or the branch can't be moved after the checkout: the submodule and its index entry are
/// as they were, also a folder that went because it was empty.
#[test]
fn a_submodule_comes_back_when_the_ref_cant_be_moved() {
    if !test_support::require_tool("git") {
        return;
    }
    // The ref can be locked, but its reflog can't be written, a folder being there.
    let blocked = |dir: &Path, name: &str, run: Run, case: &str| {
        let log = dir.join(".git/logs").join(name);
        let _ = std::fs::remove_file(&log);
        write_file(&log, "in-the-way", "");
        let before = everything(dir);

        let error = run(&mut Repository::open(dir).unwrap())
            .expect_err(case)
            .to_string();

        assert!(error.contains("reflog"), "{case}: {error}");
        assert!(!error.contains("failed too"), "{case}: {error}");
        assert_eq!(everything(dir), before, "{case}");
    };
    for place in [Inside, Modules] {
        let (template, _repo) = fixture(place);
        for (change, make) in CHANGES {
            let case = format!("{place:?}, {change}");
            let (ours, _) = twin(template.path());
            let dir = ours.path();
            make(&dir.join("s/sub"));
            let switch: Run = |repo| Ok(git_core::branch::switch_branch(repo, "aside")?);
            blocked(dir, "HEAD", switch, &case);
            let merge: Run = |repo| merge(repo, "without", MergeOptions::default());
            blocked(dir, "refs/heads/main", merge, &case);

            // The way back, over the folder that stayed.
            let (ours, _) = twin(template.path());
            let dir = ours.path();
            make(&dir.join("s/sub"));
            git_ok(dir, &["switch", "-q", "aside"]);
            let switch: Run = |repo| Ok(git_core::branch::switch_branch(repo, "main")?);
            blocked(dir, "HEAD", switch, &case);
        }
    }
}

/// A checkout that stops part-way, at a folder it may not write, leaves the submodule alone.
#[cfg(unix)]
#[test]
fn a_checkout_that_stops_part_way_leaves_the_submodule_as_it_was() {
    use std::os::unix::fs::PermissionsExt;
    if !test_support::require_tool("git") {
        return;
    }
    if unsafe { libc::geteuid() } == 0 {
        assert!(std::env::var_os("CI").is_none(), "running as root on CI");
        eprintln!("SKIP: running as root, who ignores read-only folders");
        return;
    }
    let names = [
        "merge commit",
        "cherry-pick",
        "cherry-pick without a commit",
        "rebase",
    ];
    let operations = TO_TARGET.iter().filter(|(name, _)| names.contains(name));
    for (from, to) in [("main", "without"), ("without", "main")] {
        for (name, run) in operations.clone() {
            let (dir, mut repo) = fixture(Inside);
            let path = dir.path();
            // A folder on both sides, in which the target adds a file.
            for (branch, file) in [(to, "locked/new"), (from, "locked/f")] {
                git_ok(path, &["switch", "-q", branch]);
                write_file(path, "locked/f", "f\n");
                write_file(path, file, "f\n");
                git_ok(path, &["add", "locked"]);
                git_ok(path, &["commit", "-q", "-m", "locked"]);
            }
            // One commit over HEAD, with `to`'s files.
            let head = git(path, &["rev-parse", "HEAD"]);
            let tree = format!("{to}^{{tree}}");
            let target = git(path, &["commit-tree", "-p", &head, "-m", "target", &tree]);
            git_ok(path, &["branch", "target", &target]);
            if *name == "rebase" {
                add_a_commit(path);
            }
            let before = everything(path);
            let locked = path.join("locked");
            let mode = |mode| std::fs::set_permissions(&locked, PermissionsExt::from_mode(mode));
            mode(0o555).unwrap();

            let result = run(&mut repo);

            mode(0o755).unwrap();
            assert!(result.is_err(), "{from} to {to}, {name}");
            let after = everything(path);
            assert_eq!(after.1, before.1, "{from} to {to}, {name}");
            // libgit2's merge isn't rolled back; the submodule stays all the same.
            if *name != "merge commit" {
                assert_eq!(after.0, before.0, "{from} to {to}, {name}");
            }
        }
    }
}

/// Undo and Redo of a merge that takes the submodule away, and of a switch.
#[test]
fn undo_and_redo_leave_the_submodules_folder() {
    use git_core::undo::{capture, restore, SnapshotScope};
    if !test_support::require_tool("git") {
        return;
    }
    let operations: [Run; 2] = [
        |repo| merge(repo, "without", MergeOptions::default()),
        |repo| Ok(git_core::branch::switch_branch(repo, "aside")?),
    ];
    for place in [Inside, Modules] {
        for (change, make) in CHANGES {
            for run in operations {
                let (dir, mut repo) = fixture(place);
                let path = dir.path();
                make(&path.join("s/sub"));
                let name = format!("{place:?}, {change}");
                let before = everything(path);
                let undo = capture(&repo, SnapshotScope::Full).unwrap();
                run(&mut repo).unwrap();
                let after = everything(path);
                let redo = capture(&repo, SnapshotScope::Full).unwrap();

                restore(&repo, &redo, &undo, "undo").unwrap();
                let undone = everything(path);
                assert_eq!(undone.1, before.1, "{name}: undo");
                assert_eq!(undone.0.index, before.0.index, "{name}: undo");
                restore(&repo, &undo, &redo, "redo").unwrap();
                let redone = everything(path);
                assert_eq!(redone.1, after.1, "{name}: redo");
                assert_eq!(redone.0.index, after.0.index, "{name}: redo");
            }
        }
    }
}

/// With `submodule.recurse` git takes the submodule's files away and puts them back; here its
/// folder stays, as without the setting.
#[test]
fn with_submodule_recurse_the_folder_stays_too() {
    if !test_support::require_tool("git") {
        return;
    }
    for place in [Inside, Modules] {
        for (change, make) in &CHANGES[..7] {
            let (dir, repo) = fixture(place);
            let path = dir.path();
            make(&path.join("s/sub"));
            git_ok(path, &["config", "submodule.recurse", "true"]);
            let before = everything(path);

            git_core::branch::switch_branch(&repo, "without").unwrap();

            let away = everything(path);
            assert_eq!(away.1, before.1, "{place:?}, {change}");
            assert_eq!(
                away.0.status,
                [("s/sub/".to_string(), git2::Status::WT_NEW)]
            );
            if ["clean", "ignored file", "untracked file"].contains(change) {
                git_core::branch::switch_branch(&repo, "main").unwrap();
                assert_eq!(everything(path), before, "{place:?}, {change}");
            }
        }
    }
}

/// The app offers to stash what is in a switch's way: not the submodule, which isn't.
#[test]
fn a_changed_submodule_is_not_in_the_way_of_a_switch() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = fixture(Inside);
    write_file(dir.path(), "s/sub/f", "mine\n");
    let conflicts = |branch| git_core::branch::switch_conflicts(&repo, branch).unwrap();
    assert_eq!(conflicts("without"), Vec::<String>::new());
    git_core::branch::switch_branch(&repo, "without").unwrap();
    assert_eq!(conflicts("main"), Vec::<String>::new());
}

/// Nothing is removed through a link that replaced the folder above the submodule.
#[cfg(unix)]
#[test]
fn an_empty_folder_behind_a_link_stays() {
    if !test_support::require_tool("git") {
        return;
    }
    let outside = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(outside.path().join("sub")).unwrap();
    let operations: [Run; 3] = [
        |repo| Ok(git_core::branch::switch_branch(repo, "without")?),
        |repo| merge(repo, "without", no_ff()),
        |repo| hard_reset(repo, "without"),
    ];
    for run in operations {
        let (dir, mut repo) = fixture(Inside);
        common::replace_with_link(dir.path(), "s", outside.path());

        let _ = run(&mut repo);

        assert!(outside.path().join("sub").is_dir());
        assert!(common::is_link(dir.path(), "s"));
    }
}
