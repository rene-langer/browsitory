//! The identity of the commits, tags and sign-offs Browsitory writes (#1324): `author.*` and
//! `committer.*` come before `user.*`, per field, as in git's `ident.c`. Each case is compared
//! with what the git CLI writes in the same repository.

mod common;

use common::{commit_all, init_repo, write_file};
use git_core::commit::CommitError;
use git_core::hooks::HookOptions;

/// `name <email>` of a signature.
fn ident(signature: &git2::Signature<'_>) -> String {
    format!(
        "{} <{}>",
        String::from_utf8_lossy(signature.name_bytes()),
        String::from_utf8_lossy(signature.email_bytes())
    )
}

/// Author and committer of `commit` in `repo`.
fn idents_of(repo: &git2::Repository, commit: &str) -> (String, String) {
    let commit = repo
        .find_commit(git2::Oid::from_str(commit).unwrap())
        .unwrap();
    let idents = (ident(&commit.author()), ident(&commit.committer()));
    idents
}

/// Author and committer of `rev` as the git CLI prints them.
fn git_idents(dir: &std::path::Path, rev: &str) -> (String, String) {
    let output = test_support::git(dir, &["log", "-1", "--format=%an <%ae>%n%cn <%ce>", rev]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let mut lines = text.lines();
    (
        lines.next().unwrap().to_string(),
        lines.next().unwrap().to_string(),
    )
}

/// `git commit --allow-empty -m <message>` in `dir`; its author and committer.
fn git_commit_idents(dir: &std::path::Path, message: &str) -> (String, String) {
    let output = test_support::git(dir, &["commit", "--allow-empty", "-q", "-m", message]);
    assert!(output.status.success(), "{output:?}");
    git_idents(dir, "HEAD")
}

/// A repository with one commit, then `settings` written to its config (an empty value
/// removes the key).
fn repo_with(settings: &[(&str, &str)]) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base");
    configure(&repo, settings);
    (dir, repo)
}

fn configure(repo: &git2::Repository, settings: &[(&str, &str)]) {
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
}

const SPLIT: &[(&str, &str)] = &[
    ("user.name", "U"),
    ("user.email", "u@x"),
    ("author.name", "Auth"),
    ("author.email", "a@x"),
    ("committer.email", "c@x"),
];

fn commit_now(repo: &mut git2::Repository, message: &str) -> Result<String, CommitError> {
    git_core::commit::commit_with_options(
        repo,
        message,
        common::allow_empty(),
        HookOptions::default(),
    )
}

#[test]
fn a_commit_takes_author_and_committer_settings_before_user_ones() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo_with(SPLIT);
    let ours = commit_now(&mut repo, "ours").unwrap();
    let expected = ("Auth <a@x>".to_string(), "U <c@x>".to_string());
    assert_eq!(idents_of(&repo, &ours), expected);
    assert_eq!(git_commit_idents(dir.path(), "git"), expected);
}

#[test]
fn a_commit_with_only_author_and_committer_settings_is_not_refused() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo_with(&[
        ("user.name", ""),
        ("user.email", ""),
        ("author.name", "Auth"),
        ("author.email", "a@x"),
        ("committer.name", "Com"),
        ("committer.email", "c@x"),
    ]);
    let ours = commit_now(&mut repo, "ours").unwrap();
    let expected = ("Auth <a@x>".to_string(), "Com <c@x>".to_string());
    assert_eq!(idents_of(&repo, &ours), expected);
    assert_eq!(git_commit_idents(dir.path(), "git"), expected);
}

#[test]
fn an_empty_author_setting_falls_back_to_the_user_one() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo_with(&[("user.name", "U"), ("user.email", "u@x")]);
    // `config.set_str(key, "")` keeps an empty value, unlike `configure`, which removes it.
    let mut config = repo
        .config()
        .unwrap()
        .open_level(git2::ConfigLevel::Local)
        .unwrap();
    config.set_str("author.name", "").unwrap();
    config.set_str("committer.email", "").unwrap();
    let ours = commit_now(&mut repo, "ours").unwrap();
    let expected = ("U <u@x>".to_string(), "U <u@x>".to_string());
    assert_eq!(idents_of(&repo, &ours), expected);
    assert_eq!(git_commit_idents(dir.path(), "git"), expected);
}

/// git drops leading and trailing "crud" (whitespace, `,:;<>"\'`,
/// `strbuf_addstr_without_crud`). It also drops every `<` and `>` inside, where Browsitory
/// refuses the identity instead, as before (`git_defaults.rs`).
#[test]
fn an_identity_loses_the_characters_git_strips() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo_with(&[
        ("user.name", " 'Bob, Jr.'  "),
        ("user.email", "u@x"),
        ("author.email", "  'x@y'. "),
    ]);
    let ours = commit_now(&mut repo, "ours").unwrap();
    let expected = ("Bob, Jr. <x@y'.>".to_string(), "Bob, Jr. <u@x>".to_string());
    assert_eq!(idents_of(&repo, &ours), expected);
    assert_eq!(git_commit_idents(dir.path(), "git"), expected);
}

