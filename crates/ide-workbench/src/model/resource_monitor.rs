//! The Resources tool window (Phase 3 030, ADR 0087): what Sorite and the
//! processes it started use, by owner, with the owner's controls.
//!
//! The core samples only while the window is shown (or the person asked
//! for sampling while hidden), so the model tells it whenever the window
//! shows or hides, and reads the core's view only after an
//! `Invalidation::Resources` (or an action) marked it stale. A measure the
//! system does not give reads *unavailable*, never zero.

use std::collections::BTreeSet;
use std::time::Instant;

use ide_core::Ide;
use ide_core::languages::profiling::ProfileKind;
use ide_core::profiling::ProfileId;
use ide_core::program_history::ProgramId;
use ide_core::resource_monitor::{
    DiskUse, Memory, MemoryMeasure, MonitorCost, ResourceAction, ResourceKind, ResourceRow,
    ResourceView, Sampling,
};

use super::program_monitor::{LaunchView, ProgramView};

/// What a missing measure reads.
pub const UNAVAILABLE: &str = "unavailable";

/// The window's state over the core's monitor.
#[derive(Debug, Default)]
pub struct Monitor {
    /// The core's view as last read.
    pub view: Option<ResourceView>,
    /// Whether the core was told the window shows.
    pub visible: bool,
    stale: bool,
    /// Rows whose facts are unfolded, by row id (bounded by the rows
    /// listed: ids no longer listed are dropped on each read).
    pub expanded: BTreeSet<String>,
    /// The tasks and debug sessions measured, the latest first (P4-037A).
    pub programs: Vec<ProgramView>,
    /// The program whose charts are shown.
    pub open_program: Option<ProgramId>,
    /// How the program was started, while that is unfolded for it.
    pub launch: Option<(ProgramId, LaunchView)>,
    /// The variables it inherited are listed too.
    pub show_inherited: bool,
    /// The latest program seen: a newer one opens by itself.
    newest: Option<ProgramId>,
    /// The last refusal or failure, shown until the next action.
    pub error: Option<String>,
    /// Reads of the core's view (tests: none while hidden).
    pub reads: u64,
}

impl Monitor {
    /// A new sample arrived: read again when next shown.
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Once per frame: tell the core whether the window shows, and read
    /// its view when shown and something changed.
    pub fn follow(&mut self, ide: &mut Ide, shown: bool) {
        if shown != self.visible {
            self.visible = shown;
            ide.set_resource_monitor_visible(shown);
            self.stale = true;
        }
        if shown && self.stale {
            self.stale = false;
            self.read(ide);
        }
    }

    fn read(&mut self, ide: &Ide) {
        let view = ide.resource_view();
        let ids: BTreeSet<&str> = view
            .sample
            .iter()
            .flat_map(|s| s.rows.iter())
            .chain(view.in_process.iter())
            .map(|r| r.id.as_str())
            .collect();
        self.expanded.retain(|id| ids.contains(id.as_str()));
        self.view = Some(view);
        self.programs = super::program_monitor::programs(ide, Instant::now());
        let newest = self.programs.first().map(|p| p.id);
        if newest != self.newest {
            self.newest = newest;
            self.open_program = newest;
        }
        self.reads += 1;
    }

    /// Show or fold a program's charts.
    pub fn toggle_program(&mut self, id: ProgramId) {
        self.open_program = (self.open_program != Some(id)).then_some(id);
    }

    /// Show one program's charts, for a link from its output or debugger.
    pub fn show_program(&mut self, id: ProgramId) {
        self.open_program = Some(id);
        if self.programs.iter().all(|p| p.id != id) {
            // Not measured yet: it is the latest one when it is.
            self.newest = Some(id);
        }
    }

    /// Show or fold how a program was started.
    pub fn toggle_launch(&mut self, ide: &Ide, id: ProgramId) {
        self.show_inherited = false;
        self.launch = match &self.launch {
            Some((shown, _)) if *shown == id => None,
            _ => super::program_monitor::launch(ide, id).map(|l| (id, l)),
        };
    }

    /// Record what a process of a running program does from now on.
    pub fn record(&mut self, ide: &mut Ide, id: ProgramId, pid: u32, kind: ProfileKind) {
        self.error = ide.record_process(id, pid, kind).err();
        self.stale = true;
    }

    /// End a recording; the program goes on. True when its profile is on
    /// its way.
    pub fn stop_recording(&mut self, ide: &mut Ide, id: ProfileId) -> bool {
        self.error = ide.stop_profile(id).err();
        self.stale = true;
        self.error.is_none()
    }

    /// Forget the programs that ended.
    pub fn clear_ended(&mut self, ide: &mut Ide) {
        ide.clear_ended_programs();
        self.stale = true;
    }

    /// Sample now.
    pub fn refresh(&mut self, ide: &mut Ide) {
        self.error = None;
        ide.refresh_resources();
        self.stale = true;
    }

