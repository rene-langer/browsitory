//! `submodule.recurse=true` (#1403), compared with git 2.56 in a twin clone set up the same way:
//!
//! - Switch, Check out a commit and a hard reset move each active, checked-out submodule whose
//!   recorded commit changed to the new one (detached, whatever `submodule.<name>.update` says),
//!   and its own submodules the same way, as `git switch`, `git checkout` and `git reset --hard`
//!   do. Uninitialized submodules stay as they are.
//! - Before a switch or checkout writes anything, a submodule it would move whose local changes
//!   are in the way (staged, or changed files the move would overwrite) refuses it, as git does.
//!   An untracked file there doesn't.
//! - A pull updates every initialized submodule to its recorded commit afterwards (git's
//!   `git submodule update --recursive --checkout`), up to date or fast-forwarded.
//! - A merge leaves the submodules alone: `git merge` doesn't read `submodule.recurse`.
//! - A pull's rebase (Pull has diverged → Rebase, #1411) updates them once it is done, as
//!   `git pull --rebase` runs `git submodule update --recursive --rebase` (a submodule's branch
//!   moves with it), and refuses before anything changes when local commits record a submodule
//!   change. A rebase that stopped at a conflict moves none when continued, as git's.

mod common;

use std::path::{Path, PathBuf};

