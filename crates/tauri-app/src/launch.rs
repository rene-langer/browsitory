//! Repositories named when the desktop app starts (#1316): `browsitory <path>…` from a terminal,
//! **Open with Browsitory** in a file manager (the desktop entry's `%F`), a second launch while
//! the app runs (the single-instance plugin hands over its arguments and working folder), and on
//! macOS folders dropped on the Dock icon. Each path goes to the webview as the `host-request`
//! event `{ kind: "openRepositories", paths }`, which opens it as a tab as a dropped folder is.
//! Paths named before the webview listens are kept until it says it does
//! (`host-requests-subscribed`), so the first launch's arguments aren't lost.

use std::ffi::OsString;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Emitter, Listener, Manager, Runtime};

/// The event that carries a request to the webview (`tauriRepoClient.subscribeHostRequests`).
const HOST_REQUEST_EVENT: &str = "host-request";
/// The event the webview sends once it listens for [`HOST_REQUEST_EVENT`].
const SUBSCRIBED_EVENT: &str = "host-requests-subscribed";

/// The paths a launch names: every argument after the program's own path that isn't an option
/// (macOS adds `-psn_…` to a launch from the Finder), relative ones against `cwd`, the launching
/// process's working folder.
pub fn repository_paths<I, A>(args: I, cwd: &Path) -> Vec<String>
where
    I: IntoIterator<Item = A>,
    A: Into<OsString>,
{
    args.into_iter()
        .skip(1)
        .map(Into::into)
        .filter(|arg| !arg.is_empty() && !arg.to_string_lossy().starts_with('-'))
        .map(|arg| cwd.join(arg).to_string_lossy().into_owned())
        .collect()
}

/// The paths waiting for the webview, and whether it listens yet.
#[derive(Debug, Default)]
pub struct LaunchQueue {
    pending: Vec<String>,
    subscribed: bool,
}

impl LaunchQueue {
    /// Takes the paths of a launch: returns them to send now once the webview listens, else keeps
    /// them (and returns `None`, as for no paths at all).
    pub fn add(&mut self, paths: Vec<String>) -> Option<Vec<String>> {
        if paths.is_empty() {
            None
        } else if self.subscribed {
            Some(paths)
        } else {
            self.pending.extend(paths);
            None
        }
    }

    /// The webview listens from now on: returns the paths kept until now, to send at once.
    pub fn subscribe(&mut self) -> Vec<String> {
        self.subscribed = true;
        std::mem::take(&mut self.pending)
    }
}

/// The app's [`LaunchQueue`], managed from before any plugin can hand over a second launch.
#[derive(Debug, Default)]
pub struct LaunchState(pub Mutex<LaunchQueue>);

/// Opens `paths` as tabs: at once when the webview listens, else once it does.
pub fn open_paths<R: Runtime>(app: &AppHandle<R>, paths: Vec<String>) {
    let Some(state) = app.try_state::<LaunchState>() else {
        return;
    };
    let ready = state
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .add(paths);
    if let Some(paths) = ready {
        send(app, paths);
    }
}

/// Sends the kept paths once the webview says it listens. Call once, in `setup`.
pub fn send_when_subscribed<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    app.listen_any(SUBSCRIBED_EVENT, move |_| {
        // Not from inside the listener, which runs while the event system dispatches.
        let handle = handle.clone();
        tauri::async_runtime::spawn(async move {
            let Some(state) = handle.try_state::<LaunchState>() else {
                return;
            };
            let paths = state
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .subscribe();
            if !paths.is_empty() {
                send(&handle, paths);
            }
        });
    });
}

