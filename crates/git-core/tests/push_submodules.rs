//! `push.recurseSubmodules` and `submodule.recurse` on Push and Push to… (#1442), compared with
//! git 2.56 in a twin set up the same way. Push is `git push origin`, Push to…
//! `git push origin <local>:<remote>`; each submodule gets the refspec the superproject pushes
//! (for Push, `refs/heads/main:refs/heads/main` from `push.default`), whatever its own HEAD:
//!
//! - `no` (the default) pushes the superproject alone.
//! - `check` refuses when a commit to push records a submodule commit no remote-tracking ref of
//!   that submodule has, unless that submodule has no remote-tracking refs at all; nothing is
//!   pushed.
//! - `on-demand` (also `submodule.recurse=true`, the later of the two settings wins) pushes those
//!   submodules first, after the superproject's `pre-push`; a submodule that can't be pushed stops
//!   the superproject's push.
//! - `only` pushes the submodules and not the superproject.

mod common;

use std::path::{Path, PathBuf};

use git2::Repository;
use git_core::remote::{
    push_branch, push_current_branch, CredentialProvider, RemoteError, TransferProgress,
    TransferReporter,
};
use tempfile::TempDir;

struct Quiet;
impl TransferReporter for Quiet {
    fn report(&mut self, _: TransferProgress) {}
}

struct NoCredentials;
impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _: &str,
        _: Option<&str>,
        _: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("local remotes need no credentials"))
    }
}

fn run_git(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut all = vec!["-c", "protocol.file.allow=always"];
    all.extend_from_slice(args);
    test_support::git(dir, &all)
}

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let output = run_git(dir, args);
    assert!(
        output.status.success(),
        "git {args:?} in {dir:?}: {output:?}"
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn identity(dir: &Path) {
    git_ok(dir, &["config", "user.name", "Test User"]);
    git_ok(dir, &["config", "user.email", "test@example.com"]);
    git_ok(dir, &["config", "maintenance.auto", "false"]);
    git_ok(dir, &["config", "commit.gpgSign", "false"]);
}

/// Bare `sub.git` (`sub one` on `main`) and `super.git` (`add sub`, recording `sub` at `sub one`),
/// and `work`, a clone of `super.git` with `sub` checked out on `main`, where `sub` has the
/// unpushed commit `sub two` and the superproject the unpushed commit `bump sub` recording it.
/// `work`'s `pre-push` hook appends what `sub.git`'s `main` is at that moment to `pre-push.log`.
struct World {
    dir: TempDir,
}

impl World {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        let subsrc = root.join("subsrc");
        std::fs::create_dir(&subsrc).unwrap();
        git_ok(&subsrc, &["init", "-q", "-b", "main"]);
        identity(&subsrc);
        git_ok(&subsrc, &["commit", "-q", "--allow-empty", "-m", "sub one"]);
        git_ok(root, &["clone", "-q", "--bare", "subsrc", "sub.git"]);

        let supsrc = root.join("supsrc");
        std::fs::create_dir(&supsrc).unwrap();
        git_ok(&supsrc, &["init", "-q", "-b", "main"]);
        identity(&supsrc);
        let sub_url = root.join("sub.git");
        git_ok(
            &supsrc,
            &["submodule", "add", "-q", sub_url.to_str().unwrap(), "sub"],
        );
        git_ok(&supsrc, &["commit", "-q", "-m", "add sub"]);
        git_ok(root, &["clone", "-q", "--bare", "supsrc", "super.git"]);

        git_ok(
            root,
            &["clone", "-q", "--recurse-submodules", "super.git", "work"],
        );
        let world = Self { dir };
        let work = world.work();
        identity(&work);
        identity(&work.join("sub"));
        git_ok(&work.join("sub"), &["checkout", "-q", "main"]);
        git_ok(
            &work.join("sub"),
            &["commit", "-q", "--allow-empty", "-m", "sub two"],
        );
        git_ok(&work, &["add", "sub"]);
        git_ok(&work, &["commit", "-q", "-m", "bump sub"]);
        let hooks = work.join(".git").join("hooks");
        git_ok(
            &work,
            &["config", "core.hooksPath", hooks.to_str().unwrap()],
        );
        world.pre_push_hook();
        world
    }

    #[cfg(unix)]
    fn pre_push_hook(&self) {
        let sub_git = self.dir.path().join("sub.git");
        let log = self.dir.path().join("pre-push.log");
        common::install_hook(
            &self.work().join(".git").join("hooks"),
            "pre-push",
            &format!(
                "git --git-dir='{}' log -1 --format=%s main >> '{}'",
                sub_git.display(),
                log.display()
            ),
        );
    }

    #[cfg(not(unix))]
    fn pre_push_hook(&self) {}

    fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    fn repo(&self) -> Repository {
        Repository::open(self.work()).unwrap()
    }

    fn config(&self, args: &[&str]) {
        let mut all = vec!["config"];
        all.extend_from_slice(args);
        git_ok(&self.work(), &all);
    }

    /// Each branch of `<name>.git` with its commit's subject.
    fn remote(&self, name: &str) -> String {
        git_ok(
            &self.dir.path().join(format!("{name}.git")),
            &[
                "for-each-ref",
                "--format=%(refname) %(contents:subject)",
                "refs/heads",
            ],
        )
    }

    /// Both remotes' branches, and what `pre-push` saw.
    fn state(&self) -> String {
        format!(
            "sub.git [{}] super.git [{}] pre-push [{}]",
            self.remote("sub"),
            self.remote("super"),
            std::fs::read_to_string(self.dir.path().join("pre-push.log"))
                .unwrap_or_default()
                .trim()
        )
    }

    fn push(&self) -> Result<(), RemoteError> {
        push_current_branch(
            &self.repo(),
            "origin",
            false,
            &mut NoCredentials,
            &mut Quiet,
            &|| false,
        )
    }

    fn push_to(&self, local: &str, remote: &str) -> Result<(), RemoteError> {
        push_branch(
            &self.repo(),
            "origin",
            local,
            remote,
            false,
            false,
            &mut NoCredentials,
            &mut Quiet,
            &|| false,
        )
    }

    /// `git <args>` in `work`; whether it succeeded.
    fn git(&self, args: &[&str]) -> bool {
        run_git(&self.work(), args).status.success()
    }
}

