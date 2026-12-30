//! Update and Update all honour `submodule.<name>.update` (#1356), read from the superproject's
//! config, else `.gitmodules`: `none` is skipped (never cloned), `rebase` and `merge` keep the
//! submodule's branch, `checkout` leaves a submodule already at the recorded commit alone, and
//! `!command` is refused, never run. Each case that git and Browsitory both do is compared with
//! `git submodule update` in a second clone set up the same way.

#[allow(dead_code)]
mod common;

use std::path::{Path, PathBuf};

use git_core::submodule::{init_submodule, update_all_submodules, update_submodule};
use test_support::git;

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let mut all = vec!["-c", "protocol.file.allow=always"];
    all.extend_from_slice(args);
    let output = git(dir, &all);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn identity(dir: &Path) {
    git_ok(dir, &["config", "user.name", "Test User"]);
    git_ok(dir, &["config", "user.email", "test@example.com"]);
    git_ok(dir, &["config", "maintenance.auto", "false"]);
}

/// `lib` with commits `c1` and `c2`, and `sup` recording `lib` at `c2` (with `gitmodules_update`
/// as `.gitmodules`' update mode, when given). Returns the folder and `c1`, `c2`.
struct Fixture {
    dir: tempfile::TempDir,
    c1: String,
    c2: String,
}

fn fixture(gitmodules_update: Option<&str>) -> Fixture {
    let dir = tempfile::TempDir::new().unwrap();
    let lib = dir.path().join("lib");
    std::fs::create_dir(&lib).unwrap();
    git_ok(&lib, &["init", "-q", "-b", "main"]);
    identity(&lib);
    std::fs::write(lib.join("a"), "1\n").unwrap();
    git_ok(&lib, &["add", "a"]);
    git_ok(&lib, &["commit", "-q", "-m", "c1"]);
    let c1 = git_ok(&lib, &["rev-parse", "HEAD"]);
    std::fs::write(lib.join("a"), "2\n").unwrap();
    git_ok(&lib, &["commit", "-q", "-am", "c2"]);
    let c2 = git_ok(&lib, &["rev-parse", "HEAD"]);

    let sup = dir.path().join("sup");
    std::fs::create_dir(&sup).unwrap();
    git_ok(&sup, &["init", "-q", "-b", "main"]);
    identity(&sup);
    git_ok(
        &sup,
        &["submodule", "add", "-q", lib.to_str().unwrap(), "lib"],
    );
    if let Some(mode) = gitmodules_update {
        git_ok(
            &sup,
            &["config", "-f", ".gitmodules", "submodule.lib.update", mode],
        );
        git_ok(&sup, &["add", ".gitmodules"]);
    }
    git_ok(&sup, &["commit", "-q", "-m", "add lib"]);
    Fixture { dir, c1, c2 }
}

impl Fixture {
    /// A clone of `sup` named `name`, its submodule initialized and checked out unless `bare`.
    fn clone(&self, name: &str, checked_out: bool) -> PathBuf {
        let path = self.dir.path().join(name);
        git_ok(
            self.dir.path(),
            &[
                "clone",
                "-q",
                self.dir.path().join("sup").to_str().unwrap(),
                name,
            ],
        );
        identity(&path);
        if checked_out {
            git_ok(&path, &["submodule", "update", "-q", "--init"]);
            identity(&path.join("lib"));
        }
        path
    }
}

/// The submodule's branch (`detached` without one), commit and `a`.
fn state(clone: &Path) -> (String, String, String) {
    let lib = clone.join("lib");
    let branch = git(&lib, &["symbolic-ref", "-q", "--short", "HEAD"]);
    let branch = match branch.status.success() {
        true => String::from_utf8(branch.stdout).unwrap().trim().to_string(),
        false => "detached".to_string(),
    };
    let head = git_ok(&lib, &["rev-parse", "HEAD"]);
    let a = std::fs::read_to_string(lib.join("a")).unwrap();
    (branch, head, a)
}

fn open(path: &Path) -> git2::Repository {
    git2::Repository::open(path).unwrap()
}

