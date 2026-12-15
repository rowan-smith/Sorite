//! The Profiler tool window (Phase 3 031): profiles of run configurations
//! and imported captures, each as hotspots and a flame graph, profile and
//! benchmark comparisons, and the frames' places in the workspace.
//!
//! The core starts and reads profiles; this model lists them after an
//! `Invalidation::Profiling`, keeps the selected profile's read data (an
//! `Arc`, never copied), and lays out the flame graph in the window's
//! coordinates. A frame the profiler could not name reads `[unknown]`; a
//! profile cut by a bound says it is incomplete.

use std::sync::Arc;

use ide_core::Ide;
use ide_core::profiling::{
    BenchmarkEntry, BenchmarkId, ProfileEntry, ProfileId, ProfileSource, ProfileState,
};
use ide_profiling::bench::BenchDelta;
use ide_profiling::{FlameRect, FrameDelta, Hotspot, Profile};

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
    Compare,
    Benchmarks,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Hotspots, Tab::Flame, Tab::Compare, Tab::Benchmarks];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Hotspots => "Hotspots",
            Tab::Flame => "Flame Graph",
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
        self.comparison = match (self.compare_with, self.selected.as_ref()) {
            (Some(before), Some(s)) if before != s.id => Some(ide.compare_profiles(before, s.id)),
            _ => None,
        };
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
        ProfileState::Ready => match &e.summary {
            Some(s) => {
                let mut t = format!(
                    "{} stacks, {} frames, {} {}",
                    s.stacks,
                    s.frames,
                    s.total,
                    s.unit.label()
                );
                if s.dropped > 0 {
                    t.push_str(&format!(" · incomplete: {} cut by a bound", s.dropped));
                }
                t
            }
            None => "read".to_owned(),
        },
    };
    let from = match &e.source {
        ProfileSource::Run { configuration, .. } => format!("run {configuration}"),
        ProfileSource::Imported { path } => format!(
            "imported {}",
            path.file_name()
                .map_or_else(|| path.display().to_string(), |n| n.display().to_string())
        ),
    };
    format!("{} ({}, {from}): {state}", e.label, e.profiler)
}

pub fn benchmark_text(b: &BenchmarkEntry) -> String {
    let state = match &b.state {
        ProfileState::Ready => format!("{} results", b.results),
        ProfileState::Running => "running".into(),
        ProfileState::Reading => "reading the results".into(),
        ProfileState::Failed(why) => format!("failed: {why}"),
        ProfileState::Cancelled => "cancelled".into(),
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
    }
}
