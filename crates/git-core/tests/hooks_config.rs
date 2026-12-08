//! Hooks defined in git config (#1402): `hook.<name>.command` runs on each `hook.<name>.event`,
//! in the order git reads the events, before the hooks-folder hook; `hook.<name>.enabled` and
//! `hook.<event>.enabled` turn configured hooks off. Each case is compared with `git hook run`,
//! `git commit` or `git push` (git 2.54 and later run these hooks).
#![cfg(unix)]
mod common;

use std::path::Path;
use std::time::Duration;

use git_core::commit::{commit, CommitError};
use git_core::hooks::{
    hooks_dir, installed_hooks, run_hook, HookError, HookInvocation, HookOptions, HookOutcome,
    SKIPPABLE_COMMIT_HOOKS,
};

fn git_ok(dir: &Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// Appends `lines` to the repository's own config file, so a section can come again later.
fn append_config(repo: &git2::Repository, lines: &str) {
    let path = repo.path().join("config");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(lines);
    std::fs::write(&path, text).unwrap();
}

/// A repository with configured `pre-commit` hooks `one` (fails, echoes its arguments) and
/// `two`, and a hooks-folder `pre-commit` that echoes `FOLDER`.
fn hooked() -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = common::init_repo();
    append_config(
        &repo,
        "[hook \"one\"]\n\
         \tcommand = \"echo ONE \\\"$@\\\"; false\"\n\
         \tevent = pre-commit\n\
         [hook \"two\"]\n\
         \tcommand = echo TWO\n\
         \tevent = pre-commit\n",
    );
    common::install_hook(&hooks_dir(&repo).unwrap(), "pre-commit", "echo FOLDER");
    (dir, repo)
}

fn ours(repo: &git2::Repository, name: &str, args: &[&str], stdin: Option<&[u8]>) -> HookOutcome {
    run_hook(
        repo,
        &HookInvocation {
            name,
            args,
            stdin,
            env: &[],
        },
        &|| false,
        Duration::from_secs(60),
    )
    .unwrap()
}

/// `git hook run <name> -- <args>` in `dir`: whether it succeeded, and what it printed (git
/// sends the hooks' output to stderr).
fn gits(dir: &Path, name: &str, args: &[&str], stdin: Option<&Path>) -> (bool, String) {
    let mut command = test_support::git_command(dir);
    command.args(["hook", "run"]);
    if let Some(stdin) = stdin {
        command.arg(format!("--to-stdin={}", stdin.display()));
    }
    let output = command.arg(name).arg("--").args(args).output().unwrap();
    let mut text = String::from_utf8(output.stdout).unwrap();
    text.push_str(&String::from_utf8(output.stderr).unwrap());
    (output.status.success(), text)
}

fn ran(outcome: HookOutcome) -> (bool, String) {
    match outcome {
        HookOutcome::Ran(run) => (run.success, run.output),
        other => panic!("expected the hooks to run, got {other:?}"),
    }
}

#[test]
fn configured_hooks_run_in_git_s_order_before_the_folder_hook() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = hooked();
    let expected = (false, "ONE a b\nTWO a b\nFOLDER\n".to_string());
    assert_eq!(ran(ours(&repo, "pre-commit", &["a", "b"], None)), expected);
    assert_eq!(gits(dir.path(), "pre-commit", &["a", "b"], None), expected);

    // An event read again later moves its hook to that place.
    append_config(&repo, "[hook \"one\"]\n\tevent = pre-commit\n");
    let expected = (false, "TWO\nONE\nFOLDER\n".to_string());
    assert_eq!(ran(ours(&repo, "pre-commit", &[], None)), expected);
    assert_eq!(gits(dir.path(), "pre-commit", &[], None), expected);
}

#[test]
fn the_user_s_hooks_run_before_the_repository_s() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    let user = repo.path().join("user.gitconfig");
    std::fs::write(
        &user,
        "[hook \"mine\"]\n\tcommand = echo USER\n\tevent = pre-commit\n",
    )
    .unwrap();
    common::user_config(&repo);
    append_config(
        &repo,
        "[hook \"local\"]\n\tcommand = echo LOCAL\n\tevent = pre-commit\n",
    );
    let expected = (true, "USER\nLOCAL\n".to_string());
    assert_eq!(ran(ours(&repo, "pre-commit", &[], None)), expected);
    let output = test_support::git_command(dir.path())
        .env("GIT_CONFIG_GLOBAL", &user)
        .args(["hook", "run", "pre-commit"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stderr).unwrap(), expected.1);
}

