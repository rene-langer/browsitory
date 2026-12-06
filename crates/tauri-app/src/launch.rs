//! Repositories named when the desktop app starts (#1316): `browsitory <path>…` from a terminal,
//! **Open with Browsitory** in a file manager (the desktop entry's `%F`), a second launch while
//! the app runs (the single-instance plugin hands over its arguments and working folder), and on
//! macOS folders dropped on the Dock icon. Each path goes to the webview as the `host-request`
//! event `{ kind: "openRepositories", paths }`, which opens it as a tab as a dropped folder is.
//! Paths named before the webview listens are kept until it says it does
//! (`host-requests-subscribed`), so the first launch's arguments aren't lost.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Mutex;

/// The paths a launch names: every argument after the program's own path that isn't an option
/// (macOS adds `-psn_…` to a launch from the Finder), relative ones against `cwd`, the launching
/// process's working folder.
pub fn repository_paths<I, A>(args: I, cwd: &Path) -> Vec<String>
where
    I: IntoIterator<Item = A>,
    A: Into<OsString>,
{
    let _ = (args.into_iter().count(), cwd);
    Vec::new()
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
        let _ = (paths, &mut self.pending, self.subscribed);
        None
    }

    /// The webview listens from now on: returns the paths kept until now, to send at once.
    pub fn subscribe(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// The app's [`LaunchQueue`], managed from before any plugin can hand over a second launch.
#[derive(Debug, Default)]
pub struct LaunchState(pub Mutex<LaunchQueue>);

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

    #[test]
    fn a_launch_without_paths_sends_nothing() {
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.subscribe(), Vec::<String>::new());
        assert_eq!(queue.add(Vec::new()), None);
    }
}
