//! Writers that change `config.toml` at the same time (#1127): the desktop app's commands run on
//! a thread pool, each VS Code sidecar request has its own thread, and the app and every VS Code
//! window share the file. No writer may undo another's change.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use config::{
    add_recent_repo_at, get_last_seen_version_at, list_recent_repos_at, list_repo_aliases_at,
    set_last_seen_version_at, set_repo_alias_at,
};

/// A tab restore: five tabs open at once, each moving its repository to the front of the recent
/// list, while the app saves the version it last showed the release notes of.
#[test]
fn threads_writing_at_once_lose_no_change() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut lost = Vec::new();
    for round in 0..50 {
        let file = dir.path().join(format!("config-{round}.toml"));
        set_last_seen_version_at(&file, "0.17.0").unwrap();
        let barrier = Arc::new(Barrier::new(6));
        let mut threads = Vec::new();
        for repo in 0..5 {
            let (file, barrier) = (file.clone(), Arc::clone(&barrier));
            threads.push(std::thread::spawn(move || {
                barrier.wait();
                add_recent_repo_at(&file, &PathBuf::from(format!("/repos/{repo}"))).unwrap();
            }));
        }
        let (version_file, version_barrier) = (file.clone(), Arc::clone(&barrier));
        threads.push(std::thread::spawn(move || {
            version_barrier.wait();
            set_last_seen_version_at(&version_file, "0.18.0").unwrap();
        }));
        for thread in threads {
            thread.join().unwrap();
        }
        let version = get_last_seen_version_at(&file).unwrap();
        let recent = list_recent_repos_at(&file).unwrap().len();
        if version.as_deref() != Some("0.18.0") || recent != 5 {
            lost.push(format!(
                "round {round}: version {version:?}, {recent} recent"
            ));
        }
    }
    assert!(lost.is_empty(), "lost updates:\n{}", lost.join("\n"));
}

/// The variable that makes this test binary a writer child of
/// `processes_writing_at_once_lose_no_change`: `<config file>|<writer number>`.
const CHILD_ENV: &str = "BROWSITORY_CONFIG_TEST_WRITER";
const PROCESSES: usize = 4;
const WRITES_PER_PROCESS: usize = 25;

fn alias_path(writer: usize, write: usize) -> PathBuf {
    PathBuf::from(format!("/repos/{writer}/{write}"))
}

/// Run by the parent test in a child process; does nothing in a normal test run.
#[test]
fn writer_child() {
    let Ok(spec) = std::env::var(CHILD_ENV) else {
        return;
    };
    let (file, writer) = spec.rsplit_once('|').unwrap();
    let writer: usize = writer.parse().unwrap();
    for write in 0..WRITES_PER_PROCESS {
        set_repo_alias_at(Path::new(file), &alias_path(writer, write), Some("tab")).unwrap();
    }
}

/// The desktop app and VS Code windows: separate processes, one file.
#[test]
fn processes_writing_at_once_lose_no_change() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    let exe = std::env::current_exe().unwrap();
    let children: Vec<_> = (0..PROCESSES)
        .map(|writer| {
            std::process::Command::new(&exe)
                .args(["--exact", "writer_child", "--test-threads", "1"])
                .env(CHILD_ENV, format!("{}|{writer}", file.display()))
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for (writer, child) in children.into_iter().enumerate() {
        let output = child.wait_with_output().unwrap();
        // Its panic message (libtest prints it on stdout) tells a lock timeout or a sharing
        // violation from a lost write (#1212).
        assert!(
            output.status.success(),
            "writer process {writer} failed ({}):\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let mut stored: Vec<PathBuf> = list_repo_aliases_at(&file)
        .unwrap()
        .into_iter()
        .map(|alias| alias.repo_path)
        .collect();
    stored.sort();
    let mut expected: Vec<PathBuf> = (0..PROCESSES)
        .flat_map(|writer| (0..WRITES_PER_PROCESS).map(move |write| alias_path(writer, write)))
        .collect();
    expected.sort();
    assert_eq!(
        stored.len(),
        expected.len(),
        "{} of {} tab names lost",
        expected.len() - stored.len(),
        expected.len()
    );
    assert_eq!(stored, expected);
}

/// #1308: another process holds the lock without a sign of life for longer than the wait
/// (frozen, or, as here, the lock taken by hand), and then writes what it read before plus its
/// own change. A save that stops waiting must not have written unlocked meanwhile: the other
/// write would undo it while both report success. It fails instead, and nothing is lost.
#[test]
fn a_save_that_stops_waiting_for_a_stuck_writer_loses_nothing() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    set_repo_alias_at(&file, Path::new("/repos/first"), Some("first")).unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.path().join("config.toml.lock"))
        .unwrap();
    lock.try_lock().expect("the stuck writer locks");
    let read = std::fs::read_to_string(&file).unwrap();
    let (done, saved) = std::sync::mpsc::channel::<()>();
    let stuck = {
        let file = file.clone();
        std::thread::spawn(move || {
            // Writes once the save has given up, whenever that is.
            let _ = saved.recv_timeout(std::time::Duration::from_secs(120));
            let mut table: toml::Table = toml::from_str(&read).unwrap();
            let mut alias = toml::Table::new();
            alias.insert("repo_path".into(), "/repos/stuck".into());
            alias.insert("alias".into(), "stuck".into());
            table["repo_aliases"]
                .as_array_mut()
                .unwrap()
                .push(alias.into());
            std::fs::write(&file, toml::to_string(&table).unwrap()).unwrap();
            lock.unlock().unwrap();
        })
    };

    let result = set_repo_alias_at(&file, Path::new("/repos/waiting"), Some("waiting"));
    done.send(()).unwrap();
    stuck.join().unwrap();

    let stored: Vec<String> = list_repo_aliases_at(&file)
        .unwrap()
        .into_iter()
        .map(|alias| alias.alias)
        .collect();
    assert!(
        result.is_err() || stored.contains(&"waiting".to_string()),
        "the save reported success, but its change is gone: {stored:?}"
    );
    assert!(
        result.is_err(),
        "the save went ahead without the lock: {stored:?}"
    );
    assert_eq!(stored, ["first", "stuck"]);
}

/// A `config.toml` that is a link into a dotfiles folder stays a link, and the change lands in
/// the file it points to.
#[cfg(unix)]
#[test]
fn a_symlinked_config_file_stays_a_link() {
    let dir = tempfile::TempDir::new().unwrap();
    let dotfiles = dir.path().join("dotfiles");
    std::fs::create_dir(&dotfiles).unwrap();
    let target = dotfiles.join("browsitory.toml");
    std::fs::write(&target, "last_seen_version = \"0.17.0\"\n").unwrap();
    let link = dir.path().join("config.toml");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    set_last_seen_version_at(&link, "0.18.0").unwrap();

    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        get_last_seen_version_at(&target).unwrap().as_deref(),
        Some("0.18.0")
    );
}

