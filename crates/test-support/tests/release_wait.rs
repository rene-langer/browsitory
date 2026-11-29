//! `wait_for_release` (#1244): the loop a test hook waits in ends when the test releases it, and
//! also when the test died without doing so: once its folder is removed, or after a hard limit.
#![cfg(unix)]

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// Starts `sh -c <wait_for_release(release)>`, with `path_prefix` (if any) put first on PATH.
fn start_wait(release: &Path, path_prefix: Option<&Path>) -> Child {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(test_support::wait_for_release(release));
    if let Some(prefix) = path_prefix {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![prefix.to_path_buf()];
        paths.extend(std::env::split_paths(&path));
        command.env("PATH", std::env::join_paths(paths).unwrap());
    }
    command.spawn().expect("start sh")
}

/// Whether `child` exited within `within`; a child still running then is killed.
fn exits_within(child: &mut Child, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

#[test]
fn the_wait_lasts_until_the_release_file_appears() {
    let dir = tempfile::tempdir().unwrap();
    let release = dir.path().join("release");
    let mut wait = start_wait(&release, None);

    assert!(
        !exits_within(&mut wait, Duration::from_millis(300)),
        "the wait ended before the release file existed"
    );

    let mut wait = start_wait(&release, None);
    std::fs::write(&release, "").unwrap();
    assert!(
        exits_within(&mut wait, Duration::from_secs(10)),
        "the wait went on after the release file appeared"
    );
}

#[test]
fn the_wait_ends_once_its_folder_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("repo.git");
    std::fs::create_dir(&folder).unwrap();
    let release = folder.join("release");
    let mut wait = start_wait(&release, None);
    std::thread::sleep(Duration::from_millis(200));

    std::fs::remove_dir_all(&folder).unwrap();

    assert!(
        exits_within(&mut wait, Duration::from_secs(10)),
        "the wait went on after its folder was removed"
    );
}

#[test]
fn the_wait_gives_up_after_a_hard_limit() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let release = dir.path().join("release");
    // A `sleep` that returns at once: the loop's rounds then pass in moments, so its round limit
    // ends it quickly while the folder stays and the release never comes.
    let bin = tempfile::tempdir().unwrap();
    let sleep = bin.path().join("sleep");
    std::fs::write(&sleep, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&sleep, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut wait = start_wait(&release, Some(bin.path()));

    assert!(
        exits_within(&mut wait, Duration::from_secs(30)),
        "the wait has no limit of its own"
    );
}