#[test]
fn the_enabled_switches_turn_configured_hooks_off_as_git_does() {
    if !test_support::require_tool("git") {
        return;
    }
    for (setting, expected) in [
        (
            "[hook \"one\"]\n\tenabled = false\n",
            (true, "TWO\nFOLDER\n"),
        ),
        ("[hook \"one\"]\n\tenabled = OFF\n", (true, "TWO\nFOLDER\n")),
        // Not a boolean: git leaves the hook as it was.
        (
            "[hook \"one\"]\n\tenabled = maybe\n",
            (false, "ONE\nTWO\nFOLDER\n"),
        ),
        // Off, then on again.
        (
            "[hook \"one\"]\n\tenabled = no\n\tenabled = yes\n",
            (false, "ONE\nTWO\nFOLDER\n"),
        ),
        // The event's switch turns off its configured hooks, not the folder's.
        (
            "[hook \"pre-commit\"]\n\tenabled = false\n",
            (true, "FOLDER\n"),
        ),
        // An empty event clears the hook's events.
        ("[hook \"one\"]\n\tevent =\n", (true, "TWO\nFOLDER\n")),
    ] {
        let (dir, repo) = hooked();
        append_config(&repo, setting);
        let expected = (expected.0, expected.1.to_string());
        assert_eq!(
            ran(ours(&repo, "pre-commit", &[], None)),
            expected,
            "{setting}"
        );
        assert_eq!(
            gits(dir.path(), "pre-commit", &[], None),
            expected,
            "{setting}"
        );
    }
}

#[test]
fn a_configured_hook_gets_the_arguments_after_its_command_and_the_input() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = common::init_repo();
    // git runs `sh -c '<command> "$@"' '<command>' <args>…`: the arguments go to `:` here.
    append_config(
        &repo,
        "[hook \"show\"]\n\
         \tcommand = \"printf '<%s>' \\\"$@\\\"; echo; pwd; cat; :\"\n\
         \tevent = pre-push\n",
    );
    let input = b"refs/heads/main 1 refs/heads/main 2\n";
    let file = repo.path().join("push-input");
    std::fs::write(&file, input).unwrap();
    let args = ["origin", "https://example.com/r.git"];
    let theirs = gits(dir.path(), "pre-push", &args, Some(&file));
    assert_eq!(ran(ours(&repo, "pre-push", &args, Some(input))), theirs);
    assert!(theirs
        .1
        .starts_with("<origin><https://example.com/r.git>\n"));
}

#[test]
fn an_event_without_a_command_stops_every_hook_with_git_s_error() {
    if !test_support::require_tool("git") {
        return;
    }
    let message = "'hook.three.command' must be configured or 'hook.three.event' must be \
                   removed; aborting.";
    // For any event: here `commit-msg`, which `three` isn't even set for.
    let (dir, repo) = hooked();
    append_config(&repo, "[hook \"three\"]\n\tevent = post-commit\n");
    let error = run_hook(
        &repo,
        &HookInvocation {
            name: "commit-msg",
            args: &[],
            stdin: None,
            env: &[],
        },
        &|| false,
        Duration::from_secs(60),
    )
    .unwrap_err();
    assert!(
        matches!(&error, HookError::Spawn { message: m, .. } if m == message),
        "{error}"
    );
    let (success, output) = gits(dir.path(), "commit-msg", &[], None);
    assert!(!success);
    assert!(output.contains(message), "{output}");

    // A disabled hook without a command is only warned about.
    append_config(&repo, "[hook \"three\"]\n\tenabled = false\n");
    let expected = (false, "ONE\nTWO\nFOLDER\n".to_string());
    assert_eq!(ran(ours(&repo, "pre-commit", &[], None)), expected);
    let (success, output) = gits(dir.path(), "pre-commit", &[], None);
    assert_eq!(success, expected.0);
    assert!(output.ends_with(&expected.1), "{output}");
}

#[test]
fn an_event_name_used_as_a_hook_s_name_is_git_s_error() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = hooked();
    append_config(
        &repo,
        "[hook \"post-commit\"]\n\tcommand = echo X\n\tevent = pre-commit\n",
    );
    let message = "hook friendly-name 'post-commit' collides with a known event name; please \
                   choose a different friendly-name";
    let error = run_hook(
        &repo,
        &HookInvocation {
            name: "pre-commit",
            args: &[],
            stdin: None,
            env: &[],
        },
        &|| false,
        Duration::from_secs(60),
    )
    .unwrap_err();
    assert!(
        matches!(&error, HookError::Spawn { message: m, .. } if m == message),
        "{error}"
    );
    let (success, output) = gits(dir.path(), "pre-commit", &[], None);
    assert!(!success);
    assert!(output.contains(message), "{output}");
}

#[test]
fn a_failing_configured_pre_commit_blocks_the_commit_as_git_commit_does() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = common::init_repo();
    git_ok(
        dir.path(),
        &[
            "config",
            "hook.lint.command",
            "echo CONFIG-HOOK-RAN; exit 1",
        ],
    );
    git_ok(dir.path(), &["config", "hook.lint.event", "pre-commit"]);
    common::write_file(dir.path(), "a", "a\n");
    git_ok(dir.path(), &["add", "a"]);

    let error = commit(&mut repo, "x", HookOptions::default()).unwrap_err();

    match error {
        CommitError::HookFailed { hook, output } => {
            assert_eq!(hook, "pre-commit");
            assert_eq!(output, "CONFIG-HOOK-RAN\n");
        }
        other => panic!("expected HookFailed, got {other:?}"),
    }
    assert!(repo.head().is_err(), "no commit may be created");
    let output = test_support::git(dir.path(), &["commit", "-qm", "x"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("CONFIG-HOOK-RAN"));
    assert!(repo.head().is_err(), "git made no commit either");
}

