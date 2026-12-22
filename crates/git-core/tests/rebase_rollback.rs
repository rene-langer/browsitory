//! A started rebase that fails and can't go back to its branch either (#1542): another git
//! process holds a lock, or a file can't be written. HEAD must never stay detached without a
//! rebase to continue or abort, and Continue must never commit what the rollback left behind.
#![cfg(unix)]

mod common;

use std::path::Path;

use common::{commit_all, init_repo, install_hook, write_file};
use git2::{Oid, Repository};
use git_core::hooks::HookOptions;
use git_core::rebase::{
    abort_rebase, commits_since, rebase_continue, rebase_health, start_rebase, RebaseAction,
    RebaseError, RebaseHealth, RebasePlanEntry, RebaseState, RebaseStepResult, RebaseStop,
};

const TOPIC: &str = "refs/heads/topic";

type Started = Result<(RebaseState, RebaseStepResult), RebaseError>;

struct Fixture {
    dir: tempfile::TempDir,
    repo: Repository,
    /// "add m": one commit past the base, not on `topic`.
    onto: Oid,
    /// `topic`'s tip, "add b".
    tip: Oid,
    /// "add a" and "add b".
    ids: Vec<String>,
}

/// `topic` (checked out): "base commit", "add a", "add b"; `main`: "base commit", then "add m",
/// which also changes `d/f.txt`.
fn fixture() -> Fixture {
    let (dir, repo) = init_repo();
    let path = dir.path();
    write_file(path, "base.txt", "v1\n");
    write_file(path, "d/f.txt", "f\n");
    commit_all(&repo, "base commit");
    let base = common::head_id(&repo);
    let branch = |name: &str| {
        repo.branch(name, &repo.find_commit(base).unwrap(), true)
            .unwrap();
        repo.set_head(&format!("refs/heads/{name}")).unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
    };
    branch("side");
    write_file(path, "m.txt", "m\n");
    write_file(path, "d/f.txt", "f from main\n");
    commit_all(&repo, "add m");
    let onto = common::head_id(&repo);
    branch("topic");
    write_file(path, "a.txt", "a\n");
    commit_all(&repo, "add a");
    write_file(path, "b.txt", "b\n");
    commit_all(&repo, "add b");
    let tip = common::head_id(&repo);
    let ids = commits_since(&repo, &base.to_string())
        .unwrap()
        .into_iter()
        .map(|commit| commit.id)
        .collect();
    assert!(!path.join("m.txt").exists());
    Fixture {
        dir,
        repo,
        onto,
        tip,
        ids,
    }
}

fn entry(id: &str, action: RebaseAction) -> RebasePlanEntry {
    RebasePlanEntry {
        commit_id: id.to_string(),
        action,
        combined_message: None,
    }
}

impl Fixture {
    fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Another git process takes HEAD's lock when `hook` runs.
    fn lock_head_at(&self, hook: &str) {
        install_hook(
            &self.repo.path().join("hooks"),
            hook,
            "touch .git/HEAD.lock",
        );
    }

    /// The other process is done.
    fn release(&self) {
        let hooks = self.repo.path().join("hooks");
        if hooks.exists() {
            std::fs::remove_dir_all(hooks).unwrap();
        }
        for lock in ["HEAD.lock", "index.lock", "refs/heads/topic.lock"] {
            let _ = std::fs::remove_file(self.repo.path().join(lock));
        }
    }

    /// Every step's commit fails to be signed; `body` runs first, in the work tree.
    fn fail_signing(&self, body: &str) {
        let program = install_hook(
            &self.repo.path().join("bin"),
            "signer",
            &format!("cd '{}' || exit 1\n{body}\nexit 1", self.path().display()),
        );
        common::user_config(&self.repo)
            .set_str("gpg.program", program.to_str().unwrap())
            .unwrap();
        self.sign(true);
    }

    fn sign(&self, on: bool) {
        let mut config = self.repo.config().unwrap();
        config.set_bool("commit.gpgSign", on).unwrap();
    }

    fn picks(&self) -> Vec<RebasePlanEntry> {
        self.ids
            .iter()
            .map(|id| entry(id, RebaseAction::Pick))
            .collect()
    }

    fn start(&self, plan: Vec<RebasePlanEntry>) -> Started {
        start_rebase(&self.repo, &self.onto.to_string(), plan)
    }