/// Sets `submodule.lib.update` in a clone's own config.
fn set_mode(clone: &Path, mode: &str) {
    git_ok(clone, &["config", "submodule.lib.update", mode]);
}

/// Puts the submodule on a branch `work` at `start`, with a commit of its own when `ahead`.
fn work_branch(clone: &Path, start: &str, ahead: bool) {
    let lib = clone.join("lib");
    git_ok(&lib, &["switch", "-q", "-c", "work", start]);
    if ahead {
        std::fs::write(lib.join("b"), "local\n").unwrap();
        git_ok(&lib, &["add", "b"]);
        // Dated, so both clones make the same commit and their states compare equal.
        let output = test_support::git_command(&lib)
            .env("GIT_AUTHOR_DATE", "1112911993 +0000")
            .env("GIT_COMMITTER_DATE", "1112911993 +0000")
            .args(["commit", "-q", "-m", "local"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}

/// Browsitory's Update in one clone and `git submodule update` in the other, both set up by
/// `prepare`; the submodule's state after each.
fn both(
    fixture: &Fixture,
    prepare: &dyn Fn(&Path),
) -> ((String, String, String), (String, String, String)) {
    let ours = fixture.clone("ours", true);
    let theirs = fixture.clone("theirs", true);
    prepare(&ours);
    prepare(&theirs);
    update_submodule(&open(&ours), "lib", false).unwrap();
    git_ok(&theirs, &["submodule", "update", "-q"]);
    (state(&ours), state(&theirs))
}

#[test]
fn update_none_leaves_a_checked_out_submodule_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    let (ours, git) = both(&fixture, &|clone| {
        work_branch(clone, &fixture.c1, true);
        set_mode(clone, "none");
    });
    assert_eq!(ours.0, "work");
    assert_ne!(ours.1, fixture.c2);
    assert_eq!(ours, git);

    // Update all skips it too.
    let clone = fixture.clone("all", true);
    work_branch(&clone, &fixture.c1, true);
    set_mode(&clone, "none");
    let before = state(&clone);
    update_all_submodules(&open(&clone), true).unwrap();
    assert_eq!(state(&clone), before);
}

#[test]
fn update_none_from_gitmodules_never_clones_the_submodule() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(Some("none"));
    let ours = fixture.clone("ours", false);
    let theirs = fixture.clone("theirs", false);
    let repo = open(&ours);
    init_submodule(&repo, "lib").unwrap();
    update_submodule(&repo, "lib", false).unwrap();
    update_all_submodules(&repo, true).unwrap();
    git_ok(&theirs, &["submodule", "update", "-q", "--init"]);
    for clone in [&ours, &theirs] {
        assert!(!clone.join("lib").join(".git").exists(), "{clone:?}");
        assert_eq!(std::fs::read_dir(clone.join("lib")).unwrap().count(), 0);
    }
}

#[test]
fn a_clone_with_submodules_skips_one_set_to_none() {
    if !test_support::require_tool("git") {
        return;
    }
    struct Quiet;
    impl git_core::remote::TransferReporter for Quiet {
        fn report(&mut self, _: git_core::remote::TransferProgress) {}
    }
    struct NoCredentials;
    impl git_core::remote::CredentialProvider for NoCredentials {
        fn credential(
            &mut self,
            _: &str,
            _: Option<&str>,
            _: git2::CredentialType,
        ) -> Result<git2::Cred, git2::Error> {
            Err(git2::Error::from_str("no credentials"))
        }
    }
    let fixture = fixture(Some("none"));
    let dest = fixture.dir.path().join("cloned");
    let options = git_core::clone::CloneOptions {
        url: fixture.dir.path().join("sup").to_str().unwrap().to_string(),
        dest: dest.clone(),
        branch: None,
        recurse_submodules: true,
        depth: None,
        single_branch: false,
    };
    let outcome =
        git_core::clone::clone_repo(&options, &mut NoCredentials, &mut Quiet, &|| false).unwrap();
    assert_eq!(outcome.submodule_failures, Vec::<String>::new());
    assert!(!dest.join("lib").join(".git").exists());

    let theirs = fixture.dir.path().join("theirs");
    git_ok(
        fixture.dir.path(),
        &[
            "clone",
            "-q",
            "--recurse-submodules",
            fixture.dir.path().join("sup").to_str().unwrap(),
            "theirs",
        ],
    );
    assert!(!theirs.join("lib").join(".git").exists());
}

#[test]
fn update_rebase_or_merge_fast_forwards_the_submodule_s_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    for mode in ["rebase", "merge"] {
        let (ours, git) = both(&fixture, &|clone| {
            work_branch(clone, &fixture.c1, false);
            set_mode(clone, mode);
        });
        assert_eq!(
            ours,
            ("work".to_string(), fixture.c2.clone(), "2\n".to_string()),
            "{mode}"
        );
        assert_eq!(ours, git, "{mode}");
        std::fs::remove_dir_all(fixture.dir.path().join("ours")).unwrap();
        std::fs::remove_dir_all(fixture.dir.path().join("theirs")).unwrap();
    }
}

