//! One submodule's `update` in `.gitmodules` is a command (`update = !…`) (#1374): libgit2 then
//! loads no submodule, and git 2.56 refuses as much: `git status`, `git submodule status` and
//! `git submodule update` (of any submodule) stop with "invalid value for
//! 'submodule.lib.update'". Browsitory refuses the list and every Update the same way, naming
//! the setting, and runs nothing.

use std::path::{Path, PathBuf};

use git_core::submodule::SubmoduleError;
use git_core::submodule::{list_submodules, update_all_submodules, update_submodule};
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

struct Fixture {
    dir: tempfile::TempDir,
    c1: String,
}

/// `lib` with commits `c1` and `c2`; `sup` records it twice, as `lib` and `other`, both at `c2`.
fn fixture() -> Fixture {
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

    let sup = dir.path().join("sup");
    std::fs::create_dir(&sup).unwrap();
    git_ok(&sup, &["init", "-q", "-b", "main"]);
    identity(&sup);
    for path in ["lib", "other"] {
        git_ok(
            &sup,
            &["submodule", "add", "-q", lib.to_str().unwrap(), path],
        );
    }
    git_ok(&sup, &["commit", "-q", "-m", "add lib and other"]);
    Fixture { dir, c1 }
}

impl Fixture {
    /// A checked-out clone of `sup` named `name`, `other` moved back to `c1` and `lib` set to
    /// update by a command in `.gitmodules` that would create `ran`.
    fn clone(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        let sup = self.dir.path().join("sup");
        git_ok(
            self.dir.path(),
            &["clone", "-q", sup.to_str().unwrap(), name],
        );
        identity(&path);
        git_ok(&path, &["submodule", "update", "-q", "--init"]);
        git_ok(
            &path.join("other"),
            &["checkout", "-q", "--detach", &self.c1],
        );
        let command = format!("!touch '{}'", self.ran().display());
        git_ok(
            &path,
            &[
                "config",
                "-f",
                ".gitmodules",
                "submodule.lib.update",
                &command,
            ],
        );
        path
    }

    fn ran(&self) -> PathBuf {
        self.dir.path().join("ran")
    }
}

fn head(dir: &Path) -> String {
    git_ok(dir, &["rev-parse", "HEAD"])
}

fn names_the_setting(error: &SubmoduleError) -> bool {
    matches!(error, SubmoduleError::UpdateCommand { name, .. } if name == "lib")
}

fn fails_on_the_setting(clone: &Path, args: &[&str]) {
    let output = git(clone, args);
    assert!(!output.status.success(), "git {args:?}: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("'submodule.lib.update'"),
        "git {args:?}: {stderr}"
    );
}

#[test]
fn the_list_is_refused_naming_the_setting_as_git_refuses_it() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let clone = fixture.clone("ours");
    let repo = git2::Repository::open(&clone).unwrap();

    let error = list_submodules(&repo).unwrap_err();

    assert!(names_the_setting(&error), "{error}");
    fails_on_the_setting(&clone, &["submodule", "status"]);
    fails_on_the_setting(&clone, &["status"]);
}

#[test]
fn every_update_is_refused_as_git_refuses_it_and_nothing_runs() {
    if !test_support::require_tool("git") {
        return;
    }
    let fixture = fixture();
    let clone = fixture.clone("ours");
    let repo = git2::Repository::open(&clone).unwrap();

    for error in [
        update_submodule(&repo, "other", false).unwrap_err(),
        update_submodule(&repo, "lib", false).unwrap_err(),
        update_all_submodules(&repo, false).unwrap_err(),
    ] {
        assert!(names_the_setting(&error), "{error}");
    }
    assert_eq!(head(&clone.join("other")), fixture.c1);
    assert!(!fixture.ran().exists());

    fails_on_the_setting(&clone, &["submodule", "update", "other"]);
    fails_on_the_setting(&clone, &["submodule", "update"]);
    assert_eq!(head(&clone.join("other")), fixture.c1);
    assert!(!fixture.ran().exists());
}
