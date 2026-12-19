//! Agent-held trees on Windows (ADR 0102 sections 4, 5 and 7).
//!
//! There is no supervisor process on Windows: the tree's kill-on-close job
//! is the kernel supervision, and it closes when Sorite ends for any
//! reason. What a supervisor does elsewhere happens here, in Sorite:
//!
//! - The holder's share of the agent budget is reserved before the
//!   process starts, so concurrent launches cannot together exceed the
//!   pool, and returned once the tree ended (or was handed to the person).
//! - The tree is sampled at the configured interval (monitored limits):
//!   memory as the sum of the members' private commit (read through
//!   E-06), processes as the job's active-process count, and CPU time as
//!   the job's accounting totals, which include every process that ever
//!   ran in the job. Best-effort detection at the sampling interval, not
//!   an enforcement deadline.
//! - CPU placement: the job's affinity restricts the tree to the effective
//!   number of processors. It limits *which* processors run the tree, not
//!   how much time it gets, and is reported as placement, never as a
//!   quota. It is read back from the root process.
//! - No residual record is written: a crash or forced termination of
//!   Sorite closes the job, which kills every member. The one gap is the
//!   suspended start's window before assignment (register entry E-02).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::Duration;

use crate::budget::{Pool, Reservation, Stop};
use crate::{ExitReason, Shared, lock};

/// Notes for one tree, one line per limit with its tier.
pub(crate) fn notes(reservation: &Reservation, interval: Duration, placement: &str) -> Vec<String> {
    const MIB: u64 = 1 << 20;
    let budget = reservation.budget;
    let every = format!("sampled every {} ms", interval.as_millis());
    let mut notes = Vec::new();
    if let Some(m) = budget.limits.memory_bytes {
        notes.push(format!(
            "memory: {} MiB private commit (monitored, {every}; kernel job memory limit unavailable)",
            m / MIB
        ));
    }
    if let Some(p) = budget.limits.processes {
        notes.push(format!(
            "processes: {p} (monitored, {every}; kernel active-process limit unavailable)"
        ));
    }
    notes.push(format!(
        "CPU time: {} s, ended processes included (monitored, {every})",
        budget.cpu_seconds
    ));
    notes.push(format!("CPU rate: unavailable as a quota; {placement}"));
    notes.push("cleanup: kill-on-close job (kernel)".into());
    notes
}

/// The processors to restrict a tree of `millicores` to: the lowest
/// processors of `system`, rounded up to whole cores, at least one.
pub(crate) fn affinity_for(millicores: Option<u64>, system: usize) -> Option<usize> {
    let cores = millicores?.div_ceil(1000).max(1);
    let available = u64::from(system.count_ones());
    if available == 0 || cores >= available {
        return None;
    }
    let mut mask = 0usize;
    let mut left = cores;
    for bit in 0..usize::BITS {
        if left == 0 {
            break;
        }
        if system & (1 << bit) != 0 {
            mask |= 1 << bit;
            left -= 1;
        }
    }
    Some(mask)
}

/// A key for the tree in the budget pool, unique in this process (no
/// record outlives Sorite on Windows, so nothing needs more).
pub(crate) fn tree_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    format!("job-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// One agent-held tree's budget, sampler and takeover state.
pub(crate) struct AgentJob {
    pub(crate) tree: String,
    reservation: Mutex<Option<Reservation>>,
    pool: Arc<Pool>,
    limit: Mutex<Option<String>>,
    transferred: AtomicBool,
    shared: OnceLock<Weak<Shared>>,
    pub(crate) notes: Vec<String>,
    /// Wakes the sampler to stop.
    stop: (Mutex<bool>, Condvar),
}

impl std::fmt::Debug for AgentJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentJob")
            .field("tree", &self.tree)
            .finish()
    }
}

