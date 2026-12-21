//! The built-in SSH's crypto library (#1520). libssh2 reads Ed25519, ECDSA and OpenSSH-format
//! key files only when it is built with OpenSSL; its Windows CNG backend reads PEM RSA and DSA
//! alone. So every platform, Windows included, builds it against OpenSSL.

use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

extern "C" {
    // In libssh2 since 1.11.0; libssh2-sys declares neither.
    fn libssh2_crypto_engine() -> c_int;
    fn libssh2_build_options() -> *const c_char;
}

/// `libssh2_crypto_engine_t`'s `libssh2_openssl`.
const LIBSSH2_OPENSSL: c_int = 1;

#[test]
fn libssh2_is_built_with_openssl_on_every_platform() {
    // Links libssh2 into this test, and is what libgit2 calls before its first SSH session.
    assert_eq!(unsafe { libssh2_sys::libssh2_init(0) }, 0);
    let options = unsafe { CStr::from_ptr(libssh2_build_options()) }
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        unsafe { libssh2_crypto_engine() },
        LIBSSH2_OPENSSL,
        "libssh2 build options: {options}"
    );
    // The engine is the same for LibreSSL, BoringSSL and AWS-LC; the name tells them apart.
    assert!(options.starts_with("crypto:OpenSSL "), "{options}");
}

#[test]
fn libssh2_is_built_without_dsa() {
    // libssh2 1.11 turns DSA on only with `LIBSSH2_DSA_ENABLE`, which libssh2-sys never sets;
    // `ssh_keys::inspect` reports DSA key files as unusable for that reason (#1527).
    assert_eq!(unsafe { libssh2_sys::libssh2_init(0) }, 0);
    let options = unsafe { CStr::from_ptr(libssh2_build_options()) }
        .to_string_lossy()
        .into_owned();
    assert!(
        options.split_whitespace().any(|option| option == "DSA:off"),
        "{options}"
    );
}