use git_core::branch::{checkout_commit, switch_branch};
use git_core::hooks::HookOptions;
use git_core::merge::{start_merge, FastForward, MergeOptions, MergeOutcome};
use git_core::pull_rebase::{rebase_merges, start_pull_rebase};
use git_core::rebase::{rebase_continue, RebaseStepResult};
use git_core::remote::{
    fetch_remote, pull_after_fetch, CredentialProvider, PullOutcome, TransferProgress,
    TransferReporter,
};
use git_core::reset::{reset_to, ResetMode};

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let mut all = vec!["-c", "protocol.file.allow=always"];
    all.extend_from_slice(args);
    let output = test_support::git(dir, &all);
    assert!(
        output.status.success(),
        "git {args:?} in {dir:?}: {output:?}"
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn git_fails(dir: &Path, args: &[&str]) {
    let mut all = vec!["-c", "protocol.file.allow=always"];
    all.extend_from_slice(args);
    let output = test_support::git(dir, &all);
    assert!(
        !output.status.success(),
        "git {args:?} in {dir:?}: {output:?}"
    );
}

fn identity(dir: &Path) {
    git_ok(dir, &["config", "user.name", "Test User"]);
    git_ok(dir, &["config", "user.email", "test@example.com"]);
    git_ok(dir, &["config", "maintenance.auto", "false"]);
}

fn commit(dir: &Path, message: &str) {
    git_ok(dir, &["commit", "-q", "-am", message]);
}

/// `inner` (`i1`, `i2`); `sub` (`s1`: `t` = 1 with `inner` at `i1`; `s2`: `t` = 2 with `inner`
/// at `i2`); `sup` whose `main` records `sub` at `s1` and whose `other` records it at `s2`.
struct Fixture {
    dir: tempfile::TempDir,
    s1: String,
    s2: String,
    i1: String,
    i2: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path();
    let inner = root.join("inner");
    std::fs::create_dir(&inner).unwrap();
    git_ok(&inner, &["init", "-q", "-b", "main"]);
    identity(&inner);
    std::fs::write(inner.join("n"), "1\n").unwrap();
    git_ok(&inner, &["add", "n"]);
    git_ok(&inner, &["commit", "-q", "-m", "i1"]);
    let i1 = git_ok(&inner, &["rev-parse", "HEAD"]);

    let sub = root.join("sub");
    std::fs::create_dir(&sub).unwrap();
    git_ok(&sub, &["init", "-q", "-b", "main"]);
    identity(&sub);
    std::fs::write(sub.join("t"), "1\n").unwrap();
    git_ok(&sub, &["add", "t"]);
    git_ok(
        &sub,
        &["submodule", "add", "-q", inner.to_str().unwrap(), "inner"],
    );
    git_ok(&sub, &["commit", "-q", "-m", "s1"]);
    let s1 = git_ok(&sub, &["rev-parse", "HEAD"]);

    let sup = root.join("sup");
    std::fs::create_dir(&sup).unwrap();
    git_ok(&sup, &["init", "-q", "-b", "main"]);
    identity(&sup);
    git_ok(
        &sup,
        &["submodule", "add", "-q", sub.to_str().unwrap(), "sub"],
    );
    git_ok(
        &sup,
        &["submodule", "update", "-q", "--init", "--recursive"],
    );
    git_ok(&sup, &["commit", "-q", "-m", "add sub"]);

    std::fs::write(inner.join("n"), "2\n").unwrap();
    commit(&inner, "i2");
    let i2 = git_ok(&inner, &["rev-parse", "HEAD"]);
    git_ok(&sub.join("inner"), &["pull", "-q", "origin", "main"]);
    std::fs::write(sub.join("t"), "2\n").unwrap();
    commit(&sub, "s2");
    let s2 = git_ok(&sub, &["rev-parse", "HEAD"]);

    git_ok(&sup, &["checkout", "-q", "-b", "other"]);
    git_ok(&sup.join("sub"), &["fetch", "-q", "origin"]);
    git_ok(&sup.join("sub"), &["checkout", "-q", "--detach", &s2]);
    git_ok(
        &sup.join("sub"),
        &["submodule", "update", "-q", "--init", "--recursive"],
    );
    commit(&sup, "bump sub");
    git_ok(&sup, &["checkout", "-q", "main"]);
    git_ok(&sup, &["submodule", "update", "-q", "--recursive"]);
    Fixture {
        dir,
        s1,
        s2,
        i1,
        i2,
    }
}

impl Fixture {
    fn sup(&self) -> PathBuf {
        self.dir.path().join("sup")
    }

    /// A clone of `sup` on `branch` with its submodules checked out, both branches local and
    /// `submodule.recurse` on.
    fn clone(&self, name: &str, branch: &str) -> PathBuf {
        self.clone_with(name, branch, true)
    }

    /// [`Fixture::clone`], its submodules initialized and checked out only when `submodules`.
    fn clone_with(&self, name: &str, branch: &str, submodules: bool) -> PathBuf {
        let path = self.dir.path().join(name);
        let sup = self.sup();
        let mut args = vec!["clone", "-q", "-b", branch];
        if submodules {
            args.push("--recurse-submodules");
        }
        args.extend([sup.to_str().unwrap(), name]);
        git_ok(self.dir.path(), &args);
        identity(&path);
        for local in ["main", "other"] {
            if local != branch {
                git_ok(&path, &["branch", "-q", local, &format!("origin/{local}")]);
            }
        }
        git_ok(&path, &["config", "submodule.recurse", "true"]);
        path
    }

    /// Two clones, ours and git's, each set up by `prepare`.
    fn twins(&self, branch: &str, prepare: &dyn Fn(&Path)) -> (PathBuf, PathBuf) {
        let ours = self.clone("ours", branch);
        let theirs = self.clone("theirs", branch);
        prepare(&ours);
        prepare(&theirs);
        (ours, theirs)
    }

    fn commit_of(&self, branch: &str) -> String {
        git_ok(&self.sup(), &["rev-parse", branch])
    }
}

/// What the clone looks like: HEAD, the submodule's commit and branch and `t`, `inner`'s commit,
/// and the superproject's status.
fn state(clone: &Path) -> String {
    let head = test_support::git(clone, &["symbolic-ref", "-q", "--short", "HEAD"]);
    let head = match head.status.success() {
        true => String::from_utf8(head.stdout).unwrap().trim().to_string(),
        false => git_ok(clone, &["rev-parse", "HEAD"]),
    };
    let sub = clone.join("sub");
    let sub_state = match sub.join(".git").exists() {
        true => {
            let branch = test_support::git(&sub, &["symbolic-ref", "-q", "--short", "HEAD"]);
            let branch = match branch.status.success() {
                true => String::from_utf8(branch.stdout).unwrap().trim().to_string(),
                false => "detached".to_string(),
            };
            format!(
                "sub {} {branch} t={:?} inner {}",
                git_ok(&sub, &["rev-parse", "HEAD"]),
                std::fs::read_to_string(sub.join("t")).unwrap(),
                git_ok(&sub.join("inner"), &["rev-parse", "HEAD"]),
            )
        }
        false => format!(
            "sub not checked out, {} entries",
            std::fs::read_dir(&sub).map_or(0, |entries| entries.count())
        ),
    };
    format!(
        "HEAD {head}; {sub_state}; status [{}]",
        git_ok(clone, &["status", "--porcelain"])
    )
}

fn open(path: &Path) -> git2::Repository {
    git2::Repository::open(path).unwrap()
}

fn sub_head(clone: &Path) -> String {
    git_ok(&clone.join("sub"), &["rev-parse", "HEAD"])
}

#[test]
fn switch_moves_the_submodules_as_git_switch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("other", &|_| {});
    assert_eq!(sub_head(&ours), fixture.s2);

    switch_branch(&open(&ours), "main").unwrap();
    git_ok(&theirs, &["switch", "-q", "main"]);

    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s1);
    assert_eq!(
        git_ok(&ours.join("sub/inner"), &["rev-parse", "HEAD"]),
        fixture.i1
    );
    assert!(state(&ours).ends_with("status []"), "{}", state(&ours));

    switch_branch(&open(&ours), "other").unwrap();
    git_ok(&theirs, &["switch", "-q", "other"]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s2);
    assert_eq!(
        git_ok(&ours.join("sub/inner"), &["rev-parse", "HEAD"]),
        fixture.i2
    );
}

