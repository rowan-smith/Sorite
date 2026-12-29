//! The global toolbar (UI-005, unified UI U5): the Sorite mark, the
//! application menu, the project and branch selectors, Search
//! Everywhere, the run controls and Settings. Which items exist, their
//! commands and which give way in a narrow window come from
//! `ide_workbench::model::toolbar`; the run targets from `model::run`; the
//! repository and its operations from `model::vcs_form` over the core.
//! Every item runs a registered command, so a key or Search Everywhere
//! reaches it too; popups open from their command as well.

use std::path::PathBuf;
use std::rc::Rc;

use eframe::egui::{self, Role, Sense, WidgetInfo};
use ide_core::commands::ids;
use ide_core::tasks::TaskId;
use ide_workbench::keys::Platform;
use ide_workbench::model::components::{Fit, overflow};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::run::{self, Controls, Running};
use ide_workbench::model::toolbar::{self, Entry, Slot};
use ide_workbench::model::vcs_form::{self, OperationForm};

use super::{Dialog, SoriteApp};
use crate::icons::Tone;
use crate::{components, icons, style};

/// What a toolbar click asks for, run after drawing.
enum Action {
    Command(String),
    OpenFolder(PathBuf),
    Target(TaskId),
    Configuration(String),
    Operation(Box<OperationForm>),
}

/// What the items show this frame.
struct Frame {
    workspace: Option<String>,
    roots: Vec<(String, PathBuf)>,
    branch: Option<vcs_form::Branch>,
    repo_root: Option<PathBuf>,
    targets: Rc<[run::Target]>,
    controls: Controls,
    /// The selected run configuration, when the workspace has any (then
    /// the selector, Run and Debug act on configurations).
    configuration: Option<ide_core::run_configs::RunSelection>,
    configurations: bool,
}

impl SoriteApp {
    fn toolbar_frame(&mut self) -> Frame {
        let workspace = self.ide.workspace().map(|w| w.name().to_owned());
        let roots = self
            .ide
            .roots()
            .iter()
            .map(|w| (w.label().to_owned(), w.root().to_path_buf()))
            .collect();
        // The branch selector is a consumer of version control: with a
        // workspace open, it turns it on (discovery runs in the
        // background; nothing runs again once on).
        if self.ide.workspace().is_some() && !self.ide.vcs_active() {
            self.ide.vcs_activate();
        }
        // The run target selector lists tasks: project discovery (names
        // only, in the background) starts once a workspace is open, as it
        // would when the Run tool window opens. A failed discovery is not
        // retried here (the Run tool window offers that).
        if self.ide.workspace().is_some()
            && matches!(self.ide.projects(), ide_core::ProjectsState::NotRequested)
        {
            self.discover_tasks();
        }
        let (branch, repo_root) = match self.toolbar_path() {
            Some(path) => {
                let repos = self.ide.vcs_repositories();
                match vcs_form::repository(&repos, &path) {
                    Some(r) => (Some(vcs_form::branch(r)), Some(r.root.clone())),
                    None => (None, None),
                }
            }
            None => (None, None),
        };
        self.run_cache.refresh(&self.ide);
        let targets = Rc::clone(&self.run_cache.targets);
        let runs = self.ide.active_task_runs();
        let controls = self.run.controls(&targets, &runs, self.ide.debug_session());
        Frame {
            configuration: self.run_cache.selection.clone(),
            configurations: self.run_cache.configurations,
            workspace,
            roots,
            branch,
            repo_root,
            targets,
            controls,
        }
    }

    /// The file the selectors follow: the active one, else the workspace.
    fn toolbar_path(&self) -> Option<PathBuf> {
        self.active()
            .and_then(|d| self.ide.document(d).map(|d| d.path.clone()))
            .or_else(|| self.ide.workspace().map(|w| w.root().to_path_buf()))
    }

    /// A command's title with its shortcut from the key map.
    pub(super) fn titled(&mut self, command: &str) -> String {
        let title = self
            .ide
            .commands()
            .iter()
            .find(|c| c.id == command)
            .map(|c| c.title.clone())
            .unwrap_or_else(|| command.to_owned());
        match self.keymap.label(command, self.key_labels) {
            Some(key) => format!("{title} ({key})"),
            None => title,
        }
    }

