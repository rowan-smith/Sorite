//! The Architecture tool window and diagram tab (P4-031, P4E-002): draw
//! the toolkit-free model of `ide_workbench::model::architecture` over
//! what the core answers ([`ide_core::architecture_graphs`]).
//!
//! The core is asked while the window or the tab is drawn, and answers on
//! a background lane; nothing runs while both are hidden, and the answer
//! is forgotten once the tab is closed.

use std::sync::Arc;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::architecture_graphs::tools::export::Format;
use ide_core::architecture_graphs::tools::layout::{NODE_H, NODE_W, Step};
use ide_core::architecture_graphs::{Drawn, SHOW_PACKAGES, Scope, Standing};
use ide_workbench::model::architecture::{self as model, ArchitectureView};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::shell::TabKey;

use super::SoriteApp;
use crate::{components, icons, style};

/// The window's and the tab's state.
#[derive(Default)]
pub(crate) struct ArchitectureUi {
    pub(crate) view: ArchitectureView,
    /// Show the tool window once it is offered (Show Architecture ran
    /// before the project model was ready).
    pub(crate) show_window: bool,
    /// Scale the diagram to the room it has when it is drawn next.
    fit: bool,
    /// The chosen node was not chosen in the diagram: bring it in sight.
    reveal: bool,
}

/// What was asked for in one of the two.
enum Act {
    /// The nodes are those of the whole graph.
    Open(usize),
    OpenRelation(usize, usize),
    Choose(usize),
    Near(usize, bool, bool),
    Start(usize),
    TraceTo(usize),
    Fold(String, bool),
    Diagram,
    Check,
    Compare(String),
    EndCompare,
    Export(Format),
}

/// Space around the diagram.
const PAD: f32 = 16.0;
/// How much of the height facts about one node take at most.
const FACTS_SHARE: f32 = 0.4; // not a size: a share

/// The project that a file belongs to has dependencies that are known.
fn project_name(p: &ide_core::dependencies::DependencyProject) -> String {
    ide_workbench::model::tests_view::folder_label(&p.id, &p.root, &p.language)
}

fn field(ui: &mut egui::Ui, text: &mut String, label: &str) -> egui::Response {
    let r = ui.add(egui::TextEdit::singleline(text).hint_text(label));
    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, label));
    r
}

impl SoriteApp {
    /// Carry out the command for the packages of a project. Returns
    /// whether `id` was it.
    pub(super) fn run_architecture_command(&mut self, id: &str) -> bool {
        if id != SHOW_PACKAGES {
            return false;
        }
        let active = self.active().and_then(|d| self.ide.document(d));
        let of = active.and_then(|d| self.ide.dependency_project_of(&d.path));
        // Else the one that is closest to the folder itself.
        let outer = || {
            let all = self.ide.dependency_projects().into_iter();
            all.min_by_key(|p| p.root.components().count())
                .map(|p| p.id)
        };
        match of.or_else(outer) {
            Some(project) => self.show_graph_of(Scope::Project(project)),
            None => self.notify(Notice::Info(
                "No project here has dependencies that Sorite can read".into(),
            )),
        }
        true
    }

    /// Show a graph in the diagram tab and the tool window.
    pub(super) fn show_graph_of(&mut self, scope: Scope) {
        self.architecture.view.show(scope);
        self.architecture.show_window = true;
        self.shell.open(TabKey::Architecture);
    }

    /// Forget the graph once neither the window nor the tab is there.
    pub(super) fn rest_architecture(&mut self) {
        if self.ide.architecture_shown()
            && !self.shell_view_shown(model::ARCHITECTURE_VIEW)
            && !(self.shell.groups.groups.iter()).any(|g| g.tabs.contains(&TabKey::Architecture))
        {
            self.ide.close_architecture();
            self.architecture.view.forget();
        }
    }