    fn branch_tip(&self) -> Oid {
        self.repo.refname_to_id(TOPIC).unwrap()
    }

    fn summaries(&self) -> Vec<String> {
        commits_since(&self.repo, &self.onto.to_string())
            .unwrap()
            .into_iter()
            .map(|commit| commit.summary)
            .collect()
    }

    fn assert_clean(&self) {
        let status = git_core::status::status(&self.repo).unwrap();
        assert!(status.is_empty(), "{status:?}");
        assert_eq!(self.repo.state(), git2::RepositoryState::Clean);
    }

    /// `topic` holds `summaries` on top of `onto`, checked out, with every file of both sides.
    fn assert_rebased(&self, summaries: &[&str]) {
        assert_eq!(self.repo.head().unwrap().name().unwrap(), TOPIC);
        assert_eq!(self.summaries(), summaries);
        self.assert_clean();
        for (file, content) in [
            ("m.txt", "m\n"),
            ("d/f.txt", "f from main\n"),
            ("a.txt", "a\n"),
            ("b.txt", "b\n"),
        ] {
            assert_eq!(common::read(self.path(), file), content);
        }
        // Each step holds only its own change: nothing of the branch's old tree slipped in.
        let mut commit = self.repo.head().unwrap().peel_to_commit().unwrap();
        while commit.id() != self.onto {
            let parent = commit.parent(0).unwrap();
            let diff = self
                .repo
                .diff_tree_to_tree(
                    Some(&parent.tree().unwrap()),
                    Some(&commit.tree().unwrap()),
                    None,
                )
                .unwrap();
            assert_eq!(diff.deltas().len(), 1, "{:?}", commit.summary());
            commit = parent;
        }
    }

    /// Back on `topic` as before the rebase.
    fn assert_back(&self) {
        assert_eq!(self.repo.head().unwrap().name().unwrap(), TOPIC);
        assert_eq!(self.branch_tip(), self.tip);
        self.assert_clean();
        assert!(!self.path().join("m.txt").exists());
        assert_eq!(common::read(self.path(), "b.txt"), "b\n");
    }
}

fn kept(started: Started) -> (RebaseError, RebaseState) {
    match started {
        Err(RebaseError::StillPaused { error, state }) => (*error, *state),
        other => panic!("expected StillPaused, got {other:?}"),
    }
}

/// The issue's repro: HEAD's lock is held from the moment the rebase detached, so the first
/// step can't commit and the rollback can't reattach HEAD.
fn start_with_head_locked() -> (Fixture, RebaseError, RebaseState) {
    let f = fixture();
    f.lock_head_at("post-checkout");
    let (error, state) = kept(f.start(f.picks()));
    (f, error, state)
}

/// #1542: the rebase is kept, paused before the step that failed, with that point's tree (not
/// the branch's, which the rollback had already checked out) in the index and work tree.
#[test]
fn a_failed_start_that_cant_go_back_to_the_branch_stays_paused() {
    let (f, _, state) = start_with_head_locked();

    assert!(f.repo.head_detached().unwrap());
    assert_eq!(f.repo.head().unwrap().target(), Some(f.onto));
    assert_eq!(state.expected_head, f.onto);
    assert_eq!((state.cursor, state.stop), (0, RebaseStop::Error));
    assert_eq!(
        rebase_health(&f.repo, &state).unwrap(),
        RebaseHealth::Paused
    );
    assert_eq!(f.branch_tip(), f.tip);
    f.assert_clean();
    assert!(!f.path().join("a.txt").exists());
    assert_eq!(common::read(f.path(), "m.txt"), "m\n");
}

/// #1542: the user sees why the step failed and why going back failed.
#[test]
fn the_error_names_the_failed_step_and_the_failed_rollback() {
    let f = fixture();
    f.fail_signing("touch .git/HEAD.lock");

    let (error, _) = kept(f.start(f.picks()));

    let message = error.to_string();
    assert!(message.contains("sign"), "{message}");
    assert!(
        message.contains("Going back to topic failed too"),
        "{message}"
    );
    assert!(message.contains("HEAD.lock"), "{message}");
}

#[test]
fn continue_applies_the_step_again_after_a_failed_rollback() {
    let (f, _, mut state) = start_with_head_locked();
    f.release();

    let result = rebase_continue(&f.repo, &mut state).unwrap();

    assert_eq!(result, RebaseStepResult::Done);
    f.assert_rebased(&["add a", "add b"]);
}