    /// The toolbar row.
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) {
        self.keymap.get(&self.ide);
        let f = self.toolbar_frame();
        let entries = toolbar::entries(toolbar::State {
            workspace: f.workspace.is_some(),
            repository: f.branch.is_some(),
            running: f.controls.running.is_some(),
            restartable: matches!(f.controls.running, Some(Running::Task(..))),
            configurations: f.configurations,
        });
        let t = style::tokens(ui.ctx());
        let side = t.sizes.icon_button;
        let gap = ui.spacing().item_spacing.x;
        let font = egui::TextStyle::Button.resolve(ui.style());
        let text_width = |ui: &egui::Ui, text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        };
        let label_of = |slot: Slot| -> Option<String> {
            match slot {
                Slot::Project => f.workspace.clone(),
                Slot::Branch => f.branch.as_ref().map(|b| b.text.clone()),
                Slot::Target if f.configurations => Some(
                    f.configuration
                        .as_ref()
                        .map_or_else(|| "No configuration".to_owned(), |c| c.name.clone()),
                ),
                Slot::Target => Some(
                    f.controls
                        .target
                        .as_ref()
                        .map_or_else(|| "No run targets".to_owned(), |t| t.label.clone()),
                ),
                _ => None,
            }
        };
        let brand = wordmark_width(ui);
        let width = |ui: &egui::Ui, e: &Entry, wordmark: bool| -> f32 {
            match e.slot {
                Slot::Mark if wordmark => side + brand,
                Slot::Search => t.sizes.field_narrow,
                _ => match label_of(e.slot) {
                    // Icon, text (bounded), chevron.
                    Some(text) => {
                        (side + text_width(ui, &text).min(t.sizes.field_narrow) + t.sizes.icon)
                            .ceil()
                    }
                    None => side,
                },
            }
        };
        // Commands extensions add to the toolbar: one menu button after
        // the toolbar's own items, its room kept before they are fitted.
        let scene = self.command_scene();
        let extra = ide_workbench::model::commands::contributed(
            self.ide.commands().iter(),
            ide_core::commands::MenuLocation::Toolbar,
            &scene,
        );
        // The person's own items (Customize Toolbar): registered commands
        // only; one that is gone (removed, or its extension off) drops out
        // with a notice.
        let (custom, gone) = toolbar::custom::resolve(self.shell.layout(), |id| {
            self.ide.commands().iter().any(|c| c.id == id)
        });
        if !gone.is_empty() {
            self.shell
                .change_layout(|l| l.toolbar.retain(|c| !gone.contains(c)));
            self.notify(super::Notice::Info(format!(
                "Removed from the toolbar, no longer available: {}",
                gone.join(", ")
            )));
        }
        let custom: Vec<(String, String, String)> = custom
            .into_iter()
            .map(|id| {
                let title = self
                    .ide
                    .commands()
                    .iter()
                    .find(|c| c.id == id)
                    .map_or_else(|| id.clone(), |c| c.title.clone());
                let hover = self.titled(&id);
                (id, title, hover)
            })
            .collect();
        let pad = 2.0 * ui.spacing().button_padding.x;
        let custom_width: f32 = custom
            .iter()
            .map(|(_, title, _)| text_width(ui, title) + pad + gap)
            .sum();
        // Crowded: the items go into one menu button.
        let custom_menu = custom_width > ui.available_width() * 0.35;
        let custom_room = if custom.is_empty() {
            0.0
        } else if custom_menu {
            side + gap
        } else {
            custom_width
        };
        let available =
            ui.available_width() - custom_room - if extra.is_empty() { 0.0 } else { side + gap };
        let fit_all = |wordmark: bool| -> Vec<Fit> {
            entries
                .iter()
                .map(|e| Fit {
                    width: width(ui, e, wordmark),
                    priority: e.priority,
                })
                .collect()
        };
        // The wordmark is the first thing to go when the toolbar is
        // crowded: it never pushes a control into the overflow menu.
        let mut wordmark = true;
        let mut fits = fit_all(true);
        let mut layout = overflow(&fits, available, gap, side);
        if !layout.hidden.is_empty() {
            wordmark = false;
            fits = fit_all(false);
            layout = overflow(&fits, available, gap, side);
        }
        let used: f32 = layout.shown.iter().map(|&i| fits[i].width).sum::<f32>()
            + gap * layout.shown.len() as f32
            + if layout.hidden.is_empty() { 0.0 } else { side };
        // Spare room centres Search Everywhere and pushes the run controls
        // to the right.
        let spare = (available - used).max(0.0);
        let wanted = self.toolbar_open.take();
        let mut actions: Vec<Action> = Vec::new();
        let names: Vec<String> = entries.iter().map(|e| self.titled(e.command)).collect();
        for &i in &layout.shown {
            let e = entries[i];
            match e.slot {
                Slot::Search | Slot::Target if spare > 0.0 => {
                    ui.add_space(spare / 2.0 - gap / 2.0);
                }
                _ => {}
            }
            let name = &names[i];
            let response = match e.slot {
                Slot::Mark => mark(ui, name, wordmark),
                Slot::Search => search_field(ui, &self.search_hint(), name),
                _ => match label_of(e.slot) {
                    Some(text) => chip(ui, icon_of(e.slot), &text, name, fits[i].width),
                    None => {
                        // Why the selected configuration cannot run or be
                        // debugged, in the button's tooltip.
                        let off = match (e.slot, &f.configuration) {
                            (Slot::Run, Some(c)) if f.configurations => c.run_disabled.clone(),
                            (Slot::Debug, Some(c)) if f.configurations => c.debug_disabled.clone(),
                            (Slot::Run | Slot::Debug, None) if f.configurations => {
                                Some("choose a configuration first".into())
                            }
                            _ => None,
                        };
                        let enabled = match e.slot {
                            Slot::Run | Slot::Debug if f.configurations => off.is_none(),
                            Slot::Run => f.controls.can_run,
                            _ => true,
                        };
                        let (tone, active) = match e.slot {
                            Slot::Run => (
                                Tone::Go,
                                matches!(f.controls.running, Some(Running::Task(..))),
                            ),
                            Slot::Debug => (
                                Tone::Debug,
                                matches!(f.controls.running, Some(Running::Debug)),
                            ),
                            _ => (Tone::Neutral, false),
                        };
                        let r =
                            icons::action_button(ui, icon_of(e.slot), name, enabled, tone, active);
                        match off {
                            Some(why) => r.on_disabled_hover_text(format!("{name}: {why}")),
                            None => r,
                        }
                    }
                },
            };
            let popup = is_popup(e.slot);
            if popup {
                let id = egui::Popup::default_response_id(&response);
                if wanted == Some(e.slot) {
                    egui::Popup::open_id(ui.ctx(), id);
                }
                egui::Popup::menu(&response).show(|ui| {
                    ui.set_min_width(t.sizes.popup_min);
                    self.slot_popup(ui, e.slot, &f, &mut actions);
                });
            } else if response.clicked() {
                actions.push(Action::Command(e.command.to_owned()));
            }
        }
        if !layout.hidden.is_empty() {
            let more = icons::button(ui, Icon::More, "More toolbar items");
            egui::Popup::menu(&more).show(|ui| {
                for &i in &layout.hidden {
                    let e = entries[i];
                    if is_popup(e.slot) {
                        ui.menu_button(&names[i], |ui| {
                            self.slot_popup(ui, e.slot, &f, &mut actions)
                        });
                    } else if ui.button(&names[i]).clicked() {
                        actions.push(Action::Command(e.command.to_owned()));
                        ui.close();
                    }
                }
            });
            // A popup asked for by command while its item is hidden opens
            // the overflow menu instead.
            if wanted.is_some_and(|w| layout.hidden.iter().any(|&i| entries[i].slot == w)) {
                egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&more));
            }
        }
        let mut contributed = None;
        if !extra.is_empty() {
            let button = icons::button(ui, Icon::Extensions, "Extension Commands");
            egui::Popup::menu(&button).show(|ui| {
                ui.set_min_width(t.sizes.popup_min);
                contributed = crate::components::contributed_entries(ui, &extra);
            });
        }
        if custom_menu && !custom.is_empty() {
            let button = icons::button(ui, Icon::More, "Your Toolbar Items");
            egui::Popup::menu(&button).show(|ui| {
                for (id, title, hover) in &custom {
                    if ui.button(title).on_hover_text(hover).clicked() {
                        actions.push(Action::Command(id.clone()));
                        ui.close();
                    }
                }
            });
        } else {
            for (id, title, hover) in &custom {
                if ui.button(title).on_hover_text(hover).clicked() {
                    actions.push(Action::Command(id.clone()));
                }
            }
        }
        let ctx = ui.ctx().clone();
        if let Some(id) = contributed {
            self.run_contributed(&id, self.active(), &scene, &ctx);
        }
        for action in actions {
            match action {
                Action::Command(id) => self.run_command(&id, &ctx),
                Action::OpenFolder(path) => self.open_path(&path),
                Action::Target(task) => self.run.select(task),
                Action::Configuration(id) => {
                    if let Err(e) = self.ide.select_run_configuration(&id) {
                        self.notify(super::Notice::Warning(e));
                    }
                    self.run_cache.stale();
                }
                Action::Operation(form) => self.dialog = Some(Dialog::VcsOperation(form)),
            }
        }
    }

    fn search_hint(&mut self) -> String {
        match self.keymap.label("search.everywhere", self.key_labels) {
            Some(key) => format!("Search  {key}"),
            None => "Search".into(),
        }
    }

    /// The content of an item's popup.
    fn slot_popup(&mut self, ui: &mut egui::Ui, slot: Slot, f: &Frame, out: &mut Vec<Action>) {
        fn command(ui: &mut egui::Ui, app: &mut SoriteApp, id: &str, out: &mut Vec<Action>) {
            // An entry appears only when its command exists.
            if !app.ide.commands().iter().any(|c| c.id == id) {
                return;
            }
            if ui.button(app.titled(id)).clicked() {
                out.push(Action::Command(id.to_owned()));
                ui.close();
            }
        }
        match slot {
            Slot::Mark | Slot::Menu => self.app_menu(ui),
            Slot::Project => {
                ui.weak("Folders");
                for (label, path) in &f.roots {
                    ui.label(label).on_hover_text(path.display().to_string());
                }
                ui.separator();
                command(ui, self, "workspace.addFolder", out);
                command(ui, self, ids::OPEN_FOLDER, out);
                command(ui, self, "workspace.openFile", out);
                command(ui, self, "workspace.saveAs", out);
                let current = self.ide.workspace().map(|w| w.root().to_path_buf());
                // The recent projects every window shares (Phase 3 035).
                let recent: Vec<PathBuf> = self
                    .ide
                    .recent_projects()
                    .into_iter()
                    .filter(|p| {
                        p.availability == ide_core::recent_projects::Availability::Available
                            && p.entry.kind == ide_core::recent_projects::RecentKind::Folder
                    })
                    .map(|p| p.entry.path)
                    .filter(|p| Some(p) != current.as_ref())
                    .take(10)
                    .collect();
                if !recent.is_empty() {
                    ui.separator();
                    ui.weak("Recent Projects");
                    for folder in recent {
                        let name = folder.file_name().map_or_else(
                            || folder.display().to_string(),
                            |n| n.to_string_lossy().into_owned(),
                        );
                        if ui
                            .button(name)
                            .on_hover_text(folder.display().to_string())
                            .clicked()
                        {
                            out.push(Action::OpenFolder(folder));
                            ui.close();
                        }
                    }
                }
            }
            Slot::Branch => {
                let Some(root) = &f.repo_root else {
                    return;
                };
                if let Some(b) = &f.branch {
                    ui.label(&b.name);
                }
                let offers = self.ide.vcs_operations(root);
                let Some(offer) = offers.into_iter().find(|o| o.target.repository) else {
                    ui.weak("This repository offers no operations");
                    return;
                };
                let (first, rest) = vcs_form::selector_groups(&offer);
                let list =
                    |ui: &mut egui::Ui, groups: &[vcs_form::Group], out: &mut Vec<Action>| {
                        for (group, ops) in groups {
                            ui.separator();
                            ui.weak(group);
                            for &i in ops {
                                let label = format!("{}…", offer.operations[i].label);
                                if ui.button(label).clicked() {
                                    out.push(Action::Operation(Box::new(OperationForm::new(
                                        offer.clone(),
                                        i,
                                    ))));
                                    ui.close();
                                }
                            }
                        }
                    };
                list(ui, &first, out);
                if !rest.is_empty() {
                    ui.separator();
                    ui.menu_button(format!("More {} Operations", offer.provider_label), |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(style::sizes(ui.ctx()).list_max)
                            .show(ui, |ui| list(ui, &rest, out));
                    });
                }
            }
            Slot::Target if f.configurations => {
                if let Some(id) = self.configuration_menu(ui) {
                    out.push(Action::Configuration(id));
                }
                ui.separator();
                command(ui, self, ids::EDIT_CONFIGURATIONS, out);
            }
            Slot::Target => {
                if f.targets.is_empty() {
                    ui.weak("No run targets: the language modules found none");
                }
                let selected = f.controls.target.as_ref().map(|t| t.task.clone());
                egui::ScrollArea::vertical()
                    .max_height(style::sizes(ui.ctx()).list)
                    .show(ui, |ui| {
                        for target in f.targets.iter() {
                            let text = match &target.project {
                                Some(p) => format!("{}  ·  {p}", target.label),
                                None => target.label.clone(),
                            };
                            let on = selected.as_ref() == Some(&target.task);
                            if ui.radio(on, text).clicked() {
                                out.push(Action::Target(target.task.clone()));
                                ui.close();
                            }
                        }
                    });
                ui.separator();
                command(ui, self, ids::EDIT_CONFIGURATIONS, out);
                command(ui, self, ids::CONFIGURE_TASKS, out);
            }
            _ => {}
        }
    }
}

