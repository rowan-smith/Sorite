//! The agent process budget (ADR 0102 section 5): one pool for every
//! agent-held tree of a workbench, sized from the configured values and a
//! share of the machine, and reserved before any process starts, so
//! concurrent launches can never together exceed it.

use std::collections::{BTreeMap, HashMap};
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
    /// How often each tree's usage is sampled, in milliseconds (default
    /// [`DEFAULT_SAMPLE_MS`], clamped to 100 ms..60 s).
    pub sample_ms: Option<u64>,
}

/// Default sampling interval for monitored limits.
pub const DEFAULT_SAMPLE_MS: u64 = 1000;

/// One sample of a tree's usage; `None` where the system cannot say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub memory_bytes: Option<u64>,
    pub processes: Option<u64>,
    /// CPU time in microseconds, including exited processes where the
    /// system counts them.
    pub cpu_usec: Option<u64>,
}

/// What a holder's programs use together, as last sampled (P4H-010).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HolderUse {
    /// Over its live trees now; all of them ended when `trees` is zero.
    pub now: Usage,
    pub trees: usize,
    pub peak_memory_bytes: Option<u64>,
    /// Processor time of every tree so far, ended ones included.
    pub cpu_usec: Option<u64>,
    /// The share it was last granted.
    pub budget: Budget,
}

#[derive(Debug)]
struct Remembered {
    of: HolderUse,
    ended_cpu: Option<u64>,
}

/// The sum of what is known.
fn add(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    }
}

/// Holders whose use is remembered.
const MAX_USES: usize = 64;

/// Called to stop a tree whose holder went over its share, with the
/// reason.
pub type Stop = Arc<dyn Fn(String) + Send + Sync>;

struct Tracked {
    holder: u64,
    usage: Usage,
    stop: Stop,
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
    /// Holder id to the number of its live reservations and the share
    /// it was granted.
    held: Mutex<HashMap<u64, (usize, Budget)>>,
    /// Live agent trees by tree id, with their last sample.
    trees: Mutex<HashMap<String, Tracked>>,
    /// CPU time of a holder's trees that already ended, counted until the
    /// holder's last reservation is returned.
    spent: Mutex<HashMap<u64, u64>>,
    /// What each holder used, also after its trees ended. The holder with
    /// the lowest id, the oldest session, is forgotten first.
    uses: Mutex<BTreeMap<u64, Remembered>>,
}

impl std::fmt::Debug for Tracked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tracked")
            .field("holder", &self.holder)
            .field("usage", &self.usage)
            .finish()
    }
}

