//! The agent process budget (ADR 0102 section 5): one pool for every
//! agent-held tree of a workbench, sized from the configured values and a
//! share of the machine, and reserved before any process starts, so
//! concurrent launches can never together exceed it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Limits for one tree; `None` leaves one unset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    pub memory_bytes: Option<u64>,
    pub processes: Option<u64>,
    /// CPU rate in thousandths of a core.
    pub cpu_millicores: Option<u64>,
}

/// Provisional defaults (owner, 2026-12-19).
pub const DEFAULT_MEMORY: u64 = 4 << 30;
pub const DEFAULT_PROCESSES: u64 = 64;
pub const DEFAULT_CPU_MILLICORES: u64 = 2000;
pub const DEFAULT_CPU_SECONDS: u64 = 30 * 60;
/// Hard maxima a setting is clamped to.
pub const MAX_PROCESSES: u64 = 512;
pub const MAX_CPU_SECONDS: u64 = 8 * 60 * 60;

/// What the person configured (`[ai.agent.limits]`), before the machine
/// share is applied. `None` keeps the default; a limit is never removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Configured {
    pub memory_bytes: Option<u64>,
    pub processes: Option<u64>,
    pub cpu_millicores: Option<u64>,
    pub cpu_seconds: Option<u64>,
}

/// The machine, as far as it can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    pub memory_bytes: Option<u64>,
    pub cores: u64,
}

impl Machine {
    pub fn current() -> Self {
        Self {
            memory_bytes: physical_memory(),
            cores: std::thread::available_parallelism().map_or(1, |n| n.get() as u64),
        }
    }
}

/// The effective pool for all agent trees together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub limits: Limits,
    pub cpu_seconds: u64,
}

/// Effective budget: the configured value (or default), clamped to the
/// hard maxima, then to the machine share (memory a quarter of physical
/// memory, at most half; cores half the processors, at least one).
pub fn effective(configured: &Configured, machine: &Machine) -> Budget {
    let quarter = machine.memory_bytes.map(|m| m / 4);
    let half = machine.memory_bytes.map(|m| m / 2);
    let mut memory = configured
        .memory_bytes
        .unwrap_or(DEFAULT_MEMORY)
        .max(1 << 20);
    if let Some(half) = half {
        memory = memory.min(half);
    }
    if configured.memory_bytes.is_none()
        && let Some(q) = quarter
    {
        memory = memory.min(q);
    }
    let processes = configured
        .processes
        .unwrap_or(DEFAULT_PROCESSES)
        .clamp(1, MAX_PROCESSES);
    let all = machine.cores.max(1) * 1000;
    let share = (machine.cores / 2).max(1) * 1000;
    let mut cpu = configured
        .cpu_millicores
        .unwrap_or(DEFAULT_CPU_MILLICORES)
        .clamp(100, all);
    if configured.cpu_millicores.is_none() {
        cpu = cpu.min(share);
    }
    Budget {
        limits: Limits {
            memory_bytes: Some(memory),
            processes: Some(processes),
            cpu_millicores: Some(cpu),
        },
        cpu_seconds: configured
            .cpu_seconds
            .unwrap_or(DEFAULT_CPU_SECONDS)
            .clamp(60, MAX_CPU_SECONDS),
    }
}

/// A pool shared by the agent-held trees of one workbench. Holders (agent
/// sessions) reserve a share before any of their processes starts; the
/// shares of all holders together never exceed the pool.
#[derive(Debug)]
pub struct Pool {
    /// Agent sessions that may hold processes at once; each gets an equal
    /// share. One by default: at most one live agent-owned debug session
    /// (D9).
    holders: AtomicUsize,
    configured: Mutex<Configured>,
    /// Holder id to the number of its live reservations.
    held: Mutex<HashMap<u64, usize>>,
}

impl Pool {
    pub fn new(holders: usize) -> Arc<Self> {
        Arc::new(Self {
            holders: AtomicUsize::new(holders.max(1)),
            configured: Mutex::new(Configured::default()),
            held: Mutex::new(HashMap::new()),
        })
    }

    /// Configure the pool (from settings). Applies to reservations made
    /// later.
    pub fn configure(&self, configured: Configured) {
        *crate::lock(&self.configured) = configured;
    }

    /// Change how many agent sessions may hold processes at once. Applies
    /// to reservations made later; live ones keep their share.
    pub fn set_holders(&self, holders: usize) {
        self.holders.store(holders.max(1), Ordering::Relaxed);
    }

    /// The whole pool as it would be granted now.
    pub fn current(&self) -> Budget {
        effective(&crate::lock(&self.configured), &Machine::current())
    }

    /// One holder's share: the pool divided by the holders allowed.
    pub fn share(&self) -> Budget {
        let pool = self.current();
        let n = self.holders.load(Ordering::Relaxed) as u64;
        Budget {
            limits: Limits {
                memory_bytes: pool.limits.memory_bytes.map(|v| v / n),
                processes: pool.limits.processes.map(|v| (v / n).max(1)),
                cpu_millicores: pool.limits.cpu_millicores.map(|v| (v / n).max(100)),
            },
            cpu_seconds: (pool.cpu_seconds / n).max(1),
        }
    }

