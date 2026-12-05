//! Repo registry and user preferences.
//!
//! Phase 1 scope: a recent-repos list backed by a single TOML file in the OS config
//! directory. See `list_recent_repos`/`add_recent_repo`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use git_core::diff::MAX_CONTEXT_LINES;
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not determine the OS config directory")]
    NoConfigDir,
    #[error("failed to read config file: {0}")]
    Read(#[from] std::io::Error),
    #[error("failed to parse config file: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("failed to serialize config: {0}")]
    Serialize(#[from] toml::ser::Error),
    /// A user command that can't be stored (#893), with the command's name and the problem.
    #[error("{0}")]
    InvalidUserCommand(String),
    /// Another process has held the settings file's lock for 5 s without a sign of life
    /// (#1308): the change isn't saved rather than saved over that process's.
    #[error("another Browsitory window is stuck while saving settings; close it, then try again")]
    Locked,
}

mod compat;
mod replace;
mod repo_identity;
mod user_commands;
mod write_lock;
pub use repo_identity::*;
pub use user_commands::*;

use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const MAX_RECENT_REPOS: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub root_path: PathBuf,
    pub member_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphBranchSelection {
    pub repo_path: PathBuf,
    pub selected_branches: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphRemoteBranchSelection {
    pub repo_path: PathBuf,
    pub selected_branches: Vec<String>,
}

/// The merge dialog's fast-forward choice, as remembered per repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeFastForward {
    Allow,
    Never,
    Only,
}

/// The last confirmed "Merge into current branch" options for one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergePreference {
    pub repo_path: PathBuf,
    pub fast_forward: MergeFastForward,
    pub squash: bool,
}

/// How a diverged pull reconciles, as remembered per repository (#652).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullStrategyPreference {
    Merge,
    Rebase,
    FastForwardOnly,
}

/// The pull strategy last chosen for one repository (the toolbar's Pull menu, or "Remember" in
/// the diverged-pull dialog). It wins over the repository's `pull.rebase` / `pull.ff`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullPreference {
    pub repo_path: PathBuf,
    pub strategy: PullStrategyPreference,
}

/// A custom tab name for one repository (#625). Kept by path, apart from the open tabs, so it
/// survives closing the tab and a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoAlias {
    pub repo_path: PathBuf,
    pub alias: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenRepoEntry {
    pub path: PathBuf,
    #[serde(default)]
    pub workspace_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OpenReposFile {
    Current(Vec<OpenRepoEntry>),
    Legacy(Vec<PathBuf>),
}

fn deserialize_open_repos<'de, D>(deserializer: D) -> Result<Vec<OpenRepoEntry>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match OpenReposFile::deserialize(deserializer)? {
        OpenReposFile::Current(entries) => entries,
        OpenReposFile::Legacy(paths) => paths
            .into_iter()
            .map(|path| OpenRepoEntry {
                path,
                workspace_id: None,
            })
            .collect(),
    })
}

static WORKSPACE_ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A nanosecond timestamp plus an in-process counter, hex-formatted. Not a UUID — this repo
/// has no `uuid` dependency and doesn't need one: workspace ids are generated locally by a
/// single user, never compared across machines, so global uniqueness guarantees are overkill.
/// The counter alone (not just the timestamp) is what protects against two calls landing in
/// the same clock tick on a coarse-grained OS clock.
fn generate_workspace_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = WORKSPACE_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}-{counter:x}")
}

fn dedupe_workspace_name(existing: &[Workspace], name: &str, excluding_id: Option<&str>) -> String {
    let taken = |candidate: &str| {
        existing
            .iter()
            .any(|w| w.name == candidate && Some(w.id.as_str()) != excluding_id)
    };
    if !taken(name) {
        return name.to_string();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{name} ({n})");
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Global diff display/staging preferences, persisted as the `[diff]` TOML table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiffSettings {
    pub ignore_whitespace: bool,
    pub context_lines: u32,
    pub syntax_highlight: bool,
    #[serde(deserialize_with = "compat::or_default")]
    pub word_wrap: WordWrap,
    #[serde(deserialize_with = "compat::or_default")]
    pub algorithm: DiffAlgorithm,
    /// Render spaces, tabs and carriage returns as faint markers in diff lines (#616).
    pub show_whitespace: bool,
    /// Untracked files start expanded in the uncommitted changes (#623); off, they start
    /// collapsed and load nothing until expanded.
    pub expand_untracked: bool,
    /// The diff view's Auto layout (#1256) shows split from this width on, in pixels, and
    /// unified below it. Clamped to `AUTO_SPLIT_WIDTHS` on read and write.
    pub auto_split_width: u32,
}

/// The range `auto_split_width` is clamped to, in pixels.
pub const AUTO_SPLIT_WIDTHS: std::ops::RangeInclusive<u32> = 400..=4000;

impl DiffSettings {
    /// The settings with `context_lines` clamped to `MAX_CONTEXT_LINES` and `auto_split_width`
    /// to `AUTO_SPLIT_WIDTHS`.
    pub fn clamped(&self) -> Self {
        Self {
            context_lines: self.context_lines.min(MAX_CONTEXT_LINES),
            auto_split_width: self
                .auto_split_width
                .clamp(*AUTO_SPLIT_WIDTHS.start(), *AUTO_SPLIT_WIDTHS.end()),
            ..*self
        }
    }
}

/// The diff algorithm every diff and hunk/line action uses (#469). Stored as `"default"`,
/// `"patience"` or `"minimal"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffAlgorithm {
    #[default]
    Default,
    Patience,
    Minimal,
}

/// Whether diff lines wrap at the pane's width (`On`) or scroll sideways (`Off`). `Auto` leaves
/// it to the diff view: it wraps the split view, prose files and diffs with a very long line.
/// Stored as `"auto"`, `"on"` or `"off"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WordWrap {
    #[default]
    Auto,
    On,
    Off,
}