    /// Carry out a row's action through its owner; a refusal is kept.
    pub fn act(&mut self, ide: &mut Ide, action: &ResourceAction) {
        self.error = ide.resource_action(action).err();
        ide.refresh_resources();
        self.stale = true;
    }

    /// Turn sampling while hidden on or off.
    pub fn sample_when_hidden(&mut self, ide: &mut Ide, on: bool) {
        self.error = ide.set_resource_sampling_when_hidden(on).err();
        self.stale = true;
    }

    pub fn toggle(&mut self, id: &str) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
    }
}

/// Rows grouped by kind, in the core's kind order, with the group title.
pub fn groups(rows: &[ResourceRow]) -> Vec<(ResourceKind, &'static str, Vec<&ResourceRow>)> {
    let mut kinds: Vec<ResourceKind> = rows.iter().map(|r| r.kind).collect();
    kinds.sort();
    kinds.dedup();
    kinds
        .into_iter()
        .map(|k| (k, k.title(), rows.iter().filter(|r| r.kind == k).collect()))
        .collect()
}

/// KiB as the window shows it (`unavailable` when the system gave none).
pub fn kib_text(kib: Option<u64>) -> String {
    match kib {
        None => UNAVAILABLE.into(),
        Some(k) if k < 1024 => format!("{k} KiB"),
        Some(k) if k < 1024 * 1024 => format!("{:.1} MiB", k as f64 / 1024.0),
        Some(k) => format!("{:.2} GiB", k as f64 / (1024.0 * 1024.0)),
    }
}

/// Bytes on disk, likewise.
pub fn bytes_text(bytes: Option<u64>) -> String {
    kib_text(bytes.map(|b| b.div_ceil(1024)))
}

/// CPU in percent of one CPU (`unavailable` on the first sample or where
/// the system gives none).
pub fn cpu_text(cpu: Option<f64>) -> String {
    cpu.map_or_else(|| UNAVAILABLE.into(), |c| format!("{c:.1}%"))
}

/// A row's measures, for its accessible name and its cells: CPU, then the
/// platform's memory measures in the core's order, each under the name of
/// what it is (a Windows working set or a macOS footprint is never called
/// PSS). A measure that does not sum shows only where the core gives it
/// (rows of one process).
pub fn measures(
    cpu: Option<f64>,
    m: &Memory,
    shown: &[MemoryMeasure],
) -> Vec<(&'static str, String)> {
    let mut out = vec![("CPU", cpu_text(cpu))];
    for &k in shown {
        let v = m.get(k);
        if k.sums() || v.is_some() {
            out.push((k.label(), kib_text(v)));
        }
    }
    out
}

/// A row's measures as one line under its name: CPU, memory, threads.
pub fn measures_line(r: &ResourceRow, shown: &[MemoryMeasure]) -> String {
    let mut parts: Vec<String> = measures(r.cpu_percent, &r.memory, shown)
        .into_iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect();
    if let Some(t) = r.threads {
        parts.push(threads_text(t));
    }
    parts.join(" · ")
}

fn threads_text(t: u64) -> String {
    if t == 1 {
        "1 thread".into()
    } else {
        format!("{t} threads")
    }
}

/// A row read as one line (its accessible name).
pub fn row_text(r: &ResourceRow, shown: &[MemoryMeasure]) -> String {
    let mut parts = vec![r.label.clone()];
    if r.processes > 0 {
        parts.push(match r.processes {
            1 => "1 process".into(),
            n => format!("{n} processes"),
        });
    }
    if let Some(t) = r.threads {
        parts.push(threads_text(t));
    }
    if r.processes > 0 {
        parts.extend(
            measures(r.cpu_percent, &r.memory, shown)
                .into_iter()
                .map(|(k, v)| format!("{k} {v}")),
        );
    }
    parts.join(", ")
}

/// Whether sampling runs, and why.
pub fn sampling_text(s: Sampling) -> &'static str {
    match s {
        Sampling::Off => "Not sampling",
        Sampling::Visible => "Sampling every 2 s while this window is shown",
        Sampling::WhenHidden => "Sampling every 2 s, also while hidden",
    }
}

/// What the last sample cost (the monitor's own overhead).
pub fn cost_text(c: &MonitorCost) -> String {
    let cpu = c.cpu_ms.map_or_else(
        || format!("CPU {UNAVAILABLE}"),
        |ms| format!("{ms} ms CPU in total"),
    );
    format!(
        "Last sample {:.1} ms, {} processes read; {} samples, {cpu}",
        c.last_sample.as_secs_f64() * 1000.0,
        c.processes_read,
        c.samples
    )
}

