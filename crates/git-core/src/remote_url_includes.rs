//! `[includeIf "hasconfig:remote.*.url:<pattern>"]` (git 2.36), which libgit2 1.9 skips without
//! a word (#1358). It is the usual way to pick a work identity, signing key, proxy or other
//! settings by remote host, so the settings Browsitory reads itself (the identity, signing,
//! network, push, pull and fetch settings and more, #1373) read the config through [`config`],
//! which adds such a file where git would. Writes go to `repo.config()`.
//!
//! git's rule: the pattern is matched (`wildmatch` with `WM_PATHNAME`) against every
//! `remote.*.url` value of the whole config, read without these includes; a match includes the
//! file at the place of the `path` line, at the level of the file holding it. A file included
//! this way may not set a remote URL itself (git refuses every command then, and so does this).
//!
//! libgit2 can't add a file in the middle of another, so when an include matches, every level is
//! rebuilt from its entries in order, with the included file's entries spliced in at the
//! `path` entry, written to a temporary file per level and read back as a snapshot.

use std::path::{Path, PathBuf};

use git2::{Binding, Config, ConfigLevel, ErrorClass, ErrorCode, Repository};

const PREFIX: &str = "includeif.hasconfig:remote.*.url:";
const SUFFIX: &str = ".path";
/// git's `MAX_INCLUDE_DEPTH`.
const MAX_DEPTH: usize = 10;

/// One config entry: its full name (`section.subsection.key`, as libgit2 gives it), its value
/// (`None` for a key without `=`), and the file it came from.
struct Entry {
    level: ConfigLevel,
    name: String,
    value: Option<Vec<u8>>,
    origin: Option<PathBuf>,
}

/// `repo`'s config, with the files `hasconfig:remote.*.url` includes added as git adds them: a
/// read-only snapshot when one matches, `repo.config()` itself otherwise.
pub(crate) fn config(repo: &Repository) -> Result<Config, git2::Error> {
    let config = repo.config()?;
    let entries = entries(&config)?;
    if !entries.iter().any(|entry| pattern(&entry.name).is_some()) {
        return Ok(config);
    }
    let urls: Vec<&[u8]> = entries
        .iter()
        .filter(|entry| is_remote_url(&entry.name))
        .filter_map(|entry| entry.value.as_deref())
        .collect();
    let matches = |name: &str| {
        pattern(name).is_some_and(|pattern| {
            let flags = crate::wildmatch::Flags {
                pathname: true,
                casefold: false,
            };
            urls.iter()
                .any(|url| crate::wildmatch::wildmatch(pattern.as_bytes(), url, flags))
        })
    };
    if !entries.iter().any(|entry| matches(&entry.name)) {
        return Ok(config);
    }

    let mut levels: Levels = Vec::new();
    for entry in &entries {
        if !levels
            .last()
            .is_some_and(|(level, _)| *level == entry.level)
        {
            levels.push((entry.level, Vec::new()));
        }
        let (_, text) = levels.last_mut().expect("pushed above");
        add(repo, text, entry, &matches, 0)?;
    }
    // Settings are read many times per refresh (#1373): the files of the last rebuild are kept
    // per thread and written again only when the rebuilt text changes.
    REBUILT.with(|cache| {
        let mut cache = cache.borrow_mut();
        // A temporary-file cleaner may have taken the files.
        let stale = cache.as_ref().is_none_or(|(cached, folder)| {
            *cached != levels
                || (0..cached.len())
                    .any(|index| !folder.path().join(format!("{index}.gitconfig")).is_file())
        });
        if stale {
            let folder = tempfile::TempDir::new().map_err(|error| {
                git2::Error::from_str(&format!("could not read git config: {error}"))
            })?;
            for (index, (_, text)) in levels.iter().enumerate() {
                let path = folder.path().join(format!("{index}.gitconfig"));
                std::fs::write(&path, text).map_err(|error| {
                    git2::Error::from_str(&format!("could not read git config: {error}"))
                })?;
            }
            *cache = Some((levels, folder));
        }
        let (levels, folder) = cache.as_ref().expect("filled above");
        let mut rebuilt = Config::new()?;
        for (index, (level, _)) in levels.iter().enumerate() {
            let path = folder.path().join(format!("{index}.gitconfig"));
            rebuilt.add_file(&path, *level, false)?;
        }
        rebuilt.snapshot()
    })
}

