//! `known_hosts` as the built-in SSH transport reads and writes it (#1467): plain and hashed
//! host names, `[host]:port`, patterns and negations, `@revoked`; the fingerprint and the line it
//! writes. Host keys are made with `ssh-keygen`, which also hashes a file (`-H`) and finds a
//! host in it (`-F`) for comparison.

mod common;

use std::path::{Path, PathBuf};

use git_core::ssh_known_hosts::{
    default_files, fingerprint, key_from_public_line, line_for, verdict, HostKeyVerdict,
};

/// A fresh public key line of `kind`.
fn public_key(dir: &Path, name: &str, kind: &str) -> String {
    let path = dir.join(name);
    test_support::keygen(&path, kind, "");
    std::fs::read_to_string(path.with_extension("pub"))
        .unwrap()
        .trim()
        .to_string()
}

/// `<type> <base64>` of a public key line.
fn type_and_key(line: &str) -> String {
    line.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

fn known_hosts(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("known_hosts");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn a_recorded_key_is_known_and_another_key_for_the_host_is_a_change() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let key = public_key(dir.path(), "a", "ed25519");
    let other = public_key(dir.path(), "b", "ed25519");
    let file = known_hosts(
        dir.path(),
        &format!("# comment\n\nexample.org {}\n", type_and_key(&other)),
    );
    let blob = key_from_public_line(&key).unwrap();
    let other_blob = key_from_public_line(&other).unwrap();

    assert_eq!(
        verdict(std::slice::from_ref(&file), "example.org", 22, &other_blob),
        HostKeyVerdict::Known
    );
    assert_eq!(
        verdict(std::slice::from_ref(&file), "example.org", 22, &blob),
        HostKeyVerdict::Changed {
            file: file.clone(),
            line: 3
        }
    );
    assert_eq!(
        verdict(std::slice::from_ref(&file), "example.com", 22, &blob),
        HostKeyVerdict::Unknown
    );
}

/// A commented-out line names no host, even when its first field would match one.
#[test]
fn a_commented_out_entry_is_not_read() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let key = public_key(dir.path(), "a", "ed25519");
    let blob = key_from_public_line(&key).unwrap();
    let file = known_hosts(
        dir.path(),
        &format!("#old,example.org {}\n", type_and_key(&key)),
    );

    let found = std::process::Command::new("ssh-keygen")
        .args(["-F", "example.org", "-f"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(!found.status.success(), "ssh-keygen -F example.org");
    assert_eq!(
        verdict(std::slice::from_ref(&file), "example.org", 22, &blob),
        HostKeyVerdict::Unknown
    );
}

#[test]
fn a_port_other_than_22_is_its_own_host() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let key = public_key(dir.path(), "a", "ed25519");
    let blob = key_from_public_line(&key).unwrap();
    let file = known_hosts(
        dir.path(),
        &format!("[example.org]:2222 {}\n", type_and_key(&key)),
    );

    assert_eq!(
        verdict(std::slice::from_ref(&file), "example.org", 2222, &blob),
        HostKeyVerdict::Known
    );
    assert_eq!(
        verdict(std::slice::from_ref(&file), "example.org", 22, &blob),
        HostKeyVerdict::Unknown
    );
}

#[test]
fn hashed_host_names_match_as_ssh_keygen_finds_them() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let key = public_key(dir.path(), "a", "ed25519");
    let blob = key_from_public_line(&key).unwrap();
    let file = known_hosts(
        dir.path(),
        &format!(
            "example.org {k}\n[example.org]:2222 {k}\n",
            k = type_and_key(&key)
        ),
    );
    let hashed = std::process::Command::new("ssh-keygen")
        .arg("-H")
        .arg("-f")
        .arg(&file)
        .output()
        .unwrap();
    assert!(hashed.status.success(), "{hashed:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("|1|"), "{text}");

    for (host, port, lookup) in [
        ("example.org", 22, "example.org"),
        ("example.org", 2222, "[example.org]:2222"),
    ] {
        let found = std::process::Command::new("ssh-keygen")
            .args(["-F", lookup, "-f"])
            .arg(&file)
            .output()
            .unwrap();
        assert!(found.status.success(), "ssh-keygen -F {lookup}");
        assert_eq!(
            verdict(std::slice::from_ref(&file), host, port, &blob),
            HostKeyVerdict::Known,
            "{lookup}"
        );
    }
    assert_eq!(
        verdict(std::slice::from_ref(&file), "example.com", 22, &blob),
        HostKeyVerdict::Unknown
    );
}

#[test]
fn patterns_negations_and_markers_count_as_in_openssh() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let key = public_key(dir.path(), "a", "ed25519");
    let revoked = public_key(dir.path(), "b", "ed25519");
    let blob = key_from_public_line(&key).unwrap();
    let revoked_blob = key_from_public_line(&revoked).unwrap();
    let file = known_hosts(
        dir.path(),
        &format!(
            "*.example.org,!bad.example.org {k}\n@cert-authority *.ca.org {k}\n@revoked * {r}\n",
            k = type_and_key(&key),
            r = type_and_key(&revoked)
        ),
    );
    let files = std::slice::from_ref(&file);

    assert_eq!(
        verdict(files, "git.example.org", 22, &blob),
        HostKeyVerdict::Known
    );
    assert_eq!(
        verdict(files, "bad.example.org", 22, &blob),
        HostKeyVerdict::Unknown
    );
    assert_eq!(
        verdict(files, "git.ca.org", 22, &blob),
        HostKeyVerdict::Unknown
    );
    assert_eq!(
        verdict(files, "git.example.org", 22, &revoked_blob),
        HostKeyVerdict::Changed {
            file: file.clone(),
            line: 3
        }
    );
}

