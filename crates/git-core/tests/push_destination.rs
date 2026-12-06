//! Where Push sends the current branch, compared with `git push` (no arguments) in a twin of the
//! same setup: `branch.<name>.pushRemote` and `remote.pushDefault` (#1295), `push.followTags`
//! and `push.autoSetupRemote` (#1296).

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use git2::Repository;
use git_core::remote::{
    current_upstream, push_current_branch, remote_upstreams, CredentialProvider, TransferProgress,
    TransferReporter,
};
use tempfile::TempDir;

struct Quiet;
impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

struct NoCredentials;
impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("local remotes need no credentials"))
    }
}

/// Bare remotes `origin` and `fork` (both added to `work`) and `work`, whose `main` is on
/// `origin` and tracks `origin/main`.
struct World {
    dir: TempDir,
}

impl World {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        for bare in ["origin.git", "fork.git"] {
            Repository::init_bare(dir.path().join(bare)).unwrap();
        }
        let world = Self { dir };
        let work = world.work();
        let repo = Repository::init(&work).unwrap();
        {
            let mut config = repo.config().unwrap();
            config.set_str("user.name", "Test User").unwrap();
            config.set_str("user.email", "test@example.com").unwrap();
            config.set_bool("commit.gpgSign", false).unwrap();
            config.set_bool("tag.gpgSign", false).unwrap();
            config.set_bool("maintenance.auto", false).unwrap();
            let hooks = repo.path().join("hooks");
            config
                .set_str("core.hooksPath", hooks.to_str().unwrap())
                .unwrap();
        }
        repo.set_head("refs/heads/main").unwrap();
        world.commit("first");
        for name in ["origin", "fork"] {
            let url = world.bare(name);
            repo.remote(name, url.to_str().unwrap()).unwrap();
        }
        world.git(&["push", "-q", "-u", "origin", "main"]);
        world
    }

    fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    fn bare(&self, name: &str) -> PathBuf {
        self.dir.path().join(format!("{name}.git"))
    }

    fn repo(&self) -> Repository {
        Repository::open(self.work()).unwrap()
    }

    fn git(&self, args: &[&str]) {
        common::git_ok(&self.work(), args);
    }

    fn commit(&self, message: &str) {
        common::write_file(&self.work(), "f.txt", &format!("{message}\n"));
        common::commit_all(&self.repo(), message);
    }

    fn set(&self, key: &str, value: &str) {
        self.git(&["config", key, value]);
    }

    /// The branch and tag names on bare remote `name`.
    fn refs(&self, name: &str) -> BTreeSet<String> {
        let bare = Repository::open_bare(self.bare(name)).unwrap();
        let names = bare
            .references()
            .unwrap()
            .flatten()
            .filter_map(|reference| reference.name().ok().map(str::to_string))
            .filter(|name| name.starts_with("refs/heads/") || name.starts_with("refs/tags/"))
            .collect();
        names
    }

    fn config(&self, key: &str) -> Option<String> {
        self.repo().config().unwrap().get_string(key).ok()
    }

    /// Push the current branch as the app does: to the push remote its upstream reports, else to
    /// the remote the head info offers.
    fn push_as_the_app_does(&self) {
        let repo = self.repo();
        let remote = match current_upstream(&repo).unwrap() {
            Some(upstream) => upstream.push_remote,
            None => git_core::repo::head_info(&repo)
                .unwrap()
                .auto_push_remote
                .expect("Push goes somewhere without asking"),
        };
        push_current_branch(
            &repo,
            &remote,
            true,
            &mut NoCredentials,
            &mut Quiet,
            &|| false,
        )
        .unwrap();
    }
}

/// The same `setup` in two worlds: the app pushes in one, `git push` in the other.
fn ours_and_git(setup: impl Fn(&World)) -> (World, World) {
    let ours = World::new();
    setup(&ours);
    ours.push_as_the_app_does();
    let theirs = World::new();
    setup(&theirs);
    theirs.git(&["push", "-q"]);
    (ours, theirs)
}

fn assert_same_refs(ours: &World, theirs: &World) {
    for remote in ["origin", "fork"] {
        assert_eq!(ours.refs(remote), theirs.refs(remote), "on {remote}");
    }
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| name.to_string()).collect()
}

