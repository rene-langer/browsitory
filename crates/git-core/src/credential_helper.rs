//! git's credential helpers for HTTP(S) transfers (#1464), as `git credential fill`/`approve`/
//! `reject` run them: Git Credential Manager, `osxkeychain`, `libsecret`, `gh auth
//! git-credential`, `store` and the like.
//!
//! [`WithHelpers`] wraps the transfer's own provider (Browsitory's saved credentials): only when
//! that has none for the URL (`MISSING_CREDENTIAL_ERROR`) are the helpers asked, in order, until
//! one completes the user name and password (a `quit` stops). The server taking the credential
//! (the connection the transfer opens succeeds, or the transfer ends without a refusal) sends it
//! to every helper with `store`; a refusal (libgit2 asking again for the same URL) sends `erase`
//! and fails the transfer as a missing credential. A credential saved in Browsitory is never
//! handed to the helpers.
//!
//! The helpers come from the user's config only (ProgramData, system, XDG, global;
//! `network::UserLevels`), in git's order, plus git's `GIT_CONFIG_COUNT` variables on top; never
//! from the repository's own config, which arrives with the folder and would choose a program to
//! run. `credential.helper` and `credential.<url>.helper` (git's URL matching, a partial `<url>`
//! such as a bare host included) accumulate in that order, an empty value dropping the ones
//! before it (a key without a value, which git refuses, is skipped); `credential.useHttpPath` decides whether the request carries the path.
//!
//! Each helper runs as git runs it (`!command` and absolute paths as written, a bare name as
//! `git credential-<name>`), through `sh -c` (Git for Windows' `sh.exe` on Windows), from the
//! user's home folder rather than the repository, so a repository's config can't reach a `git`
//! the helper starts. A background fetch (`ssh_program::NoPrompts`) asks only helpers that ran
//! for a transfer the user started in this process, sets `GIT_TERMINAL_PROMPT=0` and
//! `GCM_INTERACTIVE=never`, and gives a helper less time.

use std::ffi::OsString;
use std::process::Command;
use std::time::Duration;

use git2::{Cred, CredentialType};
use url::Url;

use crate::process::{run_captured_split, REPO_PINNING_ENV};
use crate::remote::{CredentialProvider, RemoteAuthMode, MISSING_CREDENTIAL_ERROR};

/// How long a helper the user is waiting for may take: Git Credential Manager may be waiting
/// for a sign-in in the browser.
const INTERACTIVE_TIMEOUT: Duration = Duration::from_secs(300);
/// How long a helper may take for a background fetch, which asks for no sign-in.
const BACKGROUND_TIMEOUT: Duration = Duration::from_secs(30);
const OUTPUT_LIMIT: usize = 64 << 10;

/// A config entry: its name as written (or as libgit2 normalizes it) and its value (`None`
/// for a key written without one).
type Entry = (String, Option<String>);

/// The `credential.*` entries of `config`'s user levels, lowest priority first and in file
/// order within a level, then those `GIT_CONFIG_COUNT`/`GIT_CONFIG_KEY_<n>`/
/// `GIT_CONFIG_VALUE_<n>` set (git's command-line level).
pub(crate) fn user_entries(
    config: &git2::Config,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Vec<Entry> {
    let mut entries = Vec::new();
    for level in crate::network::UserLevels::of(config).lowest_first() {
        let Ok(mut found) = level.entries(Some("^credential\\.")) else {
            continue;
        };
        while let Some(Ok(entry)) = found.next() {
            let Ok(name) = entry.name() else { continue };
            let value = entry
                .has_value()
                .then(|| entry.value().ok().map(str::to_string))
                .flatten();
            entries.push((name.to_string(), value));
        }
    }
    let text = |name: &str| env(name).and_then(|value| value.into_string().ok());
    let count = text("GIT_CONFIG_COUNT")
        .and_then(|count| count.trim().parse::<usize>().ok())
        .unwrap_or(0);
    for index in 0..count {
        let Some(key) = text(&format!("GIT_CONFIG_KEY_{index}")) else {
            break;
        };
        let value = text(&format!("GIT_CONFIG_VALUE_{index}"));
        if split_key(&key).is_some_and(|(section, _, _)| section.eq_ignore_ascii_case("credential"))
        {
            entries.push((key, value));
        }
    }
    entries
}

/// `section`, `subsection` (empty when there is none) and `variable` of a config key.
fn split_key(key: &str) -> Option<(&str, &str, &str)> {
    let first = key.find('.')?;
    let last = key.rfind('.')?;
    let subsection = if first == last {
        ""
    } else {
        &key[first + 1..last]
    };
    Some((&key[..first], subsection, &key[last + 1..]))
}

/// What a request to the helpers is about: git's `struct credential`, the fields helpers read
/// and answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Credential {
    pub protocol: String,
    pub host: String,
    pub path: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub password_expiry_utc: Option<String>,
    pub oauth_refresh_token: Option<String>,
}