    /// The controls both views share.
    fn architecture_controls(
        &mut self,
        ui: &mut egui::Ui,
        drawn: Option<&Arc<Drawn>>,
        diagram: bool,
        acts: &mut Vec<Act>,
    ) {
        let c = style::colors(ui.ctx());
        let Self {
            ide,
            architecture,
            migrations,
            ..
        } = self;
        let view = &mut architecture.view;
        ui.horizontal_wrapped(|ui| {
            let projects = ide.dependency_projects();
            let shown = match &view.question.scope {
                Scope::Workspace { .. } => "Workspace".to_owned(),
                Scope::Hierarchy => "Hierarchy".to_owned(),
                Scope::Injection => "Dependency Injection".to_owned(),
                Scope::Entities(_) => "Model of the Database".to_owned(),
                Scope::Components => "Components".to_owned(),
                Scope::Project(id) => projects
                    .iter()
                    .find(|p| p.id == *id)
                    .map_or_else(|| id.clone(), project_name),
            };
            let mut chosen = None;
            egui::ComboBox::from_id_salt("architecture-scope")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    let now = &view.question.scope;
                    let whole = matches!(now, Scope::Workspace { .. });
                    if ui.selectable_label(whole, "Workspace").clicked() && !whole {
                        chosen = Some(Scope::Workspace { packages: false });
                    }
                    if ide.hierarchy().is_some()
                        && ui
                            .selectable_label(*now == Scope::Hierarchy, "Hierarchy")
                            .clicked()
                    {
                        chosen = Some(Scope::Hierarchy);
                    }
                    if ide.injection().is_some()
                        && ui
                            .selectable_label(*now == Scope::Injection, "Dependency Injection")
                            .clicked()
                    {
                        chosen = Some(Scope::Injection);
                    }
                    if ide.components().is_some()
                        && ui
                            .selectable_label(*now == Scope::Components, "Components")
                            .clicked()
                    {
                        chosen = Some(Scope::Components);
                    }
                    let stored = Scope::Entities(migrations.set);
                    if !migrations.lines().is_empty()
                        && ui
                            .selectable_label(*now == stored, "Model of the Database")
                            .clicked()
                    {
                        chosen = Some(stored);
                    }
                    for p in &projects {
                        let scope = Scope::Project(p.id.clone());
                        let name = format!("Packages of {}", project_name(p));
                        if ui.selectable_label(*now == scope, name).clicked() {
                            chosen = Some(scope);
                        }
                    }
                })
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Graph of"));
            if let Some(scope) = chosen {
                view.show(scope);
            }
            if let Scope::Workspace { packages } = view.question.scope {
                let mut with = packages;
                if ui
                    .checkbox(&mut with, "Packages")
                    .on_hover_text("Show the packages that projects use directly")
                    .changed()
                {
                    view.with_packages(with);
                }
                if ui
                    .button("Check Boundaries")
                    .on_hover_text("Check the rules of .sorite/architecture.toml now")
                    .clicked()
                {
                    acts.push(Act::Check);
                }
            }
            if let Scope::Project(_) = view.question.scope {
                ui.checkbox(&mut view.question.own_only, "Own Only")
                    .on_hover_text("Leave out packages from outside");
                ui.menu_button("Compare", |ui| {
                    if ui.button("With Last Commit").clicked() {
                        acts.push(Act::Compare("HEAD".into()));
                        ui.close();
                    }
                    let typed = field(ui, &mut view.revision, "Branch, tag or commit");
                    let entered =
                        typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let named = view.revision.trim().to_owned();
                    let button = egui::Button::new("With This Revision");
                    let pressed = ui.add_enabled(!named.is_empty(), button).clicked();
                    if (pressed || entered) && !named.is_empty() {
                        acts.push(Act::Compare(named));
                        ui.close();
                    }
                });
            }
            if !diagram && ui.button("Open Diagram").clicked() {
                acts.push(Act::Diagram);
            }
            if let Some(drawn) = drawn {
                ui.menu_button("Export", |ui| {
                    for format in Format::ALL {
                        if ui.button(format.label()).clicked() {
                            acts.push(Act::Export(format));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Write what is shown into a new document");
                shown_menus(ui, view, drawn);
            }
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut view.question.filter, "Filter by name or group");
            ui.checkbox(&mut view.question.problems_only, "Problems Only")
                .on_hover_text("Only cycles, broken rules and packages in several versions");
        });
        let name = |key: &str| {
            let n = drawn.and_then(|d| Some((d, d.source.graph.find(key)?)));
            n.map_or_else(|| key.to_owned(), |(d, n)| model::name(d, n))
        };
        if let Some((a, b)) = view.question.between.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Ways from {} to {}", name(&a), name(&b)));
                if ui.button("Show All").clicked() {
                    view.everything();
                }
            });
        } else if let Some(focus) = view.question.focus.clone() {
            ui.horizontal_wrapped(|ui| {
                let what = match (focus.uses, focus.used_by) {
                    (true, false) => "What it uses",
                    (false, true) => "What uses it",
                    _ => "What is near it",
                };
                let steps = match focus.steps {
                    1 => "1 step".to_owned(),
                    n => format!("{n} steps"),
                };
                ui.label(format!("{}: {what}, {steps}", name(&focus.key)));
                if ui
                    .add_enabled(focus.steps > 1, egui::Button::new("Less"))
                    .clicked()
                {
                    view.further(false);
                }
                if ui.button("More").clicked() {
                    view.further(true);
                }
                if ui.button("Show All").clicked() {
                    view.everything();
                }
            });
        }
        if let Some(start) = view.start.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "Ways from {}: choose where to with Trace To Here",
                    name(&start)
                ));
                if ui.button("Cancel").clicked() {
                    view.start = None;
                }
            });
        }
        let Some(drawn) = drawn else {
            return;
        };
        let report = ide.boundary_report();
        ui.weak(model::summary(drawn, &report));
        for note in model::notes(drawn, &report) {
            ui.colored_label(c.warning, note);
        }
    }

    /// Ask for what is chosen and get the newest answer. What stands in
    /// its place is drawn here.
    fn architecture_answer(&mut self, ui: &mut egui::Ui) -> Option<Arc<Drawn>> {
        self.ide.draw_architecture(&self.architecture.view.question);
        let drawn = self.ide.drawn_architecture().cloned();
        // An answer to another graph is not shown as this one.
        let drawn =
            drawn.filter(|d| same_graph(&d.question.scope, &self.architecture.view.question.scope));
        if let (None, standing) = (&drawn, self.ide.architecture_standing()) {
            match standing {
                Standing::Nothing(why) => ui.weak(why),
                _ => ui.weak("Reading…"),
            };
        }
        drawn
    }

    /// The tool window: facts about the chosen node, and the list.
    pub(crate) fn architecture_view(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let drawn = self.ide.drawn_architecture().cloned();
        let drawn =
            drawn.filter(|d| same_graph(&d.question.scope, &self.architecture.view.question.scope));
        self.architecture_controls(ui, drawn.as_ref(), false, &mut acts);
        let drawn = self.architecture_answer(ui);
        self.architecture_older(ui, &mut acts);
        if let Some(drawn) = drawn {
            let view = &mut self.architecture.view;
            facts(ui, view, &drawn, &mut acts);
            list(ui, view, &drawn, &mut acts);
        }
        for act in acts {
            self.architecture_act(act);
        }
    }

    /// What changed since an older revision.
    fn architecture_older(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let Some(older) = self.ide.older_architecture() else {
            return;
        };
        let here = Scope::Project(older.project.clone());
        if self.architecture.view.question.scope != here {
            return;
        }
        let c = style::colors(ui.ctx());
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Since {}", older.revision));
            if ui.button("Close Comparison").clicked() {
                acts.push(Act::EndCompare);
            }
        });
        match &older.answer {
            None => {
                ui.weak("Comparing…");
            }
            Some(Err(why)) => {
                ui.colored_label(c.warning, why);
            }
            Some(Ok(found)) => {
                let changes = model::changes(older);
                if changes.is_empty() {
                    ui.label("No package and no relation changed.");
                }
                let height = ui.available_height() * FACTS_SHARE;
                egui::ScrollArea::vertical()
                    .id_salt("architecture-changes")
                    .auto_shrink([false, true])
                    .max_height(height)
                    .show(ui, |ui| {
                        for (title, lines) in changes {
                            ui.strong(title);
                            for line in lines {
                                ui.label(line);
                            }
                        }
                        for gap in &found.1 {
                            ui.weak(gap);
                        }
                    });
            }
        }
        ui.separator();
    }

    /// The diagram tab.
    pub(super) fn architecture_pane(&mut self, ui: &mut egui::Ui, _pane: usize) {
        let mut acts = Vec::new();
        let drawn = self.ide.drawn_architecture().cloned();
        let drawn =
            drawn.filter(|d| same_graph(&d.question.scope, &self.architecture.view.question.scope));
        self.architecture_controls(ui, drawn.as_ref(), true, &mut acts);
        ui.separator();
        let drawn = self.architecture_answer(ui);
        if self.architecture.show_window
            && ide_workbench::model::shell::offered(&self.ide, model::ARCHITECTURE_VIEW, &|_| false)
        {
            self.architecture.show_window = false;
            self.show_view(model::ARCHITECTURE_VIEW);
        }
        if let Some(drawn) = drawn {
            if drawn.part.graph.nodes.is_empty() {
                if drawn.left_out.is_none() {
                    ui.weak("Nothing here matches.");
                }
            } else {
                diagram(ui, &mut self.architecture, &drawn, &mut acts);
            }
        }
        for act in acts {
            self.architecture_act(act);
        }
    }

    fn architecture_act(&mut self, act: Act) {
        let key = |app: &Self, n: usize| {
            let drawn = app.ide.drawn_architecture()?;
            Some(drawn.source.graph.nodes.get(n)?.key.clone())
        };
        match act {
            Act::Open(n) => {
                let events = self.ide.open_architecture_node(n);
                self.handle_ide_events(events);
            }
            Act::OpenRelation(a, b) => {
                let events = self.ide.open_architecture_relation(a, b);
                self.handle_ide_events(events);
            }
            Act::Choose(n) => {
                self.architecture.view.selected = key(self, n);
                self.architecture.reveal = true;
            }
            Act::Near(n, uses, used_by) => {
                if let Some(key) = key(self, n) {
                    self.architecture.view.near(&key, uses, used_by);
                }
            }
            Act::Start(n) => self.architecture.view.start = key(self, n),
            Act::TraceTo(n) => {
                if let Some(key) = key(self, n) {
                    self.architecture.view.trace_to(&key);
                }
            }
            Act::Fold(group, fold) => {
                let folded = &mut self.architecture.view.question.folded;
                match fold {
                    true => folded.insert(group),
                    false => folded.remove(&group),
                };
            }
            Act::Diagram => self.shell.open(TabKey::Architecture),
            Act::Check => {
                if let Err(err) = self.ide.check_boundaries() {
                    self.notify(Notice::Info(err));
                }
            }
            Act::Compare(revision) => {
                if let Scope::Project(project) = &self.architecture.view.question.scope {
                    let project = project.clone();
                    self.ide.compare_architecture(&project, &revision);
                }
            }
            Act::EndCompare => self.ide.end_architecture_comparison(),
            Act::Export(format) => {
                if let Some((doc, holds)) = self.ide.export_architecture(format) {
                    self.show_document(doc);
                    self.notify(Notice::Info(format!(
                        "{holds} Nothing is written until you save it."
                    )));
                }
            }
        }
    }

    /// Close the diagram tab in `group`.
    pub(super) fn close_architecture_tab(&mut self, group: usize) {
        self.shell.close_tab(group, TabKey::Architecture, None);
    }
}