/// A plan argument (`VcsOperations.tsx` plan fieldset): each item with
/// its action, its label laid out by the editor view, Move Up and Move
/// Down, and an optional new message. The items are the argument's value.
fn plan_editor(
    ui: &mut egui::Ui,
    form: &mut OperationForm,
    labels: &mut crate::labels::Labels,
    param: &ide_vcs::Param,
    actions: &[String],
    label: &str,
) {
    let c = style::colors(ui.ctx());
    let t = style::tokens(ui.ctx());
    let Some(mut items) = form.plans.get(&param.id).and_then(|e| e.items.clone()) else {
        let why = if form.depends_key(param).is_none() {
            "fill in the fields above"
        } else {
            "reading…"
        };
        ui.label(egui::RichText::new(format!("{label}: {why}")).color(c.muted));
        return;
    };
    ui.label(label);
    if items.is_empty() {
        ui.label(egui::RichText::new("Nothing to rewrite.").color(c.muted));
    }
    let mut changed = false;
    let mut moved: Option<(usize, isize)> = None;
    let count = items.len();
    egui::ScrollArea::vertical()
        .id_salt(("vcs-plan", &param.id))
        .max_height(t.sizes.row * 8.0) // not a size: eight rows
        .show(ui, |ui| {
            for (i, item) in items.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let before = item.action.clone();
                    egui::ComboBox::from_id_salt(("vcs-plan-action", &param.id, i))
                        .selected_text(&item.action)
                        .width(t.sizes.field_narrow * 0.5) // not a size: half the narrow field
                        .show_ui(ui, |ui| {
                            for a in actions {
                                ui.selectable_value(&mut item.action, a.clone(), a);
                            }
                        })
                        .response
                        .widget_info(|| {
                            WidgetInfo::labeled(
                                Role::ComboBox,
                                true,
                                format!("Action for {}", item.label),
                            )
                        });
                    changed |= item.action != before;
                    if icons::button_enabled(
                        ui,
                        Icon::Up,
                        &format!("Move Up {}", item.label),
                        i > 0,
                    )
                    .clicked()
                    {
                        moved = Some((i, -1));
                    }
                    if icons::button_enabled(
                        ui,
                        Icon::Down,
                        &format!("Move Down {}", item.label),
                        i + 1 < count,
                    )
                    .clicked()
                    {
                        moved = Some((i, 1));
                    }
                    let room = (ui.available_width() * 0.5).max(t.spacing.m); // not a size: half the row
                    let laid = labels.lay(ui.ctx(), &item.label, c.text, room);
                    let size = crate::labels::Labels::size(ui.ctx(), &laid);
                    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
                    labels.paint(ui.painter(), rect.min, &laid);
                    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &item.label));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut item.message)
                            .hint_text("New message (optional)")
                            .desired_width(ui.available_width()),
                    );
                    let name = format!("New message for {}", item.label);
                    field.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
                    changed |= field.changed();
                });
            }
        });
    if let Some((from, by)) = moved {
        changed |= vcs_form::move_item(&mut items, from, by);
    }
    if changed {
        form.set_plan(&param.id, items);
    }
}