#[test]
fn abort_goes_back_to_the_branch_after_a_failed_rollback() {
    let (f, _, state) = start_with_head_locked();
    assert!(abort_rebase(&f.repo, &state).is_err(), "still locked");
    f.release();

    let abort = abort_rebase(&f.repo, &state).unwrap();

    assert!(abort.restored);
    f.assert_back();
}

/// The lock is taken by the first step's `post-commit`: the landed step stays, the next one is
/// applied by Continue.
#[test]
fn a_step_that_landed_before_the_failed_rollback_is_kept() {
    let f = fixture();
    f.lock_head_at("post-commit");
    let (_, mut state) = kept(f.start(f.picks()));

    assert_eq!(state.cursor, 1);
    assert_eq!(f.summaries(), ["add a"]);
    f.assert_clean();
    f.release();
    let result = rebase_continue(&f.repo, &mut state).unwrap();

    assert_eq!(result, RebaseStepResult::Done);
    f.assert_rebased(&["add a", "add b"]);
}

/// A reword is a pick, then an amend: the lock is taken between the two. Continue still gives
/// the commit its new message, and `post-rewrite` hears of each commit once.
#[test]
fn continue_finishes_a_reword_whose_amend_failed() {
    let f = fixture();
    f.lock_head_at("post-commit");
    let reword = RebaseAction::Reword {
        message: "a, reworded".to_string(),
    };
    let plan = vec![
        entry(&f.ids[0], reword),
        entry(&f.ids[1], RebaseAction::Pick),
    ];
    let (_, mut state) = kept(f.start(plan));
    f.release();

    let result = rebase_continue(&f.repo, &mut state).unwrap();

    assert_eq!(result, RebaseStepResult::Done);
    f.assert_rebased(&["a, reworded", "add b"]);
    let tip = f.repo.head().unwrap().peel_to_commit().unwrap();
    let old = |id: &str| Oid::from_str(id).unwrap();
    assert_eq!(
        state.rewritten,
        [
            (old(&f.ids[0]), tip.parent_id(0).unwrap()),
            (old(&f.ids[1]), tip.id())
        ]
    );
}

/// The same amend failing in a Continue, whose paused step was the one before.
#[test]
fn continue_finishes_a_reword_whose_amend_failed_in_a_continue() {
    let f = fixture();
    let reword = RebaseAction::Reword {
        message: "b, reworded".to_string(),
    };
    let plan = vec![
        entry(&f.ids[0], RebaseAction::Edit),
        entry(&f.ids[1], reword),
    ];
    let (mut state, step) = f.start(plan).unwrap();
    assert_eq!(step, RebaseStepResult::PausedForEdit);
    install_hook(
        &f.repo.path().join("hooks"),
        "post-commit",
        "if [ -f b.txt ]; then touch .git/HEAD.lock; fi",
    );
    assert!(rebase_continue(&f.repo, &mut state).is_err());
    assert_eq!(f.summaries(), ["add a", "add b"]);
    f.release();

    let result = rebase_continue(&f.repo, &mut state).unwrap();

    assert_eq!(result, RebaseStepResult::Done);
    f.assert_rebased(&["add a", "b, reworded"]);
}

/// The rollback's checkout stops part-way (a file it can't write): the files it had put back
/// are taken away again, so Continue goes on from the step's own tree.
#[test]
fn a_rollback_whose_checkout_stops_part_way_leaves_the_step_to_continue() {
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("running as root; skipping");
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    f.fail_signing("chmod 444 d/f.txt && chmod 555 d");

    let started = f.start(f.picks());

    let folder = f.path().join("d");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(folder.join("f.txt"), std::fs::Permissions::from_mode(0o644)).unwrap();
    f.sign(false);
    let (_, mut state) = kept(started);
    f.assert_clean();

    let result = rebase_continue(&f.repo, &mut state).unwrap();

    assert_eq!(result, RebaseStepResult::Done);
    f.assert_rebased(&["add a", "add b"]);
}