/// With and without packages it is the same graph of the workspace.
fn same_graph(a: &Scope, b: &Scope) -> bool {
    a == b || matches!((a, b), (Scope::Workspace { .. }, Scope::Workspace { .. }))
}

/// Which relations are shown, and which groups as one.
fn shown_menus(ui: &mut egui::Ui, view: &mut ArchitectureView, drawn: &Drawn) {
    let relations = model::relations(drawn);
    if relations.len() > 1 {
        ui.menu_button("Relations", |ui| {
            for relation in relations {
                let mut on = !view.question.without.contains(&relation);
                if ui.checkbox(&mut on, relation.label()).changed() {
                    match on {
                        true => view.question.without.remove(&relation),
                        false => view.question.without.insert(relation),
                    };
                }
            }
        });
    }
    let groups = model::groups(drawn);
    if !groups.is_empty() {
        ui.menu_button("Groups", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Show Each as One").clicked() {
                    let all = groups.iter().map(|(g, _)| g.clone());
                    view.question.folded = all.collect();
                }
                if ui.button("Open All").clicked() {
                    view.question.folded.clear();
                }
            });
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (group, count) in groups {
                    let mut one = view.question.folded.contains(&group);
                    if ui
                        .checkbox(&mut one, format!("{group} ({count})"))
                        .on_hover_text("Show this group as one")
                        .changed()
                    {
                        match one {
                            true => view.question.folded.insert(group),
                            false => view.question.folded.remove(&group),
                        };
                    }
                }
            });
        });
    }
}

