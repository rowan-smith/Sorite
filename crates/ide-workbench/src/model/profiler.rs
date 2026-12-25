//! The Profiler tool window (Phase 3 031): profiles of run configurations
//! and imported captures, each as hotspots and a flame graph, profile and
//! benchmark comparisons, and the frames' places in the workspace.
//!
//! The core starts and reads profiles; this model lists them after an
//! `Invalidation::Profiling`, keeps the selected profile's read data (an
//! `Arc`, never copied), and lays out the flame graph in the window's
//! coordinates. A frame the profiler could not name reads `[unknown]`; a
//! profile cut by a bound says it is incomplete.
//!
//! P4-025: allocation profiles (bytes), threads and the runtime timeline,
//! profiles kept by name between sessions (listed when the window is
//! first shown, read when opened), and comparison notes.

use std::sync::Arc;

use ide_core::Ide;
use ide_core::profiling::{
    BenchmarkEntry, BenchmarkId, ProfileEntry, ProfileId, ProfileSource, ProfileState,
};
use ide_profiling::bench::BenchDelta;
use ide_profiling::{FlameRect, FrameDelta, Hotspot, Profile, RuntimeEvent};

/// Hotspots listed for a profile.
pub const MAX_HOTSPOTS: usize = 200;

/// Flame rectangles narrower than this share of the total are left out.
pub const FLAME_MIN_FRACTION: f64 = 0.001;

/// What the window shows for the selected profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Hotspots,
    Flame,
    /// Threads and the runtime timeline (P4-025).
    Runtime,
    Compare,
    Benchmarks,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Hotspots,
        Tab::Flame,
        Tab::Runtime,
        Tab::Compare,
        Tab::Benchmarks,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Hotspots => "Hotspots",
            Tab::Flame => "Flame Graph",
            Tab::Runtime => "Threads and Timeline",
            Tab::Compare => "Compare",
            Tab::Benchmarks => "Benchmarks",
        }
    }
}

/// The selected profile's read data.
#[derive(Debug, Clone)]
pub struct Selected {
    pub id: ProfileId,
    pub profile: Arc<Profile>,
    pub hotspots: Vec<Hotspot>,
    pub flame: Vec<FlameRect>,
    /// Rectangles were left out (too many).
    pub flame_cut: bool,
}

/// The window's state over the core's profiles and benchmarks.
#[derive(Debug, Default)]
pub struct ProfilerView {
    /// Newest first.
    pub profiles: Vec<ProfileEntry>,
    pub benchmarks: Vec<BenchmarkEntry>,
    pub selected: Option<Selected>,
    pub tab: Tab,
    /// The profile compared with the selected one (as "before").
    pub compare_with: Option<ProfileId>,
    pub comparison: Option<Result<Vec<FrameDelta>, String>>,
    /// What makes the compared profiles hard to compare (P4-025).
    pub comparison_notes: Vec<String>,
    /// The profile being named to keep or rename, and the name typed.
    pub naming: Option<(ProfileId, String)>,
    /// A kept profile opened and still being read: selected once read.
    pub opening: Option<ProfileId>,
    /// Two benchmark runs, before and after, and their comparison.
    pub bench_pair: (Option<BenchmarkId>, Option<BenchmarkId>),
    pub bench_comparison: Option<Result<Vec<BenchDelta>, Vec<String>>>,
    pub error: Option<String>,
    stale: bool,
    visible: bool,
    pub reads: u64,
}

impl ProfilerView {
    pub fn stale(&mut self) {
        self.stale = true;
    }

