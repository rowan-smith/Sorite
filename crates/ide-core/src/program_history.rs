//! What each program the person started has used over time (P4-037A).
//!
//! The resource monitor's one sampler already reads every process and gives
//! it to its owner. This keeps, for tasks and debug sessions, what those
//! samples said: it reads nothing itself, so nothing is recorded while the
//! monitor does not sample, and such a time is a gap, never a line.
//!
//! A program is measured as the process Sorite started (the command, or the
//! debug adapter) and the processes below it. They are told apart by that
//! relation only, never by a name or a command line.
//!
//! Bounds: [`MAX_POINTS`] samples a program, [`MAX_ENDED`] ended programs
//! and [`MAX_BYTES`] of samples together; what was left out is counted.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::resource_monitor::{Memory, ProcessFigure};
use crate::tasks::RunId;

/// Samples kept of one program: half an hour at one every 2 s.
pub const MAX_POINTS: usize = 900;
/// Ended programs kept.
pub const MAX_ENDED: usize = 8;
/// Samples of all programs together.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Which program, by its owner's own id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProgramId {
    Task(RunId),
    /// A debug session.
    Debug(u64),
}

/// What some processes used at one time. A sum is `None` when any of them
/// lacks the measure, and measures that count shared memory in every
/// process ([`crate::resource_monitor::MemoryMeasure::sums`]) are given for
/// a single process only.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Figures {
    pub processes: u32,
    pub threads: Option<u64>,
    /// Percent of one CPU.
    pub cpu_percent: Option<f64>,
    pub memory: Memory,
}

/// Sums `of`, by the rules of [`Figures`].
pub fn figures<'a>(of: impl Iterator<Item = &'a ProcessFigure> + Clone) -> Figures {
    let processes = u32::try_from(of.clone().count()).unwrap_or(u32::MAX);
    if processes == 0 {
        return Figures::default();
    }
    let sum = |get: fn(&ProcessFigure) -> Option<u64>| of.clone().map(get).sum::<Option<u64>>();
    let one = |get: fn(&ProcessFigure) -> Option<u64>| {
        (processes == 1)
            .then(|| of.clone().next().and_then(get))
            .flatten()
    };
    Figures {
        processes,
        threads: sum(|p| p.threads),
        cpu_percent: of.clone().map(|p| p.cpu_percent).sum(),
        memory: Memory {
            pss_kib: sum(|p| p.memory.pss_kib),
            private_kib: sum(|p| p.memory.private_kib),
            private_commit_kib: sum(|p| p.memory.private_commit_kib),
            rss_kib: one(|p| p.memory.rss_kib),
            working_set_kib: one(|p| p.memory.working_set_kib),
            phys_footprint_kib: one(|p| p.memory.phys_footprint_kib),
        },
    }
}

/// One sample of a program.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at: Instant,
    /// Every process of it.
    pub all: Figures,
    /// The processes below the one Sorite started.
    pub below: Figures,
}

/// The highest value seen of each measure, each on its own (they need not
/// have been reached at the same time).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Peaks {
    pub all: Figures,
    pub below: Figures,
}

fn raise(peak: &mut Figures, now: &Figures) {
    peak.processes = peak.processes.max(now.processes);
    peak.threads = peak.threads.max(now.threads);
    peak.cpu_percent = match (peak.cpu_percent, now.cpu_percent) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let (p, n) = (&mut peak.memory, &now.memory);
    p.pss_kib = p.pss_kib.max(n.pss_kib);
    p.private_kib = p.private_kib.max(n.private_kib);
    p.rss_kib = p.rss_kib.max(n.rss_kib);
    p.working_set_kib = p.working_set_kib.max(n.working_set_kib);
    p.private_commit_kib = p.private_commit_kib.max(n.private_commit_kib);
    p.phys_footprint_kib = p.phys_footprint_kib.max(n.phys_footprint_kib);
}

/// One program's samples.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgramHistory {
    pub id: ProgramId,
    pub label: String,
    points: VecDeque<Point>,
    /// Samples left out because of the bounds, oldest first.
    pub dropped: u64,
    pub peaks: Peaks,
    /// The processes of the last sample, the one Sorite started first.
    /// Empty once it ended.
    pub processes: Vec<ProcessFigure>,
    /// When it was first noticed to have ended.
    pub ended: Option<Instant>,
}