/// Our world and git's, each set up by `prepare`.
fn twins(prepare: &dyn Fn(&World)) -> (World, World) {
    let ours = World::new();
    let theirs = World::new();
    prepare(&ours);
    prepare(&theirs);
    (ours, theirs)
}

const UNTOUCHED: &str = "sub.git [refs/heads/main sub one] super.git [refs/heads/main add sub]";

#[test]
fn without_the_settings_push_sends_the_superproject_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|_| {});
    ours.push().unwrap();
    assert!(theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    assert!(
        ours.state()
            .starts_with("sub.git [refs/heads/main sub one] super.git [refs/heads/main bump sub]"),
        "{}",
        ours.state()
    );
}

#[test]
fn submodule_recurse_pushes_the_submodule_first_after_pre_push() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| world.config(&["submodule.recurse", "true"]));
    ours.push().unwrap();
    assert!(theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub two] super.git [refs/heads/main bump sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());
    #[cfg(unix)]
    assert!(
        ours.state().ends_with("pre-push [sub one]"),
        "{}",
        ours.state()
    );
}

#[test]
fn on_demand_pushes_the_submodule_first() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| world.config(&["push.recurseSubmodules", "on-demand"]));
    ours.push().unwrap();
    assert!(theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub two] super.git [refs/heads/main bump sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());
}

#[test]
fn check_refuses_a_push_recording_an_unpushed_submodule_commit() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| world.config(&["push.recurseSubmodules", "check"]));
    let error = ours.push().unwrap_err();
    assert!(!theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    assert!(ours.state().starts_with(UNTOUCHED), "{}", ours.state());
    let message = error.to_string();
    assert!(
        message.contains("can not be found on any remote") && message.contains("sub"),
        "{message}"
    );
}