impl Default for DiffSettings {
    /// Whitespace and context default to `git_core::diff::DiffOptions::default()`'s.
    fn default() -> Self {
        let options = git_core::diff::DiffOptions::default();
        Self {
            ignore_whitespace: options.ignore_whitespace,
            context_lines: options.context_lines,
            syntax_highlight: true,
            word_wrap: WordWrap::Auto,
            algorithm: DiffAlgorithm::Default,
            show_whitespace: false,
            expand_untracked: true,
            auto_split_width: 1000,
        }
    }
}

/// Commit message editor preferences, persisted as the `[commit_message]` TOML table: the
/// summary length counter's soft limit, the body ruler columns (all clamped to
/// `COMMIT_MESSAGE_COLUMNS` on write), whether the rulers show, and whether the message field
/// checks spelling (#1259).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    from = "StoredCommitMessageSettings",
    into = "StoredCommitMessageSettings"
)]
pub struct CommitMessageSettings {
    pub summary_limit: u32,
    pub body_rulers: Vec<u32>,
    pub show_ruler: bool,
    pub spell_check: bool,
}

impl Default for CommitMessageSettings {
    fn default() -> Self {
        Self {
            summary_limit: 50,
            body_rulers: vec![72],
            show_ruler: true,
            spell_check: true,
        }
    }
}

/// `[commit_message]` as stored (#1259). `body_rulers` holds the columns. `body_ruler`, the one
/// column versions before it know, keeps the widest, so an older version still draws a ruler;
/// it stands in for a missing or unreadable list.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct StoredCommitMessageSettings {
    summary_limit: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    body_ruler: Option<u32>,
    #[serde(
        deserialize_with = "compat::or_default",
        skip_serializing_if = "Option::is_none"
    )]
    body_rulers: Option<Vec<u32>>,
    show_ruler: bool,
    spell_check: bool,
}

impl Default for StoredCommitMessageSettings {
    fn default() -> Self {
        let defaults = CommitMessageSettings::default();
        Self {
            summary_limit: defaults.summary_limit,
            body_ruler: None,
            body_rulers: None,
            show_ruler: defaults.show_ruler,
            spell_check: defaults.spell_check,
        }
    }
}

impl From<StoredCommitMessageSettings> for CommitMessageSettings {
    fn from(stored: StoredCommitMessageSettings) -> Self {
        let body_rulers = match (stored.body_rulers, stored.body_ruler) {
            (Some(columns), _) => columns,
            (None, Some(column)) => vec![column],
            (None, None) => Self::default().body_rulers,
        };
        Self {
            summary_limit: stored.summary_limit,
            body_rulers,
            show_ruler: stored.show_ruler,
            spell_check: stored.spell_check,
        }
    }
}

impl From<CommitMessageSettings> for StoredCommitMessageSettings {
    fn from(settings: CommitMessageSettings) -> Self {
        Self {
            summary_limit: settings.summary_limit,
            body_ruler: settings.body_rulers.iter().max().copied(),
            body_rulers: Some(settings.body_rulers),
            show_ruler: settings.show_ruler,
            spell_check: settings.spell_check,
        }
    }
}

/// The most ruler columns `set_commit_message_settings_at` keeps.
pub const MAX_BODY_RULERS: usize = 8;

/// The range `summary_limit` and each of `body_rulers` are clamped to.
pub const COMMIT_MESSAGE_COLUMNS: std::ops::RangeInclusive<u32> = 10..=200;

/// External editor/terminal commands, persisted as the `[tools]` TOML table. `None` means "use
/// the system default". Diff/merge tools are not here; they come from the user's git config.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExternalToolSettings {
    pub editor: Option<String>,
    pub terminal: Option<String>,
}

/// The SSH program for SSH remotes (#1264), persisted as the `[ssh]` TOML table. `None` means
/// libgit2's built-in transport. A Browsitory setting, never a git one, so no repository can set
/// it; see `git_core::ssh_program`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshSettings {
    pub program: Option<String>,
}

/// Fetch preferences, persisted as the `[fetch]` TOML table. `auto_fetch_minutes` is the
/// app-wide "Fetch automatically" interval; 0 (the default) is off. A repository can override
/// it in the UI (a per-repository preference the frontend keeps, like the Prune choice).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FetchSettings {
    pub auto_fetch_minutes: u32,
}

/// The longest "Fetch automatically" interval `set_fetch_settings_at` keeps (a day).
pub const MAX_AUTO_FETCH_MINUTES: u32 = 24 * 60;

/// The user's keyboard shortcuts (#898), persisted as the `[keybindings]` TOML table: each
/// shortcut the user changed, by id (`refresh`, `conflict-ours`), with its keys as names such as
/// `"mod+shift+k"` or `"F4"` (`mod` is Cmd on macOS, Ctrl elsewhere); an empty list is a shortcut
/// without keys. The frontend owns the ids and the key names and drops what it can't use. An
/// entry that is no list of strings is dropped on read, so a hand edit can't break the file. The
/// VS Code extension ignores the table: VS Code's own keybindings apply there (#900).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KeybindingSettings {
    #[serde(deserialize_with = "deserialize_keybindings")]
    pub overrides: BTreeMap<String, Vec<String>>,
}