#[test]
fn a_submodule_at_the_recorded_commit_keeps_its_branch() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    for mode in ["checkout", "rebase", "merge"] {
        let (ours, git) = both(&fixture, &|clone| {
            work_branch(clone, &fixture.c2, false);
            set_mode(clone, mode);
        });
        assert_eq!(
            ours,
            ("work".to_string(), fixture.c2.clone(), "2\n".to_string()),
            "{mode}"
        );
        assert_eq!(ours, git, "{mode}");
        std::fs::remove_dir_all(fixture.dir.path().join("ours")).unwrap();
        std::fs::remove_dir_all(fixture.dir.path().join("theirs")).unwrap();
    }
}

#[test]
fn update_rebase_or_merge_refuses_a_branch_with_commits_of_its_own() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    for mode in ["rebase", "merge"] {
        let clone = fixture.clone(&format!("ours-{mode}"), true);
        work_branch(&clone, &fixture.c1, true);
        set_mode(&clone, mode);
        let before = state(&clone);
        let error = update_submodule(&open(&clone), "lib", false).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("submodule.lib.update"),
            "{mode}: {message}"
        );
        assert!(message.contains(mode), "{mode}: {message}");
        assert_eq!(state(&clone), before, "{mode}");
    }
}

#[test]
fn an_update_command_is_refused_and_never_run() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    // In the superproject's config, git would run it.
    let clone = fixture.clone("ours", true);
    work_branch(&clone, &fixture.c1, false);
    let marker = fixture.dir.path().join("ran");
    set_mode(&clone, &format!("!touch '{}'", marker.display()));
    let before = state(&clone);
    let error = update_submodule(&open(&clone), "lib", false).unwrap_err();
    assert!(
        error.to_string().contains("submodule.lib.update")
            && error.to_string().contains("running a command"),
        "{error}"
    );
    assert!(update_all_submodules(&open(&clone), false).is_err());
    assert!(!marker.exists());
    assert_eq!(state(&clone), before);

    // In `.gitmodules`, git refuses it too.
    let clone = fixture.clone("from-gitmodules", true);
    git_ok(
        &clone,
        &[
            "config",
            "-f",
            ".gitmodules",
            "submodule.lib.update",
            &format!("!touch '{}'", marker.display()),
        ],
    );
    let error = update_submodule(&open(&clone), "lib", false).unwrap_err();
    assert!(
        error.to_string().contains("submodule.lib.update")
            && error.to_string().contains("running a command"),
        "{error}"
    );
    let output = git(&clone, &["submodule", "update"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(!marker.exists());
}

/// Runs git in `dir` with fixed dates, so both clones make the same commits.
fn dated(dir: &Path, args: &[&str]) {
    let output = test_support::git_command(dir)
        .env("GIT_AUTHOR_DATE", "1112911993 +0000")
        .env("GIT_COMMITTER_DATE", "1112911993 +0000")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// Puts the submodule on `work` at the recorded commit plus a merge of a side branch.
fn work_branch_with_merge(clone: &Path, recorded: &str) {
    let lib = clone.join("lib");
    git_ok(&lib, &["switch", "-q", "-c", "work", recorded]);
    git_ok(&lib, &["switch", "-q", "-c", "side"]);
    std::fs::write(lib.join("side"), "side\n").unwrap();
    git_ok(&lib, &["add", "side"]);
    dated(&lib, &["commit", "-q", "-m", "side"]);
    git_ok(&lib, &["switch", "-q", "work"]);
    std::fs::write(lib.join("main"), "main\n").unwrap();
    git_ok(&lib, &["add", "main"]);
    dated(&lib, &["commit", "-q", "-m", "main"]);
    dated(&lib, &["merge", "-q", "--no-edit", "side"]);
}

#[test]
fn a_submodule_ahead_of_the_recorded_commit_is_left_alone() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    for mode in ["rebase", "merge"] {
        let (ours, git) = both(&fixture, &|clone| {
            work_branch(clone, &fixture.c2, true);
            set_mode(clone, mode);
        });
        assert_eq!(ours.0, "work", "{mode}");
        assert_ne!(ours.1, fixture.c2, "{mode}");
        assert_eq!(ours, git, "{mode}");
        std::fs::remove_dir_all(fixture.dir.path().join("ours")).unwrap();
        std::fs::remove_dir_all(fixture.dir.path().join("theirs")).unwrap();
    }
}

#[test]
fn a_merge_ahead_of_the_recorded_commit_is_kept_by_merge_and_refused_by_rebase() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    let (ours, git) = both(&fixture, &|clone| {
        work_branch_with_merge(clone, &fixture.c2);
        set_mode(clone, "merge");
    });
    assert_eq!(ours.0, "work");
    assert_eq!(ours, git);

    // git's rebase would flatten the merge.
    let clone = fixture.clone("rebase", true);
    work_branch_with_merge(&clone, &fixture.c2);
    set_mode(&clone, "rebase");
    let before = state(&clone);
    let error = update_submodule(&open(&clone), "lib", false).unwrap_err();
    assert!(error.to_string().contains("rebase"), "{error}");
    assert_eq!(state(&clone), before);
}