    /// Reserve `holder`'s share, under the pool's lock: a holder that has
    /// one already shares it (its trees together stay within it, monitored);
    /// a new holder past the number allowed is refused.
    pub fn reserve(self: &Arc<Self>, holder: u64) -> Result<Reservation, String> {
        let mut held = crate::lock(&self.held);
        if !held.contains_key(&holder) && held.len() >= self.holders.load(Ordering::Relaxed) {
            return Err("the agent process budget is held by another agent session".into());
        }
        *held.entry(holder).or_insert(0) += 1;
        Ok(Reservation {
            budget: self.share(),
            pool: Arc::clone(self),
            holder,
        })
    }
}

impl Default for Pool {
    /// One holder: at most one live agent-owned debug session (D9).
    fn default() -> Self {
        Self {
            holders: AtomicUsize::new(1),
            configured: Mutex::new(Configured::default()),
            held: Mutex::new(HashMap::new()),
        }
    }
}

/// A holder's share of a pool, returned when the last of its
/// reservations is dropped.
#[derive(Debug)]
pub struct Reservation {
    pub budget: Budget,
    pool: Arc<Pool>,
    holder: u64,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut held = crate::lock(&self.pool.held);
        if let Some(n) = held.get_mut(&self.holder) {
            *n -= 1;
            if *n == 0 {
                held.remove(&self.holder);
            }
        }
    }
}

fn physical_memory() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kib: u64 = text
            .lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()?;
        Some(kib * 1024)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    #[test]
    fn defaults_take_the_machine_share() {
        let big = Machine {
            memory_bytes: Some(64 * GIB),
            cores: 16,
        };
        let b = effective(&Configured::default(), &big);
        assert_eq!(b.limits.memory_bytes, Some(4 * GIB));
        assert_eq!(b.limits.processes, Some(64));
        assert_eq!(b.limits.cpu_millicores, Some(2000));
        assert_eq!(b.cpu_seconds, 30 * 60);
        let small = Machine {
            memory_bytes: Some(8 * GIB),
            cores: 2,
        };
        let b = effective(&Configured::default(), &small);
        assert_eq!(b.limits.memory_bytes, Some(2 * GIB), "a quarter of 8 GiB");
        assert_eq!(b.limits.cpu_millicores, Some(1000), "half of two cores");
        let one = Machine {
            memory_bytes: None,
            cores: 1,
        };
        assert_eq!(
            effective(&Configured::default(), &one)
                .limits
                .cpu_millicores,
            Some(1000)
        );
    }

    #[test]
    fn settings_tighten_or_loosen_within_the_hard_maxima() {
        let m = Machine {
            memory_bytes: Some(16 * GIB),
            cores: 8,
        };
        let loose = Configured {
            memory_bytes: Some(100 * GIB),
            processes: Some(10_000),
            cpu_millicores: Some(100_000),
            cpu_seconds: Some(u64::MAX),
        };
        let b = effective(&loose, &m);
        assert_eq!(
            b.limits.memory_bytes,
            Some(8 * GIB),
            "at most half of memory"
        );
        assert_eq!(b.limits.processes, Some(MAX_PROCESSES));
        assert_eq!(b.limits.cpu_millicores, Some(8000), "at most every core");
        assert_eq!(b.cpu_seconds, MAX_CPU_SECONDS);
        let tight = Configured {
            memory_bytes: Some(0),
            processes: Some(0),
            cpu_millicores: Some(0),
            cpu_seconds: Some(0),
        };
        let b = effective(&tight, &m);
        assert_eq!(b.limits.memory_bytes, Some(1 << 20));
        assert_eq!(b.limits.processes, Some(1));
        assert_eq!(b.limits.cpu_millicores, Some(100));
        assert_eq!(b.cpu_seconds, 60);
    }

    #[test]
    fn concurrent_reservations_never_oversubscribe_the_pool() {
        let pool = Pool::new(2);
        // Eight agent sessions race for a pool that allows two.
        let threads: Vec<_> = (0..8u64)
            .map(|holder| {
                let pool = Arc::clone(&pool);
                std::thread::spawn(move || pool.reserve(holder))
            })
            .collect();
        let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        let granted: Vec<&Reservation> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
        assert_eq!(granted.len(), 2);
        // Each has half; together they are the pool.
        let whole = pool.current();
        let sum: u64 = granted
            .iter()
            .filter_map(|r| r.budget.limits.memory_bytes)
            .sum();
        assert!(sum <= whole.limits.memory_bytes.unwrap());
        drop(results);
        // A holder's second tree shares its reservation.
        let a = pool.reserve(1).unwrap();
        let a2 = pool.reserve(1).unwrap();
        let b = pool.reserve(2).unwrap();
        assert!(pool.reserve(3).is_err());
        drop(a);
        assert!(pool.reserve(3).is_err(), "holder 1 still has a tree");
        drop(a2);
        let c = pool.reserve(3).unwrap();
        drop((b, c));
    }
}