/// What can be done with a node, in its menu and beside its facts.
fn node_actions(
    ui: &mut egui::Ui,
    view: &ArchitectureView,
    drawn: &Drawn,
    n: usize,
    acts: &mut Vec<Act>,
) {
    let source = &drawn.source;
    let counts = |way| !source.near.of_node(n, way).is_empty();
    use ide_core::architecture_graphs::tools::walk::Way;
    let (uses, used_by) = (counts(Way::Uses), counts(Way::UsedBy));
    let mut act = |ui: &mut egui::Ui, on: bool, name: &str, act: Act| {
        if ui.add_enabled(on, egui::Button::new(name)).clicked() {
            acts.push(act);
            ui.close();
        }
    };
    act(ui, true, "Go to Declaration", Act::Open(n));
    act(ui, uses, "Show What It Uses", Act::Near(n, true, false));
    act(ui, used_by, "Show What Uses It", Act::Near(n, false, true));
    act(
        ui,
        uses || used_by,
        "Show What Is Near It",
        Act::Near(n, true, true),
    );
    let started = (view.start.as_deref()).is_some_and(|s| s != source.graph.nodes[n].key);
    act(ui, uses, "Trace From Here", Act::Start(n));
    if started {
        act(ui, true, "Trace To Here", Act::TraceTo(n));
    }
    if let Some(group) = &source.graph.nodes[n].group {
        let folded = view.question.folded.contains(group);
        let name = match folded {
            true => "Open Its Group",
            false => "Show Its Group as One",
        };
        act(ui, true, name, Act::Fold(group.clone(), !folded));
    }
}