#[test]
fn merge_ff_false_refuses_merge_but_not_rebase() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    let clone = fixture.clone("merge", true);
    work_branch(&clone, &fixture.c1, false);
    git_ok(&clone.join("lib"), &["config", "merge.ff", "false"]);
    set_mode(&clone, "merge");
    let before = state(&clone);
    let error = update_submodule(&open(&clone), "lib", false).unwrap_err();
    assert!(error.to_string().contains("merge"), "{error}");
    assert_eq!(state(&clone), before);

    let (ours, git) = both(&fixture, &|clone| {
        work_branch(clone, &fixture.c1, false);
        git_ok(&clone.join("lib"), &["config", "merge.ff", "false"]);
        set_mode(clone, "rebase");
    });
    assert_eq!(
        ours,
        ("work".to_string(), fixture.c2.clone(), "2\n".to_string())
    );
    assert_eq!(ours, git);
}

#[test]
fn an_unknown_update_mode_is_refused_as_such() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture(None);
    let clone = fixture.clone("ours", true);
    set_mode(&clone, "sideways");
    let error = update_submodule(&open(&clone), "lib", false).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("doesn't know"), "{message}");
    assert!(
        message.contains("submodule.lib.update = sideways"),
        "{message}"
    );
    let output = git(&clone, &["submodule", "update"]);
    assert!(!output.status.success(), "{output:?}");
}

#[test]
fn an_emptied_work_tree_is_checked_out_again_whatever_the_mode() {
    if !test_support::require_tool("git") {
        return;
    }
    // A clone whose checkout was refused has nothing but its `.git`; Update checks it out.
    let fixture = fixture(None);
    let clone = fixture.clone("ours", true);
    std::fs::remove_file(clone.join("lib").join("a")).unwrap();
    set_mode(&clone, "rebase");
    update_submodule(&open(&clone), "lib", false).unwrap();
    assert_eq!(
        std::fs::read_to_string(clone.join("lib").join("a")).unwrap(),
        "2\n"
    );
}