/// Neither the rollback nor putting the step's tree back can write the index: what is left
/// isn't the step's, so Continue refuses it instead of committing it, and Abort still works.
#[test]
fn continue_refuses_what_a_failed_rollback_left_staged() {
    let f = fixture();
    f.fail_signing("touch .git/index.lock");
    let (_, mut state) = kept(f.start(f.picks()));
    f.release();
    f.sign(false);
    let before = state.clone();

    let continued = rebase_continue(&f.repo, &mut state);

    assert!(continued.is_err(), "{continued:?}");
    assert_eq!(state, before);
    assert!(f.summaries().is_empty(), "nothing was committed");
    let abort = abort_rebase(&f.repo, &state).unwrap();
    assert!(abort.restored);
    f.assert_back();
}

/// A change made while the rebase waits to apply a step again belongs to no step: Continue
/// refuses, naming it, and keeps it. git refuses an unstaged one too.
#[test]
fn continue_refuses_local_changes_before_it_applies_a_step_again() {
    for staged in [false, true] {
        let (f, _, mut state) = start_with_head_locked();
        f.release();
        write_file(f.path(), "base.txt", "mine\n");
        if staged {
            let mut index = f.repo.index().unwrap();
            index.add_path(Path::new("base.txt")).unwrap();
            index.write().unwrap();
        }

        let error = rebase_continue(&f.repo, &mut state).unwrap_err();

        assert!(error.to_string().contains("base.txt"), "{error}");
        assert_eq!(common::read(f.path(), "base.txt"), "mine\n");
        assert_eq!(f.repo.head().unwrap().target(), Some(f.onto));
        assert_eq!(state.stop, RebaseStop::Error);
    }
}

#[test]
fn git_refuses_to_continue_over_an_unstaged_change_too() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture();
    f.lock_head_at("post-checkout");
    let onto = f.onto.to_string();
    let rebase = test_support::git(f.path(), &["rebase", &onto]);
    assert!(!rebase.status.success());
    assert!(f.repo.path().join("rebase-merge").exists(), "stays paused");
    f.release();
    common::git_ok(f.path(), &["reset", "-q", "--hard"]);
    write_file(f.path(), "base.txt", "mine\n");

    let continued = test_support::git(f.path(), &["rebase", "--continue"]);

    assert!(!continued.status.success());
    assert_eq!(common::read(f.path(), "base.txt"), "mine\n");
}

/// An Abort that can't reattach HEAD leaves the pause usable: Continue applies the paused step
/// again rather than committing the branch's tree as the step.
#[test]
fn continue_after_a_failed_abort_doesnt_commit_the_branchs_tree() {
    let f = fixture();
    let plan = vec![
        entry(&f.ids[0], RebaseAction::Edit),
        entry(&f.ids[1], RebaseAction::Pick),
    ];
    let (mut state, _) = f.start(plan).unwrap();
    std::fs::write(f.repo.path().join("HEAD.lock"), "").unwrap();
    assert!(abort_rebase(&f.repo, &state).is_err());
    f.release();
    assert_eq!(
        rebase_health(&f.repo, &state).unwrap(),
        RebaseHealth::Paused
    );

    let again = rebase_continue(&f.repo, &mut state).unwrap();
    assert_eq!(again, RebaseStepResult::PausedForEdit);
    let result = rebase_continue(&f.repo, &mut state).unwrap();

    assert_eq!(result, RebaseStepResult::Done);
    f.assert_rebased(&["add a", "add b"]);
}

/// The same after every step landed: the retried `finish` leaves no trace of the branch's old
/// tree behind.
#[test]
fn continue_after_a_failed_abort_of_a_failed_finish_leaves_a_clean_tree() {
    let f = fixture();
    install_hook(
        &f.repo.path().join("hooks"),
        "post-commit",
        "if [ -f b.txt ]; then touch .git/HEAD.lock; fi",
    );
    let (_, mut state) = kept(f.start(f.picks()));
    assert_eq!(state.cursor, state.plan.len());
    assert!(abort_rebase(&f.repo, &state).is_err());
    f.release();

    let result = rebase_continue(&f.repo, &mut state).unwrap();

    assert_eq!(result, RebaseStepResult::Done);
    f.assert_rebased(&["add a", "add b"]);
}

/// HEAD's lock is held before the rebase detaches: nothing was started, and `onto`'s files,
/// checked out first, are taken away again.
#[test]
fn a_start_that_cant_detach_head_leaves_the_branch_as_it_was() {
    let f = fixture();
    std::fs::write(f.repo.path().join("HEAD.lock"), "").unwrap();

    let started = f.start(f.picks());

    assert!(matches!(started, Err(RebaseError::Git(_))), "{started:?}");
    f.release();
    f.assert_back();
}

