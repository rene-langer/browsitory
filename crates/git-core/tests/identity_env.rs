//! `GIT_AUTHOR_*`, `GIT_COMMITTER_*` and `EMAIL` in the identity of a commit (#1324), compared
//! with the git CLI. The variables are this process's own, so this binary holds a single test
//! that sets them one case after the other.

mod common;

use common::{commit_all, init_repo, write_file};
use git_core::hooks::HookOptions;

const VARIABLES: [&str; 5] = [
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "EMAIL",
];

/// Author and committer, `name <email>` each.
type Idents = (String, String);

fn ident(signature: &git2::Signature<'_>) -> String {
    format!(
        "{} <{}>",
        String::from_utf8_lossy(signature.name_bytes()),
        String::from_utf8_lossy(signature.email_bytes())
    )
}

/// Commits with Browsitory and with git under `env` (and `settings`, an empty value removing
/// the key); both identities of each, Browsitory's `None` when it refused.
fn both(settings: &[(&str, &str)], env: &[(&str, &str)]) -> (Option<Idents>, Option<Idents>) {
    let (dir, mut repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base");
    let mut config = repo
        .config()
        .unwrap()
        .open_level(git2::ConfigLevel::Local)
        .unwrap();
    for (key, value) in settings {
        if value.is_empty() {
            let _ = config.remove(key);
        } else {
            config.set_str(key, value).unwrap();
        }
    }
    for name in VARIABLES {
        std::env::remove_var(name);
    }
    for (name, value) in env {
        std::env::set_var(name, value);
    }
    let ours = git_core::commit::commit_with_options(
        &mut repo,
        "ours",
        common::allow_empty(),
        HookOptions::default(),
    );
    for name in VARIABLES {
        std::env::remove_var(name);
    }
    let ours = ours.ok().map(|id| {
        let commit = repo.find_commit(git2::Oid::from_str(&id).unwrap()).unwrap();
        let idents = (ident(&commit.author()), ident(&commit.committer()));
        idents
    });
    let mut command = test_support::git_command(dir.path());
    command.args(["commit", "--allow-empty", "-q", "-m", "git"]);
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command.output().unwrap();
    let theirs = output.status.success().then(|| {
        let log = test_support::git(dir.path(), &["log", "-1", "--format=%an <%ae>%n%cn <%ce>"]);
        let text = String::from_utf8(log.stdout).unwrap();
        let (author, committer) = text.trim_end().split_once('\n').unwrap();
        (author.to_string(), committer.to_string())
    });
    (ours, theirs)
}

fn pair(author: &str, committer: &str) -> Option<Idents> {
    Some((author.to_string(), committer.to_string()))
}

#[test]
fn environment_variables_take_part_in_the_identity_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    let split = [
        ("user.name", "U"),
        ("user.email", "u@x"),
        ("author.name", "Auth"),
        ("author.email", "a@x"),
        ("committer.name", "Com"),
        ("committer.email", "c@x"),
    ];

    // The variables come before every setting, per field.
    let (ours, git) = both(
        &split,
        &[
            ("GIT_AUTHOR_NAME", "EnvA"),
            ("GIT_COMMITTER_EMAIL", "envc@x"),
        ],
    );
    assert_eq!(ours, pair("EnvA <a@x>", "Com <envc@x>"));
    assert_eq!(ours, git);

    // An empty email variable is an empty email in git, which libgit2 can't write: refused.
    let (ours, git) = both(&split, &[("GIT_AUTHOR_EMAIL", "")]);
    assert_eq!(ours, None);
    assert_eq!(git, pair("Auth <>", "Com <c@x>"));

    // An empty name variable is refused.
    let (ours, git) = both(&split, &[("GIT_COMMITTER_NAME", "")]);
    assert_eq!(ours, None);
    assert_eq!(git, None);

    // Without any email setting, `EMAIL` gives the email.
    let no_email = [
        ("user.name", "U"),
        ("user.email", ""),
        ("author.email", ""),
        ("committer.email", ""),
    ];
    let (ours, git) = both(&no_email, &[("EMAIL", "e@x")]);
    assert_eq!(ours, pair("U <e@x>", "U <e@x>"));
    assert_eq!(ours, git);

    // With `user.useConfigOnly`, it doesn't.
    let mut config_only = no_email.to_vec();
    config_only.push(("user.useConfigOnly", "true"));
    let (ours, git) = both(&config_only, &[("EMAIL", "e@x")]);
    assert_eq!(ours, None);
    assert_eq!(git, None);

    // With an email setting for another role, `EMAIL` isn't read either: git writes an empty
    // committer email, Browsitory refuses.
    let (ours, git) = both(
        &[
            ("user.name", "U"),
            ("user.email", ""),
            ("author.email", "a@x"),
        ],
        &[("EMAIL", "e@x")],
    );
    assert_eq!(ours, None);
    assert_eq!(git, pair("U <a@x>", "U <>"));

    // An empty `EMAIL` gives none (git would guess one from the system).
    let (ours, _) = both(&no_email, &[("EMAIL", "")]);
    assert_eq!(ours, None);

    // A `user.useConfigOnly` that isn't a boolean is refused, as git refuses it.
    let mut bad_bool = no_email.to_vec();
    bad_bool.push(("user.useConfigOnly", "maybe"));
    let (ours, git) = both(&bad_bool, &[("EMAIL", "e@x")]);
    assert_eq!(ours, None);
    assert_eq!(git, None);
}
