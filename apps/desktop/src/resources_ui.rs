//! The Resources tool window (Phase 3 030): draws
//! `ide_workbench::model::resource_monitor` over the core's monitor. Row
//! labels and details come from the processes' owners (server names,
//! commands), so they are laid out by the editor view's text engine.
//! Controls go to the row's owner through the core, never to a process.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::languages::profiling::ProfileKind;
use ide_core::profiling::ProfileId;
use ide_core::program_history::ProgramId;
use ide_core::resource_monitor::{MemoryMeasure, ResourceAction, ResourceRow, Sampling};
use ide_core::tasks::TaskId;
use ide_workbench::model::program_monitor::{LaunchView, ProgramView};
use ide_workbench::model::resource_monitor::{self as model, Monitor};

use ide_workbench::model::icons::Icon;

use super::SoriteApp;
use crate::labels::Labels;
use crate::{components, style};

enum Act {
    Refresh,
    WhenHidden(bool),
    Toggle(String),
    Do(ResourceAction),
    ToggleProgram(ProgramId),
    /// Show the program's output or its debugger.
    Open(ProgramId),
    ClearEnded,
    /// Show or fold how the program was started, and what it inherited.
    ToggleLaunch(ProgramId),
    ToggleInherited,
    RunAgain(TaskId),
    Record(ProgramId, u32, ProfileKind),
    StopRecording(ProfileId),
}

impl SoriteApp {
    /// Tell the core whether the window shows (it samples only then) and
    /// read its view when a sample arrived. Once per frame.
    pub(super) fn follow_resources(&mut self) {
        let shown = self.shell_view_shown("resources");
        self.resource_monitor.follow(&mut self.ide, shown);
        let shown = self.shell_view_shown("extensions");
        self.extensions.follow_resources(&mut self.ide, shown);
    }

    /// Open the Resources window at a program's charts.
    pub(super) fn show_program(&mut self, id: ProgramId) {
        self.resource_monitor.show_program(id);
        self.show_view("resources");
    }

    pub(super) fn resources_view(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let when_hidden = self.ide.settings().resources.sample_when_hidden;
        show(
            ui,
            &self.resource_monitor,
            &mut self.labels,
            when_hidden,
            &mut acts,
        );
        let mut open = None;
        let mut again = None;
        let mut recorded = None;
        let m = &mut self.resource_monitor;
        for act in acts {
            match act {
                Act::Refresh => m.refresh(&mut self.ide),
                Act::WhenHidden(on) => m.sample_when_hidden(&mut self.ide, on),
                Act::Toggle(id) => m.toggle(&id),
                Act::Do(action) => m.act(&mut self.ide, &action),
                Act::ToggleProgram(id) => m.toggle_program(id),
                Act::ClearEnded => m.clear_ended(&mut self.ide),
                Act::Open(id) => open = Some(id),
                Act::ToggleLaunch(id) => m.toggle_launch(&self.ide, id),
                Act::ToggleInherited => m.show_inherited = !m.show_inherited,
                Act::RunAgain(task) => again = Some(task),
                Act::Record(id, pid, kind) => m.record(&mut self.ide, id, pid, kind),
                Act::StopRecording(id) => {
                    if m.stop_recording(&mut self.ide, id) {
                        recorded = Some(id);
                    }
                }
            }
        }
        if let Some(id) = recorded {
            self.profiler.show_when_read(id);
            self.show_view("profiler");
        }
        if let Some(task) = again {
            // Stays here: the new run's charts open by themselves.
            self.resource_monitor.error = self.ide.run_task(&task).err();
        }
        match open {
            Some(ProgramId::Task(run)) => {
                self.tasks.show_run(run);
                self.show_view("tasks");
            }
            Some(ProgramId::Debug(id)) => {
                if let Err(e) = self.ide.debug_focus(id) {
                    self.resource_monitor.error = Some(e);
                }
                self.show_view("debug");
            }
            None => {}
        }
    }
}

