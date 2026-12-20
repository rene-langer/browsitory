//! Persists the undo/redo stacks to `<gitdir>/browsitory/undo.json` and keeps every object they
//! reference reachable from `refs/browsitory/undo/<worktree-key>` so `git gc` can't prune them.
use super::atomic_file::write_atomically;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use git2::{ObjectType, Oid, Repository, Signature};
use git_core::undo::{HeadState, RepoSnapshot, SkippedFile};
use serde::{Deserialize, Serialize};

pub(super) const UNDO_LIMIT: usize = 50;
/// Version 2 (#1093) marks snapshots that can leave files unsaved (#1065, #1090), version 3
/// snapshots with intent-to-add paths (#1174), branch settings (#1151) and work-tree entries
/// without an index tree (#1147): a build that reads only older versions ignores the whole file
/// rather than act on snapshots it misreads, and never overwrites it.
const FORMAT_VERSION: u32 = 3;
/// Versions 1 and 2 are what older builds wrote (and builds with #1088 alone, whose `skipped`
/// files this build understands), so they still load.
const READABLE_VERSIONS: std::ops::RangeInclusive<u32> = 1..=FORMAT_VERSION;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UndoEntry {
    /// Names this entry among every entry of the history, so an Undo meant for it is never
    /// applied to another (#1490). Empty in entries saved before ids existed.
    pub id: String,
    pub label: String,
    pub before: RepoSnapshot,
    pub after: RepoSnapshot,
}

/// A paused operation's entry (a conflicted merge or pick, a stopped sequence, a paused
/// rebase): recorded with this label once the operation `operation` (an
/// `OperationProbe::marker`) ends, dropped if another operation, or none, is in progress then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PendingEntry {
    pub label: String,
    pub before: RepoSnapshot,
    pub operation: String,
}

