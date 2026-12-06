//! Proxy and TLS settings for every transfer (#1294); libgit2 reads neither on its own.
//!
//! The proxy is libgit2's automatic lookup (`ProxyOptions::auto`), in git's order:
//! `remote.<name>.proxy`, `http.<url>.proxy`, `http.proxy`, then `https_proxy`/`http_proxy`
//! (also upper case) unless `no_proxy` names the host.
//!
//! TLS as git's `http.c` reads it: `http.sslVerify=false` (or `GIT_SSL_NO_VERIFY`) accepts any
//! certificate, through the certificate callback. `http.sslCAInfo`/`http.sslCAPath` (or
//! `GIT_SSL_CAINFO`/`GIT_SSL_CAPATH`) go into the trust store of libgit2's OpenSSL, which it uses
//! on Linux and the other Unix systems but macOS. That store is the whole process's: the CAs are
//! trusted besides the system's (git trusts only the named ones) and stay trusted until the app
//! quits. On macOS and Windows libgit2 uses the system's TLS and its trust settings, which these
//! two settings don't change.

use std::ffi::OsString;
use std::path::PathBuf;

/// The proxy options every connect, fetch and push passes.
pub(crate) fn proxy_options() -> git2::ProxyOptions<'static> {
    let mut options = git2::ProxyOptions::new();
    options.auto();
    options
}

/// Refuses a transfer to the plain `http://` `url` of the remote `remote_name` while a proxy
/// applies to it (#1312): libgit2 1.9 (`httpclient.c`'s `http_client_connect`) goes through the
/// proxy only for `https://` and writes a plain `http://` request in the proxy's form straight
/// to the remote's host, around the proxy the user set. Nothing is sent then; the error's
/// message is [`crate::remote::PLAIN_HTTP_PROXY_ERROR`]. On Windows libgit2's HTTP is WinHTTP,
/// which uses the proxy for `http://` too.
pub(crate) fn refuse_plain_http_through_proxy(
    config: &git2::Config,
    remote_name: Option<&str>,
    url: &str,
) -> Result<(), git2::Error> {
    if cfg!(windows) {
        return Ok(());
    }
    match plain_http_proxy_with(config, remote_name, url, &|name| std::env::var_os(name)) {
        Some(_) => Err(git2::Error::from_str(crate::remote::PLAIN_HTTP_PROXY_ERROR)),
        None => Ok(()),
    }
}

/// The proxy libgit2's automatic lookup (`git_remote__http_proxy`) picks for a transfer to the
/// plain `http://` `url` of the remote `remote_name`; `None` for another scheme, or when no
/// proxy applies. Its order: `remote.<name>.proxy`, `http.<url>.proxy` for the URL and each
/// shorter prefix of its path down to the host, `http.proxy`, then `http_proxy` (else
/// `HTTP_PROXY`) unless `no_proxy` (else `NO_PROXY`) names the host. The first value found
/// decides, an empty one meaning no proxy.
fn plain_http_proxy_with(
    config: &git2::Config,
    remote_name: Option<&str>,
    url: &str,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let proxy = configured_proxy(config, remote_name, &url).or_else(|| {
        let proxy = env("http_proxy").or_else(|| env("HTTP_PROXY"))?;
        let no_proxy = env("no_proxy").or_else(|| env("NO_PROXY"));
        let bypassed = no_proxy.is_some_and(|list| {
            list.to_string_lossy()
                .split(',')
                .any(|pattern| matches_no_proxy(&url, pattern))
        });
        (!bypassed).then(|| proxy.to_string_lossy().into_owned())
    })?;
    (!proxy.is_empty()).then_some(proxy)
}

