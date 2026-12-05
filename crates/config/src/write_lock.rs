//! Exclusion around each read-modify-write of `config.toml` (#1127). Its writers run at the same
//! time: the desktop app's commands on a thread pool, each VS Code sidecar request on its own
//! thread, and the app and every VS Code window as separate processes on one file.
//!
//! In this process a `Mutex`; across processes an OS lock on `config.toml.lock` next to the file
//! (`flock` on Linux/macOS, `LockFileEx` on Windows, through std's `File::try_lock`), like the
//! undo bookkeeping's `state.lock` (`repo-service`'s `worker/state_lock.rs`, which explains the
//! explicit unlock): a process that exits or is killed releases it, and the file is never deleted.
//!
//! A writer that gets the lock moves the lock file's length on by one (1 to `TURNS` bytes, then
//! back to 1), so a waiting process can see writes finish while the lock stays taken (#1212),
//! and again every `BEATS_PER_WAIT`th of the wait while it holds it, so a waiter can tell one
//! slow write (an `fsync` on a busy disk) from a stuck writer (#1308). A waiter never writes
//! without the lock: a holder it gave up on would rename a file built from what it read before
//! and undo the change.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

static IN_PROCESS: Mutex<()> = Mutex::new(());

/// How long a writer waits while the holder of the lock shows no sign of life: no write
/// finished and no beat. A holder that shows none for this long is stuck (a frozen process),
/// and the write fails.
const WAIT: Duration = Duration::from_secs(5);

/// The lock file's lengths that count the turns: more than a waiter can miss between two looks.
const TURNS: u64 = 64;

/// The holder's beats per wait: a waiter sees several before it would give up, even on a busy
/// machine.
const BEATS_PER_WAIT: u32 = 5;

/// Another process has held the lock for the whole wait without a sign of life.
#[derive(Debug)]
pub(crate) struct Stuck;

/// Exclusion until dropped.
pub(crate) struct WriteGuard {
    _across_processes: Held,
    _in_process: MutexGuard<'static, ()>,
}

/// The lock across processes; `None` where there is none to take.
struct Held {
    _holder: Option<Holder>,
}

/// The locked lock file, beating until dropped.
struct Holder {
    file: Arc<File>,
    beating: Option<(Sender<()>, JoinHandle<()>)>,
}

impl Drop for Holder {
    fn drop(&mut self) {
        if let Some((stop, beat)) = self.beating.take() {
            drop(stop);
            let _ = beat.join();
        }
        let _ = self.file.unlock();
    }
}

fn lock_file_path(config_file: &Path) -> PathBuf {
    let mut name = config_file
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_else(|| "config.toml".into());
    name.push(".lock");
    config_file.with_file_name(name)
}

/// Waits for the other writers of `config_file`. Where the lock file can't be created or locked
/// (a read-only folder, a file system without locks), only this process's writers are excluded.
pub(crate) fn lock(config_file: &Path) -> Result<WriteGuard, Stuck> {
    let in_process = IN_PROCESS.lock().unwrap_or_else(PoisonError::into_inner);
    let across_processes =
        lock_across_processes(&lock_file_path(config_file), WAIT).ok_or(Stuck)?;
    Ok(WriteGuard {
        _across_processes: across_processes,
        _in_process: in_process,
    })
}

/// `None` when the holder showed no sign of life for `wait`. Only the time this waiter slept
/// counts: while a busy machine doesn't run it, it can't see the holder's beats either.
fn lock_across_processes(path: &Path, wait: Duration) -> Option<Held> {
    let Some(file) = open(path) else {
        return Some(Held { _holder: None });
    };
    let mut seen_turn = turn(&file);
    let mut waited = Duration::ZERO;
    let mut pause = Duration::from_millis(1);
    loop {
        match file.try_lock() {
            Ok(()) => {
                take_turn(&file);
                let holder = beating(file, wait / BEATS_PER_WAIT);
                return Some(Held {
                    _holder: Some(holder),
                });
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(_)) => return Some(Held { _holder: None }),
        }
        let current_turn = turn(&file);
        if current_turn != seen_turn {
            seen_turn = current_turn;
            waited = Duration::ZERO;
        } else if waited >= wait {
            return None;
        }
        let sleep = pause.min(wait - waited);
        std::thread::sleep(sleep);
        waited += sleep;
        pause = (pause * 2).min(Duration::from_millis(50));
    }
}

