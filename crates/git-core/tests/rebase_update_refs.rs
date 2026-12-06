//! `rebase.updateRefs` (#1333): a rebase also moves the local branches that point at its
//! commits (stacked branches) to the rewritten ones, when it finishes; not the rebased branch,
//! not one checked out in another worktree, not one at a commit the rebase leaves out because
//! the new base has it. Each case runs Browsitory's rebase, puts every branch back, runs
//! `git rebase` in the same repository and compares what each branch then holds.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use git_core::rebase::{RebaseAction, RebasePlanEntry, RebaseStepResult};
use tempfile::TempDir;

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn git_with(dir: &Path, env: &[(&str, &str)], args: &[&str]) {
    let mut command = test_support::git_command(dir);
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command.args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

struct Fixture {
    dir: TempDir,
    /// Holds the worktree of `held`.
    _elsewhere: TempDir,
}

impl Fixture {
    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn repo(&self) -> git2::Repository {
        git2::Repository::open(self.path()).unwrap()
    }

    fn commit(&self, name: &str) {
        std::fs::write(self.path().join(name), name).unwrap();
        git_ok(self.path(), &["add", name]);
        git_ok(self.path(), &["commit", "-q", "-m", name]);
    }

    /// Every local branch and the commit it points at.
    fn branches(&self) -> BTreeMap<String, String> {
        git_ok(
            self.path(),
            &[
                "for-each-ref",
                "--format=%(refname:short) %(objectname)",
                "refs/heads",
            ],
        )
        .lines()
        .map(|line| {
            let (name, id) = line.split_once(' ').unwrap();
            (name.to_string(), id.to_string())
        })
        .collect()
    }

    /// What every branch holds, by subject and tree, as it compares across two rebases.
    fn shapes(&self) -> BTreeMap<String, String> {
        self.branches()
            .into_keys()
            .map(|name| {
                let log = git_ok(self.path(), &["log", "--format=%s %T", &name]);
                (name, log)
            })
            .collect()
    }

    fn put_back(&self, branches: &BTreeMap<String, String>) {
        for (name, id) in branches {
            git_ok(
                self.path(),
                &["update-ref", &format!("refs/heads/{name}"), id],
            );
        }
        git_ok(self.path(), &["reset", "-q", "--hard"]);
    }
}

/// `main` (a, m) and `topic` (a, t1, t2, t3, t4) checked out; `stack1` at t2, `stack2` at t3,
/// `attip` at t4, `other` at a, `held` at t1, checked out in another worktree. With
/// `update_refs`, `rebase.updateRefs=true`.
fn fixture(update_refs: bool) -> Fixture {
    let dir = TempDir::new().unwrap();
    let path = &dir.path().to_path_buf();
    git_ok(path, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("maintenance.auto", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git_ok(path, &["config", key, value]);
    }
    if update_refs {
        git_ok(path, &["config", "rebase.updateRefs", "true"]);
    }
    let fixture = Fixture {
        dir,
        _elsewhere: TempDir::new().unwrap(),
    };
    fixture.commit("a");
    git_ok(path, &["branch", "other"]);
    git_ok(path, &["switch", "-q", "-c", "topic"]);
    fixture.commit("t1");
    git_ok(path, &["branch", "held"]);
    fixture.commit("t2");
    git_ok(path, &["branch", "stack1"]);
    fixture.commit("t3");
    git_ok(path, &["branch", "stack2"]);
    fixture.commit("t4");
    git_ok(path, &["branch", "attip"]);
    git_ok(path, &["switch", "-q", "main"]);
    fixture.commit("m");
    git_ok(path, &["switch", "-q", "topic"]);
    let elsewhere = fixture._elsewhere.path().join("held");
    git_ok(
        path,
        &["worktree", "add", "-q", elsewhere.to_str().unwrap(), "held"],
    );
    fixture
}

/// The plan of `topic`'s commits onto `main` in history order, `actions` by subject.
fn plan(repo: &git2::Repository, actions: &[(&str, RebaseAction)]) -> Vec<RebasePlanEntry> {
    git_core::rebase::commits_since(repo, "main")
        .unwrap()
        .into_iter()
        .map(|commit| RebasePlanEntry {
            action: actions
                .iter()
                .find(|(subject, _)| *subject == commit.summary)
                .map(|(_, action)| action.clone())
                .unwrap_or(RebaseAction::Pick),
            commit_id: commit.id,
            combined_message: None,
        })
        .collect()
}

/// Runs `ours` (Browsitory's rebase), records the branches, puts them back, runs `theirs`
/// (`git rebase …`), and asserts both left every branch holding the same.
fn compare(
    fixture: &Fixture,
    ours: impl FnOnce(&git2::Repository),
    theirs: impl FnOnce(&Path),
) -> BTreeMap<String, String> {
    let before = fixture.branches();
    ours(&fixture.repo());
    let ours_shapes = fixture.shapes();
    let ours_branches = fixture.branches();
    fixture.put_back(&before);
    theirs(fixture.path());
    assert_eq!(ours_shapes, fixture.shapes(), "Browsitory vs git rebase");
    ours_branches
}

fn finish(repo: &git2::Repository, plan: Vec<RebasePlanEntry>) {
    let (_, result) = git_core::rebase::start_rebase(repo, "main", plan).unwrap();
    assert_eq!(result, RebaseStepResult::Done);
}

#[test]
fn a_rebase_moves_the_branches_stacked_on_its_commits() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    let before = fixture.branches();
    let after = compare(
        &fixture,
        |repo| finish(repo, plan(repo, &[])),
        |dir| {
            git_ok(dir, &["rebase", "-q", "main"]);
        },
    );
    // The comparison ran git's rebase last; Browsitory's ids are in `after`.
    let ours = |back: usize| {
        let rev = format!("{}~{back}", after["topic"]);
        git_ok(fixture.path(), &["rev-parse", &rev])
            .trim()
            .to_string()
    };
    assert_eq!(after["stack1"], ours(2));
    assert_eq!(after["stack2"], ours(1));
    assert_eq!(after["attip"], after["topic"]);
    assert_eq!(before["held"], after["held"], "checked out elsewhere");
    assert_eq!(before["other"], after["other"], "not in the rebase");
}

#[test]
fn ours_records_rewritten_during_rebase_in_the_branch_reflog() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    let repo = fixture.repo();
    finish(&repo, plan(&repo, &[]));
    let topic = git_ok(fixture.path(), &["rev-parse", "topic~2"]);
    assert_eq!(git_ok(fixture.path(), &["rev-parse", "stack1"]), topic);
    assert_eq!(
        git_ok(
            fixture.path(),
            &["reflog", "show", "-n1", "--format=%gs", "stack1"]
        )
        .trim(),
        "rewritten during rebase"
    );
}

