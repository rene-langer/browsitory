//! `[includeIf "hasconfig:remote.*.url:<pattern>"]` in the user's or the repository's git config
//! (#1358), which libgit2 skips: the identity and the signing settings Browsitory commits with
//! come from the included file when a remote's URL matches, as in git. Each case is compared
//! with the git CLI reading the same files.

mod common;

use std::path::{Path, PathBuf};

use common::{commit_all, init_repo, user_config, write_file};
use git_core::hooks::HookOptions;

/// A repository whose user config (a global-level file, see `user_config`) is `global`, with
/// no `user.email` of its own and `origin` at `url`. `{dir}` in `global` stands for a folder
/// outside the repository holding `files` (name, contents).
fn repo_with(
    global: &str,
    files: &[(&str, &str)],
    url: &str,
) -> (tempfile::TempDir, tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base");
    let includes = tempfile::TempDir::new().unwrap();
    for (name, contents) in files {
        std::fs::write(includes.path().join(name), contents).unwrap();
    }
    let folder = includes.path().to_str().unwrap().replace('\\', "/");
    std::fs::write(
        repo.path().join("user.gitconfig"),
        global.replace("{dir}", &folder),
    )
    .unwrap();
    user_config(&repo);
    let mut local = repo
        .config()
        .unwrap()
        .open_level(git2::ConfigLevel::Local)
        .unwrap();
    local.remove("user.email").unwrap();
    repo.remote("origin", url).unwrap();
    (dir, includes, repo)
}

fn global_file(repo: &git2::Repository) -> PathBuf {
    repo.path().join("user.gitconfig")
}

/// What `git config <key>` prints with the repository's user config as git's global file.
fn git_config(repo: &git2::Repository, key: &str) -> Option<String> {
    let output = test_support::git_command(repo.workdir().unwrap())
        .env("GIT_CONFIG_GLOBAL", global_file(repo))
        .args(["config", key])
        .output()
        .unwrap();
    output.status.success().then(|| {
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end()
            .to_string()
    })
}

/// The author email of a commit Browsitory makes.
fn committed_email(repo: &mut git2::Repository) -> String {
    let id = git_core::commit::commit_with_options(
        repo,
        "ours",
        common::allow_empty(),
        HookOptions::default(),
    )
    .unwrap();
    let commit = repo.find_commit(git2::Oid::from_str(&id).unwrap()).unwrap();
    let email = commit.author().email().unwrap().to_string();
    email
}

