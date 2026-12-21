//! Proxy, TLS and extra HTTP header settings for every transfer (#1294, #1405); libgit2 reads
//! none of them on its own.
//!
//! The proxy and TLS settings come from the user's config only (global, XDG, system;
//! `tools::USER_LEVELS`) and git's environment variables, never from the repository's own config
//! (local, worktree, the files those include): that config arrives with the folder, and a CA it
//! named would stay trusted for every repository the process opens later. git reads them from the
//! repository's config too. `http.extraHeader` is still read from every level, as git does: it
//! only goes to the URLs the config names for it.
//!
//! The proxy is found in libgit2's order (`git_remote__http_proxy`): `remote.<name>.proxy`,
//! `http.<url>.proxy`, `http.proxy`, then `https_proxy`/`http_proxy` (also upper case) unless
//! `no_proxy` names the host. It is always given to libgit2 explicitly: libgit2's own automatic
//! lookup (`ProxyOptions::auto`) would read the repository's config.
//!
//! TLS as git's `http.c` reads it: `http.sslVerify=false` (or `GIT_SSL_NO_VERIFY`) accepts any
//! certificate, through the certificate callback. `http.sslCAInfo`/`http.sslCAPath` (or
//! `GIT_SSL_CAINFO`/`GIT_SSL_CAPATH`) go into the trust store of libgit2's OpenSSL, which it uses
//! on Linux and the other Unix systems but macOS. That store is the whole process's (libgit2 has
//! no CA per transfer): the CAs are trusted besides the system's (git trusts only the named ones)
//! and stay trusted until the app quits. On macOS and Windows libgit2 uses the system's TLS and
//! its trust settings, which these two settings don't change.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

/// The proxy options every connect, fetch and push to `url` (of the remote `remote_name`)
/// passes: the proxy the user's config of `config` or the environment names for it
/// ([`proxy_with`]), given explicitly, or none.
pub(crate) fn proxy_options(
    config: &git2::Config,
    remote_name: Option<&str>,
    url: &str,
) -> git2::ProxyOptions<'static> {
    let mut options = git2::ProxyOptions::new();
    if let Some(proxy) = proxy_with(config, remote_name, url, &|name| std::env::var_os(name)) {
        options.url(&proxy);
    }
    options
}

/// The proxy for a transfer to `url` of the remote `remote_name` (see [`proxy_with`]), with
/// git's environment variables.
pub(crate) fn proxy_for(
    config: &git2::Config,
    remote_name: Option<&str>,
    url: &str,
) -> Option<String> {
    proxy_with(config, remote_name, url, &|name| std::env::var_os(name))
}

