//! The Components window (P4E-031): draws
//! `ide_workbench::model::component_tree` for every framework. The project
//! is read when the person asks for it, and nothing of it is run.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::architecture_graphs::Scope;
use ide_core::components::{SHOW, SHOW_THIS, VIEW, Wanted};
use ide_core::frameworks::{Place, ReportState};
use ide_workbench::model::component_tree::{self as model, ComponentsModel, LISTS, List};
use ide_workbench::model::icons::Icon;

use super::data_tools_ui::line;
use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

enum Act {
    Read(String),
    Cancel,
    Go(Place),
    /// Everything that is known of one component.
    About(usize),
    /// The diagram, and what is near a component: what it uses, what uses
    /// it.
    Diagram(Option<(usize, bool, bool)>),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the window. Returns whether `id` was one.
    pub(super) fn run_components_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => {}
            SHOW_THIS => {
                let asked = match self.active() {
                    Some(doc) => self.ide.ask_component(doc),
                    None => Err("Open a file first".into()),
                };
                match asked {
                    Ok(events) => self.handle_ide_events(events),
                    Err(why) => self.notify(Notice::Info(why)),
                }
                return true;
            }
            _ => return false,
        }
        let all = self.ide.component_projects();
        let active = self.active().and_then(|d| self.ide.document(d));
        let of = active.and_then(|d| self.ide.component_project_of(&d.path));
        self.component_tree.show(None);
        // Without a file of one, the person chooses in the window.
        let only = || match &all[..] {
            [(one, _)] => Some(one.clone()),
            _ => None,
        };
        if let Some(project) = of.or_else(only) {
            self.read_components(&project);
        }
        self.show_view(VIEW);
        true
    }

    fn read_components(&mut self, project: &str) {
        self.component_tree.project = None;
        if let Err(why) = self.ide.request_framework_facts(project) {
            self.notify(Notice::Info(why));
        }
    }

    /// Show what a question in the editor found.
    pub(super) fn follow_components(&mut self) {
        if let Some(wanted) = self.ide.take_wanted_component() {
            self.component_tree.show(Some(wanted));
            self.show_view(VIEW);
        }
    }

    pub(super) fn components_view(&mut self, ui: &mut egui::Ui) {
        match self.components_contents(ui) {
            None => {}
            Some(Act::Read(project)) => self.read_components(&project),
            Some(Act::Cancel) => self.ide.cancel_framework_facts(),
            Some(Act::Go(place)) => {
                let events = self.ide.open_framework_place(&place);
                self.handle_ide_events(events);
            }
            Some(Act::About(n)) => {
                if let Some(known) = self.ide.components() {
                    let name = known.all.items[n].name.clone();
                    let items = vec![n];
                    self.component_tree.show(Some(Wanted { name, items }));
                }
            }
            Some(Act::Diagram(near)) => {
                if !self.ide.architecture_on() {
                    self.notify(Notice::Info(
                        "Sorite Architecture draws the diagram, and it is off. Switch it on in Extensions."
                            .into(),
                    ));
                    return;
                }
                let key = near.and_then(|(item, uses, used_by)| {
                    Some((self.ide.components()?.key_of(item)?, uses, used_by))
                });
                self.show_graph_of(Scope::Components);
                let view = &mut self.architecture.view;
                match key {
                    Some((key, uses, used_by)) => view.near(&key, uses, used_by),
                    None => view.everything(),
                }
            }
        }
    }

    fn components_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide,
            component_tree: model,
            ..
        } = self;
        let ide = &*ide;
        let c = style::colors(ui.ctx());
        let mut act = None;
        let projects = ide.component_projects();
        let report = ide.framework_report();
        let of = (model.project.clone()).or_else(|| report.map(|r| r.project.clone()));
        let of = of.filter(|id| projects.iter().any(|(p, _)| p == id));
        let report = report.filter(|r| Some(&r.project) == of.as_ref());
        let reading = report.is_some_and(|r| r.state == ReportState::Running);
        if projects.is_empty() {
            status(
                ui,
                c.muted,
                "No project here has a framework whose components Sorite reads.",
            );
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            let name = of.as_ref().and_then(|id| {
                let mut all = projects.iter();
                all.find(|(p, _)| p == id).map(|(_, name)| name.as_str())
            });
            egui::ComboBox::from_id_salt("components-project")
                .selected_text(name.unwrap_or("Choose a project"))
                .show_ui(ui, |ui| {
                    for (id, name) in &projects {
                        if ui.selectable_label(of.as_ref() == Some(id), name).clicked() {
                            act = Some(Act::Read(id.clone()));
                        }
                    }
                })
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Project"));
            if reading {
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            } else if let Some(id) = &of
                && icons::button(ui, Icon::Refresh, "Read the Project Again").clicked()
            {
                act = Some(Act::Read(id.clone()));
            }
            let found = report.is_some_and(|r| r.components.is_some());
            if found && ui.button("Show Diagram").clicked() {
                act = Some(Act::Diagram(None));
            }
        });
        let Some(report) = report else {
            status(ui, c.muted, "Choose a project to see its components.");
            return act;
        };
        let known = match (&report.state, &report.components) {
            (ReportState::Running, _) => {
                status(ui, c.muted, "Reading the project's files…");
                return act;
            }
            (ReportState::Failed(why), _) => {
                status(ui, c.error, why);
                return act;
            }
            (ReportState::Done, None) => {
                status(
                    ui,
                    c.muted,
                    "This project does not say that it uses a framework whose components Sorite reads, such as React in its package.json.",
                );
                return act;
            }
            (ReportState::Done, Some(known)) => known,
        };
        status(ui, c.muted, &model::summary(known));
        if ide.components_outdated() {
            status(
                ui,
                c.warning,
                "Files changed since. Read the project again to see what is different.",
            );
        }
        for gap in known.all.gaps.iter().take(3) {
            status(ui, c.warning, gap);
        }
        if let Some(more) = known.all.gaps.len().checked_sub(4) {
            let text = format!("And {} more files that could not be read well.", more + 1);
            status(ui, c.warning, &text);
        }
        if let Some(name) = model.about().map(str::to_owned) {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Only {name}"));
                if ui.button("Show All").clicked() {
                    model.show(None);
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                for (list, name) in LISTS {
                    if ui.selectable_label(model.list == list, name).clicked() {
                        model.list = list;
                    }
                }
            });
            let field = ui.add(
                egui::TextEdit::singleline(&mut model.filter)
                    .hint_text("Filter by name")
                    .desired_width(f32::INFINITY),
            );
            let label = "Filter the components";
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
            if model.list == List::All {
                ui.checkbox(&mut model.unused, "Only What Nobody Was Found to Use");
            }
        }
        model.view(known);
        rows(ui, model).or(act)
    }
}