/// The author email of a commit the git CLI makes.
fn git_committed_email(dir: &Path, global: &Path) -> String {
    let output = test_support::git_command(dir)
        .env("GIT_CONFIG_GLOBAL", global)
        .args(["commit", "--allow-empty", "-q", "-m", "git"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let log = test_support::git(dir, &["log", "-1", "--format=%ae"]);
    String::from_utf8(log.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

const WORK_INCLUDE: &str = "[user]\n\temail = work@example.com\n";

#[test]
fn a_matching_remote_picks_the_included_identity() {
    if !test_support::require_tool("git") {
        return;
    }
    let global = "[user]\n\temail = me@personal.example\n\
                  [includeIf \"hasconfig:remote.*.url:https://example.com/work/**\"]\n\
                  \tpath = {dir}/work.inc\n";
    let (dir, _includes, mut repo) = repo_with(
        global,
        &[("work.inc", WORK_INCLUDE)],
        "https://example.com/work/team/x.git",
    );
    assert_eq!(committed_email(&mut repo), "work@example.com");
    assert_eq!(
        git_committed_email(dir.path(), &global_file(&repo)),
        "work@example.com"
    );
}

#[test]
fn a_remote_that_does_not_match_keeps_the_identity() {
    if !test_support::require_tool("git") {
        return;
    }
    // `*` doesn't match a `/` (git's `WM_PATHNAME`).
    let global = "[user]\n\temail = me@personal.example\n\
                  [includeIf \"hasconfig:remote.*.url:https://example.com/*\"]\n\
                  \tpath = {dir}/work.inc\n";
    let (dir, _includes, mut repo) = repo_with(
        global,
        &[("work.inc", WORK_INCLUDE)],
        "https://example.com/work/x.git",
    );
    assert_eq!(committed_email(&mut repo), "me@personal.example");
    assert_eq!(
        git_committed_email(dir.path(), &global_file(&repo)),
        "me@personal.example"
    );
}

#[test]
fn a_relative_path_is_read_from_the_including_file_s_folder() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, _includes, repo) = repo_with(
        "[includeIf \"hasconfig:remote.*.url:https://example.com/work/**\"]\n\
         \tpath = work.inc\n",
        &[],
        "https://example.com/work/x.git",
    );
    std::fs::write(repo.path().join("work.inc"), WORK_INCLUDE).unwrap();
    let author = git_core::identity::author(&repo).unwrap();
    assert_eq!(author.email().ok(), Some("work@example.com"));
    assert_eq!(
        git_config(&repo, "user.email").as_deref(),
        Some("work@example.com")
    );
}

#[test]
fn settings_after_the_include_and_in_higher_levels_still_win() {
    if !test_support::require_tool("git") {
        return;
    }
    // The file's own `user.email` comes after the include: it wins, as in git. The include's
    // name is used, the repository's own `user.name` (a higher level) wins over it.
    let global = "[includeIf \"hasconfig:remote.*.url:https://example.com/work/**\"]\n\
                  \tpath = {dir}/work.inc\n\
                  [user]\n\temail = later@personal.example\n";
    let (_dir, _includes, repo) = repo_with(
        global,
        &[(
            "work.inc",
            "[user]\n\temail = work@example.com\n\tname = Work Name\n\
             [author]\n\tname = Work Author\n",
        )],
        "https://example.com/work/x.git",
    );
    let author = git_core::identity::author(&repo).unwrap();
    assert_eq!(author.email().ok(), Some("later@personal.example"));
    assert_eq!(
        git_config(&repo, "user.email").as_deref(),
        Some("later@personal.example")
    );
    assert_eq!(author.name().ok(), Some("Work Author"));
    assert_eq!(
        git_config(&repo, "author.name").as_deref(),
        Some("Work Author")
    );
    let committer = git_core::identity::committer(&repo).unwrap();
    assert_eq!(committer.name().ok(), Some("Test User"));
    assert_eq!(git_config(&repo, "user.name").as_deref(), Some("Test User"));
}

#[test]
fn an_include_in_the_repository_s_own_config_counts_too() {
    if !test_support::require_tool("git") {
        return;
    }
    let (_dir, includes, repo) = repo_with(
        "[user]\n\temail = me@personal.example\n",
        &[("work.inc", WORK_INCLUDE)],
        "https://example.com/work/x.git",
    );
    let mut local = repo
        .config()
        .unwrap()
        .open_level(git2::ConfigLevel::Local)
        .unwrap();
    local
        .set_str(
            "includeIf.hasconfig:remote.*.url:https://example.com/work/**.path",
            includes.path().join("work.inc").to_str().unwrap(),
        )
        .unwrap();
    let author = git_core::identity::author(&repo).unwrap();
    assert_eq!(author.email().ok(), Some("work@example.com"));
    assert_eq!(
        git_config(&repo, "user.email").as_deref(),
        Some("work@example.com")
    );
}

#[test]
fn the_included_file_s_signing_settings_are_used() {
    if !test_support::require_tool("git") {
        return;
    }
    // Included from the user's config, its signing program counts as the user's own.
    let global = "[user]\n\temail = me@personal.example\n\
                  [includeIf \"hasconfig:remote.*.url:git@example.com:work/**\"]\n\
                  \tpath = {dir}/work.inc\n";
    let (_dir, _includes, repo) = repo_with(
        global,
        &[(
            "work.inc",
            "[user]\n\tsigningKey = WORKKEY\n\
             [commit]\n\tgpgSign = true\n\
             [gpg]\n\tprogram = /opt/work/gpg\n",
        )],
        "git@example.com:work/x.git",
    );
    // `init_repo` turns signing off in the repository's own config, which would win.
    repo.config()
        .unwrap()
        .open_level(git2::ConfigLevel::Local)
        .unwrap()
        .remove("commit.gpgSign")
        .unwrap();
    assert_eq!(git_config(&repo, "commit.gpgSign").as_deref(), Some("true"));
    let signing = git_core::signing::signing_config(&repo)
        .unwrap()
        .expect("commit.gpgSign from the include");
    assert_eq!(signing.key.as_deref(), Some("WORKKEY"));
    assert_eq!(signing.program, "/opt/work/gpg");
    assert_eq!(
        git_config(&repo, "user.signingKey").as_deref(),
        Some("WORKKEY")
    );
}

#[test]
fn an_included_file_may_not_set_a_remote_url() {
    if !test_support::require_tool("git") {
        return;
    }
    let global = "[includeIf \"hasconfig:remote.*.url:https://example.com/work/**\"]\n\
                  \tpath = {dir}/work.inc\n";
    let (_dir, _includes, repo) = repo_with(
        global,
        &[(
            "work.inc",
            "[user]\n\temail = work@example.com\n\
             [remote \"other\"]\n\turl = https://example.com/other.git\n",
        )],
        "https://example.com/work/x.git",
    );
    // git refuses every command then; so does the identity.
    assert_eq!(git_config(&repo, "user.email"), None);
    let Err(error) = git_core::identity::author(&repo) else {
        panic!("an identity despite the remote URL in the include");
    };
    assert!(
        error.message().contains("remote URLs cannot be configured"),
        "{error}"
    );
}

#[test]
fn an_include_that_includes_itself_stops_at_git_s_depth_limit() {
    if !test_support::require_tool("git") {
        return;
    }
    let global = "[includeIf \"hasconfig:remote.*.url:https://example.com/work/**\"]\n\
                  \tpath = {dir}/work.inc\n";
    let (_dir, includes, repo) = repo_with(global, &[], "https://example.com/work/x.git");
    let folder = includes.path().to_str().unwrap().replace('\\', "/");
    std::fs::write(
        includes.path().join("work.inc"),
        format!(
            "[user]\n\temail = work@example.com\n\
             [includeIf \"hasconfig:remote.*.url:https://example.com/work/**\"]\n\
             \tpath = {folder}/work.inc\n"
        ),
    )
    .unwrap();
    assert_eq!(git_config(&repo, "user.email"), None);
    let Err(error) = git_core::identity::author(&repo) else {
        panic!("an identity despite the include loop");
    };
    assert!(error.message().contains("maximum include depth"), "{error}");
}

#[test]
fn an_included_file_git_can_t_read_is_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let global = "[user]\n\temail = me@personal.example\n\
                  [includeIf \"hasconfig:remote.*.url:https://example.com/work/**\"]\n\
                  \tpath = {dir}/work.inc\n";
    let (_dir, _includes, repo) = repo_with(
        global,
        &[("work.inc", "[user\n\temail = work@example.com\n")],
        "https://example.com/work/x.git",
    );
    assert_eq!(git_config(&repo, "user.email"), None);
    assert!(git_core::identity::author(&repo).is_err());
}
