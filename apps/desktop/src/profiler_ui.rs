//! The Profiler tool window (Phase 3 031): draws
//! `ide_workbench::model::profiler` over the core's profiles and
//! benchmarks. Frame names come from the profiled program, so they are
//! laid out by the editor view's text engine.

use eframe::egui::{self, Role, Sense, WidgetInfo};
use ide_core::profiling::{BenchmarkId, ProfileId, ProfileState};
use ide_workbench::model::profiler::{self as model, ProfilerView, Tab};

use super::SoriteApp;
use crate::components::row_height;
use crate::labels::Labels;
use crate::style;

enum Act {
    Profile,
    Import,
    ImportBenchmark,
    Export(ProfileId),
    Select(ProfileId),
    Stop(ProfileId),
    Cancel(ProfileId),
    Delete(ProfileId),
    Tab(Tab),
    CompareWith(Option<ProfileId>),
    BenchPair(Option<BenchmarkId>, Option<BenchmarkId>),
    Frame(ProfileId, u32),
    /// The tests that reach the frame's file (P4-025).
    FrameTests(ProfileId, u32),
    /// The version-control history of the frame's file.
    FrameHistory(ProfileId, u32),
    Name(ProfileId),
    Naming(String),
    FinishNaming,
    CancelNaming,
}

impl SoriteApp {
    pub(super) fn follow_profiler(&mut self) {
        let shown = self.shell_view_shown("profiler");
        if shown {
            // Kept profiles are listed once, the first time it is shown.
            self.ide.restore_kept_profiles();
        }
        self.profiler.follow(&self.ide, shown);
    }

    pub(super) fn profiler_view(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        show(ui, &self.profiler, &mut self.labels, &mut acts);
        for act in acts {
            let p = &mut self.profiler;
            match act {
                Act::Profile => p.profile_selected(&mut self.ide),
                Act::Import => {
                    if let Some(file) = rfd::FileDialog::new().pick_file() {
                        p.import(&mut self.ide, &file);
                    }
                }
                Act::ImportBenchmark => {
                    if let Some(file) = rfd::FileDialog::new().pick_file() {
                        p.import_benchmark(&mut self.ide, &file);
                    }
                }
                Act::Export(id) => {
                    if let Some(file) = rfd::FileDialog::new().save_file() {
                        p.export(&self.ide, id, &file);
                    }
                }
                Act::Select(id) => p.open(&mut self.ide, id),
                Act::Name(id) => p.start_naming(id),
                Act::Naming(text) => {
                    if let Some((_, name)) = &mut p.naming {
                        *name = text;
                    }
                }
                Act::FinishNaming => p.finish_naming(&mut self.ide),
                Act::CancelNaming => p.naming = None,
                Act::FrameTests(id, frame) => match self.ide.profile_frame_location(id, frame) {
                    Ok((path, _)) => match self.ide.request_affected_tests(vec![path]) {
                        Ok(()) => self.show_view("tests"),
                        Err(why) => self.profiler.error = Some(why),
                    },
                    Err(why) => self.profiler.error = Some(why),
                },
                Act::FrameHistory(id, frame) => match self.ide.profile_frame_location(id, frame) {
                    Ok((path, _)) => {
                        self.open_history(&path, false);
                    }
                    Err(why) => self.profiler.error = Some(why),
                },
                Act::Stop(id) => p.stop(&mut self.ide, id),
                Act::Cancel(id) => p.cancel(&mut self.ide, id),
                Act::Delete(id) => p.delete(&mut self.ide, id),
                Act::Tab(t) => p.tab = t,
                Act::CompareWith(c) => {
                    p.compare_with = c;
                    p.compare(&self.ide);
                }
                Act::BenchPair(a, b) => {
                    p.bench_pair = (a, b);
                    p.compare_benchmarks(&self.ide);
                }
                Act::Frame(id, frame) => match self.ide.profile_frame_location(id, frame) {
                    Ok((path, line)) => self.open_at(&path, line.map(|l| l as usize)),
                    Err(why) => self.profiler.error = Some(why),
                },
            }
        }
    }
}