#[test]
fn check_lets_the_push_through_once_the_submodule_commit_is_pushed() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| {
        world.config(&["push.recurseSubmodules", "check"]);
        git_ok(&world.work().join("sub"), &["push", "-q", "origin", "main"]);
    });
    ours.push().unwrap();
    assert!(theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub two] super.git [refs/heads/main bump sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());
}

#[test]
fn check_trusts_a_submodule_without_remote_tracking_refs() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| {
        world.config(&["push.recurseSubmodules", "check"]);
        let sub = world.work().join("sub");
        for reference in ["refs/remotes/origin/main", "refs/remotes/origin/HEAD"] {
            let _ = run_git(&sub, &["update-ref", "-d", reference]);
        }
    });
    ours.push().unwrap();
    assert!(theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub one] super.git [refs/heads/main bump sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());
}

#[test]
fn the_later_of_the_two_settings_decides() {
    if !test_support::require_tool("git") {
        return;
    }
    // `submodule.recurse` after `push.recurseSubmodules=check`: on-demand. (`git config` would
    // put `submodule.recurse` into the `[submodule]` section the clone wrote first.)
    let (ours, theirs) = twins(&|world| {
        std::fs::write(
            world.work().join(".git").join("order.cfg"),
            "[push]\n\trecurseSubmodules = check\n[submodule]\n\trecurse = true\n",
        )
        .unwrap();
        world.config(&["include.path", "order.cfg"]);
    });
    ours.push().unwrap();
    assert!(theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub two] super.git [refs/heads/main bump sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());

    // And the other way round: check.
    let (ours, theirs) = twins(&|world| {
        world.config(&["submodule.recurse", "true"]);
        world.config(&["push.recurseSubmodules", "check"]);
    });
    assert!(ours.push().is_err());
    assert!(!theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    assert!(ours.state().starts_with(UNTOUCHED), "{}", ours.state());
}

#[test]
fn only_pushes_the_submodules_and_not_the_superproject() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| world.config(&["push.recurseSubmodules", "only"]));
    ours.push().unwrap();
    assert!(theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub two] super.git [refs/heads/main add sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());
}

#[test]
fn a_submodule_that_cant_be_pushed_stops_the_superprojects_push() {
    if !test_support::require_tool("git") {
        return;
    }
    // Someone else pushed to `sub.git`'s `main`: the submodule's push isn't a fast-forward.
    let (ours, theirs) = twins(&|world| {
        world.config(&["push.recurseSubmodules", "on-demand"]);
        let other = world.dir.path().join("other");
        git_ok(
            world.dir.path(),
            &["clone", "-q", "sub.git", other.to_str().unwrap()],
        );
        identity(&other);
        git_ok(
            &other,
            &["commit", "-q", "--allow-empty", "-m", "sub elsewhere"],
        );
        git_ok(&other, &["push", "-q", "origin", "main"]);
    });
    let error = ours.push().unwrap_err();
    assert!(!theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub elsewhere] super.git [refs/heads/main add sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());
    let message = error.to_string();
    assert!(
        message.contains("Unable to push submodule 'sub'"),
        "{message}"
    );
}

#[test]
fn a_detached_submodule_pushes_the_branch_the_superproject_pushes() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| {
        world.config(&["push.recurseSubmodules", "on-demand"]);
        git_ok(&world.work().join("sub"), &["checkout", "-q", "--detach"]);
    });
    ours.push().unwrap();
    assert!(theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub two] super.git [refs/heads/main bump sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());
}

#[test]
fn a_submodule_branch_without_the_commit_still_refuses_after_its_push() {
    if !test_support::require_tool("git") {
        return;
    }
    // `sub two` is on `feature`; the submodule's `main`, which the push sends, is `sub one`.
    let (ours, theirs) = twins(&|world| {
        world.config(&["push.recurseSubmodules", "on-demand"]);
        let sub = world.work().join("sub");
        git_ok(&sub, &["checkout", "-q", "-b", "feature"]);
        git_ok(&sub, &["branch", "-q", "-f", "main", "origin/main"]);
    });
    let error = ours.push().unwrap_err();
    assert!(!theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    assert!(ours.state().starts_with(UNTOUCHED), "{}", ours.state());
    let message = error.to_string();
    assert!(
        message.contains("can not be found on any remote") && message.contains("sub"),
        "{message}"
    );
}

#[test]
fn push_refuses_when_a_submodule_lacks_the_branch_before_pushing_anything() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| {
        world.config(&["push.recurseSubmodules", "on-demand"]);
        git_ok(
            &world.work().join("sub"),
            &["branch", "-q", "-m", "main", "work"],
        );
    });
    let error = ours.push().unwrap_err();
    assert!(!theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    assert!(ours.state().starts_with(UNTOUCHED), "{}", ours.state());
    let message = error.to_string();
    assert!(
        message.contains("sub") && message.contains("main"),
        "{message}"
    );
}