#[derive(Debug, Default)]
pub(super) struct UndoStacks {
    pub undo: Vec<UndoEntry>,
    pub redo: Vec<UndoEntry>,
    pub pending: Option<PendingEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
enum StoredHead {
    Branch(String),
    Detached(String),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSnapshot {
    head: StoredHead,
    refs: BTreeMap<String, String>,
    /// Absent for a work-tree entry's snapshot (#1147), which records no index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    index_tree: Option<String>,
    /// The index's intent-to-add paths (#1174); absent when there are none.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    intent_to_add: BTreeSet<String>,
    /// The settings (`[variable, value]`, in file order) of the branches the entry creates or
    /// deletes (#1151); absent when there are none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    branch_config: BTreeMap<String, Vec<(String, String)>>,
    worktree_tree: Option<String>,
    /// The files the snapshot didn't store for their size (#1065); absent when there are none.
    /// Builds that predate it never read it: they ignore a version 2 file (#1093).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    skipped: BTreeMap<String, StoredSkipped>,
    /// The blob listing the untracked files the snapshot didn't store for their number (#1090);
    /// absent when there are none. Pinned by the anchor like the trees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unsaved_untracked: Option<String>,
    /// The blob of `info/exclude` (#1394); absent while it is missing, and in entries saved
    /// before snapshots held it (both sides absent: the entry never touches the file). Pinned by
    /// the anchor like the trees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    info_exclude: Option<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSkipped {
    size: u64,
    mtime_secs: i64,
    mtime_nanos: u32,
    ino: u64,
    mode: u32,
}

impl From<&SkippedFile> for StoredSkipped {
    fn from(file: &SkippedFile) -> Self {
        Self {
            size: file.size,
            mtime_secs: file.mtime.0,
            mtime_nanos: file.mtime.1,
            ino: file.ino,
            mode: file.mode,
        }
    }
}

impl From<StoredSkipped> for SkippedFile {
    fn from(stored: StoredSkipped) -> Self {
        Self {
            size: stored.size,
            mtime: (stored.mtime_secs, stored.mtime_nanos),
            ino: stored.ino,
            mode: stored.mode,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredEntry {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    id: String,
    label: String,
    before: StoredSnapshot,
    after: StoredSnapshot,
}

#[derive(Serialize, Deserialize)]
struct StoredPending {
    label: String,
    before: StoredSnapshot,
    operation: String,
}

/// `pending` is optional (added within version 1): builds that predate it ignore it (no
/// `deny_unknown_fields`) and drop it on their next save, which only loses the pending entry.
#[derive(Serialize, Deserialize)]
struct StoredFile {
    version: u32,
    undo: Vec<StoredEntry>,
    redo: Vec<StoredEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<StoredPending>,
}

impl From<&RepoSnapshot> for StoredSnapshot {
    fn from(snapshot: &RepoSnapshot) -> Self {
        Self {
            head: match &snapshot.head {
                HeadState::Branch(name) => StoredHead::Branch(name.clone()),
                HeadState::Detached(oid) => StoredHead::Detached(oid.clone()),
            },
            refs: snapshot.refs.clone(),
            index_tree: snapshot.index_tree.clone(),
            intent_to_add: snapshot.intent_to_add.clone(),
            branch_config: snapshot.branch_config.clone(),
            worktree_tree: snapshot.worktree_tree.clone(),
            unsaved_untracked: snapshot.unsaved_untracked.clone(),
            info_exclude: snapshot.info_exclude.clone(),
            skipped: snapshot
                .skipped
                .iter()
                .map(|(path, file)| (path.clone(), file.into()))
                .collect(),
        }
    }
}

impl From<StoredSnapshot> for RepoSnapshot {
    fn from(stored: StoredSnapshot) -> Self {
        Self {
            head: match stored.head {
                StoredHead::Branch(name) => HeadState::Branch(name),
                StoredHead::Detached(oid) => HeadState::Detached(oid),
            },
            refs: stored.refs,
            index_tree: stored.index_tree,
            intent_to_add: stored.intent_to_add,
            branch_config: stored.branch_config,
            worktree_tree: stored.worktree_tree,
            unsaved_untracked: stored.unsaved_untracked,
            info_exclude: stored.info_exclude,
            skipped: stored
                .skipped
                .into_iter()
                .map(|(path, file)| (path, file.into()))
                .collect(),
        }
    }
}

fn to_stored(entries: &[UndoEntry]) -> Vec<StoredEntry> {
    entries
        .iter()
        .map(|entry| StoredEntry {
            id: entry.id.clone(),
            label: entry.label.clone(),
            before: (&entry.before).into(),
            after: (&entry.after).into(),
        })
        .collect()
}

fn from_stored(entries: Vec<StoredEntry>) -> Vec<UndoEntry> {
    entries
        .into_iter()
        .map(|entry| UndoEntry {
            id: entry.id,
            label: entry.label,
            before: entry.before.into(),
            after: entry.after.into(),
        })
        .collect()
}

pub(super) struct UndoStore {
    file: PathBuf,
    anchor_ref: String,
    keep_prefix: String,
    mtime: Option<SystemTime>,
    /// The file on disk has a version we don't understand; never overwrite it.
    blocked: bool,
}

impl UndoStore {
    pub fn open(repo: &Repository) -> (Self, UndoStacks) {
        let (anchor_ref, keep_prefix) = match worktree_name(repo) {
            None => (
                "refs/browsitory/undo/main".to_string(),
                "refs/browsitory/undo-keep/main/".to_string(),
            ),
            Some(name) => (
                format!("refs/browsitory/undo/wt/{name}"),
                format!("refs/browsitory/undo-keep/wt/{name}/"),
            ),
        };
        let mut store = Self {
            file: repo.path().join("browsitory").join("undo.json"),
            anchor_ref,
            keep_prefix,
            mtime: None,
            blocked: false,
        };
        let stacks = store.load();
        (store, stacks)
    }

    /// `undo.json` was written by a newer version and is never overwritten.
    pub fn is_blocked(&self) -> bool {
        self.blocked
    }

    /// Reads `undo.json` again whatever its mtime says: under the state lock, before a write
    /// (another process may have written within one mtime tick).
    pub fn reload(&mut self, stacks: &mut UndoStacks) {
        *stacks = self.load();
    }

    pub fn reload_if_changed(&mut self, stacks: &mut UndoStacks) {
        if modified(&self.file) != self.mtime {
            *stacks = self.load();
        }
    }

    /// Order matters: anchor and keep refs first, then the JSON, then stale keep refs. A failure
    /// before the JSON write leaves the previous JSON valid and everything it needs still pinned.
    pub fn save(&mut self, repo: &Repository, stacks: &UndoStacks) -> Result<(), String> {
        if self.blocked {
            return Err("undo history was written by a newer version; not overwriting".to_string());
        }
        let file = StoredFile {
            version: FORMAT_VERSION,
            undo: to_stored(&stacks.undo),
            redo: to_stored(&stacks.redo),
            pending: stacks.pending.as_ref().map(|pending| StoredPending {
                label: pending.label.clone(),
                before: (&pending.before).into(),
                operation: pending.operation.clone(),
            }),
        };
        let json = serde_json::to_vec_pretty(&file).map_err(|error| error.to_string())?;
        let kept = self
            .write_anchor(repo, stacks)
            .map_err(|error| error.to_string())?;

        let dir = self.file.parent().expect("undo file has a parent");
        fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        write_atomically(&self.file, &json).map_err(|error| error.to_string())?;
        self.mtime = modified(&self.file);

        let empty = stacks.undo.is_empty() && stacks.redo.is_empty() && stacks.pending.is_none();
        self.delete_stale(repo, kept, empty)
            .map_err(|error| error.to_string())
    }

    fn load(&mut self) -> UndoStacks {
        self.mtime = modified(&self.file);
        self.blocked = false;
        let Ok(bytes) = fs::read(&self.file) else {
            return UndoStacks::default();
        };
        match serde_json::from_slice::<StoredFile>(&bytes) {
            Ok(file) if READABLE_VERSIONS.contains(&file.version) => UndoStacks {
                undo: from_stored(file.undo),
                redo: from_stored(file.redo),
                pending: file.pending.map(|pending| PendingEntry {
                    label: pending.label,
                    before: pending.before.into(),
                    operation: pending.operation,
                }),
            },
            Ok(file) => {
                eprintln!(
                    "browsitory: ignoring undo history with unknown version {}",
                    file.version
                );
                self.blocked = true;
                UndoStacks::default()
            }
            Err(error) => {
                eprintln!("browsitory: ignoring unreadable undo history: {error}");
                UndoStacks::default()
            }
        }
    }

    /// Writes the anchor and keep refs; returns how many keep refs are current.
    fn write_anchor(&self, repo: &Repository, stacks: &UndoStacks) -> Result<usize, git2::Error> {
        let mut snapshots: Vec<(String, &RepoSnapshot)> = Vec::new();
        for (n, entry) in stacks.undo.iter().chain(stacks.redo.iter()).enumerate() {
            snapshots.push((format!("{n}-before"), &entry.before));
            snapshots.push((format!("{n}-after"), &entry.after));
        }
        if let Some(pending) = &stacks.pending {
            snapshots.push(("pending-before".to_string(), &pending.before));
        }
        if snapshots.is_empty() {
            return Ok(0);
        }

        let mut builder = repo.treebuilder(None)?;
        let mut referenced: BTreeSet<Oid> = BTreeSet::new();
        for (name, snapshot) in snapshots {
            if let Some(tree) = &snapshot.index_tree {
                builder.insert(format!("{name}-index"), Oid::from_str(tree)?, 0o040000)?;
            }
            if let Some(tree) = &snapshot.worktree_tree {
                builder.insert(format!("{name}-worktree"), Oid::from_str(tree)?, 0o040000)?;
            }
            if let Some(list) = &snapshot.unsaved_untracked {
                builder.insert(format!("{name}-untracked"), Oid::from_str(list)?, 0o100644)?;
            }
            if let Some(exclude) = &snapshot.info_exclude {
                builder.insert(format!("{name}-exclude"), Oid::from_str(exclude)?, 0o100644)?;
            }
            if let HeadState::Detached(oid) = &snapshot.head {
                referenced.insert(Oid::from_str(oid)?);
            }
            for oid in snapshot.refs.values() {
                referenced.insert(Oid::from_str(oid)?);
            }
        }
        let tree = repo.find_tree(builder.write()?)?;

        let mut parents = Vec::new();
        let mut keep = 0;
        for oid in referenced {
            let Ok(object) = repo.find_object(oid, None) else {
                continue;
            };
            if object.kind() == Some(ObjectType::Commit) {
                parents.push(object.peel_to_commit()?);
            } else {
                // A commit can't parent a tag object (or a tag pointing at a tree/blob); pin it
                // with its own ref instead.
                repo.reference(
                    &format!("{}{keep}", self.keep_prefix),
                    oid,
                    true,
                    "browsitory undo keep",
                )?;
                keep += 1;
            }
        }
        let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
        let signature = Signature::now("Browsitory", "browsitory@localhost")?;
        let anchor = repo.commit(
            None,
            &signature,
            &signature,
            "browsitory undo anchor",
            &tree,
            &parent_refs,
        )?;
        repo.reference(&self.anchor_ref, anchor, true, "browsitory undo anchor")?;
        Ok(keep)
    }

    /// Removes keep refs numbered `kept..` and, when both stacks are empty, the anchor itself.
    fn delete_stale(&self, repo: &Repository, kept: usize, empty: bool) -> Result<(), git2::Error> {
        let mut stale = Vec::new();
        for reference in repo.references_glob(&format!("{}*", self.keep_prefix))? {
            let reference = reference?;
            let Ok(name) = reference.name() else { continue };
            let index = name
                .strip_prefix(&self.keep_prefix)
                .and_then(|n| n.parse::<usize>().ok());
            if index.is_none_or(|n| n >= kept) {
                stale.push(name.to_string());
            }
        }
        for name in stale {
            repo.find_reference(&name)?.delete()?;
        }
        if empty {
            if let Ok(mut anchor) = repo.find_reference(&self.anchor_ref) {
                anchor.delete()?;
            }
        }
        Ok(())
    }
}

fn modified(file: &Path) -> Option<SystemTime> {
    fs::metadata(file).and_then(|meta| meta.modified()).ok()
}

/// `None` for the main worktree, else the linked worktree's gitdir name (`.git/worktrees/<name>`),
/// reduced to characters that are always valid in a ref name.
fn worktree_name(repo: &Repository) -> Option<String> {
    if !repo.is_worktree() {
        return None;
    }
    let name = repo
        .path()
        .components()
        .next_back()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .unwrap_or_else(|| "worktree".to_string());
    Some(
        name.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_core::undo::{capture, SnapshotScope};
    use tempfile::TempDir;

    fn repo_with_commit() -> (TempDir, Repository) {
        let dir = TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        {
            let mut config = repo.config().unwrap();
            config.set_str("user.name", "Test User").unwrap();
            config.set_str("user.email", "test@example.com").unwrap();
        }
        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("a.txt")).unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let sig = repo.signature().unwrap();
        repo.commit(Some("HEAD"), &sig, &sig, "initial", &tree, &[])
            .unwrap();
        drop(tree);
        (dir, repo)
    }

    fn entry(repo: &Repository, label: &str) -> UndoEntry {
        let snapshot = capture(repo, SnapshotScope::Full).unwrap();
        UndoEntry {
            id: String::new(),
            label: label.into(),
            before: snapshot.clone(),
            after: snapshot,
        }
    }

    #[test]
    fn saves_and_reloads_both_stacks() {
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        assert!(stacks.undo.is_empty() && stacks.redo.is_empty());
        stacks.undo.push(entry(&repo, "Stage a.txt"));
        stacks.redo.push(entry(&repo, "Commit “x”"));
        store.save(&repo, &stacks).unwrap();
        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.undo, stacks.undo);
        assert_eq!(reloaded.redo, stacks.redo);
        assert!(repo.find_reference("refs/browsitory/undo/main").is_ok());
    }

    /// #1065: the files a snapshot identified instead of storing survive a save and reload, and
    /// a snapshot without any writes no `skipped` key (older builds read the file as before).
    #[test]
    fn saves_and_reloads_the_files_a_snapshot_did_not_store() {
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        let mut with_skipped = entry(&repo, "Switch to main");
        with_skipped.before.skipped.insert(
            "dump.sql".into(),
            git_core::undo::SkippedFile {
                size: 60 << 20,
                mtime: (1_700_000_000, 123_456_789),
                ino: 42,
                mode: 0o100644,
            },
        );
        stacks.undo.push(with_skipped);
        stacks.undo.push(entry(&repo, "Stage a.txt"));
        store.save(&repo, &stacks).unwrap();

        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.undo, stacks.undo);
        let json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(repo.path().join("browsitory/undo.json")).unwrap(),
        )
        .unwrap();
        assert!(json["undo"][0]["before"].get("skipped").is_some());
        assert!(json["undo"][0]["after"].get("skipped").is_none());
        assert!(json["undo"][1]["before"].get("skipped").is_none());
    }