impl Credential {
    /// The request for `url`, its path kept for matching `credential.<url>` keys.
    fn for_url(url: &Url, username: Option<&str>) -> Self {
        let mut host = url.host_str().unwrap_or_default().to_string();
        if let Some(port) = url.port() {
            host.push_str(&format!(":{port}"));
        }
        let path = url.path().trim_start_matches('/');
        let username = username
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .or_else(|| (!url.username().is_empty()).then(|| url.username().to_string()));
        Self {
            protocol: url.scheme().to_string(),
            host,
            path: (!path.is_empty()).then(|| path.to_string()),
            username,
            ..Self::default()
        }
    }

    /// The request as git's `credential_write` sends it to a helper.
    fn to_text(&self) -> String {
        let mut text = String::new();
        let mut line = |key: &str, value: Option<&str>| {
            if let Some(value) = value {
                text.push_str(&format!("{key}={value}\n"));
            }
        };
        line("protocol", Some(&self.protocol));
        line("host", Some(&self.host));
        line("path", self.path.as_deref());
        line("username", self.username.as_deref());
        line("password", self.password.as_deref());
        line("password_expiry_utc", self.password_expiry_utc.as_deref());
        line("oauth_refresh_token", self.oauth_refresh_token.as_deref());
        text.push('\n');
        text
    }

    /// Takes a helper's answer (git's `credential_read`): returns whether it said `quit`.
    fn read_answer(&mut self, answer: &str) -> bool {
        let mut quit = false;
        for line in answer.lines() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.is_empty() {
                break;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.to_string();
            match key {
                "username" => self.username = Some(value),
                "password" => self.password = Some(value),
                "password_expiry_utc" => self.password_expiry_utc = Some(value),
                "oauth_refresh_token" => self.oauth_refresh_token = Some(value),
                "quit" => quit = git2::Config::parse_bool(value).unwrap_or(false),
                _ => {}
            }
        }
        quit
    }

    fn complete(&self) -> bool {
        self.username.is_some() && self.password.is_some()
    }
}

/// The helpers and `useHttpPath` `entries` set for `request`, by git's `credential_apply_config`.
fn helpers_for(entries: &[Entry], request: &Credential) -> (Vec<String>, bool) {
    let mut helpers = Vec::new();
    let mut use_http_path = false;
    for (name, value) in entries {
        let Some((section, subsection, variable)) = split_key(name) else {
            continue;
        };
        if !section.eq_ignore_ascii_case("credential")
            || (!subsection.is_empty() && !url_matches(subsection, request))
        {
            continue;
        }
        if variable.eq_ignore_ascii_case("helper") {
            // git refuses a helper key without a value; it is skipped here.
            match value.as_deref() {
                None => {}
                Some("") => helpers.clear(),
                Some(helper) => helpers.push(helper.to_string()),
            }
        } else if variable.eq_ignore_ascii_case("useHttpPath") {
            use_http_path = match value {
                None => true,
                Some(value) => git2::Config::parse_bool(value.as_str()).unwrap_or(false),
            };
        }
    }
    (helpers, use_http_path)
}