    pub fn follow(&mut self, ide: &Ide, shown: bool) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        if shown && self.stale {
            self.stale = false;
            self.read(ide);
        }
    }

    fn read(&mut self, ide: &Ide) {
        let mut profiles = ide.performance_profiles();
        profiles.sort_by_key(|p| std::cmp::Reverse(p.id));
        self.profiles = profiles;
        self.benchmarks = ide.benchmarks();
        if let Some(why) = ide.kept_profiles_error() {
            self.error = Some(why.to_owned());
        }
        if let Some(id) = self.opening
            && let Some(p) = self.profiles.iter().find(|p| p.id == id)
            && p.state.is_finished()
        {
            self.opening = None;
            if p.state == ProfileState::Ready {
                self.select(ide, id);
            }
        }
        // Select the newest read profile when none is (or it went away).
        let keep = self
            .selected
            .as_ref()
            .map(|s| s.id)
            .filter(|id| self.profiles.iter().any(|p| p.id == *id))
            .or_else(|| {
                self.profiles
                    .iter()
                    .find(|p| p.state == ProfileState::Ready)
                    .map(|p| p.id)
            });
        match keep {
            Some(id) if self.selected.as_ref().is_none_or(|s| s.id != id) => self.select(ide, id),
            Some(_) => {}
            None => self.selected = None,
        }
        if self
            .compare_with
            .is_some_and(|c| !self.profiles.iter().any(|p| p.id == c))
        {
            self.compare_with = None;
            self.comparison = None;
        }
        self.reads += 1;
    }

    /// Show profile `id` (once read).
    pub fn select(&mut self, ide: &Ide, id: ProfileId) {
        self.selected = ide.performance_profile(id).map(|profile| {
            let hotspots = profile.hotspots(MAX_HOTSPOTS);
            let (flame, flame_cut) = profile.flame(FLAME_MIN_FRACTION);
            Selected {
                id,
                profile,
                hotspots,
                flame,
                flame_cut,
            }
        });
        self.comparison = None;
        self.compare(ide);
    }

    /// Compare the selected profile with `compare_with`.
    pub fn compare(&mut self, ide: &Ide) {
        (self.comparison, self.comparison_notes) = match (self.compare_with, self.selected.as_ref())
        {
            (Some(before), Some(s)) if before != s.id => (
                Some(ide.compare_profiles(before, s.id)),
                ide.profile_comparison_notes(before, s.id),
            ),
            _ => (None, Vec::new()),
        };
    }

    /// Open a profile: select it when read, else read a kept one first.
    pub fn open(&mut self, ide: &mut Ide, id: ProfileId) {
        let state = self.profiles.iter().find(|p| p.id == id).map(|p| &p.state);
        match state {
            Some(ProfileState::Ready) => self.select(ide, id),
            Some(ProfileState::Stored) => {
                self.opening = Some(id);
                self.done(ide.open_kept_profile(id));
            }
            _ => {}
        }
    }

    /// Show `id` as soon as it is read.
    pub fn show_when_read(&mut self, id: ProfileId) {
        self.opening = Some(id);
        self.stale();
    }

    /// Start naming `id` to keep it (or rename it when it is kept).
    pub fn start_naming(&mut self, id: ProfileId) {
        let name = self
            .profiles
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.kept.as_ref().map_or(&p.label, |k| &k.name).clone())
            .unwrap_or_default();
        self.naming = Some((id, name));
    }

    /// Keep or rename the profile being named.
    pub fn finish_naming(&mut self, ide: &mut Ide) {
        let Some((id, name)) = self.naming.take() else {
            return;
        };
        let kept = self.profiles.iter().any(|p| p.id == id && p.kept.is_some());
        let result = if kept {
            ide.rename_kept_profile(id, &name)
        } else {
            ide.keep_profile(id, &name)
        };
        if result.is_err() {
            self.naming = Some((id, name));
        }
        self.done(result);
    }

    pub fn compare_benchmarks(&mut self, ide: &Ide) {
        self.bench_comparison = match self.bench_pair {
            (Some(a), Some(b)) if a != b => Some(ide.compare_benchmarks(a, b)),
            _ => None,
        };
    }

    /// Profile the selected run configuration.
    pub fn profile_selected(&mut self, ide: &mut Ide) {
        let Some(id) = ide
            .selected_run_configuration()
            .map(|e| e.config.id.clone())
        else {
            self.done(Err("no run configuration is selected".into()));
            return;
        };
        self.done(ide.profile_run_configuration(&id).map(drop));
    }

    pub fn stop(&mut self, ide: &mut Ide, id: ProfileId) {
        self.done(ide.stop_profile(id));
    }

    pub fn cancel(&mut self, ide: &mut Ide, id: ProfileId) {
        self.done(ide.cancel_profile(id));
    }

    pub fn delete(&mut self, ide: &mut Ide, id: ProfileId) {
        if self.selected.as_ref().is_some_and(|s| s.id == id) {
            self.selected = None;
        }
        self.done(ide.delete_profile(id));
    }

    pub fn import(&mut self, ide: &mut Ide, path: &std::path::Path) {
        self.done(ide.import_profile(path).map(drop));
    }

    pub fn import_benchmark(&mut self, ide: &mut Ide, path: &std::path::Path) {
        self.done(ide.import_benchmark(path, "").map(drop));
    }

    pub fn export(&mut self, ide: &Ide, id: ProfileId, dest: &std::path::Path) {
        self.error = ide.export_profile(id, dest).err();
    }

    fn done(&mut self, result: Result<(), String>) {
        self.error = result.err();
        self.stale = true;
    }
}