impl KeybindingSettings {
    fn is_empty(&self) -> bool {
        self.overrides.is_empty()
    }
}

/// `[keybindings]`, without the entries that are no list of strings.
fn deserialize_keybindings<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Keys(Vec<String>),
        Other(serde::de::IgnoredAny),
    }
    let entries = BTreeMap::<String, Entry>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .filter_map(|(id, entry)| match entry {
            Entry::Keys(keys) => Some((id, keys)),
            Entry::Other(_) => None,
        })
        .collect())
}

/// Appearance preferences, persisted as the `[appearance]` TOML table (#615). `code_font` is a
/// font family tried before the default monospace stack, and `code_font_size` the pixel size of
/// file content; `None` keeps the built-in look for both. `tab_size` is the width of a tab in
/// columns. `date_format` is how dates are shown (#675), `time_format` with 12 or 24 hours
/// (#1255). Out-of-range values are clamped both on
/// read and on write
/// (`AppearanceSettings::clamped`), so a hand-edited file can't break the views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub code_font: Option<String>,
    pub code_font_size: Option<u32>,
    #[serde(deserialize_with = "compat::or_default")]
    pub ui_size: UiSize,
    pub tab_size: u32,
    #[serde(deserialize_with = "compat::or_default")]
    pub date_format: DateFormat,
    #[serde(deserialize_with = "compat::or_default")]
    pub time_format: TimeFormat,
}

/// 12- or 24-hour times (#1255): `system` follows the date format, the locale's clock for the
/// system date format and 24 hours for ISO dates. Stored as `"system"`, `"12h"` or `"24h"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "12h")]
    H12,
    #[serde(rename = "24h")]
    H24,
}

/// How dates are shown (#675): `iso` is `2026-11-11 14:05`, `system` the operating system's
/// short date and time. Stored as `"iso"` or `"system"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DateFormat {
    #[default]
    Iso,
    System,
}

/// The interface text scale: each maps the `--text-*` sizes. Stored as `"small"`, `"normal"`
/// or `"large"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiSize {
    Small,
    #[default]
    Normal,
    Large,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            code_font: None,
            code_font_size: None,
            ui_size: UiSize::Normal,
            tab_size: 4,
            date_format: DateFormat::Iso,
            time_format: TimeFormat::System,
        }
    }
}

/// The range `code_font_size` is clamped to, in pixels.
pub const CODE_FONT_SIZES: std::ops::RangeInclusive<u32> = 10..=24;
/// The range `tab_size` is clamped to, in columns.
pub const TAB_SIZES: std::ops::RangeInclusive<u32> = 1..=16;

impl AppearanceSettings {
    /// The settings with the font family trimmed (blank is unset) and both sizes clamped to
    /// `CODE_FONT_SIZES` and `TAB_SIZES`.
    pub fn clamped(&self) -> Self {
        let clamp =
            |n: u32, range: &std::ops::RangeInclusive<u32>| n.clamp(*range.start(), *range.end());
        Self {
            code_font: self
                .code_font
                .as_deref()
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .map(str::to_string),
            code_font_size: self.code_font_size.map(|n| clamp(n, &CODE_FONT_SIZES)),
            ui_size: self.ui_size,
            tab_size: clamp(self.tab_size, &TAB_SIZES),
            date_format: self.date_format,
            time_format: self.time_format,
        }
    }
}

/// Desktop app update preferences, persisted as the `[updates]` TOML table (#630).
/// `check_automatically` (on by default) checks for a new version when the app starts and every
/// few hours; off, the app checks only when asked ("Check for updates"). The VS Code extension
/// updates through its marketplace and ignores this table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    pub check_automatically: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            check_automatically: true,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct ConfigFile {
    // Recent repositories, newest first, at most `MAX_RECENT_REPOS`; never a pinned one.
    #[serde(default)]
    recent_repos: Vec<PathBuf>,
    // Pinned repositories (#766), in pin order: listed before `recent_repos`, no cap.
    #[serde(default)]
    pinned_repos: Vec<PathBuf>,
    #[serde(default)]
    active_repo: Option<PathBuf>,
    #[serde(default)]
    last_seen_version: Option<String>,
    // The repositories whose commit graph collapses merges (#617). A list of paths, so a plain
    // `key = [...]` line that must stay ahead of the tables below.
    #[serde(default)]
    graph_collapse_merges: Vec<PathBuf>,
    // Set once `canonicalize_repo_paths` has moved the repository paths to canonical ones (#230).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    repo_paths_canonical: bool,
    // `diff`, `tools`, `ssh`, `commit_message`, `fetch`, `appearance`, `updates` and
    // `keybindings` serialize as TOML tables (`[diff]`, `[tools]`, `[ssh]`, `[commit_message]`,
    // `[fetch]`, `[appearance]`, `[updates]`, `[keybindings]`).
    // Tables must follow plain `key = value` lines, so they sit after the plain keys.
    // The fields after it serialize as TOML array-of-tables because their element type is a
    // struct. TOML requires plain `key = value` lines and tables to precede an array-of-tables
    // section, so they must remain last. An empty one is left out of the file (#967): written as
    // `key = []`, it would clash with a `[[key]]` section added by hand.
    #[serde(default)]
    diff: DiffSettings,
    #[serde(default)]
    tools: ExternalToolSettings,
    #[serde(default)]
    ssh: SshSettings,
    #[serde(default)]
    commit_message: CommitMessageSettings,
    #[serde(default)]
    fetch: FetchSettings,
    #[serde(default)]
    appearance: AppearanceSettings,
    #[serde(default)]
    updates: UpdateSettings,
    #[serde(default, skip_serializing_if = "KeybindingSettings::is_empty")]
    keybindings: KeybindingSettings,
    #[serde(
        default,
        deserialize_with = "deserialize_open_repos",
        skip_serializing_if = "Vec::is_empty"
    )]
    open_repos: Vec<OpenRepoEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    workspaces: Vec<Workspace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    graph_branch_selections: Vec<GraphBranchSelection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    graph_remote_branch_selections: Vec<GraphRemoteBranchSelection>,
    // A remembered choice this version doesn't know is left out (#1137).
    #[serde(
        default,
        deserialize_with = "compat::readable_entries",
        skip_serializing_if = "Vec::is_empty"
    )]
    merge_preferences: Vec<MergePreference>,
    #[serde(
        default,
        deserialize_with = "compat::readable_entries",
        skip_serializing_if = "Vec::is_empty"
    )]
    pull_preferences: Vec<PullPreference>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    repo_aliases: Vec<RepoAlias>,
    /// The app-wide user commands (#893).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    user_commands: Vec<UserCommand>,
    /// Each repository's own user commands (#893), by path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    repo_user_commands: Vec<RepoUserCommands>,
}