#[test]
fn without_the_setting_a_switch_leaves_the_submodules_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("other", &|clone| {
        git_ok(clone, &["config", "submodule.recurse", "false"]);
    });
    switch_branch(&open(&ours), "main").unwrap();
    git_ok(&theirs, &["switch", "-q", "main"]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s2);
}

#[test]
fn the_update_mode_and_the_submodule_s_branch_make_no_difference() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("other", &|clone| {
        git_ok(clone, &["config", "submodule.sub.update", "none"]);
        git_ok(&clone.join("sub"), &["switch", "-q", "-c", "work"]);
    });
    switch_branch(&open(&ours), "main").unwrap();
    git_ok(&theirs, &["switch", "-q", "main"]);
    assert_eq!(state(&ours), state(&theirs));
    assert!(state(&ours).contains(" detached "), "{}", state(&ours));
}

#[test]
fn checking_out_a_commit_moves_the_submodules_as_git_checkout_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("other", &|_| {});
    let main = fixture.commit_of("main");
    checkout_commit(&open(&ours), &main).unwrap();
    git_ok(&theirs, &["checkout", "-q", "--detach", &main]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s1);
}

#[test]
fn a_hard_reset_moves_the_submodules_and_a_mixed_one_doesn_t() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let main = fixture.commit_of("main");
    let (ours, theirs) = fixture.twins("other", &|_| {});
    reset_to(&open(&ours), &main, ResetMode::Hard).unwrap();
    git_ok(&theirs, &["reset", "-q", "--hard", &main]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s1);

    let (ours, theirs) = (
        fixture.clone("ours2", "other"),
        fixture.clone("theirs2", "other"),
    );
    reset_to(&open(&ours), &main, ResetMode::Mixed).unwrap();
    git_ok(&theirs, &["reset", "-q", "--mixed", &main]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s2);
}

#[test]
fn local_changes_in_a_submodule_refuse_the_switch_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    // A changed file the move would overwrite, then a staged new file.
    for prepare in [
        &(|clone: &Path| std::fs::write(clone.join("sub/t"), "dirty\n").unwrap()) as &dyn Fn(&Path),
        &|clone: &Path| {
            std::fs::write(clone.join("sub/f"), "f\n").unwrap();
            git_ok(&clone.join("sub"), &["add", "f"]);
        },
    ] {
        let (ours, theirs) = fixture.twins("other", prepare);
        let before = state(&ours);

        let error = switch_branch(&open(&ours), "main").unwrap_err();
        git_fails(&theirs, &["switch", "-q", "main"]);

        let message = error.to_string();
        assert!(
            message.contains("'sub'") && message.contains("submodule.recurse"),
            "{message}"
        );
        assert_eq!(state(&ours), before);
        assert_eq!(state(&ours), state(&theirs));
        std::fs::remove_dir_all(&ours).unwrap();
        std::fs::remove_dir_all(&theirs).unwrap();
    }
}