/// The proxy git config sets for `url`, by libgit2's `http_proxy_config`.
fn configured_proxy(
    config: &git2::Config,
    remote_name: Option<&str>,
    url: &url::Url,
) -> Option<String> {
    // A key written without a value counts as unset, as for libgit2.
    let read = |key: &str| {
        config
            .get_entry(key)
            .ok()
            .filter(git2::ConfigEntry::has_value)
            .and_then(|entry| entry.value().ok().map(str::to_string))
    };
    if let Some(name) = remote_name.filter(|name| !name.is_empty()) {
        if let Some(proxy) = read(&format!("remote.{name}.proxy")) {
            return Some(proxy);
        }
    }
    let mut path = url.path().to_string();
    loop {
        if let Some(proxy) = read(&format!("http.{}.proxy", url_with_path(url, &path))) {
            return Some(proxy);
        }
        if path.is_empty() {
            break;
        }
        // libgit2's `url_config_trim`: a trailing `/`, else the last segment.
        if path.ends_with('/') {
            path.pop();
        } else {
            path.truncate(path.rfind('/').map_or(0, |slash| slash + 1));
        }
    }
    read("http.proxy")
}

/// `url` as libgit2's `git_net_url_fmt` writes it, with `path` for its path.
fn url_with_path(url: &url::Url, path: &str) -> String {
    let mut text = format!("{}://", url.scheme());
    if !url.username().is_empty() {
        text.push_str(url.username());
        if let Some(password) = url.password() {
            text.push(':');
            text.push_str(password);
        }
        text.push('@');
    }
    text.push_str(url.host_str().unwrap_or_default());
    if let Some(port) = url.port() {
        text.push_str(&format!(":{port}"));
    }
    text.push_str(path);
    if let Some(query) = url.query() {
        text.push('?');
        text.push_str(query);
    }
    text
}

/// libgit2's `matches_pattern` for one `no_proxy` entry, untrimmed: `*`, a host, or a domain
/// with a leading `.` or `*.` that also matches the domain itself; `:<port>` must match too.
fn matches_no_proxy(url: &url::Url, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    if pattern == "*" {
        return true;
    }
    let (wildcard, domain) = match pattern.strip_prefix("*.") {
        Some(domain) => (true, domain),
        None => match pattern.strip_prefix('.') {
            Some(domain) => (true, domain),
            None => (false, pattern),
        },
    };
    let (domain, port) = match domain.split_once(':') {
        Some((domain, port)) => (domain, Some(port)),
        None => (domain, None),
    };
    let url_port = url.port_or_known_default().map(|port| port.to_string());
    if port.is_some_and(|port| !port.is_empty() && url_port.as_deref() != Some(port)) {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    if !wildcard {
        return host == domain;
    }
    match host.strip_suffix(domain) {
        Some("") => true,
        Some(rest) => rest.ends_with('.'),
        None => false,
    }
}

/// `http.sslVerify`, `http.sslCAInfo` and `http.sslCAPath`, with git's environment overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TlsSettings {
    pub verify: bool,
    // Read only where libgit2 uses OpenSSL (`trust_cas`).
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
    pub ca_file: Option<PathBuf>,
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
    pub ca_path: Option<PathBuf>,
}

impl TlsSettings {
    /// The settings `config` and the environment give, with their CAs already trusted.
    pub(crate) fn prepare(config: &git2::Config) -> Result<Self, git2::Error> {
        let settings = Self::read_with(config, &|name| std::env::var_os(name));
        settings.trust_cas()?;
        Ok(settings)
    }

    fn read_with(config: &git2::Config, env: &dyn Fn(&str) -> Option<OsString>) -> Self {
        let path = |setting: &str, variable: &str| {
            env(variable)
                .map(PathBuf::from)
                .or_else(|| config.get_path(setting).ok())
                .filter(|path| !path.as_os_str().is_empty())
        };
        Self {
            verify: config.get_bool("http.sslVerify").unwrap_or(true)
                && env("GIT_SSL_NO_VERIFY").is_none(),
            ca_file: path("http.sslCAInfo", "GIT_SSL_CAINFO"),
            ca_path: path("http.sslCAPath", "GIT_SSL_CAPATH"),
        }
    }

