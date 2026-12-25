//! The programs section of the Resources window (P4-037A): what each task
//! and debug session has used over time, from the core's histories. Words
//! and chart points only; the core decides what is measured.

use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::launch_record::{LaunchRecord, LaunchVariable, VariableSource};
use ide_core::profiling::ProfileId;
use ide_core::program_history::{Figures, Point, ProgramHistory, ProgramId, is_gap};
use ide_core::resource_monitor::{MemoryMeasure, ProcessFigure, ResourceAction, SAMPLE_INTERVAL};
use ide_core::tasks::TaskId;

use super::resource_monitor::{cpu_text, kib_text, measures};

/// The shortest time a chart spans, so that a first few samples do not look
/// like a long run.
const SHORTEST: Duration = Duration::from_secs(20);

/// One series over time.
#[derive(Debug, Clone)]
pub struct Timeline {
    /// `CPU: 12.0% now, highest 95.0%`.
    pub text: String,
    /// The value at the top; the bottom is zero.
    pub top: f64,
    /// Where each sample is from the left (0) to the right (1), and its
    /// value. `None` breaks the line: nothing was measured there.
    pub points: Vec<(f32, Option<f64>)>,
    /// How a value reads.
    pub amount: fn(f64) -> String,
}

/// One program as the window shows it.
#[derive(Debug, Clone)]
pub struct ProgramView {
    pub id: ProgramId,
    pub label: String,
    /// `running for 1 min 20 s`, `ended: exit code 1`.
    pub state: String,
    pub ended: bool,
    pub charts: Vec<Timeline>,
    /// `2 processes, 14 threads (highest 20)`.
    pub counts: Option<String>,
    /// Each process, the one Sorite started first.
    pub processes: Vec<String>,
    /// What the figures do and do not cover.
    pub notes: Vec<String>,
    /// Ends it, through its owner; `None` once it ended.
    pub stop: Option<ResourceAction>,
    /// The task that runs it again, once it ended.
    pub again: Option<TaskId>,
    /// Its processes that can be recorded while they run.
    pub record: Vec<Recordable>,
    /// The recording in progress.
    pub recording: Option<ProfileId>,
}

/// A process a profiler can record without restarting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recordable {
    pub pid: u32,
    /// `java, process 4321`.
    pub name: String,
}