/// Whether the `<url>` of a `credential.<url>.*` key matches `request`: git's `urlmatch` for a
/// full URL (scheme, user, host with `*` labels, port, path prefix by segments), else its
/// partial match (each part the pattern has, equal).
fn url_matches(pattern: &str, request: &Credential) -> bool {
    if !pattern.contains("://") {
        return partial_url_matches(pattern, request);
    }
    let Ok(pattern) = Url::parse(pattern) else {
        return false;
    };
    let Ok(target) = Url::parse(&format!(
        "{}://{}/{}",
        request.protocol,
        request.host,
        request.path.as_deref().unwrap_or_default()
    )) else {
        return false;
    };
    let user_matches =
        pattern.username().is_empty() || request.username.as_deref() == Some(pattern.username());
    let wanted = pattern.path().trim_end_matches('/');
    let path = target.path();
    pattern.scheme() == target.scheme()
        && user_matches
        && host_matches(
            pattern.host_str().unwrap_or_default(),
            target.host_str().unwrap_or_default(),
        )
        && pattern.port_or_known_default() == target.port_or_known_default()
        && (wanted.is_empty() || path == wanted || path.starts_with(&format!("{wanted}/")))
}

/// `pattern`'s host labels against `host`'s, a label of `*` (or with `*` in it) matching any
/// text within one label.
fn host_matches(pattern: &str, host: &str) -> bool {
    let wanted: Vec<&str> = pattern.split('.').collect();
    let labels: Vec<&str> = host.split('.').collect();
    wanted.len() == labels.len()
        && wanted
            .iter()
            .zip(&labels)
            .all(|(wanted, label)| glob_matches(wanted, label))
}

fn glob_matches(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern.eq_ignore_ascii_case(text),
        Some((head, rest)) => {
            text.len() >= head.len()
                && text[..head.len()].eq_ignore_ascii_case(head)
                && (head.len()..=text.len()).any(|start| glob_matches(rest, &text[start..]))
        }
    }
}

/// git's `match_partial_url`: `[protocol://][user@]host[/path]` without a scheme, every part
/// given equal to the request's.
fn partial_url_matches(pattern: &str, request: &Credential) -> bool {
    let (authority, path) = pattern.split_once('/').unwrap_or((pattern, ""));
    let (user, host) = match authority.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, authority),
    };
    (host.is_empty() || host.eq_ignore_ascii_case(&request.host))
        && user.is_none_or(|user| request.username.as_deref() == Some(user))
        && (path.is_empty() || request.path.as_deref() == Some(path))
}

/// The shell command git runs for `helper` and `operation` (`run_credential_helper`).
fn helper_command(helper: &str, operation: &str) -> String {
    let base = if let Some(command) = helper.strip_prefix('!') {
        command.to_string()
    } else if std::path::Path::new(helper).is_absolute() {
        helper.to_string()
    } else {
        format!("git credential-{helper}")
    };
    format!("{base} {operation}")
}

/// Runs `helper` for `operation` with `request` on its stdin; its stdout, `None` when it
/// couldn't start or ran out of time.
fn run(
    helper: &str,
    operation: &str,
    request: &Credential,
    cancel: &dyn Fn() -> bool,
) -> Option<String> {
    let prompts = crate::ssh_program::prompts_allowed();
    #[cfg(unix)]
    let mut command = Command::new("sh");
    #[cfg(windows)]
    let mut command = Command::new(crate::process::find_sh()?);
    command.arg("-c").arg(helper_command(helper, operation));
    for key in REPO_PINNING_ENV {
        command.env_remove(key);
    }
    if let Some(home) = std::env::home_dir().filter(|home| home.is_dir()) {
        command.current_dir(home);
    } else {
        command.current_dir(std::env::temp_dir());
    }
    if !prompts {
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never");
    }
    let timeout = if prompts {
        INTERACTIVE_TIMEOUT
    } else {
        BACKGROUND_TIMEOUT
    };
    let captured = run_captured_split(
        command,
        Some(request.to_text().as_bytes()),
        cancel,
        timeout,
        OUTPUT_LIMIT,
        OUTPUT_LIMIT,
    )
    .ok()?;
    if captured.timed_out {
        return None;
    }
    Some(String::from_utf8_lossy(&captured.stdout).into_owned())
}