/// Facts about the chosen node.
fn facts(ui: &mut egui::Ui, view: &mut ArchitectureView, drawn: &Arc<Drawn>, acts: &mut Vec<Act>) {
    let (Some(n), Some(counts)) = (view.chosen(drawn), view.counts(drawn)) else {
        return;
    };
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong(model::name(drawn, n));
        ui.menu_button("Actions", |ui| node_actions(ui, view, drawn, n, acts));
    });
    for line in model::about(drawn, n, &counts) {
        ui.label(line);
    }
    ui.separator();
}

/// The list: what the diagram shows, for the keyboard and for readers.
fn list(ui: &mut egui::Ui, view: &mut ArchitectureView, drawn: &Arc<Drawn>, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    let sections = view.sections(drawn);
    let mut toggle = None;
    if sections.is_empty() {
        ui.weak("Nothing here matches.");
    }
    egui::ScrollArea::vertical()
        .id_salt("architecture")
        .auto_shrink(false)
        .show(ui, |ui| {
            for section in sections.iter() {
                let folded = view.collapsed.contains(&section.title);
                let title = format!("{} ({})", section.title, section.rows.len() + section.more);
                let button = egui::Button::new(egui::RichText::new(title).strong()).frame(false);
                let hint = if folded { "Show" } else { "Hide" };
                if ui.add(button).on_hover_text(hint).clicked() {
                    toggle = Some(section.title.clone());
                }
                if folded {
                    continue;
                }
                for row in &section.rows {
                    list_row(ui, row, view, drawn, &c, acts);
                }
                if section.more > 0 {
                    ui.weak(format!("{} more; filter to see them", section.more));
                }
            }
        });
    if let Some(t) = toggle
        && !view.collapsed.remove(&t)
    {
        view.collapsed.insert(t);
    }
}