fn config_file_path() -> Result<PathBuf, ConfigError> {
    if let Ok(dir) = std::env::var("BROWSITORY_CONFIG_DIR") {
        return Ok(PathBuf::from(dir).join("config.toml"));
    }
    let dirs = directories::ProjectDirs::from("com", "browsitory", "Browsitory")
        .ok_or(ConfigError::NoConfigDir)?;
    Ok(dirs.config_dir().join("config.toml"))
}

/// The pinned repositories (#766) in pin order, then the recent ones, newest first.
pub fn list_recent_repos() -> Result<Vec<PathBuf>, ConfigError> {
    list_recent_repos_at(&config_file_path()?)
}

/// Adds `path` to the front of the recent-repos list, de-duplicating it if already present
/// and capping the list at 10 entries (oldest dropped). A pinned `path` stays where it is.
pub fn add_recent_repo(path: &Path) -> Result<(), ConfigError> {
    add_recent_repo_at(&config_file_path()?, path)
}

/// Removes `path` from the recent-repos list (#690), unpinning it too; a path that isn't in it
/// is no error.
pub fn remove_recent_repo(path: &Path) -> Result<(), ConfigError> {
    remove_recent_repo_at(&config_file_path()?, path)
}

/// The pinned repositories (#766), in the order they were pinned.
pub fn list_pinned_repos() -> Result<Vec<PathBuf>, ConfigError> {
    list_pinned_repos_at(&config_file_path()?)
}

/// Pins `path` (#766): it is listed first, after the repositories pinned before it, and no longer
/// counts against the cap of 10 recent ones. Pinning a pinned path changes nothing.
pub fn pin_recent_repo(path: &Path) -> Result<(), ConfigError> {
    pin_recent_repo_at(&config_file_path()?, path)
}

/// Unpins `path` (#766): it becomes the newest recent repository (the oldest drops off past 10).
/// A path that isn't pinned is no error and changes nothing.
pub fn unpin_recent_repo(path: &Path) -> Result<(), ConfigError> {
    unpin_recent_repo_at(&config_file_path()?, path)
}

/// The recent repositories, pinned ones included, whose folder is gone (#690): each listed path
/// that isn't a directory now, in the list's order.
pub fn list_missing_recent_repos() -> Result<Vec<PathBuf>, ConfigError> {
    list_missing_recent_repos_at(&config_file_path()?)
}

/// Finds repositories directly beneath `root` by looking for a `.git` entry.
///
/// The scan intentionally examines only immediate child directories. A `.git` entry may be
/// either a directory (normal checkout) or a file (worktree/submodule checkout).
pub fn scan_repos_in_root(root: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    let mut repos = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path();
        if path.join(".git").exists() {
            repos.push(path);
        }
    }
    repos.sort();
    Ok(repos)
}

// Not `pub(crate)`: integration tests in `crates/config/tests/` are a separate compiled
// crate, so they need `pub` visibility to call these directly. They're still an
// implementation seam for tests, not part of the crate's intended public API surface —
// `list_recent_repos`/`add_recent_repo` are the real entry points other crates use.
pub fn list_recent_repos_at(config_file: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    let config = read_config(config_file)?;
    let recent: Vec<PathBuf> = config
        .recent_repos
        .into_iter()
        .filter(|path| !config.pinned_repos.contains(path))
        .collect();
    let mut listed = config.pinned_repos;
    listed.extend(recent);
    Ok(listed)
}

pub fn add_recent_repo_at(config_file: &Path, path: &Path) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        if config.pinned_repos.iter().any(|p| p == path) {
            return;
        }
        config.recent_repos.retain(|p| p != path);
        config.recent_repos.insert(0, path.to_path_buf());
        config.recent_repos.truncate(MAX_RECENT_REPOS);
    })
}

pub fn remove_recent_repo_at(config_file: &Path, path: &Path) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.recent_repos.retain(|p| p != path);
        config.pinned_repos.retain(|p| p != path);
    })
}

pub fn list_pinned_repos_at(config_file: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    Ok(read_config(config_file)?.pinned_repos)
}