/// `feat` tracks `origin/main`: a fork workflow's topic branch.
fn topic_branch(world: &World) {
    world.git(&["switch", "-q", "-c", "feat", "--track", "origin/main"]);
    world.commit("topic");
}

#[test]
fn remote_push_default_sends_the_branch_to_that_remote_as_git_push_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let setup = |world: &World| {
        topic_branch(world);
        world.set("remote.pushDefault", "fork");
    };
    let (ours, theirs) = ours_and_git(setup);

    assert_same_refs(&ours, &theirs);
    assert_eq!(ours.refs("fork"), names(&["refs/heads/feat"]));
}

#[test]
fn a_branch_s_push_remote_wins_over_remote_push_default_as_in_git_push() {
    if !test_support::require_tool("git") {
        return;
    }
    let setup = |world: &World| {
        topic_branch(world);
        world.set("remote.pushDefault", "origin");
        world.set("branch.feat.pushRemote", "fork");
    };
    let (ours, theirs) = ours_and_git(setup);

    assert_same_refs(&ours, &theirs);
    assert_eq!(ours.refs("fork"), names(&["refs/heads/feat"]));
}

#[test]
fn the_upstream_reports_where_push_goes() {
    if !test_support::require_tool("git") {
        return;
    }
    let world = World::new();
    topic_branch(&world);
    let repo = world.repo();

    let upstream = current_upstream(&repo).unwrap().unwrap();
    assert_eq!(upstream.remote_name, "origin");
    assert_eq!(upstream.push_remote, "origin");
    assert_eq!(upstream.push_branch, None, "simple: feat differs from main");

    world.set("remote.pushDefault", "fork");
    let upstream = current_upstream(&repo).unwrap().unwrap();
    assert_eq!(upstream.remote_name, "origin");
    assert_eq!(upstream.remote_branch, "main");
    assert_eq!(upstream.push_remote, "fork");
    // Another remote than the upstream's: `simple` pushes as `current` does.
    assert_eq!(upstream.push_branch.as_deref(), Some("feat"));

    world.set("branch.feat.pushRemote", "origin");
    let upstream = current_upstream(&repo).unwrap().unwrap();
    assert_eq!(upstream.push_remote, "origin");
    assert_eq!(upstream.push_branch, None);

    let listed = remote_upstreams(&repo, "origin").unwrap();
    let main = listed.iter().find(|u| u.local_branch == "main").unwrap();
    let feat = listed.iter().find(|u| u.local_branch == "feat").unwrap();
    assert_eq!(main.push_remote, "fork");
    assert_eq!(main.push_branch.as_deref(), Some("main"));
    assert_eq!(feat.push_remote, "origin");
}

#[test]
fn follow_tags_pushes_the_reachable_annotated_tags_as_git_push_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let setup = |world: &World| {
        world.set("push.followTags", "true");
        // On a commit already pushed, on the new commit, lightweight, and on another branch.
        world.git(&["tag", "-a", "old", "-m", "old"]);
        world.git(&["tag", "light"]);
        world.commit("second");
        world.git(&["tag", "-a", "new", "-m", "new"]);
        world.git(&["switch", "-q", "-c", "side"]);
        world.commit("side");
        world.git(&["tag", "-a", "elsewhere", "-m", "elsewhere"]);
        world.git(&["switch", "-q", "main"]);
    };
    let (ours, theirs) = ours_and_git(setup);

    assert_same_refs(&ours, &theirs);
    assert_eq!(
        ours.refs("origin"),
        names(&["refs/heads/main", "refs/tags/new", "refs/tags/old"])
    );
}

#[test]
fn without_follow_tags_push_sends_no_tag() {
    if !test_support::require_tool("git") {
        return;
    }
    let setup = |world: &World| {
        world.commit("second");
        world.git(&["tag", "-a", "new", "-m", "new"]);
    };
    let (ours, theirs) = ours_and_git(setup);

    assert_same_refs(&ours, &theirs);
    assert_eq!(ours.refs("origin"), names(&["refs/heads/main"]));
}

#[test]
fn auto_setup_remote_publishes_a_new_branch_and_sets_its_upstream_as_git_push_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let setup = |world: &World| {
        world.set("push.autoSetupRemote", "true");
        world.set("remote.pushDefault", "fork");
        world.git(&["switch", "-q", "-c", "fresh"]);
        world.commit("fresh");
    };
    let (ours, theirs) = ours_and_git(setup);

    assert_same_refs(&ours, &theirs);
    assert_eq!(ours.refs("fork"), names(&["refs/heads/fresh"]));
    for key in ["branch.fresh.remote", "branch.fresh.merge"] {
        assert_eq!(ours.config(key), theirs.config(key), "{key}");
    }
    assert_eq!(ours.config("branch.fresh.remote").as_deref(), Some("fork"));
}