fn list_row(
    ui: &mut egui::Ui,
    row: &model::UnitRow,
    view: &ArchitectureView,
    drawn: &Drawn,
    c: &style::Colors,
    acts: &mut Vec<Act>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(ui.spacing().indent);
        let mut text = egui::RichText::new(&row.name);
        if row.violation {
            text = text.color(c.warning);
        } else if row.cycle {
            text = text.color(c.error);
        }
        let link = ui.link(text).on_hover_text("Go to where it is declared");
        if link.clicked() {
            acts.push(Act::Choose(row.unit));
            acts.push(Act::Open(row.unit));
        }
        components::context_menu(ui, &link, |ui| {
            node_actions(ui, view, drawn, row.unit, acts);
        });
        ui.weak(&row.detail);
        if row.cycle {
            ui.colored_label(c.error, "in a cycle");
        }
        if row.versions > 1 {
            ui.colored_label(c.warning, format!("{} versions", row.versions));
        }
    });
    if row.uses.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.add_space(ui.spacing().indent * 2.0);
        ui.weak("uses");
        for edge in &row.uses {
            let name = match edge.how {
                Some(how) => format!("{} ({how})", edge.name),
                None => edge.name.clone(),
            };
            let mut text = egui::RichText::new(name);
            let hover = if edge.violation {
                text = text.color(c.warning);
                "Forbidden by a boundary rule: open the reference"
            } else if edge.cycle {
                text = text.color(c.error);
                "Part of a reference cycle: open the reference"
            } else {
                "Open the reference"
            };
            if ui.link(text).on_hover_text(hover).clicked() {
                acts.push(Act::OpenRelation(row.unit, edge.to));
            }
        }
    });
}