/// Each level of a rebuilt config and its text.
type Levels = Vec<(ConfigLevel, Vec<u8>)>;

thread_local! {
    /// The levels of the last rebuilt config and the folder holding their files.
    static REBUILT: std::cell::RefCell<Option<(Levels, tempfile::TempDir)>> =
        const { std::cell::RefCell::new(None) };
}

/// Writes `entry` to `text`, or for a matching include the included file's entries in its
/// place. Include lines themselves are left out: libgit2 already put what they include here.
fn add(
    repo: &Repository,
    text: &mut Vec<u8>,
    entry: &Entry,
    matches: &dyn Fn(&str) -> bool,
    depth: usize,
) -> Result<(), git2::Error> {
    if pattern(&entry.name).is_some() {
        if !matches(&entry.name) {
            return Ok(());
        }
        let Some(path) = entry
            .value
            .as_deref()
            .and_then(|value| include_path(value, entry.origin.as_deref()))
        else {
            return Ok(());
        };
        if !path.is_file() {
            return Ok(());
        }
        if depth >= MAX_DEPTH {
            return Err(git2::Error::new(
                ErrorCode::Invalid,
                ErrorClass::Config,
                format!("exceeded maximum include depth ({MAX_DEPTH}) while including {path:?}"),
            ));
        }
        let included = open(repo, &path)?;
        for inner in entries(&included)? {
            if is_remote_url(&inner.name) {
                return Err(git2::Error::new(
                    ErrorCode::Invalid,
                    ErrorClass::Config,
                    "remote URLs cannot be configured in file directly or indirectly included by \
                     includeIf.hasconfig:remote.*.url",
                ));
            }
            add(repo, text, &inner, matches, depth + 1)?;
        }
        return Ok(());
    }
    if entry.name == "include.path"
        || (entry.name.starts_with("includeif.") && entry.name.ends_with(SUFFIX))
    {
        return Ok(());
    }
    write_entry(text, &entry.name, entry.value.as_deref());
    Ok(())
}

/// The included file alone, its own includes (`gitdir:` ones too) applied by libgit2.
fn open(repo: &Repository, path: &Path) -> Result<Config, git2::Error> {
    let config = Config::new()?;
    let path = std::ffi::CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| git2::Error::from_str("include path holds a NUL"))?;
    // SAFETY: both handles are live for the call; libgit2 copies the path.
    let code = unsafe {
        libgit2_sys::git_config_add_file_ondisk(
            config.raw(),
            path.as_ptr(),
            libgit2_sys::GIT_CONFIG_LEVEL_APP,
            repo.raw(),
            0,
        )
    };
    if code < 0 {
        return Err(git2::Error::last_error(code));
    }
    Ok(config)
}

/// Every entry of `config` in order (by level, then as written).
fn entries(config: &Config) -> Result<Vec<Entry>, git2::Error> {
    let mut found = Vec::new();
    let mut iter = config.entries(None)?;
    while let Some(entry) = iter.next() {
        let entry = entry?;
        // SAFETY: the entry is live while `entry` is; libgit2 keeps `origin_path` with it.
        let origin = unsafe {
            let raw = entry.raw();
            let origin = (*raw).origin_path;
            (!origin.is_null()).then(|| {
                std::ffi::CStr::from_ptr(origin)
                    .to_string_lossy()
                    .into_owned()
            })
        };
        found.push(Entry {
            level: entry.level(),
            name: String::from_utf8_lossy(entry.name_bytes()).into_owned(),
            value: entry.has_value().then(|| entry.value_bytes().to_vec()),
            origin: origin.map(PathBuf::from),
        });
    }
    Ok(found)
}