fn show(ui: &mut egui::Ui, m: &ProfilerView, labels: &mut Labels, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("Profile Selected Configuration")
            .on_hover_text("Run the selected run configuration under its language's profiler")
            .clicked()
        {
            acts.push(Act::Profile);
        }
        if ui.button("Import Profile…").clicked() {
            acts.push(Act::Import);
        }
        if ui.button("Import Benchmark Results…").clicked() {
            acts.push(Act::ImportBenchmark);
        }
    });
    if let Some(e) = &m.error {
        ui.colored_label(c.error, e);
    }
    let height = ui.available_height();
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        let list_width = (width * 0.3).max(style::sizes(ui.ctx()).field_narrow);
        // A column: the row's own direction would put each profile's name,
        // text and buttons side by side and push the tabs off the window.
        ui.allocate_ui_with_layout(
            egui::vec2(list_width, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(list_width);
                list(ui, m, acts);
            },
        );
        ui.separator();
        ui.vertical(|ui| {
            // Wrapped: a row wider than the window would widen all below it.
            ui.horizontal_wrapped(|ui| {
                for t in Tab::ALL {
                    if ui.selectable_label(m.tab == t, t.title()).clicked() {
                        acts.push(Act::Tab(t));
                    }
                }
            });
            match m.tab {
                Tab::Hotspots => hotspots(ui, m, labels, acts),
                Tab::Flame => flame(ui, m, labels, acts),
                Tab::Runtime => runtime(ui, m, acts),
                Tab::Compare => compare(ui, m, acts),
                Tab::Benchmarks => benchmarks(ui, m, acts),
            }
        });
    });
}

fn list(ui: &mut egui::Ui, m: &ProfilerView, acts: &mut Vec<Act>) {
    egui::ScrollArea::vertical()
        .id_salt("profiler-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if m.profiles.is_empty() {
                ui.weak("No profiles yet. Profile a run configuration or import a capture.");
            }
            for e in &m.profiles {
                let selected = m.selected.as_ref().is_some_and(|s| s.id == e.id);
                let text = model::entry_text(e);
                let r = ui.add(egui::Button::selectable(selected, &e.label).wrap());
                r.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &text));
                if r.clicked() && matches!(e.state, ProfileState::Ready | ProfileState::Stored) {
                    acts.push(Act::Select(e.id));
                }
                ui.add(egui::Label::new(egui::RichText::new(&text).weak()).wrap());
                ui.horizontal_wrapped(|ui| match e.state {
                    ProfileState::Running => {
                        if ui.button("Stop").clicked() {
                            acts.push(Act::Stop(e.id));
                        }
                        if ui.button("Cancel").clicked() {
                            acts.push(Act::Cancel(e.id));
                        }
                    }
                    ProfileState::Reading => {}
                    _ => {
                        if e.state == ProfileState::Ready && ui.button("Export…").clicked() {
                            acts.push(Act::Export(e.id));
                        }
                        let saved = e.kept.as_ref().is_some_and(|k| k.saved);
                        let label = if e.kept.is_some() {
                            "Rename…"
                        } else {
                            "Keep…"
                        };
                        let can = (e.kept.is_none() && e.state == ProfileState::Ready) || saved;
                        if can
                            && ui
                                .button(label)
                                .on_hover_text("Keep this profile between sessions under a name")
                                .clicked()
                        {
                            acts.push(Act::Name(e.id));
                        }
                        if ui.button("Delete").clicked() {
                            acts.push(Act::Delete(e.id));
                        }
                    }
                });
                if let Some((id, name)) = &m.naming
                    && *id == e.id
                {
                    let mut text = name.clone();
                    ui.horizontal(|ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut text)
                                .hint_text("Name")
                                .desired_width(style::sizes(ui.ctx()).field_narrow),
                        );
                        r.widget_info(|| {
                            WidgetInfo::labeled(Role::TextInput, true, "Profile name")
                        });
                        if r.changed() {
                            acts.push(Act::Naming(text.clone()));
                        }
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button("Save").clicked() || enter {
                            acts.push(Act::FinishNaming);
                        }
                        if ui.button("Cancel").clicked() {
                            acts.push(Act::CancelNaming);
                        }
                    });
                }
                ui.separator();
            }
        });
}