pub fn pin_recent_repo_at(config_file: &Path, path: &Path) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        if config.pinned_repos.iter().any(|p| p == path) {
            return;
        }
        config.recent_repos.retain(|p| p != path);
        config.pinned_repos.push(path.to_path_buf());
    })
}

pub fn unpin_recent_repo_at(config_file: &Path, path: &Path) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        if !config.pinned_repos.iter().any(|p| p == path) {
            return;
        }
        config.pinned_repos.retain(|p| p != path);
        config.recent_repos.retain(|p| p != path);
        config.recent_repos.insert(0, path.to_path_buf());
        config.recent_repos.truncate(MAX_RECENT_REPOS);
    })
}

pub fn list_missing_recent_repos_at(config_file: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    let recent = list_recent_repos_at(config_file)?;
    Ok(recent.into_iter().filter(|path| !path.is_dir()).collect())
}

pub fn get_last_seen_version() -> Result<Option<String>, ConfigError> {
    get_last_seen_version_at(&config_file_path()?)
}

pub fn set_last_seen_version(version: &str) -> Result<(), ConfigError> {
    set_last_seen_version_at(&config_file_path()?, version)
}

pub fn get_last_seen_version_at(config_file: &Path) -> Result<Option<String>, ConfigError> {
    Ok(read_config(config_file)?.last_seen_version)
}

pub fn set_last_seen_version_at(config_file: &Path, version: &str) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.last_seen_version = Some(version.to_string());
    })
}

pub fn get_diff_settings() -> Result<DiffSettings, ConfigError> {
    get_diff_settings_at(&config_file_path()?)
}

pub fn set_diff_settings(settings: &DiffSettings) -> Result<(), ConfigError> {
    set_diff_settings_at(&config_file_path()?, settings)
}

/// The stored settings, `auto_split_width` clamped (see `DiffSettings::clamped`).
pub fn get_diff_settings_at(config_file: &Path) -> Result<DiffSettings, ConfigError> {
    let diff = read_config(config_file)?.diff;
    Ok(DiffSettings {
        auto_split_width: diff.clamped().auto_split_width,
        ..diff
    })
}

/// Persists `settings`, clamped (see `DiffSettings::clamped`).
pub fn set_diff_settings_at(
    config_file: &Path,
    settings: &DiffSettings,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.diff = settings.clamped();
    })
}

pub fn get_commit_message_settings() -> Result<CommitMessageSettings, ConfigError> {
    get_commit_message_settings_at(&config_file_path()?)
}

pub fn set_commit_message_settings(settings: &CommitMessageSettings) -> Result<(), ConfigError> {
    set_commit_message_settings_at(&config_file_path()?, settings)
}

pub fn get_commit_message_settings_at(
    config_file: &Path,
) -> Result<CommitMessageSettings, ConfigError> {
    Ok(read_config(config_file)?.commit_message)
}

/// Persists `settings`, clamping every column to `COMMIT_MESSAGE_COLUMNS` on write; the ruler
/// columns are kept in order, each once, at most `MAX_BODY_RULERS` of them (the lowest).
pub fn set_commit_message_settings_at(
    config_file: &Path,
    settings: &CommitMessageSettings,
) -> Result<(), ConfigError> {
    let clamp = |n: u32| {
        n.clamp(
            *COMMIT_MESSAGE_COLUMNS.start(),
            *COMMIT_MESSAGE_COLUMNS.end(),
        )
    };
    update_config(config_file, |config| {
        config.commit_message = CommitMessageSettings {
            summary_limit: clamp(settings.summary_limit),
            body_rulers: {
                let mut columns: Vec<u32> =
                    settings.body_rulers.iter().map(|&n| clamp(n)).collect();
                columns.sort_unstable();
                columns.dedup();
                columns.truncate(MAX_BODY_RULERS);
                columns
            },
            show_ruler: settings.show_ruler,
            spell_check: settings.spell_check,
        };
    })
}

pub fn get_fetch_settings() -> Result<FetchSettings, ConfigError> {
    get_fetch_settings_at(&config_file_path()?)
}

pub fn set_fetch_settings(settings: &FetchSettings) -> Result<(), ConfigError> {
    set_fetch_settings_at(&config_file_path()?, settings)
}

pub fn get_fetch_settings_at(config_file: &Path) -> Result<FetchSettings, ConfigError> {
    Ok(read_config(config_file)?.fetch)
}

/// Persists `settings`, clamping `auto_fetch_minutes` to `MAX_AUTO_FETCH_MINUTES` on write.
pub fn set_fetch_settings_at(
    config_file: &Path,
    settings: &FetchSettings,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.fetch = FetchSettings {
            auto_fetch_minutes: settings.auto_fetch_minutes.min(MAX_AUTO_FETCH_MINUTES),
        };
    })
}

pub fn get_appearance_settings() -> Result<AppearanceSettings, ConfigError> {
    get_appearance_settings_at(&config_file_path()?)
}

pub fn set_appearance_settings(settings: &AppearanceSettings) -> Result<(), ConfigError> {
    set_appearance_settings_at(&config_file_path()?, settings)
}

/// The stored settings, clamped (see `AppearanceSettings::clamped`).
pub fn get_appearance_settings_at(config_file: &Path) -> Result<AppearanceSettings, ConfigError> {
    Ok(read_config(config_file)?.appearance.clamped())
}

/// Persists `settings`, clamped (see `AppearanceSettings::clamped`).
pub fn set_appearance_settings_at(
    config_file: &Path,
    settings: &AppearanceSettings,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.appearance = settings.clamped();
    })
}