/// `pull.rebase=merges` moves the branch after it checked the new tip out: a branch it can't
/// move keeps its files.
#[test]
fn a_rebase_with_merges_that_cant_move_the_branch_leaves_it_as_it_was() {
    let f = fixture();
    std::fs::write(f.repo.path().join("refs/heads/topic.lock"), "").unwrap();

    let rebased =
        git_core::pull_rebase::rebase_merges(&f.repo, &f.onto.to_string(), HookOptions::default());

    assert!(matches!(rebased, Err(RebaseError::Git(_))), "{rebased:?}");
    f.release();
    f.assert_back();
}

/// The autostash waits for Continue or Abort, as at any pause.
#[test]
fn the_autostash_waits_while_a_failed_rollback_keeps_the_rebase_paused() {
    let f = fixture();
    f.repo
        .config()
        .unwrap()
        .set_bool("rebase.autoStash", true)
        .unwrap();
    write_file(f.path(), "base.txt", "mine\n");
    f.lock_head_at("post-checkout");
    let (_, state) = kept(f.start(f.picks()));
    assert_eq!(common::read(f.path(), "base.txt"), "v1\n");
    f.release();

    assert!(abort_rebase(&f.repo, &state).unwrap().restored);

    assert_eq!(f.repo.head().unwrap().name().unwrap(), TOPIC);
    assert_eq!(common::read(f.path(), "base.txt"), "mine\n");
}

/// `a.txt` changed and staged, to fold into "add a".
fn staged_change(f: &Fixture) {
    write_file(f.path(), "a.txt", "a, folded\n");
    let mut index = f.repo.index().unwrap();
    index.add_path(Path::new("a.txt")).unwrap();
    index.write().unwrap();
}

/// A fold's rebase is kept the same way, and its Abort stages the changes again.
#[test]
fn a_fold_that_cant_go_back_to_the_branch_stays_paused() {
    let f = fixture();
    staged_change(&f);
    f.lock_head_at("post-checkout");

    let folded = git_core::fold::fold_staged_into(&f.repo, &f.ids[0], HookOptions::default());

    let Err(RebaseError::StillPaused { state, .. }) = folded else {
        panic!("expected StillPaused, got {folded:?}");
    };
    f.release();
    assert!(abort_rebase(&f.repo, &state).unwrap().restored);
    assert_eq!(f.repo.head().unwrap().name().unwrap(), TOPIC);
    assert_eq!(f.branch_tip(), f.tip);
    assert_eq!(common::read(f.path(), "a.txt"), "a, folded\n");
    let status = f.repo.status_file(Path::new("a.txt")).unwrap();
    assert_eq!(status, git2::Status::INDEX_MODIFIED);
}

/// A fold rolled back to the branch whose fixup commit can't be taken off (the branch is
/// locked): the changes are safe in that commit, and the error says so.
#[test]
fn a_fold_that_cant_take_its_fixup_commit_off_says_so() {
    let f = fixture();
    staged_change(&f);
    f.fail_signing("");
    f.sign(false);
    install_hook(
        &f.repo.path().join("hooks"),
        "post-checkout",
        "touch .git/refs/heads/topic.lock\ngit config commit.gpgSign true",
    );

    let error =
        git_core::fold::fold_staged_into(&f.repo, &f.ids[0], HookOptions::default()).unwrap_err();

    let message = error.to_string();
    assert!(message.contains("sign"), "{message}");
    assert!(message.contains("topic.lock"), "{message}");
    assert_eq!(f.repo.head().unwrap().name().unwrap(), TOPIC);
    let tip = f.repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(tip.summary().unwrap(), Some("fixup! add a"));
    assert_eq!(tip.parent_id(0).unwrap(), f.tip);
    f.assert_clean();
}

#[test]
fn the_refusal_names_the_first_change_and_counts_the_others() {
    let message = |paths: &[&str]| {
        let paths = paths.iter().map(|path| path.to_string()).collect();
        RebaseError::ChangesInTheWay { paths }.to_string()
    };
    for (paths, which) in [
        (&["a"][..], "a"),
        (&["a", "b"], "a and 1 other file"),
        (&["a", "b", "c"], "a and 2 other files"),
    ] {
        assert_eq!(
            message(paths),
            format!(
                "You have uncommitted changes to {which} that belong to no step of the rebase. \
                 Discard them, then continue, or abort the rebase."
            )
        );
    }
}