#[test]
fn an_untracked_file_in_a_submodule_doesn_t_refuse_the_switch() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("other", &|clone| {
        std::fs::write(clone.join("sub/u"), "u\n").unwrap();
    });
    switch_branch(&open(&ours), "main").unwrap();
    git_ok(&theirs, &["switch", "-q", "main"]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s1);
    assert!(ours.join("sub/u").exists());
}

#[test]
fn an_uninitialized_submodule_stays_as_it_is() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let ours = fixture.clone_with("ours", "other", false);
    let theirs = fixture.clone_with("theirs", "other", false);
    switch_branch(&open(&ours), "main").unwrap();
    git_ok(&theirs, &["switch", "-q", "main"]);
    assert_eq!(state(&ours), state(&theirs));
    assert!(
        state(&ours).contains("sub not checked out"),
        "{}",
        state(&ours)
    );
}

#[test]
fn an_initialized_submodule_that_isn_t_checked_out_stays_as_it_is() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let ours = fixture.clone_with("ours", "other", false);
    git_ok(&ours, &["submodule", "init", "-q"]);
    switch_branch(&open(&ours), "main").unwrap();
    // git 2.56.1 refuses this switch instead ("could not reset submodule index") and leaves a
    // `.git` file pointing nowhere in the submodule's folder; Browsitory switches and leaves the
    // submodule as it is, as `git switch` without the setting does.
    assert!(
        state(&ours).starts_with("HEAD main; sub not checked out, 0 entries"),
        "{}",
        state(&ours)
    );
}

#[test]
fn a_merge_leaves_the_submodules_alone_as_git_merge_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("main", &|_| {});
    let outcome = start_merge(
        &open(&ours),
        "other",
        MergeOptions {
            fast_forward: FastForward::Allow,
            squash: false,
            pull: false,
        },
    )
    .unwrap();
    assert_eq!(outcome, MergeOutcome::FastForwarded);
    git_ok(&theirs, &["merge", "-q", "other"]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s1);
}

struct NoCredentials;
impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _: &str,
        _: Option<&str>,
        _: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("no credentials for a local remote"))
    }
}

struct Quiet;
impl TransferReporter for Quiet {
    fn report(&mut self, _: TransferProgress) {}
}

fn pull(clone: &Path) -> Result<PullOutcome, git_core::remote::RemoteError> {
    let repo = open(clone);
    fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    pull_after_fetch(&repo, "origin", "main")
}

#[test]
fn a_pull_updates_the_submodules_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("main", &|_| {});
    git_ok(
        &fixture.sup(),
        &["update-ref", "refs/heads/main", &fixture.commit_of("other")],
    );

    let outcome = pull(&ours).unwrap();
    assert!(
        matches!(outcome, PullOutcome::FastForwarded { .. }),
        "{outcome:?}"
    );
    git_ok(&theirs, &["pull", "-q", "origin", "main"]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s2);
    assert_eq!(
        git_ok(&ours.join("sub/inner"), &["rev-parse", "HEAD"]),
        fixture.i2
    );

    // Up to date: git still puts each submodule back at its recorded commit.
    for clone in [&ours, &theirs] {
        git_ok(
            &clone.join("sub"),
            &["checkout", "-q", "--detach", &fixture.s1],
        );
        git_ok(
            &clone.join("sub/inner"),
            &["checkout", "-q", "--detach", &fixture.i1],
        );
    }
    let outcome = pull(&ours).unwrap();
    assert_eq!(outcome, PullOutcome::UpToDate);
    git_ok(&theirs, &["pull", "-q", "origin", "main"]);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s2);
}

