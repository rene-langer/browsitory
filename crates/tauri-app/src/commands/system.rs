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

/// `kern.osproductversion` (macOS 10.13.4 or newer): the real version, also for an app built
/// against an SDK that the system answers with the 10.16 compatibility version elsewhere.
#[cfg(target_os = "macos")]
fn os_version() -> Option<String> {
    use std::ffi::{c_char, c_int, c_void, CStr};
    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }
    let mut buffer = [0u8; 64];
    let mut len = buffer.len();
    // SAFETY: the name is NUL-terminated, and `len` is the size of `buffer`, which sysctlbyname
    // writes at most `len` bytes into.
    let status = unsafe {
        sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let text = CStr::from_bytes_until_nul(&buffer[..len.min(buffer.len())]).ok()?;
    Some(text.to_str().ok()?.trim().to_owned()).filter(|v| !v.is_empty())
}

/// `RtlGetVersion`: unlike `GetVersionEx`, it answers the real version whatever the app's
/// manifest declares.
#[cfg(windows)]
fn os_version() -> Option<String> {
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform_id: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }
    let mut info = OsVersionInfoW {
        size: std::mem::size_of::<OsVersionInfoW>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform_id: 0,
        service_pack: [0; 128],
    };
    // SAFETY: `info` is an OSVERSIONINFOW with its size set, as RtlGetVersion requires.
    let status = unsafe { RtlGetVersion(&mut info) };
    (status == 0).then(|| format!("{}.{}.{}", info.major, info.minor, info.build))
}

/// The glibc the process runs with, which is what the Linux bundles need a minimum of.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn os_version() -> Option<String> {
    use std::ffi::{c_char, CStr};
    extern "C" {
        fn gnu_get_libc_version() -> *const c_char;
    }
    // SAFETY: glibc returns a pointer to a static NUL-terminated string.
    let version = unsafe { CStr::from_ptr(gnu_get_libc_version()) };
    Some(version.to_str().ok()?.to_owned())
}

#[cfg(not(any(
    target_os = "macos",
    windows,
    all(target_os = "linux", target_env = "gnu")
)))]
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