#[test]
fn without_the_setting_no_other_branch_moves() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(false);
    let before = fixture.branches();
    let after = compare(
        &fixture,
        |repo| finish(repo, plan(repo, &[])),
        |dir| {
            git_ok(dir, &["rebase", "-q", "main"]);
        },
    );
    for name in ["stack1", "stack2", "attip", "held", "other"] {
        assert_eq!(before[name], after[name], "{name}");
    }
}

/// A branch at a reworded commit gets that commit alone; one at a commit fixed up into the one
/// before it gets the joined commit, as git's update-ref lines after each todo line give it.
#[test]
fn reworded_and_fixed_up_commits_carry_their_branches() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    let actions = [
        (
            "t2",
            RebaseAction::Reword {
                message: "T2\n".to_string(),
            },
        ),
        ("t3", RebaseAction::Fixup),
    ];
    compare(
        &fixture,
        |repo| finish(repo, plan(repo, &actions)),
        |dir| {
            git_with(
                dir,
                &[
                    (
                        "GIT_SEQUENCE_EDITOR",
                        "sed -i.bak -e '/# t2$/s/^pick/reword/' -e '/# t3$/s/^pick/fixup/'",
                    ),
                    ("GIT_EDITOR", "sed -i.bak -e 1s/.*/T2/"),
                ],
                &["rebase", "-q", "-i", "main"],
            );
        },
    );
}

#[test]
fn a_dropped_commit_s_branch_goes_to_the_commit_before_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    compare(
        &fixture,
        |repo| finish(repo, plan(repo, &[("t2", RebaseAction::Drop)])),
        |dir| {
            git_with(
                dir,
                &[(
                    "GIT_SEQUENCE_EDITOR",
                    "sed -i.bak -e '/# t2$/s/^pick/drop/'",
                )],
                &["rebase", "-q", "-i", "main"],
            );
        },
    );
}

