//! The bounded worker pool with named lanes (PF-006, R-16).
//!
//! Subsystems hand work to a lane instead of starting a thread per job.
//! Each lane has a fixed number of workers, started on first use, and a
//! bounded queue. A full queue refuses the job at once
//! ([`std::io::ErrorKind::WouldBlock`]); the caller coalesces (marks the
//! work as still due and tries again on a later turn) and never blocks the
//! owner thread. Lanes are separate so that background refreshes cannot
//! delay work the user asked for (invariant I-10): user-requested
//! operations have a lane of their own.
//!
//! Jobs carry their own cancellation; dropping the pool lets workers
//! finish the job in hand and exit, without waiting for them.

use std::io;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};

type Job = Box<dyn FnOnce() + Send + 'static>;

/// A named lane with its bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Version-control discovery and status reads (background refresh).
    VcsStatus,
    /// Version-control reads the user is waiting for: diffs, bases,
    /// history, annotations, conflicts.
    VcsRead,
    /// Version-control operations and index writes the user started.
    VcsWrite,
}

impl Lane {
    pub const ALL: [Lane; 3] = [Lane::VcsStatus, Lane::VcsRead, Lane::VcsWrite];

    /// (workers, queued jobs).
    pub fn limits(self) -> (usize, usize) {
        match self {
            Lane::VcsStatus => (2, 32),
            Lane::VcsRead => (2, 64),
            Lane::VcsWrite => (2, 16),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Lane::VcsStatus => "vcs-status",
            Lane::VcsRead => "vcs-read",
            Lane::VcsWrite => "vcs-write",
        }
    }

    fn index(self) -> usize {
        match self {
            Lane::VcsStatus => 0,
            Lane::VcsRead => 1,
            Lane::VcsWrite => 2,
        }
    }
}

#[derive(Default)]
struct LaneState {
    tx: Option<SyncSender<Job>>,
    workers: usize,
    rx: Option<Arc<Mutex<Receiver<Job>>>>,
}

/// The pool. Owned by the session; workers start when a lane is first
/// used.
#[derive(Default)]
pub struct Pool {
    lanes: [LaneState; 3],
    /// Jobs refused because a lane was full (diagnostics and tests).
    refused: u64,
    started: u64,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool")
            .field(
                "workers",
                &self.lanes.iter().map(|l| l.workers).collect::<Vec<_>>(),
            )
            .field("refused", &self.refused)
            .finish()
    }
}

impl Pool {
    /// Queue `job` on `lane`. Refused with `WouldBlock` when the lane's
    /// queue is full, or with the error from starting a worker.
    pub fn spawn(&mut self, lane: Lane, job: impl FnOnce() + Send + 'static) -> io::Result<()> {
        let (max_workers, queue) = lane.limits();
        let state = &mut self.lanes[lane.index()];
        if state.tx.is_none() {
            let (tx, rx) = sync_channel::<Job>(queue);
            state.tx = Some(tx);
            state.rx = Some(Arc::new(Mutex::new(rx)));
        }
        let tx = state.tx.as_ref().expect("set above");
        match tx.try_send(Box::new(job)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.refused += 1;
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    format!("the {} lane is busy", lane.name()),
                ));
            }
            Err(TrySendError::Disconnected(_)) => {
                return Err(io::Error::other("the pool stopped"));
            }
        }
        // One more worker while under the limit (lazily, on first use).
        if state.workers < max_workers {
            let rx = Arc::clone(state.rx.as_ref().expect("set above"));
            std::thread::Builder::new()
                .name(lane.name().into())
                .spawn(move || worker(&rx))?;
            state.workers += 1;
        }
        self.started += 1;
        Ok(())
    }

    /// Workers started in `lane` so far (never more than its limit).
    pub fn workers(&self, lane: Lane) -> usize {
        self.lanes[lane.index()].workers
    }

    /// (jobs accepted, jobs refused) since the session started.
    pub fn counts(&self) -> (u64, u64) {
        (self.started, self.refused)
    }
}

fn worker(rx: &Mutex<Receiver<Job>>) {
    loop {
        // Hold the lock only to take a job.
        let job = {
            let rx = rx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            rx.recv()
        };
        match job {
            Ok(job) => {
                // A panicking job must not take the worker down with it.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
            // The pool was dropped.
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    #[test]
    fn workers_start_lazily_and_stay_within_the_limit() {
        let mut pool = Pool::default();
        assert_eq!(pool.workers(Lane::VcsStatus), 0);
        let done = Arc::new(AtomicUsize::new(0));
        for _ in 0..20 {
            let done = Arc::clone(&done);
            pool.spawn(Lane::VcsStatus, move || {
                done.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
        }
        assert!(pool.workers(Lane::VcsStatus) <= Lane::VcsStatus.limits().0);
        assert_eq!(pool.workers(Lane::VcsWrite), 0);
        let deadline = Instant::now() + Duration::from_secs(5);
        while done.load(Ordering::SeqCst) < 20 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_full_lane_refuses_at_once_and_user_work_is_not_delayed() {
        let mut pool = Pool::default();
        // Block every status worker and fill the status queue.
        let (release_tx, release_rx) = channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let (workers, queue) = Lane::VcsStatus.limits();
        let mut refused = 0;
        for _ in 0..(workers + queue + 10) {
            let rx = Arc::clone(&release_rx);
            let started = Instant::now();
            let result = pool.spawn(Lane::VcsStatus, move || {
                let _ = rx.lock().unwrap().recv_timeout(Duration::from_secs(10));
            });
            assert!(
                started.elapsed() < Duration::from_millis(100),
                "never blocks"
            );
            if let Err(e) = result {
                assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
                refused += 1;
            }
        }
        assert!(refused >= 10, "{refused}");
        assert_eq!(pool.counts().1, refused);
        // A user operation runs at once on its own lane.
        let (tx, rx) = channel();
        pool.spawn(Lane::VcsWrite, move || tx.send(()).unwrap())
            .unwrap();
        rx.recv_timeout(Duration::from_secs(2))
            .expect("the write lane is not held up by status reads");
        // So does a read the person asked for (a diff, history).
        let (tx, rx) = channel();
        pool.spawn(Lane::VcsRead, move || tx.send(()).unwrap())
            .unwrap();
        rx.recv_timeout(Duration::from_secs(2))
            .expect("the read lane is not held up by status reads");
        for _ in 0..(workers + queue + 10) {
            let _ = release_tx.send(());
        }
    }

    #[test]
    fn a_panicking_job_keeps_the_worker() {
        let mut pool = Pool::default();
        pool.spawn(Lane::VcsRead, || panic!("job failed")).unwrap();
        let (tx, rx) = channel();
        pool.spawn(Lane::VcsRead, move || tx.send(7).unwrap())
            .unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 7);
    }

    #[test]
    fn dropping_the_pool_does_not_wait_and_cancelled_jobs_stop() {
        let mut pool = Pool::default();
        let cancel = ide_contracts::CancelToken::new();
        let (tx, rx) = channel();
        let token = cancel.clone();
        pool.spawn(Lane::VcsRead, move || {
            while !token.is_cancelled() {
                std::thread::sleep(Duration::from_millis(2));
            }
            tx.send("stopped").unwrap();
        })
        .unwrap();
        let started = Instant::now();
        drop(pool);
        assert!(started.elapsed() < Duration::from_millis(100));
        cancel.cancel();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "stopped");
    }
}