fn is_popup(slot: Slot) -> bool {
    matches!(
        slot,
        Slot::Mark | Slot::Menu | Slot::Project | Slot::Branch | Slot::Target
    )
}

fn icon_of(slot: Slot) -> Icon {
    match slot {
        Slot::Mark | Slot::Menu => Icon::Menu,
        Slot::Project => Icon::Folder,
        Slot::Branch => Icon::Git,
        Slot::Search => Icon::Search,
        Slot::Target => Icon::Target,
        Slot::Run => Icon::Play,
        Slot::Debug => Icon::Bug,
        Slot::Stop => Icon::Stop,
        Slot::Restart => Icon::Restart,
        Slot::Settings => Icon::Settings,
    }
}

/// The product's name beside the mark.
const WORDMARK: &str = "Sorite";

fn wordmark_galley(ui: &egui::Ui) -> std::sync::Arc<egui::Galley> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    ui.painter().layout_no_wrap(
        WORDMARK.to_owned(),
        egui::FontId::proportional(t.text.brand),
        c.strong,
    )
}

/// Room the wordmark takes after the mark: its text and a gap.
fn wordmark_width(ui: &egui::Ui) -> f32 {
    let t = style::tokens(ui.ctx());
    (wordmark_galley(ui).size().x + t.spacing.m).ceil()
}

/// The Sorite mark, and the wordmark when there is room: opens the
/// application menu too.
fn mark(ui: &mut egui::Ui, name: &str, wordmark: bool) -> egui::Response {
    let side = style::sizes(ui.ctx()).icon_button;
    let width = if wordmark {
        side + wordmark_width(ui)
    } else {
        side
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, side), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let t = style::tokens(ui.ctx());
    let mark = egui::Rect::from_min_size(rect.min, egui::vec2(side, side));
    icons::paint_mark(ui.painter(), mark.shrink(t.spacing.xs));
    if wordmark {
        let galley = wordmark_galley(ui);
        let color = style::colors(ui.ctx()).strong;
        let at = egui::pos2(mark.right(), rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, color);
    }
    components::focus_ring(ui, rect, &response);
    response.on_hover_text(name)
}

/// A selector: icon, text and a chevron, in a fixed width.
fn chip(ui: &mut egui::Ui, icon: Icon, text: &str, name: &str, width: f32) -> egui::Response {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, t.sizes.icon_button), Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, name);
        info.current_text_value = Some(text.to_owned());
        info
    });
    if response.hovered() || response.has_focus() {
        let fill = if response.is_pointer_button_down_on() {
            c.pressed
        } else {
            c.hover
        };
        ui.painter()
            .rect_filled(rect, style::radius(t.shape.radius), fill);
    }
    components::focus_ring(ui, rect, &response);
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + t.sizes.icon_button / 2.0, rect.center().y),
        egui::vec2(t.sizes.icon, t.sizes.icon),
    );
    icons::paint(ui.painter(), icon_rect, icon, c.muted);
    let text_left = rect.left() + t.sizes.icon_button;
    let text_room = (rect.right() - t.sizes.icon - text_left).max(0.0);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let job = egui::text::LayoutJob {
        wrap: egui::text::TextWrapping::truncate_at_width(text_room),
        ..egui::text::LayoutJob::simple_singleline(text.to_owned(), font, c.text)
    };
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        egui::pos2(text_left, rect.center().y - galley.size().y / 2.0),
        galley,
        c.text,
    );
    let chevron = egui::Rect::from_center_size(
        egui::pos2(rect.right() - t.sizes.icon / 2.0, rect.center().y),
        egui::vec2(t.sizes.icon * 0.75, t.sizes.icon * 0.75),
    );
    icons::paint(ui.painter(), chevron, Icon::Down, c.muted);
    response.on_hover_text(name)
}