/// A setup: its name, settings, remote changes and the remote `git push` publishes to.
type Case = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static [&'static str],
    Option<&'static str>,
);

/// The remote Push publishes a branch without an upstream to, or `None` when it asks (the Push
/// to… dialog): what `git push` does in each setup, where it fails without
/// `push.autoSetupRemote`.
#[test]
fn head_info_offers_the_remote_git_push_would_publish_to() {
    if !test_support::require_tool("git") {
        return;
    }
    let cases: [Case; 9] = [
        (
            "auto, push.default upstream",
            &[
                ("push.autoSetupRemote", "true"),
                ("push.default", "upstream"),
            ],
            &[],
            Some("origin"),
        ),
        (
            "auto, push.default upstream to another remote",
            &[
                ("push.autoSetupRemote", "true"),
                ("push.default", "upstream"),
                ("remote.pushDefault", "fork"),
            ],
            &[],
            None,
        ),
        (
            "auto, origin",
            &[("push.autoSetupRemote", "true")],
            &[],
            Some("origin"),
        ),
        (
            "auto, pushDefault",
            &[
                ("push.autoSetupRemote", "true"),
                ("remote.pushDefault", "fork"),
            ],
            &[],
            Some("fork"),
        ),
        (
            "auto, the only remote",
            &[("push.autoSetupRemote", "true")],
            &["origin"],
            Some("fork"),
        ),
        (
            "auto, no origin of two",
            &[("push.autoSetupRemote", "true")],
            &["rename"],
            None,
        ),
        (
            "auto, push.default nothing",
            &[
                ("push.autoSetupRemote", "true"),
                ("push.default", "nothing"),
            ],
            &[],
            None,
        ),
        ("no auto", &[], &[], None),
        ("auto off", &[("push.autoSetupRemote", "false")], &[], None),
    ];
    for (name, settings, changes, expected) in cases {
        let world = World::new();
        for (key, value) in settings {
            world.set(key, value);
        }
        for change in changes {
            match *change {
                "origin" => world.git(&["remote", "remove", "origin"]),
                _ => world.git(&["remote", "rename", "origin", "upstream"]),
            }
        }
        world.git(&["switch", "-q", "-c", "fresh"]);

        let offered = git_core::repo::head_info(&world.repo())
            .unwrap()
            .auto_push_remote;
        let git_push = test_support::git(&world.work(), &["push", "-q"]);

        assert_eq!(offered.as_deref(), expected, "{name}");
        assert_eq!(
            git_push.status.success(),
            expected.is_some(),
            "{name}: {git_push:?}"
        );
        if let Some(remote) = expected {
            assert_eq!(
                world.config("branch.fresh.remote").as_deref(),
                Some(remote),
                "{name}"
            );
        }
    }
}

#[test]
fn a_branch_with_an_upstream_is_offered_no_auto_push_remote() {
    if !test_support::require_tool("git") {
        return;
    }
    let world = World::new();
    world.set("push.autoSetupRemote", "true");

    let head = git_core::repo::head_info(&world.repo()).unwrap();

    assert_eq!(head.auto_push_remote, None);
}

// --- remote.<name>.push (#1325) ---

impl World {
    /// Every ref on bare remote `name` with the commit it points at, `refs/for/*` included.
    fn all_refs(&self, name: &str) -> BTreeSet<(String, String)> {
        let bare = Repository::open_bare(self.bare(name)).unwrap();
        let refs = bare
            .references()
            .unwrap()
            .flatten()
            .filter_map(|reference| {
                let name = reference.name().ok()?.to_string();
                let commit = reference.peel_to_commit().ok()?;
                let summary = String::from_utf8_lossy(commit.summary_bytes().unwrap_or_default());
                Some((name, summary.into_owned()))
            })
            .collect();
        refs
    }
}

fn assert_same_all_refs(ours: &World, theirs: &World) {
    for remote in ["origin", "fork"] {
        assert_eq!(
            ours.all_refs(remote),
            theirs.all_refs(remote),
            "on {remote}"
        );
    }
}