#[test]
fn a_configured_commit_msg_hook_counts_as_installed() {
    let (_dir, repo) = common::init_repo();
    append_config(
        &repo,
        "[hook \"spell\"]\n\tcommand = true\n\tevent = commit-msg\n",
    );
    assert_eq!(
        installed_hooks(&repo, &SKIPPABLE_COMMIT_HOOKS),
        vec!["commit-msg".to_string()]
    );
    assert_eq!(
        git_core::repo::head_info(&repo).unwrap().commit_hooks,
        vec!["commit-msg".to_string()]
    );
    append_config(&repo, "[hook \"commit-msg\"]\n\tenabled = false\n");
    assert!(installed_hooks(&repo, &SKIPPABLE_COMMIT_HOOKS).is_empty());
}

#[test]
fn a_failing_configured_pre_push_blocks_the_push() {
    let (dir, repo) = common::init_repo();
    repo.set_head("refs/heads/main").unwrap();
    common::write_file(dir.path(), "a.txt", "a");
    common::commit_all(&repo, "first");
    let remote = tempfile::TempDir::new().unwrap();
    git2::Repository::init_bare(remote.path()).unwrap();
    repo.remote("origin", remote.path().to_str().unwrap())
        .unwrap();
    append_config(
        &repo,
        "[hook \"tests\"]\n\tcommand = \"cat >/dev/null; echo 'tests failed' >&2; false\"\n\
         \tevent = pre-push\n",
    );

    struct NoCredentials;
    impl git_core::remote::CredentialProvider for NoCredentials {
        fn credential(
            &mut self,
            _: &str,
            _: Option<&str>,
            _: git2::CredentialType,
        ) -> Result<git2::Cred, git2::Error> {
            Err(git2::Error::from_str("no credentials for a local remote"))
        }
    }
    struct Quiet;
    impl git_core::remote::TransferReporter for Quiet {
        fn report(&mut self, _: git_core::remote::TransferProgress) {}
    }
    let error = git_core::remote::push_current_branch(
        &repo,
        "origin",
        false,
        &mut NoCredentials,
        &mut Quiet,
        &|| false,
    )
    .unwrap_err();

    match &error {
        git_core::remote::RemoteError::HookFailed { hook, output } => {
            assert_eq!(hook, "pre-push");
            assert_eq!(output, "tests failed\n");
        }
        other => panic!("expected HookFailed, got {other:?}"),
    }
    let remote = git2::Repository::open_bare(remote.path()).unwrap();
    assert!(remote.refname_to_id("refs/heads/main").is_err());
}

/// The hooks' output is joined and only its last `OUTPUT_LIMIT` bytes kept, cut where a
/// character starts.
#[test]
fn the_joined_output_keeps_its_last_64_kib() {
    let (_dir, repo) = common::init_repo();
    // 20000 two-byte characters, then 40001 `b`s: the cut falls inside an `é`.
    append_config(
        &repo,
        "[hook \"wide\"]\n\
         \tcommand = \"printf 'é%.0s' $(seq 20000); :\"\n\
         \tevent = pre-commit\n\
         [hook \"narrow\"]\n\
         \tcommand = \"printf '%040001d' 0 | tr 0 b; :\"\n\
         \tevent = pre-commit\n",
    );
    let (success, output) = ran(ours(&repo, "pre-commit", &[], None));
    assert!(success);
    assert_eq!(output.len(), git_core::hooks::OUTPUT_LIMIT - 1);
    assert!(output.starts_with('é'), "{:?}", &output[..10]);
    assert!(output.ends_with(&"b".repeat(40001)));
    assert_eq!(output.matches('é').count(), (65535 - 40001) / 2);
}

/// A configured hook that runs out of time fails the event and ends the run: the hooks-folder
/// hook doesn't start.
#[test]
fn a_configured_hook_that_times_out_ends_the_run() {
    let (_dir, repo) = common::init_repo();
    append_config(
        &repo,
        "[hook \"slow\"]\n\tcommand = sleep 30\n\tevent = pre-commit\n",
    );
    common::install_hook(&hooks_dir(&repo).unwrap(), "pre-commit", "echo FOLDER");
    let outcome = run_hook(
        &repo,
        &HookInvocation {
            name: "pre-commit",
            args: &[],
            stdin: None,
            env: &[],
        },
        &|| false,
        Duration::from_millis(500),
    )
    .unwrap();
    match outcome {
        HookOutcome::Ran(run) => {
            assert!(run.timed_out);
            assert!(!run.success);
            assert!(!run.output.contains("FOLDER"), "{}", run.output);
        }
        other => panic!("expected a run, got {other:?}"),
    }
}