/// With an email setting for one role only, git takes no email from anywhere else for the
/// other role and writes an empty one (`ident_default_email`). libgit2 can't write an empty
/// email, so Browsitory refuses as for a missing one (owner decision).
#[test]
fn an_email_set_only_for_the_author_is_refused_where_git_writes_an_empty_committer_email() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo_with(&[
        ("user.name", "U"),
        ("user.email", ""),
        ("author.email", "a@x"),
    ]);
    assert!(matches!(
        commit_now(&mut repo, "ours"),
        Err(CommitError::MissingIdentity)
    ));
    let expected = ("U <a@x>".to_string(), "U <>".to_string());
    assert_eq!(git_commit_idents(dir.path(), "git"), expected);
}

#[test]
fn a_commit_without_a_committer_name_is_still_refused_as_missing_identity() {
    let (_dir, mut repo) = repo_with(&[
        ("user.name", ""),
        ("user.email", ""),
        ("author.name", "Auth"),
        ("author.email", "a@x"),
    ]);
    assert!(matches!(
        commit_now(&mut repo, "ours"),
        Err(CommitError::MissingIdentity)
    ));
}

#[test]
fn an_amend_keeps_the_author_and_takes_the_committer_settings() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(SPLIT);
    let ours =
        git_core::commit::amend_head(&repo, "amended", None, HookOptions::default()).unwrap();
    let expected = (
        "Test User <test@example.com>".to_string(),
        "U <c@x>".to_string(),
    );
    assert_eq!(idents_of(&repo, &ours), expected);
    let output = test_support::git(dir.path(), &["commit", "--amend", "-q", "-m", "git"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(git_idents(dir.path(), "HEAD"), expected);
}

#[test]
fn an_annotated_tag_is_tagged_by_the_committer_identity() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(SPLIT);
    git_core::remote::create_tag(&repo, "ours", Some("ours\n"), None).unwrap();
    let tag = repo
        .find_reference("refs/tags/ours")
        .unwrap()
        .peel_to_tag()
        .unwrap();
    assert_eq!(ident(&tag.tagger().unwrap()), "U <c@x>");
    let output = test_support::git(dir.path(), &["tag", "-a", "git", "-m", "git"]);
    assert!(output.status.success(), "{output:?}");
    let output = test_support::git(
        dir.path(),
        &["tag", "-l", "--format=%(taggername) %(taggeremail)", "git"],
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "U <c@x>");
}

#[test]
fn a_sign_off_names_the_committer_identity() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo) = repo_with(SPLIT);
    let ours = git_core::commit::append_signoff(&repo, "Fix").unwrap();
    assert_eq!(ours, "Fix\n\nSigned-off-by: U <c@x>\n");
    let output = test_support::git(
        dir.path(),
        &["commit", "--allow-empty", "-q", "-s", "-m", "Fix"],
    );
    assert!(output.status.success(), "{output:?}");
    let output = test_support::git(dir.path(), &["log", "-1", "--format=%B"]);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim_end(),
        ours.trim_end()
    );
}

/// A repository with `side` one commit ahead of `main`, by another author; `SPLIT` settings.
fn repo_with_side() -> (tempfile::TempDir, git2::Repository, String) {
    let (dir, repo) = repo_with(&[]);
    let side = side_commit(&dir, &repo);
    configure(&repo, SPLIT);
    (dir, repo, side)
}

fn side_commit(dir: &tempfile::TempDir, repo: &git2::Repository) -> String {
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    write_file(dir.path(), "side.txt", "side\n");
    let mut index = repo.index().unwrap();
    index.add_path(std::path::Path::new("side.txt")).unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let other = git2::Signature::now("Other", "o@x").unwrap();
    let side = repo
        .commit(None, &other, &other, "side", &tree, &[&base])
        .unwrap();
    repo.branch("side", &repo.find_commit(side).unwrap(), false)
        .unwrap();
    // Back to the base tree: `side.txt` stays untracked otherwise.
    std::fs::remove_file(dir.path().join("side.txt")).unwrap();
    repo.index().unwrap().read(true).unwrap();
    side.to_string()
}

