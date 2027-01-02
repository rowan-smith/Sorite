//! The Tests tool window (Phase 3 026 and 027): draws
//! `ide_workbench::model::tests_view` over the core's test explorer and
//! coverage. Test names come from the workspace, so they are laid out by
//! the editor view's text engine.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::coverage::{CoverageRun, CoverageRunId};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::tests_view::{self as model, Row, TestsView, Tone};

use super::SoriteApp;
use crate::components::{self, ToolItem, TreeKey, paint_texts, row_height};
use crate::labels::Labels;
use crate::{icons, style};

enum Act {
    RunAll,
    RerunFailed,
    Discover,
    Cancel,
    Continuous(bool),
    FindAffected,
    RunAffected,
    Filter(String),
    Select((String, String)),
    Toggle((String, String)),
    Run((String, String)),
    Debug((String, String)),
    Coverage((String, String)),
    /// Show this coverage result in the editor, or the newest.
    ShowCoverage(Option<CoverageRunId>),
    /// Compare its lines with this one.
    CompareWith(Option<CoverageRunId>),
    /// Show it in Test Lab, while that is on.
    Investigate((String, String)),
    /// A command of the test menu (a subject command, AW-003).
    Command((String, String), String),
    Open(std::path::PathBuf, Option<u32>),
}

impl SoriteApp {
    /// A test run mark's menu: Run and Debug through the core's
    /// at-cursor commands, after the caret moves to the test's line.
    pub(super) fn test_mark_menu(&mut self, ctx: &egui::Context) {
        let Some((menu, opened)) = self.test_menu else {
            return;
        };
        if self.active() != Some(menu.doc) {
            self.test_menu = None;
            return;
        }
        let t = style::tokens(ctx);
        let mut picked: Option<&'static str> = None;
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let area = egui::Area::new(egui::Id::unique("sorite-test-mark-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu.at + egui::vec2(t.spacing.s, t.spacing.s))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    if ui.button("Run Test").clicked() {
                        picked = Some(ide_core::commands::ids::TEST_RUN_AT_CURSOR);
                    }
                    if ui.button("Debug Test").clicked() {
                        picked = Some(ide_core::commands::ids::TEST_DEBUG_AT_CURSOR);
                    }
                });
            });
        // A press elsewhere, after the frame that opened it, closes it as
        // a context menu would.
        if ctx.cumulative_pass_nr() > opened
            && picked.is_none()
            && ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_click())
            && ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| !area.response.rect.contains(p))
        {
            close = true;
        }
        if let Some(id) = picked {
            self.test_menu = None;
            self.ide.go_to_line(menu.doc, menu.line + 1, None);
            self.run_command(id, ctx);
        } else if close {
            self.test_menu = None;
        }
    }

    /// Read the core's tests when the window shows and they changed.
    pub(super) fn follow_tests(&mut self) {
        let shown = self.shell_view_shown("tests");
        self.tests.follow(&self.ide, shown);
    }

    pub(super) fn tests_view(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        // The row menu lists the core's test-subject commands, judged on
        // the core's facts (workspace, trust).
        let menu = self.ide.context_menu(
            ide_core::commands::MenuLocation::TestContext,
            None,
            ide_core::commands::CommandState::default(),
        );
        let lab = self.ide.test_lab_on();
        show(ui, &self.tests, lab, &menu, &mut self.labels, &mut acts);
        for act in acts {
            let t = &mut self.tests;
            match act {
                Act::RunAll => t.run_all(&mut self.ide),
                Act::RerunFailed => t.rerun_failed(&mut self.ide),
                Act::Discover => t.discover(&mut self.ide),
                Act::Cancel => t.cancel(&mut self.ide),
                Act::Continuous(on) => t.set_continuous(&mut self.ide, on),
                Act::FindAffected => t.find_affected(&mut self.ide),
                Act::RunAffected => t.run_affected(&mut self.ide),
                Act::Filter(f) => t.filter = f,
                Act::Select(k) => t.selected = Some(k),
                Act::Toggle(k) => t.toggle(k),
                Act::Run(k) => t.run(&mut self.ide, &k),
                Act::Debug(k) => t.debug(&mut self.ide, &k),
                Act::Coverage(k) => t.run_with_coverage(&mut self.ide, &k),
                Act::ShowCoverage(run) => self.ide.choose_coverage(run),
                Act::CompareWith(run) => self.ide.set_coverage_baseline(run),
                Act::Investigate(k) => self.investigate_test(k),
                Act::Command(k, command) => t.run_command(&mut self.ide, &k, &command),
                Act::Open(path, line) => self.open_at(&path, line.map(|l| l as usize)),
            }
        }
    }

    /// Open `path` and put the caret at a one-based `line`.
    pub(super) fn open_at(&mut self, path: &std::path::Path, line: Option<usize>) {
        match self.ide.open_file(path) {
            Ok(doc) => {
                self.show_document(doc);
                if let Some(line) = line {
                    self.ide.go_to_line(doc, line, None);
                }
                self.views.entry(doc).or_default().scroll_to_caret = true;
            }
            Err(err) => self.notify(ide_core::Notice::Warning(err.to_string())),
        }
    }
}