/// Each part is a sentence, whether or not its own text ends with a full stop.
#[test]
fn a_failed_rollback_reads_as_sentences() {
    let error = RebaseError::RollbackFailed {
        error: Box::new(RebaseError::BranchMissing {
            branch: "x".to_string(),
        }),
        rollback: Box::new(RebaseError::NotRebasing),
        undoing: "Going back to topic".to_string(),
        left: "The rebase is paused: continue or abort it.".to_string(),
    };
    assert_eq!(
        error.to_string(),
        "x no longer exists. Abort the rebase. Going back to topic failed too: no rebase is \
         currently in progress. The rebase is paused: continue or abort it."
    );
}

/// A branch moved while the merge-keeping rebase ran isn't overwritten, and its files are the
/// ones checked out.
#[test]
fn a_rebase_with_merges_leaves_a_branch_moved_meanwhile_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture();
    install_hook(
        &f.repo.path().join("hooks"),
        "pre-rebase",
        "git commit -q --allow-empty -m mine",
    );

    let rebased =
        git_core::pull_rebase::rebase_merges(&f.repo, &f.onto.to_string(), HookOptions::default());

    assert!(
        matches!(&rebased, Err(RebaseError::BranchMoved { branch }) if branch == "topic"),
        "{rebased:?}"
    );
    let tip = f.repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(tip.summary().unwrap(), Some("mine"));
    assert_eq!(tip.parent_id(0).unwrap(), f.tip);
    f.assert_clean();
    assert!(!f.path().join("m.txt").exists());
}

/// A paused fold whose Abort went back to the branch but couldn't take the `fixup!` commit off,
/// the branch being locked (#1545). The lock is gone again.
fn half_aborted_fold() -> (Fixture, RebaseState) {
    let f = fixture();
    staged_change(&f);
    f.lock_head_at("post-checkout");
    let folded = git_core::fold::fold_staged_into(&f.repo, &f.ids[0], HookOptions::default());
    let Err(RebaseError::StillPaused { state, .. }) = folded else {
        panic!("expected StillPaused, got {folded:?}");
    };
    f.release();
    std::fs::write(f.repo.path().join("refs/heads/topic.lock"), "").unwrap();
    assert!(abort_rebase(&f.repo, &state).is_err());
    f.release();
    assert_eq!(f.repo.head().unwrap().name().unwrap(), TOPIC);
    assert_eq!(f.branch_tip(), state.original_tip, "the fixup commit");
    (f, *state)
}

/// #1545: aborting again takes the `fixup!` commit off and stages the changes again, whatever
/// was edited since; the autostash comes back too.
#[test]
fn a_second_abort_finishes_a_folds_half_done_abort() {
    if !test_support::require_tool("git") {
        return;
    }
    for autostash in [false, true] {
        let (f, state) = half_aborted_fold();
        if autostash {
            write_file(f.path(), "base.txt", "stashed\n");
            let stash = test_support::git(f.path(), &["stash", "create"]);
            let file = f.repo.path().join("browsitory/rebase-autostash");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, stash.stdout).unwrap();
            common::git_ok(f.path(), &["checkout", "-q", "base.txt"]);
        } else {
            write_file(f.path(), "b.txt", "edited since\n");
        }

        let abort = abort_rebase(&f.repo, &state).unwrap();

        assert!(abort.restored);
        assert_eq!(f.repo.head().unwrap().name().unwrap(), TOPIC);
        assert_eq!(f.branch_tip(), f.tip);
        assert_eq!(f.repo.state(), git2::RepositoryState::Clean);
        assert_eq!(common::read(f.path(), "a.txt"), "a, folded\n");
        let (base, b) = match autostash {
            true => ("stashed\n", "b\n"),
            false => ("v1\n", "edited since\n"),
        };
        assert_eq!(common::read(f.path(), "base.txt"), base);
        assert_eq!(common::read(f.path(), "b.txt"), b);
        if !autostash {
            let status = f.repo.status_file(Path::new("a.txt")).unwrap();
            assert_eq!(status, git2::Status::INDEX_MODIFIED);
        }
    }
}

