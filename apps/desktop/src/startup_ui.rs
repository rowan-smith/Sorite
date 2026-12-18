//! Startup stages and the splash (Phase 3 038, ADR 0097): the window
//! reports the stages it really runs to the core's `StartupTracker`; the
//! splash covers the workbench only when startup has run longer than
//! `SPLASH_SHOW_AFTER` and goes as soon as the workbench accepts input.
//! Nothing waits for it, and it starts nothing.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use ide_core::startup::{SPLASH_SHOW_AFTER, StartupStage, StartupTracker, build_info};
use ide_workbench::model::icons::TAGLINE;
use ide_workbench::model::shell::TabKey;

use super::SoriteApp;
use crate::style;

/// How often the splash redraws while it waits for a stage (it shows only
/// real stages, so this is only how soon a change appears).
const SPLASH_REDRAW: Duration = Duration::from_millis(100);

/// The longest the workbench waits for the last session's tabs after its
/// first frame before it takes input anyway.
const TABS_WAIT: Duration = Duration::from_secs(3);

/// The stages of this window's start.
#[derive(Debug)]
pub(super) struct Startup {
    pub tracker: StartupTracker,
    /// Editor tabs of the last session being reopened (the `Tabs` stage
    /// ends when none is waiting or still being read).
    tabs: Vec<PathBuf>,
    /// Those not started yet: the core reads a bounded number of bytes at
    /// once, so a long session opens as reads finish.
    waiting: std::collections::VecDeque<PathBuf>,
    /// The tab that was active when the last session ended.
    active: Option<PathBuf>,
    /// The toolkit's number of the first frame: it is on screen once a
    /// later frame starts (a frame may run its passes more than once).
    first: Option<u64>,
    /// When the first frame was known to be on screen.
    presented: Option<Instant>,
    /// Tests: treat the tabs as still being read (a slow drive).
    #[cfg(test)]
    pub hold_tabs: bool,
}

impl Startup {
    pub fn new(tracker: StartupTracker) -> Self {
        Self {
            tracker,
            tabs: Vec::new(),
            waiting: Default::default(),
            active: None,
            first: None,
            presented: None,
            #[cfg(test)]
            hold_tabs: false,
        }
    }

    /// Tests: the last session's tabs are being reopened.
    #[cfg(test)]
    pub fn reopening(&mut self, tabs: Vec<PathBuf>) {
        self.tracker.begin(StartupStage::Tabs, None);
        self.tabs = tabs;
    }
}