fn hotspots(ui: &mut egui::Ui, m: &ProfilerView, labels: &mut Labels, acts: &mut Vec<Act>) {
    let Some(s) = &m.selected else {
        ui.weak("Select a read profile.");
        return;
    };
    let c = style::colors(ui.ctx());
    let t = style::tokens(ui.ctx());
    let total = s.profile.total();
    let h = row_height(ui);
    let share_width = t.sizes.field_narrow / 2.0;
    // The header's columns start where the rows' figures do.
    let (head, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::hover());
    for (i, title) in ["Function", "Self", "Total"].into_iter().enumerate() {
        let left = match i {
            0 => head.left(),
            _ => head.right() - (3 - i) as f32 * share_width,
        };
        let right = if i == 0 {
            head.right() - 2.0 * share_width
        } else {
            left + share_width
        };
        let cell = egui::Rect::from_min_max(
            egui::pos2(left, head.top()),
            egui::pos2(right, head.bottom()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(cell)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| ui.strong(title),
        );
    }
    egui::ScrollArea::vertical()
        .id_salt("profiler-hotspots")
        .auto_shrink([false, false])
        .show_rows(ui, h, s.hotspots.len(), |ui, range| {
            for hs in &s.hotspots[range] {
                let name = model::frame_name(&s.profile, hs.frame);
                let own = model::share(hs.self_weight, total);
                let all = model::share(hs.total_weight, total);
                let text = format!("{name}, self {own}, total {all}");
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::click());
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &text));
                if response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, c.hover);
                }
                let name_rect = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.right() - 2.0 * share_width, rect.bottom()),
                );
                crate::components::paint_texts(ui, labels, name_rect, 0.0, &[(&name, c.text)]);
                for (i, v) in [own, all].iter().enumerate() {
                    ui.painter().text(
                        egui::pos2(rect.right() - (2 - i) as f32 * share_width, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        v,
                        egui::TextStyle::Body.resolve(ui.style()),
                        c.muted,
                    );
                }
                if response.double_clicked() {
                    acts.push(Act::Frame(s.id, hs.frame));
                }
                response.context_menu(|ui| frame_menu(ui, s.id, hs.frame, acts));
            }
        });
}

/// What a frame links to: its source, the tests that reach its file,
/// and its file's history.
fn frame_menu(ui: &mut egui::Ui, id: ProfileId, frame: u32, acts: &mut Vec<Act>) {
    if ui.button("Open Source").clicked() {
        acts.push(Act::Frame(id, frame));
        ui.close();
    }
    if ui
        .button("Find Tests for This File")
        .on_hover_text("The tests that reach this function's file, with why each was found")
        .clicked()
    {
        acts.push(Act::FrameTests(id, frame));
        ui.close();
    }
    if ui.button("Show File History").clicked() {
        acts.push(Act::FrameHistory(id, frame));
        ui.close();
    }
}

/// Threads and the runtime timeline (P4-025).
fn runtime(ui: &mut egui::Ui, m: &ProfilerView, acts: &mut Vec<Act>) {
    let Some(s) = &m.selected else {
        ui.weak("Select a read profile.");
        return;
    };
    let p = &s.profile;
    egui::ScrollArea::vertical()
        .id_salt("profiler-runtime")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.strong("Threads");
            let threads = model::thread_lines(p);
            if threads.is_empty() {
                ui.weak("This capture does not say which thread ran each stack.");
            }
            for line in threads {
                ui.label(line);
            }
            ui.separator();
            ui.strong("Timeline");
            if p.timeline.is_empty() && p.timeline_dropped == 0 {
                ui.weak(
                    "This capture has no runtime events (Java Flight Recorder records GC pauses and lock waits).",
                );
                return;
            }
            ui.weak(model::timeline_summary(p));
            for e in &p.timeline {
                let text = model::event_text(e);
                match model::event_frame(p, e) {
                    Some(frame) => {
                        let r = ui
                            .link(&text)
                            .on_hover_text(format!("At {}", model::frame_name(p, frame)));
                        if r.clicked() {
                            acts.push(Act::Frame(s.id, frame));
                        }
                    }
                    None => {
                        ui.label(text);
                    }
                }
            }
        });
}

