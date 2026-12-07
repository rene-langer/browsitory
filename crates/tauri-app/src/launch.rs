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
    /// on folders, hand the file manager's folders to it, and install a `browsitory` command
    /// beside the app's own binary, `tauri-app`.
    #[test]
    fn the_linux_packages_open_folders_and_install_the_browsitory_command() {
        let conf: serde_json::Value =
            serde_json::from_str(&packaging_file("tauri.conf.json")).expect("tauri.conf.json");
        for package in ["deb", "rpm"] {
            let settings = &conf["bundle"]["linux"][package];
            assert_eq!(
                settings["desktopTemplate"], "linux/browsitory.desktop",
                "{package}"
            );
            assert_eq!(
                settings["files"]["/usr/bin/browsitory"], "linux/browsitory",
                "{package}"
            );
        }
        let entry = packaging_file("linux/browsitory.desktop");
        let lines: Vec<&str> = entry.lines().collect();
        assert!(lines.contains(&"Exec={{exec}} %F"), "{entry}");
        assert!(lines.contains(&"MimeType=inode/directory;"), "{entry}");
        let command = packaging_file("linux/browsitory");
        assert!(command.starts_with("#!/bin/sh\n"), "{command}");
        assert!(
            command.contains("\nexec /usr/bin/tauri-app \"$@\"\n"),
            "{command}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("linux/browsitory");
            let mode = std::fs::metadata(path)
                .expect("linux/browsitory")
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111, "linux/browsitory isn't executable");
        }
    }

    /// The app's window names itself after the binary, `tauri-app` (#1339): its Wayland app_id
    /// and its X11 WM_CLASS instance, checked on 0.24.0's `.rpm` under sway. The desktop entry's
    /// window class follows the binary's name, so docks and task bars match the window to it.
    #[test]
    fn the_desktop_entry_matches_the_window_to_the_binary() {
        let entry = packaging_file("linux/browsitory.desktop");
        let lines: Vec<&str> = entry.lines().collect();
        assert!(lines.contains(&"StartupWMClass={{exec}}"), "{entry}");
        assert!(lines.contains(&"Icon={{icon}}"), "{entry}");
    }

    /// The Windows installers put `browsitory.cmd` beside the app's binary, `tauri-app.exe`
    /// (#1339), so the install folder on `PATH` gives a `browsitory` command in cmd and
    /// PowerShell. It starts the app without waiting for it, from the caller's folder, with all
    /// the arguments.
    #[test]
    fn the_windows_installers_put_a_browsitory_command_beside_the_app() {
        let conf: serde_json::Value =
            serde_json::from_str(&packaging_file("tauri.windows.conf.json"))
                .expect("tauri.windows.conf.json");
        assert_eq!(
            conf["bundle"]["resources"]["windows/browsitory.cmd"], "browsitory.cmd",
            "{conf}"
        );
        // Tauri merges the platform file into tauri.conf.json: the notices stay.
        let base: serde_json::Value =
            serde_json::from_str(&packaging_file("tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(
            base["bundle"]["resources"]["../../THIRD_PARTY_NOTICES.md"],
            "THIRD_PARTY_NOTICES.md"
        );
        let command = packaging_file("windows/browsitory.cmd");
        assert!(command.starts_with("@echo off\r\n"), "{command:?}");
        assert!(
            command.contains("\r\nstart \"\" \"%~dp0tauri-app.exe\" %*\r\n"),
            "{command:?}"
        );
        assert!(
            !command.replace("\r\n", "").contains('\n'),
            "browsitory.cmd needs CRLF line ends: {command:?}"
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