    /// With `verify` off, a server's certificate is accepted whatever libgit2 found. An SSH host
    /// key is never the TLS settings' business.
    pub(crate) fn check_certificates(&self, callbacks: &mut git2::RemoteCallbacks<'_>) {
        if self.verify {
            return;
        }
        callbacks.certificate_check(|certificate, _host| {
            Ok(match certificate.as_x509() {
                Some(_) => git2::CertificateCheckStatus::CertificateOk,
                None => git2::CertificateCheckStatus::CertificatePassthrough,
            })
        });
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn trust_cas(&self) -> Result<(), git2::Error> {
        use std::sync::Mutex;
        static TRUSTED: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(Vec::new());
        let mut trusted = TRUSTED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let wanted = [(&self.ca_file, true), (&self.ca_path, false)];
        for (path, file) in wanted {
            let Some(path) = path else { continue };
            let entry = (path.clone(), file);
            if trusted.contains(&entry) {
                continue;
            }
            // SAFETY: libgit2 adds the locations to its OpenSSL context's store, which OpenSSL
            // locks itself; `TRUSTED` keeps this process's own calls one at a time.
            unsafe {
                match file {
                    true => git2::opts::set_ssl_cert_file(path)?,
                    false => git2::opts::set_ssl_cert_dir(path)?,
                }
            }
            trusted.push(entry);
        }
        Ok(())
    }

    #[cfg(not(all(unix, not(target_os = "macos"))))]
    fn trust_cas(&self) -> Result<(), git2::Error> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(text: &str) -> (tempfile::TempDir, git2::Config) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config");
        std::fs::write(&path, text).unwrap();
        let mut config = git2::Config::new().unwrap();
        config
            .add_file(&path, git2::ConfigLevel::Local, false)
            .unwrap();
        (dir, config)
    }

    fn no_env(_: &str) -> Option<OsString> {
        None
    }

    #[test]
    fn without_settings_certificates_are_checked_against_the_system_s_cas() {
        let (_dir, config) = config("");
        assert_eq!(
            TlsSettings::read_with(&config, &no_env),
            TlsSettings {
                verify: true,
                ca_file: None,
                ca_path: None,
            }
        );
    }

    #[test]
    fn the_config_names_the_cas_and_turns_the_check_off() {
        let (_dir, config) =
            config("[http]\n\tsslVerify = false\n\tsslCAInfo = /a/ca.pem\n\tsslCAPath = /a/cas\n");
        assert_eq!(
            TlsSettings::read_with(&config, &no_env),
            TlsSettings {
                verify: false,
                ca_file: Some(PathBuf::from("/a/ca.pem")),
                ca_path: Some(PathBuf::from("/a/cas")),
            }
        );
    }

    /// As git's `http.c`: `GIT_SSL_CAINFO`/`GIT_SSL_CAPATH` win over the config, and
    /// `GIT_SSL_NO_VERIFY` turns the check off whatever its value, even an empty one.
    #[test]
    fn the_environment_wins_over_the_config() {
        let (_dir, config) =
            config("[http]\n\tsslVerify = true\n\tsslCAInfo = /a/ca.pem\n\tsslCAPath = /a/cas\n");
        let env = |name: &str| match name {
            "GIT_SSL_NO_VERIFY" => Some(OsString::new()),
            "GIT_SSL_CAINFO" => Some(OsString::from("/b/ca.pem")),
            "GIT_SSL_CAPATH" => Some(OsString::from("/b/cas")),
            _ => None,
        };
        assert_eq!(
            TlsSettings::read_with(&config, &env),
            TlsSettings {
                verify: false,
                ca_file: Some(PathBuf::from("/b/ca.pem")),
                ca_path: Some(PathBuf::from("/b/cas")),
            }
        );
    }

    fn proxy(config_text: &str, url: &str, env: &[(&str, &str)]) -> Option<String> {
        let (_dir, config) = config(config_text);
        let env = |name: &str| {
            env.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        };
        plain_http_proxy_with(&config, Some("origin"), url, &env)
    }

    const URL: &str = "http://example.com/group/repo.git";

