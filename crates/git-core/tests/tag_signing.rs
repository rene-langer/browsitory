//! Annotated tags signed as `git tag` signs them (`tag.gpgSign`, `tag.forceSignAnnotated`) and
//! tag signatures checked as `git tag -v` checks them (#1298), with an SSH key; the gpg cases are
//! in `signing_gpg.rs`, whose binary owns the process's GNUPGHOME.

mod common;

use std::path::Path;

use common::{commit_all, init_repo, ssh_key_fixture, write_file, SshKey};
use git_core::remote::{create_tag, list_tags};
use git_core::signing::{verify_tag, SignatureFormat, SignatureStatus};

/// A repository with one commit, set up to sign with `key` over SSH (`gpg.format=ssh`), but
/// with `commit.gpgSign` and the tag settings off: each test turns on what it checks.
fn ssh_repo(key: &SshKey) -> (tempfile::TempDir, git2::Repository) {
    let (dir, repo) = init_repo();
    write_file(dir.path(), "a.txt", "a\n");
    commit_all(&repo, "base");
    let mut config = repo.config().unwrap();
    config.set_str("gpg.format", "ssh").unwrap();
    config
        .set_str("user.signingKey", key.private.to_str().unwrap())
        .unwrap();
    (dir, repo)
}

fn set_bool(repo: &git2::Repository, key: &str, value: bool) {
    repo.config().unwrap().set_bool(key, value).unwrap();
}

/// `git tag -v <name>` with `keys`' allowed signers file trusted.
fn git_verifies(dir: &Path, keys: &Path, name: &str) -> bool {
    let allowed = format!(
        "gpg.ssh.allowedSignersFile={}",
        keys.join("allowed_signers").display()
    );
    test_support::git(dir, &["-c", &allowed, "tag", "-v", name])
        .status
        .success()
}

fn trust_signers(repo: &git2::Repository, keys: &Path) {
    common::user_config(repo)
        .set_str(
            "gpg.ssh.allowedSignersFile",
            keys.join("allowed_signers").to_str().unwrap(),
        )
        .unwrap();
}

/// The tag object's raw text.
fn raw_tag(repo: &git2::Repository, name: &str) -> String {
    let target = repo
        .find_reference(&format!("refs/tags/{name}"))
        .unwrap()
        .target()
        .unwrap();
    let odb = repo.odb().unwrap();
    let object = odb.read(target).unwrap();
    assert_eq!(object.kind(), git2::ObjectType::Tag, "{name} is annotated");
    String::from_utf8(object.data().to_vec()).unwrap()
}

macro_rules! require {
    ($($program:expr),*) => {
        $(if !test_support::require_tool($program) {
            return;
        })*
    };
}

#[test]
fn tag_gpg_sign_signs_an_annotated_tag_that_git_tag_v_accepts() {
    require!("ssh-keygen", "git");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (dir, repo) = ssh_repo(&key);
    set_bool(&repo, "tag.gpgSign", true);

    create_tag(&repo, "v1", Some("Release 1\n"), None).unwrap();

    assert!(raw_tag(&repo, "v1").contains("-----BEGIN SSH SIGNATURE-----"));
    assert!(git_verifies(dir.path(), keys.path(), "v1"));
    // The listed message is the tag's own, without the signature libgit2 keeps in it.
    let listed = list_tags(&repo).unwrap();
    assert_eq!(listed[0].message.as_deref(), Some("Release 1\n"));
}

#[test]
fn tag_force_sign_annotated_signs_an_annotated_tag_too() {
    require!("ssh-keygen", "git");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (dir, repo) = ssh_repo(&key);
    set_bool(&repo, "tag.forceSignAnnotated", true);

    create_tag(&repo, "v1", Some("Release 1\n"), None).unwrap();

    assert!(git_verifies(dir.path(), keys.path(), "v1"));
}

/// git ends a tag message with a newline before the signature; a message without one still
/// makes a tag `git tag -v` accepts.
#[test]
fn a_signed_tag_s_message_without_a_final_newline_still_verifies() {
    require!("ssh-keygen", "git");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (dir, repo) = ssh_repo(&key);
    set_bool(&repo, "tag.gpgSign", true);

    create_tag(&repo, "v1", Some("no newline"), None).unwrap();

    assert!(git_verifies(dir.path(), keys.path(), "v1"));
}