#[test]
fn a_cherry_pick_keeps_the_author_and_takes_the_committer_settings() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, side) = repo_with_side();
    let outcome = git_core::pick::cherry_pick(&repo, &side, None, HookOptions::default()).unwrap();
    let git_core::pick::PickOutcome::Committed { commit_id } = outcome else {
        panic!("{outcome:?}");
    };
    let expected = ("Other <o@x>".to_string(), "U <c@x>".to_string());
    assert_eq!(idents_of(&repo, &commit_id), expected);
    test_support::git(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    let output = test_support::git(dir.path(), &["cherry-pick", &side]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(git_idents(dir.path(), "HEAD"), expected);
}

#[test]
fn a_revert_is_authored_by_the_author_identity() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, side) = repo_with_side();
    common::git_ok(dir.path(), &["merge", "-q", "--ff-only", "side"]);
    let outcome = git_core::pick::revert(&repo, &side, None, HookOptions::default()).unwrap();
    let git_core::pick::PickOutcome::Committed { commit_id } = outcome else {
        panic!("{outcome:?}");
    };
    let expected = ("Auth <a@x>".to_string(), "U <c@x>".to_string());
    assert_eq!(idents_of(&repo, &commit_id), expected);
    test_support::git(dir.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    let output = test_support::git(dir.path(), &["revert", "--no-edit", &side]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(git_idents(dir.path(), "HEAD"), expected);
}

#[test]
fn a_rebase_step_takes_the_committer_settings() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, repo, side) = repo_with_side();
    // `main` gets a commit of its own, so `side` really moves.
    write_file(dir.path(), "main.txt", "main\n");
    commit_all(&repo, "main");
    let main = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    common::git_ok(dir.path(), &["switch", "-q", "side"]);
    let plan = vec![git_core::rebase::RebasePlanEntry {
        commit_id: side.clone(),
        action: git_core::rebase::RebaseAction::Pick,
        combined_message: None,
    }];
    git_core::rebase::start_rebase(&repo, &main, plan).unwrap();
    let rebased = repo
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .id()
        .to_string();
    let expected = ("Other <o@x>".to_string(), "U <c@x>".to_string());
    assert_eq!(idents_of(&repo, &rebased), expected);
    common::git_ok(dir.path(), &["reset", "-q", "--hard", &side]);
    common::git_ok(dir.path(), &["rebase", "-q", &main]);
    assert_eq!(git_idents(dir.path(), "HEAD"), expected);
}

/// A stash of chosen files makes its commits itself, with both identities as `git stash push
/// -- <path>` writes them.
#[test]
fn a_stash_of_chosen_files_has_the_author_and_committer_identities() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo_with(SPLIT);
    write_file(dir.path(), "base.txt", "changed\n");
    write_file(dir.path(), "other.txt", "other\n");
    let options = git_core::stash::StashOptions {
        paths: vec!["base.txt".to_string()],
        include_untracked: false,
        ..Default::default()
    };
    git_core::stash::save_stash(&mut repo, &options).unwrap();
    let expected = ("Auth <a@x>".to_string(), "U <c@x>".to_string());
    assert_eq!(git_idents(dir.path(), "stash@{0}"), expected);
    common::git_ok(dir.path(), &["stash", "drop", "-q"]);
    write_file(dir.path(), "base.txt", "changed\n");
    common::git_ok(dir.path(), &["stash", "push", "-q", "--", "base.txt"]);
    assert_eq!(git_idents(dir.path(), "stash@{0}"), expected);
}

/// A whole stash with untracked files makes its commits itself (#1243), as `git stash -u`.
#[test]
fn a_whole_stash_with_untracked_files_has_the_author_and_committer_identities() {
    if !test_support::require_tool("git") {
        return;
    }
    let (dir, mut repo) = repo_with(SPLIT);
    write_file(dir.path(), "base.txt", "changed\n");
    git_core::stash::save_stash(&mut repo, &Default::default()).unwrap();
    let expected = ("Auth <a@x>".to_string(), "U <c@x>".to_string());
    assert_eq!(git_idents(dir.path(), "stash@{0}"), expected);
    common::git_ok(dir.path(), &["stash", "drop", "-q"]);
    write_file(dir.path(), "base.txt", "changed\n");
    common::git_ok(dir.path(), &["stash", "push", "-q", "-u"]);
    assert_eq!(git_idents(dir.path(), "stash@{0}"), expected);
}

/// libgit2's stash (a whole stash without untracked files) takes one signature for both: the
/// author identity (owner decision; git writes the committer identity as committer).
#[test]
fn a_whole_stash_without_untracked_files_is_made_by_the_author_identity() {
    let (dir, mut repo) = repo_with(SPLIT);
    write_file(dir.path(), "base.txt", "changed\n");
    let options = git_core::stash::StashOptions {
        include_untracked: false,
        ..Default::default()
    };
    git_core::stash::save_stash(&mut repo, &options).unwrap();
    let stash = repo
        .find_reference("refs/stash")
        .unwrap()
        .peel_to_commit()
        .unwrap();
    assert_eq!(ident(&stash.author()), "Auth <a@x>");
    assert_eq!(ident(&stash.committer()), "Auth <a@x>");
}

/// The co-author suggestions leave out the author identity's email: the one a commit is
/// authored with now.
#[test]
fn recent_authors_leave_out_the_author_identity() {
    let (dir, repo) = repo_with(&[]);
    for (name, email) in [("U", "u@x"), ("Auth", "a@x")] {
        write_file(dir.path(), "base.txt", email);
        let mut index = repo.index().unwrap();
        index.add_path(std::path::Path::new("base.txt")).unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let who = git2::Signature::now(name, email).unwrap();
        repo.commit(Some("HEAD"), &who, &who, email, &tree, &[&head])
            .unwrap();
    }
    configure(&repo, SPLIT);
    let emails: Vec<String> = git_core::commit::recent_authors(&repo, 10)
        .unwrap()
        .into_iter()
        .map(|author| author.email)
        .collect();
    assert_eq!(emails, ["u@x", "test@example.com"]);
}
