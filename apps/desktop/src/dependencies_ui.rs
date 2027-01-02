//! The Dependencies tool window (Phase 3 028 and 029): draws
//! `ide_workbench::model::dependencies_view` over the core's dependency
//! graphs and package operations. Package names come from manifests and
//! registries, so they are laid out by the editor view's text engine.
//! Every operation is a plan first: nothing runs until the person reads it
//! and runs it, with the consent it asks for; a change opens for review.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::architecture_graphs::Scope;
use ide_core::dependencies::{DependencyKind, ResolveState, Spot};
use ide_core::languages::packages::PackageRequest;
use ide_core::package_ops::PackageRunState;
use ide_workbench::model::dependencies_view::{self as model, DependenciesView, Row};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::tests_view;

use super::SoriteApp;
use crate::components::{self, ToolItem, TreeKey, paint_texts, row_height};
use crate::labels::Labels;
use crate::{icons, style};

enum Act {
    Project(String),
    Graph(String),
    Resolve,
    CancelResolve,
    Plan(PackageRequest),
    PlanSelected { remove: bool },
    Run(u64),
    Discard(u64),
    Cancel(u64),
    Review(u64),
    Consent(bool, bool),
    Search(String),
    Version(String),
    Kind(DependencyKind),
    Select(Vec<usize>),
    Toggle(Vec<usize>),
    Open(Spot),
    UpgradeImpact(String),
}

impl SoriteApp {
    pub(super) fn follow_dependencies(&mut self) {
        let shown = self.shell_view_shown("dependencies");
        self.dependencies.follow(&mut self.ide, shown);
    }

    pub(super) fn dependencies_view(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let locations = self
            .dependencies
            .project
            .clone()
            .zip(self.dependencies.selected_package())
            .map(|(p, i)| self.ide.dependency_locations(&p, i))
            .unwrap_or_default();
        let show_impact = self.ide.change_impact_enabled();
        // An upgrade's impact (P4-030) above the graph.
        self.change_impact_section(ui, super::change_impact_ui::Place::Dependencies);
        show(
            ui,
            &self.dependencies,
            &locations,
            show_impact,
            self.ide.architecture_on(),
            &mut self.labels,
            &mut acts,
        );
        for act in acts {
            let d = &mut self.dependencies;
            match act {
                Act::Project(p) => d.choose_project(p),
                Act::Graph(project) => self.show_graph_of(Scope::Project(project)),
                Act::Resolve => d.resolve(&mut self.ide),
                Act::CancelResolve => d.cancel_resolve(&mut self.ide),
                Act::Plan(r) => d.plan(&mut self.ide, r),
                Act::PlanSelected { remove } => d.plan_selected(&mut self.ide, remove),
                Act::Run(p) => d.run_plan(&mut self.ide, p),
                Act::Discard(p) => d.discard_plan(&mut self.ide, p),
                Act::Cancel(r) => d.cancel_run(&mut self.ide, r),
                Act::Review(id) => {
                    let proposal =
                        d.runs
                            .iter()
                            .find(|r| r.id == id)
                            .and_then(|r| match &r.state {
                                PackageRunState::Proposed(p) => Some((**p).clone()),
                                _ => None,
                            });
                    if let Some(p) = proposal {
                        self.review(p);
                    }
                }
                Act::Consent(network, code) => {
                    d.consent.network = network;
                    d.consent.code = code;
                }
                Act::Search(s) => d.search = s,
                Act::Version(v) => d.add_version = v,
                Act::Kind(k) => d.add_kind = Some(k),
                Act::Select(p) => d.selected = Some(p),
                Act::Toggle(p) => d.toggle(p),
                Act::Open(spot) => self.open_spot(&spot),
                Act::UpgradeImpact(package) => {
                    if let Some(project) = d.project.clone()
                        && let Err(e) = self.ide.request_change_impact(
                            ide_core::change_impact::ImpactSource::Upgrade { project, package },
                        )
                    {
                        self.notify(ide_core::Notice::Warning(e));
                    }
                }
            }
        }
    }