/// Search Everywhere's field in the toolbar: a button that looks like a
/// field and opens the surface.
fn search_field(ui: &mut egui::Ui, hint: &str, name: &str) -> egui::Response {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(t.sizes.field_narrow, t.sizes.icon_button),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let fill = if response.hovered() { c.hover } else { c.input };
    ui.painter()
        .rect_filled(rect, style::radius(t.shape.radius), fill);
    ui.painter().rect_stroke(
        rect,
        style::radius(t.shape.radius),
        egui::Stroke::new(1.0, c.border),
        egui::StrokeKind::Inside,
    );
    components::focus_ring(ui, rect, &response);
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + t.sizes.icon_button / 2.0, rect.center().y),
        egui::vec2(t.sizes.icon, t.sizes.icon),
    );
    icons::paint(ui.painter(), icon_rect, Icon::Search, c.muted);
    ui.painter().text(
        egui::pos2(rect.left() + t.sizes.icon_button, rect.center().y),
        egui::Align2::LEFT_CENTER,
        hint,
        egui::TextStyle::Button.resolve(ui.style()),
        c.muted,
    );
    response.on_hover_text(name)
}

impl SoriteApp {
    /// The branch selector's operation dialog: arguments, then the core's
    /// plan for review, then run (the review is the confirmation the core
    /// asks the host for). Returns the form while it stays open.
    pub(super) fn operation_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut form: Box<OperationForm>,
        escape: bool,
    ) -> Option<Box<OperationForm>> {
        use ide_core::vcs::ops::ChoicesState;
        use ide_vcs::ParamKind;
        use ide_workbench::model::vcs_form::Stage;

        // Ask for each choice list once.
        let sources: Vec<(String, String)> = form
            .spec()
            .params
            .iter()
            .filter_map(|p| match &p.kind {
                ParamKind::Choice { source, .. } => Some((p.id.clone(), source.clone())),
                _ => None,
            })
            .collect();
        for (param, source) in sources {
            if !form.choices.contains_key(&param) {
                let target = form.offer.target.clone();
                match self
                    .ide
                    .vcs_operation_choices(&target, &source, form.choices_request())
                {
                    Ok(id) => {
                        form.choices.insert(param, id);
                    }
                    Err(err) => form.error = Some(err),
                }
            }
        }
        // Plans: their items are read for the values of the arguments
        // they depend on, again when those change.
        let plans: Vec<(ide_vcs::Param, String, Vec<String>)> = form
            .spec()
            .params
            .iter()
            .filter_map(|p| match &p.kind {
                ParamKind::Plan { source, actions } => {
                    Some((p.clone(), source.clone(), actions.clone()))
                }
                _ => None,
            })
            .collect();
        for (param, source, actions) in plans {
            let Some(key) = form.depends_key(&param) else {
                form.plans.remove(&param.id);
                continue;
            };
            if form.plans.get(&param.id).is_none_or(|e| e.key != key) {
                let target = form.offer.target.clone();
                let list =
                    match self
                        .ide
                        .vcs_operation_choices(&target, &source, form.choices_request())
                    {
                        Ok(id) => Some(id),
                        Err(err) => {
                            form.error = Some(err);
                            None
                        }
                    };
                form.plans.insert(
                    param.id.clone(),
                    ide_workbench::model::vcs_form::PlanEdit {
                        key,
                        list,
                        items: None,
                    },
                );
                form.set(&param.id, String::new());
            }
            let edit = &form.plans[&param.id];
            if edit.items.is_none()
                && let Some(ChoicesState::Ready(choices)) =
                    edit.list.and_then(|id| self.ide.vcs_choices(id))
            {
                let items = ide_workbench::model::vcs_form::plan_items(choices, &actions);
                form.set_plan(&param.id, items);
            }
        }
        enum Do {
            Review,
            Back,
            Run,
            Cancel,
        }
        let mut action = None;
        let spec = form.spec().clone();
        let sizes = style::sizes(ctx);
        let approval = match &form.stage {
            Stage::Review(plan) => self.ide.vcs_operation_approval(plan.id).ok().flatten(),
            Stage::Edit => None,
        };
        modal.show(ctx, |ui| {
            ui.set_width(sizes.dialog);
            ui.heading(&spec.label);
            ui.weak(format!(
                "{} · {}",
                form.offer.provider_label,
                form.offer.target.path.display()
            ));
            ui.separator();
            match form.stage.clone() {
                Stage::Edit => {
                    for p in &spec.params {
                        let mut value = form.values.get(&p.id).cloned().unwrap_or_default();
                        let label = if p.required {
                            format!("{} (required)", p.label)
                        } else {
                            p.label.clone()
                        };
                        match &p.kind {
                            ParamKind::Flag => {
                                let mut on = value == "true";
                                if ui.checkbox(&mut on, &p.label).changed() {
                                    value = on.to_string();
                                }
                            }
                            ParamKind::Multiline => {
                                let l = ui.label(&label);
                                ui.add(
                                    egui::TextEdit::multiline(&mut value)
                                        .desired_width(f32::INFINITY),
                                )
                                .labelled_by(l.id);
                            }
                            ParamKind::Choice { custom, .. } => {
                                let l = ui.label(&label);
                                let state = form
                                    .choices
                                    .get(&p.id)
                                    .and_then(|id| self.ide.vcs_choices(*id));
                                match state {
                                    Some(ChoicesState::Ready(items)) => {
                                        let shown =
                                            items.iter().find(|c| c.value == value).map_or_else(
                                                || {
                                                    if value.is_empty() {
                                                        format!("Choose ({} values)", items.len())
                                                    } else {
                                                        value.clone()
                                                    }
                                                },
                                                |c| c.label.clone(),
                                            );
                                        egui::ComboBox::from_id_salt(("vcs-choice", &p.id))
                                            .selected_text(shown)
                                            .width(sizes.field)
                                            .show_ui(ui, |ui| {
                                                for c in items {
                                                    let text = match &c.detail {
                                                        Some(d) => format!("{}  ·  {d}", c.label),
                                                        None => c.label.clone(),
                                                    };
                                                    ui.selectable_value(
                                                        &mut value,
                                                        c.value.clone(),
                                                        text,
                                                    );
                                                }
                                            })
                                            .response
                                            .labelled_by(l.id);
                                        if *custom {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut value)
                                                    .hint_text("or type a value")
                                                    .desired_width(sizes.field),
                                            );
                                        }
                                    }
                                    Some(ChoicesState::Failed(err)) => {
                                        ui.colored_label(style::colors(ui.ctx()).error, err);
                                        ui.add(
                                            egui::TextEdit::singleline(&mut value)
                                                .desired_width(sizes.field),
                                        )
                                        .labelled_by(l.id);
                                    }
                                    _ => {
                                        ui.weak("Reading values…");
                                    }
                                }
                            }
                            ParamKind::Plan { actions, .. } => {
                                plan_editor(ui, &mut form, &mut self.labels, p, actions, &label);
                                continue;
                            }
                            ParamKind::Text | ParamKind::Folder => {
                                let l = ui.label(&label);
                                ui.add(
                                    egui::TextEdit::singleline(&mut value)
                                        .desired_width(sizes.field),
                                )
                                .labelled_by(l.id);
                            }
                        }
                        if form.values.get(&p.id) != Some(&value) {
                            form.set(&p.id, value);
                        }
                    }
                    if spec.params.is_empty() {
                        ui.label("This operation takes no arguments.");
                    }
                    if let Some(err) = &form.error {
                        ui.colored_label(style::colors(ui.ctx()).error, err);
                    }
                    let missing = form.missing().join(", ");
                    ui.horizontal(|ui| {
                        let review = ui
                            .add_enabled(missing.is_empty(), egui::Button::new("Review"))
                            .on_disabled_hover_text(format!("Fill in: {missing}"));
                        if review.clicked()
                            || (missing.is_empty()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && spec.params.iter().all(|p| p.kind != ParamKind::Multiline))
                        {
                            action = Some(Do::Review);
                        }
                        if ui.button("Cancel").clicked() {
                            action = Some(Do::Cancel);
                        }
                    });
                }
                Stage::Review(plan) => {
                    use ide_workbench::model::vcs_form::{NoteLevel, plan_notes};
                    ui.strong(&plan.plan.summary);
                    // What it does that matters, most serious first.
                    let c = style::colors(ui.ctx());
                    for (level, text) in plan_notes(&plan) {
                        let color = match level {
                            NoteLevel::Danger => c.error,
                            NoteLevel::Warn => c.warning,
                            NoteLevel::Info => c.muted,
                        };
                        let r = ui.colored_label(color, &text);
                        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
                    }
                    if !plan.plan.affected.is_empty() {
                        ui.weak(format!("Changes: {}", plan.plan.affected.join(", ")));
                    }
                    ui.label("Runs:");
                    for c in &plan.plan.commands {
                        ui.monospace(c);
                    }
                    if let Some((_, message)) = &approval {
                        ui.separator();
                        ui.label(message);
                    }
                    if let Some(err) = &form.error {
                        ui.colored_label(style::colors(ui.ctx()).error, err);
                    }
                    ui.horizontal(|ui| {
                        let run = if plan.needs_confirmation {
                            "Confirm and Run"
                        } else {
                            "Run"
                        };
                        if ui
                            .add_enabled(plan.needs_permission.is_none(), egui::Button::new(run))
                            .clicked()
                        {
                            action = Some(Do::Run);
                        }
                        if ui.button("Back").clicked() {
                            action = Some(Do::Back);
                        }
                        if ui.button("Cancel").clicked() {
                            action = Some(Do::Cancel);
                        }
                    });
                }
            }
        });
        if escape {
            return None;
        }
        match action {
            None => Some(form),
            Some(Do::Cancel) => None,
            Some(Do::Back) => {
                form.stage = Stage::Edit;
                Some(form)
            }
            Some(Do::Review) => {
                let target = form.offer.target.clone();
                match self.ide.vcs_plan_operation(&target, form.request()) {
                    Ok(plan) => {
                        form.error = None;
                        form.stage = Stage::Review(Box::new(plan));
                    }
                    Err(err) => form.error = Some(err),
                }
                Some(form)
            }
            Some(Do::Run) => {
                let Stage::Review(plan) = &form.stage else {
                    return Some(form);
                };
                match self.ide.vcs_run_operation(plan.id, plan.needs_confirmation) {
                    Ok(run) => {
                        self.vcs_pending.push(run);
                        None
                    }
                    Err(err) => {
                        form.error = Some(err);
                        Some(form)
                    }
                }
            }
        }
    }

    /// Report operations the branch selector started when they end.
    pub(super) fn follow_vcs_runs(&mut self) {
        use ide_core::vcs::ops::RunState;
        if self.vcs_pending.is_empty() {
            return;
        }
        let mut done = Vec::new();
        for id in self.vcs_pending.clone() {
            let notice = match self.ide.vcs_operation_run(id).map(|r| (&r.state, &r.label)) {
                Some((RunState::Running { .. }, _)) => continue,
                Some((RunState::Done(_), _)) => {
                    let notice = ide_core::Notice::Info(
                        self.ide
                            .vcs_operation_run(id)
                            .map(ide_workbench::model::vcs_form::run_summary)
                            .unwrap_or_default(),
                    );
                    let run = self.ide.vcs_operation_run(id).cloned();
                    let ide = &self.ide;
                    let results = run.as_ref().and_then(|r| {
                        ide_workbench::model::vcs::run_results(r, &|p| ide.owner_root(p).is_some())
                    });
                    if let Some(results) = results
                        && self.dialog.is_none()
                    {
                        self.dialog = Some(super::Dialog::VcsResults(Box::new(results)));
                    }
                    notice
                }
                Some((RunState::Failed(err), label)) => {
                    ide_core::Notice::Error(format!("{label} failed: {err}"))
                }
                Some((RunState::Cancelled, label)) => {
                    ide_core::Notice::Info(format!("{label} was cancelled"))
                }
                None => {
                    done.push(id);
                    continue;
                }
            };
            done.push(id);
            self.notify(notice);
        }
        self.vcs_pending.retain(|id| !done.contains(id));
    }
}