impl Pool {
    pub fn new(holders: usize) -> Arc<Self> {
        Arc::new(Self {
            holders: AtomicUsize::new(holders.max(1)),
            configured: Mutex::new(Configured::default()),
            held: Mutex::new(HashMap::new()),
            trees: Mutex::new(HashMap::new()),
            spent: Mutex::new(HashMap::new()),
            uses: Mutex::new(BTreeMap::new()),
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
        let entry = held.entry(holder).or_insert_with(|| (0, self.share()));
        entry.0 += 1;
        Ok(Reservation {
            budget: entry.1,
            pool: Arc::clone(self),
            holder,
        })
    }

    /// What `holder`'s programs use and have used; `None` before its first
    /// sample.
    pub fn used(&self, holder: u64) -> Option<HolderUse> {
        crate::lock(&self.uses).get(&holder).map(|u| u.of)
    }

    /// Count again what `holder`'s live trees use.
    fn note_use(&self, holder: u64, ended_cpu: Option<u64>) {
        let budget = crate::lock(&self.held).get(&holder).map(|(_, b)| *b);
        let (now, trees) = {
            let trees = crate::lock(&self.trees);
            let live: Vec<Usage> = trees
                .values()
                .filter(|t| t.holder == holder)
                .map(|t| t.usage)
                .collect();
            let sum = |get: fn(&Usage) -> Option<u64>| {
                let known: Vec<u64> = live.iter().filter_map(get).collect();
                (!known.is_empty()).then(|| known.iter().sum())
            };
            let now = Usage {
                memory_bytes: sum(|u| u.memory_bytes),
                processes: sum(|u| u.processes),
                cpu_usec: sum(|u| u.cpu_usec),
            };
            (now, live.len())
        };
        let mut uses = crate::lock(&self.uses);
        let Some(budget) = budget.or_else(|| uses.get(&holder).map(|u| u.of.budget)) else {
            return;
        };
        let entry = uses.entry(holder).or_insert(Remembered {
            ended_cpu: None,
            of: HolderUse {
                now,
                trees,
                peak_memory_bytes: None,
                cpu_usec: None,
                budget,
            },
        });
        entry.ended_cpu = add(entry.ended_cpu, ended_cpu);
        entry.of = HolderUse {
            now,
            trees,
            peak_memory_bytes: entry.of.peak_memory_bytes.max(now.memory_bytes),
            cpu_usec: add(entry.ended_cpu, now.cpu_usec),
            budget,
        };
        while uses.len() > MAX_USES {
            uses.pop_first();
        }
    }

    /// The sampling interval for monitored limits.
    pub fn sample_interval(&self) -> std::time::Duration {
        let ms = crate::lock(&self.configured)
            .sample_ms
            .unwrap_or(DEFAULT_SAMPLE_MS)
            .clamp(100, 60_000);
        std::time::Duration::from_millis(ms)
    }

    /// Start counting `tree` against `holder`'s share; `stop` ends it.
    pub fn track(&self, holder: u64, tree: &str, stop: Stop) {
        crate::lock(&self.trees).insert(
            tree.to_owned(),
            Tracked {
                holder,
                usage: Usage::default(),
                stop,
            },
        );
    }

    /// `tree` ended or was handed to the person: it no longer counts,
    /// except that an agent tree's CPU time stays spent for its holder.
    pub fn untrack(&self, tree: &str, keep_cpu: bool) {
        let gone = crate::lock(&self.trees).remove(tree);
        let ended = gone.as_ref().map(|t| (t.holder, t.usage.cpu_usec));
        if let Some(t) = gone
            && keep_cpu
            && let Some(cpu) = t.usage.cpu_usec
        {
            *crate::lock(&self.spent).entry(t.holder).or_insert(0) += cpu;
        }
        if let Some((holder, cpu)) = ended {
            self.note_use(holder, cpu.filter(|_| keep_cpu));
        }
    }

    /// Record a sample of `tree`. When its holder's trees together are
    /// over the holder's share, every one of them is stopped with the
    /// reason. Best effort at the sampling interval: usage between two
    /// samples is not seen.
    pub fn observe(&self, tree: &str, usage: Usage) -> Option<String> {
        let (holder, stops, total) = {
            let mut trees = crate::lock(&self.trees);
            let holder = {
                let t = trees.get_mut(tree)?;
                t.usage = usage;
                t.holder
            };
            let mut total = Usage {
                memory_bytes: Some(0),
                processes: Some(0),
                cpu_usec: Some(0),
            };
            let mut stops = Vec::new();
            for t in trees.values().filter(|t| t.holder == holder) {
                total.memory_bytes =
                    Some(total.memory_bytes.unwrap_or(0) + t.usage.memory_bytes.unwrap_or(0));
                total.processes =
                    Some(total.processes.unwrap_or(0) + t.usage.processes.unwrap_or(0));
                total.cpu_usec = Some(total.cpu_usec.unwrap_or(0) + t.usage.cpu_usec.unwrap_or(0));
                stops.push(Arc::clone(&t.stop));
            }
            (holder, stops, total)
        };
        self.note_use(holder, None);
        let spent = crate::lock(&self.spent).get(&holder).copied().unwrap_or(0);
        let budget = crate::lock(&self.held).get(&holder).map(|(_, b)| *b)?;
        let why = over(&budget, &total, spent)?;
        for stop in stops {
            stop(why.clone());
        }
        Some(why)
    }
}

/// Which limit `total` (plus `spent` CPU) is over, if any.
fn over(budget: &Budget, total: &Usage, spent: u64) -> Option<String> {
    const MIB: u64 = 1 << 20;
    if let (Some(limit), Some(used)) = (budget.limits.memory_bytes, total.memory_bytes)
        && used > limit
    {
        return Some(format!(
            "memory limit exceeded: {} MiB used, limit {} MiB (monitored)",
            used / MIB,
            limit / MIB
        ));
    }
    if let (Some(limit), Some(used)) = (budget.limits.processes, total.processes)
        && used > limit
    {
        return Some(format!(
            "process limit exceeded: {used} processes, limit {limit} (monitored)"
        ));
    }
    let cpu = total.cpu_usec.unwrap_or(0) + spent;
    if cpu > budget.cpu_seconds.saturating_mul(1_000_000) {
        return Some(format!(
            "CPU time limit exceeded: {} s used, limit {} s (monitored)",
            cpu / 1_000_000,
            budget.cpu_seconds
        ));
    }
    None
}

impl Default for Pool {
    /// One holder: at most one live agent-owned debug session (D9).
    fn default() -> Self {
        Self {
            holders: AtomicUsize::new(1),
            configured: Mutex::new(Configured::default()),
            held: Mutex::new(HashMap::new()),
            trees: Mutex::new(HashMap::new()),
            spent: Mutex::new(HashMap::new()),
            uses: Mutex::new(BTreeMap::new()),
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

impl Reservation {
    pub fn pool(&self) -> &Arc<Pool> {
        &self.pool
    }

    pub fn holder(&self) -> u64 {
        self.holder
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut held = crate::lock(&self.pool.held);
        if let Some((n, _)) = held.get_mut(&self.holder) {
            *n -= 1;
            if *n == 0 {
                held.remove(&self.holder);
                crate::lock(&self.pool.spent).remove(&self.holder);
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
            sample_ms: None,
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
            sample_ms: None,
        };
        let b = effective(&tight, &m);
        assert_eq!(b.limits.memory_bytes, Some(1 << 20));
        assert_eq!(b.limits.processes, Some(1));
        assert_eq!(b.limits.cpu_millicores, Some(100));
        assert_eq!(b.cpu_seconds, 60);
    }

    #[test]
    fn a_holders_use_is_summed_and_remembered_after_its_trees_ended() {
        const MIB: u64 = 1 << 20;
        let pool = Pool::new(2);
        let share = pool.reserve(7).unwrap();
        let other = pool.reserve(8).unwrap();
        pool.track(7, "a", Arc::new(|_| {}));
        pool.track(7, "b", Arc::new(|_| {}));
        pool.track(8, "o", Arc::new(|_| {}));
        assert_eq!(pool.used(7), None, "not sampled yet");
        pool.observe("a", usage(100 * MIB, 2, 3_000_000));
        pool.observe("b", usage(50 * MIB, 1, 1_000_000));
        pool.observe("o", usage(9 * MIB, 9, 9_000_000));
        let used = pool.used(7).unwrap();
        assert_eq!((used.trees, used.now), (2, usage(150 * MIB, 3, 4_000_000)));
        assert_eq!(used.cpu_usec, Some(4_000_000));
        pool.untrack("a", true);
        pool.observe("b", usage(60 * MIB, 1, 2_000_000));
        let used = pool.used(7).unwrap();
        assert_eq!((used.trees, used.now.memory_bytes), (1, Some(60 * MIB)));
        assert_eq!(used.cpu_usec, Some(5_000_000));
        pool.untrack("b", true);
        drop((share, other));
        let used = pool.used(7).unwrap();
        assert_eq!((used.trees, used.now), (0, Usage::default()));
        assert_eq!(used.cpu_usec, Some(5_000_000));
        assert_eq!(used.peak_memory_bytes, Some(150 * MIB));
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

    fn counting_stop(hits: &Arc<std::sync::atomic::AtomicUsize>) -> Stop {
        let hits = Arc::clone(hits);
        Arc::new(move |_why: String| {
            hits.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn usage(memory: u64, processes: u64, cpu_usec: u64) -> Usage {
        Usage {
            memory_bytes: Some(memory),
            processes: Some(processes),
            cpu_usec: Some(cpu_usec),
        }
    }

    #[test]
    fn usage_is_aggregated_per_holder_and_stops_every_tree_of_it() {
        let pool = Pool::new(2);
        pool.configure(Configured {
            processes: Some(10),
            ..Default::default()
        });
        let (a, b, other) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        );
        let _r1 = pool.reserve(1).unwrap();
        let _r2 = pool.reserve(1).unwrap();
        let _r3 = pool.reserve(2).unwrap();
        pool.track(1, "a", counting_stop(&a));
        pool.track(1, "b", counting_stop(&b));
        pool.track(2, "o", counting_stop(&other));
        // The share is 5 processes per holder (10 over 2 holders).
        assert_eq!(pool.observe("a", usage(0, 3, 0)), None);
        assert_eq!(pool.observe("o", usage(0, 5, 0)), None, "at the share");
        let why = pool.observe("b", usage(0, 3, 0)).expect("6 over 5");
        assert!(
            why.contains("process limit exceeded: 6 processes, limit 5"),
            "{why}"
        );
        assert_eq!(a.load(Ordering::SeqCst), 1);
        assert_eq!(b.load(Ordering::SeqCst), 1);
        assert_eq!(
            other.load(Ordering::SeqCst),
            0,
            "another holder is untouched"
        );
        assert_eq!(pool.observe("unknown", usage(0, 99, 0)), None);
    }

    #[test]
    fn cpu_time_of_ended_trees_stays_spent_until_the_holder_lets_go() {
        let pool = Pool::new(1);
        pool.configure(Configured {
            cpu_seconds: Some(60),
            ..Default::default()
        });
        let hits = Arc::new(AtomicUsize::new(0));
        let first = pool.reserve(1).unwrap();
        let second = pool.reserve(1).unwrap();
        pool.track(1, "a", counting_stop(&hits));
        assert_eq!(pool.observe("a", usage(0, 1, 40_000_000)), None);
        pool.untrack("a", true);
        drop(first);
        pool.track(1, "b", counting_stop(&hits));
        let why = pool
            .observe("b", usage(0, 1, 30_000_000))
            .expect("70 s over 60 s");
        assert!(
            why.contains("CPU time limit exceeded: 70 s used, limit 60 s"),
            "{why}"
        );
        pool.untrack("b", true);
        drop(second);
        // The holder let go: a new session starts from zero.
        let _again = pool.reserve(1).unwrap();
        pool.track(1, "c", counting_stop(&hits));
        assert_eq!(pool.observe("c", usage(0, 1, 30_000_000)), None);
    }

    #[test]
    fn a_tree_handed_over_does_not_leave_its_cpu_behind() {
        let pool = Pool::new(1);
        pool.configure(Configured {
            cpu_seconds: Some(60),
            ..Default::default()
        });
        let hits = Arc::new(AtomicUsize::new(0));
        let _r = pool.reserve(1).unwrap();
        pool.track(1, "a", counting_stop(&hits));
        pool.observe("a", usage(0, 1, 50_000_000));
        pool.untrack("a", false);
        pool.track(1, "b", counting_stop(&hits));
        assert_eq!(pool.observe("b", usage(0, 1, 20_000_000)), None);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_sampling_interval_is_clamped() {
        let pool = Pool::new(1);
        assert_eq!(pool.sample_interval(), std::time::Duration::from_secs(1));
        pool.configure(Configured {
            sample_ms: Some(1),
            ..Default::default()
        });
        assert_eq!(
            pool.sample_interval(),
            std::time::Duration::from_millis(100)
        );
    }
}