/// A submodule whose HEAD (or branch) another git process holds locked keeps its files: the
/// checkout comes before the ref moves (#1544).
/// git runs a checkout or a fast-forward in the submodule, which refuses (#1548).
#[test]
fn an_update_refuses_a_change_only_staged_in_the_submodule_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture(None);
    for mode in ["checkout", "merge", "rebase"] {
        let clone = f.clone(mode, true);
        set_mode(&clone, mode);
        work_branch(&clone, &f.c1, false);
        let lib = clone.join("lib");
        std::fs::write(lib.join("a"), "staged only\n").unwrap();
        git_ok(&lib, &["add", "a"]);
        std::fs::write(lib.join("a"), "1\n").unwrap();
        let before = state(&clone);
        let git = test_support::git(&clone, &["submodule", "update", "-q"]);
        assert!(!git.status.success(), "{mode}: {git:?}");
        assert_eq!(state(&clone), before, "git: {mode}");

        update_submodule(&open(&clone), "lib", false).unwrap_err();

        assert_eq!(state(&clone), before, "{mode}");
        assert_eq!(git_ok(&lib, &["show", ":a"]), "staged only", "{mode}");
        git_ok(&lib, &["reset", "-q", "--hard"]);
        update_submodule(&open(&clone), "lib", false).unwrap();
        assert_eq!(state(&clone).1, f.c2, "{mode}");
    }
}

#[test]
fn a_locked_submodule_keeps_its_files() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture(None);
    for (mode, lock) in [("checkout", "HEAD.lock"), ("merge", "refs/heads/work.lock")] {
        let clone = f.clone(mode, true);
        set_mode(&clone, mode);
        work_branch(&clone, &f.c1, false);
        let before = state(&clone);
        let lock = clone.join(".git/modules/lib").join(lock);
        std::fs::write(&lock, "").unwrap();

        update_submodule(&open(&clone), "lib", false).unwrap_err();

        std::fs::remove_file(lock).unwrap();
        assert_eq!(state(&clone), before, "{mode}");
        assert_eq!(git_ok(&clone.join("lib"), &["status", "--short"]), "");
        update_submodule(&open(&clone), "lib", false).unwrap();
        assert_eq!(state(&clone).1, f.c2, "{mode}");
    }
}

/// A file `a` in one commit and a folder `a` in the next one (#1551), with local changes at
/// those names in the submodule: git runs a checkout or a fast-forward there.
#[test]
fn an_update_between_a_file_and_a_folder_loses_nothing_in_the_submodule() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture(None);
    let lib = f.dir.path().join("lib");
    let commit = |message: &str| {
        git_ok(&lib, &["add", "-A"]);
        git_ok(&lib, &["commit", "-q", "-m", message]);
        git_ok(&lib, &["rev-parse", "HEAD"])
    };
    std::fs::remove_file(lib.join("a")).unwrap();
    std::fs::create_dir(lib.join("a")).unwrap();
    std::fs::write(lib.join("a/x"), "x\n").unwrap();
    std::fs::write(lib.join("a/y"), "y\n").unwrap();
    let folder = commit("a folder");
    std::fs::remove_dir_all(lib.join("a")).unwrap();
    std::fs::write(lib.join("a"), "3\n").unwrap();
    let file = commit("a file again");
    type Prepare = fn(&Path);
    // The commit to be at, the one to update to, the local change, and whether git refuses.
    let cases: [(&str, &str, &str, Prepare, bool); 5] = [
        (
            "deleted-folder",
            &folder,
            &file,
            |lib| {
                std::fs::remove_dir_all(lib.join("a")).unwrap();
            },
            false,
        ),
        (
            "untracked-in-folder",
            &folder,
            &file,
            |lib| {
                std::fs::write(lib.join("a/z"), "mine\n").unwrap();
            },
            true,
        ),
        (
            "untracked-folder",
            &f.c2,
            &folder,
            |lib| {
                std::fs::remove_file(lib.join("a")).unwrap();
                std::fs::create_dir(lib.join("a")).unwrap();
                std::fs::write(lib.join("a/z"), "mine\n").unwrap();
            },
            true,
        ),
        (
            "deleted-file",
            &f.c2,
            &folder,
            |lib| {
                git_ok(lib, &["rm", "-q", "a"]);
            },
            false,
        ),
        (
            "same-folder",
            &f.c2,
            &folder,
            |lib| {
                std::fs::remove_file(lib.join("a")).unwrap();
                std::fs::create_dir(lib.join("a")).unwrap();
                std::fs::write(lib.join("a/x"), "x\n").unwrap();
                git_ok(lib, &["add", "-A"]);
            },
            false,
        ),
    ];
    let files = |lib: &Path| {
        let read = |name: &str| std::fs::read_to_string(lib.join(name)).ok();
        let contents = ["a", "a/x", "a/y", "a/z"].map(read);
        (
            contents,
            git_ok(lib, &["rev-parse", "HEAD"]),
            git_ok(lib, &["status", "--short"]),
        )
    };
    for mode in ["checkout", "merge"] {
        for (name, from, to, prepare, refused) in cases {
            let label = format!("{mode}, {name}");
            let clones = ["ours", "theirs"].map(|side| {
                let clone = f.clone(&format!("{mode}-{name}-{side}"), true);
                set_mode(&clone, mode);
                let lib = clone.join("lib");
                git_ok(&lib, &["fetch", "-q", "origin", "main"]);
                work_branch(&clone, from, false);
                git_ok(
                    &clone,
                    &["update-index", "--cacheinfo", &format!("160000,{to},lib")],
                );
                prepare(&lib);
                clone
            });
            let before = files(&clones[0].join("lib"));
            let git = test_support::git(&clones[1], &["submodule", "update", "-q"]);
            assert_eq!(git.status.success(), !refused, "{label}: {git:?}");

            let ours = update_submodule(&open(&clones[0]), "lib", false);

            assert_eq!(ours.is_ok(), !refused, "{label}: {ours:?}");
            let after = files(&clones[0].join("lib"));
            assert_eq!(after, files(&clones[1].join("lib")), "{label}");
            if refused {
                assert_eq!(after, before, "{label}");
            }
        }
    }
}