pub fn get_update_settings() -> Result<UpdateSettings, ConfigError> {
    get_update_settings_at(&config_file_path()?)
}

pub fn set_update_settings(settings: &UpdateSettings) -> Result<(), ConfigError> {
    set_update_settings_at(&config_file_path()?, settings)
}

pub fn get_update_settings_at(config_file: &Path) -> Result<UpdateSettings, ConfigError> {
    Ok(read_config(config_file)?.updates)
}

pub fn set_update_settings_at(
    config_file: &Path,
    settings: &UpdateSettings,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.updates = *settings;
    })
}

pub fn get_external_tool_settings() -> Result<ExternalToolSettings, ConfigError> {
    get_external_tool_settings_at(&config_file_path()?)
}

pub fn set_external_tool_settings(settings: &ExternalToolSettings) -> Result<(), ConfigError> {
    set_external_tool_settings_at(&config_file_path()?, settings)
}

pub fn get_external_tool_settings_at(
    config_file: &Path,
) -> Result<ExternalToolSettings, ConfigError> {
    Ok(read_config(config_file)?.tools)
}

/// Trims both commands; blank ones are stored as unset.
pub fn set_external_tool_settings_at(
    config_file: &Path,
    settings: &ExternalToolSettings,
) -> Result<(), ConfigError> {
    let clean = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    update_config(config_file, |config| {
        config.tools = ExternalToolSettings {
            editor: clean(&settings.editor),
            terminal: clean(&settings.terminal),
        };
    })
}

pub fn get_ssh_settings() -> Result<SshSettings, ConfigError> {
    get_ssh_settings_at(&config_file_path()?)
}

pub fn set_ssh_settings(settings: &SshSettings) -> Result<(), ConfigError> {
    set_ssh_settings_at(&config_file_path()?, settings)
}

pub fn get_ssh_settings_at(config_file: &Path) -> Result<SshSettings, ConfigError> {
    Ok(read_config(config_file)?.ssh)
}

/// Trims the program; a blank one is stored as unset. The hosts check it first
/// (`git_core::ssh_program::check_ssh_program`).
pub fn set_ssh_settings_at(config_file: &Path, settings: &SshSettings) -> Result<(), ConfigError> {
    let program = settings
        .program
        .as_deref()
        .map(str::trim)
        .filter(|program| !program.is_empty())
        .map(str::to_string);
    update_config(config_file, |config| {
        config.ssh = SshSettings { program };
    })
}

/// Makes every SSH connection of this process read the program from `config.toml` as it
/// connects (#1264), so a change applies to the next transfer, in every running window. Both
/// hosts call it at startup, right after `git_core::repo::configure_libgit2`.
pub fn use_ssh_program_setting() {
    git_core::ssh_program::set_program_source(|| {
        get_ssh_settings()
            .map(|settings| settings.program)
            .map_err(|error| error.to_string())
    });
}

pub fn list_workspaces() -> Result<Vec<Workspace>, ConfigError> {
    list_workspaces_at(&config_file_path()?)
}

pub fn list_workspaces_at(config_file: &Path) -> Result<Vec<Workspace>, ConfigError> {
    Ok(read_config(config_file)?.workspaces)
}

pub fn save_workspace(name: &str, root: &Path, members: &[PathBuf]) -> Result<String, ConfigError> {
    save_workspace_at(&config_file_path()?, name, root, members)
}

pub fn save_workspace_at(
    config_file: &Path,
    name: &str,
    root: &Path,
    members: &[PathBuf],
) -> Result<String, ConfigError> {
    update_config(config_file, |config| {
        let id = generate_workspace_id();
        let deduped_name = dedupe_workspace_name(&config.workspaces, name, None);
        config.workspaces.push(Workspace {
            id: id.clone(),
            name: deduped_name,
            root_path: root.to_path_buf(),
            member_paths: members.to_vec(),
        });
        id
    })
}

pub fn update_workspace(id: &str, name: &str, members: &[PathBuf]) -> Result<(), ConfigError> {
    update_workspace_at(&config_file_path()?, id, name, members)
}

pub fn update_workspace_at(
    config_file: &Path,
    id: &str,
    name: &str,
    members: &[PathBuf],
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        let deduped_name = dedupe_workspace_name(&config.workspaces, name, Some(id));
        if let Some(workspace) = config.workspaces.iter_mut().find(|w| w.id == id) {
            workspace.name = deduped_name;
            workspace.member_paths = members.to_vec();
        }
    })
}

pub fn delete_workspace(id: &str) -> Result<(), ConfigError> {
    delete_workspace_at(&config_file_path()?, id)
}

pub fn delete_workspace_at(config_file: &Path, id: &str) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.workspaces.retain(|w| w.id != id);
    })
}

pub fn list_open_repos() -> Result<(Vec<OpenRepoEntry>, Option<PathBuf>), ConfigError> {
    list_open_repos_at(&config_file_path()?)
}

pub fn set_open_repos(entries: &[OpenRepoEntry], active: Option<&Path>) -> Result<(), ConfigError> {
    set_open_repos_at(&config_file_path()?, entries, active)
}

pub fn list_open_repos_at(
    config_file: &Path,
) -> Result<(Vec<OpenRepoEntry>, Option<PathBuf>), ConfigError> {
    let config = read_config(config_file)?;
    Ok((config.open_repos, config.active_repo))
}

pub fn set_open_repos_at(
    config_file: &Path,
    entries: &[OpenRepoEntry],
    active: Option<&Path>,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.open_repos = entries.to_vec();
        config.active_repo = active.map(|p| p.to_path_buf());
    })
}