#[test]
fn a_submodule_a_pull_can_t_update_is_reported_after_the_pull() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("main", &|clone| {
        std::fs::write(clone.join("sub/t"), "dirty\n").unwrap();
    });
    git_ok(
        &fixture.sup(),
        &["update-ref", "refs/heads/main", &fixture.commit_of("other")],
    );

    let error = pull(&ours).unwrap_err();
    git_fails(&theirs, &["pull", "-q", "origin", "main"]);

    let message = error.to_string();
    assert!(
        message.contains("sub") && message.contains("submodule.recurse"),
        "{message}"
    );
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(
        git_ok(&ours, &["rev-parse", "HEAD"]),
        fixture.commit_of("other")
    );
    assert_eq!(sub_head(&ours), fixture.s1);
}

/// git's `reset --hard` forces the submodule to the recorded commit and drops its local changes;
/// Browsitory keeps them and says the submodule wasn't updated (the superproject is reset).
#[test]
fn a_hard_reset_keeps_a_submodule_s_local_changes_and_says_so() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let main = fixture.commit_of("main");
    let ours = fixture.clone("ours", "other");
    std::fs::write(ours.join("sub/t"), "dirty\n").unwrap();

    let error = reset_to(&open(&ours), &main, ResetMode::Hard).unwrap_err();

    let message = error.to_string();
    assert!(
        message.contains("sub") && message.contains("submodule.recurse"),
        "{message}"
    );
    assert_eq!(git_ok(&ours, &["rev-parse", "HEAD"]), main);
    assert_eq!(sub_head(&ours), fixture.s2);
    assert_eq!(
        std::fs::read_to_string(ours.join("sub/t")).unwrap(),
        "dirty\n"
    );
}

/// A clone on `main` with a local branch `broken` recording `sub` at a commit no repository
/// has: the switch to it is made, the submodule can't follow.
fn broken_clone(fixture: &Fixture) -> PathBuf {
    let clone = fixture.clone("ours", "main");
    git_ok(&clone, &["switch", "-q", "-c", "broken"]);
    git_ok(
        &clone,
        &[
            "update-index",
            "--cacheinfo",
            "160000,1111111111111111111111111111111111111111,sub",
        ],
    );
    git_ok(&clone, &["commit", "-q", "-m", "record a missing commit"]);
    git_ok(&clone, &["switch", "-q", "--no-recurse-submodules", "main"]);
    clone
}

#[test]
fn a_submodule_a_switch_can_t_move_is_reported_after_the_switch() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let clone = broken_clone(&fixture);

    let error = switch_branch(&open(&clone), "broken").unwrap_err();

    let message = error.to_string();
    assert!(
        message.contains("sub") && message.contains("submodule.recurse"),
        "{message}"
    );
    assert!(
        state(&clone).starts_with("HEAD broken;"),
        "{}",
        state(&clone)
    );
    assert_eq!(sub_head(&clone), fixture.s1);
}

#[test]
fn stash_and_switch_puts_the_changes_back_before_it_reports_such_a_submodule() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let clone = broken_clone(&fixture);
    std::fs::write(clone.join("note"), "note\n").unwrap();

    let error = git_core::branch::stash_and_switch(&mut open(&clone), "broken", true).unwrap_err();

    assert!(error.to_string().contains("submodule.recurse"), "{error}");
    assert!(
        state(&clone).starts_with("HEAD broken;"),
        "{}",
        state(&clone)
    );
    assert_eq!(
        std::fs::read_to_string(clone.join("note")).unwrap(),
        "note\n"
    );
    assert_eq!(git_ok(&clone, &["stash", "list"]), "");
}

/// Toward a commit the submodule doesn't have yet, which files the move changes is unknown: any
/// changed file refuses the switch, an untracked one doesn't.
#[test]
fn toward_a_commit_the_submodule_lacks_any_changed_file_refuses_the_switch() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let clone = broken_clone(&fixture);
    std::fs::write(clone.join("sub/t"), "dirty\n").unwrap();

    let error = switch_branch(&open(&clone), "broken").unwrap_err();

    assert!(
        error.to_string().contains("'sub' has local changes"),
        "{error}"
    );
    assert!(state(&clone).starts_with("HEAD main;"), "{}", state(&clone));

    std::fs::write(clone.join("sub/t"), "1\n").unwrap();
    std::fs::write(clone.join("sub/u"), "u\n").unwrap();
    let error = switch_branch(&open(&clone), "broken").unwrap_err();
    assert!(!error.to_string().contains("has local changes"), "{error}");
    assert!(
        state(&clone).starts_with("HEAD broken;"),
        "{}",
        state(&clone)
    );
}

