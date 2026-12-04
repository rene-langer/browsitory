//! Proxy and TLS settings for every transfer (#1294).

use std::ffi::OsString;
use std::path::PathBuf;

/// `http.sslVerify`, `http.sslCAInfo` and `http.sslCAPath`, with git's environment overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TlsSettings {
    pub verify: bool,
    pub ca_file: Option<PathBuf>,
    pub ca_path: Option<PathBuf>,
}

impl TlsSettings {
    fn read_with(_config: &git2::Config, _env: &dyn Fn(&str) -> Option<OsString>) -> Self {
        unimplemented!()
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