fn ref_list(list: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    list.iter()
        .map(|(name, summary)| (name.to_string(), summary.to_string()))
        .collect()
}

/// Gerrit's setup: `git push` sends the branch to `refs/for/main` and leaves `refs/heads/main`
/// alone; so does Push, whatever form the refspec takes.
#[test]
fn a_remote_push_refspec_sends_the_branch_where_git_push_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for refspec in [
        "refs/heads/main:refs/for/main",
        "HEAD:refs/for/main",
        "main:refs/for/main",
        "refs/heads/*:refs/for/*",
    ] {
        let setup = |world: &World| {
            world.set("remote.origin.push", refspec);
            world.commit("second");
        };
        let (ours, theirs) = ours_and_git(setup);

        assert_same_all_refs(&ours, &theirs);
        assert_eq!(
            ours.all_refs("origin"),
            ref_list(&[("refs/for/main", "second"), ("refs/heads/main", "first")]),
            "{refspec}"
        );
    }
}

#[test]
fn a_remote_push_refspec_to_another_branch_is_followed_as_git_push_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let setup = |world: &World| {
        world.set("remote.origin.push", "refs/heads/main:refs/heads/release");
        world.commit("second");
    };
    let (ours, theirs) = ours_and_git(setup);

    assert_same_all_refs(&ours, &theirs);
    assert_eq!(
        ours.all_refs("origin"),
        ref_list(&[
            ("refs/heads/main", "first"),
            ("refs/heads/release", "second")
        ])
    );
}

/// The upstream names where the refspec sends the branch: a branch by its name, any other ref
/// by its full name.
#[test]
fn the_upstream_reports_the_push_refspec_s_destination() {
    if !test_support::require_tool("git") {
        return;
    }
    let world = World::new();
    world.set("remote.origin.push", "refs/heads/main:refs/heads/release");
    let upstream = current_upstream(&world.repo()).unwrap().unwrap();
    assert_eq!(upstream.push_branch.as_deref(), Some("release"));

    world.set("remote.origin.push", "HEAD:refs/for/main");
    let upstream = current_upstream(&world.repo()).unwrap().unwrap();
    assert_eq!(upstream.push_branch.as_deref(), Some("refs/for/main"));
}

/// No entry pushes the current branch: `git push` would push the other entries and nothing of
/// this branch, so Push refuses and sends nothing.
#[test]
fn push_refuses_when_no_remote_push_refspec_pushes_the_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let world = World::new();
    world.git(&["branch", "side"]);
    world.set("remote.origin.push", "refs/heads/side:refs/heads/side");
    world.commit("second");
    let before = world.all_refs("origin");

    let error = push_current_branch(
        &world.repo(),
        "origin",
        true,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap_err();

    assert!(error.to_string().contains("remote.origin.push"), "{error}");
    assert_eq!(world.all_refs("origin"), before);
}

/// Force push goes where Push goes: through the refspec, with the lease on that ref.
#[test]
fn force_push_follows_the_remote_push_refspec() {
    if !test_support::require_tool("git") {
        return;
    }
    let world = World::new();
    world.set("remote.origin.push", "refs/heads/main:refs/for/main");
    world.commit("second");

    git_core::remote::force_push_current_branch(
        &world.repo(),
        "origin",
        true,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    assert_eq!(
        world.all_refs("origin"),
        ref_list(&[("refs/for/main", "second"), ("refs/heads/main", "first")])
    );
}

/// Two entries sending the branch to the same ref push it once.
#[test]
fn a_repeated_push_refspec_destination_is_pushed_once() {
    if !test_support::require_tool("git") {
        return;
    }
    let world = World::new();
    world.git(&[
        "config",
        "--add",
        "remote.origin.push",
        "HEAD:refs/for/main",
    ]);
    world.git(&[
        "config",
        "--add",
        "remote.origin.push",
        "refs/heads/main:refs/for/main",
    ]);
    let upstream = current_upstream(&world.repo()).unwrap().unwrap();
    assert_eq!(upstream.push_branch.as_deref(), Some("refs/for/main"));
    world.commit("second");

    world.push_as_the_app_does();

    assert_eq!(
        world.all_refs("origin"),
        ref_list(&[("refs/for/main", "second"), ("refs/heads/main", "first")])
    );
}