#[test]
fn on_demand_refuses_a_submodule_without_the_remote_before_pushing_anything() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| {
        world.config(&["push.recurseSubmodules", "on-demand"]);
        git_ok(
            &world.work().join("sub"),
            &["remote", "rename", "origin", "up"],
        );
    });
    let error = ours.push().unwrap_err();
    assert!(!theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    assert!(ours.state().starts_with(UNTOUCHED), "{}", ours.state());
    let message = error.to_string();
    assert!(
        message.contains("sub") && message.contains("origin"),
        "{message}"
    );
}

#[test]
fn a_bad_setting_refuses_the_push() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| world.config(&["push.recurseSubmodules", "true"]));
    let error = ours.push().unwrap_err();
    assert!(!theirs.git(&["push", "-q", "origin"]));
    assert_eq!(ours.state(), theirs.state());
    assert!(ours.state().starts_with(UNTOUCHED), "{}", ours.state());
    assert!(
        error.to_string().contains("push.recurseSubmodules"),
        "{error}"
    );
}

#[test]
fn push_to_hands_its_refspec_to_the_submodules() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| world.config(&["push.recurseSubmodules", "on-demand"]));
    ours.push_to("main", "other").unwrap();
    assert!(theirs.git(&["push", "-q", "origin", "main:other"]));
    assert_eq!(ours.state(), theirs.state());
    let expected = "sub.git [refs/heads/main sub one\nrefs/heads/other sub two] \
                    super.git [refs/heads/main add sub\nrefs/heads/other bump sub]";
    assert!(ours.state().starts_with(expected), "{}", ours.state());
}

#[test]
fn push_to_refuses_when_a_submodule_lacks_the_local_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let (ours, theirs) = twins(&|world| {
        world.config(&["push.recurseSubmodules", "on-demand"]);
        git_ok(&world.work(), &["branch", "topic"]);
    });
    let error = ours.push_to("topic", "topic").unwrap_err();
    assert!(!theirs.git(&["push", "-q", "origin", "topic:topic"]));
    assert_eq!(ours.state(), theirs.state());
    assert!(ours.state().starts_with(UNTOUCHED), "{}", ours.state());
    let message = error.to_string();
    assert!(message.contains("topic"), "{message}");
}

#[test]
fn a_false_setting_pushes_the_superproject_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    for value in ["false", "no", "off", "0"] {
        let (ours, theirs) = twins(&|world| world.config(&["push.recurseSubmodules", value]));
        ours.push().unwrap();
        assert!(theirs.git(&["push", "-q", "origin"]), "{value}");
        assert_eq!(ours.state(), theirs.state(), "{value}");
        let expected = "sub.git [refs/heads/main sub one] super.git [refs/heads/main bump sub]";
        assert!(
            ours.state().starts_with(expected),
            "{value}: {}",
            ours.state()
        );
    }
}