/// Where the target's whole folder is staged in place of a file, git keeps an ignored file beside
/// it. libgit2 would delete it with the folder: refused.
#[test]
fn an_update_keeps_an_ignored_file_in_a_folder_in_place_of_a_file() {
    if !test_support::require_tool("git") {
        return;
    }
    let f = fixture(None);
    let lib = f.dir.path().join("lib");
    std::fs::remove_file(lib.join("a")).unwrap();
    std::fs::create_dir(lib.join("a")).unwrap();
    std::fs::write(lib.join("a/x"), "x\n").unwrap();
    git_ok(&lib, &["add", "-A"]);
    git_ok(&lib, &["commit", "-q", "-m", "a folder"]);
    let folder = git_ok(&lib, &["rev-parse", "HEAD"]);
    let clone = f.clone("ours", true);
    let lib = clone.join("lib");
    git_ok(&lib, &["fetch", "-q", "origin", "main"]);
    let link = format!("160000,{folder},lib");
    git_ok(&clone, &["update-index", "--cacheinfo", &link]);
    std::fs::remove_file(lib.join("a")).unwrap();
    std::fs::create_dir(lib.join("a")).unwrap();
    std::fs::write(lib.join("a/x"), "x\n").unwrap();
    git_ok(&lib, &["add", "-A"]);
    std::fs::write(clone.join(".git/modules/lib/info/exclude"), "*.log\n").unwrap();
    std::fs::write(lib.join("a/mine.log"), "mine\n").unwrap();

    let error = update_submodule(&open(&clone), "lib", false).unwrap_err();

    let message = "your local changes to a/mine.log would be overwritten";
    assert!(error.to_string().contains(message), "{error}");
    let mine = std::fs::read_to_string(lib.join("a/mine.log")).unwrap();
    assert_eq!(mine, "mine\n");
    std::fs::remove_file(lib.join("a/mine.log")).unwrap();
    update_submodule(&open(&clone), "lib", false).unwrap();
    assert_eq!(git_ok(&lib, &["rev-parse", "HEAD"]), folder);
    assert_eq!(git_ok(&lib, &["status", "--short"]), "");
}
