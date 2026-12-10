//! What runs git's automatic maintenance (#1438): `git maintenance run --auto --quiet` in the
//! repository, unless `maintenance.auto` is false (or unreadable), and nothing without git.

mod common;

use std::path::PathBuf;

use git_core::maintenance::{auto_maintenance, AutoMaintenance};

fn git() -> Option<PathBuf> {
    Some(PathBuf::from("/usr/bin/git"))
}

fn unset_auto(repo: &git2::Repository) {
    // `init_repo` turns it off for its own `git` runs.
    repo.config().unwrap().remove("maintenance.auto").unwrap();
}

#[test]
fn runs_git_maintenance_run_auto_quietly_in_the_work_tree() {
    let (dir, repo) = common::init_repo();
    unset_auto(&repo);

    let AutoMaintenance::Run(spec) = auto_maintenance(&repo, git()) else {
        panic!("maintenance should run");
    };

    assert_eq!(spec.program, PathBuf::from("/usr/bin/git"));
    assert_eq!(spec.args, ["maintenance", "run", "--auto", "--quiet"]);
    assert_eq!(
        spec.cwd.canonicalize().unwrap(),
        dir.path().canonicalize().unwrap()
    );
    assert!(spec.env.is_empty());
    assert!(!spec.capture_stderr);
    assert!(!spec.new_console);
    assert!(spec.no_window);
}

#[test]
fn maintenance_auto_true_runs_it_and_false_does_not() {
    let (_dir, repo) = common::init_repo();
    repo.config()
        .unwrap()
        .set_bool("maintenance.auto", true)
        .unwrap();
    assert!(matches!(
        auto_maintenance(&repo, git()),
        AutoMaintenance::Run(_)
    ));

    repo.config()
        .unwrap()
        .set_bool("maintenance.auto", false)
        .unwrap();
    assert!(matches!(
        auto_maintenance(&repo, git()),
        AutoMaintenance::Off
    ));
}

#[test]
fn an_unreadable_maintenance_auto_runs_nothing() {
    let (_dir, repo) = common::init_repo();
    repo.config()
        .unwrap()
        .set_str("maintenance.auto", "sometimes")
        .unwrap();
    assert!(matches!(
        auto_maintenance(&repo, git()),
        AutoMaintenance::Off
    ));
}

#[test]
fn without_git_nothing_runs() {
    let (_dir, repo) = common::init_repo();
    unset_auto(&repo);
    assert!(matches!(
        auto_maintenance(&repo, None),
        AutoMaintenance::GitMissing
    ));
}

#[test]
fn the_command_repacks_as_git_would() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    unset_auto(&repo);
    repo.config()
        .unwrap()
        .set_i32("gc.autoPackLimit", 2)
        .unwrap();
    let packs = || {
        std::fs::read_dir(dir.path().join(".git/objects/pack"))
            .unwrap()
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "pack"))
            .count()
    };
    for round in 0..3 {
        common::write_file(dir.path(), "file.txt", &format!("{round}\n"));
        common::commit_all(&repo, &format!("commit {round}"));
        common::git_ok(dir.path(), &["repack", "-q"]);
    }
    assert_eq!(packs(), 3);

    let git = git_core::process::find_program("git");
    let AutoMaintenance::Run(spec) = auto_maintenance(&repo, git) else {
        panic!("maintenance should run");
    };
    let status = test_support::git_command(dir.path())
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .status()
        .unwrap();

    assert!(status.success());
    assert!(packs() < 3, "{} packs", packs());
}
