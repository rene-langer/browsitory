//! #1264: SSH remotes go through the SSH program set in Preferences, else through libgit2's
//! built-in transport. The program comes from `ssh_program::set_program_source`; here the source
//! reads a per-thread value, since every transfer below runs on its test's own thread.

mod common;

use std::cell::RefCell;
use std::sync::Once;

use git_core::remote::{
    fetch_remote, CredentialProvider, RemoteError, TransferProgress, TransferReporter,
};

thread_local! {
    static PROGRAM: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn use_program(program: Option<&str>) {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        git_core::repo::configure_libgit2();
        assert!(git_core::ssh_program::set_program_source(|| Ok(
            PROGRAM.with(|p| p.borrow().clone())
        )));
    });
    PROGRAM.with(|p| *p.borrow_mut() = program.map(str::to_string));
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

fn fetch(repo: &git2::Repository, remote: &str) -> Result<(), RemoteError> {
    fetch_remote(
        repo,
        remote,
        None,
        "fetch-1".to_string(),
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
}

/// libgit2's message of a transfer that failed with a git error.
fn git_message(error: &RemoteError) -> &str {
    match error {
        RemoteError::Git(error) => error.message(),
        other => panic!("expected a git error, got {other:?}"),
    }
}

#[test]
fn without_a_program_ssh_remotes_keep_the_built_in_transport() {
    use_program(None);
    let (_dir, repo) = common::init_repo();
    repo.remote("origin", "ssh://git@127.0.0.1:1/repo.git")
        .unwrap();
    // libssh2's own socket connect, refused: unreachable, as before #1264.
    match fetch(&repo, "origin") {
        Err(RemoteError::Unreachable(error)) => {
            assert!(
                error.message().starts_with("failed to connect to"),
                "{error}"
            )
        }
        other => panic!("expected the built-in transport's connect failure, got {other:?}"),
    }
}

#[test]
fn a_program_that_is_gone_fails_the_transfer_instead_of_falling_back() {
    use_program(Some("/no/such/dir/browsitory-ssh"));
    let (_dir, repo) = common::init_repo();
    repo.remote("origin", "ssh://git@127.0.0.1:1/repo.git")
        .unwrap();
    let error = fetch(&repo, "origin").unwrap_err();
    assert_eq!(
        git_message(&error),
        "Couldn't find the SSH program '/no/such/dir/browsitory-ssh'. Use an absolute path, or \
         the name of a program on PATH. Change it in Preferences → External tools → SSH program."
    );
}

#[test]
fn a_second_program_source_is_refused() {
    use_program(None);
    assert!(!git_core::ssh_program::set_program_source(|| Err(
        "unreadable".to_string()
    )));
}

#[test]
fn the_real_ssh_program_reports_its_own_failure() {
    if !test_support::require_tool("ssh") {
        return;
    }
    use_program(Some("ssh"));
    let (_dir, repo) = common::init_repo();
    repo.remote("origin", "ssh://git@127.0.0.1:1/repo.git")
        .unwrap();
    let error = fetch(&repo, "origin").unwrap_err();
    let message = git_message(&error);
    assert!(
        message.starts_with("The SSH program ") && message.contains(" exited with code 255: "),
        "{message}"
    );
}

#[cfg(unix)]
mod fake {
    use super::*;
    use git_core::clone::{clone_repo, CloneOptions};
    use git_core::remote::{fetch_remote_as, push_current_branch, TransferOperation};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use tempfile::TempDir;

    /// A stand-in SSH program: records its arguments (one per line) and `SSH_ASKPASS_REQUIRE`,
    /// then runs the remote command (`git-upload-pack '<path>'`) locally as `git upload-pack`.
    pub struct Fake {
        pub dir: TempDir,
    }

    impl Fake {
        pub fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let script = format!(
                "#!/bin/sh\n\
                 for a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{dir}/args'\n\
                 printf '%s\\n' \"${{SSH_ASKPASS_REQUIRE-unset}}\" > '{dir}/askpass'\n\
                 eval \"last=\\${{$#}}\"\n\
                 eval \"set -- $last\"\n\
                 service=$1\n\
                 shift\n\
                 exec git \"${{service#git-}}\" \"$@\"\n",
                dir = dir.path().display()
            );
            write_script(&dir.path().join("fake-ssh"), &script);
            Self { dir }
        }

        pub fn program(&self) -> String {
            self.dir.path().join("fake-ssh").display().to_string()
        }

        pub fn args(&self) -> Vec<String> {
            std::fs::read_to_string(self.dir.path().join("args"))
                .expect("the fake SSH program ran")
                .lines()
                .map(str::to_string)
                .collect()
        }

        pub fn askpass(&self) -> String {
            std::fs::read_to_string(self.dir.path().join("askpass"))
                .unwrap()
                .trim()
                .to_string()
        }
    }

    pub fn write_script(path: &Path, body: &str) {
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A bare remote with one commit, the commit and the branch it is on.
    fn bare_remote() -> (TempDir, git2::Oid, String) {
        let (source_dir, source) = common::init_repo();
        common::write_file(source_dir.path(), "README.md", "hello\n");
        common::commit_all(&source, "initial commit");
        let head = common::head_id(&source);
        let branch = source.head().unwrap().shorthand().unwrap().to_string();
        let bare = TempDir::new().unwrap();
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
        (bare, head, branch)
    }

    fn tracking(repo: &git2::Repository, branch: &str) -> Option<git2::Oid> {
        repo.find_reference(&format!("refs/remotes/origin/{branch}"))
            .unwrap()
            .target()
    }

    #[test]
    fn fetch_runs_the_program_with_the_remotes_user_host_port_and_path() {
        if !test_support::require_tool("git") {
            return;
        }
        let fake = Fake::new();
        use_program(Some(&fake.program()));
        let (bare, head, branch) = bare_remote();
        let (_dir, repo) = common::init_repo();
        let url = format!("ssh://alice@example.test:2222{}", bare.path().display());
        repo.remote("origin", &url).unwrap();

        fetch(&repo, "origin").unwrap();

        assert_eq!(tracking(&repo, &branch), Some(head));
        assert_eq!(
            fake.args(),
            [
                "-p".to_string(),
                "2222".to_string(),
                "alice@example.test".to_string(),
                format!("git-upload-pack '{}'", bare.path().display()),
            ]
        );
        assert_eq!(fake.askpass(), "unset");
    }

    #[test]
    fn push_runs_receive_pack_through_the_program() {
        if !test_support::require_tool("git") {
            return;
        }
        let fake = Fake::new();
        use_program(Some(&fake.program()));
        let bare = TempDir::new().unwrap();
        git2::Repository::init_bare(bare.path()).unwrap();
        let (dir, repo) = common::init_repo();
        let url = format!("ssh://example.test{}", bare.path().display());
        repo.remote("origin", &url).unwrap();
        common::write_file(dir.path(), "new.txt", "new\n");
        common::commit_all(&repo, "a new branch");
        let head = common::head_id(&repo);
        let branch = repo.head().unwrap().shorthand().unwrap().to_string();

        push_current_branch(
            &repo,
            "origin",
            true,
            &mut NoCredentials,
            &mut Quiet,
            &|| false,
        )
        .unwrap();

        let remote = git2::Repository::open_bare(bare.path()).unwrap();
        let pushed = remote
            .find_reference(&format!("refs/heads/{branch}"))
            .unwrap();
        assert_eq!(pushed.target(), Some(head));
        assert_eq!(
            fake.args().last().unwrap(),
            &format!("git-receive-pack '{}'", bare.path().display())
        );
    }

    #[test]
    fn clone_of_an_scp_like_url_runs_the_program() {
        if !test_support::require_tool("git") {
            return;
        }
        let fake = Fake::new();
        use_program(Some(&fake.program()));
        let (bare, head, _) = bare_remote();
        let target = TempDir::new().unwrap();
        let dest = target.path().join("clone");
        let options = CloneOptions {
            url: format!("git@example.test:{}", bare.path().display()),
            dest: dest.clone(),
            branch: None,
            recurse_submodules: false,
            depth: None,
            single_branch: false,
        };

        clone_repo(&options, &mut NoCredentials, &mut Quiet, &|| false).unwrap();

        let cloned = git2::Repository::open(&dest).unwrap();
        assert_eq!(common::head_id(&cloned), head);
        assert_eq!(
            fake.args(),
            [
                "git@example.test".to_string(),
                format!("git-upload-pack '{}'", bare.path().display()),
            ]
        );
    }

    #[test]
    fn a_background_fetch_never_lets_the_program_ask_anything() {
        if !test_support::require_tool("git") {
            return;
        }
        let fake = Fake::new();
        use_program(Some(&fake.program()));
        let (bare, head, branch) = bare_remote();
        let (_dir, repo) = common::init_repo();
        let url = format!("ssh://example.test{}", bare.path().display());
        repo.remote("origin", &url).unwrap();

        fetch_remote_as(
            TransferOperation::BackgroundFetch,
            &repo,
            "origin",
            None,
            "fetch-1",
            &mut NoCredentials,
            &mut Quiet,
            &|| false,
        )
        .unwrap();

        assert_eq!(tracking(&repo, &branch), Some(head));
        assert_eq!(fake.args()[..2], ["-o", "BatchMode=yes"]);
        assert_eq!(fake.askpass(), "never");

        // The next fetch on the thread is the user's again.
        fetch(&repo, "origin").unwrap();
        assert_eq!(fake.args()[0], "example.test");
        assert_eq!(fake.askpass(), "unset");
    }

    #[test]
    fn core_ssh_command_never_runs_from_the_repository_or_the_users_config() {
        if !test_support::require_tool("git") {
            return;
        }
        let fake = Fake::new();
        use_program(Some(&fake.program()));
        let (bare, _, _) = bare_remote();
        let (_dir, repo) = common::init_repo();
        let marker = fake.dir.path().join("ssh-command-ran");
        let ssh_command = fake.dir.path().join("ssh-command");
        write_script(
            &ssh_command,
            &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
        );
        let command = ssh_command.display().to_string();
        repo.config()
            .unwrap()
            .set_str("core.sshCommand", &command)
            .unwrap();
        common::user_config(&repo)
            .set_str("core.sshCommand", &command)
            .unwrap();
        let url = format!("ssh://example.test{}", bare.path().display());
        repo.remote("origin", &url).unwrap();

        fetch(&repo, "origin").unwrap();

        assert!(!marker.exists(), "core.sshCommand ran");
        assert_eq!(fake.args()[0], "example.test");
    }

    #[test]
    fn a_failing_program_fails_the_transfer_with_its_last_lines() {
        let fake = Fake::new();
        let failing = fake.dir.path().join("failing-ssh");
        write_script(
            &failing,
            "#!/bin/sh\necho 'git@example.test: Permission denied (publickey).' >&2\nexit 255\n",
        );
        use_program(Some(failing.to_str().unwrap()));
        let (_dir, repo) = common::init_repo();
        repo.remote("origin", "ssh://git@example.test/repo.git")
            .unwrap();

        let error = fetch(&repo, "origin").unwrap_err();

        assert_eq!(
            git_message(&error),
            format!(
                "The SSH program {} exited with code 255: git@example.test: Permission denied \
                 (publickey).",
                failing.display()
            )
        );
    }

    #[test]
    fn a_remote_url_that_looks_like_an_option_runs_nothing() {
        let fake = Fake::new();
        use_program(Some(&fake.program()));
        let (_dir, repo) = common::init_repo();
        repo.remote("origin", "ssh://-oProxyCommand=touch%20x/repo.git")
            .unwrap();

        let error = fetch(&repo, "origin").unwrap_err();

        assert!(
            git_message(&error).contains("looks like an option"),
            "{error}"
        );
        assert!(!fake.dir.path().join("args").exists());
    }
}