/// How a program was started, as the window lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchView {
    /// `Program`, `Arguments`, `Folder`, each with its lines.
    pub parts: Vec<(&'static str, Vec<String>)>,
    /// The variables by where they came from: `PORT = 80`.
    pub variables: Vec<(&'static str, Vec<String>)>,
    /// Those Sorite only passed on.
    pub inherited: Vec<String>,
    pub notes: Vec<String>,
}

/// How a hidden value reads.
const HIDDEN: &str = "••••••";

/// How `id` was started; `None` when Sorite did not start it.
pub fn launch(ide: &Ide, id: ProgramId) -> Option<LaunchView> {
    let (record, debugged) = match id {
        ProgramId::Task(run) => (ide.task_launch(run)?, false),
        ProgramId::Debug(session) => (ide.debug_launch(session)?, true),
    };
    Some(launch_view(&record, debugged))
}

fn launch_view(r: &LaunchRecord, debugged: bool) -> LaunchView {
    let line = |v: &LaunchVariable| {
        let value = v.value.as_deref().unwrap_or(HIDDEN);
        format!("{} = {value}", v.name)
    };
    let of = |source: VariableSource| -> Vec<String> {
        (r.env.iter())
            .filter(|v| v.source == source)
            .map(line)
            .collect()
    };
    let mut parts = vec![("Program", vec![r.program.display().to_string()])];
    if !r.args.is_empty() {
        parts.push(("Arguments", r.args.clone()));
    }
    parts.push(("Folder", vec![r.cwd.display().to_string()]));
    let variables = [
        ("Variables of this run", VariableSource::Run),
        ("Variables of the project", VariableSource::Project),
        ("Variables for the chosen tools", VariableSource::Tools),
        (
            "Variables of the build tool's command",
            VariableSource::Command,
        ),
    ]
    .into_iter()
    .map(|(title, source)| (title, of(source)))
    .filter(|(_, lines)| !lines.is_empty())
    .collect();
    let mut notes = Vec::new();
    if debugged {
        notes.push(
            "The debugger starts the program and passes on its own variables too, which are not listed.".to_owned(),
        );
    }
    if r.left_out > 0 {
        notes.push(format!(
            "{} more arguments and variables are not listed.",
            r.left_out
        ));
    }
    notes.push(
        "Values at the start: the program may have changed its variables since. Editing the configuration affects its next start.".to_owned(),
    );
    LaunchView {
        parts,
        variables,
        inherited: of(VariableSource::Inherited),
        notes,
    }
}

/// Every program, the latest first.
pub fn programs(ide: &Ide, now: Instant) -> Vec<ProgramView> {
    (ide.program_histories().iter().rev())
        .map(|p| {
            let (state, attached) = match p.id {
                ProgramId::Task(run) => (
                    ide.task_run(run)
                        .map(|r| super::tasks::state_text(&r.state)),
                    false,
                ),
                ProgramId::Debug(id) => {
                    let sessions = ide.debug_sessions();
                    let session = sessions.iter().find(|s| s.id == id);
                    (
                        session.map(|s| super::debug::session_text(&s.state, None, None)),
                        session.is_some_and(|s| s.attached),
                    )
                }
            };
            let mut view = program(p, state, attached, MemoryMeasure::for_platform(), now);
            if let (true, ProgramId::Task(run)) = (view.ended, p.id) {
                view.again = (ide.task_run(run))
                    .map(|r| r.task)
                    .filter(|task| ide.task_config(task).is_some());
            }
            view.recording = ide.recording_of(p.id);
            view.record = (ide.recordable_processes(p.id).into_iter())
                .map(|(pid, name)| Recordable {
                    pid,
                    name: format!("{name}, process {pid}"),
                })
                .collect();
            if ide.profiled_only_from_start(p.id) {
                view.notes.push(
                    "This program can't be recorded while it runs. Start it with a profile configuration instead.".to_owned(),
                );
            }
            view
        })
        .collect()
}

/// `1 min 20 s`.
pub fn elapsed_text(time: Duration) -> String {
    let s = time.as_secs();
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

fn program(
    p: &ProgramHistory,
    state: Option<String>,
    attached: bool,
    platform: &[MemoryMeasure],
    now: Instant,
) -> ProgramView {
    let debugged = matches!(p.id, ProgramId::Debug(_));
    let state = state.unwrap_or_else(|| "no longer listed".into());
    let first = p.points().next().map(|p| p.at);
    let watched = first.map(|at| p.ended.unwrap_or(now).saturating_duration_since(at));
    let state = match watched {
        Some(time) if p.ended.is_none() => {
            format!("{state}, watched for {}", elapsed_text(time))
        }
        _ => state,
    };
    let mut notes = Vec::new();
    let mut charts = Vec::new();
    let mut counts = None;
    let program_seen = !debugged || p.peaks.below.processes > 0;
    if attached {
        notes.push(
            "This program was already running when the debugger attached, so its CPU and memory are not measured here.".to_owned(),
        );
    } else if !program_seen {
        notes.push("Only the debugger is running so far.".to_owned());
    } else {
        // The debugger is not the program: only what it started counts.
        let cpu: fn(&Point) -> Figures = if debugged && p.peaks.below.cpu_percent.is_some() {
            |p| p.below
        } else {
            |p| p.all
        };
        let cpu_name = if debugged && p.peaks.below.cpu_percent.is_none() {
            "CPU with the debugger"
        } else {
            "CPU"
        };
        charts.push(timeline(p, cpu_name, cpu_amount, |p| cpu(p).cpu_percent));

        let (last, peak) = if debugged {
            (p.last().map(|l| &l.below), &p.peaks.below)
        } else {
            (p.last().map(|l| &l.all), &p.peaks.all)
        };
        counts = last.map(|last| counts_text(last, peak));

        // The first measure that adds up over all its processes; where the
        // system has none (macOS), the one process below the command.
        let peak = if debugged {
            &p.peaks.below.memory
        } else {
            &p.peaks.all.memory
        };
        let summed = platform
            .iter()
            .find(|m| m.sums() && peak.get(**m).is_some());
        let shown = summed.map(|m| (*m, debugged)).or_else(|| {
            let one = |of: &Figures, below| {
                platform
                    .iter()
                    .find(|m| of.memory.get(**m).is_some())
                    .map(|m| (*m, below))
            };
            one(&p.peaks.below, true)
                .or_else(|| (!debugged).then(|| one(&p.peaks.all, false)).flatten())
        });
        match shown {
            Some((measure, below)) => {
                let name = format!("Memory ({})", measure.label());
                charts.push(timeline(p, &name, memory_amount, |p| {
                    let of = if below { &p.below } else { &p.all };
                    of.memory.get(measure).map(|kib| kib as f64)
                }));
                if !measure.sums() {
                    notes.push(format!(
                        "{} is given for one process at a time: a time with several has no memory figure.",
                        measure.label()
                    ));
                }
            }
            None => notes.push("The system gives no memory figure for it.".to_owned()),
        }
    }
    if debugged
        && !attached
        && let Some(debugger) = p.processes.first().filter(|d| d.started_by_sorite)
    {
        notes.push(format!(
            "The debugger itself is not counted: {}.",
            process_text(debugger, platform)
        ));
    }
    if p.dropped > 0 {
        notes.push(format!(
            "The first {} samples were left out: a program keeps its latest ones only.",
            p.dropped
        ));
    }
    ProgramView {
        id: p.id,
        label: p.label.clone(),
        state,
        ended: p.ended.is_some(),
        charts,
        counts,
        processes: (p.processes.iter())
            .filter(|m| !(debugged && m.started_by_sorite))
            .map(|m| process_text(m, platform))
            .collect(),
        notes,
        stop: p.ended.is_none().then_some(match p.id {
            ProgramId::Task(run) => ResourceAction::CancelTask(run),
            ProgramId::Debug(id) => ResourceAction::StopDebugSession(id),
        }),
        record: Vec::new(),
        recording: None,
        again: None,
    }
}

fn cpu_amount(percent: f64) -> String {
    cpu_text(Some(percent))
}

fn memory_amount(kib: f64) -> String {
    kib_text(Some(kib as u64))
}

/// `shop-api (4711): CPU 3.0% · PSS 41.0 MiB · Private 38.0 MiB`.
fn process_text(p: &ProcessFigure, platform: &[MemoryMeasure]) -> String {
    let figures: Vec<String> = measures(p.cpu_percent, &p.memory, platform)
        .into_iter()
        .map(|(name, value)| format!("{name} {value}"))
        .collect();
    format!("{} ({}): {}", p.name, p.pid, figures.join(" · "))
}

fn timeline(
    p: &ProgramHistory,
    name: &str,
    amount: fn(f64) -> String,
    value: impl Fn(&Point) -> Option<f64>,
) -> Timeline {
    let (Some(first), Some(last)) = (p.points().next(), p.last()) else {
        return Timeline {
            text: format!("{name}: nothing measured yet"),
            top: 1.0,
            points: Vec::new(),
            amount,
        };
    };
    let span = (last.at.saturating_duration_since(first.at))
        .max(SHORTEST)
        .as_secs_f32();
    // The latest sample is at the right.
    let x = |at: Instant| 1.0 - last.at.saturating_duration_since(at).as_secs_f32() / span;
    let mut points: Vec<(f32, Option<f64>)> = Vec::with_capacity(p.points().len());
    let mut before: Option<&Point> = None;
    let mut high: Option<f64> = None;
    for point in p.points() {
        if before.is_some_and(|b| is_gap(b, point, SAMPLE_INTERVAL)) {
            points.push((x(point.at), None));
        }
        let v = value(point);
        high = match (high, v) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        points.push((x(point.at), v));
        before = Some(point);
    }
    let text = match (value(last), high) {
        (_, None) => format!("{name}: not measured yet"),
        (now, Some(high)) if p.ended.is_none() => format!(
            "{name}: {} now, highest {}",
            now.map_or_else(|| "unavailable".to_owned(), amount),
            amount(high)
        ),
        (_, Some(high)) => format!("{name}: highest {}", amount(high)),
    };
    Timeline {
        text,
        // Some room above the line.
        top: (high.unwrap_or(0.0) * 1.2).max(1.0),
        points,
        amount,
    }
}

fn counts_text(now: &Figures, peak: &Figures) -> String {
    let count = |n: u64, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    let mut text = count(now.processes.into(), "process", "processes");
    match (now.threads, peak.threads) {
        (Some(threads), Some(high)) => {
            text += &format!(", {} (highest {high})", count(threads, "thread", "threads"));
        }
        (Some(threads), None) => text += &format!(", {}", count(threads, "thread", "threads")),
        // Not given here (Windows), or not for every process.
        (None, _) => {}
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::program_history::figures;
    use ide_core::resource_monitor::Memory;
    use ide_core::tasks::RunId;

    const LINUX: &[MemoryMeasure] = &[MemoryMeasure::Pss, MemoryMeasure::Private];
    const MACOS: &[MemoryMeasure] = &[MemoryMeasure::PhysFootprint, MemoryMeasure::Rss];

    fn process(pid: u32, root: bool, memory: Memory, cpu: Option<f64>) -> ProcessFigure {
        ProcessFigure {
            pid,
            parent: None,
            name: if root { "launcher" } else { "shop" }.into(),
            started_by_sorite: root,
            threads: Some(1),
            cpu_percent: cpu,
            memory,
        }
    }

    fn pss(mib: u64) -> Memory {
        Memory {
            pss_kib: Some(mib * 1024),
            ..Memory::default()
        }
    }

    /// A history with a sample at each of `at` (seconds).
    fn history(
        id: ProgramId,
        start: Instant,
        at: &[u64],
        tree: &[ProcessFigure],
    ) -> ProgramHistory {
        let mut h = ProgramHistory::new(id, "shop");
        for s in at {
            h.add(
                Point {
                    at: start + Duration::from_secs(*s),
                    all: figures(tree.iter()),
                    below: figures(tree.iter().filter(|p| !p.started_by_sorite)),
                },
                tree,
            );
        }
        h
    }

    #[test]
    fn a_task_counts_everything_it_started_and_a_gap_breaks_the_line() {
        let start = Instant::now();
        let tree = [
            process(1, true, pss(10), Some(1.0)),
            process(2, false, pss(30), Some(50.0)),
        ];
        let h = history(ProgramId::Task(RunId(1)), start, &[0, 2, 40], &tree);
        let v = program(
            &h,
            Some("running".into()),
            false,
            LINUX,
            start + Duration::from_secs(80),
        );
        assert_eq!(v.state, "running, watched for 1 min 20 s");
        assert_eq!(v.charts[0].text, "CPU: 51.0% now, highest 51.0%");
        assert_eq!(
            v.charts[1].text,
            "Memory (PSS): 40.0 MiB now, highest 40.0 MiB"
        );
        let points = &v.charts[1].points;
        assert_eq!(points.len(), 4);
        assert_eq!(points[2].1, None, "nothing was measured for 38 s");
        assert_eq!((points[0].0, points[3].0), (0.0, 1.0));
        assert_eq!(
            v.counts.as_deref(),
            Some("2 processes, 2 threads (highest 2)")
        );
        assert_eq!(v.processes.len(), 2);
        assert!(v.processes[0].starts_with("launcher (1): CPU 1.0% · PSS 10.0 MiB"));
        assert!(v.notes.is_empty(), "{:?}", v.notes);
    }

    #[test]
    fn a_debugger_is_not_counted_as_the_program() {
        let start = Instant::now();
        let id = ProgramId::Debug(3);
        let tree = [
            process(1, true, pss(100), Some(9.0)),
            process(2, false, pss(30), Some(5.0)),
        ];
        let running = || Some("Running".to_owned());
        let v = program(
            &history(id, start, &[0], &tree),
            running(),
            false,
            LINUX,
            start,
        );
        assert!(v.charts[0].text.starts_with("CPU: 5.0% now"));
        assert!(v.charts[1].text.starts_with("Memory (PSS): 30.0 MiB now"));
        assert_eq!(v.counts.as_deref(), Some("1 process, 1 thread (highest 1)"));
        assert_eq!(v.processes.len(), 1);
        assert!(
            v.notes[0].contains("not counted: launcher (1)"),
            "{:?}",
            v.notes
        );

        // Windows gives the CPU of the tree only: said, not guessed.
        let whole = [
            process(1, true, pss(100), None),
            process(2, false, pss(30), None),
        ];
        let v = program(
            &history(id, start, &[0], &whole),
            running(),
            false,
            LINUX,
            start,
        );
        assert_eq!(v.charts[0].text, "CPU with the debugger: not measured yet");

        // Nothing below the debugger yet, or a program it only joined.
        let alone = history(id, start, &[0], &tree[..1]);
        let v = program(&alone, running(), false, LINUX, start);
        assert!(v.charts.is_empty() && v.notes[0].contains("Only the debugger"));
        let v = program(&alone, running(), true, LINUX, start);
        assert!(v.charts.is_empty() && v.notes[0].contains("already running"));
    }

    #[test]
    fn how_a_program_was_started_is_listed_by_where_it_came_from() {
        let var = |name: &str, value: Option<&str>, source| LaunchVariable {
            name: name.into(),
            value: value.map(str::to_owned),
            source,
        };
        let mut record = LaunchRecord {
            program: "node".into(),
            args: vec!["server.js".into()],
            cwd: "shop".into(),
            env: vec![
                var("PORT", Some("80"), VariableSource::Run),
                var("TOKEN", None, VariableSource::Project),
                var("LANG", Some("C"), VariableSource::Inherited),
            ],
            left_out: 0,
        };
        let v = launch_view(&record, false);
        assert_eq!(v.parts[1], ("Arguments", vec!["server.js".to_owned()]));
        assert_eq!(
            v.variables,
            [
                ("Variables of this run", vec!["PORT = 80".to_owned()]),
                (
                    "Variables of the project",
                    vec!["TOKEN = ••••••".to_owned()]
                ),
            ]
        );
        assert_eq!(v.inherited, ["LANG = C"]);
        assert_eq!(v.notes.len(), 1);
        record.args.clear();
        record.left_out = 3;
        let v = launch_view(&record, true);
        assert_eq!(v.parts.len(), 2, "no empty heading");
        assert!(v.notes[0].contains("debugger") && v.notes[1].starts_with("3 more"));
    }

    #[test]
    fn memory_that_does_not_add_up_is_shown_for_one_process_only() {
        let start = Instant::now();
        let footprint = |mib: u64| Memory {
            phys_footprint_kib: Some(mib * 1024),
            ..Memory::default()
        };
        let tree = [
            process(1, true, footprint(10), None),
            process(2, false, footprint(30), None),
        ];
        let h = history(ProgramId::Task(RunId(1)), start, &[0], &tree);
        let v = program(&h, None, false, MACOS, start);
        assert!(
            v.charts[1].text.contains("30.0 MiB now"),
            "{}",
            v.charts[1].text
        );
        assert!(v.notes.iter().any(|n| n.contains("one process at a time")));
        assert_eq!(
            elapsed_text(Duration::from_secs(3 * 3600 + 125)),
            "3 h 2 min"
        );
    }
}
