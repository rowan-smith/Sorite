//! The adaptive budget for indexing (P4-004, owner requirement of
//! 2026-12-19): how many workers, how big a batch and how much cache, from
//! what the computer and the person are doing.
//!
//! The governor is pure: it reads [`Signals`] and a clock reading and
//! returns a [`Budget`]. It is asked only when the coordinator is about to
//! take more work (never on a timer), and the signals are cheap values the
//! core already has (the last keystroke, running builds and tests) or
//! coarse platform readings taken at most every [`SAMPLE_EVERY`] while work
//! is queued.
//!
//! - **Modes**, from slowest to fastest: [`Mode::Paused`], [`Mode::Typing`],
//!   [`Mode::Constrained`], [`Mode::Normal`], [`Mode::Idle`].
//! - **Hysteresis.** A slower mode applies at once; a faster one only after
//!   its condition has held for a while ([`PROMOTE_NORMAL`],
//!   [`PROMOTE_IDLE`]), and never sooner than [`MIN_DWELL`] after the last
//!   change. A burst of signals cannot make the budget oscillate.
//! - **Never silent.** A reduced budget only slows or defers work; the
//!   status says which mode holds and why, and nothing is skipped.

use std::time::{Duration, Instant};

/// How often platform readings (memory, battery, thermal) are refreshed
/// while indexing work is queued; never while idle.
pub const SAMPLE_EVERY: Duration = Duration::from_secs(5);
/// Input this recent means the person is typing.
pub const TYPING_WINDOW: Duration = Duration::from_millis(750);
/// Quiet time before typing gives way to normal throughput.
pub const PROMOTE_NORMAL: Duration = Duration::from_secs(2);
/// Quiet time, with nothing else running, before idle throughput.
pub const PROMOTE_IDLE: Duration = Duration::from_secs(30);
/// Least time between two promotions.
pub const MIN_DWELL: Duration = Duration::from_secs(1);

/// Memory pressure as the platform or the resource monitor reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum MemoryPressure {
    #[default]
    Normal,
    /// Less than a quarter of memory available.
    Elevated,
    /// Less than a tenth: indexing pauses until it eases.
    Critical,
}

/// Thermal state where the platform reports one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Thermal {
    #[default]
    Nominal,
    Fair,
    Serious,
    Critical,
}

/// What the governor decides from. `None` means the platform does not
/// report it (treated as no constraint, and shown as unknown).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signals {
    /// The last keystroke or pointer input in an editor.
    pub last_input: Option<Instant>,
    pub memory: Option<MemoryPressure>,
    /// On battery power.
    pub on_battery: Option<bool>,
    pub thermal: Option<Thermal>,
    /// The disk of the index has less than [`super::platform::LOW_DISK`]
    /// left: what is there is for the person's own files.
    pub disk_low: Option<bool>,
    /// Builds, test runs, debug sessions and language servers busy
    /// indexing that Sorite started and can see.
    pub competing: u32,
    /// Power Save Mode.
    pub power_save: bool,
    /// Indexing paused by the person.
    pub paused: bool,
    /// Logical cores available.
    pub cores: usize,
}

/// Throughput modes, slowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    Paused,
    /// The person is typing: only the active and visible documents.
    Typing,
    /// Battery, heat, memory or other work: one worker.
    Constrained,
    Normal,
    /// Nothing else happening for a while: more workers, bigger batches.
    Idle,
}

/// Why the mode is what it is (for the status bar tooltip).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    PowerSave,
    PausedByPerson,
    MemoryCritical,
    DiskLow,
    Typing,
    Battery,
    Thermal,
    Memory,
    CompetingWork,
    /// Waiting for the quiet time before a faster mode.
    Settling,
    None,
}

impl Reason {
    pub fn describe(self) -> &'static str {
        match self {
            Reason::PowerSave => "Power Save Mode is on",
            Reason::PausedByPerson => "paused",
            Reason::MemoryCritical => "memory is low",
            Reason::DiskLow => "the disk is almost full",
            Reason::Typing => "you are typing",
            Reason::Battery => "on battery",
            Reason::Thermal => "the computer is hot",
            Reason::Memory => "memory is limited",
            Reason::CompetingWork => "builds, tests or debugging are running",
            Reason::Settling => "settling",
            Reason::None => "",
        }
    }
}

/// What the coordinator may use now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub mode: Mode,
    pub reason: Reason,
    /// Worker threads reading and indexing files (0 when paused).
    pub workers: usize,
    /// Files taken per batch (one store commit per batch).
    pub batch_files: usize,
    /// Bytes read per batch.
    pub batch_bytes: usize,
}

