//! `~/.ssh/config` for the built-in SSH transport (#1467), as OpenSSH's `ssh` reads it for the
//! keywords the built-in transport can use: `HostName` (with `%h`), `User`, `Port`,
//! `IdentityFile` (every one, in order) and `IdentitiesOnly`, in `Host` blocks (patterns with `*`
//! and `?`, `!` negations, any case), the first value obtained winning, and `Include`. A `Match`
//! block is skipped: its conditions (`exec`, `host`, `user` …) aren't evaluated. Every other
//! keyword (`ProxyJump`, `ProxyCommand`, `UserKnownHostsFile`, `HostKeyAlias` …) is ignored;
//! a setup that needs one takes OpenSSH as the SSH program (`ssh_program`).
//!
//! The file is the user's, never the system's (`/etc/ssh/ssh_config`): OpenSSH reads that one
//! after it, for anything the user's leaves unset.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// What `~/.ssh/config` says about one host alias.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshHost {
    pub host_name: String,
    pub user: Option<String>,
    pub port: u16,
    /// `IdentityFile` values as written (tokens and `~` not expanded), in order.
    pub identity_files: Vec<String>,
    pub identities_only: bool,
}

/// How deep `Include`s may nest, as OpenSSH's `READCONF_MAX_DEPTH`.
const MAX_DEPTH: usize = 16;

/// The settings read so far: `None` until a line sets one.
#[derive(Default)]
struct Settings {
    host_name: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    identity_files: Vec<String>,
    identities_only: Option<bool>,
}

/// `alias` as the config file `config` resolves it.
pub fn resolve_in(config: &Path, alias: &str) -> SshHost {
    let alias = alias.to_ascii_lowercase();
    let mut settings = Settings::default();
    read_file(config, &alias, &mut settings, 0);
    let host_name = settings
        .host_name
        .map(|name| expand_host_name(&name, &alias))
        .unwrap_or_else(|| alias.clone());
    SshHost {
        host_name,
        user: settings.user,
        port: settings.port.unwrap_or(22),
        identity_files: settings.identity_files,
        identities_only: settings.identities_only.unwrap_or(false),
    }
}

/// `alias` as the user's `~/.ssh/config` resolves it.
pub fn resolve(alias: &str) -> SshHost {
    match home() {
        Some(home) => resolve_in(&home.join(".ssh").join("config"), alias),
        None => resolve_in(Path::new(""), alias),
    }
}

fn read_file(path: &Path, alias: &str, settings: &mut Settings, depth: usize) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    // Lines before the first `Host` apply to every host.
    let mut active = true;
    for line in text.lines() {
        let Some((keyword, args)) = split_line(line) else {
            continue;
        };
        match keyword.to_ascii_lowercase().as_str() {
            "host" => active = host_matches(&args, alias),
            "match" => active = false,
            _ if !active => {}
            "include" if depth < MAX_DEPTH => {
                for pattern in &args {
                    for file in included_files(pattern) {
                        read_file(&file, alias, settings, depth + 1);
                    }
                }
            }
            "hostname" => first(&mut settings.host_name, args.first().cloned()),
            "user" => first(&mut settings.user, args.first().cloned()),
            "port" => first(
                &mut settings.port,
                args.first().and_then(|port| port.parse().ok()),
            ),
            "identityfile" => {
                if let Some(file) = args.first() {
                    settings.identity_files.push(file.clone());
                }
            }
            "identitiesonly" => first(
                &mut settings.identities_only,
                args.first().map(|value| value.eq_ignore_ascii_case("yes")),
            ),
            _ => {}
        }
    }
}

fn first<T>(slot: &mut Option<T>, value: Option<T>) {
    if slot.is_none() {
        *slot = value;
    }
}

/// A line's keyword and arguments: `Keyword arg …` or `Keyword=arg`, `"…"` quoting an argument;
/// `None` for a blank line or a comment.
fn split_line(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim_start();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let keyword = line[..end].to_string();
    let mut rest = line[end..].trim_start();
    if let Some(after) = rest.strip_prefix('=') {
        rest = after.trim_start();
    }
    let mut args = Vec::new();
    let mut chars = rest.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut arg = String::new();
        if c == '"' {
            chars.next();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                arg.push(c);
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                arg.push(c);
                chars.next();
            }
        }
        args.push(arg);
    }
    Some((keyword, args))
}