fn show(
    ui: &mut egui::Ui,
    m: &TestsView,
    lab: bool,
    menu: &[ide_core::commands::MenuItem],
    labels: &mut Labels,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    let sp = style::spacing(ui.ctx());
    let selected = m.selected.clone();
    let items = [
        ToolItem {
            icon: Icon::Play,
            name: "Run All Tests",
            shortcut: None,
            priority: 9,
            enabled: !m.projects.is_empty(),
        },
        ToolItem {
            icon: Icon::Restart,
            name: "Rerun Failed Tests",
            shortcut: None,
            priority: 8,
            enabled: !m.projects.is_empty(),
        },
        ToolItem {
            icon: Icon::Refresh,
            name: "Discover Tests",
            shortcut: None,
            priority: 5,
            enabled: !m.projects.is_empty(),
        },
        ToolItem {
            icon: Icon::Stop,
            name: "Cancel Test Runs",
            shortcut: None,
            priority: 7,
            enabled: m.running(),
        },
    ];
    match components::toolbar(ui, "tests", &items) {
        Some(0) => acts.push(Act::RunAll),
        Some(1) => acts.push(Act::RerunFailed),
        Some(2) => acts.push(Act::Discover),
        Some(3) => acts.push(Act::Cancel),
        _ => {}
    }
    let continuous = m.continuous.as_ref();
    let mut on = continuous.is_some_and(|s| model::continuous_text(s).is_some());
    ui.horizontal_wrapped(|ui| {
        if ui.checkbox(&mut on, "Continuous testing").changed() {
            acts.push(Act::Continuous(on));
        }
        if let Some(text) = continuous.and_then(model::continuous_text) {
            ui.weak(text);
        }
    });
    affected_section(ui, m, acts);
    if let Some(e) = &m.error {
        ui.colored_label(c.error, e);
    }
    if m.projects.is_empty() {
        ui.add_space(sp.m);
        ui.weak("No project here has a tests provider.");
        coverage_section(ui, m, acts);
        return;
    }
    let mut filter = m.filter.clone();
    let field = ui.add(
        egui::TextEdit::singleline(&mut filter)
            .hint_text("Filter tests")
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter tests"));
    if filter != m.filter {
        acts.push(Act::Filter(filter));
    }

    let rows = m.rows();
    let h = row_height(ui);
    let detail_room = if selected.as_ref().is_some_and(|s| !s.1.is_empty()) {
        h * 6.0
    } else {
        0.0
    };
    let runs_room = (m.runs.len().min(3) as f32 + 2.0) * h;
    let tree_height = (ui.available_height() - detail_room - runs_room).max(h * 4.0);
    egui::ScrollArea::vertical()
        .id_salt("tests-tree")
        .max_height(tree_height)
        .auto_shrink([false, true])
        .show_rows(ui, h, rows.len(), |ui, range| {
            let tab = rows
                .iter()
                .position(|r| Some(m.key(r)) == selected)
                .unwrap_or(0);
            for i in range {
                row(ui, m, menu, labels, &rows, i, i == tab, h, acts);
            }
        });

    if let Some((project, n)) = m.selected_node() {
        ui.separator();
        let key = (project.id.clone(), n.item.id.clone());
        ui.horizontal_wrapped(|ui| {
            ui.strong(&n.item.label);
            ui.weak(model::status_text(n));
            if let Some(d) = n.duration {
                ui.weak(model::duration_text(d));
            }
        });
        if let Some(text) = model::flaky_text(n) {
            ui.colored_label(c.warning, text);
        }
        if !n.records.is_empty() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            egui::CollapsingHeader::new(format!("History ({})", n.records.len()))
                .id_salt("tests-history")
                .show(ui, |ui| {
                    for line in model::history_lines(n, now) {
                        ui.weak(line);
                    }
                });
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Run").clicked() {
                acts.push(Act::Run(key.clone()));
            }
            if ui.button("Debug").clicked() {
                acts.push(Act::Debug(key.clone()));
            }
            if ui.button("Run with Coverage").clicked() {
                acts.push(Act::Coverage(key.clone()));
            }
            if lab
                && n.item.kind == ide_core::languages::testing::TestKind::Test
                && ui.button("Investigate").clicked()
            {
                acts.push(Act::Investigate(key.clone()));
            }
            if let Some((path, line)) = &n.location
                && ui.button("Go to Test").clicked()
            {
                acts.push(Act::Open(path.clone(), Some(*line)));
            }
            if let Some(path) = &n.failure_location
                && ui.button("Go to Failure").clicked()
            {
                acts.push(Act::Open(path.clone(), n.failure_line));
            }
        });
        if let Some(msg) = &n.message {
            ui.colored_label(c.error, msg);
        }
        if let Some(details) = &n.details {
            egui::ScrollArea::vertical()
                .id_salt("tests-details")
                .max_height(h * 3.0)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(details).monospace()).wrap());
                });
        }
    }

    ui.separator();
    coverage_section(ui, m, acts);
    if !m.runs.is_empty() {
        ui.label(egui::RichText::new("Runs").strong());
        for r in &m.runs {
            ui.weak(model::run_text(r, &m.project_label(&r.project)));
        }
    }
}