    /// libgit2's `git_remote__http_proxy` order (#1312): `remote.<name>.proxy`, then
    /// `http.<url>.proxy` from the whole URL down to its host, then `http.proxy`.
    #[test]
    fn the_config_names_the_proxy_in_libgit2_s_order() {
        assert_eq!(proxy("", URL, &[]), None);
        assert_eq!(
            proxy("[http]\n\tproxy = http://p:1\n", URL, &[]),
            Some("http://p:1".into())
        );
        assert_eq!(
            proxy(
                "[http]\n\tproxy = http://p:1\n[remote \"origin\"]\n\tproxy = http://r:2\n",
                URL,
                &[]
            ),
            Some("http://r:2".into())
        );
        assert_eq!(
            proxy(
                "[http]\n\tproxy = http://p:1\n[http \"http://example.com/group/\"]\n\tproxy = http://u:3\n",
                URL,
                &[]
            ),
            Some("http://u:3".into())
        );
        assert_eq!(
            proxy(
                "[http]\n\tproxy = http://p:1\n[http \"http://example.com\"]\n\tproxy = http://h:4\n",
                URL,
                &[]
            ),
            Some("http://h:4".into())
        );
        assert_eq!(
            proxy(
                "[http]\n\tproxy = http://p:1\n[http \"http://other.org/\"]\n\tproxy = http://o:5\n",
                URL,
                &[]
            ),
            Some("http://p:1".into())
        );
    }

    /// An empty value is a setting too: it ends the lookup with no proxy.
    #[test]
    fn an_empty_proxy_setting_turns_the_proxy_off() {
        let text = "[http]\n\tproxy = http://p:1\n[remote \"origin\"]\n\tproxy =\n";
        assert_eq!(proxy(text, URL, &[("http_proxy", "http://e:6")]), None);
    }

    #[test]
    fn only_a_plain_http_url_is_looked_up() {
        let text = "[http]\n\tproxy = http://p:1\n";
        assert_eq!(proxy(text, "https://example.com/repo.git", &[]), None);
        assert_eq!(proxy(text, "ssh://example.com/repo.git", &[]), None);
        assert_eq!(proxy(text, "/srv/repo.git", &[]), None);
        assert_eq!(
            proxy(text, "HTTP://example.com/r", &[]),
            Some("http://p:1".into())
        );
    }

    /// Without a setting: `http_proxy`, else `HTTP_PROXY` (never `https_proxy`), unless
    /// `no_proxy` (else `NO_PROXY`) names the host as libgit2 matches it.
    #[test]
    fn the_environment_names_the_proxy_unless_no_proxy_names_the_host() {
        let e = "http://e:6";
        assert_eq!(proxy("", URL, &[("http_proxy", e)]), Some(e.into()));
        assert_eq!(proxy("", URL, &[("HTTP_PROXY", e)]), Some(e.into()));
        assert_eq!(proxy("", URL, &[("https_proxy", e)]), None);
        assert_eq!(
            proxy("[http]\n\tproxy = http://p:1\n", URL, &[("http_proxy", e)]),
            Some("http://p:1".into())
        );
        for (no_proxy, bypassed) in [
            ("example.com", true),
            ("other.org,example.com", true),
            ("other.org, example.com", false),
            (".example.com", true),
            ("*", true),
            ("example.com:8080", false),
            ("example.com:80", true),
            ("ample.com", false),
            ("other.org", false),
        ] {
            let found = proxy("", URL, &[("http_proxy", e), ("no_proxy", no_proxy)]);
            assert_eq!(found.is_none(), bypassed, "no_proxy={no_proxy}");
        }
        let sub = "http://git.example.com/r";
        assert_eq!(
            proxy("", sub, &[("http_proxy", e), ("NO_PROXY", ".example.com")]),
            None
        );
        assert_eq!(
            proxy("", sub, &[("http_proxy", e), ("no_proxy", "*.example.com")]),
            None
        );
    }

    #[test]
    fn an_empty_setting_names_no_ca() {
        let (_dir, config) = config("[http]\n\tsslCAInfo = /a/ca.pem\n\tsslCAPath =\n");
        let env = |name: &str| (name == "GIT_SSL_CAINFO").then(OsString::new);
        assert_eq!(
            TlsSettings::read_with(&config, &env),
            TlsSettings {
                verify: true,
                ca_file: None,
                ca_path: None,
            }
        );
    }
}