/// Whether a `Host` line's patterns take `alias`: one positive pattern matches and no negated
/// one does.
fn host_matches(patterns: &[String], alias: &str) -> bool {
    let mut matched = false;
    for pattern in patterns {
        match pattern.strip_prefix('!') {
            Some(negated) if glob(&negated.to_ascii_lowercase(), alias) => return false,
            Some(_) => {}
            None => matched |= glob(&pattern.to_ascii_lowercase(), alias),
        }
    }
    matched
}

/// OpenSSH's `match_pattern`: `*` any run of characters, `?` any one.
pub(crate) fn glob(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// The files an `Include` argument names: `~` expanded, a relative path under `~/.ssh`, `*` and
/// `?` in its last part matched against that folder's entries (in name order).
fn included_files(pattern: &str) -> Vec<PathBuf> {
    let expanded = expand_tilde(pattern);
    let path = if expanded.has_root() {
        expanded
    } else {
        match home() {
            Some(home) => home.join(".ssh").join(expanded),
            None => return Vec::new(),
        }
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    if !name.contains(['*', '?']) {
        return vec![path];
    }
    let Some(dir) = path.parent() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| glob(&name, &entry.file_name().to_string_lossy()))
        .map(|entry| entry.path())
        .collect();
    files.sort();
    files
}

fn expand_tilde(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ if path == "~" => home().unwrap_or_default(),
        _ => PathBuf::from(path),
    }
}

/// `HostName`'s tokens: `%h` the alias, `%%` a `%`.
fn expand_host_name(name: &str, alias: &str) -> String {
    expand_tokens(name, &|token| match token {
        'h' => Some(alias.to_string()),
        _ => None,
    })
}

/// Replaces `%<token>` by `value(token)` and `%%` by `%`; an unknown token stays as written.
fn expand_tokens(text: &str, value: &dyn Fn(char) -> Option<String>) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some(token) => match value(token) {
                Some(replacement) => out.push_str(&replacement),
                None => {
                    out.push('%');
                    out.push(token);
                }
            },
            None => out.push('%'),
        }
    }
    out
}

/// The identity files to try for `host` (`alias` as written in the remote's URL, `user` the
/// remote user): its `IdentityFile`s with `~` and `%d`, `%h`, `%r`, `%u`, `%%` expanded (a
/// relative path under the home folder), or OpenSSH's default files that libssh2 can use
/// (`id_rsa`, `id_ecdsa`, `id_ed25519`) when it names none.
pub fn identity_paths(host: &SshHost, alias: &str, user: &str) -> Vec<PathBuf> {
    let Some(home) = home() else {
        return Vec::new();
    };
    if host.identity_files.is_empty() {
        let ssh = home.join(".ssh");
        return ["id_rsa", "id_ecdsa", "id_ed25519"]
            .iter()
            .map(|name| ssh.join(name))
            .collect();
    }
    let local_user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let host_name = if host.host_name.is_empty() {
        alias
    } else {
        &host.host_name
    };
    host.identity_files
        .iter()
        .map(|file| {
            let expanded = expand_tokens(file, &|token| match token {
                'd' => Some(home.display().to_string()),
                'h' => Some(host_name.to_string()),
                'r' => Some(user.to_string()),
                'u' => Some(local_user.clone()),
                _ => None,
            });
            let path = expand_tilde(&expanded);
            // OpenSSH on Windows takes `/abs/key` (no drive) as absolute too.
            if path.has_root() {
                path
            } else {
                home.join(path)
            }
        })
        .collect()
}