fn fetch(clone: &Path) {
    fetch_remote(
        &open(clone),
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
}

/// Twin clones of `main` that diverge from the upstream: each commits `name` (`local\n`) on
/// `main`, while `sup`'s `main` moves to `other` (which records `sub` at `s2`), with a commit
/// writing `name` as `up\n` on top when `conflict`. Both clones have fetched.
fn diverged(fixture: &Fixture, name: &str, conflict: bool) -> (PathBuf, PathBuf) {
    let (ours, theirs) = fixture.twins("main", &|clone| {
        std::fs::write(clone.join(name), "local\n").unwrap();
        git_ok(clone, &["add", name]);
        git_ok(clone, &["commit", "-q", "-m", "local"]);
    });
    let sup = fixture.sup();
    let mut upstream = fixture.commit_of("other");
    if conflict {
        git_ok(&sup, &["switch", "-q", "--no-recurse-submodules", "other"]);
        std::fs::write(sup.join(name), "up\n").unwrap();
        git_ok(&sup, &["add", name]);
        git_ok(&sup, &["commit", "-q", "-m", "upstream"]);
        upstream = git_ok(&sup, &["rev-parse", "HEAD"]);
        git_ok(&sup, &["switch", "-q", "--no-recurse-submodules", "main"]);
    }
    git_ok(&sup, &["update-ref", "refs/heads/main", &upstream]);
    fetch(&ours);
    git_ok(&theirs, &["fetch", "-q", "origin"]);
    (ours, theirs)
}

const UPSTREAM: &str = "refs/remotes/origin/main";

fn pull_rebase(clone: &Path) -> Result<RebaseStepResult, git_core::rebase::RebaseError> {
    start_pull_rebase(&open(clone), UPSTREAM, HookOptions::default()).map(|(_, step)| step)
}

/// Twin clones of `main` whose own commit records `sub` at `s2`.
fn with_local_submodule_commit(fixture: &Fixture, prepare: &dyn Fn(&Path)) -> (PathBuf, PathBuf) {
    fixture.twins("main", &|clone| {
        prepare(clone);
        let sub = clone.join("sub");
        git_ok(&sub, &["fetch", "-q", "origin"]);
        git_ok(&sub, &["checkout", "-q", "--detach", &fixture.s2]);
        git_ok(&sub, &["submodule", "update", "-q", "--recursive"]);
        git_ok(clone, &["commit", "-q", "-am", "local bump"]);
    })
}

#[test]
fn a_diverged_pull_s_rebase_moves_the_submodules_as_git_pull_rebase_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = diverged(&fixture, "l", false);

    assert_eq!(pull_rebase(&ours).unwrap(), RebaseStepResult::Done);
    git_ok(&theirs, &["pull", "-q", "--rebase", "origin", "main"]);

    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s2);
    assert_eq!(
        git_ok(&ours.join("sub/inner"), &["rev-parse", "HEAD"]),
        fixture.i2
    );
    assert!(state(&ours).ends_with("status []"), "{}", state(&ours));
}

#[test]
fn a_diverged_pull_with_rebase_merges_moves_the_submodules_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = diverged(&fixture, "l", false);

    let step = rebase_merges(&open(&ours), UPSTREAM, HookOptions::default()).unwrap();
    git_ok(
        &theirs,
        &["pull", "-q", "--rebase=merges", "origin", "main"],
    );

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s2);
}

/// `git pull --rebase` runs `git submodule update --rebase`: a submodule on a branch keeps it,
/// the branch fast-forwarded to the recorded commit.
#[test]
fn a_pull_s_rebase_moves_a_submodule_s_branch_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = diverged(&fixture, "l", false);
    for clone in [&ours, &theirs] {
        git_ok(&clone.join("sub"), &["switch", "-q", "-c", "work"]);
    }

    assert_eq!(pull_rebase(&ours).unwrap(), RebaseStepResult::Done);
    git_ok(&theirs, &["pull", "-q", "--rebase", "origin", "main"]);

    assert_eq!(state(&ours), state(&theirs));
    assert!(state(&ours).contains(" work t="), "{}", state(&ours));
    assert_eq!(sub_head(&ours), fixture.s2);
}