/// The helpers that ran for a transfer the user started, in this process. A helper may make the
/// system ask to unlock its store (a keychain, a keyring), so the background fetch asks only
/// these, as it reads Browsitory's own store only after the user's transfer did
/// (`repo-service`'s `CredentialSession`).
fn ran_for_the_user() -> std::sync::MutexGuard<'static, Vec<String>> {
    static RAN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    RAN.lock().unwrap_or_else(|error| error.into_inner())
}

/// A credential a helper gave for one URL, and what became of it.
struct Given {
    url: String,
    helpers: Vec<String>,
    credential: Credential,
    /// The server took it, and it was sent to the helpers with `store`.
    stored: bool,
}

/// The transfer's provider with git's credential helpers behind it (see the module docs).
pub(crate) struct WithHelpers<'a> {
    inner: &'a mut dyn CredentialProvider,
    entries: Vec<Entry>,
    cancel: &'a dyn Fn() -> bool,
    given: Vec<Given>,
}

impl<'a> WithHelpers<'a> {
    /// `inner` with the helpers of `config`'s user levels and the environment behind it.
    pub(crate) fn new(
        inner: &'a mut dyn CredentialProvider,
        config: &git2::Config,
        cancel: &'a dyn Fn() -> bool,
    ) -> Self {
        Self {
            inner,
            entries: user_entries(config, &|name| std::env::var_os(name)),
            cancel,
            given: Vec::new(),
        }
    }

    /// Asks the helpers for `url`; `None` when none completes the credential.
    fn fill(&mut self, url: &Url, username: Option<&str>) -> Option<Given> {
        let mut request = Credential::for_url(url, username);
        let (mut helpers, use_http_path) = helpers_for(&self.entries, &request);
        if !use_http_path {
            request.path = None;
        }
        let prompts = crate::ssh_program::prompts_allowed();
        if !prompts {
            let ran = ran_for_the_user();
            helpers.retain(|helper| ran.contains(helper));
        }
        for helper in &helpers {
            let Some(answer) = run(helper, "get", &request, self.cancel) else {
                continue;
            };
            if prompts {
                let mut ran = ran_for_the_user();
                if !ran.contains(helper) {
                    ran.push(helper.clone());
                }
            }
            if request.read_answer(&answer) {
                return None;
            }
            if request.complete() {
                break;
            }
        }
        request.complete().then(|| Given {
            url: url.to_string(),
            helpers,
            credential: request,
            stored: false,
        })
    }

    fn send(&self, given: &Given, operation: &str) {
        for helper in &given.helpers {
            let _ = run(helper, operation, &given.credential, self.cancel);
        }
    }

    fn store(&self, given: &Given) {
        let expired = given
            .credential
            .password_expiry_utc
            .as_deref()
            .and_then(|expiry| expiry.trim().parse::<u64>().ok())
            .is_some_and(|expiry| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .is_ok_and(|now| now.as_secs() > expiry)
            });
        if !expired {
            self.send(given, "store");
        }
    }
}