fn diagram(ui: &mut egui::Ui, state: &mut ArchitectureUi, drawn: &Arc<Drawn>, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    let t = style::tokens(ui.ctx());
    let (source, layout, part) = (&drawn.source, &drawn.layout, &drawn.part);
    let view = &mut state.view;
    ui.horizontal(|ui| {
        if icons::button(ui, Icon::Minus, "Zoom Out").clicked() {
            view.zoom(false);
        }
        if icons::button(ui, Icon::Plus, "Zoom In").clicked() {
            view.zoom(true);
        }
        state.fit |= ui.button("Fit").on_hover_text("Show all of it").clicked();
        ui.weak(format!("{:.0} %", view.scale() * 100.0));
    });
    if std::mem::take(&mut state.fit) {
        let room = ui.available_size() - egui::vec2(3.0 * PAD, 3.0 * PAD);
        view.fit((layout.width, layout.height), (room.x, room.y));
    }
    // At first as large as fits, and the middle of what does not.
    let begin = view.frame(drawn, ui.available_width() - 3.0 * PAD);
    let scale = view.scale();
    let middle = (layout.width * scale + 2.0 * PAD - ui.available_width()) / 2.0;
    let selected = view.chosen(drawn).and_then(|n| drawn.shown(n));
    // The first of the nodes that one of the drawn stands for.
    let first = |n: usize| part.of[n][0];
    let label = format!(
        "Architecture diagram: {} nodes. Arrow keys move, Enter goes to the declaration.{}",
        layout.nodes.len(),
        selected
            .map(|n| format!(" Selected {}", part.graph.nodes[n].name))
            .unwrap_or_default()
    );
    let mut scroll_to = None;
    let mut area = egui::ScrollArea::both()
        .id_salt("architecture-diagram")
        .auto_shrink(false);
    if begin {
        area = area.scroll_offset(egui::vec2(middle.max(0.0), 0.0));
    }
    area.show(ui, |ui| {
        let size = egui::vec2(layout.width, layout.height) * scale;
        let room = size + egui::vec2(2.0 * PAD, 2.0 * PAD);
        let (rect, response) =
            ui.allocate_exact_size(room.max(ui.available_size()), egui::Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Group, true, &label));
        let left = ((rect.width() - size.x) / 2.0).max(PAD);
        let origin = rect.min + egui::vec2(left, PAD);
        let to_screen = |p: (f32, f32)| origin + egui::vec2(p.0, p.1) * scale;
        let to_layout = |p: egui::Pos2| {
            let at = (p - origin) / scale;
            (at.x, at.y)
        };
        let clip = ui.clip_rect();
        let seen = layout.visible(to_layout(clip.min), to_layout(clip.max));
        let painter = ui.painter();
        let pairs = |a: usize, b: usize| {
            let (from, to) = (&part.of[a], &part.of[b]);
            from.iter()
                .flat_map(move |a| to.iter().map(move |b| (*a, *b)))
        };
        for &e in &seen.edges {
            let (a, b) = layout.edges[e];
            let wide = t.shape.border;
            let forbidden =
                !source.forbidden.is_empty() && pairs(a, b).any(|p| source.forbidden.contains(&p));
            let cycle =
                !source.cycles.is_empty() && pairs(a, b).any(|(a, b)| source.in_cycle(a, b));
            let (colour, width) = if forbidden {
                (c.warning, 2.0 * wide)
            } else if cycle {
                (c.error, 2.0 * wide)
            } else if selected.is_some_and(|s| s == a || s == b) {
                (c.accent, 1.5 * wide)
            } else {
                (c.muted.gamma_multiply(0.6), wide)
            };
            let line: Vec<egui::Pos2> = layout.line(e).into_iter().map(to_screen).collect();
            let (p, q) = (line[line.len() - 2], line[line.len() - 1]);
            let stroke = egui::Stroke::new(width, colour);
            // A cycle is told by its line too, not only by its colour.
            if cycle && !forbidden {
                let dash = t.spacing.s;
                painter.extend(egui::Shape::dashed_line(&line, stroke, dash, dash / 2.0));
            } else {
                painter.add(egui::Shape::line(line, stroke));
            }
            // An arrowhead where the line enters what is used.
            let along = (q - p).normalized();
            let side = egui::vec2(-along.y, along.x) * (t.spacing.s / 2.0);
            let back = q - along * t.spacing.s;
            painter.add(egui::Shape::convex_polygon(
                vec![q, back + side, back - side],
                colour,
                egui::Stroke::NONE,
            ));
        }
        let mut font = egui::TextStyle::Small.resolve(ui.style());
        let plain = font.clone();
        font.size *= scale;
        for &n in &seen.nodes {
            let b = layout.nodes[n];
            let r = egui::Rect::from_min_size(
                to_screen((b.x, b.y)),
                egui::vec2(NODE_W, NODE_H) * scale,
            );
            let of = &part.of[n];
            let breaks = (source.forbidden.iter()).any(|(a, _)| of.contains(a));
            let cycle = of.iter().any(|n| source.cycle_of[*n].is_some());
            let border = t.shape.border;
            let stroke = if Some(n) == selected {
                egui::Stroke::new(2.0 * border, c.focus)
            } else if breaks {
                egui::Stroke::new(1.5 * border, c.warning)
            } else if cycle {
                egui::Stroke::new(1.5 * border, c.error)
            } else {
                egui::Stroke::new(border, c.border)
            };
            painter.rect(r, t.shape.radius, c.panel, stroke, egui::StrokeKind::Inside);
            // Too small to be read.
            if scale < 0.5 {
                continue;
            }
            let inner = r.shrink2(egui::vec2(t.spacing.s * scale, 0.0));
            let mut left = inner.left();
            if breaks || cycle {
                let side = t.sizes.icon * scale;
                let at = egui::Rect::from_min_size(
                    egui::pos2(left, r.center().y - side / 2.0),
                    egui::vec2(side, side),
                );
                let colour = if breaks { c.warning } else { c.error };
                icons::paint(painter, at, Icon::Alert, colour);
                left += side + t.spacing.xs * scale;
            }
            let node = &part.graph.nodes[n];
            let text = match (&node.version, &node.group) {
                _ if of.len() > 1 => format!("{} ({})", node.name, of.len()),
                (Some(version), _) => format!("{} {version}", node.name),
                (None, Some(group)) => format!("{}  [{group}]", node.name),
                (None, None) => node.name.clone(),
            };
            let mut job = egui::text::LayoutJob::simple_singleline(text, font.clone(), c.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width(inner.right() - left);
            let galley = painter.layout_job(job);
            let pos = egui::pos2(left, r.center().y - galley.size().y / 2.0);
            painter.galley(pos, galley, c.text);
        }
        if seen.left_out > 0 {
            painter.text(
                clip.left_bottom() + egui::vec2(t.spacing.s, -t.spacing.s),
                egui::Align2::LEFT_BOTTOM,
                format!(
                    "{} relations in view not drawn; filter to see them",
                    seen.left_out
                ),
                plain,
                c.warning,
            );
        }
        // Pointer and keyboard.
        let hit = |pos: egui::Pos2| layout.hit(to_layout(pos));
        if response.dragged() {
            ui.scroll_with_delta(response.drag_delta());
        }
        let pressed =
            response.clicked() || response.double_clicked() || response.secondary_clicked();
        if pressed {
            response.request_focus();
            if let Some(n) = response.interact_pointer_pos().and_then(hit) {
                view.selected = Some(source.graph.nodes[first(n)].key.clone());
                if response.double_clicked() {
                    match (part.of[n].len(), &part.graph.nodes[n].group) {
                        (2.., Some(group)) => acts.push(Act::Fold(group.clone(), false)),
                        _ => acts.push(Act::Open(first(n))),
                    }
                }
            }
        }
        components::context_menu(ui, &response, |ui| match view.chosen(drawn) {
            Some(n) => node_actions(ui, view, drawn, n, acts),
            None => {
                ui.label("Choose a node first.");
            }
        });
        if let Some(pos) = response.hover_pos()
            && let Some(n) = hit(pos)
        {
            let node = &part.graph.nodes[n];
            let group = node.group.as_deref();
            let of = group.map(|g| format!(" of {g}")).unwrap_or_default();
            let then = match part.of[n].len() {
                1 => "go to its declaration",
                _ => "show what is in it",
            };
            let name = match &node.version {
                Some(v) => format!("{} {v}", node.name),
                None => node.name.clone(),
            };
            response.clone().on_hover_text(format!(
                "{name}, {}{of}\nDouble-click to {then}",
                node.kind.label()
            ));
        }
        let in_sight = |n: usize| {
            let b = layout.nodes[n];
            egui::Rect::from_min_size(to_screen((b.x, b.y)), egui::vec2(NODE_W, NODE_H) * scale)
        };
        if std::mem::take(&mut state.reveal) {
            scroll_to = selected.map(in_sight);
        }
        if response.has_focus() {
            let step = ui.input(|i| {
                [
                    (egui::Key::ArrowLeft, Step::Left),
                    (egui::Key::ArrowRight, Step::Right),
                    (egui::Key::ArrowUp, Step::Up),
                    (egui::Key::ArrowDown, Step::Down),
                ]
                .into_iter()
                .find(|(k, _)| i.key_pressed(*k))
                .map(|(_, s)| s)
            });
            if let Some(n) = step.and_then(|s| layout.step(selected, s)) {
                view.selected = Some(source.graph.nodes[first(n)].key.clone());
                scroll_to = Some(in_sight(n));
            }
            if ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(n) = view.chosen(drawn)
            {
                acts.push(Act::Open(n));
            }
            // Keep the arrow keys for the diagram.
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
        }
        if let Some(r) = scroll_to {
            ui.scroll_to_rect(r, None);
        }
    });
}