/// The URL pattern of a `hasconfig:remote.*.url` include line.
fn pattern(name: &str) -> Option<&str> {
    name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)
}

fn is_remote_url(name: &str) -> bool {
    name.len() > "remote..url".len() && name.starts_with("remote.") && name.ends_with(".url")
}

/// The file an include's `path` names: `~/` from the home folder, a relative path from the
/// folder of the file holding it (git's `handle_path_include`).
fn include_path(value: &[u8], origin: Option<&Path>) -> Option<PathBuf> {
    let value = String::from_utf8_lossy(value);
    if value.is_empty() {
        return None;
    }
    if let Some(rest) = value.strip_prefix("~/") {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
        return Some(PathBuf::from(home).join(rest));
    }
    let path = PathBuf::from(value.as_ref());
    if path.is_absolute() {
        return Some(path);
    }
    // `~user/` isn't read.
    if value.starts_with('~') {
        return None;
    }
    Some(origin?.parent()?.join(path))
}

/// `name = value` under its own section header, quoted so libgit2 reads it back unchanged.
fn write_entry(text: &mut Vec<u8>, name: &str, value: Option<&[u8]>) {
    let (Some(first), Some(last)) = (name.find('.'), name.rfind('.')) else {
        return;
    };
    text.push(b'[');
    text.extend_from_slice(&name.as_bytes()[..first]);
    if first < last {
        text.extend_from_slice(b" \"");
        for byte in name[first + 1..last].bytes() {
            if matches!(byte, b'"' | b'\\') {
                text.push(b'\\');
            }
            text.push(byte);
        }
        text.push(b'"');
    }
    text.extend_from_slice(b"]\n\t");
    text.extend_from_slice(&name.as_bytes()[last + 1..]);
    if let Some(value) = value {
        text.extend_from_slice(b" = \"");
        for &byte in value {
            match byte {
                b'"' => text.extend_from_slice(b"\\\""),
                b'\\' => text.extend_from_slice(b"\\\\"),
                b'\n' => text.extend_from_slice(b"\\n"),
                b'\t' => text.extend_from_slice(b"\\t"),
                other => text.push(other),
            }
        }
        text.push(b'"');
    }
    text.push(b'\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_entries_read_back_unchanged() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut text = Vec::new();
        write_entry(&mut text, "user.email", Some(b"a\"b\\c\td\ne #; x"));
        write_entry(&mut text, "url.https://x/a\"b\\c.insteadof", Some(b"v"));
        write_entry(&mut text, "commit.gpgsign", None);
        let path = dir.path().join("c");
        std::fs::write(&path, &text).unwrap();
        let config = Config::open(&path).unwrap();
        assert_eq!(
            config.get_string("user.email").unwrap(),
            "a\"b\\c\td\ne #; x"
        );
        assert_eq!(
            config
                .get_string("url.https://x/a\"b\\c.insteadof")
                .unwrap(),
            "v"
        );
        assert!(config.get_bool("commit.gpgsign").unwrap());
    }

    #[test]
    fn only_a_remote_s_url_counts_as_one() {
        assert!(is_remote_url("remote.origin.url"));
        assert!(is_remote_url("remote.a.b.url"));
        for name in [
            "remote.url",
            "remote..url",
            "other.origin.url",
            "remote.origin.pushurl",
        ] {
            assert!(!is_remote_url(name), "{name}");
        }
    }

    #[test]
    fn a_rebuilt_config_keeps_other_path_settings_and_includes_each_file_once() {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let plain = dir.path().join("plain.inc");
        std::fs::write(&plain, "[foo]\n\tbar = 1\n").unwrap();
        let work = dir.path().join("work.inc");
        std::fs::write(&work, "[user]\n\temail = work@example.com\n").unwrap();
        let mut local = repo
            .config()
            .unwrap()
            .open_level(ConfigLevel::Local)
            .unwrap();
        local
            .set_str("remote.origin.url", "https://example.com/work/x.git")
            .unwrap();
        local.set_str("mergetool.x.path", "/opt/x").unwrap();
        local
            .set_str("include.path", plain.to_str().unwrap())
            .unwrap();
        local
            .set_str(
                "includeIf.hasconfig:remote.*.url:https://example.com/work/**.path",
                work.to_str().unwrap(),
            )
            .unwrap();

        let rebuilt = config(&repo).unwrap();
        assert_eq!(
            rebuilt.get_string("user.email").unwrap(),
            "work@example.com"
        );
        assert_eq!(rebuilt.get_string("mergetool.x.path").unwrap(), "/opt/x");
        let mut values = rebuilt.multivar("foo.bar", None).unwrap();
        let mut count = 0;
        while let Some(value) = values.next() {
            value.unwrap();
            count += 1;
        }
        assert_eq!(count, 1);
    }

    /// A repository whose `origin` matches an include of `work.inc`, which sets `user.email`.
    fn repo_with_work_include(dir: &Path) -> (Repository, PathBuf) {
        let repo = Repository::init(dir).unwrap();
        let work = dir.join("work.inc");
        std::fs::write(&work, "[user]\n\temail = one@example.com\n").unwrap();
        let mut local = repo
            .config()
            .unwrap()
            .open_level(ConfigLevel::Local)
            .unwrap();
        local
            .set_str("remote.origin.url", "https://example.com/work/x.git")
            .unwrap();
        local
            .set_str(
                "includeIf.hasconfig:remote.*.url:https://example.com/work/**.path",
                work.to_str().unwrap(),
            )
            .unwrap();
        (repo, work)
    }

    /// Settings are read again and again: a change to the included file shows in the next read.
    #[test]
    fn a_changed_included_file_shows_in_the_next_read() {
        let dir = tempfile::TempDir::new().unwrap();
        let (repo, work) = repo_with_work_include(dir.path());

        let first = config(&repo).unwrap().get_string("user.email").unwrap();
        std::fs::write(&work, "[user]\n\temail = two@example.com\n").unwrap();
        let second = config(&repo).unwrap().get_string("user.email").unwrap();

        assert_eq!(first, "one@example.com");
        assert_eq!(second, "two@example.com");
    }

    /// The same config read twice in a row, and in another repository with the same text, reads
    /// the same.
    #[test]
    fn repeated_reads_give_the_same_settings() {
        let dir = tempfile::TempDir::new().unwrap();
        let (repo, _work) = repo_with_work_include(dir.path());

        for _ in 0..3 {
            let rebuilt = config(&repo).unwrap();
            assert_eq!(rebuilt.get_string("user.email").unwrap(), "one@example.com");
            assert_eq!(
                rebuilt.get_string("remote.origin.url").unwrap(),
                "https://example.com/work/x.git"
            );
        }
    }

    /// A temporary-file cleaner that took the kept files doesn't lose the settings.
    #[test]
    fn kept_files_that_vanished_are_written_again() {
        let dir = tempfile::TempDir::new().unwrap();
        let (repo, _work) = repo_with_work_include(dir.path());
        config(&repo).unwrap();
        REBUILT.with(|cache| {
            let cache = cache.borrow();
            let (_, folder) = cache.as_ref().unwrap();
            for entry in std::fs::read_dir(folder.path()).unwrap() {
                std::fs::remove_file(entry.unwrap().path()).unwrap();
            }
        });

        let rebuilt = config(&repo).unwrap();

        assert_eq!(rebuilt.get_string("user.email").unwrap(), "one@example.com");
    }

    #[test]
    fn include_paths_resolve_as_in_git() {
        let origin = Path::new("/home/me/.gitconfig");
        assert_eq!(
            include_path(b"work.inc", Some(origin)),
            Some(PathBuf::from("/home/me/work.inc"))
        );
        assert_eq!(include_path(b"", Some(origin)), None);
        assert_eq!(include_path(b"~other/x", Some(origin)), None);
        assert_eq!(include_path(b"rel", None), None);
    }
}
