//! `fetch.pruneTags` and `remote.<name>.pruneTags` (#1334): with pruning on, a fetch also
//! deletes the local tags the remote doesn't have, as `git fetch` does, which then fetches with
//! `refs/tags/*:refs/tags/*` added to the remote's refspecs. Each case runs `git fetch` in a twin
//! clone and compares the tags.

mod common;

use std::path::{Path, PathBuf};

use git2::Repository;
use git_core::remote::{fetch_remote, CredentialProvider, TransferProgress, TransferReporter};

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
        Err(git2::Error::from_str("no credentials in this test"))
    }
}

/// A remote `origin` with tags `kept`, `gone` and `dangling` (on a commit no branch holds),
/// and two clones, `ours` and `theirs`, that fetched `kept` and `gone` and have a tag `mine`
/// of their own. `gone` is then deleted on the remote, and `dangling` added there.
struct Fixture {
    _root: tempfile::TempDir,
    origin: PathBuf,
    ours: PathBuf,
    theirs: PathBuf,
}

fn git(dir: &Path, args: &[&str]) {
    common::git_ok(dir, args);
}

/// The identity and settings `git commit` needs in a repository the git CLI made (CI has no
/// global identity).
fn identify(dir: &Path) {
    for (key, value) in [
        ("user.name", "Test User"),
        ("user.email", "test@example.com"),
        ("commit.gpgSign", "false"),
        ("tag.gpgSign", "false"),
    ] {
        common::git_ok(dir, &["config", key, value]);
    }
}

fn fixture() -> Fixture {
    let root = tempfile::TempDir::new().unwrap();
    let origin = root.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "-q", "-b", "main"]);
    identify(&origin);
    common::write_file(&origin, "a.txt", "a\n");
    git(&origin, &["add", "."]);
    git(&origin, &["commit", "-q", "-m", "a"]);
    git(&origin, &["tag", "kept"]);
    git(&origin, &["tag", "-a", "-m", "gone", "gone"]);
    let mut clones = Vec::new();
    for name in ["ours", "theirs"] {
        let clone = root.path().join(name);
        git(
            root.path(),
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        identify(&clone);
        git(&clone, &["tag", "mine"]);
        clones.push(clone);
    }
    git(&origin, &["tag", "-d", "gone"]);
    git(&origin, &["switch", "-q", "-c", "side"]);
    common::write_file(&origin, "s.txt", "s\n");
    git(&origin, &["add", "."]);
    git(&origin, &["commit", "-q", "-m", "s"]);
    git(&origin, &["tag", "dangling"]);
    git(&origin, &["switch", "-q", "main"]);
    git(&origin, &["branch", "-q", "-D", "side"]);
    let theirs = clones.pop().unwrap();
    let ours = clones.pop().unwrap();
    Fixture {
        _root: root,
        origin,
        ours,
        theirs,
    }
}

impl Fixture {
    /// Sets `key` to `value` in both clones.
    fn config(&self, key: &str, value: &str) {
        for clone in [&self.ours, &self.theirs] {
            git(clone, &["config", key, value]);
        }
    }

    /// Fetches `origin` into `ours` with `fetch_remote` and into `theirs` with `git fetch`
    /// (`git_args` added), and returns both clones' tags.
    fn fetch(&self, prune: Option<bool>, git_args: &[&str]) -> (Vec<String>, Vec<String>) {
        let repo = Repository::open(&self.ours).unwrap();
        fetch_remote(
            &repo,
            "origin",
            prune,
            String::new(),
            &mut NoCredentials,
            &mut Quiet,
            &|| false,
        )
        .unwrap();
        let mut args = vec!["fetch", "-q", "origin"];
        args.extend_from_slice(git_args);
        git(&self.theirs, &args);
        (tags(&self.ours), tags(&self.theirs))
    }
}

fn tags(dir: &Path) -> Vec<String> {
    let repo = Repository::open(dir).unwrap();
    let mut names: Vec<String> = repo
        .tag_names(None)
        .unwrap()
        .iter()
        .flatten()
        .flatten()
        .map(str::to_string)
        .collect();
    names.sort();
    names
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[test]
fn fetch_prune_and_prune_tags_delete_the_tags_the_remote_lacks_as_git_fetch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    fixture.config("fetch.prune", "true");
    fixture.config("fetch.pruneTags", "true");

    let (ours, theirs) = fixture.fetch(None, &[]);

    assert_eq!(theirs, names(&["dangling", "kept"]), "git fetch");
    assert_eq!(ours, theirs);
    assert!(fixture.origin.exists());
}

#[test]
fn prune_tags_without_pruning_deletes_no_tag_as_git_fetch_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    fixture.config("fetch.pruneTags", "true");

    let (ours, theirs) = fixture.fetch(None, &[]);

    assert!(
        theirs.contains(&"gone".to_string()),
        "git fetch: {theirs:?}"
    );
    assert!(
        theirs.contains(&"mine".to_string()),
        "git fetch: {theirs:?}"
    );
    assert_eq!(ours, theirs);
}

#[test]
fn an_explicit_prune_honours_fetch_prune_tags_as_git_fetch_prune_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    fixture.config("fetch.pruneTags", "true");

    let (ours, theirs) = fixture.fetch(Some(true), &["--prune"]);

    assert_eq!(theirs, names(&["dangling", "kept"]), "git fetch --prune");
    assert_eq!(ours, theirs);
}

#[test]
fn the_remote_s_prune_tags_wins_over_fetch_prune_tags() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    fixture.config("fetch.prune", "true");
    fixture.config("fetch.pruneTags", "true");
    fixture.config("remote.origin.pruneTags", "false");

    let (ours, theirs) = fixture.fetch(None, &[]);

    assert!(
        theirs.contains(&"gone".to_string()),
        "git fetch: {theirs:?}"
    );
    assert_eq!(ours, theirs);

    let fixture = self::fixture();
    fixture.config("fetch.prune", "true");
    fixture.config("remote.origin.pruneTags", "true");

    let (ours, theirs) = fixture.fetch(None, &[]);

    assert_eq!(theirs, names(&["dangling", "kept"]), "git fetch");
    assert_eq!(ours, theirs);
}

#[test]
fn an_explicit_no_prune_deletes_no_tag_as_git_fetch_no_prune_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    fixture.config("fetch.prune", "true");
    fixture.config("fetch.pruneTags", "true");

    let (ours, theirs) = fixture.fetch(Some(false), &["--no-prune"]);

    assert!(
        theirs.contains(&"gone".to_string()),
        "git fetch: {theirs:?}"
    );
    assert_eq!(ours, theirs);
}

/// Records the refs a fetch prunes.
#[derive(Default)]
struct Pruned(Vec<String>);
impl TransferReporter for Pruned {
    fn report(&mut self, _event: TransferProgress) {}
    fn pruned(&mut self, reference: &str) {
        self.0.push(reference.to_string());
    }
}

#[test]
fn the_reporter_hears_of_each_pruned_tag() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    fixture.config("fetch.prune", "true");
    fixture.config("fetch.pruneTags", "true");
    let repo = Repository::open(&fixture.ours).unwrap();
    let mut pruned = Pruned::default();

    fetch_remote(
        &repo,
        "origin",
        None,
        String::new(),
        &mut NoCredentials,
        &mut pruned,
        &|| false,
    )
    .unwrap();

    pruned.0.sort();
    assert_eq!(pruned.0, names(&["refs/tags/gone", "refs/tags/mine"]));
}
