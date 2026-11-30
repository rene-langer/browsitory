//! #230: what the config keeps per repository moves to the repository's canonical path, once for
//! the spellings saved before, and when a repository is opened through another spelling.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use config::{
    canonicalize_repo_paths_at, get_graph_branch_selection_at, get_graph_collapse_merges_at,
    get_graph_remote_branch_selection_at, get_merge_preference_at, get_pull_preference_at,
    list_open_repos_at, list_pinned_repos_at, list_recent_repos_at, list_repo_aliases_at,
    list_user_commands_at, list_workspaces_at, rename_repo_path_at, MergeFastForward,
    PullStrategyPreference, RepoAlias,
};

/// A config saved by a version that kept the spelling the user opened: `/r/app` reached as
/// `/r/app-link` (a symbolic link), `/r/app/` and `/r/app/sub`; `/r/gone` no longer resolves.
const SAVED: &str = r#"recent_repos = ["/r/app-link", "/r/other", "/r/app/", "/r/gone"]
pinned_repos = ["/r/app/sub", "/r/pinned"]
active_repo = "/r/app-link"
graph_collapse_merges = ["/r/app/", "/r/other"]
future_setting = "kept"

[[open_repos]]
path = "/r/app-link"

[[open_repos]]
path = "/r/other"
workspace_id = "w2"

[[open_repos]]
path = "/r/app"
workspace_id = "w1"

[[open_repos]]
path = "/r/gone"

[[workspaces]]
id = "w1"
name = "ws"
root_path = "/r-link"
member_paths = ["/r-link/app", "/r-link/other"]

[[graph_branch_selections]]
repo_path = "/r/app"
selected_branches = ["older"]

[[graph_branch_selections]]
repo_path = "/r/other"
selected_branches = ["o"]

[[graph_branch_selections]]
repo_path = "/r/app-link"
selected_branches = ["newest"]

[[graph_remote_branch_selections]]
repo_path = "/r/app/"
selected_branches = ["origin/main"]

[[merge_preferences]]
repo_path = "/r/app-link"
fast_forward = "Never"
squash = true

[[merge_preferences]]
repo_path = "/r/app"
fast_forward = "Only"
squash = false

[[pull_preferences]]
repo_path = "/r/gone"
strategy = "Rebase"

[[pull_preferences]]
repo_path = "/r/app/sub"
strategy = "Merge"

[[repo_aliases]]
repo_path = "/r/app"
alias = "older name"

[[repo_aliases]]
repo_path = "/r/app-link"
alias = "newest name"

[[repo_user_commands]]
repo_path = "/r/app-link"

[[repo_user_commands.commands]]
id = "a"
name = "Lint"
command_line = "make lint"

[[repo_user_commands.commands]]
id = "c"
name = "Build"
command_line = "make"

[[repo_user_commands]]
repo_path = "/r/app"

[[repo_user_commands.commands]]
id = "a"
name = "Test"
command_line = "make test"

[[repo_user_commands.commands]]
id = "b"
name = "Build"
command_line = "make"
"#;

/// The canonical path of each spelling in `SAVED` that still resolves.
fn canonical(path: &Path) -> Option<PathBuf> {
    let canonical: HashMap<&str, &str> = [
        ("/r/app-link", "/r/app"),
        ("/r/app/", "/r/app"),
        ("/r/app/sub", "/r/app"),
        ("/r/app", "/r/app"),
        ("/r/other", "/r/other"),
        ("/r/pinned", "/r/pinned"),
        ("/r-link/app", "/r/app"),
        ("/r-link/other", "/r/other"),
    ]
    .into_iter()
    .collect();
    canonical
        .get(path.to_str().unwrap())
        .map(|path| PathBuf::from(*path))
}

fn saved() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(&file, SAVED).unwrap();
    (dir, file)
}