/// A frame's name as shown (`[unknown]` for one the profiler could not
/// name).
pub fn frame_name(p: &Profile, frame: u32) -> String {
    let f = p.frame(frame);
    if f.known && !f.name.is_empty() {
        f.name.clone()
    } else {
        "[unknown]".into()
    }
}

/// A weight as a share of the profile's total.
pub fn share(weight: u64, total: u64) -> String {
    if total == 0 {
        return "–".into();
    }
    format!("{:.1}%", weight as f64 * 100.0 / total as f64)
}

/// A profile's state and summary in one line.
pub fn entry_text(e: &ProfileEntry) -> String {
    let state = match &e.state {
        ProfileState::Running => "running".to_owned(),
        ProfileState::Reading => "reading the capture".to_owned(),
        ProfileState::Failed(why) => format!("failed: {why}"),
        ProfileState::Cancelled => "cancelled".to_owned(),
        ProfileState::Stored => "kept; opens when selected".to_owned(),
        ProfileState::Ready => match &e.summary {
            Some(s) => {
                let mut t = format!(
                    "{} stacks, {} frames, {}",
                    s.stacks,
                    s.frames,
                    weight_text(s.total, s.unit)
                );
                if s.dropped > 0 {
                    t.push_str(&format!(" · incomplete: {} cut by a bound", s.dropped));
                }
                t
            }
            None => "read".to_owned(),
        },
    };
    let from = ide_core::profiling::source_text(&e.source);
    let kind = match e.kind {
        Some(ide_core::languages::profiling::ProfileKind::Allocations) => ", allocations",
        _ => "",
    };
    let kept = match &e.kept {
        Some(k) if !k.saved => ", keeping…",
        Some(_) if !matches!(e.source, ProfileSource::Kept { .. }) => ", kept",
        _ => "",
    };
    format!("{} ({}{kind}, {from}{kept}): {state}", e.label, e.profiler)
}

pub fn benchmark_text(b: &BenchmarkEntry) -> String {
    let state = match &b.state {
        ProfileState::Ready => format!("{} results", b.results),
        ProfileState::Running => "running".into(),
        ProfileState::Reading => "reading the results".into(),
        ProfileState::Failed(why) => format!("failed: {why}"),
        ProfileState::Cancelled => "cancelled".into(),
        ProfileState::Stored => "kept".into(),
    };
    let framework = b.framework.map_or("", |f| f.label());
    format!("{} {framework}: {state}", b.label)
}

/// A benchmark's change in words: faster or slower, and whether noise
/// could explain it.
pub fn delta_text(d: &BenchDelta) -> String {
    let pct = d.change * 100.0;
    let way = if pct < 0.0 { "faster" } else { "slower" };
    let mut s = format!(
        "{}: {} → {} ({:.1}% {way})",
        d.name,
        ns_text(d.before_ns),
        ns_text(d.after_ns),
        pct.abs()
    );
    if d.within_noise {
        s.push_str(", within noise");
    }
    s
}

pub fn ns_text(ns: f64) -> String {
    if ns < 1e3 {
        format!("{ns:.0} ns")
    } else if ns < 1e6 {
        format!("{:.2} µs", ns / 1e3)
    } else if ns < 1e9 {
        format!("{:.2} ms", ns / 1e6)
    } else {
        format!("{:.2} s", ns / 1e9)
    }
}

/// A weight in its unit: bytes as KiB, MiB or GiB, samples and time as
/// written.
pub fn weight_text(weight: u64, unit: ide_profiling::Unit) -> String {
    match unit {
        ide_profiling::Unit::Bytes => bytes_text(weight),
        ide_profiling::Unit::Nanoseconds => ns_text(weight as f64),
        ide_profiling::Unit::Samples => format!("{weight} samples"),
    }
}

pub fn bytes_text(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KIB {
        format!("{bytes} B")
    } else if b < KIB * KIB {
        format!("{:.1} KiB", b / KIB)
    } else if b < KIB * KIB * KIB {
        format!("{:.1} MiB", b / (KIB * KIB))
    } else {
        format!("{:.2} GiB", b / (KIB * KIB * KIB))
    }
}