    /// Open a dependency file with the place selected.
    fn open_spot(&mut self, spot: &Spot) {
        match self.ide.open_file(&spot.path) {
            Ok(doc) => {
                self.show_document(doc);
                self.ide.set_selection(
                    doc,
                    ide_core::text::Selection::new(spot.chars.start, spot.chars.end),
                );
                self.views.entry(doc).or_default().scroll_to_caret = true;
            }
            Err(err) => self.notify(ide_core::Notice::Warning(err.to_string())),
        }
    }
}

fn show(
    ui: &mut egui::Ui,
    m: &DependenciesView,
    locations: &[Spot],
    show_impact: bool,
    graph: bool,
    labels: &mut Labels,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    let sp = style::spacing(ui.ctx());
    if m.projects.is_empty() {
        ui.add_space(sp.m);
        ui.weak("No project here has a dependencies provider.");
        return;
    }
    let current = m.current();
    ui.horizontal_wrapped(|ui| {
        let chosen = m.project.clone().unwrap_or_default();
        let name = |p: &ide_core::dependencies::DependencyProject| {
            tests_view::folder_label(&p.id, &p.root, &p.language)
        };
        let shown = m
            .projects
            .iter()
            .find(|p| p.id == chosen)
            .map_or_else(|| chosen.clone(), name);
        egui::ComboBox::from_id_salt("dependencies-project")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for p in &m.projects {
                    if ui.selectable_label(p.id == chosen, name(p)).clicked() {
                        acts.push(Act::Project(p.id.clone()));
                    }
                }
            })
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Project"));
        if graph && current.is_some() && ui.button("Show Graph").clicked() {
            acts.push(Act::Graph(chosen.clone()));
        }
        let resolving = current.is_some_and(|p| p.resolve == ResolveState::Running);
        if resolving {
            if ui.button("Cancel Resolution").clicked() {
                acts.push(Act::CancelResolve);
            }
        } else if ui
            .button("Resolve")
            .on_hover_text("Ask the project's tool for its resolution (runs workspace code)")
            .clicked()
        {
            acts.push(Act::Resolve);
        }
    });
    if let Some(p) = current {
        ui.weak(model::project_text(p));
    }
    let items = [
        ToolItem {
            icon: Icon::Refresh,
            name: "Check for Outdated Packages",
            shortcut: None,
            priority: 9,
            enabled: true,
        },
        ToolItem {
            icon: Icon::Shield,
            name: "Audit Packages",
            shortcut: None,
            priority: 8,
            enabled: true,
        },
        ToolItem {
            icon: Icon::Down,
            name: "Restore Packages",
            shortcut: None,
            priority: 7,
            enabled: true,
        },
    ];
    match components::toolbar(ui, "dependencies", &items) {
        Some(0) => acts.push(Act::Plan(PackageRequest::Outdated)),
        Some(1) => acts.push(Act::Plan(PackageRequest::Audit)),
        Some(2) => acts.push(Act::Plan(PackageRequest::Restore)),
        _ => {}
    }
    ui.horizontal_wrapped(|ui| {
        let mut search = m.search.clone();
        let field = ui.add(
            egui::TextEdit::singleline(&mut search)
                .hint_text("Package name")
                .desired_width(style::sizes(ui.ctx()).field_narrow),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Package name"));
        if search != m.search {
            acts.push(Act::Search(search));
        }
        let name = m.search.trim().to_owned();
        if ui
            .add_enabled(!name.is_empty(), egui::Button::new("Search"))
            .clicked()
        {
            acts.push(Act::Plan(PackageRequest::Search { query: name }));
        }
        let mut version = m.add_version.clone();
        let field = ui.add(
            egui::TextEdit::singleline(&mut version)
                .hint_text("Version (optional)")
                .desired_width(style::sizes(ui.ctx()).field_narrow / 2.0),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Version"));
        if version != m.add_version {
            acts.push(Act::Version(version));
        }
        let kind = m.add_kind.unwrap_or(DependencyKind::Normal);
        egui::ComboBox::from_id_salt("dependencies-kind")
            .selected_text(kind.label())
            .show_ui(ui, |ui| {
                for k in [
                    DependencyKind::Normal,
                    DependencyKind::Dev,
                    DependencyKind::Build,
                    DependencyKind::Optional,
                    DependencyKind::Peer,
                ] {
                    if ui.selectable_label(k == kind, k.label()).clicked() {
                        acts.push(Act::Kind(k));
                    }
                }
            })
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Dependency kind"));
        if let Some(add) = m.add_request()
            && ui.button("Add").clicked()
        {
            acts.push(Act::Plan(add));
        }
    });
    if let Some(e) = &m.error {
        ui.colored_label(c.error, e);
    }

    for plan in &m.plans {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.strong(&plan.label);
            for cmd in &plan.commands {
                ui.label(egui::RichText::new(cmd).monospace());
            }
            if !plan.edits.is_empty() {
                ui.weak(format!("Edits: {}", plan.edits.join(", ")));
            }
            ui.weak(model::preview_text(&plan.preview));
            ui.weak(format!("Needs: {}", plan.requires));
            for note in &plan.notes {
                ui.add(egui::Label::new(egui::RichText::new(note).weak()).wrap());
            }
            let (need_net, _) = model::needs(plan);
            let (mut net, mut code) = (m.consent.network, m.consent.code);
            if need_net
                && ui
                    .checkbox(&mut net, "Allow it to reach the network")
                    .changed()
            {
                acts.push(Act::Consent(net, code));
            }
            if let Some(what) = &plan.hooks
                && ui
                    .checkbox(&mut code, format!("Allow it to run code ({what})"))
                    .changed()
            {
                acts.push(Act::Consent(net, code));
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        model::consented(plan, m.consent),
                        egui::Button::new(format!("Run {}", plan.label)),
                    )
                    .clicked()
                {
                    acts.push(Act::Run(plan.id));
                }
                if ui.button("Discard").clicked() {
                    acts.push(Act::Discard(plan.id));
                }
            });
        });
    }

    let rows = m.rows();
    let h = row_height(ui);
    let below = if m.selected.is_some() { h * 7.0 } else { 0.0 } + (m.runs.len() as f32 + 1.0) * h;
    let tree_height = (ui.available_height() - below).max(h * 4.0);
    match &m.graph {
        None => {
            ui.weak("Reading the project's files…");
        }
        Some(view) => {
            egui::ScrollArea::vertical()
                .id_salt("dependencies-tree")
                .max_height(tree_height)
                .auto_shrink([false, true])
                .show_rows(ui, h, rows.len(), |ui, range| {
                    let tab = rows
                        .iter()
                        .position(|r| Some(&r.path) == m.selected.as_ref())
                        .unwrap_or(0);
                    for i in range {
                        row(ui, m, view, labels, &rows, i, i == tab, h, acts);
                    }
                });
            if rows.len() >= model::MAX_ROWS {
                ui.weak("More rows than are shown; fold some to see the rest.");
            }
            for note in &view.graph.notes {
                ui.weak(note);
            }
            if let Some(i) = m.selected_package()
                && let Some(p) = view.graph.packages.get(i)
            {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&p.name);
                    if let Some(v) = &p.version {
                        ui.weak(v);
                    }
                    ui.weak(model::origin_text(&p.origin));
                });
                if let Some(d) = &p.info.description {
                    ui.add(egui::Label::new(d).wrap());
                }
                if let Some(l) = &p.info.license {
                    ui.weak(format!("Licence: {l}"));
                }
                for spot in locations {
                    let name = spot.path.file_name().map_or_else(
                        || spot.path.display().to_string(),
                        |n| n.display().to_string(),
                    );
                    if ui.link(format!("Written in {name}")).clicked() {
                        acts.push(Act::Open(spot.clone()));
                    }
                }
                if p.origin != ide_core::dependencies::Origin::Member {
                    ui.horizontal(|ui| {
                        if show_impact
                            && ui
                                .button("Upgrade Impact")
                                .on_hover_text(
                                    "Versions, advisories, links and the files that import it",
                                )
                                .clicked()
                        {
                            acts.push(Act::UpgradeImpact(p.name.clone()));
                        }
                        if ui.button("Update").clicked() {
                            acts.push(Act::PlanSelected { remove: false });
                        }
                        if ui.button("Remove").clicked() {
                            acts.push(Act::PlanSelected { remove: true });
                        }
                    });
                }
            }
        }
    }

    if !m.runs.is_empty() {
        ui.separator();
        ui.label(egui::RichText::new("Operations").strong());
        for r in &m.runs {
            ui.horizontal_wrapped(|ui| {
                ui.weak(model::run_text(r));
                match &r.state {
                    PackageRunState::Running if ui.button("Cancel").clicked() => {
                        acts.push(Act::Cancel(r.id));
                    }
                    PackageRunState::Proposed(_) if ui.button("Review Changes").clicked() => {
                        acts.push(Act::Review(r.id));
                    }
                    _ => {}
                }
            });
            if let PackageRunState::Answered(a) = &r.state {
                let lines = model::answer_lines(a);
                if !lines.is_empty() {
                    egui::CollapsingHeader::new(format!("Results ({})", lines.len()))
                        .id_salt(("dependencies-run", r.id))
                        .show(ui, |ui| {
                            for l in &lines {
                                ui.add(egui::Label::new(l).wrap());
                            }
                        });
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    m: &DependenciesView,
    view: &ide_core::dependencies::DependencyView,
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
    let text = model::row_text(view, r);
    let depth = r.path.len() - 1;
    let out = components::tree_row(
        ui,
        egui::Id::unique(("sorite-", "dependency-row", &r.path)),
        h,
        &text,
        depth + 1,
        r.has_children.then_some(r.expanded),
        m.selected.as_ref() == Some(&r.path),
        tab_stop,
    );
    let indent = depth as f32 * t.sizes.indent;
    let icon = t.sizes.icon;
    let x = out.rect.left() + t.spacing.s + indent;
    if r.has_children {
        let at = egui::Rect::from_min_size(
            egui::pos2(x, out.rect.center().y - icon / 2.0),
            egui::vec2(icon, icon),
        );
        let chevron = if r.expanded {
            Icon::Down
        } else {
            Icon::Chevron
        };
        icons::paint(ui.painter(), at, chevron, c.muted);
    }
    let color = if r.cycle { c.muted } else { c.text };
    paint_texts(
        ui,
        labels,
        out.rect,
        indent + icon + t.spacing.xs,
        &[(&text, color)],
    );
    let next = match out.key {
        Some(TreeKey::Down) => rows.get(i + 1),
        Some(TreeKey::Up) => i.checked_sub(1).and_then(|j| rows.get(j)),
        _ => None,
    };
    if let Some(n) = next {
        acts.push(Act::Select(n.path.clone()));
    }
    match out.key {
        Some(TreeKey::Right) if r.has_children && !r.expanded => {
            acts.push(Act::Toggle(r.path.clone()))
        }
        Some(TreeKey::Left) if r.has_children && r.expanded => {
            acts.push(Act::Toggle(r.path.clone()))
        }
        _ => {}
    }
    if out.response.clicked() {
        if r.has_children
            && ui
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|pos| pos.x < x + icon)
        {
            acts.push(Act::Toggle(r.path.clone()));
        }
        acts.push(Act::Select(r.path.clone()));
    }
}