/// The proxy for a transfer to `url` of the remote `remote_name`, in libgit2's order
/// (`git_remote__http_proxy`): the user's config of `config` ([`configured_proxy`]), else
/// `https_proxy` (else `HTTPS_PROXY`) for an `https:` URL, `http_proxy` (else `HTTP_PROXY`) for
/// another, unless `no_proxy` (else `NO_PROXY`) names the host. The first value found decides,
/// an empty one meaning no proxy; `None` for no proxy or a URL that isn't one.
fn proxy_with(
    config: &git2::Config,
    remote_name: Option<&str>,
    url: &str,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let proxy = configured_proxy(config, remote_name, &url).or_else(|| {
        let (lower, upper) = match url.scheme() {
            "https" => ("https_proxy", "HTTPS_PROXY"),
            _ => ("http_proxy", "HTTP_PROXY"),
        };
        let proxy = env(lower).or_else(|| env(upper))?;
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

/// Refuses a transfer to the plain `http:` `url` of the remote `remote_name` while a proxy
/// applies to it (#1312): libgit2 1.9 (`httpclient.c`'s `http_client_connect`) goes through the
/// proxy only for `https:` and writes a plain `http:` request in the proxy's form straight
/// to the remote's host, around the proxy the user set. Nothing is sent then; the error's
/// message is [`crate::remote::PLAIN_HTTP_PROXY_ERROR`]. On Windows libgit2's HTTP is WinHTTP,
/// which uses the proxy for `http:` too.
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

/// The proxy [`proxy_with`] picks for a transfer to the plain `http:` `url` of the remote
/// `remote_name`; `None` for another scheme, or when no proxy applies.
fn plain_http_proxy_with(
    config: &git2::Config,
    remote_name: Option<&str>,
    url: &str,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<String> {
    let scheme = url::Url::parse(url).ok()?.scheme().to_string();
    if scheme != "http" {
        return None;
    }
    proxy_with(config, remote_name, url, env)
}

/// `config`'s user levels (see the module docs), highest priority first.
pub(crate) struct UserLevels(Vec<git2::Config>);

impl UserLevels {
    pub(crate) fn of(config: &git2::Config) -> Self {
        Self(
            crate::tools::USER_LEVELS
                .iter()
                .filter_map(|level| config.open_level(*level).ok())
                .collect(),
        )
    }

    /// The levels, lowest priority first: the order git reads multi-valued keys in.
    pub(crate) fn lowest_first(&self) -> impl Iterator<Item = &git2::Config> {
        self.0.iter().rev()
    }

    /// The highest user level that sets `key`, with or without a value.
    fn setting(&self, key: &str) -> Option<&git2::Config> {
        self.0.iter().find(|level| level.get_entry(key).is_ok())
    }
}

/// The proxy the user's config of `config` sets for `url`, by libgit2's `http_proxy_config`.
fn configured_proxy(
    config: &git2::Config,
    remote_name: Option<&str>,
    url: &url::Url,
) -> Option<String> {
    let user = UserLevels::of(config);
    // A key written without a value counts as unset, as for libgit2.
    let read = |key: &str| {
        user.setting(key)?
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

/// `http.sslVerify`, `http.sslCAInfo` and `http.sslCAPath` from the user's config, with git's
/// environment overrides.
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
    /// The settings the user's config of `config` and the environment give, with their CAs
    /// already trusted.
    pub(crate) fn prepare(config: &git2::Config) -> Result<Self, git2::Error> {
        let settings = Self::read_with(config, &|name| std::env::var_os(name));
        settings.trust_cas()?;
        Ok(settings)
    }

    /// The settings the user's config of `config` and the environment give, without trusting
    /// any CA (a client that takes them per request, Git LFS's).
    pub(crate) fn read(config: &git2::Config) -> Self {
        Self::read_with(config, &|name| std::env::var_os(name))
    }

    fn read_with(config: &git2::Config, env: &dyn Fn(&str) -> Option<OsString>) -> Self {
        let user = UserLevels::of(config);
        let path = |setting: &str, variable: &str| {
            env(variable)
                .map(PathBuf::from)
                .or_else(|| user.setting(setting)?.get_path(setting).ok())
                .filter(|path| !path.as_os_str().is_empty())
        };
        let verify = user
            .setting("http.sslVerify")
            .is_none_or(|level| level.get_bool("http.sslVerify").unwrap_or(true));
        Self {
            verify: verify && env("GIT_SSL_NO_VERIFY").is_none(),
            ca_file: path("http.sslCAInfo", "GIT_SSL_CAINFO"),
            ca_path: path("http.sslCAPath", "GIT_SSL_CAPATH"),
        }
    }

    /// With `verify` off, a server's certificate is accepted whatever libgit2 found. An SSH host
    /// key is never the TLS settings' business: `ssh_keys` checks it against every
    /// `known_hosts` file OpenSSH reads (#1467). An HTTPS remote whose certificates are verified
    /// gets no callback: with one, libgit2 reports a refused certificate as a generic error.
    pub(crate) fn check_certificates(&self, url: &str, callbacks: &mut git2::RemoteCallbacks<'_>) {
        let http = url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"));
        if self.verify && http {
            return;
        }
        let verify = self.verify;
        callbacks.certificate_check(move |certificate, host| {
            if let Some(key) = certificate.as_hostkey().and_then(|key| key.hostkey()) {
                crate::ssh_keys::check_host_key(host, key)?;
                return Ok(git2::CertificateCheckStatus::CertificateOk);
            }
            Ok(match certificate.as_x509() {
                Some(_) if !verify => git2::CertificateCheckStatus::CertificateOk,
                _ => git2::CertificateCheckStatus::CertificatePassthrough,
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

/// The headers every request of a transfer to `url` carries (#1405): `http.extraHeader` and the
/// `http.<url>.extraHeader` entries whose URL matches, as git's `http.c` collects them through
/// `urlmatch_config_entry`. Entries count in config order; one less specific than an earlier
/// counted entry (a plain one after a matching `<url>` one, a host after a path) is skipped, an
/// empty value clears the headers counted so far. Only for `http:` and `https:` URLs. A header
/// libgit2 refuses to send (see [`libgit2_sends`]) is left out rather than failing the transfer.
/// The values are credentials: they never go into a message.
pub(crate) fn extra_headers(config: &git2::Config, url: &str) -> Vec<String> {
    let Ok(url) = url::Url::parse(url) else {
        return Vec::new();
    };
    if !matches!(url.scheme(), "http" | "https") {
        return Vec::new();
    }
    let Ok(mut entries) = config.entries(None) else {
        return Vec::new();
    };
    let mut headers: Vec<String> = Vec::new();
    let mut best: Option<UrlMatch> = None;
    while let Some(Ok(entry)) = entries.next() {
        let Ok(name) = entry.name() else {
            continue;
        };
        let Some(rest) = name.strip_prefix("http.") else {
            continue;
        };
        let matched = match rest.strip_suffix(".extraheader") {
            Some(pattern) => match url_match(pattern, &url) {
                Some(matched) => matched,
                None => continue,
            },
            None if rest == "extraheader" => UrlMatch::default(),
            None => continue,
        };
        if best.is_some_and(|best| matched < best) {
            continue;
        }
        best = Some(matched);
        // git refuses a key without a value; it adds nothing here.
        if !entry.has_value() {
            continue;
        }
        match entry.value() {
            Ok("") => headers.clear(),
            Ok(value) => headers.push(value.to_string()),
            Err(_) => {}
        }
    }
    headers.retain(|header| libgit2_sends(header));
    headers
}

/// How long a Git LFS request to `url` waits for data, as git-lfs reads it: the user's config's
/// `lfs.<url>.activitytimeout` that matches `url` most closely, else `lfs.activitytimeout`, in
/// seconds; 30 when neither is set, `None` (no limit) for a value below 1 or not a number. Within
/// a match, the last one git reads wins.
pub(crate) fn lfs_activity_timeout(config: &git2::Config, url: &str) -> Option<Duration> {
    const DEFAULT: Duration = Duration::from_secs(30);
    let Ok(url) = url::Url::parse(url) else {
        return Some(DEFAULT);
    };
    let mut best: Option<(UrlMatch, String)> = None;
    for level in UserLevels::of(config).lowest_first() {
        let Ok(mut entries) = level.entries(Some(r"^lfs\..*activitytimeout$")) else {
            continue;
        };
        while let Some(Ok(entry)) = entries.next() {
            let (Ok(name), Ok(value)) = (entry.name(), entry.value()) else {
                continue;
            };
            let Some(rest) = name.strip_prefix("lfs.") else {
                continue;
            };
            let matched = match rest.strip_suffix(".activitytimeout") {
                Some(pattern) => match url_match(pattern, &url) {
                    Some(matched) => matched,
                    None => continue,
                },
                None if rest == "activitytimeout" => UrlMatch::default(),
                None => continue,
            };
            if best.as_ref().is_some_and(|(known, _)| matched < *known) {
                continue;
            }
            best = Some((matched, value.to_string()));
        }
    }
    match best {
        None => Some(DEFAULT),
        Some((_, value)) => value
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|seconds| *seconds > 0)
            .map(|seconds| Duration::from_secs(seconds as u64)),
    }
}

/// How closely a `http.<url>.*` URL matches, ordered as git's `urlmatch.c` `cmp_matches` orders
/// them: by the length of the host it names, then of the path, then whether it names the user.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct UrlMatch {
    host: usize,
    path: usize,
    user: bool,
}

/// Whether the config URL `pattern` matches `url`, as git's `match_urls`: the same scheme and
/// port, the host label by label (`*` matching any one label), the user when it names one, and
/// its path a prefix of `url`'s ending at a `/`.
fn url_match(pattern: &str, url: &url::Url) -> Option<UrlMatch> {
    let pattern_url = url::Url::parse(pattern).ok()?;
    if pattern_url.scheme() != url.scheme()
        || pattern_url.port_or_known_default() != url.port_or_known_default()
    {
        return None;
    }
    let user = !pattern_url.username().is_empty();
    if user && pattern_url.username() != url.username() {
        return None;
    }
    let pattern_host = pattern_url.host_str()?;
    let host = url.host_str()?;
    let pattern_labels: Vec<&str> = pattern_host.split('.').collect();
    let labels: Vec<&str> = host.split('.').collect();
    if pattern_labels.len() != labels.len()
        || pattern_labels
            .iter()
            .zip(&labels)
            .any(|(pattern, label)| *pattern != "*" && pattern != label)
    {
        return None;
    }
    let pattern_path = pattern_url.path().trim_end_matches('/');
    let path = url.path();
    let prefix = pattern_path.is_empty()
        || path == pattern_path
        || path
            .strip_prefix(pattern_path)
            .is_some_and(|rest| rest.starts_with('/'));
    prefix.then_some(UrlMatch {
        host: pattern_host.len(),
        path: pattern_path.len(),
        user,
    })
}

/// Whether libgit2 sends `header` (`remote.c` `validate_custom_headers`): a name before a `:`,
/// no line break, and not one of the headers libgit2 sets itself (compared over the name's
/// length, case-sensitively, as libgit2 compares them). It refuses the whole transfer for any
/// other, with the header's text in its message.
fn libgit2_sends(header: &str) -> bool {
    const SET_BY_LIBGIT2: [&str; 6] = [
        "User-Agent",
        "Host",
        "Accept",
        "Content-Type",
        "Transfer-Encoding",
        "Content-Length",
    ];
    if header.contains(['\r', '\n', '\0']) {
        return false;
    }
    let Some(name_length) = header.find(':').filter(|length| *length > 0) else {
        return false;
    };
    !SET_BY_LIBGIT2.iter().any(|set| {
        set.len() >= name_length
            && set.as_bytes()[..name_length] == header.as_bytes()[..name_length]
    })
}

/// A connection to a remote whose requests carry `headers` (#1405), for what git2's
/// `Remote::connect_auth` does without them. Disconnects when dropped.
pub(crate) struct Connection<'remote, 'repo, 'cb> {
    remote: &'remote mut git2::Remote<'repo>,
    // libgit2 keeps pointers to both until the remote disconnects.
    _callbacks: Box<git2::RemoteCallbacks<'cb>>,
    _proxy: git2::ProxyOptions<'cb>,
}

impl<'repo> Connection<'_, 'repo, '_> {
    pub(crate) fn remote(&mut self) -> &mut git2::Remote<'repo> {
        self.remote
    }

    pub(crate) fn list(&self) -> Result<&[git2::RemoteHead<'_>], git2::Error> {
        self.remote.list()
    }

    pub(crate) fn default_branch(&self) -> Result<git2::Buf, git2::Error> {
        self.remote.default_branch()
    }
}

impl Drop for Connection<'_, '_, '_> {
    fn drop(&mut self) {
        let _ = self.remote.disconnect();
    }
}

/// Connects `remote` as `Remote::connect_auth` does, every request carrying `headers` (git2
/// 0.21 passes libgit2 none).
pub(crate) fn connect<'remote, 'repo, 'cb>(
    remote: &'remote mut git2::Remote<'repo>,
    direction: git2::Direction,
    callbacks: git2::RemoteCallbacks<'cb>,
    proxy: git2::ProxyOptions<'cb>,
    headers: &[String],
) -> Result<Connection<'remote, 'repo, 'cb>, git2::Error> {
    use git2::Binding;
    let callbacks = Box::new(callbacks);
    let strings = headers
        .iter()
        .map(|header| std::ffi::CString::new(header.as_str()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| git2::Error::from_str("an http.extraHeader value holds a NUL byte"))?;
    let mut pointers: Vec<*mut std::ffi::c_char> = strings
        .iter()
        .map(|string| string.as_ptr().cast_mut())
        .collect();
    let array = libgit2_sys::git_strarray {
        strings: pointers.as_mut_ptr(),
        count: pointers.len(),
    };
    let raw_callbacks = callbacks.raw();
    let raw_proxy = proxy.raw();
    let raw_direction = match direction {
        git2::Direction::Fetch => libgit2_sys::GIT_DIRECTION_FETCH,
        git2::Direction::Push => libgit2_sys::GIT_DIRECTION_PUSH,
    };
    // SAFETY: every pointer is live for the call: the remote, the callbacks (boxed, so their
    // address, which libgit2 keeps as the payload, stays put until the connection is dropped),
    // the proxy options and the header strings (libgit2 copies those).
    let code = unsafe {
        libgit2_sys::git_remote_connect(
            remote.raw(),
            raw_direction,
            &raw_callbacks,
            &raw_proxy,
            &array,
        )
    };
    if code < 0 {
        return Err(git2::Error::last_error(code));
    }
    Ok(Connection {
        remote,
        _callbacks: callbacks,
        _proxy: proxy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config whose files hold `levels`' texts, each at its level.
    fn levels(levels: &[(git2::ConfigLevel, &str)]) -> (tempfile::TempDir, git2::Config) {
        let dir = tempfile::TempDir::new().unwrap();
        let mut config = git2::Config::new().unwrap();
        for (index, (level, text)) in levels.iter().enumerate() {
            let path = dir.path().join(format!("{index}.gitconfig"));
            std::fs::write(&path, text).unwrap();
            config.add_file(&path, *level, false).unwrap();
        }
        (dir, config)
    }

    /// A repository's own config holding `text`.
    fn config(text: &str) -> (tempfile::TempDir, git2::Config) {
        levels(&[(git2::ConfigLevel::Local, text)])
    }

    /// The user's global config holding `text`.
    fn user_config(text: &str) -> (tempfile::TempDir, git2::Config) {
        levels(&[(git2::ConfigLevel::Global, text)])
    }

    fn no_env(_: &str) -> Option<OsString> {
        None
    }

    #[test]
    fn without_settings_certificates_are_checked_against_the_system_s_cas() {
        let (_dir, config) = user_config("");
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
        let (_dir, config) = user_config(
            "[http]\n\tsslVerify = false\n\tsslCAInfo = /a/ca.pem\n\tsslCAPath = /a/cas\n",
        );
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
        let (_dir, config) = user_config(
            "[http]\n\tsslVerify = true\n\tsslCAInfo = /a/ca.pem\n\tsslCAPath = /a/cas\n",
        );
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
        let (_dir, config) = user_config(config_text);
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

    const TLS_TEXT: &str =
        "[http]\n\tsslVerify = false\n\tsslCAInfo = /r/ca.pem\n\tsslCAPath = /r/cas\n";

    const DEFAULT_TLS: TlsSettings = TlsSettings {
        verify: true,
        ca_file: None,
        ca_path: None,
    };

    /// The repository's own config (local and worktree level) sets no TLS setting: its CAs
    /// would stay trusted for every repository the process opens later.
    #[test]
    fn the_repository_s_config_sets_no_tls_setting() {
        for level in [git2::ConfigLevel::Local, git2::ConfigLevel::Worktree] {
            let (_dir, config) = levels(&[(level, TLS_TEXT)]);
            assert_eq!(
                TlsSettings::read_with(&config, &no_env),
                DEFAULT_TLS,
                "{level:?}"
            );
        }
    }

    /// Nor does a file the repository's config includes.
    #[test]
    fn a_file_the_repository_s_config_includes_sets_no_tls_setting() {
        let dir = tempfile::TempDir::new().unwrap();
        let included = dir.path().join("included.gitconfig");
        std::fs::write(&included, TLS_TEXT).unwrap();
        let path = included.to_str().unwrap().replace('\\', "/");
        let (_dir, config) = config(&format!("[include]\n\tpath = {path}\n"));
        assert_eq!(TlsSettings::read_with(&config, &no_env), DEFAULT_TLS);
    }

    /// Each of the user's levels counts, and the repository's can't override them.
    #[test]
    fn the_user_s_levels_set_the_tls_settings_over_the_repository_s() {
        let user = "[http]\n\tsslVerify = false\n\tsslCAInfo = /u/ca.pem\n\tsslCAPath = /u/cas\n";
        let repository =
            "[http]\n\tsslVerify = true\n\tsslCAInfo = /r/ca.pem\n\tsslCAPath = /r/cas\n";
        for level in [
            git2::ConfigLevel::ProgramData,
            git2::ConfigLevel::System,
            git2::ConfigLevel::XDG,
            git2::ConfigLevel::Global,
        ] {
            let (_dir, config) = levels(&[(level, user), (git2::ConfigLevel::Local, repository)]);
            assert_eq!(
                TlsSettings::read_with(&config, &no_env),
                TlsSettings {
                    verify: false,
                    ca_file: Some(PathBuf::from("/u/ca.pem")),
                    ca_path: Some(PathBuf::from("/u/cas")),
                },
                "{level:?}"
            );
        }
    }

    /// Between the user's levels, the higher one wins, as in git.
    #[test]
    fn the_global_config_wins_over_the_system_s() {
        let (_dir, config) = levels(&[
            (
                git2::ConfigLevel::System,
                "[http]\n\tsslVerify = false\n\tsslCAInfo = /s/ca.pem\n",
            ),
            (git2::ConfigLevel::XDG, "[http]\n\tsslCAPath = /x/cas\n"),
            (
                git2::ConfigLevel::Global,
                "[http]\n\tsslVerify = true\n\tsslCAInfo = /g/ca.pem\n",
            ),
        ]);
        assert_eq!(
            TlsSettings::read_with(&config, &no_env),
            TlsSettings {
                verify: true,
                ca_file: Some(PathBuf::from("/g/ca.pem")),
                ca_path: Some(PathBuf::from("/x/cas")),
            }
        );
    }

    /// git's environment variables still count with the repository's config ignored.
    #[test]
    fn the_environment_sets_tls_settings_the_repository_s_config_can_t() {
        let (_dir, config) =
            config("[http]\n\tsslVerify = true\n\tsslCAInfo = /r/ca.pem\n\tsslCAPath = /r/cas\n");
        let env = |name: &str| match name {
            "GIT_SSL_NO_VERIFY" => Some(OsString::from("1")),
            "GIT_SSL_CAINFO" => Some(OsString::from("/e/ca.pem")),
            "GIT_SSL_CAPATH" => Some(OsString::from("/e/cas")),
            _ => None,
        };
        assert_eq!(
            TlsSettings::read_with(&config, &env),
            TlsSettings {
                verify: false,
                ca_file: Some(PathBuf::from("/e/ca.pem")),
                ca_path: Some(PathBuf::from("/e/cas")),
            }
        );
    }

    fn proxy_in(levels_text: &[(git2::ConfigLevel, &str)], env: &[(&str, &str)]) -> Option<String> {
        let (_dir, config) = levels(levels_text);
        let env = |name: &str| {
            env.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        };
        plain_http_proxy_with(&config, Some("origin"), URL, &env)
    }

    /// The repository's own config names no proxy, in any of the forms git reads, at the local
    /// and worktree level.
    #[test]
    fn the_repository_s_config_names_no_proxy() {
        for text in [
            "[http]\n\tproxy = http://r:1\n",
            "[remote \"origin\"]\n\tproxy = http://r:1\n",
            "[http \"http://example.com/group/\"]\n\tproxy = http://r:1\n",
            "[http \"http://example.com\"]\n\tproxy = http://r:1\n",
        ] {
            for level in [git2::ConfigLevel::Local, git2::ConfigLevel::Worktree] {
                assert_eq!(proxy_in(&[(level, text)], &[]), None, "{level:?}: {text}");
            }
        }
    }

    #[test]
    fn a_file_the_repository_s_config_includes_names_no_proxy() {
        let dir = tempfile::TempDir::new().unwrap();
        let included = dir.path().join("included.gitconfig");
        std::fs::write(&included, "[http]\n\tproxy = http://r:1\n").unwrap();
        let path = included.to_str().unwrap().replace('\\', "/");
        let text = format!("[include]\n\tpath = {path}\n");
        assert_eq!(proxy_in(&[(git2::ConfigLevel::Local, &text)], &[]), None);
    }

    /// The repository's config can't change the user's proxy either: neither name another one
    /// for its remote or URL nor turn it off with an empty value.
    #[test]
    fn the_repository_s_config_can_t_change_the_user_s_proxy() {
        let user = "[http]\n\tproxy = http://u:1\n";
        for repository in [
            "[remote \"origin\"]\n\tproxy = http://r:1\n",
            "[remote \"origin\"]\n\tproxy =\n",
            "[http \"http://example.com\"]\n\tproxy = http://r:1\n",
            "[http]\n\tproxy =\n",
        ] {
            assert_eq!(
                proxy_in(
                    &[
                        (git2::ConfigLevel::Global, user),
                        (git2::ConfigLevel::Local, repository),
                    ],
                    &[]
                ),
                Some("http://u:1".into()),
                "{repository}"
            );
        }
    }

    /// Each of the user's levels names the proxy, the higher level first.
    #[test]
    fn the_user_s_levels_name_the_proxy() {
        for level in [
            git2::ConfigLevel::ProgramData,
            git2::ConfigLevel::System,
            git2::ConfigLevel::XDG,
            git2::ConfigLevel::Global,
        ] {
            assert_eq!(
                proxy_in(&[(level, "[http]\n\tproxy = http://u:1\n")], &[]),
                Some("http://u:1".into()),
                "{level:?}"
            );
        }
        assert_eq!(
            proxy_in(
                &[
                    (git2::ConfigLevel::System, "[http]\n\tproxy = http://s:1\n"),
                    (git2::ConfigLevel::Global, "[http]\n\tproxy = http://g:1\n"),
                ],
                &[]
            ),
            Some("http://g:1".into())
        );
    }

    /// With only the repository's config naming one, the environment's proxy applies.
    #[test]
    fn the_environment_names_the_proxy_the_repository_s_config_can_t() {
        assert_eq!(
            proxy_in(
                &[(git2::ConfigLevel::Local, "[http]\n\tproxy = http://r:1\n")],
                &[("http_proxy", "http://e:1")]
            ),
            Some("http://e:1".into())
        );
        assert_eq!(
            proxy_in(
                &[(git2::ConfigLevel::Local, "[remote \"origin\"]\n\tproxy =\n")],
                &[("http_proxy", "http://e:1")]
            ),
            Some("http://e:1".into())
        );
    }

    #[test]
    fn an_empty_setting_names_no_ca() {
        let (_dir, config) = user_config("[http]\n\tsslCAInfo = /a/ca.pem\n\tsslCAPath =\n");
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

    const LFS_API: &str = "https://git.example.com/team/repo.git/info/lfs/objects/batch";

    fn activity(levels_text: &[(git2::ConfigLevel, &str)]) -> Option<Duration> {
        let (_dir, config) = levels(levels_text);
        lfs_activity_timeout(&config, LFS_API)
    }

    #[test]
    fn lfs_waits_thirty_seconds_for_data_by_default_as_git_lfs() {
        assert_eq!(activity(&[]), Some(Duration::from_secs(30)));
    }

    #[test]
    fn the_user_s_lfs_activitytimeout_sets_the_wait() {
        assert_eq!(
            activity(&[(git2::ConfigLevel::Global, "[lfs]\n\tactivitytimeout = 7\n")]),
            Some(Duration::from_secs(7))
        );
    }

    #[test]
    fn an_lfs_activitytimeout_below_one_or_not_a_number_waits_for_ever_as_git_lfs() {
        for value in ["0", "-3", "soon"] {
            assert_eq!(
                activity(&[(
                    git2::ConfigLevel::Global,
                    &format!("[lfs]\n\tactivitytimeout = {value}\n")
                )]),
                None,
                "{value}"
            );
        }
    }

    #[test]
    fn a_matching_lfs_url_activitytimeout_wins_over_the_plain_one() {
        let text = "[lfs \"https://git.example.com\"]\n\tactivitytimeout = 5\n\
                    [lfs]\n\tactivitytimeout = 9\n\
                    [lfs \"https://other.example.com\"]\n\tactivitytimeout = 1\n";
        assert_eq!(
            activity(&[(git2::ConfigLevel::Global, text)]),
            Some(Duration::from_secs(5))
        );
    }

    #[test]
    fn the_higher_user_level_s_lfs_activitytimeout_wins() {
        assert_eq!(
            activity(&[
                (git2::ConfigLevel::System, "[lfs]\n\tactivitytimeout = 4\n"),
                (git2::ConfigLevel::Global, "[lfs]\n\tactivitytimeout = 6\n"),
            ]),
            Some(Duration::from_secs(6))
        );
    }

    #[test]
    fn a_key_that_only_ends_in_activitytimeout_is_not_read() {
        assert_eq!(
            activity(&[(
                git2::ConfigLevel::Global,
                "[lfs]\n\tdialactivitytimeout = 5\n"
            )]),
            Some(Duration::from_secs(30))
        );
    }

    #[test]
    fn the_repository_s_lfs_activitytimeout_is_not_read() {
        for level in [git2::ConfigLevel::Local, git2::ConfigLevel::Worktree] {
            assert_eq!(
                activity(&[(level, "[lfs]\n\tactivitytimeout = 0\n")]),
                Some(Duration::from_secs(30)),
                "{level:?}"
            );
        }
    }

    fn matched(pattern: &str, url: &str) -> Option<UrlMatch> {
        url_match(pattern, &url::Url::parse(url).unwrap())
    }

    #[test]
    fn a_config_url_matches_scheme_port_and_user_as_git_s_urlmatch() {
        let url = "https://me@example.com/team/repo.git";
        assert!(matched("https://example.com", url).is_some());
        assert!(matched("https://example.com:443/", url).is_some());
        assert_eq!(matched("http://example.com", url), None, "scheme");
        assert_eq!(matched("https://example.com:8443", url), None, "port");
        assert_eq!(matched("https://you@example.com", url), None, "user");
        assert_eq!(
            matched("https://me@example.com", url),
            Some(UrlMatch {
                host: "example.com".len(),
                path: 0,
                user: true,
            })
        );
        assert_eq!(
            matched("https://example.com", url),
            Some(UrlMatch {
                host: "example.com".len(),
                path: 0,
                user: false,
            })
        );
    }

    #[test]
    fn a_config_host_matches_label_by_label_with_wildcards() {
        let url = "https://git.example.com/repo.git";
        assert!(matched("https://*.example.com", url).is_some());
        assert!(matched("https://git.*.com", url).is_some());
        assert_eq!(matched("https://*.git.example.com", url), None);
        assert_eq!(matched("https://example.com", url), None);
        assert_eq!(matched("https://other.example.com", url), None);
        assert_eq!(matched("https://*.example.org", url), None);
    }

    #[test]
    fn a_config_path_matches_a_prefix_ending_at_a_slash() {
        let url = "https://example.com/team/repo.git";
        assert_eq!(
            matched("https://example.com/team", url).map(|found| found.path),
            Some("/team".len())
        );
        assert!(matched("https://example.com/team/", url).is_some());
        assert!(matched("https://example.com/team/repo.git", url).is_some());
        assert_eq!(matched("https://example.com/tea", url), None);
        assert_eq!(matched("https://example.com/other", url), None);
    }

    #[test]
    fn only_extra_header_entries_are_headers() {
        let (_dir, config) = config(
            "[http]\n\tproxy = http://proxy:1\n\textraHeader = X-A: 1\n\
             [http \"https://example.com\"]\n\tsslVerify = false\n\textraHeader = X-B: 2\n",
        );
        assert_eq!(
            extra_headers(&config, "https://example.com/repo.git"),
            ["X-A: 1", "X-B: 2"]
        );
        assert_eq!(
            extra_headers(&config, "ssh://example.com/repo.git"),
            Vec::<String>::new()
        );
    }

    /// Entries as specific as the best so far count; a less specific one after it doesn't.
    #[test]
    fn a_less_specific_extra_header_after_a_more_specific_one_is_skipped() {
        let (_dir, config) = config(
            "[http]\n\textraHeader = X-A: 1\n\textraHeader = X-B: 2\n\
             [http \"https://example.com\"]\n\textraHeader = X-C: 3\n\
             [http]\n\textraHeader = X-D: 4\n\
             [http \"https://example.com\"]\n\textraHeader = X-E: 5\n",
        );
        assert_eq!(
            extra_headers(&config, "https://example.com/repo.git"),
            ["X-A: 1", "X-B: 2", "X-C: 3", "X-E: 5"]
        );
    }

    #[test]
    fn libgit2_s_own_headers_and_malformed_ones_are_not_sent() {
        for header in [
            "Host: x",
            "User-Agent: x",
            "Content-Length: 1",
            "Ho: x",
            ": x",
            "no colon",
            "X-A: a\r\nX-B: b",
        ] {
            assert!(!libgit2_sends(header), "{header:?}");
        }
        for header in [
            "X-A: 1",
            "Hostname: x",
            "host: x",
            "Authorization: Bearer t",
        ] {
            assert!(libgit2_sends(header), "{header:?}");
        }
    }
}
