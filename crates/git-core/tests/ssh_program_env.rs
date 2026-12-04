//! #1264: `GIT_SSH_COMMAND` and `GIT_SSH` never run, with or without an SSH program set, and the
//! program never sees the variables that pin git to one repository. One test in its own binary,
//! because it sets the process environment.
#![cfg(unix)]

mod common;

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use git_core::remote::{fetch_remote, CredentialProvider, TransferProgress, TransferReporter};

thread_local! {
    static PROGRAM: RefCell<Option<String>> = const { RefCell::new(None) };
}

struct NoCredentials;

impl CredentialProvider for NoCredentials {
    fn credential(
        &mut self,
        _url: &str,
        _username: Option<&str>,
        _allowed: git2::CredentialType,
    ) -> Result<git2::Cred, git2::Error> {
        Err(git2::Error::from_str("no credentials"))
    }
}

struct Quiet;

impl TransferReporter for Quiet {
    fn report(&mut self, _event: TransferProgress) {}
}

fn write_script(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn git_ssh_command_and_git_ssh_never_run_and_the_program_sees_no_git_dir() {
    if !test_support::require_tool("git") {
        return;
    }
    let scratch = tempfile::TempDir::new().unwrap();
    let marker = scratch.path().join("env-command-ran");
    let env_command = scratch.path().join("env-ssh");
    write_script(
        &env_command,
        &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    );
    let seen = scratch.path().join("seen");
    let fake = scratch.path().join("fake-ssh");
    write_script(
        &fake,
        &format!(
            "#!/bin/sh\n\
             printf '%s|%s|%s|%s\\n' \"${{GIT_DIR-unset}}\" \"${{GIT_WORK_TREE-unset}}\" \
             \"${{GIT_INDEX_FILE-unset}}\" \"${{GIT_PREFIX-unset}}\" > '{seen}'\n\
             eval \"last=\\${{$#}}\"\n\
             eval \"set -- $last\"\n\
             service=$1\n\
             shift\n\
             exec git \"${{service#git-}}\" \"$@\"\n",
            seen = seen.display()
        ),
    );
    let (source_dir, source) = common::init_repo();
    common::write_file(source_dir.path(), "README.md", "hello\n");
    common::commit_all(&source, "initial commit");
    let bare = tempfile::TempDir::new().unwrap();
    common::git_ok(
        bare.path(),
        &[
            "clone",
            "--bare",
            "-q",
            source_dir.path().to_str().unwrap(),
            ".",
        ],
    );
    let (_dir, repo) = common::init_repo();
    let url = format!("ssh://example.test{}", bare.path().display());
    repo.remote("origin", &url).unwrap();
    repo.remote("closed", "ssh://git@127.0.0.1:1/repo.git")
        .unwrap();

    git_core::repo::configure_libgit2();
    assert!(git_core::ssh_program::set_program_source(|| Ok(
        PROGRAM.with(|p| p.borrow().clone())
    )));
    let command = env_command.display().to_string();
    std::env::set_var("GIT_SSH_COMMAND", &command);
    std::env::set_var("GIT_SSH", &command);
    std::env::set_var("GIT_DIR", scratch.path().join("no-such-git-dir"));
    std::env::set_var("GIT_WORK_TREE", scratch.path());
    std::env::set_var("GIT_INDEX_FILE", scratch.path().join("no-such-index"));
    std::env::set_var("GIT_PREFIX", "sub/");

    // Built-in transport: it fails to connect, without running anything.
    let _ = fetch_remote(
        &repo,
        "closed",
        None,
        "fetch-1".to_string(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap_err();
    assert!(!marker.exists(), "an environment SSH command ran");

    // The program from Preferences runs, and only it.
    PROGRAM.with(|p| *p.borrow_mut() = Some(fake.display().to_string()));
    fetch_remote(
        &repo,
        "origin",
        None,
        "fetch-2".to_string(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();
    assert!(!marker.exists(), "an environment SSH command ran");
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "unset|unset|unset|unset\n"
    );
}