fn open(path: &Path) -> Option<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok()?;
    }
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()
}

/// The locked `file`, taking a turn every `beat` until dropped. Without a thread for that it
/// still holds the lock; a waiter may then give up during one slow write and fail.
fn beating(file: File, beat: Duration) -> Holder {
    let file = Arc::new(file);
    let (stop, stopped) = mpsc::channel::<()>();
    let beating = std::thread::Builder::new()
        .name("config-lock-beat".into())
        .spawn({
            let file = Arc::clone(&file);
            move || {
                while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(beat) {
                    take_turn(&file);
                }
            }
        })
        .ok()
        .map(|thread| (stop, thread));
    Holder { file, beating }
}

/// Reads the length on the waiter's own handle: on Windows the locked bytes can't be read.
fn turn(file: &File) -> Option<u64> {
    file.metadata().ok().map(|metadata| metadata.len())
}

fn take_turn(file: &File) {
    if let Some(len) = turn(file) {
        let _ = file.set_len(len % TURNS + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// #1212: on a slow disk (Windows CI: about 200 ms per write) one process's run of writes
    /// keeps the lock longer than the wait, though each write in it finishes. The waiter waits
    /// for its turn instead of writing unlocked and undoing one of them.
    #[test]
    fn a_waiter_outlasts_the_wait_while_other_writers_keep_finishing() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml.lock");
        let wait = Duration::from_secs(2);
        let first = lock_across_processes(&path, wait).expect("the first writer locks");
        let others = {
            let path = path.clone();
            std::thread::spawn(move || {
                // Writes of 100 ms each, back to back, for three times the wait.
                let mut held = Some(first);
                let until = Instant::now() + wait * 3;
                while Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(100));
                    drop(held.take());
                    held = lock_across_processes(&path, Duration::from_secs(60));
                }
            })
        };

        // It may also get in between two of the others' writes, which is just as safe.
        let waiter = lock_across_processes(&path, wait);
        let locked = waiter.is_some();
        drop(waiter);
        others.join().unwrap();

        assert!(
            locked,
            "the waiter gave up while the other writers still finished writes"
        );
    }

    /// #1308: one write can take longer than the wait (an `fsync` on a busy disk). Its writer
    /// is alive, so the waiter keeps waiting instead of writing unlocked, where the slow
    /// writer's rename would then undo its change.
    #[test]
    fn a_waiter_outlasts_one_write_that_takes_longer_than_the_wait() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml.lock");
        let wait = Duration::from_secs(2);
        let slow = lock_across_processes(&path, wait).expect("the slow writer locks");
        let writer = std::thread::spawn(move || {
            std::thread::sleep(wait * 3);
            drop(slow);
        });

        let waiter = lock_across_processes(&path, wait);
        let locked = waiter.is_some();
        drop(waiter);
        writer.join().unwrap();

        assert!(locked, "the waiter gave up while the slow write went on");
    }

    /// A holder that shows no sign of life for the whole wait (here the lock taken by hand, as
    /// a frozen process holds it) is waited for only so long.
    #[test]
    fn a_holder_that_finishes_nothing_is_waited_for_only_so_long() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml.lock");
        let wait = Duration::from_millis(500);
        let stuck = File::create(&path).unwrap();
        stuck.try_lock().expect("the stuck writer locks");

        let started = Instant::now();
        let waiter = lock_across_processes(&path, wait);
        let waited = started.elapsed();
        drop(stuck);

        assert!(waiter.is_none(), "the waiter got a lock that is still held");
        assert!(
            waited >= wait,
            "gave up after {waited:?}, before the wait of {wait:?}"
        );
    }
}
