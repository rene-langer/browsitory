// Hide the developer's / CI runner's global and system git config from every test (#111).
test_support::hermetic_git!();

use std::collections::BTreeMap;
use std::path::Path;

use git2::{Oid, Repository};
use tempfile::TempDir;

#[allow(dead_code)]
pub fn init_repo() -> (TempDir, Repository) {
    let dir = TempDir::new().expect("create temp dir");
    let repo = Repository::init(dir.path()).expect("init repo");
    {
        let mut config = repo.config().expect("repo config");
        config.set_str("user.name", "Test User").unwrap();
        config.set_bool("core.autocrlf", false).unwrap();
        config.set_str("core.eol", "lf").unwrap();
        config.set_bool("core.safecrlf", false).unwrap();
        config.set_str("user.email", "test@example.com").unwrap();
        config.set_bool("commit.gpgSign", false).unwrap();
        // A `git commit` in a test otherwise leaves a detached `git maintenance run --auto`
        // holding `objects/maintenance.lock` after it returns; `twin` copying the git dir then
        // lists the lock and fails when it is gone a moment later.
        config.set_bool("maintenance.auto", false).unwrap();
        // Pin the hooks dir (to git's default) so a developer's global `core.hooksPath` never
        // runs real hooks in the test suite.
        let hooks = repo.path().join("hooks");
        config
            .set_str("core.hooksPath", hooks.to_str().expect("utf-8 temp path"))
            .unwrap();
    }
    (dir, repo)
}

/// The user's own git config as `repo` sees it: a global-level file in the repository's git dir,
/// put in place of the global level of the config libgit2 keeps for this `Repository`, so every
/// later `repo.config()` reads it. Signing programs and the allowed signers file count only from
/// such a level (#1121). The hermetic global file is shared by every test of the binary, so it is
/// replaced here, never written.
#[allow(dead_code)]
pub fn user_config(repo: &Repository) -> git2::Config {
    let mut config = repo.config().expect("repo config");
    let path = repo.path().join("user.gitconfig");
    if !path.exists() {
        std::fs::write(&path, "").expect("write user config");
    }
    config
        .add_file(&path, git2::ConfigLevel::Global, true)
        .expect("add user config");
    // libgit2 writes to the newest file added after it opened the repository's config; adding
    // the local one again keeps `repo.config().set_*` writing there.
    config
        .add_file(&repo.path().join("config"), git2::ConfigLevel::Local, true)
        .expect("re-add local config");
    config
        .open_level(git2::ConfigLevel::Global)
        .expect("open user config")
}

/// Writes an executable `#!/bin/sh` hook `name` into `dir` (created if missing).
#[cfg(unix)]
#[allow(dead_code)]
pub fn install_hook(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).expect("create hooks dir");
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write hook");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod hook");
    path
}

/// Stages everything in the worktree and commits it on `HEAD`, creating the first commit
/// when there is none yet.
#[allow(dead_code)]
pub fn commit_all(repo: &Repository, message: &str) {
    let mut index = repo.index().expect("open index");
    index
        .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
        .expect("stage all");
    index.write().expect("write index");
    let tree_id = index.write_tree().expect("write tree");
    let tree = repo.find_tree(tree_id).expect("find tree");
    let signature = repo.signature().expect("signature");

    let parent = repo.head().ok().and_then(|head| head.peel_to_commit().ok());
    let parents: Vec<&git2::Commit> = parent.iter().collect();

    repo.commit(
        Some("HEAD"),
        &signature,
        &signature,
        message,
        &tree,
        &parents,
    )
    .expect("commit");
}

