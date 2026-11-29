//! Per-repository request lanes (#221): the sidecar's counterpart of the desktop app's
//! per-repository gates (#181, #734).
//!
//! A repository's worker runs one command at a time, so a request sent while it is busy (a long
//! hook, a pull) only waits. With a thread per request, every waiting request held an OS thread
//! until the worker got to it. A lane holds the waiting requests as queued jobs instead, run one
//! after the other on one thread that exists only while the lane has work. The reading thread
//! queues each request in the order it was read, so a repository's changes also reach its worker
//! in the order the extension sent them.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

/// One request's work: dispatch it and write its answer.
pub type Job = Box<dyn FnOnce() + Send + 'static>;

/// Queues of jobs, one per key. A key is in the map exactly while a thread runs its jobs: the
/// jobs waiting behind the running one are its queue.
pub struct Lanes<K> {
    queues: Mutex<HashMap<K, VecDeque<Job>>>,
}

impl<K> Default for Lanes<K> {
    fn default() -> Self {
        Self {
            queues: Mutex::new(HashMap::new()),
        }
    }
}

impl<K: Clone + Eq + Hash + Send + 'static> Lanes<K> {
    /// Runs `job` once the jobs queued on `key` before it have run. Returns the thread it
    /// started when `key` had none running.
    pub fn run(self: &Arc<Self>, key: K, job: Job) -> Option<JoinHandle<()>> {
        let mut queues = self.queues();
        if let Some(waiting) = queues.get_mut(&key) {
            waiting.push_back(job);
            return None;
        }
        queues.insert(key.clone(), VecDeque::new());
        drop(queues);
        let lanes = Arc::clone(self);
        Some(std::thread::spawn(move || lanes.drain(&key, job)))
    }

    /// Runs `job`, then the jobs queued on `key` meanwhile, and leaves the map once none is left
    /// (under the lock, so a job queued at that moment starts a new thread instead).
    fn drain(&self, key: &K, mut job: Job) {
        loop {
            // A panicking handler has already lost its answer; the requests behind it still run.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(job));
            let mut queues = self.queues();
            match queues.get_mut(key).and_then(VecDeque::pop_front) {
                Some(next) => job = next,
                None => {
                    queues.remove(key);
                    return;
                }
            }
        }
    }

    fn queues(&self) -> MutexGuard<'_, HashMap<K, VecDeque<Job>>> {
        // The lock is never held while a job runs, so a poisoned one holds consistent maps.
        self.queues
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(10);

    /// A job that waits until the returned sender sends (or is dropped).
    fn blocking_job(started: mpsc::Sender<()>) -> (Job, mpsc::Sender<()>) {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let job: Job = Box::new(move || {
            let _ = started.send(());
            let _ = release_rx.recv();
        });
        (job, release_tx)
    }

    #[test]
    fn jobs_on_one_lane_run_one_at_a_time_in_order_on_one_thread() {
        let lanes: Arc<Lanes<&str>> = Arc::default();
        let (started_tx, started_rx) = mpsc::channel();
        let (first, release) = blocking_job(started_tx);
        let runner = lanes
            .run("repo", first)
            .expect("an idle lane starts a thread");
        started_rx.recv_timeout(WAIT).unwrap();

        let order = Arc::new(Mutex::new(Vec::new()));
        let active = Arc::new(AtomicUsize::new(0));
        let most_active = Arc::new(AtomicUsize::new(0));
        for i in 0..50 {
            let (order, active, most_active) = (
                Arc::clone(&order),
                Arc::clone(&active),
                Arc::clone(&most_active),
            );
            let queued = lanes.run(
                "repo",
                Box::new(move || {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    most_active.fetch_max(now, Ordering::SeqCst);
                    order.lock().unwrap().push(i);
                    active.fetch_sub(1, Ordering::SeqCst);
                }),
            );
            assert!(queued.is_none(), "job {i} started a thread of its own");
        }
        assert!(order.lock().unwrap().is_empty());

        release.send(()).unwrap();
        runner.join().unwrap();
        assert_eq!(*order.lock().unwrap(), (0..50).collect::<Vec<_>>());
        assert_eq!(most_active.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn another_lane_runs_while_one_waits() {
        let lanes: Arc<Lanes<&str>> = Arc::default();
        let (started_tx, started_rx) = mpsc::channel();
        let (busy, release) = blocking_job(started_tx);
        let busy_runner = lanes.run("busy", busy).unwrap();
        started_rx.recv_timeout(WAIT).unwrap();

        let (done_tx, done_rx) = mpsc::channel();
        let other = lanes.run(
            "other",
            Box::new(move || {
                let _ = done_tx.send(());
            }),
        );
        assert!(other.is_some());
        assert_eq!(done_rx.recv_timeout(WAIT), Ok(()));

        release.send(()).unwrap();
        busy_runner.join().unwrap();
    }

    #[test]
    fn a_lane_that_ran_dry_starts_a_new_thread() {
        let lanes: Arc<Lanes<&str>> = Arc::default();
        lanes.run("repo", Box::new(|| {})).unwrap().join().unwrap();
        assert!(lanes.queues.lock().unwrap().is_empty());
        let (done_tx, done_rx) = mpsc::channel();
        let again = lanes.run(
            "repo",
            Box::new(move || {
                let _ = done_tx.send(());
            }),
        );
        assert!(again.is_some());
        assert_eq!(done_rx.recv_timeout(WAIT), Ok(()));
    }

    #[test]
    fn a_job_that_panics_leaves_its_lane_running() {
        let lanes: Arc<Lanes<&str>> = Arc::default();
        let (started_tx, started_rx) = mpsc::channel();
        let (first, release) = blocking_job(started_tx);
        let runner = lanes.run("repo", first).unwrap();
        started_rx.recv_timeout(WAIT).unwrap();
        assert!(lanes
            .run("repo", Box::new(|| panic!("a handler bug")))
            .is_none());
        let (done_tx, done_rx) = mpsc::channel();
        assert!(lanes
            .run(
                "repo",
                Box::new(move || {
                    let _ = done_tx.send(());
                }),
            )
            .is_none());

        release.send(()).unwrap();
        assert_eq!(done_rx.recv_timeout(WAIT), Ok(()));
        runner.join().unwrap();
        assert!(lanes.queues.lock().unwrap().is_empty());
    }
}