impl AgentJob {
    /// Count the tree against `reservation` from now on; going over the
    /// holder's share stops it once [`AgentJob::attach`] named it.
    pub(crate) fn new(tree: String, reservation: Reservation, notes: Vec<String>) -> Arc<Self> {
        let pool = Arc::clone(reservation.pool());
        let job = Arc::new(Self {
            tree,
            reservation: Mutex::new(None),
            pool: Arc::clone(&pool),
            limit: Mutex::new(None),
            transferred: AtomicBool::new(false),
            shared: OnceLock::new(),
            notes,
            stop: (Mutex::new(false), Condvar::new()),
        });
        let weak = Arc::downgrade(&job);
        let stop: Stop = Arc::new(move |why: String| {
            if let Some(job) = weak.upgrade() {
                job.exceeded(why);
            }
        });
        pool.track(reservation.holder(), &job.tree, stop);
        *lock(&job.reservation) = Some(reservation);
        job
    }

    /// Name the tree and start sampling it.
    pub(crate) fn attach(self: &Arc<Self>, shared: &Arc<Shared>) {
        let _ = self.shared.set(Arc::downgrade(shared));
        let job = Arc::clone(self);
        let interval = self.pool.sample_interval();
        crate::spawn_thread("proc-agent-sample", move || job.sample_loop(interval));
    }

    fn sample_loop(&self, interval: Duration) {
        loop {
            {
                let (stopped, wake) = &self.stop;
                let guard = lock(stopped);
                let (guard, _) = wake
                    .wait_timeout_while(guard, interval, |s| !*s)
                    .unwrap_or_else(|p| p.into_inner());
                if *guard {
                    return;
                }
            }
            let Some(shared) = self.shared.get().and_then(Weak::upgrade) else {
                return;
            };
            if lock(&shared.state).reaped || self.transferred.load(Ordering::SeqCst) {
                return;
            }
            let usage = shared.tree.agent_usage();
            drop(shared);
            // Over the share: `observe` calls `exceeded` for every tree of
            // the holder.
            let _ = self.pool.observe(&self.tree, usage);
        }
    }

    /// The holder went over its share: stop the tree, once.
    fn exceeded(&self, why: String) {
        {
            let mut limit = lock(&self.limit);
            if limit.is_some() || self.transferred.load(Ordering::SeqCst) {
                return;
            }
            log::warn!("agent process tree {}: {why}", self.tree);
            *limit = Some(why);
        }
        if let Some(shared) = self.shared.get().and_then(Weak::upgrade) {
            shared.kill(ExitReason::LimitExceeded);
        }
    }

    pub(crate) fn limit_exceeded(&self) -> Option<String> {
        lock(&self.limit).clone()
    }

    /// Takeover (section 7, steps 3 and 4 on Windows): from now on the
    /// tree no longer counts against the agent budget and is never
    /// stopped for it. The caller lifts the job limits and reads them back.
    /// Refused once the tree was stopped for its budget.
    pub(crate) fn transfer(&self) -> Result<(), String> {
        let limit = lock(&self.limit);
        if let Some(why) = limit.as_ref() {
            return Err(format!("the tree was already stopped: {why}"));
        }
        self.transferred.store(true, Ordering::SeqCst);
        drop(limit);
        self.end_sampling();
        if let Some(r) = lock(&self.reservation).take() {
            r.pool().untrack(&self.tree, false);
        }
        Ok(())
    }

    /// The tree ended: its share returns to the pool (its CPU time stays
    /// spent for the holder while the holder has other trees).
    pub(crate) fn release(&self) {
        self.end_sampling();
        if let Some(r) = lock(&self.reservation).take() {
            r.pool().untrack(&self.tree, true);
        }
    }

    fn end_sampling(&self) {
        let (stopped, wake) = &self.stop;
        *lock(stopped) = true;
        wake.notify_all();
    }
}

impl Drop for AgentJob {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affinity_takes_the_lowest_processors_rounded_up_to_whole_cores() {
        assert_eq!(affinity_for(Some(2000), 0b1111_1111), Some(0b11));
        assert_eq!(affinity_for(Some(1500), 0b1111_1111), Some(0b11));
        assert_eq!(affinity_for(Some(100), 0b1111_0000), Some(0b1_0000));
        // All processors or more: no restriction.
        assert_eq!(affinity_for(Some(8000), 0b1111_1111), None);
        assert_eq!(affinity_for(None, 0b1111_1111), None);
        assert_eq!(affinity_for(Some(1000), 0), None);
    }
}