impl CredentialProvider for WithHelpers<'_> {
    fn credential(
        &mut self,
        url: &str,
        username: Option<&str>,
        allowed: CredentialType,
    ) -> Result<Cred, git2::Error> {
        let parsed = Url::parse(url)
            .ok()
            .filter(|parsed| matches!(parsed.scheme(), "http" | "https"));
        let Some(parsed) = parsed.filter(|_| allowed.is_user_pass_plaintext()) else {
            return self.inner.credential(url, username, allowed);
        };
        let key = parsed.to_string();
        if let Some(index) = self.given.iter().position(|given| given.url == key) {
            if self.given[index].stored {
                let credential = &self.given[index].credential;
                return Cred::userpass_plaintext(
                    credential.username.as_deref().unwrap_or_default(),
                    credential.password.as_deref().unwrap_or_default(),
                );
            }
            // libgit2 asks again for a URL only when the server refused what it got.
            let refused = self.given.remove(index);
            self.send(&refused, "erase");
            return Err(git2::Error::from_str(MISSING_CREDENTIAL_ERROR));
        }
        match self.inner.credential(url, username, allowed) {
            Err(error) if error.message() == MISSING_CREDENTIAL_ERROR => {}
            other => return other,
        }
        let Some(given) = self.fill(&parsed, username) else {
            return Err(git2::Error::from_str(MISSING_CREDENTIAL_ERROR));
        };
        let credential = Cred::userpass_plaintext(
            given.credential.username.as_deref().unwrap_or_default(),
            given.credential.password.as_deref().unwrap_or_default(),
        );
        self.given.push(given);
        credential
    }

    fn swap_profile(&mut self, profile: Option<RemoteAuthMode>) -> Option<RemoteAuthMode> {
        self.inner.swap_profile(profile)
    }

    fn accepted(&mut self) {
        let mut given = std::mem::take(&mut self.given);
        for entry in &mut given {
            if !entry.stored {
                self.store(entry);
                entry.stored = true;
            }
        }
        self.given = given;
        self.inner.accepted();
    }

    fn asks_helpers(&self) -> bool {
        true
    }
}

