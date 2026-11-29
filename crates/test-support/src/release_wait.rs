//! Hook scripts that hold a test at a known point (a pre-commit that keeps the repository
//! worker busy, #1244) until the test releases them by creating a file.

use std::path::Path;

/// A `sh` loop that waits until `release` exists.
pub fn wait_for_release(release: &Path) -> String {
    format!(
        "while [ ! -e {} ]; do sleep 0.05; done",
        sh_quote(&release.to_string_lossy())
    )
}

/// `value` as one single-quoted `sh` word.
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}