impl Budget {
    /// Whether work of this class may run under this budget.
    pub fn admits(&self, priority: super::scheduler::Priority) -> bool {
        match self.mode {
            Mode::Paused => false,
            Mode::Typing => priority.interactive(),
            _ => true,
        }
    }
}

const MIB: usize = 1024 * 1024;

fn budget(mode: Mode, reason: Reason, cores: usize) -> Budget {
    let cores = cores.max(1);
    let (workers, batch_files, batch_bytes) = match mode {
        Mode::Paused => (0, 0, 0),
        Mode::Typing => (1, 8, MIB),
        Mode::Constrained => (1, 64, 4 * MIB),
        Mode::Normal => ((cores / 2).clamp(1, 4), 256, 16 * MIB),
        Mode::Idle => (cores.saturating_sub(1).clamp(1, 6), 1024, 32 * MIB),
    };
    Budget {
        mode,
        reason,
        workers,
        batch_files,
        batch_bytes,
    }
}

/// The mode the signals call for now, without hysteresis.
fn wanted(signals: &Signals, now: Instant) -> (Mode, Reason) {
    if signals.power_save {
        return (Mode::Paused, Reason::PowerSave);
    }
    if signals.paused {
        return (Mode::Paused, Reason::PausedByPerson);
    }
    if signals.memory == Some(MemoryPressure::Critical) {
        return (Mode::Paused, Reason::MemoryCritical);
    }
    if signals.disk_low == Some(true) {
        return (Mode::Paused, Reason::DiskLow);
    }
    let quiet = signals
        .last_input
        .map_or(Duration::MAX, |at| now.saturating_duration_since(at));
    if quiet < TYPING_WINDOW {
        return (Mode::Typing, Reason::Typing);
    }
    if signals.thermal >= Some(Thermal::Serious) {
        return (Mode::Constrained, Reason::Thermal);
    }
    if signals.on_battery == Some(true) {
        return (Mode::Constrained, Reason::Battery);
    }
    if signals.memory == Some(MemoryPressure::Elevated) {
        return (Mode::Constrained, Reason::Memory);
    }
    if signals.competing > 0 {
        return (Mode::Constrained, Reason::CompetingWork);
    }
    if quiet < PROMOTE_NORMAL {
        return (Mode::Typing, Reason::Settling);
    }
    if quiet < PROMOTE_IDLE || signals.thermal == Some(Thermal::Fair) {
        return (Mode::Normal, Reason::None);
    }
    (Mode::Idle, Reason::None)
}

/// The governor's state: the mode in force and since when.
#[derive(Debug, Clone)]
pub struct Governor {
    mode: Mode,
    reason: Reason,
    changed: Option<Instant>,
    /// When the signals first asked for a faster mode than the current one.
    faster_since: Option<Instant>,
    changes: u64,
}

impl Default for Governor {
    fn default() -> Self {
        Self::new()
    }
}

impl Governor {
    pub fn new() -> Self {
        Self {
            mode: Mode::Normal,
            reason: Reason::None,
            changed: None,
            faster_since: None,
            changes: 0,
        }
    }

    /// Mode changes so far (oscillation tests).
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The budget for `signals` at `now`. Slower applies at once; faster
    /// after the wanted mode has held for [`MIN_DWELL`] past the last
    /// change. Typing's own quiet windows already give the longer waits
    /// ([`PROMOTE_NORMAL`], [`PROMOTE_IDLE`]).
    pub fn decide(&mut self, signals: &Signals, now: Instant) -> Budget {
        let (mode, reason) = wanted(signals, now);
        // The person's own pause ends when they end it, not after a dwell.
        let released = self.mode == Mode::Paused
            && matches!(self.reason, Reason::PowerSave | Reason::PausedByPerson)
            && mode > Mode::Paused;
        if mode < self.mode || self.changed.is_none() || released {
            self.set(mode, reason, now);
        } else if mode > self.mode {
            let since = *self.faster_since.get_or_insert(now);
            let dwelt = self
                .changed
                .is_none_or(|at| now.saturating_duration_since(at) >= MIN_DWELL);
            if dwelt && now.saturating_duration_since(since) >= MIN_DWELL {
                self.set(mode, reason, now);
            }
        } else {
            self.reason = reason;
            self.faster_since = None;
        }
        budget(self.mode, self.reason, signals.cores)
    }

