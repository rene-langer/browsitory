//! Paths whose bytes aren't valid UTF-8 (#1354; on Linux, a Latin-1 `café.txt`). The wire carries
//! paths as strings, so such a path is listed by a name to show, never one to act on: git's
//! quoting of it (`git status` with `core.quotePath`), without the surrounding quotes.

use std::path::PathBuf;

/// `bytes` as a path to list: itself when it is UTF-8 (`false`), otherwise [`quoted`] (`true`).
pub(crate) fn display(bytes: &[u8]) -> (String, bool) {
    match std::str::from_utf8(bytes) {
        Ok(path) => (path.to_string(), false),
        Err(_) => (quoted(bytes), true),
    }
}

/// git's C-style quoting of `bytes` (`quote_c_style`) without the quotes around it, except that
/// valid UTF-8 characters other than control characters stay as they are: a byte outside UTF-8
/// becomes `\351`, a backslash `\\`, a double quote `\"`, a tab `\t`.
pub(crate) fn quoted(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\x07' => out.push_str("\\a"),
                '\x08' => out.push_str("\\b"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\x0b' => out.push_str("\\v"),
                '\x0c' => out.push_str("\\f"),
                '\r' => out.push_str("\\r"),
                c if c < ' ' || c == '\x7f' => out.push_str(&format!("\\{:03o}", c as u32)),
                c => out.push(c),
            }
        }
        for byte in chunk.invalid() {
            out.push_str(&format!("\\{byte:03o}"));
        }
    }
    out
}

/// The file system path of the repository-relative `bytes`.
#[cfg(unix)]
pub(crate) fn to_path(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

/// The file system path of the repository-relative `bytes`: always UTF-8 on Windows, where git
/// stores names as UTF-8.
#[cfg(not(unix))]
pub(crate) fn to_path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// A repository-relative path read from the file system, as [`display`] lists it.
#[cfg(unix)]
pub(crate) fn os_display(name: &std::ffi::OsStr) -> (String, bool) {
    use std::os::unix::ffi::OsStrExt;
    display(name.as_bytes())
}

/// A repository-relative path read from the file system, as [`display`] lists it; a name that
/// isn't Unicode (an unpaired surrogate) is listed with replacement characters and marked, not
/// dropped.
#[cfg(not(unix))]
pub(crate) fn os_display(name: &std::ffi::OsStr) -> (String, bool) {
    match name.to_str() {
        Some(name) => (name.to_string(), false),
        None => (name.to_string_lossy().into_owned(), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_paths_stay_as_they_are() {
        assert_eq!(
            display("dir/café \\ \"x\".txt".as_bytes()),
            ("dir/café \\ \"x\".txt".to_string(), false)
        );
    }

    #[test]
    fn quotes_bytes_outside_utf8_and_specials_once_quoting() {
        assert_eq!(
            display(b"caf\xe9 \\\"\x07\x08\t\n\x0b\x0c\r\x01\x7f\xc3\xa9"),
            (r#"caf\351 \\\"\a\b\t\n\v\f\r\001\177é"#.to_string(), true)
        );
    }

    #[test]
    fn file_system_paths_keep_their_name() {
        assert_eq!(
            to_path("d/café.txt".as_bytes()),
            PathBuf::from("d/café.txt")
        );
        assert_eq!(
            os_display(std::ffi::OsStr::new("d/café.txt")),
            ("d/café.txt".to_string(), false)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_unix_name_outside_utf8_is_quoted() {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"d/caf\xe9");
        assert_eq!(to_path(b"d/caf\xe9").as_os_str(), name);
        assert_eq!(os_display(name), (r"d/caf\351".to_string(), true));
    }

    /// An unpaired surrogate: a Windows name that isn't Unicode.
    #[cfg(windows)]
    #[test]
    fn a_windows_name_outside_unicode_is_marked() {
        use std::os::windows::ffi::OsStringExt;
        let name = std::ffi::OsString::from_wide(&[0x64, 0x2f, 0xd800]);
        assert_eq!(os_display(&name), ("d/\u{fffd}".to_string(), true));
    }
}