impl SoriteApp {
    /// A folder or workspace opens as part of startup.
    pub(super) fn startup_project(&mut self, path: &std::path::Path, open: impl FnOnce(&mut Self)) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        self.startup.tracker.begin(StartupStage::Project, name);
        open(self);
        self.startup
            .tracker
            .finish(StartupStage::Project, Instant::now());
    }

    /// Editor tabs of the last session start opening, `active` last.
    pub(super) fn startup_tabs(&mut self, tabs: Vec<PathBuf>, active: Option<PathBuf>) {
        let tabs: Vec<PathBuf> = tabs.into_iter().chain(active.clone()).collect();
        if tabs.is_empty() {
            return;
        }
        self.startup.tracker.begin(StartupStage::Tabs, None);
        self.startup.waiting = tabs.iter().cloned().collect();
        self.startup.active = active;
        self.startup.tabs = tabs;
        self.open_waiting_tabs();
    }

    /// The session's tabs are open: reads finish in any order, so give
    /// them the order they had and show the tab that was active, unless
    /// the user has moved on to a tab of their own meanwhile.
    fn arrange_startup_tabs(&mut self) {
        let doc_of = |path: &PathBuf| {
            self.ide
                .documents()
                .find(|d| &d.path == path)
                .map(|d| TabKey::Document(d.id))
        };
        let order: Vec<TabKey> = self.startup.tabs.iter().filter_map(doc_of).collect();
        let active = self.startup.active.take().as_ref().and_then(doc_of);
        for group in &mut self.shell.groups.groups {
            group.arrange(&order);
            if let Some(active) = &active
                && group.tabs.contains(active)
                && group.active.is_none_or(|a| order.contains(&a))
            {
                group.active = Some(*active);
            }
        }
    }

    /// Start the waiting tabs the core has room for; the rest wait for
    /// reads to finish (they are never dropped as "busy").
    fn open_waiting_tabs(&mut self) {
        while let Some(path) = self.startup.waiting.front().cloned() {
            match self.ide.open_file_async(&path) {
                Ok(ide_core::OpenRequest::Existing(id)) => self.show_document(id),
                Ok(ide_core::OpenRequest::Started) => {}
                Err(ide_core::Busy::ReadBytes | ide_core::Busy::Queue) => return,
                Err(err) => self.notify(ide_core::Notice::Error(err.to_string())),
            }
            self.startup.waiting.pop_front();
        }
    }

    /// Advance the stages at the start of a frame.
    pub(super) fn startup_frame(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if !self.startup.waiting.is_empty() {
            self.open_waiting_tabs();
            if !self.startup.waiting.is_empty() {
                ctx.request_repaint_after(SPLASH_REDRAW);
            }
        }
        let s = &mut self.startup;
        #[cfg(test)]
        let held = s.hold_tabs;
        #[cfg(not(test))]
        let held = false;
        if !s.tabs.is_empty()
            && !held
            && s.waiting.is_empty()
            && !s.tabs.iter().any(|t| self.ide.is_opening(t))
        {
            self.arrange_startup_tabs();
            let s = &mut self.startup;
            s.tabs.clear();
            s.tracker.finish(StartupStage::Tabs, now);
        }
        let s = &mut self.startup;
        if s.tracker.is_interactive() {
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        let first = *s.first.get_or_insert(frame);
        if frame == first {
            // A stage still running (tabs being read) keeps the splash's line.
            if s.tracker.current().is_none() {
                s.tracker.begin(StartupStage::FirstFrame, None);
            }
        } else {
            // The previous frame has been presented.
            s.tracker.finish(StartupStage::FirstFrame, now);
            let presented = *s.presented.get_or_insert(now);
            // A tab on a slow or lost drive does not keep the workbench
            // from input for long: it goes on loading behind it.
            if s.tabs.is_empty() || now.saturating_duration_since(presented) >= TABS_WAIT {
                s.tracker.finish(StartupStage::Interactive, now);
                if self.first_launch_allowed {
                    self.offer_first_launch();
                }
                return;
            }
        }
        // Come back when the splash may be due, or to follow the stages.
        let ran = now.saturating_duration_since(self.perf.process_start);
        ctx.request_repaint_after(SPLASH_SHOW_AFTER.saturating_sub(ran).max(SPLASH_REDRAW));
    }

    /// The splash over the workbench, when it is due.
    pub(super) fn splash(&mut self, ctx: &egui::Context) {
        // Only while something still runs after the first frame (the last
        // session's tabs): the first frame is already the workbench, and a
        // splash for one frame would only flash.
        if self.startup.tabs.is_empty()
            || self.startup.tracker.is_interactive()
            || !self.startup.tracker.splash_due(Instant::now())
        {
            return;
        }
        let c = style::colors(ctx);
        let sp = style::spacing(ctx);
        let side = style::sizes(ctx).toolbar * 2.0;
        let (label, detail) = self
            .startup
            .tracker
            .current()
            .map_or(("Starting", None), |(l, d)| (l, d.map(str::to_owned)));
        let stage = match detail {
            Some(d) => format!("{label}: {d}"),
            None => format!("{label}…"),
        };
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("splash"))
            .order(egui::Order::Foreground)
            // Opaque from its first frame: no fade over the workbench.
            .fade_in(false)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                ui.painter().rect_filled(screen, 0.0, c.editor);
                let (_, rect) = ui.allocate_space(screen.size());
                let mut ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                );
                ui.add_space((rect.height() / 2.0 - side * 2.0).max(sp.xl));
                let (mark, _) =
                    ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
                crate::icons::paint_mark(ui.painter(), mark);
                ui.add_space(sp.m);
                ui.heading(egui::RichText::new("Sorite").color(c.strong));
                ui.label(egui::RichText::new(TAGLINE).color(c.muted));
                ui.add_space(sp.l);
                ui.label(egui::RichText::new(stage).color(c.text));
                ui.add_space(sp.s);
                ui.label(
                    egui::RichText::new(build_info().summary())
                        .small()
                        .color(c.muted),
                );
            });
    }
}