    fn set(&mut self, mode: Mode, reason: Reason, now: Instant) {
        if mode != self.mode {
            self.changes += 1;
        }
        self.mode = mode;
        self.reason = reason;
        self.changed = Some(now);
        self.faster_since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indexing::scheduler::Priority;

    fn signals() -> Signals {
        Signals {
            cores: 8,
            ..Signals::default()
        }
    }

    #[test]
    fn typing_holds_background_work_and_releases_it_after_quiet_time() {
        let t0 = Instant::now();
        let mut g = Governor::new();
        let mut s = signals();
        s.last_input = Some(t0);
        let b = g.decide(&s, t0);
        assert_eq!(b.mode, Mode::Typing);
        assert!(b.admits(Priority::Active) && !b.admits(Priority::Background));
        // Still settling 1 s after the last key.
        assert_eq!(g.decide(&s, t0 + Duration::from_secs(1)).mode, Mode::Typing);
        // Normal after the quiet time plus the dwell.
        let at = t0 + PROMOTE_NORMAL;
        g.decide(&s, at);
        let b = g.decide(&s, at + MIN_DWELL);
        assert_eq!(b.mode, Mode::Normal);
        assert_eq!(b.workers, 4);
        // Idle after long quiet.
        let at = t0 + PROMOTE_IDLE;
        g.decide(&s, at);
        let b = g.decide(&s, at + MIN_DWELL);
        assert_eq!(b.mode, Mode::Idle);
        assert!(b.workers > 4 && b.batch_files > 256);
        // A key press slows down at once.
        s.last_input = Some(at + Duration::from_secs(2));
        assert_eq!(g.decide(&s, at + Duration::from_secs(2)).mode, Mode::Typing);
    }

    #[test]
    fn constraints_and_pauses_apply_at_once_and_say_why() {
        let t0 = Instant::now();
        for (tweak, mode, reason) in [
            (
                (|s: &mut Signals| s.power_save = true) as fn(&mut Signals),
                Mode::Paused,
                Reason::PowerSave,
            ),
            (|s| s.paused = true, Mode::Paused, Reason::PausedByPerson),
            (
                |s| s.memory = Some(MemoryPressure::Critical),
                Mode::Paused,
                Reason::MemoryCritical,
            ),
            (
                |s| s.on_battery = Some(true),
                Mode::Constrained,
                Reason::Battery,
            ),
            (
                |s| s.thermal = Some(Thermal::Serious),
                Mode::Constrained,
                Reason::Thermal,
            ),
            (
                |s| s.memory = Some(MemoryPressure::Elevated),
                Mode::Constrained,
                Reason::Memory,
            ),
            (
                |s| s.competing = 2,
                Mode::Constrained,
                Reason::CompetingWork,
            ),
        ] {
            let mut g = Governor::new();
            let mut s = signals();
            g.decide(&s, t0);
            tweak(&mut s);
            let b = g.decide(&s, t0 + Duration::from_millis(1));
            assert_eq!((b.mode, b.reason), (mode, reason));
            if mode == Mode::Paused {
                assert_eq!(b.workers, 0);
                assert!(!b.admits(Priority::Active));
            } else {
                assert_eq!(b.workers, 1);
            }
        }
    }

    #[test]
    fn ending_the_persons_pause_applies_at_once() {
        let t0 = Instant::now();
        let mut g = Governor::new();
        let mut s = signals();
        s.power_save = true;
        assert_eq!(g.decide(&s, t0).mode, Mode::Paused);
        s.power_save = false;
        assert_eq!(g.decide(&s, t0 + Duration::from_millis(1)).mode, Mode::Idle);
    }

    #[test]
    fn flapping_signals_do_not_make_the_budget_oscillate() {
        let t0 = Instant::now();
        let mut g = Governor::new();
        let mut s = signals();
        g.decide(&s, t0);
        // A build starts and stops every 100 ms for 10 s.
        for i in 0..100u64 {
            s.competing = (i % 2) as u32;
            g.decide(&s, t0 + Duration::from_millis(100 * i));
        }
        // Each slow-down is immediate, but a speed-up needs the dwell, so
        // there are at most two changes per dwell period.
        let periods = (Duration::from_secs(10).as_millis() / MIN_DWELL.as_millis()) as u64;
        assert!(g.changes() <= 2 * periods + 2, "{} changes", g.changes());
        assert!(g.changes() < 100);
    }

    #[test]
    fn unknown_platform_readings_constrain_nothing() {
        let t0 = Instant::now();
        let mut g = Governor::new();
        let b = g.decide(&signals(), t0);
        assert_eq!(b.mode, Mode::Idle);
        let one_core = Signals {
            cores: 1,
            ..Signals::default()
        };
        let b = Governor::new().decide(&one_core, t0);
        assert_eq!(b.workers, 1);
    }
}