impl Drop for WithHelpers<'_> {
    /// A credential the server never refused, on a transfer that ended without telling
    /// `accepted` (a submodule's fetch), is stored as git stores one after a success.
    fn drop(&mut self) {
        for given in std::mem::take(&mut self.given) {
            if !given.stored {
                self.store(&given);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(url: &str) -> Credential {
        Credential::for_url(&Url::parse(url).unwrap(), None)
    }

    #[test]
    fn a_full_url_pattern_matches_by_scheme_host_port_and_path_prefix() {
        let target = request("https://git.example.com/org/repo.git");
        assert!(url_matches("https://git.example.com", &target));
        assert!(url_matches("https://git.example.com/", &target));
        assert!(url_matches("https://git.example.com/org", &target));
        assert!(url_matches("https://git.example.com:443/org/", &target));
        assert!(url_matches("https://*.example.com", &target));
        assert!(!url_matches("https://example.com", &target));
        assert!(!url_matches("http://git.example.com", &target));
        assert!(!url_matches("https://git.example.com:8443", &target));
        assert!(!url_matches("https://git.example.com/or", &target));
        assert!(!url_matches("https://git.example.com/other", &target));
        assert!(!url_matches("https://bob@git.example.com", &target));
    }

    #[test]
    fn a_pattern_with_a_user_matches_only_that_user() {
        let target = Credential::for_url(
            &Url::parse("https://git.example.com/repo").unwrap(),
            Some("bob"),
        );
        assert!(url_matches("https://bob@git.example.com", &target));
        assert!(!url_matches("https://alice@git.example.com", &target));
        assert!(url_matches("bob@git.example.com", &target));
        assert!(!url_matches("alice@git.example.com", &target));
    }

    #[test]
    fn a_partial_pattern_matches_the_parts_it_names() {
        let target = request("https://git.example.com:8443/org/repo.git");
        assert!(url_matches("git.example.com:8443", &target));
        assert!(url_matches("GIT.example.com:8443", &target));
        assert!(url_matches("git.example.com:8443/org/repo.git", &target));
        assert!(!url_matches("git.example.com", &target));
        assert!(!url_matches("git.example.com:8443/org", &target));
    }

    #[test]
    fn a_wildcard_label_matches_within_one_label_only() {
        assert!(host_matches("*.example.com", "git.example.com"));
        assert!(host_matches("g*t.example.com", "git.example.com"));
        assert!(!host_matches("*.example.com", "a.git.example.com"));
        assert!(!host_matches("*.example.com", "example.com"));
        assert!(!host_matches("x*.example.com", "git.example.com"));
    }

    #[test]
    fn the_helper_command_is_git_s() {
        assert_eq!(helper_command("!f() { :; }; f", "get"), "f() { :; }; f get");
        assert_eq!(
            helper_command("store --file=/x", "erase"),
            "git credential-store --file=/x erase"
        );
        #[cfg(unix)]
        assert_eq!(helper_command("/usr/bin/h", "store"), "/usr/bin/h store");
    }

    #[test]
    fn an_answer_overwrites_fields_up_to_a_blank_line() {
        let mut credential = request("https://h/");
        credential.username = Some("old".into());
        let quit = credential.read_answer(
            "username=new\r\npassword=a=b\npassword_expiry_utc=5\nnoise\n\nusername=late\n",
        );
        assert!(!quit);
        assert_eq!(credential.username.as_deref(), Some("new"));
        assert_eq!(credential.password.as_deref(), Some("a=b"));
        assert_eq!(credential.password_expiry_utc.as_deref(), Some("5"));
        assert!(credential.read_answer("quit=true\n"));
        assert!(!credential.read_answer("quit=0\n"));
    }

    #[test]
    fn a_request_writes_only_the_fields_it_has() {
        let mut credential = request("https://h:8443/p");
        assert_eq!(
            credential.to_text(),
            "protocol=https\nhost=h:8443\npath=p\n\n"
        );
        credential.path = None;
        credential.username = Some("u".into());
        credential.password = Some("p".into());
        credential.oauth_refresh_token = Some("r".into());
        assert_eq!(
            credential.to_text(),
            "protocol=https\nhost=h:8443\nusername=u\npassword=p\noauth_refresh_token=r\n\n"
        );
    }

    #[test]
    fn helpers_accumulate_and_an_empty_value_resets_them() {
        let target = request("https://h/");
        let entries: Vec<Entry> = vec![
            ("credential.helper".into(), Some("a".into())),
            ("credential.helper".into(), Some(String::new())),
            ("credential.helper".into(), None),
            ("credential.helper".into(), Some("b".into())),
            ("credential.https://other.helper".into(), Some("c".into())),
            ("credential.https://h.helper".into(), Some("d".into())),
            ("credential.usehttppath".into(), Some("yes".into())),
        ];
        assert_eq!(
            helpers_for(&entries, &target),
            (vec!["b".to_string(), "d".to_string()], true)
        );
        let reset: Vec<Entry> = vec![
            ("credential.helper".into(), Some("a".into())),
            ("credential.helper".into(), Some(String::new())),
            ("credential.useHttpPath".into(), None),
            ("other.helper".into(), Some("x".into())),
        ];
        assert_eq!(helpers_for(&reset, &target), (Vec::<String>::new(), true));
    }

    #[test]
    fn the_environment_s_config_comes_after_the_files() {
        let config = git2::Config::new().unwrap();
        let env = |name: &str| -> Option<OsString> {
            match name {
                "GIT_CONFIG_COUNT" => Some("3".into()),
                "GIT_CONFIG_KEY_0" => Some("credential.helper".into()),
                "GIT_CONFIG_VALUE_0" => Some("one".into()),
                "GIT_CONFIG_KEY_1" => Some("core.editor".into()),
                "GIT_CONFIG_VALUE_1" => Some("vi".into()),
                "GIT_CONFIG_KEY_2" => Some("Credential.https://h.Helper".into()),
                "GIT_CONFIG_VALUE_2" => Some("two".into()),
                _ => None,
            }
        };
        assert_eq!(
            user_entries(&config, &env),
            vec![
                ("credential.helper".to_string(), Some("one".to_string())),
                (
                    "Credential.https://h.Helper".to_string(),
                    Some("two".to_string())
                ),
            ]
        );
    }
}
