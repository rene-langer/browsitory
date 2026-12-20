//! Which private key files the built-in SSH transport can sign in with (#1467): libgit2's
//! libssh2 is built with OpenSSL on Linux and macOS (OpenSSH-format and PEM keys: ed25519, ECDSA,
//! RSA, encrypted too) and with Windows CNG on Windows (PEM RSA and DSA keys only). Keys are made
//! with `ssh-keygen`.

mod common;

use git_core::ssh_keys::{inspect, KeyFile};

fn made(kind: &str, passphrase: &str, extra: &[&str]) -> Option<KeyFile> {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("key");
    test_support::keygen_with(&path, kind, passphrase, extra);
    inspect(&path)
}

const OPENSSL: bool = !cfg!(windows);

#[test]
fn openssh_format_keys_are_usable_where_libssh2_has_openssl() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    for (kind, name) in [
        ("ed25519", "ssh-ed25519"),
        ("ecdsa", "ecdsa-sha2-nistp256"),
        ("rsa", "ssh-rsa"),
    ] {
        assert_eq!(
            made(kind, "", &[]),
            Some(KeyFile {
                kind: Some(name.to_string()),
                encrypted: false,
                usable: OPENSSL,
            }),
            "{kind}"
        );
    }
}

#[test]
fn an_encrypted_openssh_key_says_so() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    assert_eq!(
        made("ed25519", "secret phrase", &[]),
        Some(KeyFile {
            kind: Some("ssh-ed25519".to_string()),
            encrypted: true,
            usable: OPENSSL,
        })
    );
}

#[test]
fn a_pem_rsa_key_is_usable_everywhere_encrypted_or_not() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    assert_eq!(
        made("rsa", "", &["-m", "PEM", "-b", "2048"]),
        Some(KeyFile {
            kind: Some("ssh-rsa".to_string()),
            encrypted: false,
            usable: true,
        })
    );
    assert_eq!(
        made("rsa", "secret", &["-m", "PEM", "-b", "2048"]),
        Some(KeyFile {
            kind: Some("ssh-rsa".to_string()),
            encrypted: true,
            usable: true,
        })
    );
}

#[test]
fn a_file_that_is_no_private_key_is_none() {
    if !test_support::require_tool("ssh-keygen") {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("key");
    test_support::keygen(&path, "ed25519", "");
    std::fs::write(dir.path().join("text"), "hello\n").unwrap();

    assert_eq!(inspect(&path.with_extension("pub")), None);
    assert_eq!(inspect(&dir.path().join("text")), None);
    assert_eq!(inspect(&dir.path().join("missing")), None);
}