fn show(
    ui: &mut egui::Ui,
    m: &Monitor,
    labels: &mut Labels,
    when_hidden: bool,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    let sp = style::spacing(ui.ctx());
    let Some(view) = &m.view else {
        ui.weak("Waiting for the first sample…");
        return;
    };
    ui.horizontal_wrapped(|ui| {
        if ui.button("Refresh").clicked() {
            acts.push(Act::Refresh);
        }
        let mut on = when_hidden;
        if ui.checkbox(&mut on, "Sample while hidden").changed() {
            acts.push(Act::WhenHidden(on));
        }
    });
    ui.weak(model::sampling_text(view.sampling));
    if let Some(e) = &m.error {
        ui.colored_label(c.error, e);
    }
    egui::ScrollArea::vertical()
        .id_salt("resources")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            programs(ui, m, labels, acts);
            match &view.sample {
                None => {
                    ui.weak(if view.sampling == Sampling::Off {
                        "No sample yet."
                    } else {
                        "Waiting for the first sample…"
                    });
                }
                Some(s) => {
                    let total = model::measures(s.total_cpu_percent, &s.total, s.measures)
                        .into_iter()
                        .map(|(k, v)| format!("{k} {v}"))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    ui.label(
                        egui::RichText::new(format!("Total: {total} · {} processes", s.processes))
                            .strong(),
                    );
                    if let Some(why) = &s.unavailable {
                        ui.colored_label(c.warning, why);
                    }
                    if s.truncated {
                        ui.weak("More processes exist than are read; the rest are not counted.");
                    }
                    for (_, title, rows) in model::groups(&s.rows) {
                        ui.add_space(sp.s);
                        ui.label(egui::RichText::new(title).strong());
                        for r in rows {
                            row(ui, m, labels, r, s.measures, acts);
                        }
                    }
                    if !s.disk.is_empty() {
                        ui.add_space(sp.m);
                        ui.label(egui::RichText::new("Disk").strong());
                        for d in &s.disk {
                            ui.label(model::disk_text(d));
                        }
                    }
                    ui.add_space(sp.m);
                    ui.weak(model::cost_text(&s.cost));
                    // What this platform's sample could not measure, beside
                    // what it cost: never shown as zero above.
                    for l in &s.limitations {
                        ui.weak(l);
                    }
                }
            }
            if !view.in_process.is_empty() {
                ui.add_space(sp.m);
                ui.label(egui::RichText::new("Inside the Sorite process").strong());
                ui.weak("Counted in the Sorite row; not measured on their own.");
                for r in &view.in_process {
                    row(ui, m, labels, r, MemoryMeasure::for_platform(), acts);
                }
            }
        });
}

/// The tasks and debug sessions, with what the open one has used over time.
fn programs(ui: &mut egui::Ui, m: &Monitor, labels: &mut Labels, acts: &mut Vec<Act>) {
    if m.programs.is_empty() {
        return;
    }
    let c = style::colors(ui.ctx());
    let sp = style::spacing(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("Your programs").strong());
        if m.programs.iter().any(|p| p.ended) && ui.button("Clear Ended").clicked() {
            acts.push(Act::ClearEnded);
        }
    });
    for p in &m.programs {
        let open = m.open_program == Some(p.id);
        ui.horizontal(|ui| {
            let icon = if open { Icon::Down } else { Icon::Chevron };
            if crate::icons::button(ui, icon, &format!("{} over time", p.label)).clicked() {
                acts.push(Act::ToggleProgram(p.id));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (text, what) = match p.id {
                    ProgramId::Task(_) => ("Output", "Show the output of"),
                    ProgramId::Debug(_) => ("Debugger", "Show the debugger of"),
                };
                let b = ui.button(text);
                let name = format!("{what} {}", p.label);
                b.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if b.clicked() {
                    acts.push(Act::Open(p.id));
                }
                if let Some(stop) = &p.stop {
                    let b = ui.button("Stop");
                    let name = format!("Stop {}", p.label);
                    b.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                    if b.clicked() {
                        acts.push(Act::Do(stop.clone()));
                    }
                }
                if let Some(task) = &p.again {
                    let b = ui.button("Run Again");
                    let name = format!("Run {} again", p.label);
                    b.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                    if b.clicked() {
                        acts.push(Act::RunAgain(task.clone()));
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let room = ui.available_width();
                    labels.show_within(ui, &p.label, c.text, room);
                });
            });
        });
        ui.indent(("program", p.id), |ui| {
            ui.weak(&p.state);
            if !open {
                return;
            }
            for chart in &p.charts {
                components::timeline(ui, &chart.text, &chart.points, chart.top, chart.amount);
                ui.add_space(sp.s);
            }
            if let Some(counts) = &p.counts {
                ui.label(counts);
            }
            for process in &p.processes {
                labels.show(ui, process, c.muted);
            }
            for note in &p.notes {
                ui.weak(note);
            }
            record(ui, p, acts);
            let launch = (m.launch.as_ref()).and_then(|(id, l)| (*id == p.id).then_some(l));
            let name = format!("How {} was started", p.label);
            if fold(ui, launch.is_some(), "How it was started", &name) {
                acts.push(Act::ToggleLaunch(p.id));
            }
            if let Some(launch) = launch {
                started(ui, launch, m.show_inherited, labels, acts);
            }
        });
    }
    ui.add_space(sp.m);
}

