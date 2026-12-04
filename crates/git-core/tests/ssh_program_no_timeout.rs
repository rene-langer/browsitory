//! #1264: with libgit2's server timeout off (0, libgit2's own default), reads and writes of the
//! SSH program wait as long as it takes. Its own binary: the server timeout is process-wide.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;

use git_core::remote::{fetch_remote, CredentialProvider, TransferProgress, TransferReporter};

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

#[test]
fn without_a_server_timeout_the_program_is_never_cut_short() {
    if !test_support::require_tool("git") {
        return;
    }
    let scratch = tempfile::TempDir::new().unwrap();
    let fake = scratch.path().join("slow-ssh");
    std::fs::write(
        &fake,
        "#!/bin/sh\n\
         sleep 0.2\n\
         eval \"last=\\${$#}\"\n\
         eval \"set -- $last\"\n\
         service=$1\n\
         shift\n\
         exec git \"${service#git-}\" \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (source_dir, source) = common::init_repo();
    common::write_file(source_dir.path(), "README.md", "hello\n");
    common::commit_all(&source, "initial commit");
    let head = common::head_id(&source);
    let branch = source.head().unwrap().shorthand().unwrap().to_string();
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

    git_core::repo::configure_libgit2();
    let program = fake.display().to_string();
    assert!(git_core::ssh_program::set_program_source(move || Ok(Some(
        program.clone()
    ))));
    // SAFETY: the binary's only test; no other thread uses libgit2 now.
    unsafe { git2::opts::set_server_timeout_in_milliseconds(0) }.unwrap();

    fetch_remote(
        &repo,
        "origin",
        None,
        "fetch-1".to_string(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap();

    let fetched = repo
        .find_reference(&format!("refs/remotes/origin/{branch}"))
        .unwrap();
    assert_eq!(fetched.target(), Some(head));
}
