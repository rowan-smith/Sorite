//! The threads service calls run on: started when needed, at most
//! [`MAX_WORKERS`], gone after a while without work. Services keeps its own
//! queue and limits; this only runs what it was handed.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Most calls running at once, over every connection.
pub(super) const MAX_WORKERS: usize = 32;
/// A thread without work ends after this long.
const IDLE: Duration = Duration::from_secs(10);

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    idle: usize,
    threads: usize,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
}

fn lock(shared: &Shared) -> MutexGuard<'_, Queue> {
    shared.queue.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Default)]
pub(super) struct Workers(Arc<Shared>);

impl Workers {
    /// Run `job` on a waiting thread, or a new one. The caller keeps the
    /// number of jobs at or below [`MAX_WORKERS`].
    pub(super) fn run(&self, job: Job) -> std::io::Result<()> {
        let mut queue = lock(&self.0);
        queue.jobs.push_back(job);
        if queue.jobs.len() > queue.idle && queue.threads < MAX_WORKERS {
            let shared = Arc::clone(&self.0);
            let started = std::thread::Builder::new()
                .name("services".into())
                .spawn(move || work(&shared));
            match started {
                Ok(_) => queue.threads += 1,
                // Another thread will take it, unless there is none.
                Err(err) if queue.threads == 0 => {
                    queue.jobs.pop_back();
                    return Err(err);
                }
                Err(_) => {}
            }
        }
        drop(queue);
        self.0.ready.notify_one();
        Ok(())
    }

    #[cfg(any(test, feature = "testing"))]
    pub(super) fn threads(&self) -> usize {
        lock(&self.0).threads
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        lock(&self.0).closed = true;
        self.0.ready.notify_all();
    }
}

fn work(shared: &Shared) {
    let mut queue = lock(shared);
    loop {
        if let Some(job) = queue.jobs.pop_front() {
            drop(queue);
            job();
            queue = lock(shared);
            continue;
        }
        if queue.closed {
            break;
        }
        queue.idle += 1;
        let (back, waited) = shared
            .ready
            .wait_timeout(queue, IDLE)
            .unwrap_or_else(|p| p.into_inner());
        queue = back;
        queue.idle -= 1;
        if waited.timed_out() && queue.jobs.is_empty() {
            break;
        }
    }
    queue.threads -= 1;
}
