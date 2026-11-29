//! Hook scripts that hold a test at a known point (a pre-commit that keeps the repository
//! worker busy, #1244) until the test releases them by creating a file.

use std::path::Path;

/// How many 50 ms rounds a release wait lasts at most: 60 s, longer than any test waits.
const MAX_ROUNDS: u32 = 1200;

/// A `sh` loop that waits until `release` exists. It also ends once the folder `release` would
/// be in is gone, or after 60 s: a test that died without releasing it (a cargo-mutants timeout,
/// Ctrl-C, a panic) would otherwise leave the hook polling forever.
pub fn wait_for_release(release: &Path) -> String {
    let folder = release.parent().unwrap_or(Path::new("."));
    format!(
        "i=0; while [ ! -e {release} ] && [ -d {folder} ] && [ $i -lt {MAX_ROUNDS} ]; \
         do sleep 0.05; i=$((i+1)); done",
        release = sh_quote(&release.to_string_lossy()),
        folder = sh_quote(&folder.to_string_lossy()),
    )
}

/// `value` as one single-quoted `sh` word.
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}