/// One managed store's disk use.
pub fn disk_text(d: &DiskUse) -> String {
    let size = bytes_text(d.bytes);
    if d.complete || d.bytes.is_none() {
        format!("{}: {size}", d.label)
    } else {
        format!("{}: at least {size} (stopped counting)", d.label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, kind: ResourceKind, processes: usize) -> ResourceRow {
        ResourceRow {
            extensions: Vec::new(),
            members: Vec::new(),
            id: id.into(),
            kind,
            label: id.into(),
            detail: String::new(),
            pids: Vec::new(),
            processes,
            threads: None,
            cpu_percent: None,
            memory: Memory::default(),
            facts: Vec::new(),
            actions: Vec::new(),
        }
    }

    #[test]
    fn missing_measures_read_unavailable_never_zero() {
        assert_eq!(kib_text(None), "unavailable");
        assert_eq!(cpu_text(None), "unavailable");
        assert_eq!(kib_text(Some(0)), "0 KiB");
        assert_eq!(kib_text(Some(2048)), "2.0 MiB");
        assert_eq!(kib_text(Some(3 * 1024 * 1024)), "3.00 GiB");
        assert_eq!(bytes_text(Some(1)), "1 KiB");
        assert_eq!(cpu_text(Some(12.345)), "12.3%");
    }

    const LINUX: &[MemoryMeasure] = &[
        MemoryMeasure::Pss,
        MemoryMeasure::Private,
        MemoryMeasure::Rss,
    ];

    #[test]
    fn rss_is_shown_only_when_the_core_gives_it() {
        let shared = Memory {
            pss_kib: Some(1024),
            ..Memory::default()
        };
        let m = measures(Some(1.0), &shared, LINUX);
        assert_eq!(m.len(), 3);
        assert_eq!(m[2], ("Private", "unavailable".into()));
        let one = Memory {
            rss_kib: Some(4096),
            ..shared
        };
        assert_eq!(measures(None, &one, LINUX)[3], ("RSS", "4.0 MiB".into()));
    }

    #[test]
    fn other_platforms_name_their_own_measures_never_pss() {
        let windows = [MemoryMeasure::PrivateCommit, MemoryMeasure::WorkingSet];
        let m = Memory {
            private_commit_kib: Some(2048),
            working_set_kib: Some(4096),
            ..Memory::default()
        };
        let shown = measures(None, &m, &windows);
        assert_eq!(shown[1], ("Private commit", "2.0 MiB".into()));
        assert_eq!(shown[2], ("Working set", "4.0 MiB".into()));
        // A sum of several processes has no working set: left out, not 0.
        let sum = Memory {
            working_set_kib: None,
            ..m
        };
        assert_eq!(measures(None, &sum, &windows).len(), 2);
        let mac = [MemoryMeasure::PhysFootprint, MemoryMeasure::Rss];
        let none = measures(None, &Memory::default(), &mac);
        assert_eq!(none.len(), 1, "no footprint or RSS given: none shown");
        assert!(
            measures(None, &m, &windows)
                .iter()
                .all(|(k, _)| *k != "PSS")
        );
    }

    #[test]
    fn rows_group_by_kind_in_the_cores_order() {
        let rows = [
            row("t", ResourceKind::Terminal, 1),
            row("s", ResourceKind::Sorite, 1),
            row("l1", ResourceKind::LanguageService, 1),
            row("l2", ResourceKind::LanguageService, 2),
        ];
        let g = groups(&rows);
        let kinds: Vec<_> = g.iter().map(|(k, _, _)| *k).collect();
        assert_eq!(
            kinds,
            [
                ResourceKind::Sorite,
                ResourceKind::LanguageService,
                ResourceKind::Terminal
            ]
        );
        assert_eq!(g[1].1, "Language services");
        assert_eq!(g[1].2.len(), 2);
    }

    #[test]
    fn a_row_reads_as_one_line() {
        let mut r = row("rust-analyzer", ResourceKind::LanguageService, 2);
        r.threads = Some(9);
        r.cpu_percent = Some(3.0);
        r.memory.pss_kib = Some(10 * 1024);
        assert_eq!(
            row_text(&r, LINUX),
            "rust-analyzer, 2 processes, 9 threads, CPU 3.0%, PSS 10.0 MiB, Private unavailable"
        );
        assert_eq!(
            measures_line(&r, LINUX),
            "CPU 3.0% · PSS 10.0 MiB · Private unavailable · 9 threads"
        );
        r.threads = Some(1);
        assert!(row_text(&r, LINUX).contains("1 thread,"));
        // In-process work has no processes and no measures of its own.
        assert_eq!(
            row_text(&row("Git status", ResourceKind::VersionControl, 0), LINUX),
            "Git status"
        );
    }

    #[test]
    fn cost_and_disk_say_what_they_measured() {
        let c = MonitorCost {
            last_sample: std::time::Duration::from_micros(2500),
            cpu_ms: Some(40),
            samples: 7,
            processes_read: 12,
        };
        assert_eq!(
            cost_text(&c),
            "Last sample 2.5 ms, 12 processes read; 7 samples, 40 ms CPU in total"
        );
        let d = DiskUse {
            label: "Managed toolchains".into(),
            path: "/x".into(),
            bytes: Some(2048),
            complete: false,
        };
        assert_eq!(
            disk_text(&d),
            "Managed toolchains: at least 2 KiB (stopped counting)"
        );
    }
}
