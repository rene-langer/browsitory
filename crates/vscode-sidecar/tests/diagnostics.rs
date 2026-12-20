// Hide the developer's / CI runner's global and system git config from every test (#111).
test_support::hermetic_git!();

use std::process::{Command, Stdio};

/// #1491: the sidecar's stderr, which the extension shows in its "Browsitory" output channel,
/// starts with the version, the OS and libgit2, as the desktop app's log does. The extension
/// passes its own version: the crate's is not the release's.
#[test]
fn the_sidecar_names_its_version_os_and_libgit2_on_stderr_at_start() {
    let output = Command::new(env!("CARGO_BIN_EXE_vscode-sidecar"))
        .env("BROWSITORY_VERSION", "9.8.7")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("run vscode-sidecar");
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let (major, minor, rev) = git2::Version::get().libgit2_version();
    let expected = format!(
        "browsitory: Browsitory 9.8.7 (VSCode extension) on {} {}, libgit2 {major}.{minor}.{rev}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    assert_eq!(stderr.lines().next(), Some(expected.as_str()), "{stderr}");
}
