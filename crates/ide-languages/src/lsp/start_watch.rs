//! A slow start or a server that hangs (P4H-010).
//!
//! A server that has not answered `initialize` within
//! [`ResourcePolicy::init_timeout`](super::manager::ResourcePolicy) is not
//! given up while it is visibly at work: its processes use the processor,
//! or it wrote something. That is looked at once every interval until
//! [`init_limit`](super::manager::ResourcePolicy), which ends every start.
//! A server that does nothing, or about which nothing can be read, is
//! given up as before.
//!
//! The processor time is read on a thread of its own, twice for a start
//! that is late and never for one in time.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Processor time, in nanoseconds, that the process and its children have
/// used so far. `None` where it cannot be read.
pub type CpuProbe = Arc<dyn Fn(u32) -> Option<u64> + Send + Sync>;

/// Longest time between two readings.
const MAX_INTERVAL: Duration = Duration::from_secs(15);
/// The part of one processor, as a divisor, that counts as work. The
/// timers of an idle runtime stay below it; a server that shares four
/// processors with a hundred other programs does not.
const WORK: u32 = 100;

#[derive(Debug, Clone, Copy)]
struct Reading {
    at: Instant,
    cpu_ns: Option<u64>,
    /// What it has written so far, counted in lines and messages.
    heard: u64,
}

/// Filled by the reading thread; the inner `None` when nothing was read.
pub(super) type Slot = Arc<OnceLock<Option<u64>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    Wait,
    /// Late, and at work.
    Working,
    GiveUp,
}

#[derive(Debug)]
pub(super) struct StartWatch {
    started: Instant,
    timeout: Duration,
    limit: Duration,
    next: Instant,
    before: Option<Reading>,
    asked: Option<(Instant, Slot)>,
    late: bool,
}

impl StartWatch {
    pub(super) fn new(started: Instant, timeout: Duration, limit: Duration) -> Self {
        let mut watch = Self {
            started,
            timeout,
            limit: limit.max(timeout),
            next: started,
            before: None,
            asked: None,
            late: false,
        };
        watch.next = started + timeout - watch.interval();
        watch
    }

    fn interval(&self) -> Duration {
        (self.timeout / 4).min(MAX_INTERVAL)
    }

    /// Past the ordinary limit, and going on because it works.
    pub(super) fn is_late(&self) -> bool {
        self.late
    }

    /// When [`step`](Self::step) has something to do.
    pub(super) fn deadline(&self) -> Instant {
        match &self.asked {
            Some((at, _)) => *at + self.interval(),
            None => self.next,
        }
    }

    /// `heard` counts what the server has written so far; `ask` starts a
    /// reading.
    pub(super) fn step(&mut self, now: Instant, heard: u64, ask: impl FnOnce() -> Slot) -> Verdict {
        if let Some((at, slot)) = &self.asked {
            let cpu_ns = match slot.get() {
                Some(cpu_ns) => *cpu_ns,
                None if now >= *at + self.interval() => None,
                None => return Verdict::Wait,
            };
            self.asked = None;
            return self.read(Reading {
                at: now,
                cpu_ns,
                heard,
            });
        }
        if now < self.next {
            return Verdict::Wait;
        }
        if now >= self.started + self.limit {
            return Verdict::GiveUp;
        }
        self.asked = Some((now, ask()));
        Verdict::Wait
    }

    fn read(&mut self, reading: Reading) -> Verdict {
        let Some(before) = self.before.replace(reading) else {
            self.next = (self.started + self.timeout).max(reading.at + self.interval() / 2);
            return Verdict::Wait;
        };
        let since = reading.at.saturating_duration_since(before.at);
        // Less than before means that a child of it has ended.
        let used = before
            .cpu_ns
            .zip(reading.cpu_ns)
            .map(|(a, b)| Duration::from_nanos(a.abs_diff(b)));
        if reading.heard == before.heard && used.is_none_or(|used| used < since / WORK) {
            return Verdict::GiveUp;
        }
        self.next = (reading.at + self.interval()).min(self.started + self.limit);
        self.late = true;
        Verdict::Working
    }
}

/// Read on a thread of its own, then `wake`.
pub(super) fn read_cpu(
    pid: Option<u32>,
    supervisor: ide_process::Supervisor,
    probe: Option<CpuProbe>,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Slot {
    let slot = Slot::default();
    let filled = Arc::clone(&slot);
    let read = move || {
        let cpu_ns = pid.and_then(|pid| {
            probe.and_then(|probe| probe(pid)).or_else(|| {
                let trees = supervisor.usage();
                trees.iter().find(|u| u.pid == pid)?.cpu_ns
            })
        });
        let _ = filled.set(cpu_ns);
        wake();
    };
    // Without a thread there is no reading, and the start ends as before.
    if std::thread::Builder::new()
        .name("lsp-start-watch".into())
        .spawn(read)
        .is_err()
    {
        let _ = slot.set(None);
    }
    slot
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    /// The verdicts of a start read every second, with the processor time
    /// and the output it has at each second.
    fn end(cpu: impl Fn(u32) -> Option<u64>, heard: impl Fn(u32) -> u64) -> (u32, bool) {
        let start = Instant::now();
        let mut watch = StartWatch::new(start, 60 * S, 300 * S);
        for second in 0..1000 {
            let now = start + second * S;
            let slot = Slot::default();
            slot.set(cpu(second)).unwrap();
            if watch.step(now, heard(second), || slot) == Verdict::GiveUp {
                return (second, watch.is_late());
            }
        }
        panic!("never given up");
    }

    #[test]
    fn a_start_goes_on_while_the_server_works_and_never_past_the_limit() {
        const MS: u64 = 1_000_000;
        // Half a processor, for ever: the limit ends it.
        assert_eq!(end(|s| Some(u64::from(s) * 500 * MS), |_| 0), (300, true));
        // Idle timers only, no reading, no output: as before.
        assert_eq!(end(|s| Some(u64::from(s) * 3 * MS), |_| 0), (61, false));
        assert_eq!(end(|_| None, |_| 7), (61, false));
        // It writes, though nothing can be read about it.
        assert_eq!(end(|_| None, u64::from), (300, true));
        // It worked for 100 s and then stopped.
        let (ended, late) = end(|s| Some(u64::from(s.min(100)) * 500 * MS), |_| 0);
        assert!(late && (115..=135).contains(&ended), "{ended}");
    }

    #[test]
    fn a_reading_that_never_comes_ends_the_start() {
        let start = Instant::now();
        let mut watch = StartWatch::new(start, 60 * S, 300 * S);
        let mut now = start;
        while watch.step(now, 0, Slot::default) != Verdict::GiveUp {
            assert!(watch.deadline() > now || watch.asked.is_none());
            now = now.max(watch.deadline());
            assert!(now < start + 120 * S);
        }
        assert!(!watch.is_late());
    }
}
