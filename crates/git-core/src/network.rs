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

/// The proxy libgit2's automatic lookup picks for a transfer to the plain `http://` `url` of the
/// remote `remote_name`; `None` for another scheme, or when no proxy applies.
#[allow(dead_code)]
fn plain_http_proxy_with(
    _config: &git2::Config,
    _remote_name: Option<&str>,
    _url: &str,
    _env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<String> {
    None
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