/// A choice among coverage results: what it is for, what none of them
/// means, and the one in force. The result `without` is not offered.
fn result_choice(
    ui: &mut egui::Ui,
    results: &[CoverageRun],
    (label, none, chosen): (&str, &str, Option<CoverageRunId>),
    without: Option<CoverageRunId>,
) -> Option<Option<CoverageRunId>> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let name = |id: Option<CoverageRunId>| {
        let run = results.iter().find(|r| Some(r.id) == id);
        run.map_or(none.to_owned(), |r| model::result_name(r, now))
    };
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(label)
            .selected_text(name(chosen))
            .show_ui(ui, |ui| {
                let offered = results.iter().map(|r| Some(r.id));
                let offered = offered.filter(|id| without.is_none() || *id != without);
                for id in std::iter::once(None).chain(offered) {
                    if ui.selectable_label(id == chosen, name(id)).clicked() {
                        picked = Some(id);
                    }
                }
            })
            .response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label));
    });
    picked
}

/// The latest coverage result and the last comparison: shown also when
/// no project has a tests provider (an imported report).
fn coverage_section(ui: &mut egui::Ui, m: &TestsView, acts: &mut Vec<Act>) {
    if let Some(cov) = &m.coverage {
        ui.label(egui::RichText::new("Coverage").strong());
        ui.weak(model::coverage_text(&cov.run));
        if m.results.len() > 1 {
            let shown = ("In the editor", "The newest", m.chosen);
            if let Some(run) = result_choice(ui, &m.results, shown, None) {
                acts.push(Act::ShowCoverage(run));
            }
            let current = m.chosen.or(m.results.first().map(|r| r.id));
            let with = ("Compare lines with", "Nothing", m.baseline);
            if let Some(run) = result_choice(ui, &m.results, with, current) {
                acts.push(Act::CompareWith(run));
            }
        }
        egui::CollapsingHeader::new(format!("Files ({})", cov.files.len()))
            .id_salt("tests-coverage-files")
            .show(ui, |ui| {
                for f in &cov.files {
                    let text = format!(
                        "{} · lines {}{}",
                        f.path.display(),
                        model::ratio_text(f.totals.lines),
                        if f.stale { " · changed since" } else { "" }
                    );
                    if ui.link(text).clicked() {
                        acts.push(Act::Open(f.path.clone(), None));
                    }
                }
            });
    }
    if !m.coverage_history.is_empty() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        egui::CollapsingHeader::new("Coverage History")
            .id_salt("tests-coverage-history")
            .show(ui, |ui| {
                for (project, records) in &m.coverage_history {
                    ui.label(project);
                    for r in records.iter().rev() {
                        ui.weak(model::coverage_record_text(r, now));
                    }
                }
            });
    }
    if let Some(c) = &m.comparison {
        ui.label(egui::RichText::new("Coverage Comparison").strong());
        for line in model::comparison_lines(c) {
            ui.weak(line);
        }
    }
}

