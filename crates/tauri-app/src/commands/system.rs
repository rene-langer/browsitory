//! The running system's version, for the updater's minimum-system check (#1513): a release
//! whose `minimumSystemVersions` in `latest.json` this system doesn't meet is not offered
//! (`frontend/src/lib/systemFloor.ts`). What "version" means differs per system, as the
//! release's floors do: the macOS product version, Windows' `major.minor.build`, and on Linux
//! the version of glibc, the C library the bundles are linked against.

use serde::Serialize;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "SystemVersion"))]
pub struct SystemVersionDto {
    /// `"macos"`, `"windows"` or `"linux"`: the keys of `minimumSystemVersions`.
    pub os: String,
    /// `None` when it couldn't be read: the updater then offers every release, as before #1513.
    pub version: Option<String>,
}

pub fn current() -> SystemVersionDto {
    SystemVersionDto {
        os: std::env::consts::OS.to_owned(),
        version: os_version(),
    }
}

fn os_version() -> Option<String> {
    None
}

/// See `current`.
#[tauri::command]
pub fn get_system_version() -> SystemVersionDto {
    current()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_the_frontend_reads_it() {
        let dto = SystemVersionDto {
            os: "macos".to_owned(),
            version: Some("13.6.1".to_owned()),
        };
        assert_eq!(
            serde_json::to_string(&dto).unwrap(),
            r#"{"os":"macos","version":"13.6.1"}"#
        );
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn reads_the_glibc_version_getconf_reports() {
        if !test_support::require_tool("getconf") {
            return;
        }
        let output = std::process::Command::new("getconf")
            .arg("GNU_LIBC_VERSION")
            .output()
            .unwrap();
        // "glibc 2.39"
        let reported = String::from_utf8(output.stdout).unwrap();
        let expected = reported.trim().strip_prefix("glibc ").unwrap().to_owned();
        assert_eq!(
            current(),
            SystemVersionDto {
                os: "linux".to_owned(),
                version: Some(expected),
            }
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reads_the_macos_version_sw_vers_reports() {
        if !test_support::require_tool("sw_vers") {
            return;
        }
        let output = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .unwrap();
        let expected = String::from_utf8(output.stdout).unwrap().trim().to_owned();
        assert_eq!(
            current(),
            SystemVersionDto {
                os: "macos".to_owned(),
                version: Some(expected),
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_windows_build_number() {
        let system = current();
        assert_eq!(system.os, "windows");
        let version = system.version.expect("the Windows version");
        let parts: Vec<u32> = version.split('.').map(|p| p.parse().unwrap()).collect();
        // Windows 10 and 11 (and Server 2016 or newer) all report 10.0; 10240 is Windows 10's
        // first build, so a lower one means the compatibility shim answered, not the system.
        assert_eq!(parts.len(), 3, "{version}");
        assert_eq!(&parts[..2], &[10, 0], "{version}");
        assert!(parts[2] >= 10240, "{version}");
    }
}