fn rows(ui: &mut egui::Ui, model: &mut ComponentsModel) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    if model.rows().is_empty() {
        status(ui, c.muted, "Nothing fits.");
        return None;
    }
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = model.rows().iter().position(|r| model.is_chosen(r));
    let (mut act, mut click, mut key) = (None, None, None);
    egui::ScrollArea::vertical()
        .id_salt("components-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, model.rows().len(), |ui, range| {
            for i in range {
                let row = &model.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("components", &row.key)),
                    row_h,
                    &row.said(),
                    row.level,
                    row.expanded,
                    Some(i) == chosen,
                    Some(i) == chosen || (chosen.is_none() && i == 0),
                );
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                let icon = t.sizes.icon;
                *rect.left_mut() += t.sizes.indent * (row.level - 1) as f32;
                if let Some(expanded) = row.expanded {
                    let at = egui::Rect::from_center_size(
                        egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                        egui::vec2(icon, icon),
                    );
                    let sign = if expanded { Icon::Down } else { Icon::Chevron };
                    icons::paint(ui.painter(), at, sign, c.muted);
                }
                *rect.left_mut() += icon + t.spacing.s;
                let gap = |text: &str| match text.is_empty() {
                    true => String::new(),
                    false => format!("  {text}"),
                };
                let more = gap(&row.more);
                line(ui, rect, &font, &[(&row.text, c.text), (&more, c.muted)]);
                let response = r.response.clone().on_hover_text(row.said());
                components::context_menu(ui, &response, |ui| {
                    let mut entry = |ui: &mut egui::Ui, text: &str, to: Act| {
                        if ui.button(text).clicked() {
                            act = Some(to);
                            ui.close();
                        }
                    };
                    if let Some(place) = &row.go {
                        let text = match row.item.is_some() {
                            true => "Go to Where It Is Written",
                            false => "Go There",
                        };
                        entry(ui, text, Act::Go(place.clone()));
                    }
                    if let Some(n) = row.item {
                        entry(ui, "Show All About It", Act::About(n));
                        let near = |uses, used_by| Act::Diagram(Some((n, uses, used_by)));
                        entry(ui, "Show What It Uses", near(true, false));
                        entry(ui, "Show What Uses It", near(false, true));
                    }
                });
                if r.response.clicked() {
                    click = Some(row.clone());
                }
                if let Some(k) = r.key {
                    key = Some((row.clone(), k));
                }
            }
        });
    if let Some(row) = click {
        model.choose(&row);
        match (row.expanded, row.go.clone()) {
            (Some(_), _) => model.toggle(&row),
            (None, Some(go)) => act = Some(Act::Go(go)),
            (None, None) => {}
        }
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match (k, row.expanded) {
            (TreeKey::Down, _) => model.step(1),
            (TreeKey::Up, _) => model.step(-1),
            (TreeKey::Left, Some(true)) | (TreeKey::Right, Some(false)) => model.toggle(&row),
            (TreeKey::Left, _) => model.up(),
            (TreeKey::Right, _) => model.step(1),
            (TreeKey::Enter, _) => match row.go.clone() {
                Some(go) => act = Some(Act::Go(go)),
                None => model.toggle(&row),
            },
        }
        ui.ctx().request_repaint();
    }
    act
}