fn flame(ui: &mut egui::Ui, m: &ProfilerView, labels: &mut Labels, acts: &mut Vec<Act>) {
    let Some(s) = &m.selected else {
        ui.weak("Select a read profile.");
        return;
    };
    let c = style::colors(ui.ctx());
    let total = s.profile.total();
    let row = row_height(ui);
    if s.flame_cut {
        ui.weak("Very narrow frames are left out.");
    }
    let depth = s.flame.iter().map(|r| r.depth + 1).max().unwrap_or(0) as f32;
    egui::ScrollArea::vertical()
        .id_salt("profiler-flame")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let width = ui.available_width();
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(width, depth * row), Sense::click());
            response.widget_info(|| {
                WidgetInfo::labeled(
                    Role::Image,
                    true,
                    "Flame graph: double-click a frame to open it",
                )
            });
            // Theme colours, chosen by the frame's name so one function
            // keeps its colour.
            let palette = [c.accent, c.success, c.warning, c.error, c.muted];
            let painter = ui.painter_at(rect);
            for r in &s.flame {
                let (l, top, w) = model::flame_place(r, total, width, row);
                if w < 1.0 {
                    continue;
                }
                let at = egui::Rect::from_min_size(
                    rect.min + egui::vec2(l, top),
                    egui::vec2(w - 1.0, row - 1.0),
                );
                let frame = s.profile.nodes[r.node as usize].frame;
                let name = model::frame_name(&s.profile, frame);
                let hue = name
                    .bytes()
                    .fold(0usize, |a, b| a.wrapping_mul(31) + b as usize);
                painter.rect_filled(at, 2.0, palette[hue % palette.len()].gamma_multiply(0.55));
                if w > 24.0 {
                    let l = labels.lay(ui.ctx(), &name, c.text, w - 6.0);
                    let size = Labels::size(ui.ctx(), &l);
                    labels.paint(
                        &painter,
                        egui::pos2(at.left() + 3.0, at.center().y - size.y / 2.0),
                        &l,
                    );
                }
            }
            if let Some(pos) = response.hover_pos() {
                let at = pos - rect.min;
                if let Some(i) = model::flame_hit(&s.flame, total, width, row, at.x, at.y) {
                    let r = &s.flame[i];
                    let node = &s.profile.nodes[r.node as usize];
                    let name = model::frame_name(&s.profile, node.frame);
                    let tip = format!(
                        "{name}\nself {}, total {}",
                        model::share(node.self_weight, total),
                        model::share(node.total_weight, total)
                    );
                    response.clone().on_hover_text(tip);
                    if response.double_clicked() {
                        acts.push(Act::Frame(s.id, node.frame));
                    }
                }
            }
        });
}

fn compare(ui: &mut egui::Ui, m: &ProfilerView, acts: &mut Vec<Act>) {
    let Some(s) = &m.selected else {
        ui.weak("Select a read profile to compare.");
        return;
    };
    let c = style::colors(ui.ctx());
    let before = m
        .compare_with
        .and_then(|id| m.profiles.iter().find(|p| p.id == id))
        .map_or("Choose a profile", |p| p.label.as_str());
    let mut chosen = None;
    ui.horizontal(|ui| {
        ui.label("Before:");
        egui::ComboBox::from_id_salt("profiler-compare")
            .selected_text(before)
            .show_ui(ui, |ui| {
                for p in m
                    .profiles
                    .iter()
                    .filter(|p| p.id != s.id && p.state == ProfileState::Ready)
                {
                    if ui
                        .selectable_label(m.compare_with == Some(p.id), &p.label)
                        .clicked()
                    {
                        chosen = Some(p.id);
                    }
                }
            })
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Compare with"));
        ui.weak("After: the selected profile");
    });
    if let Some(id) = chosen {
        acts.push(Act::CompareWith(Some(id)));
    }
    for note in &m.comparison_notes {
        ui.colored_label(c.warning, format!("Note: {note}"));
    }
    match &m.comparison {
        None => {
            ui.weak("Each function's share of its profile's total, largest change first.");
        }
        Some(Err(why)) => {
            ui.colored_label(c.warning, format!("Not compared: {why}"));
        }
        Some(Ok(deltas)) => {
            egui::ScrollArea::vertical()
                .id_salt("profiler-deltas")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for d in deltas {
                        ui.label(format!(
                            "{}: {:.1}% → {:.1}%",
                            d.name,
                            d.before * 100.0,
                            d.after * 100.0
                        ));
                    }
                });
        }
    }
}

fn benchmarks(ui: &mut egui::Ui, m: &ProfilerView, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    if m.benchmarks.is_empty() {
        ui.weak("No benchmark results yet. Import a results file to read it.");
        return;
    }
    let (mut a, mut b) = m.bench_pair;
    let mut changed = false;
    egui::Grid::new("profiler-benchmarks")
        .striped(true)
        .show(ui, |ui| {
            for e in &m.benchmarks {
                ui.label(model::benchmark_text(e));
                if ui.radio(a == Some(e.id), "Before").clicked() {
                    a = Some(e.id);
                    changed = true;
                }
                if ui.radio(b == Some(e.id), "After").clicked() {
                    b = Some(e.id);
                    changed = true;
                }
                ui.end_row();
            }
        });
    if changed {
        acts.push(Act::BenchPair(a, b));
    }
    match &m.bench_comparison {
        None => {
            ui.weak("Choose a before and an after run to compare them.");
        }
        Some(Err(why)) => {
            ui.colored_label(c.warning, "Not compared:");
            for w in why {
                ui.label(w);
            }
        }
        Some(Ok(deltas)) => {
            for d in deltas {
                let color = if d.within_noise {
                    c.muted
                } else if d.change < 0.0 {
                    c.success
                } else {
                    c.error
                };
                ui.colored_label(color, model::delta_text(d));
            }
        }
    }
}
