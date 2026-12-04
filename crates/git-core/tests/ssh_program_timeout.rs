//! #1264: an SSH program that goes silent is stopped after libgit2's server timeout (#1064),
//! and a program setting that can't be read fails the transfer. Its own binary: the server
//! timeout is process-wide, and so is the program source.

mod common;

use std::cell::RefCell;
use std::sync::Once;

use git_core::remote::{
    fetch_remote, CredentialProvider, RemoteError, TransferProgress, TransferReporter,
};

thread_local! {
    static SETTING: RefCell<Result<Option<String>, String>> = const { RefCell::new(Ok(None)) };
}

fn use_setting(setting: Result<Option<String>, String>) {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        git_core::repo::configure_libgit2();
        assert!(git_core::ssh_program::set_program_source(
            || SETTING.with(|s| s.borrow().clone())
        ));
    });
    SETTING.with(|s| *s.borrow_mut() = setting);
}

/// libgit2's message of a transfer that failed with a git error.
fn git_message(error: &RemoteError) -> &str {
    match error {
        RemoteError::Git(error) => error.message(),
        other => panic!("expected a git error, got {other:?}"),
    }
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

fn fetch(repo: &git2::Repository) -> Result<(), RemoteError> {
    fetch_remote(
        repo,
        "origin",
        None,
        "fetch-1".to_string(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
}

#[test]
fn an_unreadable_setting_fails_the_transfer_instead_of_falling_back() {
    use_setting(Err("config.toml: expected a table".to_string()));
    let (_dir, repo) = common::init_repo();
    repo.remote("origin", "ssh://git@127.0.0.1:1/repo.git")
        .unwrap();
    let error = fetch(&repo).unwrap_err();
    assert_eq!(
        git_message(&error),
        "Couldn't read the SSH program setting: config.toml: expected a table"
    );
}

#[cfg(unix)]
#[test]
fn a_silent_program_is_stopped_after_the_server_timeout() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    let dir = tempfile::TempDir::new().unwrap();
    let program = dir.path().join("silent-ssh");
    let pid_file = dir.path().join("pid");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\necho $$ > '{}'\nexec sleep 30\n",
            pid_file.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    use_setting(Ok(Some(program.display().to_string())));
    // SAFETY: the binary's other test transfers nothing over a program.
    unsafe { git2::opts::set_server_timeout_in_milliseconds(300) }.unwrap();
    let (_dir, repo) = common::init_repo();
    repo.remote("origin", "ssh://example.test/repo.git")
        .unwrap();

    let started = Instant::now();
    let error = fetch(&repo).unwrap_err();

    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(
        git_message(&error),
        format!(
            "The SSH program {} sent nothing for 0.3 s and was stopped.",
            program.display()
        )
    );
    let pid: i32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // SAFETY: signal 0 only checks that the process exists; it was reaped, so it doesn't.
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the program still runs");
}