impl SoriteApp {
    /// The results of a finished operation: each listed item, with what
    /// it leads to (a submodule's history, a worktree added as a folder,
    /// a conflicted file's merge pane). Returns the dialog while open.
    pub(super) fn results_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        results: Box<ide_workbench::model::vcs::RunResults>,
        escape: bool,
    ) -> Option<Box<ide_workbench::model::vcs::RunResults>> {
        use ide_workbench::model::vcs::{ItemAction, action_words};
        let sizes = style::sizes(ctx);
        let c = style::colors(ctx);
        let mut chosen: Option<ItemAction> = None;
        let mut close = escape;
        modal.show(ctx, |ui| {
            ui.set_width(sizes.dialog);
            ui.heading(&results.title);
            let room = ui.available_width();
            let laid = self.labels.lay(ui.ctx(), &results.message, c.muted, room);
            let size = crate::labels::Labels::size(ui.ctx(), &laid);
            let (rect, r) = ui.allocate_exact_size(size, egui::Sense::hover());
            self.labels.paint(ui.painter(), rect.min, &laid);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Status, true, &results.message));
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(sizes.dialog * 0.8) // not a size: a share of the dialog
                .show(ui, |ui| {
                    for (i, item) in results.items.iter().enumerate() {
                        ui.push_id(("vcs-result", i), |ui| {
                            ui.horizontal(|ui| {
                                let text = match &item.detail {
                                    Some(d) => format!("{} · {d}", item.label),
                                    None => item.label.clone(),
                                };
                                if let Some(a) = &item.action
                                    && ui.button(action_words(a)).clicked()
                                {
                                    chosen = Some(a.clone());
                                }
                                let room = ui.available_width();
                                let laid = self.labels.lay(ui.ctx(), &text, c.text, room);
                                let size = crate::labels::Labels::size(ui.ctx(), &laid);
                                let (rect, r) = ui.allocate_exact_size(size, egui::Sense::hover());
                                self.labels.paint(ui.painter(), rect.min, &laid);
                                r.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::Role::Label, true, &text)
                                });
                            });
                        });
                    }
                    if results.more > 0 {
                        ui.weak(format!("{} more not shown.", results.more));
                    }
                });
            ui.separator();
            if ui.button("Close").clicked() {
                close = true;
            }
        });
        match chosen {
            Some(ItemAction::History(path)) => {
                let _ = self.open_history(&path, true);
                None
            }
            Some(ItemAction::AddFolder { repo, folder }) => {
                if let Err(e) = self.ide.vcs_open_related_folder(&repo, &folder) {
                    self.notify(ide_core::Notice::Warning(format!(
                        "Could not add the folder: {e}"
                    )));
                }
                None
            }
            Some(ItemAction::Merge(path)) => {
                self.open_merge(&path);
                None
            }
            None if close => None,
            None => Some(results),
        }
    }

    /// Keyboard Shortcuts: every command the palette lists with its key,
    /// filtered by title, category or key. Focus a key and press the new
    /// chord; Delete unbinds it; Reset goes back to the default. Edits go
    /// through the core (`Ide::set_keybinding`), which saves them in the
    /// settings and takes the chord from any other command. Returns the
    /// filter while the dialog stays open.
    pub(super) fn shortcuts_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut filter: String,
        escape: bool,
    ) -> Option<String> {
        use ide_core::commands::MenuLocation;
        use ide_workbench::model::commands as wb_commands;
        struct Row {
            id: String,
            title: String,
            category: String,
            chord: Option<String>,
            key: String,
            changed: bool,
        }
        let platform = Platform::current();
        self.keymap.get(&self.ide);
        let overrides = &self.ide.settings().keybindings;
        let rows: Vec<Row> = {
            let registry = self.ide.commands();
            wb_commands::listed_in(registry.iter(), MenuLocation::Palette)
                .into_iter()
                .map(|c| Row {
                    id: c.id.clone(),
                    title: c.title.clone(),
                    category: c.meta.category.clone(),
                    chord: self
                        .keymap
                        .current()
                        .chord_for(&c.id)
                        .map(|k| k.to_string()),
                    key: self.keymap.label(&c.id, platform).unwrap_or_default(),
                    changed: overrides.contains_key(&c.id),
                })
                .collect()
        };
        let needle = filter.to_lowercase();
        let shown: Vec<&Row> = rows
            .iter()
            .filter(|r| {
                needle.is_empty()
                    || r.title.to_lowercase().contains(&needle)
                    || r.category.to_lowercase().contains(&needle)
                    || r.key.to_lowercase().contains(&needle)
                    || r.chord
                        .as_ref()
                        .is_some_and(|c| c.to_lowercase().contains(&needle))
            })
            .collect();
        let mut close = escape;
        let mut edit: Option<(String, Option<String>)> = None;
        // Base keymaps come from extensions (sorite.keymap-intellij);
        // the person's own keys stay on top of the chosen one.
        let keymaps: Vec<(String, String)> = self
            .ide
            .keymaps()
            .iter()
            .map(|k| (k.id.clone(), k.label.clone()))
            .collect();
        let selected = self.ide.selected_keymap().map(str::to_owned);
        let active = self.ide.active_keymap().map(|k| k.id.clone());
        let mut chosen: Option<Option<String>> = None;
        let sizes = style::sizes(ctx);
        modal.show(ctx, |ui| {
            ui.set_width(sizes.dialog_wide);
            ui.heading("Keyboard Shortcuts");
            ui.horizontal(|ui| {
                let label = ui.label("Keymap");
                let shown = match (&selected, &active) {
                    (None, _) => "Sorite (default)".to_owned(),
                    (Some(id), Some(_)) => keymaps
                        .iter()
                        .find(|(k, _)| k == id)
                        .map_or_else(|| id.clone(), |(_, l)| l.clone()),
                    (Some(id), None) => format!("{id} (its extension is off: Sorite keys)"),
                };
                egui::ComboBox::from_id_salt("keymap")
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(selected.is_none(), "Sorite (default)")
                            .clicked()
                        {
                            chosen = Some(None);
                        }
                        for (id, title) in &keymaps {
                            let on = selected.as_deref() == Some(id.as_str());
                            if ui.selectable_label(on, title).clicked() {
                                chosen = Some(Some(id.clone()));
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
            let l = ui.label("Filter by command, category or key");
            let field = ui
                .add(egui::TextEdit::singleline(&mut filter).desired_width(f32::INFINITY))
                .labelled_by(l.id);
            if ui.memory(|m| m.focused().is_none()) {
                field.request_focus();
            }
            ui.weak(format!(
                "{} of {} commands. Focus a key and press the new one; Delete unbinds it.",
                shown.len(),
                rows.len()
            ));
            let row_height = sizes.row + ui.spacing().item_spacing.y;
            egui::ScrollArea::vertical()
                .max_height(sizes.list_max)
                .show_rows(ui, row_height, shown.len(), |ui, range| {
                    for row in &shown[range] {
                        ui.horizontal(|ui| {
                            let mut chord = row.chord.clone();
                            let label = format!("{} ({})", row.title, row.category);
                            if components::key_binding(ui, &label, &mut chord) {
                                // Cleared: no key, the default removed too.
                                let chord = Some(chord.unwrap_or_default());
                                edit = Some((row.id.clone(), chord));
                            }
                            if row.changed {
                                let reset =
                                    ui.button("Reset").on_hover_text("Back to the default key");
                                if reset.clicked() {
                                    edit = Some((row.id.clone(), None));
                                }
                            }
                        });
                    }
                });
            if ui.button("Close").clicked() {
                close = true;
            }
        });
        if let Some(keymap) = chosen
            && let Err(err) = self.ide.set_keymap(keymap.as_deref())
        {
            self.notify(ide_core::Notice::Error(err));
        }
        if let Some((id, chord)) = edit
            && let Err(err) = self.ide.set_keybinding(&id, chord.as_deref())
        {
            self.notify(ide_core::Notice::Error(err));
        }
        (!close).then_some(filter)
    }
}

/// One change to the layout, made after the dialog is drawn.
type LayoutChange = Box<dyn FnOnce(&mut ide_core::config::WorkbenchLayout)>;

impl SoriteApp {
    /// The Customize Toolbar dialog's body: the person's items (move up,
    /// move down, remove), the commands to add (filtered), Reset and Done.
    /// Every change is applied to the layout at once. Returns whether the
    /// dialog stays open.
    pub(super) fn customize_toolbar(&mut self, ui: &mut egui::Ui, filter: &mut String) -> bool {
        use ide_workbench::model::toolbar::custom;
        ui.heading("Customize Toolbar");
        ui.label(
            "Commands you add appear after the toolbar's own items. Reset Layout also clears them.",
        );
        let items = self.shell.layout().toolbar.clone();
        let title = |app: &Self, id: &str| {
            app.ide
                .commands()
                .iter()
                .find(|c| c.id == id)
                .map_or_else(|| id.to_owned(), |c| c.title.clone())
        };
        if items.is_empty() {
            ui.weak("No items of your own yet.");
        }
        let mut change: Option<LayoutChange> = None;
        for (i, id) in items.iter().enumerate() {
            let name = title(self, id);
            ui.horizontal(|ui| {
                ui.label(&name);
                if ui
                    .add_enabled(i > 0, egui::Button::new("Up"))
                    .on_hover_text(format!("Move {name} up"))
                    .clicked()
                {
                    change = Some(Box::new(move |l| custom::shift(l, i, -1)));
                }
                if ui
                    .add_enabled(i + 1 < items.len(), egui::Button::new("Down"))
                    .on_hover_text(format!("Move {name} down"))
                    .clicked()
                {
                    change = Some(Box::new(move |l| custom::shift(l, i, 1)));
                }
                if ui
                    .button("Remove")
                    .on_hover_text(format!("Remove {name}"))
                    .clicked()
                {
                    change = Some(Box::new(move |l| custom::remove(l, i)));
                }
            });
        }
        ui.separator();
        ui.add(
            egui::TextEdit::singleline(filter)
                .hint_text("Find a command to add")
                .desired_width(f32::INFINITY),
        )
        .widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Find a command to add"));
        let needle = filter.to_lowercase();
        let full = items.len() >= ide_core::config::MAX_TOOLBAR_ITEMS;
        let mut shown = 0;
        let candidates: Vec<(String, String)> = self
            .ide
            .commands()
            .iter()
            .filter(|c| !items.contains(&c.id))
            .filter(|c| needle.is_empty() || c.title.to_lowercase().contains(&needle))
            .map(|c| (c.id.clone(), c.title.clone()))
            .take(12)
            .collect();
        for (id, name) in candidates {
            shown += 1;
            ui.horizontal(|ui| {
                ui.label(&name);
                if ui
                    .add_enabled(!full, egui::Button::new("Add"))
                    .on_hover_text(format!("Add {name}"))
                    .clicked()
                {
                    change = Some(Box::new(move |l| {
                        custom::add(l, &id);
                    }));
                }
            });
        }
        if shown == 0 {
            ui.weak("No command matches.");
        }
        if full {
            ui.weak(format!(
                "The toolbar holds {} items of your own.",
                ide_core::config::MAX_TOOLBAR_ITEMS
            ));
        }
        let mut open = true;
        ui.horizontal(|ui| {
            if ui.button("Reset to Default").clicked() {
                change = Some(Box::new(custom::reset));
            }
            if ui.button("Done").clicked() {
                open = false;
            }
        });
        if let Some(f) = change {
            self.shell.change_layout(f);
        }
        open
    }
}