/// The branches move when the rebase finishes, not while it is paused, and not at all when it
/// is aborted.
#[test]
fn a_paused_rebase_moves_the_branches_only_when_it_finishes() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    let before = fixture.branches();
    let edit_t3 = [("t3", RebaseAction::Edit)];

    // Aborted: nothing moves, as after `git rebase --abort`.
    let repo = fixture.repo();
    let (state, result) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &edit_t3)).unwrap();
    assert_eq!(result, RebaseStepResult::PausedForEdit);
    git_core::rebase::abort_rebase(&repo, &state).unwrap();
    assert_eq!(fixture.branches(), before);

    compare(
        &fixture,
        |repo| {
            let (mut state, result) =
                git_core::rebase::start_rebase(repo, "main", plan(repo, &edit_t3)).unwrap();
            assert_eq!(result, RebaseStepResult::PausedForEdit);
            let mut paused = fixture.branches();
            paused.remove("topic");
            let mut unmoved = before.clone();
            unmoved.remove("topic");
            assert_eq!(paused, unmoved, "while paused");
            let result = git_core::rebase::rebase_continue(repo, &mut state).unwrap();
            assert_eq!(result, RebaseStepResult::Done);
        },
        |dir| {
            git_with(
                dir,
                &[(
                    "GIT_SEQUENCE_EDITOR",
                    "sed -i.bak -e '/# t3$/s/^pick/edit/'",
                )],
                &["rebase", "-q", "-i", "main"],
            );
            git_ok(dir, &["rebase", "--continue"]);
        },
    );
}

/// A branch moved while the rebase was paused stays where it was moved, and the others still
/// move (owner decision). git doesn't move it either (`update-ref` with the old value), but
/// then stops the rebase with an error and stays in it.
#[test]
fn a_branch_moved_during_the_pause_stays_where_it_was_moved() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    let before = fixture.branches();
    let repo = fixture.repo();
    let (mut state, _) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[("t3", RebaseAction::Edit)]))
            .unwrap();
    git_ok(
        fixture.path(),
        &["update-ref", "refs/heads/stack1", "other"],
    );
    let result = git_core::rebase::rebase_continue(&repo, &mut state).unwrap();
    assert_eq!(result, RebaseStepResult::Done);
    let after = fixture.branches();
    assert_eq!(after["stack1"], before["other"]);
    assert_ne!(after["stack2"], before["stack2"]);
    let tip = format!("{}~1", after["topic"]);
    assert_eq!(
        after["stack2"],
        git_ok(fixture.path(), &["rev-parse", &tip]).trim()
    );
}

/// With fixups moved next to the commits they fix (as `--autosquash` moves them), a branch
/// keeps its place in the history: one at the fixed-up commit gets it with the fixup, one at
/// the fixup commit stays after the commit that preceded it.
#[test]
fn moved_fixups_leave_the_branches_where_git_s_autosquash_leaves_them() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    // t5 fixes t2 up; its branch is `atfix`.
    std::fs::write(fixture.path().join("t2"), "t2, fixed").unwrap();
    git_ok(fixture.path(), &["commit", "-q", "-am", "fixup! t2"]);
    git_ok(fixture.path(), &["branch", "atfix"]);
    fixture.commit("t5");
    compare(
        &fixture,
        |repo| {
            let mut plan = plan(repo, &[("fixup! t2", RebaseAction::Fixup)]);
            // t1, t2, fixup! t2, t3, t4, t5.
            let fixup = plan.remove(4);
            plan.insert(2, fixup);
            finish(repo, plan);
        },
        |dir| {
            git_with(
                dir,
                &[("GIT_SEQUENCE_EDITOR", "true")],
                &["rebase", "-q", "-i", "--autosquash", "main"],
            );
        },
    );
}