/// Runs `git <args>` in `dir` (hermetic, see `test_support::git`) and fails the test with the
/// command's output when git exits unsuccessfully.
#[allow(dead_code)]
pub fn git_ok(dir: &Path, args: &[&str]) {
    let output = test_support::git(dir, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// `git commit --allow-empty` (#1349), for a test whose commit changes no file.
#[allow(dead_code)]
pub fn allow_empty() -> git_core::commit::CommitOptions {
    git_core::commit::CommitOptions {
        allow_empty: true,
        all: false,
    }
}

/// The commit `HEAD` points at. Callers comparing with commit ids as text use `.to_string()`.
#[allow(dead_code)]
pub fn head_id(repo: &Repository) -> Oid {
    repo.head().unwrap().peel_to_commit().unwrap().id()
}

/// The paths in the work tree's index file (`dir/.git/index`), sorted.
#[allow(dead_code)]
pub fn index_paths(dir: &Path) -> Vec<String> {
    let index = git2::Index::open(&dir.join(".git/index")).unwrap();
    let mut paths: Vec<String> = index
        .iter()
        .map(|entry| String::from_utf8_lossy(&entry.path).into_owned())
        .collect();
    paths.sort();
    paths
}

#[allow(dead_code)]
pub fn write_file(dir: &Path, relative_path: &str, contents: &str) {
    let full_path = dir.join(relative_path);
    if let Some(parent) = full_path.parent() {
        std::fs::create_dir_all(parent).expect("create parent dirs");
    }
    std::fs::write(full_path, contents).expect("write file");
}

#[allow(dead_code)]
pub struct SshKey {
    pub private: std::path::PathBuf,
    pub public: std::path::PathBuf,
    /// The public key file's single line, e.g. "ssh-ed25519 AAAA… test@example.com".
    pub public_line: String,
}

/// Generates a passphrase-less ed25519 key pair in `dir` plus an allowed-signers file
/// (`dir/allowed_signers`) that trusts it for principal `test@example.com`.
#[allow(dead_code)]
pub fn ssh_key_fixture(dir: &Path) -> SshKey {
    let private = dir.join("id_test");
    let status = std::process::Command::new("ssh-keygen")
        .args([
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "test@example.com",
            "-f",
        ])
        .arg(&private)
        .status()
        .expect("run ssh-keygen");
    assert!(status.success(), "ssh-keygen failed");
    let public = dir.join("id_test.pub");
    let public_line = std::fs::read_to_string(&public).unwrap().trim().to_string();
    std::fs::write(
        dir.join("allowed_signers"),
        format!("test@example.com {public_line}\n"),
    )
    .unwrap();
    SshKey {
        private,
        public,
        public_line,
    }
}

/// `commit.gpgSign=true`, `gpg.format=ssh`, `user.signingKey=<private key path>`.
#[allow(dead_code)]
pub fn enable_ssh_signing(repo: &Repository, key: &SshKey) {
    let mut config = repo.config().unwrap();
    config.set_bool("commit.gpgSign", true).unwrap();
    config.set_str("gpg.format", "ssh").unwrap();
    config
        .set_str("user.signingKey", key.private.to_str().unwrap())
        .unwrap();
}

/// Commits exactly `files` (path, contents, mode) as the whole tree, with `parents`, without
/// touching HEAD or the worktree.
#[allow(dead_code)]
pub fn commit_tree(
    repo: &Repository,
    files: &[(&str, &str, u32)],
    parents: &[Oid],
    message: &str,
) -> Oid {
    let mut index = git2::Index::new().unwrap();
    for (path, contents, mode) in files {
        let id = repo.blob(contents.as_bytes()).unwrap();
        index
            .add(&git2::IndexEntry {
                ctime: git2::IndexTime::new(0, 0),
                mtime: git2::IndexTime::new(0, 0),
                dev: 0,
                ino: 0,
                mode: *mode,
                uid: 0,
                gid: 0,
                file_size: contents.len() as u32,
                id,
                flags: 0,
                flags_extended: 0,
                path: path.as_bytes().to_vec(),
            })
            .unwrap();
    }
    let tree = repo.find_tree(index.write_tree_to(repo).unwrap()).unwrap();
    let sig = repo.signature().unwrap();
    let parents: Vec<git2::Commit> = parents
        .iter()
        .map(|id| repo.find_commit(*id).unwrap())
        .collect();
    let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
    repo.commit(None, &sig, &sig, message, &tree, &parent_refs)
        .unwrap()
}

/// Commits an empty tree with `parents`, authored and committed at `seconds` after the epoch,
/// without touching HEAD. For tests whose result depends on commit time order.
#[allow(dead_code)]
pub fn commit_at(repo: &Repository, parents: &[Oid], message: &str, seconds: i64) -> Oid {
    let tree_id = git2::Index::new().unwrap().write_tree_to(repo).unwrap();
    let tree = repo.find_tree(tree_id).unwrap();
    let time = git2::Time::new(seconds, 0);
    let sig = git2::Signature::new("Test User", "test@example.com", &time).unwrap();
    let parents: Vec<git2::Commit> = parents
        .iter()
        .map(|id| repo.find_commit(*id).unwrap())
        .collect();
    let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
    repo.commit(None, &sig, &sig, message, &tree, &parent_refs)
        .unwrap()
}

/// A copy of the repository (work tree and git dir) at `from`, for git to run the same operation
/// on as the app, to compare the outcomes.
#[allow(dead_code)]
pub fn twin(from: &Path) -> (TempDir, Repository) {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let dir = TempDir::new().unwrap();
    copy(from, dir.path());
    let repo = Repository::open(dir.path()).unwrap();
    (dir, repo)
}

/// A directory outside any repository holding `target.txt` and `f`, both "OUTSIDE\n".
#[allow(dead_code)]
pub fn outside_dir() -> TempDir {
    let dir = TempDir::new().expect("outside dir");
    std::fs::write(dir.path().join("target.txt"), "OUTSIDE\n").unwrap();
    std::fs::write(dir.path().join("f"), "OUTSIDE\n").unwrap();
    dir
}

/// Fails when `outside_dir`'s files were modified or deleted.
#[allow(dead_code)]
pub fn assert_outside_untouched(outside: &Path) {
    assert_eq!(
        std::fs::read_to_string(outside.join("target.txt")).unwrap(),
        "OUTSIDE\n",
        "outside target.txt was written through a link"
    );
    assert_eq!(
        std::fs::read_to_string(outside.join("f")).unwrap(),
        "OUTSIDE\n",
        "outside f was written through a link"
    );
}

/// Replaces the worktree entry `rel` (file or directory) with a symlink to `target`.
#[cfg(unix)]
#[allow(dead_code)]
pub fn replace_with_link(workdir: &Path, rel: &str, target: &Path) {
    let p = workdir.join(rel);
    match std::fs::symlink_metadata(&p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(&p).unwrap(),
        Ok(_) => std::fs::remove_file(&p).unwrap(),
        Err(_) => {}
    }
    std::os::unix::fs::symlink(target, &p).unwrap();
}

#[allow(dead_code)]
pub fn is_link(workdir: &Path, rel: &str) -> bool {
    std::fs::symlink_metadata(workdir.join(rel)).is_ok_and(|m| m.file_type().is_symlink())
}

/// HEAD, the refs, the index (path, blob, mode, extended flags), the status, and every file and
/// folder of the work tree with its content.
#[allow(dead_code)]
#[derive(Debug, PartialEq)]
pub struct State {
    pub head: String,
    pub refs: BTreeMap<String, Option<Oid>>,
    pub index: Vec<(String, Oid, u32, u16)>,
    pub status: Vec<(String, git2::Status)>,
    pub files: BTreeMap<String, Option<Vec<u8>>>,
}

#[allow(dead_code)]
pub fn state(repo: &Repository) -> State {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|name| name == ".git") {
                continue;
            }
            let rel = path.strip_prefix(root).unwrap().to_string_lossy();
            let rel = rel.replace('\\', "/");
            if path.is_dir() {
                out.insert(rel, None);
                walk(root, &path, out);
            } else {
                out.insert(rel, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    // A handle of its own: what is on disk, not what `repo` holds in memory.
    let repo = Repository::open(repo.workdir().unwrap()).unwrap();
    let mut files = BTreeMap::new();
    let workdir = repo.workdir().unwrap();
    walk(workdir, workdir, &mut files);
    let mut options = git2::StatusOptions::new();
    options.include_untracked(true).recurse_untracked_dirs(true);
    let status = repo
        .statuses(Some(&mut options))
        .unwrap()
        .iter()
        .map(|entry| (entry.path().unwrap().to_string(), entry.status()))
        .collect();
    let head = repo.find_reference("HEAD").unwrap();
    State {
        head: match head.symbolic_target().unwrap() {
            Some(branch) => branch.to_string(),
            None => head.target().unwrap().to_string(),
        },
        refs: repo
            .references()
            .unwrap()
            .map(|reference| {
                let reference = reference.unwrap();
                (reference.name().unwrap().to_string(), reference.target())
            })
            .collect(),
        index: repo
            .index()
            .unwrap()
            .iter()
            .map(|entry| {
                let path = String::from_utf8(entry.path).unwrap();
                (path, entry.id, entry.mode, entry.flags_extended)
            })
            .collect(),
        status,
        files,
    }
}

#[allow(dead_code)]
pub fn read(workdir: &Path, rel: &str) -> String {
    std::fs::read_to_string(workdir.join(rel)).unwrap()
}

/// Installs, for each of `names`, a hook that appends `<name> <args>` to `<git dir>/hook-log`
/// (outside the work tree, so the log never shows as a change).
#[cfg(unix)]
#[allow(dead_code)]
pub fn log_hooks(repo: &Repository, names: &[&str]) {
    let hooks = repo.path().join("hooks");
    let log = repo.path().join("hook-log");
    for name in names {
        install_hook(
            &hooks,
            name,
            &format!("echo \"{name} $*\" >> '{}'", log.display()),
        );
    }
}

/// The hook log of `log_hooks`, with the commit message file's path replaced by `<msg>` (and
/// `MERGE_MSG`'s by `<MERGE_MSG>`); empty when no hook ran.
#[cfg(unix)]
#[allow(dead_code)]
pub fn read_log(repo: &Repository) -> String {
    let message_file = repo.path().join("COMMIT_EDITMSG");
    let merge_message = repo.path().join("MERGE_MSG");
    std::fs::read_to_string(repo.path().join("hook-log"))
        .unwrap_or_default()
        .replace(&message_file.display().to_string(), "<msg>")
        .replace(&merge_message.display().to_string(), "<MERGE_MSG>")
}

/// Makes `.git` read-only so `cleanup_state` can't delete `MERGE_HEAD` and friends, and puts the
/// mode back on drop. `new` is `None` as root, who ignores the mode.
#[cfg(unix)]
#[allow(dead_code)]
pub struct ReadOnlyGitDir(std::path::PathBuf);

#[cfg(unix)]
#[allow(dead_code)]
impl ReadOnlyGitDir {
    pub fn new(repo: &Repository) -> Option<Self> {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("running as root; skipping");
            return None;
        }
        let path = repo.path().to_path_buf();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o555)).unwrap();
        Some(Self(path))
    }

    /// Only puts the mode back on drop: for a test whose hook makes `.git` read-only itself.
    pub fn restore_later(repo: &Repository) -> Option<Self> {
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("running as root; skipping");
            return None;
        }
        Some(Self(repo.path().to_path_buf()))
    }
}

#[cfg(unix)]
impl Drop for ReadOnlyGitDir {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

/// Windows: opens `path` as an editor that keeps the file open, sharing read and write but not
/// delete, so libgit2 can't replace it (#268, #303). Closed when dropped.
#[cfg(windows)]
#[allow(dead_code)]
pub fn hold_open_without_share_delete(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(path)
        .unwrap()
}

/// Hunk options with `context_lines` and the default algorithm, as most staging tests use.
#[allow(dead_code)]
pub fn hunk_ctx(context_lines: u32) -> git_core::diff::HunkOptions {
    git_core::diff::HunkOptions {
        context_lines,
        algorithm: git_core::diff::DiffAlgorithm::Default,
    }
}