/// `inner.git` inside `sub.git` inside `super.git`, cloned as `work`, with the unpushed commits
/// `inner two`, `sub two` (recording it) and `bump sub` (recording that); the superproject is
/// `on-demand`, `sub` itself `only`.
fn nested_world() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let make = |name: &str, submodule: Option<&str>| {
        let src = root.join(format!("{name}src"));
        std::fs::create_dir(&src).unwrap();
        git_ok(&src, &["init", "-q", "-b", "main"]);
        identity(&src);
        let first = format!("{name} one");
        match submodule {
            Some(inner) => {
                let url = root.join(format!("{inner}.git"));
                git_ok(
                    &src,
                    &["submodule", "add", "-q", url.to_str().unwrap(), inner],
                );
                git_ok(&src, &["commit", "-q", "-m", &first]);
            }
            None => {
                git_ok(&src, &["commit", "-q", "--allow-empty", "-m", &first]);
            }
        }
        let bare = format!("{name}.git");
        git_ok(
            root,
            &["clone", "-q", "--bare", &format!("{name}src"), &bare],
        );
    };
    make("inner", None);
    make("sub", Some("inner"));
    make("super", Some("sub"));
    git_ok(
        root,
        &["clone", "-q", "--recurse-submodules", "super.git", "work"],
    );
    let work = root.join("work");
    let sub = work.join("sub");
    let inner = sub.join("inner");
    for repo in [&work, &sub, &inner] {
        identity(repo);
    }
    git_ok(&inner, &["checkout", "-q", "main"]);
    git_ok(
        &inner,
        &["commit", "-q", "--allow-empty", "-m", "inner two"],
    );
    git_ok(&sub, &["checkout", "-q", "main"]);
    git_ok(&sub, &["add", "inner"]);
    git_ok(&sub, &["commit", "-q", "-m", "sub two"]);
    git_ok(&work, &["add", "sub"]);
    git_ok(&work, &["commit", "-q", "-m", "bump sub"]);
    git_ok(&work, &["config", "push.recurseSubmodules", "on-demand"]);
    git_ok(&sub, &["config", "push.recurseSubmodules", "only"]);
    dir
}

fn subjects(root: &Path) -> String {
    ["inner", "sub", "super"]
        .map(|name| {
            git_ok(
                &root.join(format!("{name}.git")),
                &["log", "-1", "--format=%s", "main"],
            )
        })
        .join(", ")
}

#[test]
fn a_submodules_own_only_setting_means_on_demand_there() {
    if !test_support::require_tool("git") {
        return;
    }
    let ours = nested_world();
    let theirs = nested_world();
    push_current_branch(
        &Repository::open(ours.path().join("work")).unwrap(),
        "origin",
        false,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    git_ok(&theirs.path().join("work"), &["push", "-q", "origin"]);
    assert_eq!(subjects(ours.path()), subjects(theirs.path()));
    assert_eq!(subjects(ours.path()), "inner two, sub two, bump sub");
}

/// What `refusal` says before a push starts, for each setting.
fn refusal_of(world: &World) -> Option<String> {
    git_core::push_submodules::refusal(
        &world.repo(),
        "origin",
        git_core::push_submodules::SubmodulePush::CurrentBranch,
    )
    .map(|error| error.to_string())
}

#[test]
fn refusal_names_what_the_push_would_refuse_before_it_starts() {
    if !test_support::require_tool("git") {
        return;
    }
    let world = World::new();
    // The submodule has no `origin` and the setting is off: nothing to refuse.
    git_ok(
        &world.work().join("sub"),
        &["remote", "rename", "origin", "up"],
    );
    assert_eq!(refusal_of(&world), None);

    world.config(&["push.recurseSubmodules", "on-demand"]);
    let message = refusal_of(&world).unwrap();
    assert!(message.contains("has no remote 'origin'"), "{message}");

    git_ok(
        &world.work().join("sub"),
        &["remote", "rename", "up", "origin"],
    );
    assert_eq!(refusal_of(&world), None);

    world.config(&["push.recurseSubmodules", "check"]);
    let message = refusal_of(&world).unwrap();
    assert!(
        message.contains("can not be found on any remote") && message.contains("sub"),
        "{message}"
    );
    let to = git_core::push_submodules::refusal(
        &world.repo(),
        "origin",
        git_core::push_submodules::SubmodulePush::Branch {
            local: "main",
            remote: "other",
        },
    );
    assert!(to.is_some());

    world.config(&["push.recurseSubmodules", "sometimes"]);
    let message = refusal_of(&world).unwrap();
    assert!(message.contains("push.recurseSubmodules"), "{message}");
    assert!(world.state().starts_with(UNTOUCHED), "{}", world.state());
}