fn paths(paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

#[test]
fn recent_and_pinned_repositories_keep_one_entry_per_repository() {
    let (_dir, file) = saved();

    assert!(canonicalize_repo_paths_at(&file, canonical).unwrap());

    // Pinned first: the first spelling of a repository keeps its place, and a pinned one isn't
    // listed as recent too. `/r/gone` stays as it was.
    assert_eq!(
        list_pinned_repos_at(&file).unwrap(),
        paths(&["/r/app", "/r/pinned"])
    );
    assert_eq!(
        list_recent_repos_at(&file).unwrap(),
        paths(&["/r/app", "/r/pinned", "/r/other", "/r/gone"])
    );
}

#[test]
fn open_tabs_keep_one_entry_per_repository_in_its_first_place() {
    let (_dir, file) = saved();

    canonicalize_repo_paths_at(&file, canonical).unwrap();

    let (open, active) = list_open_repos_at(&file).unwrap();
    let open: Vec<(PathBuf, Option<String>)> = open
        .into_iter()
        .map(|entry| (entry.path, entry.workspace_id))
        .collect();
    // The first entry has no workspace, so it takes its duplicate's.
    assert_eq!(
        open,
        [
            (PathBuf::from("/r/app"), Some("w1".to_string())),
            (PathBuf::from("/r/other"), Some("w2".to_string())),
            (PathBuf::from("/r/gone"), None),
        ]
    );
    assert_eq!(active, Some(PathBuf::from("/r/app")));
}

/// Each setter moves its entry to the end of its list, so the last entry is the newest.
#[test]
fn per_repository_settings_keep_the_newest_entry() {
    let (_dir, file) = saved();

    canonicalize_repo_paths_at(&file, canonical).unwrap();

    let app = Path::new("/r/app");
    assert_eq!(
        get_graph_branch_selection_at(&file, app).unwrap(),
        Some(vec!["newest".to_string()])
    );
    assert_eq!(
        get_graph_branch_selection_at(&file, Path::new("/r/other")).unwrap(),
        Some(vec!["o".to_string()])
    );
    assert_eq!(
        get_graph_remote_branch_selection_at(&file, app).unwrap(),
        Some(vec!["origin/main".to_string()])
    );
    let merge = get_merge_preference_at(&file, app).unwrap().unwrap();
    assert_eq!(
        (merge.fast_forward, merge.squash),
        (MergeFastForward::Only, false)
    );
    assert_eq!(
        get_pull_preference_at(&file, app).unwrap(),
        Some(PullStrategyPreference::Merge)
    );
    assert_eq!(
        get_pull_preference_at(&file, Path::new("/r/gone")).unwrap(),
        Some(PullStrategyPreference::Rebase)
    );
    assert_eq!(
        list_repo_aliases_at(&file).unwrap(),
        [RepoAlias {
            repo_path: PathBuf::from("/r/app"),
            alias: "newest name".to_string(),
        }]
    );
    assert!(get_graph_collapse_merges_at(&file, app).unwrap());
    assert!(get_graph_collapse_merges_at(&file, Path::new("/r/other")).unwrap());
    let raw = std::fs::read_to_string(&file).unwrap();
    for gone in ["/r/app-link", "/r/app/sub", "\"/r/app/\""] {
        assert!(!raw.contains(gone), "{gone} still in:\n{raw}");
    }
}

/// The newest list of user commands comes first; an older list's commands that it lacks follow,
/// with a new id where theirs is taken.
#[test]
fn user_commands_of_every_spelling_are_merged() {
    let (_dir, file) = saved();

    canonicalize_repo_paths_at(&file, canonical).unwrap();

    let commands = list_user_commands_at(&file, Some(Path::new("/r/app")))
        .unwrap()
        .repository;
    let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Test", "Build", "Lint"]);
    assert_eq!(commands[0].id, "a");
    assert_eq!(commands[1].id, "b");
    assert!(!["a", "b", ""].contains(&commands[2].id.as_str()));
    assert_eq!(commands[2].command_line, "make lint");
    assert!(list_user_commands_at(&file, Some(Path::new("/r/app-link")))
        .unwrap()
        .repository
        .is_empty());
}

/// A workspace's members are the folders its root holds, as a scan of the root lists them.
#[test]
fn workspaces_and_unknown_settings_are_left_as_they_are() {
    let (_dir, file) = saved();

    canonicalize_repo_paths_at(&file, canonical).unwrap();

    let workspaces = list_workspaces_at(&file).unwrap();
    assert_eq!(workspaces.len(), 1);
    assert_eq!(workspaces[0].root_path, PathBuf::from("/r-link"));
    assert_eq!(
        workspaces[0].member_paths,
        paths(&["/r-link/app", "/r-link/other"])
    );
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("future_setting = \"kept\""));
}