pub fn get_graph_branch_selection(repo_path: &Path) -> Result<Option<Vec<String>>, ConfigError> {
    get_graph_branch_selection_at(&config_file_path()?, repo_path)
}

pub fn set_graph_branch_selection(repo_path: &Path, local: &[String]) -> Result<(), ConfigError> {
    set_graph_branch_selection_at(&config_file_path()?, repo_path, local)
}

pub fn get_graph_branch_selection_at(
    config_file: &Path,
    repo_path: &Path,
) -> Result<Option<Vec<String>>, ConfigError> {
    let config = read_config(config_file)?;
    Ok(config
        .graph_branch_selections
        .into_iter()
        .find(|s| s.repo_path == repo_path)
        .map(|s| s.selected_branches))
}

pub fn set_graph_branch_selection_at(
    config_file: &Path,
    repo_path: &Path,
    local: &[String],
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config
            .graph_branch_selections
            .retain(|s| s.repo_path != repo_path);
        config.graph_branch_selections.push(GraphBranchSelection {
            repo_path: repo_path.to_path_buf(),
            selected_branches: local.to_vec(),
        });
    })
}

/// Forgets the saved graph branch selection of `repo_path`, so the graph shows every local
/// branch again, also ones created later ("Show all branches", #402). Not a setter taking
/// `None`: clearing is its own call, so no caller clears a selection by passing an empty value.
pub fn clear_graph_branch_selection(repo_path: &Path) -> Result<(), ConfigError> {
    clear_graph_branch_selection_at(&config_file_path()?, repo_path)
}

pub fn clear_graph_branch_selection_at(
    config_file: &Path,
    repo_path: &Path,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config
            .graph_branch_selections
            .retain(|s| s.repo_path != repo_path);
    })
}

pub fn get_graph_remote_branch_selection(
    repo_path: &Path,
) -> Result<Option<Vec<String>>, ConfigError> {
    get_graph_remote_branch_selection_at(&config_file_path()?, repo_path)
}

pub fn set_graph_remote_branch_selection(
    repo_path: &Path,
    remote: &[String],
) -> Result<(), ConfigError> {
    set_graph_remote_branch_selection_at(&config_file_path()?, repo_path, remote)
}

pub fn get_graph_remote_branch_selection_at(
    config_file: &Path,
    repo_path: &Path,
) -> Result<Option<Vec<String>>, ConfigError> {
    let config = read_config(config_file)?;
    Ok(config
        .graph_remote_branch_selections
        .into_iter()
        .find(|s| s.repo_path == repo_path)
        .map(|s| s.selected_branches))
}

pub fn set_graph_remote_branch_selection_at(
    config_file: &Path,
    repo_path: &Path,
    remote: &[String],
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config
            .graph_remote_branch_selections
            .retain(|s| s.repo_path != repo_path);
        config
            .graph_remote_branch_selections
            .push(GraphRemoteBranchSelection {
                repo_path: repo_path.to_path_buf(),
                selected_branches: remote.to_vec(),
            });
    })
}

/// Forgets the saved remote graph branch selection of `repo_path`: the graph walks no remote
/// branch and shows every remote badge again (#402). See `clear_graph_branch_selection`.
pub fn clear_graph_remote_branch_selection(repo_path: &Path) -> Result<(), ConfigError> {
    clear_graph_remote_branch_selection_at(&config_file_path()?, repo_path)
}

pub fn clear_graph_remote_branch_selection_at(
    config_file: &Path,
    repo_path: &Path,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config
            .graph_remote_branch_selections
            .retain(|s| s.repo_path != repo_path);
    })
}

/// Whether the commit graph of `repo_path` collapses merges ("Collapse merges", #617). Off until
/// turned on.
pub fn get_graph_collapse_merges(repo_path: &Path) -> Result<bool, ConfigError> {
    get_graph_collapse_merges_at(&config_file_path()?, repo_path)
}

pub fn set_graph_collapse_merges(repo_path: &Path, collapse: bool) -> Result<(), ConfigError> {
    set_graph_collapse_merges_at(&config_file_path()?, repo_path, collapse)
}

pub fn get_graph_collapse_merges_at(
    config_file: &Path,
    repo_path: &Path,
) -> Result<bool, ConfigError> {
    let config = read_config(config_file)?;
    Ok(config.graph_collapse_merges.iter().any(|p| p == repo_path))
}

pub fn set_graph_collapse_merges_at(
    config_file: &Path,
    repo_path: &Path,
    collapse: bool,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.graph_collapse_merges.retain(|p| p != repo_path);
        if collapse {
            config.graph_collapse_merges.push(repo_path.to_path_buf());
        }
    })
}

fn read_config(path: &Path) -> Result<ConfigFile, ConfigError> {
    match replace::read(path)? {
        Some(contents) => Ok(toml::from_str(&contents)?),
        None => Ok(ConfigFile::default()),
    }
}

/// Reads the file, lets `change` edit it and writes it back, as one step against every other
/// writer of the file, in this process or another (#1127). Every setter goes through here. What
/// this version doesn't know of the file stays in it (`compat::merge`, #1137).
pub(crate) fn update_config<T>(
    path: &Path,
    change: impl FnOnce(&mut ConfigFile) -> T,
) -> Result<T, ConfigError> {
    let _guard = write_lock::lock(path).map_err(|write_lock::Stuck| ConfigError::Locked)?;
    let original: toml::Table = match replace::read(path)? {
        Some(contents) => toml::from_str(&contents)?,
        None => toml::Table::new(),
    };
    let mut config: ConfigFile = toml::Value::Table(original.clone()).try_into()?;
    let known = as_table(&config)?;
    let result = change(&mut config);
    let merged = compat::merge(original, &known, &as_table(&config)?);
    write_config(path, &toml::to_string_pretty(&merged)?)?;
    Ok(result)
}