/// A fixup two commits after the one it fixes: moving the fixup up and moving the commit
/// between them down give the same order; as with `--autosquash`, the fixup is what moved, so
/// the branch at the commit between them keeps that commit alone.
#[test]
fn a_fixup_one_commit_away_is_what_moved() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    // After t4: fixup! t3 (branch `atfix`), then t5.
    std::fs::write(fixture.path().join("t3"), "t3, fixed").unwrap();
    git_ok(fixture.path(), &["commit", "-q", "-am", "fixup! t3"]);
    git_ok(fixture.path(), &["branch", "atfix"]);
    fixture.commit("t5");
    compare(
        &fixture,
        |repo| {
            let mut plan = plan(repo, &[("fixup! t3", RebaseAction::Fixup)]);
            // t1, t2, t3, fixup! t3, t4, t5.
            let fixup = plan.remove(4);
            plan.insert(3, fixup);
            finish(repo, plan);
        },
        |dir| {
            git_with(
                dir,
                &[("GIT_SEQUENCE_EDITOR", "true")],
                &["rebase", "-q", "-i", "--autosquash", "main"],
            );
        },
    );
}

/// A commit the new base already has is left out (#1150); git doesn't move its branch.
#[test]
fn a_commit_left_out_keeps_its_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    git_ok(fixture.path(), &["switch", "-q", "main"]);
    git_ok(fixture.path(), &["cherry-pick", "stack1"]);
    git_ok(fixture.path(), &["switch", "-q", "topic"]);
    let before = fixture.branches();
    let after = compare(
        &fixture,
        |repo| finish(repo, plan(repo, &[])),
        |dir| {
            git_ok(dir, &["rebase", "-q", "main"]);
        },
    );
    assert_eq!(before["stack1"], after["stack1"]);
    assert_ne!(before["stack2"], after["stack2"]);
}

/// While Browsitory's rebase is paused, another worktree can't delete or move the branches it
/// will update, as with git's `update-refs` (`branch_checked_out`).
#[test]
fn a_paused_rebase_holds_its_stacked_branches_for_other_worktrees() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    let repo = fixture.repo();
    let (state, _) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[("t3", RebaseAction::Edit)]))
            .unwrap();
    // What repo-service's rebase store keeps for this worktree.
    let file = git_core::rebase_file::file(repo.path());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, git_core::rebase_file::encode(&state).unwrap()).unwrap();

    let elsewhere = fixture._elsewhere.path().join("held");
    let linked = git2::Repository::open(&elsewhere).unwrap();
    let refused = git_core::branch::delete_branch(&linked, "stack1", true)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("'stack1' is being rebased"), "{refused}");
    git_core::branch::delete_branch(&linked, "other", true).unwrap();
}

/// A `rebase.updateRefs` that isn't a boolean stops the rebase before it starts, as git stops.
#[test]
fn a_setting_that_is_not_a_boolean_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(false);
    git_ok(fixture.path(), &["config", "rebase.updateRefs", "maybe"]);
    let before = fixture.branches();
    let repo = fixture.repo();
    assert!(git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[])).is_err());
    assert_eq!(fixture.branches(), before);
    assert!(!repo.head_detached().unwrap());
    let output = test_support::git(fixture.path(), &["rebase", "-q", "main"]);
    assert!(!output.status.success(), "{output:?}");
}

/// The stored rebase keeps the branches to update; a file whose branch isn't a branch, or
/// whose step isn't in the plan, isn't loaded.
#[test]
fn the_stored_rebase_keeps_the_branches_to_update() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(true);
    let repo = fixture.repo();
    let (state, _) =
        git_core::rebase::start_rebase(&repo, "main", plan(&repo, &[("t3", RebaseAction::Edit)]))
            .unwrap();
    let names: Vec<&str> = state.update_refs.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(
        names,
        ["refs/heads/attip", "refs/heads/stack1", "refs/heads/stack2"]
    );
    let bytes = git_core::rebase_file::encode(&state).unwrap();
    assert_eq!(git_core::rebase_file::decode(&bytes, &repo).unwrap(), state);

    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let mut not_a_branch = json.clone();
    not_a_branch["updateRefs"][0]["name"] = "refs/tags/attip".into();
    let mut no_step = json;
    no_step["updateRefs"][0]["step"] = 4.into();
    for bad in [not_a_branch, no_step] {
        let bytes = serde_json::to_vec(&bad).unwrap();
        assert!(
            git_core::rebase_file::decode(&bytes, &repo).is_err(),
            "{bad}"
        );
    }
}