impl ProgramHistory {
    pub fn new(id: ProgramId, label: &str) -> Self {
        Self {
            id,
            label: label.to_owned(),
            points: VecDeque::new(),
            dropped: 0,
            peaks: Peaks::default(),
            processes: Vec::new(),
            ended: None,
        }
    }

    /// Adds one sample and the processes it is of.
    pub fn add(&mut self, point: Point, processes: &[ProcessFigure]) {
        raise(&mut self.peaks.all, &point.all);
        raise(&mut self.peaks.below, &point.below);
        self.points.push_back(point);
        if self.points.len() > MAX_POINTS {
            self.drop_oldest();
        }
        self.processes = processes.to_vec();
        self.processes
            .sort_by_key(|p| (!p.started_by_sorite, p.pid));
    }

    pub fn points(&self) -> impl ExactSizeIterator<Item = &Point> + DoubleEndedIterator {
        self.points.iter()
    }

    pub fn last(&self) -> Option<&Point> {
        self.points.back()
    }

    fn drop_oldest(&mut self) {
        if self.points.pop_front().is_some() {
            self.dropped += 1;
        }
    }
}

/// Whether nothing was measured between two samples: more than two
/// and a half times the time between samples passed (the monitor was hidden).
pub fn is_gap(before: &Point, after: &Point, interval: Duration) -> bool {
    after.at.saturating_duration_since(before.at) > interval * 2 + interval / 2
}

/// Every program's history, oldest first.
#[derive(Debug, Default)]
pub(crate) struct Programs {
    list: Vec<ProgramHistory>,
    /// The last sample recorded, so that none counts twice.
    seen: Option<Instant>,
}

impl Programs {
    pub(crate) fn list(&self) -> &[ProgramHistory] {
        &self.list
    }

    /// Whether the sample taken at `at` was not recorded yet.
    pub(crate) fn is_new(&self, at: Instant) -> bool {
        self.seen.is_none_or(|seen| at > seen)
    }