/// #1545: a branch committed on or moved since isn't a half-done Abort's any more, nor is HEAD
/// elsewhere: refs and commits stay as they are.
#[test]
fn a_second_abort_of_a_fold_leaves_a_branch_changed_since_alone() {
    type Change = (&'static str, fn(&Fixture));
    let changes: [Change; 4] = [
        ("a commit on the branch", |f| {
            write_file(f.path(), "mine.txt", "mine\n");
            commit_all(&f.repo, "mine");
        }),
        ("the branch moved", |f| {
            let onto = f.repo.find_object(f.onto, None).unwrap();
            f.repo.reset(&onto, git2::ResetType::Hard, None).unwrap();
        }),
        ("HEAD detached at the branch's tip", |f| {
            f.repo.set_head_detached(f.branch_tip()).unwrap();
        }),
        ("another branch checked out", |f| {
            f.repo.set_head("refs/heads/side").unwrap();
        }),
    ];
    for (name, change) in changes {
        let (f, state) = half_aborted_fold();
        change(&f);
        let head = common::head_id(&f.repo);
        let tip = f.branch_tip();

        let abort = abort_rebase(&f.repo, &state).unwrap();

        assert!(!abort.restored, "{name}");
        assert_eq!(common::head_id(&f.repo), head, "{name}");
        assert_eq!(f.branch_tip(), tip, "{name}");
    }
}

/// #1545: with another operation paused on the branch, Abort leaves the branch to it.
#[test]
fn a_second_abort_of_a_fold_leaves_a_paused_merge_alone() {
    let (f, state) = half_aborted_fold();
    let side = f.repo.refname_to_id("refs/heads/side").unwrap();
    let side = f.repo.find_annotated_commit(side).unwrap();
    f.repo.merge(&[&side], None, None).unwrap();
    let tip = f.branch_tip();

    let abort = abort_rebase(&f.repo, &state).unwrap();

    assert!(!abort.restored);
    assert_eq!(f.branch_tip(), tip);
    assert_eq!(f.repo.state(), git2::RepositoryState::Merge);
}

/// #1545: a rebase that is no fold has no commit to take off; HEAD on the branch is then the
/// user's own doing, as before.
#[test]
fn an_abort_of_a_plain_rebase_leaves_a_branch_checked_out_since_alone() {
    let f = fixture();
    let plan = vec![
        entry(&f.ids[0], RebaseAction::Edit),
        entry(&f.ids[1], RebaseAction::Pick),
    ];
    let (state, _) = f.start(plan).unwrap();
    f.repo.set_head(TOPIC).unwrap();

    let abort = abort_rebase(&f.repo, &state).unwrap();

    assert!(!abort.restored);
    assert_eq!(f.branch_tip(), f.tip);
}

/// Commits on HEAD, unsigned and without running the hooks under test again.
const COMMIT_MINE: &str = "git -c core.hooksPath=/dev/null -c commit.gpgSign=false commit -q \
                           --allow-empty -m mine";

/// Another git process commits on the detached HEAD, then the first step can't be signed
/// (#1546).
fn commit_meanwhile_then_fail(f: &Fixture) {
    f.fail_signing("");
    f.sign(false);
    install_hook(
        &f.repo.path().join("hooks"),
        "post-checkout",
        &format!("{COMMIT_MINE}\ngit config commit.gpgSign true"),
    );
}

/// #1546: the rebase stays paused, as git's does, so the commit stays on HEAD; Continue refuses
/// to build on it, and Abort leaves HEAD and the branch alone.
#[test]
fn a_commit_made_before_a_failed_step_stays_on_head() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture();
    commit_meanwhile_then_fail(&f);

    let (error, mut state) = kept(f.start(f.picks()));

    f.sign(false);
    assert!(error.to_string().contains("sign"), "{error}");
    let mine = f.repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(mine.summary().unwrap(), Some("mine"));
    assert_eq!(mine.parent_id(0).unwrap(), f.onto);
    assert!(f.repo.head_detached().unwrap());
    assert_eq!(state.expected_head, f.onto);
    assert_eq!(
        rebase_health(&f.repo, &state).unwrap(),
        RebaseHealth::Diverged(git_core::rebase::RebaseDivergence::HeadMoved)
    );
    let before = state.clone();
    assert!(matches!(
        rebase_continue(&f.repo, &mut state),
        Err(RebaseError::HeadMoved { .. })
    ));
    assert_eq!(state, before);

    let abort = abort_rebase(&f.repo, &state).unwrap();

    assert!(!abort.restored);
    assert_eq!(common::head_id(&f.repo), mine.id());
    assert_eq!(f.branch_tip(), f.tip);
    assert_eq!(f.repo.state(), git2::RepositoryState::Clean);
}