/// Find Affected Tests, and the latest answer with each test's basis.
fn affected_section(ui: &mut egui::Ui, m: &TestsView, acts: &mut Vec<Act>) {
    use ide_core::test_explorer::AffectedState;
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("Find Affected Tests")
            .on_hover_text("Tests likely affected by the files version control lists as changed")
            .clicked()
        {
            acts.push(Act::FindAffected);
        }
        match &m.affected {
            Some(AffectedState::Computing) => {
                ui.weak("Finding affected tests…");
            }
            Some(AffectedState::Failed(why)) => {
                ui.weak(why);
            }
            Some(AffectedState::Ready(a))
                if !a.tests.is_empty() && ui.button("Run Affected Tests").clicked() =>
            {
                acts.push(Act::RunAffected);
            }
            _ => {}
        }
    });
    if let Some(AffectedState::Ready(a)) = &m.affected {
        egui::CollapsingHeader::new(model::affected_summary(a))
            .id_salt("tests-affected")
            .show(ui, |ui| {
                for t in &a.tests {
                    ui.weak(model::affected_text(t));
                }
            });
    }
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    m: &TestsView,
    menu: &[ide_core::commands::MenuItem],
    labels: &mut Labels,
    rows: &[Row],
    i: usize,
    tab_stop: bool,
    h: f32,
    acts: &mut Vec<Act>,
) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let r = &rows[i];
    let key = m.key(r);
    let p = &m.projects[r.project];
    let (name, status, tone) = match r.node {
        None => (
            model::project_name(&p.project),
            model::counts_text(&model::counts(&p.nodes)),
            None,
        ),
        Some(i) => (
            p.nodes[i].item.label.clone(),
            model::row_status(p, i),
            Some(p.tones[i]),
        ),
    };
    let selected = m.selected.as_ref() == Some(&key);
    let out = components::tree_row(
        ui,
        egui::Id::unique(("sorite-", "tests-row", &key)),
        h,
        &format!("{name}, {status}"),
        r.depth + 1,
        r.has_children.then_some(!r.collapsed),
        selected,
        tab_stop,
    );
    let indent = r.depth as f32 * t.sizes.indent;
    let icon = t.sizes.icon;
    let mut x = out.rect.left() + t.spacing.s + indent;
    if r.has_children {
        let at = egui::Rect::from_min_size(
            egui::pos2(x, out.rect.center().y - icon / 2.0),
            egui::vec2(icon, icon),
        );
        let chevron = if r.collapsed {
            Icon::Chevron
        } else {
            Icon::Down
        };
        icons::paint(ui.painter(), at, chevron, c.muted);
    }
    x += icon + t.spacing.xs;
    let (glyph, color) = match tone {
        None => (Icon::Box, c.muted),
        Some(Tone::Passed) => (Icon::Check, c.success),
        Some(Tone::Failed) => (Icon::Close, c.error),
        Some(Tone::Skipped) => (Icon::Minus, c.muted),
        Some(Tone::Unknown) => (Icon::Info, c.muted),
        Some(Tone::Running) => (Icon::Clock, c.accent),
    };
    let at = egui::Rect::from_min_size(
        egui::pos2(x, out.rect.center().y - icon / 2.0),
        egui::vec2(icon, icon),
    );
    icons::paint(ui.painter(), at, glyph, color);
    x += icon + t.spacing.xs;
    let status_color = match tone {
        Some(Tone::Failed) => c.error,
        _ => c.muted,
    };
    paint_texts(
        ui,
        labels,
        out.rect,
        x - out.rect.left() - t.spacing.s,
        &[(&name, c.text), (&status, status_color)],
    );
    let next = match out.key {
        Some(TreeKey::Down) => rows.get(i + 1),
        Some(TreeKey::Up) => i.checked_sub(1).and_then(|j| rows.get(j)),
        _ => None,
    };
    if let Some(n) = next {
        acts.push(Act::Select(m.key(n)));
    }
    match out.key {
        Some(TreeKey::Right) if r.has_children && r.collapsed => {
            acts.push(Act::Toggle(key.clone()))
        }
        Some(TreeKey::Left) if r.has_children && !r.collapsed => {
            acts.push(Act::Toggle(key.clone()))
        }
        Some(TreeKey::Enter) => acts.push(Act::Run(key.clone())),
        _ => {}
    }
    if out.response.clicked() {
        if r.has_children
            && ui
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|pos| pos.x < out.rect.left() + t.spacing.s + indent + icon)
        {
            acts.push(Act::Toggle(key.clone()));
        }
        acts.push(Act::Select(key.clone()));
    }
    if out.response.double_clicked()
        && let Some(n) = r.node
        && let Some((path, line)) = &p.nodes[n].location
    {
        acts.push(Act::Open(path.clone(), Some(*line)));
    }
    out.response.context_menu(|ui| {
        for item in menu {
            let enabled = item.availability == ide_core::commands::Availability::Available;
            let button = ui.add_enabled(enabled, egui::Button::new(&item.title));
            let button = match &item.availability {
                ide_core::commands::Availability::Unavailable(why) => {
                    button.on_disabled_hover_text(why)
                }
                _ => button,
            };
            if button.clicked() {
                acts.push(Act::Command(key.clone(), item.id.clone()));
                ui.close();
            }
        }
    });
}