/// #1219: getters read without the write lock, so another window can have `config.toml` open
/// while a save replaces it. Windows refused to replace an open file ("Access is denied"), and
/// that save failed. A read that opened the file while a save replaced it failed the same way
/// (#1268).
#[test]
fn saves_go_through_while_other_threads_read_the_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    set_last_seen_version_at(&file, "0.0.0").unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let readers: Vec<_> = (0..3)
        .map(|_| {
            let (file, stop) = (file.clone(), Arc::clone(&stop));
            std::thread::spawn(move || {
                let mut failures = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    if let Err(error) = get_last_seen_version_at(&file) {
                        failures.push(error.to_string());
                    }
                }
                failures
            })
        })
        .collect();

    let mut failed_saves = Vec::new();
    for save in 1..=100 {
        if let Err(error) = set_last_seen_version_at(&file, &format!("0.{save}.0")) {
            failed_saves.push(format!("save {save}: {error}"));
        }
    }
    stop.store(true, Ordering::Relaxed);
    let failed_reads: Vec<String> = readers
        .into_iter()
        .flat_map(|reader| reader.join().unwrap())
        .collect();

    assert!(
        failed_saves.is_empty(),
        "{} of 100 saves failed:\n{}",
        failed_saves.len(),
        failed_saves.join("\n")
    );
    assert!(
        failed_reads.is_empty(),
        "{} reads failed, first: {}",
        failed_reads.len(),
        failed_reads[0]
    );
    assert_eq!(
        get_last_seen_version_at(&file).unwrap().as_deref(),
        Some("0.100.0")
    );
}

/// The saved file is an ordinary file: the temp file's FILE_ATTRIBUTE_TEMPORARY (0x100), which
/// lets Windows keep a file in the cache only, doesn't come along.
#[cfg(windows)]
#[test]
fn a_saved_file_is_not_marked_temporary() {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");

    set_last_seen_version_at(&file, "0.18.0").unwrap();
    set_last_seen_version_at(&file, "0.19.0").unwrap();

    let attributes = std::fs::metadata(&file).unwrap().file_attributes();
    assert_eq!(
        attributes & FILE_ATTRIBUTE_TEMPORARY,
        0,
        "attributes {attributes:#x}"
    );
}

/// Runs `run` while another program (a virus scanner, a backup tool) has `file` open without
/// sharing it, for 300 ms (#1268).
#[cfg(windows)]
fn while_another_program_holds<T>(file: &Path, run: impl FnOnce() -> T) -> T {
    use std::os::windows::fs::OpenOptionsExt;
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file)
        .unwrap();
    let holder = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(held);
    });
    let result = run();
    holder.join().unwrap();
    result
}

/// A read waits for the file instead of failing with a sharing violation (#1268).
#[cfg(windows)]
#[test]
fn a_read_waits_while_another_program_holds_the_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    set_last_seen_version_at(&file, "0.18.0").unwrap();

    let read = while_another_program_holds(&file, || get_last_seen_version_at(&file));

    assert_eq!(read.unwrap().as_deref(), Some("0.18.0"));
}

/// A save reads the file first: it waits too (#1268).
#[cfg(windows)]
#[test]
fn a_save_waits_while_another_program_holds_the_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("config.toml");
    set_last_seen_version_at(&file, "0.18.0").unwrap();

    let saved = while_another_program_holds(&file, || set_last_seen_version_at(&file, "0.19.0"));

    saved.unwrap();
    assert_eq!(
        get_last_seen_version_at(&file).unwrap().as_deref(),
        Some("0.19.0")
    );
}