    /// Records one sample: the processes of each program that had any.
    pub(crate) fn record<'a>(
        &mut self,
        at: Instant,
        programs: impl Iterator<Item = (ProgramId, &'a str, &'a [ProcessFigure])>,
    ) {
        self.seen = Some(at);
        for (id, label, processes) in programs {
            if processes.is_empty() {
                continue;
            }
            let i = match self.list.iter().position(|p| p.id == id) {
                Some(i) => i,
                None => {
                    self.list.push(ProgramHistory::new(id, label));
                    self.list.len() - 1
                }
            };
            let point = Point {
                at,
                all: figures(processes.iter()),
                below: figures(processes.iter().filter(|p| !p.started_by_sorite)),
            };
            self.list[i].add(point, processes);
        }
        self.bound(MAX_BYTES);
    }

    /// Marks the programs `running` does not name as ended. Returns whether
    /// anything changed.
    pub(crate) fn settle(&mut self, now: Instant, running: impl Fn(ProgramId) -> bool) -> bool {
        let mut changed = false;
        for p in &mut self.list {
            if p.ended.is_none() && !running(p.id) {
                p.ended = Some(now);
                p.processes = Vec::new();
                changed = true;
            }
        }
        while self.list.iter().filter(|p| p.ended.is_some()).count() > MAX_ENDED {
            self.forget_oldest_ended();
        }
        changed
    }

    /// Forgets the ended programs.
    pub(crate) fn clear_ended(&mut self) {
        self.list.retain(|p| p.ended.is_none());
    }

    fn forget_oldest_ended(&mut self) -> bool {
        let oldest = (self.list.iter().enumerate())
            .filter_map(|(i, p)| p.ended.map(|at| (at, i)))
            .min();
        oldest.map(|(_, i)| self.list.remove(i)).is_some()
    }

    /// Keeps the samples within `bytes`: ended programs go first, then the
    /// oldest samples of the longest history.
    fn bound(&mut self, bytes: usize) {
        let most = bytes / size_of::<Point>();
        while self.list.iter().map(|p| p.points.len()).sum::<usize>() > most {
            if self.forget_oldest_ended() {
                continue;
            }
            match self.list.iter_mut().max_by_key(|p| p.points.len()) {
                Some(longest) => longest.drop_oldest(),
                None => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, root: bool, pss: Option<u64>, cpu: Option<f64>) -> ProcessFigure {
        ProcessFigure {
            pid,
            parent: None,
            name: format!("p{pid}"),
            started_by_sorite: root,
            threads: Some(2),
            cpu_percent: cpu,
            memory: Memory {
                pss_kib: pss,
                rss_kib: Some(100),
                ..Memory::default()
            },
        }
    }

    fn task(n: u64) -> ProgramId {
        ProgramId::Task(RunId(n))
    }

    #[test]
    fn a_program_is_told_apart_from_the_process_sorite_started() {
        let mut programs = Programs::default();
        let at = Instant::now();
        let tree = [
            process(9, false, Some(30), Some(50.0)),
            process(5, true, Some(10), Some(1.0)),
        ];
        programs.record(at, [(task(1), "run", &tree[..])].into_iter());
        assert!(!programs.is_new(at) && programs.is_new(at + Duration::from_secs(1)));
        let p = &programs.list()[0];
        let last = p.last().unwrap();
        assert_eq!((last.all.processes, last.below.processes), (2, 1));
        assert_eq!(last.all.memory.pss_kib, Some(40));
        assert_eq!(last.below.memory.pss_kib, Some(30));
        assert_eq!(last.all.memory.rss_kib, None, "never summed");
        assert_eq!(last.below.memory.rss_kib, Some(100));
        assert_eq!(p.processes[0].pid, 5, "the started one first");
    }

    #[test]
    fn a_missing_measure_makes_the_sum_unknown_and_peaks_keep_the_highest() {
        let mut programs = Programs::default();
        let at = Instant::now();
        for (i, (pss, cpu)) in [
            (Some(10), None),
            (Some(70), Some(20.0)),
            (None, Some(90.0)),
            (Some(5), Some(0.0)),
        ]
        .into_iter()
        .enumerate()
        {
            let tree = [process(1, true, Some(1), cpu), process(2, false, pss, cpu)];
            let at = at + Duration::from_secs(2 * i as u64);
            programs.record(at, [(task(1), "run", &tree[..])].into_iter());
        }
        let p = &programs.list()[0];
        let seen: Vec<_> = p.points().map(|p| p.all.memory.pss_kib).collect();
        assert_eq!(seen, [Some(11), Some(71), None, Some(6)]);
        assert_eq!(p.points().next().unwrap().all.cpu_percent, None);
        assert_eq!(p.peaks.all.memory.pss_kib, Some(71));
        assert_eq!(p.peaks.below.cpu_percent, Some(90.0));
    }

    #[test]
    fn histories_are_bounded_and_say_what_they_left_out() {
        let mut programs = Programs::default();
        let start = Instant::now();
        let tree = [process(1, true, Some(1), None)];
        for i in 0..MAX_POINTS as u64 + 10 {
            let at = start + Duration::from_secs(2 * i);
            programs.record(at, [(task(1), "server", &tree[..])].into_iter());
        }
        let p = &programs.list()[0];
        assert_eq!((p.points().len(), p.dropped), (MAX_POINTS, 10));

        // Ended ones go first when the samples together are too many.
        programs.record(
            start + Duration::from_secs(9000),
            [(task(2), "test", &tree[..])].into_iter(),
        );
        programs.settle(start, |id| id == task(1));
        programs.bound(100 * size_of::<Point>());
        assert_eq!(programs.list().len(), 1);
        assert_eq!(programs.list()[0].points().len(), 100);

        // Only the latest ended programs are kept.
        for n in 10..30 {
            let at = start + Duration::from_secs(9000 + n);
            programs.record(at, [(task(n), "test", &tree[..])].into_iter());
            assert!(programs.settle(at, |id| id == task(1)));
        }
        let kept: Vec<_> = programs.list().iter().map(|p| p.id).collect();
        assert_eq!(kept.len(), 1 + MAX_ENDED);
        assert_eq!((kept[0], kept[1]), (task(1), task(22)));
        assert!(programs.list()[1].processes.is_empty(), "it ended");
        programs.clear_ended();
        assert_eq!(programs.list().len(), 1);
    }

    #[test]
    fn a_time_without_samples_is_a_gap() {
        let at = Instant::now();
        let point = |secs| Point {
            at: at + Duration::from_secs(secs),
            all: Figures::default(),
            below: Figures::default(),
        };
        let every = Duration::from_secs(2);
        assert!(!is_gap(&point(0), &point(3), every));
        assert!(is_gap(&point(0), &point(6), every));
    }
}