/// The same for a pull that fast-forwards while `pull.rebase` is set.
#[test]
fn a_fast_forward_pull_with_pull_rebase_moves_a_submodule_s_branch_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("main", &|clone| {
        git_ok(clone, &["config", "pull.rebase", "true"]);
        git_ok(&clone.join("sub"), &["switch", "-q", "-c", "work"]);
    });
    git_ok(
        &fixture.sup(),
        &["update-ref", "refs/heads/main", &fixture.commit_of("other")],
    );

    let outcome = pull(&ours).unwrap();
    git_ok(&theirs, &["pull", "-q", "origin", "main"]);

    assert!(
        matches!(outcome, PullOutcome::FastForwarded { .. }),
        "{outcome:?}"
    );
    assert_eq!(state(&ours), state(&theirs));
    assert!(state(&ours).contains(" work t="), "{}", state(&ours));
}

/// A rebase that stops at a conflict is no longer the pull's once continued: git's
/// `rebase --continue` moves no submodule.
#[test]
fn a_pull_s_rebase_continued_after_a_conflict_leaves_the_submodules_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = diverged(&fixture, "f", true);

    let (mut rebase, step) =
        start_pull_rebase(&open(&ours), UPSTREAM, HookOptions::default()).unwrap();
    assert!(
        matches!(step, RebaseStepResult::Conflicted { .. }),
        "{step:?}"
    );
    git_fails(&theirs, &["pull", "-q", "--rebase", "origin", "main"]);
    for clone in [&ours, &theirs] {
        std::fs::write(clone.join("f"), "resolved\n").unwrap();
        git_ok(clone, &["add", "f"]);
    }
    let step = rebase_continue(&open(&ours), &mut rebase).unwrap();
    let output = test_support::git_command(&theirs)
        .args(["rebase", "--continue"])
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    assert_eq!(step, RebaseStepResult::Done);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s1);
}

/// Local commits that record a submodule change refuse `git pull --rebase` (and
/// `--rebase=merges`) with `submodule.recurse`: nothing changes.
#[test]
fn local_submodule_commits_refuse_a_pull_s_rebase_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = with_local_submodule_commit(&fixture, &|_| {});
    git_ok(
        &fixture.sup(),
        &["commit", "-q", "--allow-empty", "-m", "upstream"],
    );
    fetch(&ours);
    git_ok(&theirs, &["fetch", "-q", "origin"]);
    let before = state(&ours);
    let head = git_ok(&ours, &["rev-parse", "HEAD"]);

    let error = pull_rebase(&ours).unwrap_err();
    git_fails(&theirs, &["pull", "-q", "--rebase", "origin", "main"]);
    let merges = rebase_merges(&open(&ours), UPSTREAM, HookOptions::default()).unwrap_err();
    git_fails(
        &theirs,
        &["pull", "-q", "--rebase=merges", "origin", "main"],
    );

    for error in [error.to_string(), merges.to_string()] {
        assert!(
            error.contains("locally recorded submodule modifications")
                && error.contains("Nothing changed"),
            "{error}"
        );
    }
    assert_eq!(state(&ours), before);
    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(git_ok(&ours, &["rev-parse", "HEAD"]), head);
    assert_eq!(open(&ours).state(), git2::RepositoryState::Clean);
}

/// git refuses also when the branch is ahead of the upstream (up to date).
#[test]
fn local_submodule_commits_refuse_an_up_to_date_pull_with_pull_rebase_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = with_local_submodule_commit(&fixture, &|clone| {
        git_ok(clone, &["config", "pull.rebase", "true"]);
    });
    let before = state(&ours);

    let error = pull(&ours).unwrap_err();
    git_fails(&theirs, &["pull", "-q", "origin", "main"]);

    let message = error.to_string();
    assert!(
        message.contains("locally recorded submodule modifications"),
        "{message}"
    );
    assert_eq!(state(&ours), before);
    assert_eq!(state(&ours), state(&theirs));
}