    fn with_a_skipped_file(repo: &Repository) -> UndoEntry {
        let mut entry = entry(repo, "Switch to main");
        entry.before.skipped.insert(
            "dump.sql".into(),
            git_core::undo::SkippedFile {
                size: 60 << 20,
                mtime: (1_700_000_000, 0),
                ino: 7,
                mode: 0o100644,
            },
        );
        entry
    }

    fn undo_json(repo: &Repository) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(repo.path().join("browsitory/undo.json")).unwrap())
            .unwrap()
    }

    /// #1093: builds before the skipped files (#1065) read only version 1 and ignore any other,
    /// so they never act on snapshots whose skipped files they would not know about.
    #[test]
    fn a_file_with_skipped_files_is_not_version_1() {
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(with_a_skipped_file(&repo));
        store.save(&repo, &stacks).unwrap();

        assert_eq!(undo_json(&repo)["version"], 3);
        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.undo, stacks.undo);
    }

    /// #1093: the history an older build (or a build with #1088 alone) wrote stays usable, and
    /// the next save writes it as the current version.
    #[test]
    fn a_version_1_file_still_loads_and_is_saved_as_the_current_version() {
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(with_a_skipped_file(&repo));
        stacks.undo.push(entry(&repo, "Stage a.txt"));
        store.save(&repo, &stacks).unwrap();
        let mut json = undo_json(&repo);
        json["version"] = 1.into();
        std::fs::write(
            repo.path().join("browsitory/undo.json"),
            serde_json::to_vec(&json).unwrap(),
        )
        .unwrap();

        let (mut store, reloaded) = UndoStore::open(&repo);
        assert!(!store.is_blocked());
        assert_eq!(reloaded.undo, stacks.undo);
        store.save(&repo, &reloaded).unwrap();
        assert_eq!(undo_json(&repo)["version"], 3);
    }

    /// The previous format (#1093) still loads, and is saved as the current version.
    #[test]
    fn a_version_2_file_still_loads() {
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(with_a_skipped_file(&repo));
        store.save(&repo, &stacks).unwrap();
        let mut json = undo_json(&repo);
        json["version"] = 2.into();
        std::fs::write(
            repo.path().join("browsitory/undo.json"),
            serde_json::to_vec(&json).unwrap(),
        )
        .unwrap();

        let (mut store, reloaded) = UndoStore::open(&repo);
        assert!(!store.is_blocked());
        assert_eq!(reloaded.undo, stacks.undo);
        store.save(&repo, &reloaded).unwrap();
        assert_eq!(undo_json(&repo)["version"], 3);
    }

    /// #1174: a snapshot's intent-to-add paths (`git add -N`) are saved and reloaded; a snapshot
    /// without any writes no key.
    #[test]
    fn saves_and_reloads_intent_to_add_paths() {
        let (dir, repo) = repo_with_commit();
        std::fs::write(dir.path().join("new.txt"), "new\n").unwrap();
        let output = test_support::git(dir.path(), &["add", "-N", "new.txt"]);
        assert!(output.status.success(), "{output:?}");
        let with = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
        assert_eq!(with.intent_to_add, BTreeSet::from(["new.txt".to_string()]));
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(UndoEntry {
            id: String::new(),
            label: "Stage a.txt".into(),
            before: with.clone(),
            after: with,
        });
        stacks.undo.push(entry(&repo, "Commit"));
        store.save(&repo, &stacks).unwrap();

        let json = undo_json(&repo);
        assert_eq!(json["version"], 3);
        assert_eq!(
            json["undo"][0]["before"]["intentToAdd"],
            serde_json::json!(["new.txt"])
        );
        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.undo, stacks.undo);
        let output = test_support::git(dir.path(), &["reset", "-q", "new.txt"]);
        assert!(output.status.success(), "{output:?}");
        let without = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
        stacks.undo = vec![UndoEntry {
            id: String::new(),
            label: "Stage a.txt".into(),
            before: without.clone(),
            after: without,
        }];
        store.save(&repo, &stacks).unwrap();
        assert!(undo_json(&repo)["undo"][0]["before"]
            .get("intentToAdd")
            .is_none());
    }

    /// #1147: a work-tree entry's snapshots record no index: saved without `indexTree`, reloaded
    /// as such, and its work-tree trees still pinned.
    #[test]
    fn saves_and_reloads_a_work_tree_entry() {
        let (dir, repo) = repo_with_commit();
        std::fs::write(dir.path().join("a.txt"), "edited\n").unwrap();
        let snapshot = git_core::undo::capture_worktree(&repo, None).unwrap();
        assert_eq!(snapshot.index_tree, None);
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(UndoEntry {
            id: String::new(),
            label: "Discard changes to a.txt".into(),
            before: snapshot.clone(),
            after: snapshot,
        });
        store.save(&repo, &stacks).unwrap();

        let json = undo_json(&repo);
        assert!(json["undo"][0]["before"].get("indexTree").is_none());
        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.undo, stacks.undo);
    }

    /// #1151: a snapshot's branch settings are saved and reloaded, in order; none, no key.
    #[test]
    fn saves_and_reloads_branch_settings() {
        let (dir, repo) = repo_with_commit();
        for args in [
            ["config", "branch.topic.remote", "origin"],
            ["config", "branch.topic.merge", "refs/heads/topic"],
        ] {
            let output = test_support::git(dir.path(), &args);
            assert!(output.status.success(), "{output:?}");
        }
        let with = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
        assert_eq!(
            with.branch_config.get("topic"),
            Some(&vec![
                ("remote".to_string(), "origin".to_string()),
                ("merge".to_string(), "refs/heads/topic".to_string()),
            ])
        );
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(UndoEntry {
            id: String::new(),
            label: "Delete branch topic".into(),
            before: with.clone(),
            after: with,
        });
        stacks.undo.push(entry(&repo, "Stage a.txt"));
        store.save(&repo, &stacks).unwrap();

        let json = undo_json(&repo);
        assert_eq!(
            json["undo"][0]["before"]["branchConfig"]["topic"],
            serde_json::json!([["remote", "origin"], ["merge", "refs/heads/topic"]])
        );
        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.undo, stacks.undo);
    }

    #[test]
    fn a_corrupt_file_starts_empty() {
        let (_dir, repo) = repo_with_commit();
        std::fs::create_dir_all(repo.path().join("browsitory")).unwrap();
        std::fs::write(repo.path().join("browsitory/undo.json"), "{not json").unwrap();
        let (_, stacks) = UndoStore::open(&repo);
        assert!(stacks.undo.is_empty());
    }

    #[test]
    fn an_unknown_version_starts_empty() {
        let (_dir, repo) = repo_with_commit();
        std::fs::create_dir_all(repo.path().join("browsitory")).unwrap();
        std::fs::write(
            repo.path().join("browsitory/undo.json"),
            r#"{"version":99,"undo":[],"redo":[]}"#,
        )
        .unwrap();
        let (_, stacks) = UndoStore::open(&repo);
        assert!(stacks.undo.is_empty());
    }

    #[test]
    fn empty_stacks_remove_the_anchor_refs() {
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(entry(&repo, "Stage a.txt"));
        store.save(&repo, &stacks).unwrap();
        stacks.undo.clear();
        store.save(&repo, &stacks).unwrap();
        assert!(repo.find_reference("refs/browsitory/undo/main").is_err());
    }

    #[test]
    fn reload_if_changed_picks_up_another_writer() {
        let (_dir, repo) = repo_with_commit();
        let (mut first, mut first_stacks) = UndoStore::open(&repo);
        let (mut second, mut second_stacks) = UndoStore::open(&repo);
        second_stacks.undo.push(entry(&repo, "Stage a.txt"));
        // Ensure a different mtime on coarse-grained filesystems.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        second.save(&repo, &second_stacks).unwrap();
        first.reload_if_changed(&mut first_stacks);
        assert_eq!(first_stacks.undo.len(), 1);
    }

    #[test]
    fn reload_reads_a_same_mtime_rewrite() {
        let (_dir, repo) = repo_with_commit();
        let (mut writer, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(entry(&repo, "first"));
        writer.save(&repo, &stacks).unwrap();
        let file = repo.path().join("browsitory/undo.json");
        let first_mtime = std::fs::metadata(&file).unwrap().modified().unwrap();

        let (mut reader, mut seen) = UndoStore::open(&repo);
        assert_eq!(seen.undo.len(), 1);
        stacks.undo.push(entry(&repo, "second"));
        writer.save(&repo, &stacks).unwrap();
        // A second write within one mtime tick (1-2 s on HFS+, FAT, SMB).
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(first_mtime)
            .unwrap();

        reader.reload_if_changed(&mut seen);
        assert_eq!(
            seen.undo.len(),
            1,
            "same mtime: reload_if_changed can't tell"
        );
        reader.reload(&mut seen);
        assert_eq!(seen.undo.len(), 2);
    }

    #[test]
    fn anchor_keeps_a_deleted_branch_commit_alive_across_gc() {
        if !test_support::require_tool("git") {
            return;
        }
        let (dir, repo) = repo_with_commit();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let sig = repo.signature().unwrap();
        let orphan = repo
            .commit(
                None,
                &sig,
                &sig,
                "only on feature",
                &head.tree().unwrap(),
                &[&head],
            )
            .unwrap();
        repo.reference("refs/heads/feature", orphan, true, "create")
            .unwrap();
        let tag_target = repo.find_object(orphan, None).unwrap();
        let tag = repo
            .tag("v1", &tag_target, &sig, "annotated", false)
            .unwrap();
        let before = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
        repo.find_reference("refs/heads/feature")
            .unwrap()
            .delete()
            .unwrap();
        repo.find_reference("refs/tags/v1")
            .unwrap()
            .delete()
            .unwrap();
        let after = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(UndoEntry {
            id: String::new(),
            label: "Delete branch feature".into(),
            before,
            after,
        });
        store.save(&repo, &stacks).unwrap();
        let status = test_support::git_command(dir.path())
            .args([
                "-c",
                "gc.reflogExpire=now",
                "-c",
                "gc.reflogExpireUnreachable=now",
            ])
            .args(["reflog", "expire", "--all", "--expire=now"])
            .status()
            .unwrap();
        assert!(status.success());
        let status = test_support::git_command(dir.path())
            .args(["gc", "--prune=now", "--quiet"])
            .status()
            .unwrap();
        assert!(status.success());
        let reopened = Repository::open(dir.path()).unwrap();
        assert!(
            reopened.find_commit(orphan).is_ok(),
            "deleted branch commit was pruned"
        );
        assert!(
            reopened.find_tag(tag).is_ok(),
            "deleted annotated tag object was pruned"
        );
    }

    #[test]
    fn an_unknown_version_file_is_never_overwritten() {
        let (_dir, repo) = repo_with_commit();
        std::fs::create_dir_all(repo.path().join("browsitory")).unwrap();
        let path = repo.path().join("browsitory/undo.json");
        let original = r#"{"version":99,"undo":[],"redo":[]}"#;
        std::fs::write(&path, original).unwrap();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(entry(&repo, "Stage a.txt"));
        assert!(store.save(&repo, &stacks).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert!(repo.find_reference("refs/browsitory/undo/main").is_err());
    }

    #[test]
    fn a_linked_worktree_named_main_does_not_clobber_the_main_anchor() {
        let (dir, repo) = repo_with_commit();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let sig = repo.signature().unwrap();
        // Main worktree pins an annotated tag object (-> a keep ref).
        let tag = repo.tag("v1", head.as_object(), &sig, "t", false).unwrap();
        let main_snapshot = capture(&repo, SnapshotScope::RefsAndIndex).unwrap();
        let (mut main_store, mut main_stacks) = UndoStore::open(&repo);
        main_stacks.undo.push(UndoEntry {
            id: String::new(),
            label: "Main".into(),
            before: main_snapshot.clone(),
            after: main_snapshot,
        });
        main_store.save(&repo, &main_stacks).unwrap();
        assert!(repo
            .find_reference("refs/browsitory/undo-keep/main/0")
            .is_ok());

        let wt_path = dir.path().join("../wt-main-sibling");
        let branch = repo
            .branch("wt-branch", &head, false)
            .unwrap()
            .into_reference();
        let mut options = git2::WorktreeAddOptions::new();
        options.reference(Some(&branch));
        repo.worktree("main", &wt_path, Some(&options)).unwrap();
        let linked = Repository::open(&wt_path).unwrap();
        std::fs::write(wt_path.join("b.txt"), "two\n").unwrap();
        let linked_entry = entry(&linked, "Linked");
        let (mut linked_store, mut linked_stacks) = UndoStore::open(&linked);
        linked_stacks.undo.push(linked_entry);
        linked_store.save(&linked, &linked_stacks).unwrap();

        assert!(repo.find_reference("refs/browsitory/undo/main").is_ok());
        assert!(repo.find_reference("refs/browsitory/undo/wt/main").is_ok());
        let kept = repo
            .find_reference("refs/browsitory/undo-keep/main/0")
            .unwrap();
        assert_eq!(kept.target(), Some(tag));
        let _ = std::fs::remove_dir_all(&wt_path);
    }

    #[test]
    fn gc_keeps_full_snapshot_trees_and_untracked_blobs() {
        if !test_support::require_tool("git") {
            return;
        }
        let (dir, repo) = repo_with_commit();
        std::fs::write(dir.path().join("a.txt"), "staged change\n").unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("a.txt")).unwrap();
        index.write().unwrap();
        std::fs::write(dir.path().join("untracked.txt"), "only in the worktree\n").unwrap();
        let snapshot = capture(&repo, SnapshotScope::Full).unwrap();
        let head_tree = repo.head().unwrap().peel_to_commit().unwrap().tree_id();
        let index_tree = Oid::from_str(snapshot.index_tree.as_ref().unwrap()).unwrap();
        let worktree_tree = Oid::from_str(snapshot.worktree_tree.as_ref().unwrap()).unwrap();
        assert_ne!(index_tree, head_tree);
        let blob = repo
            .find_tree(worktree_tree)
            .unwrap()
            .get_name("untracked.txt")
            .unwrap()
            .id();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(UndoEntry {
            id: String::new(),
            label: "Stage".into(),
            before: snapshot.clone(),
            after: snapshot,
        });
        store.save(&repo, &stacks).unwrap();
        assert!(test_support::git_command(dir.path())
            .args(["reflog", "expire", "--all", "--expire=now"])
            .status()
            .unwrap()
            .success());
        assert!(test_support::git_command(dir.path())
            .args(["gc", "--prune=now", "--quiet"])
            .status()
            .unwrap()
            .success());
        let reopened = Repository::open(dir.path()).unwrap();
        assert!(reopened.find_tree(index_tree).is_ok(), "index tree pruned");
        assert!(
            reopened.find_tree(worktree_tree).is_ok(),
            "worktree tree pruned"
        );
        assert!(reopened.find_blob(blob).is_ok(), "untracked blob pruned");
    }

    /// #1090: the list of a snapshot's unsaved untracked files survives a save and reload, is
    /// absent from `undo.json` when there is none, and is pinned by the anchor across gc.
    #[test]
    fn saves_reloads_and_pins_the_unsaved_untracked_list() {
        if !test_support::require_tool("git") {
            return;
        }
        let (dir, repo) = repo_with_commit();
        let list = repo.blob(b"a list only this snapshot has").unwrap();
        let mut with_list = entry(&repo, "Switch to main");
        with_list.before.unsaved_untracked = Some(list.to_string());
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(with_list);
        store.save(&repo, &stacks).unwrap();

        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.undo, stacks.undo);
        let json = undo_json(&repo);
        assert_eq!(json["version"], 3);
        assert_eq!(
            json["undo"][0]["before"]["unsavedUntracked"],
            list.to_string()
        );
        assert!(json["undo"][0]["after"].get("unsavedUntracked").is_none());

        for args in [
            &["reflog", "expire", "--all", "--expire=now"][..],
            &["gc", "--prune=now", "--quiet"][..],
        ] {
            assert!(test_support::git_command(dir.path())
                .args(args)
                .status()
                .unwrap()
                .success());
        }
        let reopened = Repository::open(dir.path()).unwrap();
        assert!(reopened.find_blob(list).is_ok(), "unsaved list pruned");
    }

    /// #1394: a snapshot's `info/exclude` blob survives a save and reload, is absent from
    /// `undo.json` while there is none, and is pinned by the anchor across gc.
    #[test]
    fn saves_reloads_and_pins_the_info_exclude_blob() {
        if !test_support::require_tool("git") {
            return;
        }
        let (dir, repo) = repo_with_commit();
        let exclude = repo.blob(b"/only-this-snapshot/\n").unwrap();
        let mut with_exclude = entry(&repo, "Ignore locally /only-this-snapshot/");
        with_exclude.before.info_exclude = None;
        with_exclude.after.info_exclude = Some(exclude.to_string());
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(with_exclude);
        store.save(&repo, &stacks).unwrap();

        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.undo, stacks.undo);
        let json = undo_json(&repo);
        assert_eq!(json["undo"][0]["after"]["infoExclude"], exclude.to_string());
        assert!(json["undo"][0]["before"].get("infoExclude").is_none());

        for args in [
            &["reflog", "expire", "--all", "--expire=now"][..],
            &["gc", "--prune=now", "--quiet"][..],
        ] {
            assert!(test_support::git_command(dir.path())
                .args(args)
                .status()
                .unwrap()
                .success());
        }
        let reopened = Repository::open(dir.path()).unwrap();
        assert!(
            reopened.find_blob(exclude).is_ok(),
            "info/exclude blob pruned"
        );
    }

    fn pending(repo: &Repository, label: &str) -> PendingEntry {
        PendingEntry {
            label: label.into(),
            before: capture(repo, SnapshotScope::Full).unwrap(),
            operation: "merge abc def".into(),
        }
    }

    #[test]
    fn saves_and_reloads_the_pending_entry() {
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        assert_eq!(stacks.pending, None);
        stacks.undo.push(entry(&repo, "Stage a.txt"));
        stacks.pending = Some(pending(&repo, "Merge feature"));
        store.save(&repo, &stacks).unwrap();
        let (_, reloaded) = UndoStore::open(&repo);
        assert_eq!(reloaded.pending, stacks.pending);
        assert_eq!(reloaded.undo, stacks.undo);
        let json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(repo.path().join("browsitory/undo.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(json["version"], 3);
        assert_eq!(json["pending"]["label"], "Merge feature");
        assert_eq!(json["pending"]["operation"], "merge abc def");
    }

    #[test]
    fn a_file_without_pending_loads_with_none() {
        let (_dir, repo) = repo_with_commit();
        std::fs::create_dir_all(repo.path().join("browsitory")).unwrap();
        std::fs::write(
            repo.path().join("browsitory/undo.json"),
            r#"{"version":1,"undo":[],"redo":[]}"#,
        )
        .unwrap();
        let (mut store, stacks) = UndoStore::open(&repo);
        assert_eq!(stacks.pending, None);
        // And a save without one writes no `pending` key at all (what older builds wrote).
        store.save(&repo, &stacks).unwrap();
        let json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(repo.path().join("browsitory/undo.json")).unwrap(),
        )
        .unwrap();
        assert!(json.get("pending").is_none(), "{json}");
    }

    #[test]
    fn an_older_reader_ignores_the_pending_field() {
        /// `StoredFile` as builds before the pending entry declared it.
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct OldStoredFile {
            version: u32,
            undo: Vec<StoredEntry>,
            redo: Vec<StoredEntry>,
        }
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.undo.push(entry(&repo, "Stage a.txt"));
        stacks.pending = Some(pending(&repo, "Merge feature"));
        store.save(&repo, &stacks).unwrap();
        let bytes = std::fs::read(repo.path().join("browsitory/undo.json")).unwrap();
        let old: OldStoredFile = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(old.version, 3);
        assert_eq!(old.undo.len(), 1);
    }

    #[test]
    fn pending_alone_keeps_the_anchor() {
        let (_dir, repo) = repo_with_commit();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.pending = Some(pending(&repo, "Merge feature"));
        store.save(&repo, &stacks).unwrap();
        assert!(repo.find_reference("refs/browsitory/undo/main").is_ok());
        stacks.pending = None;
        store.save(&repo, &stacks).unwrap();
        assert!(repo.find_reference("refs/browsitory/undo/main").is_err());
    }

    #[test]
    fn gc_keeps_the_pending_snapshot_objects() {
        if !test_support::require_tool("git") {
            return;
        }
        let (dir, repo) = repo_with_commit();
        std::fs::write(dir.path().join("a.txt"), "staged change\n").unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("a.txt")).unwrap();
        index.write().unwrap();
        std::fs::write(dir.path().join("untracked.txt"), "only in the worktree\n").unwrap();
        let before = pending(&repo, "Merge feature");
        let index_tree = Oid::from_str(before.before.index_tree.as_ref().unwrap()).unwrap();
        let worktree_tree = Oid::from_str(before.before.worktree_tree.as_ref().unwrap()).unwrap();
        let (mut store, mut stacks) = UndoStore::open(&repo);
        stacks.pending = Some(before);
        store.save(&repo, &stacks).unwrap();
        for args in [
            &["reflog", "expire", "--all", "--expire=now"][..],
            &["gc", "--prune=now", "--quiet"][..],
        ] {
            assert!(test_support::git_command(dir.path())
                .args(args)
                .status()
                .unwrap()
                .success());
        }
        let reopened = Repository::open(dir.path()).unwrap();
        assert!(reopened.find_tree(index_tree).is_ok(), "index tree pruned");
        assert!(
            reopened.find_tree(worktree_tree).is_ok(),
            "worktree tree pruned"
        );
    }
}