thread_local! {
    static HOME: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// The folder `~/.ssh` is in for this thread: [`with_home`]'s, else the user's home.
pub fn home() -> Option<PathBuf> {
    HOME.with(|home| home.borrow().clone())
        .or_else(std::env::home_dir)
}

/// Runs `f` with `home` as the folder `~/.ssh` is read from on this thread (tests).
#[doc(hidden)]
pub fn with_home<R>(home: &Path, f: impl FnOnce() -> R) -> R {
    let previous = HOME.with(|slot| slot.replace(Some(home.to_path_buf())));
    struct Restore(Option<PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            HOME.with(|slot| *slot.borrow_mut() = previous);
        }
    }
    let _restore = Restore(previous);
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_takes_stars_and_question_marks() {
        assert!(glob("*.example.com", "git.example.com"));
        assert!(glob("git?", "git1"));
        assert!(glob("*", ""));
        assert!(glob("a*b*c", "aXbYbc"));
        assert!(!glob("git?", "git"));
        assert!(!glob("*.example.com", "example.com"));
        assert!(!glob("a*b", "acb-"));
    }

    #[test]
    fn a_line_splits_into_keyword_and_quoted_arguments() {
        assert_eq!(
            split_line("  Host a \"b c\"  d"),
            Some(("Host".into(), vec!["a".into(), "b c".into(), "d".into()]))
        );
        assert_eq!(
            split_line("Port=22"),
            Some(("Port".into(), vec!["22".into()]))
        );
        assert_eq!(split_line("   # note"), None);
        assert_eq!(split_line(""), None);
    }

    #[test]
    fn tokens_expand_and_an_unknown_one_stays() {
        let value = |token: char| (token == 'h').then(|| "host".to_string());
        assert_eq!(expand_tokens("%h-%%-%x-%", &value), "host-%-%x-%");
    }

    #[test]
    fn a_match_block_is_skipped_until_the_next_host() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = dir.path().join("config");
        std::fs::write(
            &config,
            "Match host alias\n  Port 1\nHost alias\n  Port 2\n",
        )
        .unwrap();
        assert_eq!(resolve_in(&config, "alias").port, 2);
    }

    #[test]
    fn percent_u_is_the_local_user() {
        let home = tempfile::TempDir::new().unwrap();
        let local = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_default();
        let host = SshHost {
            host_name: "h".into(),
            port: 22,
            identity_files: vec!["/keys/%u".into()],
            ..SshHost::default()
        };
        let paths = with_home(home.path(), || identity_paths(&host, "h", "git"));
        assert_eq!(paths, [PathBuf::from(format!("/keys/{local}"))]);
    }

    #[test]
    fn with_home_restores_the_folder_it_replaced() {
        let outer = tempfile::TempDir::new().unwrap();
        let inner = tempfile::TempDir::new().unwrap();
        with_home(outer.path(), || {
            with_home(inner.path(), || assert_eq!(home().unwrap(), inner.path()));
            assert_eq!(home().unwrap(), outer.path());
        });
        assert_eq!(home(), std::env::home_dir());
    }

    #[test]
    fn a_tilde_alone_or_before_a_slash_is_the_home_folder() {
        let home = tempfile::TempDir::new().unwrap();
        with_home(home.path(), || {
            assert_eq!(expand_tilde("~"), home.path());
            assert_eq!(expand_tilde("~/a"), home.path().join("a"));
            assert_eq!(expand_tilde("~a"), PathBuf::from("~a"));
        });
    }

    #[test]
    fn an_include_pattern_reads_the_matching_files_in_name_order() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("b.conf"), "Port 2\nUser b\n").unwrap();
        std::fs::write(dir.path().join("a.conf"), "Port 1\n").unwrap();
        std::fs::write(dir.path().join("c.txt"), "Port 3\nUser c\nHostName c\n").unwrap();
        let config = dir.path().join("config");
        std::fs::write(
            &config,
            format!("Include {}\n", dir.path().join("*.conf").display()),
        )
        .unwrap();

        let host = resolve_in(&config, "alias");

        assert_eq!(
            (host.port, host.user.as_deref(), host.host_name.as_str()),
            (1, Some("b"), "alias")
        );
    }

    /// OpenSSH reads included files 16 levels deep (`READCONF_MAX_DEPTH`) and stops after: a
    /// file that includes itself can't recurse forever.
    #[test]
    fn includes_nest_sixteen_levels_deep_and_no_further() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = |level: usize| dir.path().join(format!("level{level}"));
        for level in 0..=17 {
            std::fs::write(
                file(level),
                format!(
                    "Include {}\nHostName level{level}\n",
                    file(level + 1).display()
                ),
            )
            .unwrap();
        }
        assert_eq!(resolve_in(&file(0), "alias").host_name, "level16");

        let looped = dir.path().join("looped");
        std::fs::write(&looped, format!("Include {}\nPort 2\n", looped.display())).unwrap();
        assert_eq!(resolve_in(&looped, "alias").port, 2);
    }
}