#[test]
fn a_key_of_another_type_for_the_host_leaves_this_one_unknown() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let ed25519 = public_key(dir.path(), "a", "ed25519");
    let ecdsa = public_key(dir.path(), "b", "ecdsa");
    let file = known_hosts(
        dir.path(),
        &format!("example.org {}\n", type_and_key(&ecdsa)),
    );

    assert_eq!(
        verdict(
            std::slice::from_ref(&file),
            "example.org",
            22,
            &key_from_public_line(&ed25519).unwrap()
        ),
        HostKeyVerdict::Unknown
    );
}

#[test]
fn every_file_counts_and_a_missing_one_is_skipped() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let key = public_key(dir.path(), "a", "ed25519");
    let file = known_hosts(dir.path(), &format!("example.org {}\n", type_and_key(&key)));

    assert_eq!(
        verdict(
            &[dir.path().join("missing"), file],
            "example.org",
            22,
            &key_from_public_line(&key).unwrap()
        ),
        HostKeyVerdict::Known
    );
}

#[test]
fn the_fingerprint_is_ssh_keygen_s() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    for kind in ["ed25519", "ecdsa", "rsa"] {
        let key = public_key(dir.path(), kind, kind);
        let listed = std::process::Command::new("ssh-keygen")
            .args(["-l", "-E", "sha256", "-f"])
            .arg(dir.path().join(format!("{kind}.pub")))
            .output()
            .unwrap();
        let listed = String::from_utf8(listed.stdout).unwrap();
        let expected = listed.split_whitespace().nth(1).unwrap().to_string();

        assert_eq!(
            fingerprint(&key_from_public_line(&key).unwrap()),
            expected,
            "{kind}"
        );
    }
}

#[test]
fn the_line_written_is_openssh_s() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let key = public_key(dir.path(), "a", "ed25519");
    let blob = key_from_public_line(&key).unwrap();

    assert_eq!(
        line_for("example.org", 22, &blob).unwrap(),
        format!("example.org {}", type_and_key(&key))
    );
    assert_eq!(
        line_for("example.org", 2222, &blob).unwrap(),
        format!("[example.org]:2222 {}", type_and_key(&key))
    );
}

#[test]
fn the_user_s_files_come_before_the_system_s() {
    let home = tempfile::TempDir::new().unwrap();
    let files = default_files(Some(home.path()));

    assert_eq!(files[0], home.path().join(".ssh").join("known_hosts"));
    assert_eq!(files[1], home.path().join(".ssh").join("known_hosts2"));
    assert!(files.len() >= 3, "{files:?}");
}