/// #1546: a later step fails after an earlier one landed on that commit: rolling back would lose
/// it too. HEAD is where the rebase left it, so Continue goes on, keeping it, as git does.
#[test]
fn a_commit_a_step_landed_on_survives_a_later_failure() {
    if !test_support::require_tool("git") {
        return;
    }
    let sign_after_a = "if [ -f a.txt ]; then git config commit.gpgSign true; fi";
    let cases = [
        (COMMIT_MINE, "", ["mine", "add a", "add b"]),
        ("", COMMIT_MINE, ["add a", "mine", "add b"]),
    ];
    for (post_checkout, post_commit, expected) in cases {
        let f = fixture();
        f.fail_signing("");
        f.sign(false);
        let hooks = f.repo.path().join("hooks");
        install_hook(&hooks, "post-checkout", post_checkout);
        let post_commit = format!("{post_commit}\n{sign_after_a}");
        install_hook(&hooks, "post-commit", &post_commit);

        let (_, mut state) = kept(f.start(f.picks()));

        f.sign(false);
        f.release();
        assert_eq!(state.cursor, 1);
        assert_eq!(
            rebase_health(&f.repo, &state).unwrap(),
            RebaseHealth::Paused
        );
        // The failed step's changes are still staged as git's paused pick, so they land as it.
        let result = rebase_continue(&f.repo, &mut state).unwrap();
        assert_eq!(result, RebaseStepResult::Done);
        assert_eq!(f.repo.head().unwrap().name().unwrap(), TOPIC);
        assert_eq!(f.summaries(), expected);
        f.assert_clean();
    }
}

/// The rollback still runs when every commit on the detached HEAD is the rebase's own, a group
/// being squashed included.
#[test]
fn a_later_step_that_fails_rolls_back_the_rebases_own_commits() {
    let reword = RebaseAction::Reword {
        message: "a, reworded".to_string(),
    };
    for actions in [
        [RebaseAction::Pick, RebaseAction::Pick],
        [RebaseAction::Pick, RebaseAction::Fixup],
        [reword, RebaseAction::Pick],
    ] {
        let f = fixture();
        f.fail_signing("");
        f.sign(false);
        install_hook(
            &f.repo.path().join("hooks"),
            "post-commit",
            "printf '[commit]\\n\\tgpgSign = true\\n' >> .git/config",
        );
        let plan = std::iter::zip(&f.ids, actions.clone())
            .map(|(id, action)| entry(id, action))
            .collect();

        let started = f.start(plan);

        assert!(
            matches!(started, Err(RebaseError::Sign(_))),
            "{actions:?}: {started:?}"
        );
        f.assert_back();
    }
}

/// #1546: the autostash waits for Abort, which keeps it in the stash list, HEAD being elsewhere.
#[test]
fn the_autostash_of_a_start_that_leaves_a_commit_on_head_is_kept() {
    if !test_support::require_tool("git") {
        return;
    }
    let mut f = fixture();
    let mut config = f.repo.config().unwrap();
    config.set_bool("rebase.autoStash", true).unwrap();
    write_file(f.path(), "base.txt", "mine\n");
    commit_meanwhile_then_fail(&f);
    let (_, state) = kept(f.start(f.picks()));

    assert!(!abort_rebase(&f.repo, &state).unwrap().restored);

    let stashes = git_core::stash::list_stashes(&mut f.repo).unwrap();
    assert_eq!(stashes.len(), 1);
    assert!(stashes[0].message.contains("autostash"), "{stashes:?}");
}

/// git's rebase never rolls back, so such a commit stays on HEAD there too.
#[test]
fn git_keeps_a_commit_made_before_a_failed_step_too() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture();
    commit_meanwhile_then_fail(&f);
    let signer = f.repo.path().join("bin/signer");
    let signer = format!("gpg.program={}", signer.display());

    let onto = f.onto.to_string();
    // From the start: git reads its settings once.
    let args = ["-c", &signer, "-c", "commit.gpgSign=true", "rebase", &onto];
    let rebase = test_support::git(f.path(), &args);

    assert!(!rebase.status.success());
    let head = f.repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.summary().unwrap(), Some("mine"));
    assert!(f.repo.path().join("rebase-merge").exists(), "stays paused");
}