#[test]
fn it_runs_once() {
    let (_dir, file) = saved();
    canonicalize_repo_paths_at(&file, canonical).unwrap();
    let after_first = std::fs::read_to_string(&file).unwrap();

    let again =
        canonicalize_repo_paths_at(&file, |path| panic!("asked for {} again", path.display()));

    assert!(!again.unwrap());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after_first);
}

#[test]
fn a_config_without_repositories_is_left_alone() {
    let dir = tempfile::TempDir::new().unwrap();
    let missing = dir.path().join("missing.toml");
    let file = dir.path().join("config.toml");
    let contents = "# by hand\nlast_seen_version = \"0.1.0\"\n";
    std::fs::write(&file, contents).unwrap();

    assert!(!canonicalize_repo_paths_at(&missing, canonical).unwrap());
    assert!(!canonicalize_repo_paths_at(&file, canonical).unwrap());

    assert!(!missing.exists());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), contents);
}

#[test]
fn renaming_a_spelling_merges_its_entries_into_the_canonical_path() {
    let (_dir, file) = saved();

    rename_repo_path_at(&file, Path::new("/r/app-link"), Path::new("/r/app")).unwrap();

    // `/r/app/` goes too: paths that differ only in a trailing separator are equal, as
    // `add_recent_repo` already treats them.
    assert_eq!(
        list_recent_repos_at(&file).unwrap(),
        paths(&["/r/app/sub", "/r/pinned", "/r/app", "/r/other", "/r/gone"])
    );
    let (open, active) = list_open_repos_at(&file).unwrap();
    let open: Vec<(PathBuf, Option<String>)> = open
        .into_iter()
        .map(|entry| (entry.path, entry.workspace_id))
        .collect();
    assert_eq!(
        open,
        [
            (PathBuf::from("/r/app"), Some("w1".to_string())),
            (PathBuf::from("/r/other"), Some("w2".to_string())),
            (PathBuf::from("/r/gone"), None),
        ]
    );
    assert_eq!(active, Some(PathBuf::from("/r/app")));
    assert_eq!(
        get_graph_branch_selection_at(&file, Path::new("/r/app")).unwrap(),
        Some(vec!["newest".to_string()])
    );
    assert_eq!(
        get_graph_branch_selection_at(&file, Path::new("/r/app-link")).unwrap(),
        None
    );
    // Other spellings are only moved by the one-time pass.
    assert_eq!(
        get_pull_preference_at(&file, Path::new("/r/app/sub")).unwrap(),
        Some(PullStrategyPreference::Merge)
    );
}

#[test]
fn renaming_a_spelling_the_config_never_saved_leaves_the_file_alone() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    let contents = "# by hand\nrecent_repos = [\"/r/app\"]\n";
    std::fs::write(&file, contents).unwrap();

    rename_repo_path_at(&file, Path::new("/r/app-link"), Path::new("/r/app")).unwrap();
    rename_repo_path_at(&file, Path::new("/r/app"), Path::new("/r/app")).unwrap();
    rename_repo_path_at(
        &dir.path().join("missing.toml"),
        Path::new("/r/a"),
        Path::new("/r/b"),
    )
    .unwrap();

    assert_eq!(std::fs::read_to_string(&file).unwrap(), contents);
    assert!(!dir.path().join("missing.toml").exists());
}