/// Each thread's share, heaviest first, and a closing line for threads
/// past the bound.
pub fn thread_lines(p: &Profile) -> Vec<String> {
    let total = p.total();
    let mut lines: Vec<String> = p
        .threads
        .iter()
        .map(|t| {
            format!(
                "{}: {} ({})",
                t.name,
                share(t.weight, total),
                weight_text(t.weight, p.unit)
            )
        })
        .collect();
    if p.threads_cut > 0 {
        lines.push(format!(
            "Other threads past the bound: {}",
            share(p.threads_cut, total)
        ));
    }
    lines
}

/// A runtime event in one line: when, how long, what and where.
pub fn event_text(e: &RuntimeEvent) -> String {
    let mut text = format!(
        "{} at {}: {} for {}",
        e.kind.label(),
        ns_text(e.start_ns as f64),
        e.detail,
        ns_text(e.duration_ns as f64)
    );
    if let Some(t) = &e.thread {
        text.push_str(&format!(" ({t})"));
    }
    text
}

/// The total pause time of each kind of event, for the timeline's header.
pub fn timeline_summary(p: &Profile) -> String {
    use ide_profiling::EventKind;
    let sum = |k: EventKind| -> (usize, u64) {
        p.timeline
            .iter()
            .filter(|e| e.kind == k)
            .fold((0, 0), |(n, d), e| (n + 1, d + e.duration_ns))
    };
    let (gcs, gc_ns) = sum(EventKind::GcPause);
    let (waits, wait_ns) = sum(EventKind::LockWait);
    let mut text = format!(
        "{gcs} GC pauses ({}), {waits} lock waits ({})",
        ns_text(gc_ns as f64),
        ns_text(wait_ns as f64)
    );
    if p.timeline_dropped > 0 {
        text.push_str(&format!(
            "; {} more events past the bound are not listed",
            p.timeline_dropped
        ));
    }
    text
}

/// The innermost frame of an event's stack that has a name: where the
/// waiting thread was.
pub fn event_frame(p: &Profile, e: &RuntimeEvent) -> Option<u32> {
    e.stack.iter().rev().copied().find(|f| p.frame(*f).known)
}

/// A flame rectangle in the window: left, top, width, in points, for a
/// graph `width` wide with rows `row` tall (root at the top).
pub fn flame_place(r: &FlameRect, total: u64, width: f32, row: f32) -> (f32, f32, f32) {
    if total == 0 {
        return (0.0, r.depth as f32 * row, 0.0);
    }
    let scale = width / total as f32;
    (
        r.x as f32 * scale,
        r.depth as f32 * row,
        r.width as f32 * scale,
    )
}

/// The rectangle under a point of the graph, if any.
pub fn flame_hit(
    rects: &[FlameRect],
    total: u64,
    width: f32,
    row: f32,
    x: f32,
    y: f32,
) -> Option<usize> {
    rects.iter().position(|r| {
        let (l, t, w) = flame_place(r, total, width, row);
        x >= l && x < l + w && y >= t && y < t + row
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_profiling::bench::BenchDelta;

    #[test]
    fn flame_rectangles_scale_to_the_window_and_are_hit_where_drawn() {
        let rects = [
            FlameRect {
                node: 0,
                depth: 0,
                x: 0,
                width: 100,
            },
            FlameRect {
                node: 1,
                depth: 1,
                x: 50,
                width: 25,
            },
        ];
        assert_eq!(
            flame_place(&rects[1], 100, 200.0, 10.0),
            (100.0, 10.0, 50.0)
        );
        assert_eq!(flame_hit(&rects, 100, 200.0, 10.0, 120.0, 15.0), Some(1));
        assert_eq!(flame_hit(&rects, 100, 200.0, 10.0, 20.0, 15.0), None);
        assert_eq!(flame_hit(&rects, 100, 200.0, 10.0, 20.0, 5.0), Some(0));
        assert_eq!(
            flame_place(&rects[1], 0, 200.0, 10.0).2,
            0.0,
            "empty: no width"
        );
    }

    #[test]
    fn shares_and_changes_read_plainly() {
        assert_eq!(share(1, 4), "25.0%");
        assert_eq!(share(1, 0), "–");
        let d = BenchDelta {
            name: "parse".into(),
            before_ns: 2_000.0,
            after_ns: 1_500.0,
            change: -0.25,
            within_noise: true,
        };
        assert_eq!(
            delta_text(&d),
            "parse: 2.00 µs → 1.50 µs (25.0% faster), within noise"
        );
        assert_eq!(ns_text(3.2e9), "3.20 s");
        assert_eq!(bytes_text(512), "512 B");
        assert_eq!(bytes_text(10_000_000), "9.5 MiB");
        assert_eq!(weight_text(3, ide_profiling::Unit::Samples), "3 samples");
    }
}