fn as_table(config: &ConfigFile) -> Result<toml::Table, ConfigError> {
    match toml::Value::try_from(config)? {
        toml::Value::Table(table) => Ok(table),
        _ => unreachable!("a struct serializes as a table"),
    }
}

fn write_config(path: &Path, contents: &str) -> Result<(), ConfigError> {
    // A `config.toml` that links into a dotfiles folder stays a link: the file it points to is
    // replaced, not the link.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    std::io::Write::write_all(&mut tmp, contents.as_bytes())?;
    // On disk before the rename, so a power loss can't leave an empty or cut-off file.
    tmp.as_file().sync_all()?;
    // Not `persist`: its MoveFileExW can't replace a file a getter has open on Windows (#1219).
    // `keep` clears the temp file's FILE_ATTRIBUTE_TEMPORARY there.
    let kept = tmp.into_temp_path().keep().map_err(|e| e.error)?;
    if let Err(error) = replace::replace(&kept, &path) {
        let _ = fs::remove_file(&kept);
        return Err(error.into());
    }
    Ok(())
}

pub fn get_merge_preference(repo_path: &Path) -> Result<Option<MergePreference>, ConfigError> {
    get_merge_preference_at(&config_file_path()?, repo_path)
}

pub fn set_merge_preference(
    repo_path: &Path,
    fast_forward: MergeFastForward,
    squash: bool,
) -> Result<(), ConfigError> {
    set_merge_preference_at(&config_file_path()?, repo_path, fast_forward, squash)
}

pub fn get_merge_preference_at(
    config_file: &Path,
    repo_path: &Path,
) -> Result<Option<MergePreference>, ConfigError> {
    let config = read_config(config_file)?;
    Ok(config
        .merge_preferences
        .into_iter()
        .find(|p| p.repo_path == repo_path))
}

pub fn set_merge_preference_at(
    config_file: &Path,
    repo_path: &Path,
    fast_forward: MergeFastForward,
    squash: bool,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config
            .merge_preferences
            .retain(|p| p.repo_path != repo_path);
        config.merge_preferences.push(MergePreference {
            repo_path: repo_path.to_path_buf(),
            fast_forward,
            squash,
        });
    })
}

pub fn get_pull_preference(
    repo_path: &Path,
) -> Result<Option<PullStrategyPreference>, ConfigError> {
    get_pull_preference_at(&config_file_path()?, repo_path)
}

pub fn set_pull_preference(
    repo_path: &Path,
    strategy: PullStrategyPreference,
) -> Result<(), ConfigError> {
    set_pull_preference_at(&config_file_path()?, repo_path, strategy)
}

pub fn get_pull_preference_at(
    config_file: &Path,
    repo_path: &Path,
) -> Result<Option<PullStrategyPreference>, ConfigError> {
    Ok(read_config(config_file)?
        .pull_preferences
        .into_iter()
        .find(|p| p.repo_path == repo_path)
        .map(|p| p.strategy))
}

pub fn set_pull_preference_at(
    config_file: &Path,
    repo_path: &Path,
    strategy: PullStrategyPreference,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.pull_preferences.retain(|p| p.repo_path != repo_path);
        config.pull_preferences.push(PullPreference {
            repo_path: repo_path.to_path_buf(),
            strategy,
        });
    })
}

pub fn list_repo_aliases() -> Result<Vec<RepoAlias>, ConfigError> {
    list_repo_aliases_at(&config_file_path()?)
}

pub fn set_repo_alias(repo_path: &Path, alias: Option<&str>) -> Result<(), ConfigError> {
    set_repo_alias_at(&config_file_path()?, repo_path, alias)
}

pub fn list_repo_aliases_at(config_file: &Path) -> Result<Vec<RepoAlias>, ConfigError> {
    Ok(read_config(config_file)?.repo_aliases)
}

/// Stores `alias`, trimmed, as the tab name of `repo_path`. `None` or a blank alias removes it,
/// so the tab shows the folder name again.
pub fn set_repo_alias_at(
    config_file: &Path,
    repo_path: &Path,
    alias: Option<&str>,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.repo_aliases.retain(|a| a.repo_path != repo_path);
        if let Some(alias) = alias.map(str::trim).filter(|a| !a.is_empty()) {
            config.repo_aliases.push(RepoAlias {
                repo_path: repo_path.to_path_buf(),
                alias: alias.to_string(),
            });
        }
    })
}

pub fn get_keybinding_settings() -> Result<KeybindingSettings, ConfigError> {
    get_keybinding_settings_at(&config_file_path()?)
}

pub fn set_keybinding_settings(settings: &KeybindingSettings) -> Result<(), ConfigError> {
    set_keybinding_settings_at(&config_file_path()?, settings)
}

pub fn get_keybinding_settings_at(config_file: &Path) -> Result<KeybindingSettings, ConfigError> {
    Ok(read_config(config_file)?.keybindings)
}

/// Persists `settings`; no overrides leave no `[keybindings]` table.
pub fn set_keybinding_settings_at(
    config_file: &Path,
    settings: &KeybindingSettings,
) -> Result<(), ConfigError> {
    update_config(config_file, |config| {
        config.keybindings = settings.clone();
    })
}