/// `commit.gpgSign` signs commits only, as in git.
#[test]
fn without_a_tag_setting_an_annotated_tag_is_unsigned() {
    require!("ssh-keygen");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (_dir, repo) = ssh_repo(&key);
    set_bool(&repo, "commit.gpgSign", true);

    create_tag(&repo, "v1", Some("Release 1\n"), None).unwrap();

    assert!(!raw_tag(&repo, "v1").contains("SIGNATURE"));
    assert_eq!(
        verify_tag(&repo, "v1").unwrap().status,
        SignatureStatus::Unsigned
    );
}

/// Owner decision: a tag without a message stays lightweight and unsigned with `tag.gpgSign`
/// (git would make it an annotated tag and ask for a message in an editor).
#[test]
fn a_lightweight_tag_stays_lightweight_with_tag_gpg_sign() {
    require!("ssh-keygen");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (_dir, repo) = ssh_repo(&key);
    set_bool(&repo, "tag.gpgSign", true);

    create_tag(&repo, "light", None, None).unwrap();

    let target = repo
        .find_reference("refs/tags/light")
        .unwrap()
        .target()
        .unwrap();
    assert!(repo.find_tag(target).is_err(), "lightweight");
    assert_eq!(
        verify_tag(&repo, "light").unwrap().status,
        SignatureStatus::Unsigned
    );
}

#[test]
fn a_failed_signing_creates_no_tag() {
    require!("ssh-keygen");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (_dir, repo) = ssh_repo(&key);
    set_bool(&repo, "tag.gpgSign", true);
    repo.config()
        .unwrap()
        .set_str(
            "user.signingKey",
            keys.path().join("missing").to_str().unwrap(),
        )
        .unwrap();

    assert!(create_tag(&repo, "v1", Some("Release 1\n"), None).is_err());

    assert!(repo.find_reference("refs/tags/v1").is_err());
}

#[test]
fn a_tag_git_signed_verifies_as_good() {
    require!("ssh-keygen", "git");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (dir, repo) = ssh_repo(&key);
    common::git_ok(dir.path(), &["tag", "-s", "v2", "-m", "Release 2"]);
    trust_signers(&repo, keys.path());

    let result = verify_tag(&repo, "v2").unwrap();

    assert_eq!(result.status, SignatureStatus::Good);
    assert_eq!(result.format, Some(SignatureFormat::Ssh));
    assert_eq!(result.signer.as_deref(), Some("test@example.com"));
    assert!(result.key.as_deref().unwrap().starts_with("SHA256:"));
    let listed = list_tags(&repo).unwrap();
    assert_eq!(listed[0].message.as_deref(), Some("Release 2\n"));
}

#[test]
fn our_signed_tag_verifies_as_good() {
    require!("ssh-keygen");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (_dir, repo) = ssh_repo(&key);
    set_bool(&repo, "tag.gpgSign", true);
    create_tag(&repo, "v1", Some("Release 1\n"), None).unwrap();
    trust_signers(&repo, keys.path());

    let result = verify_tag(&repo, "v1").unwrap();

    assert_eq!(result.status, SignatureStatus::Good);
    assert_eq!(result.signer.as_deref(), Some("test@example.com"));
}

#[test]
fn a_tampered_signed_tag_is_bad_as_git_tag_v_finds() {
    require!("ssh-keygen", "git");
    let keys = tempfile::TempDir::new().unwrap();
    let key = ssh_key_fixture(keys.path());
    let (dir, repo) = ssh_repo(&key);
    common::git_ok(dir.path(), &["tag", "-s", "v2", "-m", "Release 2"]);
    trust_signers(&repo, keys.path());
    let forged = raw_tag(&repo, "v2").replace("Release 2", "Release 3");
    let id = repo
        .odb()
        .unwrap()
        .write(git2::ObjectType::Tag, forged.as_bytes())
        .unwrap();
    repo.reference("refs/tags/forged", id, false, "forge")
        .unwrap();

    let result = verify_tag(&repo, "forged").unwrap();

    assert_eq!(result.status, SignatureStatus::Bad);
    assert!(!git_verifies(dir.path(), keys.path(), "forged"));
}

#[test]
fn an_unknown_tag_is_an_error() {
    let (_dir, repo) = init_repo();
    assert!(verify_tag(&repo, "nope").is_err());
}