/// Without `submodule.recurse` the pull rebases as before and the submodules stay.
#[test]
fn without_the_setting_a_pull_s_rebase_leaves_the_submodules_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = diverged(&fixture, "l", false);
    for clone in [&ours, &theirs] {
        git_ok(clone, &["config", "submodule.recurse", "false"]);
    }

    assert_eq!(pull_rebase(&ours).unwrap(), RebaseStepResult::Done);
    git_ok(&theirs, &["pull", "-q", "--rebase", "origin", "main"]);

    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s1);
}

/// A submodule branch with a commit of its own: git's `--rebase` rebases it onto the recorded
/// commit; Browsitory, as Update does with `rebase` (#1356), names that submodule as not moved
/// and leaves it as it is. The superproject's rebase is done. Owner decision (#1411).
#[test]
fn a_submodule_branch_with_its_own_commit_is_reported_not_rebased() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, _theirs) = diverged(&fixture, "l", false);
    let sub = ours.join("sub");
    identity(&sub);
    git_ok(&sub, &["switch", "-q", "-c", "work"]);
    std::fs::write(sub.join("w"), "w\n").unwrap();
    git_ok(&sub, &["add", "w"]);
    git_ok(&sub, &["commit", "-q", "-m", "w"]);
    let own = git_ok(&sub, &["rev-parse", "HEAD"]);

    let error = pull_rebase(&ours).unwrap_err();

    let message = error.to_string();
    assert!(
        message.contains("sub") && message.contains("submodule.recurse"),
        "{message}"
    );
    assert_eq!(sub_head(&ours), own);
    assert_eq!(git_ok(&ours, &["log", "-1", "--format=%s"]), "local");
    assert_eq!(
        git_ok(&ours, &["rev-parse", "HEAD~1"]),
        fixture.commit_of("other")
    );
}

/// What repo-service runs once the commit of a pull's clean merge landed: the submodules
/// checked out at their recorded commits, as after `git pull`'s merge commit.
#[test]
fn updating_the_submodules_after_a_pull_s_merge_moves_them_as_git_pull_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = diverged(&fixture, "l", false);
    let options = MergeOptions {
        fast_forward: FastForward::Allow,
        squash: false,
        pull: true,
    };
    assert_eq!(
        start_merge(&open(&ours), UPSTREAM, options).unwrap(),
        MergeOutcome::Merged
    );
    git_ok(&ours, &["commit", "-q", "--no-edit"]);

    git_core::merge::update_submodules_after_pull(&open(&ours)).unwrap();
    git_ok(
        &theirs,
        &["pull", "-q", "--no-rebase", "--no-edit", "origin", "main"],
    );

    assert_eq!(state(&ours), state(&theirs));
    assert_eq!(sub_head(&ours), fixture.s2);
}

/// A branch of its own history (no common commit with the upstream) whose root commit records
/// the submodule: git's range takes in that root commit too and refuses the rebase.
#[test]
fn a_local_root_commit_recording_a_submodule_refuses_a_pull_s_rebase_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let (ours, theirs) = fixture.twins("main", &|clone| {
        git_ok(clone, &["switch", "-q", "--orphan", "lone"]);
        let gitlink = format!("160000,{},sub", fixture.s2);
        git_ok(clone, &["update-index", "--add", "--cacheinfo", &gitlink]);
        git_ok(clone, &["commit", "-q", "-m", "lone root"]);
        git_ok(clone, &["branch", "-q", "-u", "origin/main"]);
    });
    let head = git_ok(&ours, &["rev-parse", "HEAD"]);

    let error = pull_rebase(&ours).unwrap_err();
    git_fails(&theirs, &["pull", "-q", "--rebase", "origin", "main"]);

    assert!(
        error
            .to_string()
            .contains("locally recorded submodule modifications"),
        "{error}"
    );
    assert_eq!(git_ok(&ours, &["rev-parse", "HEAD"]), head);
    assert_eq!(open(&ours).state(), git2::RepositoryState::Clean);
}