fn send<R: Runtime>(app: &AppHandle<R>, paths: Vec<String>) {
    let request = serde_json::json!({ "kind": "openRepositories", "paths": paths });
    if let Err(error) = app.emit(HOST_REQUEST_EVENT, request) {
        log::warn!("could not hand the launch's repositories to the window: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::{repository_paths, LaunchQueue};
    use std::path::{Path, PathBuf};

    fn cwd() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\work")
        } else {
            PathBuf::from("/work")
        }
    }

    fn joined(relative: &str) -> String {
        cwd().join(relative).to_string_lossy().into_owned()
    }

    #[test]
    fn no_arguments_name_no_repository() {
        assert_eq!(
            repository_paths(["browsitory"], &cwd()),
            Vec::<String>::new()
        );
        assert_eq!(
            repository_paths(Vec::<String>::new(), &cwd()),
            Vec::<String>::new()
        );
    }

    #[test]
    fn relative_paths_resolve_against_the_launching_folder() {
        assert_eq!(
            repository_paths(["browsitory", ".", "app", "../lib"], &cwd()),
            vec![joined("."), joined("app"), joined("../lib")]
        );
    }

    #[test]
    fn absolute_paths_are_kept_in_order() {
        let absolute = cwd().join("repos").join("app");
        let absolute = absolute.to_string_lossy().into_owned();
        assert_eq!(
            repository_paths(["browsitory", absolute.as_str(), "lib"], &cwd()),
            vec![absolute.clone(), joined("lib")]
        );
    }

    /// The Finder adds `-psn_0_12345` on older macOS; an empty argument names nothing either.
    #[test]
    fn options_and_empty_arguments_are_skipped() {
        assert_eq!(
            repository_paths(["browsitory", "-psn_0_12345", "", "app"], &cwd()),
            vec![joined("app")]
        );
    }

    #[test]
    fn the_program_path_is_never_a_repository() {
        let program = Path::new("/usr/bin/browsitory")
            .to_string_lossy()
            .into_owned();
        assert_eq!(repository_paths([program], &cwd()), Vec::<String>::new());
    }

    #[test]
    fn paths_wait_until_the_webview_listens() {
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.add(vec!["/a".into()]), None);
        assert_eq!(queue.add(vec!["/b".into(), "/c".into()]), None);
        assert_eq!(queue.subscribe(), vec!["/a", "/b", "/c"]);
        // Handed over once.
        assert_eq!(queue.subscribe(), Vec::<String>::new());
    }

    #[test]
    fn once_the_webview_listens_paths_go_out_at_once() {
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.subscribe(), Vec::<String>::new());
        assert_eq!(queue.add(vec!["/a".into()]), Some(vec!["/a".to_string()]));
        assert_eq!(queue.subscribe(), Vec::<String>::new());
    }

    fn packaging_file(relative: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    /// The `.deb` and `.rpm` (and the AppImage, built from the `.deb`'s files) offer Browsitory
    /// on folders and hand the file manager's folders to it. The app's binary is itself the
    /// `browsitory` command (#1391): the bundler installs it as `/usr/bin/browsitory`, so no
    /// wrapper script takes that path.
    #[test]
    fn the_linux_packages_open_folders_and_install_the_browsitory_command() {
        let conf: serde_json::Value =
            serde_json::from_str(&packaging_file("tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(conf["mainBinaryName"], "browsitory");
        for package in ["deb", "rpm"] {
            let settings = &conf["bundle"]["linux"][package];
            assert_eq!(
                settings["desktopTemplate"], "linux/browsitory.desktop",
                "{package}"
            );
            assert!(
                settings["files"].get("/usr/bin/browsitory").is_none(),
                "{package}: {settings}"
            );
        }
        let entry = packaging_file("linux/browsitory.desktop");
        let lines: Vec<&str> = entry.lines().collect();
        assert!(lines.contains(&"Exec={{exec}} %F"), "{entry}");
        assert!(lines.contains(&"MimeType=inode/directory;"), "{entry}");
        assert!(
            !Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("linux/browsitory")
                .exists(),
            "linux/browsitory is left over"
        );
    }

    /// The app's window names itself after the binary, `browsitory` (#1391): its Wayland app_id
    /// and its X11 WM_CLASS instance, checked on 0.24.0's `.rpm` under sway. The desktop entry's
    /// window class follows the binary's name, so docks and task bars match the window to it.
    #[test]
    fn the_desktop_entry_matches_the_window_to_the_binary() {
        let entry = packaging_file("linux/browsitory.desktop");
        let lines: Vec<&str> = entry.lines().collect();
        assert!(lines.contains(&"StartupWMClass={{exec}}"), "{entry}");
        assert!(lines.contains(&"Icon={{icon}}"), "{entry}");
    }

    /// The Windows installers put the app itself in the install folder as `browsitory.exe`
    /// (#1391), so that folder on `PATH` gives a `browsitory` command in cmd and PowerShell; a
    /// window program returns at once there. `browsitory.cmd` (#1339) is gone: `.exe` comes
    /// before `.cmd` in `PATHEXT`, so it would never run.
    #[test]
    fn the_windows_installers_put_the_browsitory_command_in_the_install_folder() {
        let base: serde_json::Value =
            serde_json::from_str(&packaging_file("tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(base["mainBinaryName"], "browsitory");
        let resources = base["bundle"]["resources"]
            .as_object()
            .expect("bundle.resources");
        assert_eq!(
            resources.get("../../THIRD_PARTY_NOTICES.md"),
            Some(&serde_json::json!("THIRD_PARTY_NOTICES.md"))
        );
        assert_eq!(resources.len(), 1, "{resources:?}");
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(!manifest.join("tauri.windows.conf.json").exists());
        assert!(!manifest.join("windows/browsitory.cmd").exists());
    }

    /// Menus sort the desktop entry under Development (#1385): the bundler turns the category
    /// `DeveloperTool` into `Categories=Development;` on Linux and
    /// `public.app-category.developer-tools` on macOS.
    #[test]
    fn the_app_is_filed_under_development() {
        let conf: serde_json::Value =
            serde_json::from_str(&packaging_file("tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(conf["bundle"]["category"], "DeveloperTool");
        let entry = packaging_file("linux/browsitory.desktop");
        assert!(
            entry
                .lines()
                .any(|line| line == "Categories={{categories}}"),
            "{entry}"
        );
    }

    /// An app up to 0.25.0 restarts after its in-app `.deb`/`.rpm` update by running the path
    /// it was started from, `/usr/bin/tauri-app` (#1391). The packages keep that path as a
    /// script that hands over to `/usr/bin/browsitory` by `exec`, so the window still names
    /// itself `browsitory` (a symlink would make it `tauri-app`).
    #[test]
    fn the_linux_packages_keep_tauri_app_for_the_restart_after_an_update() {
        let conf: serde_json::Value =
            serde_json::from_str(&packaging_file("tauri.conf.json")).expect("tauri.conf.json");
        for package in ["deb", "rpm"] {
            assert_eq!(
                conf["bundle"]["linux"][package]["files"]["/usr/bin/tauri-app"], "linux/tauri-app",
                "{package}"
            );
        }
        let command = packaging_file("linux/tauri-app");
        assert!(command.starts_with("#!/bin/sh\n"), "{command}");
        assert!(
            command.contains("\nexec /usr/bin/browsitory \"$@\"\n"),
            "{command}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("linux/tauri-app");
            let metadata = std::fs::symlink_metadata(path).expect("linux/tauri-app");
            assert!(metadata.file_type().is_file(), "linux/tauri-app is a link");
            let mode = metadata.permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "linux/tauri-app isn't executable");
        }
    }

    /// The `.exe` installer removes what an install up to 0.25.0 leaves in the folder (#1391):
    /// `browsitory.cmd`, which started `tauri-app.exe`, and `tauri-app.exe` itself in case the
    /// old install's registry doesn't name it (the bundler deletes the binary the registry's
    /// `MainBinaryName` names and moves the shortcuts to the new one).
    #[test]
    fn the_windows_installer_removes_what_older_versions_left() {
        let conf: serde_json::Value =
            serde_json::from_str(&packaging_file("tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(
            conf["bundle"]["windows"]["nsis"]["installerHooks"],
            "windows/installer-hooks.nsh"
        );
        let hooks = packaging_file("windows/installer-hooks.nsh");
        let lines: Vec<&str> = hooks.lines().map(str::trim).collect();
        let start = lines
            .iter()
            .position(|line| *line == "!macro NSIS_HOOK_POSTINSTALL")
            .unwrap_or_else(|| panic!("no NSIS_HOOK_POSTINSTALL: {hooks}"));
        let end = start
            + lines[start..]
                .iter()
                .position(|line| *line == "!macroend")
                .unwrap_or_else(|| panic!("no !macroend: {hooks}"));
        let body = &lines[start..end];
        assert!(
            body.contains(&r#"Delete "$INSTDIR\browsitory.cmd""#),
            "{hooks}"
        );
        assert!(
            body.contains(&r#"Delete "$INSTDIR\tauri-app.exe""#),
            "{hooks}"
        );
    }

    /// macOS opens a folder dropped on the Dock icon only in an app that declares folders.
    #[test]
    fn the_mac_app_accepts_folders() {
        let plist = packaging_file("Info.plist");
        assert!(plist.contains("<string>public.folder</string>"), "{plist}");
        assert!(
            plist.contains("<key>CFBundleDocumentTypes</key>"),
            "{plist}"
        );
    }

    #[test]
    fn a_launch_without_paths_sends_nothing() {
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.subscribe(), Vec::<String>::new());
        assert_eq!(queue.add(Vec::new()), None);
    }
}