/// The controls that record a running program.
fn record(ui: &mut egui::Ui, p: &ProgramView, acts: &mut Vec<Act>) {
    let mut button = |ui: &mut egui::Ui, text: &str, name: &str, act: Act| {
        let b = ui.button(text);
        b.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        if b.clicked() {
            acts.push(act);
        }
    };
    if let Some(id) = p.recording {
        ui.horizontal_wrapped(|ui| {
            let name = format!("Stop recording {}", p.label);
            button(ui, "Stop Recording", &name, Act::StopRecording(id));
            ui.label("Recording. The program goes on when you stop.");
        });
        return;
    }
    for process in &p.record {
        ui.horizontal_wrapped(|ui| {
            for (text, kind) in [
                ("Record CPU", ProfileKind::Cpu),
                ("Record Allocations", ProfileKind::Allocations),
            ] {
                let name = format!("{text} of {}", process.name);
                button(ui, text, &name, Act::Record(p.id, process.pid, kind));
            }
            if p.record.len() > 1 {
                ui.weak(&process.name);
            }
        });
    }
}

/// A folding heading; true when it is clicked.
fn fold(ui: &mut egui::Ui, open: bool, text: &str, name: &str) -> bool {
    ui.horizontal(|ui| {
        let icon = if open { Icon::Down } else { Icon::Chevron };
        let clicked = crate::icons::button(ui, icon, name).clicked();
        ui.label(text);
        clicked
    })
    .inner
}

/// How a program was started. A line that does not fit is whole in its
/// tooltip and its accessible name.
fn started(
    ui: &mut egui::Ui,
    launch: &LaunchView,
    inherited: bool,
    labels: &mut Labels,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    let mut lines = |ui: &mut egui::Ui, lines: &[String]| {
        for line in lines {
            labels.show(ui, line, c.muted).on_hover_text(line);
        }
    };
    ui.indent("started", |ui| {
        for (title, part) in launch.parts.iter().chain(&launch.variables) {
            ui.label(*title);
            lines(ui, part);
        }
        if !launch.inherited.is_empty() {
            let text = format!("{} inherited variables", launch.inherited.len());
            if fold(ui, inherited, &text, &text) {
                acts.push(Act::ToggleInherited);
            }
            if inherited {
                lines(ui, &launch.inherited);
            }
        }
        for note in &launch.notes {
            ui.weak(note);
        }
    });
}

/// One row: its name and measures on one line, the owner's controls, and
/// its facts when unfolded.
fn row(
    ui: &mut egui::Ui,
    m: &Monitor,
    labels: &mut Labels,
    r: &ResourceRow,
    shown: &[MemoryMeasure],
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    let open = m.expanded.contains(&r.id);
    ui.horizontal(|ui| {
        let more = !r.facts.is_empty() || !r.detail.is_empty();
        if more {
            let icon = if open { Icon::Down } else { Icon::Chevron };
            let name = format!("{} details", r.label);
            if crate::icons::button(ui, icon, &name).clicked() {
                acts.push(Act::Toggle(r.id.clone()));
            }
        }
        // The owner's controls at the right; the name takes what is left.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for a in r.actions.iter().rev() {
                let b = ui.button(a.title());
                let name = format!("{} {}", a.title(), r.label);
                b.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if b.clicked() {
                    acts.push(Act::Do(a.clone()));
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let room = ui.available_width();
                let resp = labels.show_within(ui, &r.label, c.text, room);
                let text = model::row_text(r, shown);
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
            });
        });
    });
    if r.processes > 0 {
        ui.indent(("resource-measures", &r.id), |ui| {
            ui.weak(model::measures_line(r, shown));
        });
    }
    if open {
        ui.indent(("resource-facts", &r.id), |ui| {
            if !r.detail.is_empty() {
                labels.show(ui, &r.detail, c.muted);
            }
            for (k, v) in &r.facts {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(k);
                    labels.show(ui, v, c.text);
                });
            }
        });
    }
}
