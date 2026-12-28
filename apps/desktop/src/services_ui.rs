//! The Services tool window (DS-002, ADR 0067): draws
//! `ide_workbench::model::services` and forwards input. It knows no
//! service: names, statuses, actions and details are data from the
//! extension that declares one, laid out by the editor view's text engine.
//! Only visible rows are built, and nothing is read while the window is
//! hidden.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::contracts::{ActionPlacement, Detail, DetailSection, ServiceConnectionId, Tone};
use ide_core::services::DetailView;
use ide_workbench::model::components::{Action, ViewState};
use ide_workbench::model::declarative::{TreeKey, cell_text};
use ide_workbench::model::icons::{self as model_icons, Icon};
use ide_workbench::model::service_connections::{ConnectionForm, suggestion_words};
use ide_workbench::model::service_fields::FieldsForm;
use ide_workbench::model::services::{
    self as model, MarkdownLine, NoteKind, Offer, Pick, Revealed, Row, RowKey, RowKind, RunStyle,
    SERVICES_VIEW, ServicesView,
};

use super::SoriteApp;
use super::service_connections_ui::{self as connections_ui, About};
use crate::components::{self, ToolItem};
use crate::icons;
use crate::labels::Labels;
use crate::style;

/// The window's state.
#[derive(Default)]
pub(crate) struct ServicesUi {
    pub(crate) view: ServicesView,
    revealed: Revealed,
    /// The current cell of each table of the shown details.
    pub(super) cells: std::collections::HashMap<usize, (usize, usize)>,
    /// The stream on screen.
    pub(crate) log: super::service_streams_ui::LogUi,
    pub(crate) connections: super::service_connections_ui::ConnectionsUi,
    /// Whose details those were.
    detail: Option<RowKey>,
}

/// What one frame asks for.
enum Act {
    Pick(usize, Pick),
    Step(usize, TreeKey),
    Toggle(RowKey),
    More(RowKey),
    Run(String),
    Refresh,
    Filter,
    Reveal(RowKey, (usize, usize)),
    Cancel(u64),
    Tab(model::DetailTab),
    Unpin(u64),
    Add,
    /// Fill in the form with a suggestion.
    Suggested(usize),
    About(ServiceConnectionId, About),
    /// The file that describes the chosen resource.
    OpenFile,
    FileSettings,
}

/// Suggestions listed above the tree.
const SUGGESTIONS: usize = 3;
/// Operations listed under the tree.
const OPERATIONS: usize = 3;
/// Over the list of what an action would do.
const CHANGES: &str = "What it would do";
/// Rows of a table before it scrolls by itself.
const TABLE_ROWS: usize = 10;
/// Lines of a text before it scrolls by itself.
const TEXT_LINES: usize = 12;

fn tone(ctx: &egui::Context, tone: Tone) -> egui::Color32 {
    let c = style::colors(ctx);
    match tone {
        Tone::Neutral => c.muted,
        Tone::Active | Tone::Busy => c.accent,
        Tone::Success => c.success,
        Tone::Warning => c.warning,
        Tone::Error => c.error,
    }
}

fn row_id(key: &RowKey) -> egui::Id {
    egui::Id::unique(("sorite-services-row", key))
}

pub(super) fn said(ui: &mut egui::Ui, words: &str, color: egui::Color32) {
    let r = ui.label(egui::RichText::new(words).color(color));
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, words));
}

impl SoriteApp {
    /// Once a frame, whether or not the window is drawn: hiding it stops
    /// reading and takes back a question nobody can see.
    pub(super) fn follow_services(&mut self) {
        if self.shell_view_shown(SERVICES_VIEW) {
            return;
        }
        self.ide.services_shown(false);
        if self.ide.service_confirmation().is_some() {
            self.ide.service_decline();
        }
        if self.ide.service_access_request().is_some() {
            self.ide.service_access_decline();
        }
        self.services.connections = Default::default();
        self.services.view.form = None;
        self.services.revealed.keep(&mut self.ide, None);
    }

    pub(super) fn services_view(&mut self, ui: &mut egui::Ui) {
        let before = self.services.view.detail_of().cloned();
        self.services.view.shown(&mut self.ide);
        self.services.view.rows(&self.ide);
        self.services.revealed.keep(&mut self.ide, before.as_ref());
        if self.services.detail != before {
            self.services.detail = before;
            self.services.cells.clear();
        }
        let mut acts = Vec::new();
        let connections = self.ide.service_connections();
        if connections.is_empty() {
            self.services_suggestions(ui, &mut acts);
            let add = ConnectionForm::add(&self.ide).is_some();
            let pressed = components::state(
                ui,
                &ViewState::Empty {
                    message: ServicesView::empty_message(&self.ide),
                    action: add.then(|| Action::new("add", "Add Service…")),
                },
            );
            if pressed.is_some() {
                acts.push(Act::Add);
            }
        } else {
            self.services_bar(ui, &mut acts);
            let t = style::tokens(ui.ctx());
            let detail = self.services.view.detail_of().cloned();
            if let Some(key) = &detail {
                // Beside the tree when there is room, else under it.
                let room = ui.available_size();
                let beside = room.x >= 2.0 * t.sizes.list_max;
                let panel = if beside {
                    egui::Panel::right("services-detail-side")
                        .default_size(room.x * 0.5) // not a size: half of the window
                        .size_range(t.sizes.side_min..=room.x - t.sizes.side_min)
                } else {
                    egui::Panel::bottom("services-detail-under")
                        .default_size(room.y * 0.5) // not a size: half of the window
                        .size_range(t.sizes.dock_min.min(room.y * 0.5)..=room.y * 0.8) // not a size: shares of the window
                };
                panel.resizable(true).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.services_detail(ui, key, &mut acts);
                });
            }
            self.services_suggestions(ui, &mut acts);
            self.services_operations(ui, &mut acts);
            let tree = tree(ui, &mut self.services.view, &mut self.labels, &self.ide);
            acts.extend(tree);
        }
        for act in acts {
            self.services_act(ui.ctx(), act);
        }
        self.services_question(ui.ctx());
        self.service_fields(ui.ctx());
        self.services_connection_dialogs(ui.ctx());
    }

    /// The selection's actions, the filter and the facets.
    fn services_bar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let t = style::tokens(ui.ctx());
        let offers = self
            .services
            .view
            .offers(&self.ide, ActionPlacement::Toolbar);
        ui.horizontal(|ui| {
            let mut items = vec![ToolItem {
                icon: Icon::Refresh,
                name: "Refresh services",
                shortcut: None,
                priority: 1,
                enabled: true,
            }];
            items.push(ToolItem {
                icon: Icon::Plus,
                name: "Add service",
                shortcut: None,
                priority: 1,
                enabled: true,
            });
            items.extend(offers.iter().map(|o| ToolItem {
                icon: action_icon(o),
                name: o.refused.as_deref().unwrap_or(&o.action.title),
                shortcut: None,
                priority: 2,
                enabled: o.refused.is_none(),
            }));
            // The bar takes what it needs, the filter the rest.
            let width = items.len() as f32 * (t.sizes.icon_button + ui.spacing().item_spacing.x);
            let bar = ui
                .allocate_ui(
                    egui::vec2(
                        width.min(ui.available_width() * 0.5), // not a size: half of the row
                        t.sizes.icon_button,
                    ),
                    |ui| {
                        ui.horizontal(|ui| components::toolbar(ui, "services", &items))
                            .inner
                    },
                )
                .inner;
            match bar {
                Some(0) => acts.push(Act::Refresh),
                Some(1) => acts.push(Act::Add),
                Some(i) => acts.push(Act::Run(offers[i - 2].action.id.clone())),
                None => {}
            }
            for facet in ServicesView::facet_choices(&self.ide) {
                let chosen = self.services.view.facets.get(&facet.id).cloned();
                let shown = facet
                    .values
                    .iter()
                    .find(|v| Some(&v.id) == chosen.as_ref())
                    .map_or("any", |v| &v.title);
                let shown = format!("{}: {shown}", facet.title);
                let name = format!("Filter by {}", facet.title);
                egui::ComboBox::from_id_salt(("services-facet", &facet.id))
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(chosen.is_none(), "Any").clicked() {
                            self.services.view.facets.remove(&facet.id);
                            acts.push(Act::Filter);
                        }
                        for v in &facet.values {
                            let on = Some(&v.id) == chosen.as_ref();
                            if ui.selectable_label(on, &v.title).clicked() {
                                self.services
                                    .view
                                    .facets
                                    .insert(facet.id.clone(), v.id.clone());
                                acts.push(Act::Filter);
                            }
                        }
                    })
                    .response
                    .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.services.view.filter)
                    .hint_text("Filter")
                    .char_limit(ide_core::contracts::MAX_FILTER_TEXT)
                    .desired_width(ui.available_width().max(t.sizes.field_narrow)),
            );
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter services"));
            if field.changed() {
                acts.push(Act::Filter);
            }
        });
        let c = style::colors(ui.ctx());
        if self.services.view.filters_read_only(&self.ide) {
            said(
                ui,
                "Only what was already read is filtered: this service cannot filter by text.",
                c.muted,
            );
        }
        if let Some(message) = &self.services.view.message {
            said(ui, message, c.error);
        }
    }

    /// What the open folders suggest. Nothing is added by itself.
    fn services_suggestions(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let c = style::colors(ui.ctx());
        if let Some(why) = self.ide.service_connections_problem().map(str::to_owned) {
            said(ui, &why, c.error);
        }
        if let Some(why) = self.ide.service_files_problem().map(str::to_owned) {
            said(ui, &why, c.error);
        }
        if let Some(note) = ServicesView::files_note(&self.ide) {
            said(ui, &note, c.muted);
        }
        for (i, s) in self
            .ide
            .service_suggestions()
            .iter()
            .enumerate()
            .take(SUGGESTIONS)
        {
            ui.horizontal(|ui| {
                if s.problem.is_none() && ui.small_button("Look and Add…").clicked() {
                    acts.push(Act::Suggested(i));
                }
                let words = suggestion_words(s);
                self.labels
                    .show(ui, &words, c.muted)
                    .widget_info(|| WidgetInfo::labeled(Role::Status, true, &words));
            });
        }
    }

    /// What runs, or how it ended, above the tree.
    fn services_operations(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        use ide_core::services::OperationState as S;
        let c = style::colors(ui.ctx());
        for (id, what, state) in self.services.view.operations(&self.ide, OPERATIONS) {
            ui.horizontal(|ui| {
                let color = match &state {
                    S::Failed(_) => c.error,
                    S::Uncertain(_) => c.warning,
                    _ => c.muted,
                };
                if state.is_live() && ui.small_button("Stop").clicked() {
                    acts.push(Act::Cancel(id));
                }
                let words = format!("{what}: {}", state.text());
                self.labels
                    .show(ui, &words, color)
                    .widget_info(|| WidgetInfo::labeled(Role::Status, true, &words));
            });
        }
        // Pinned logs go on: say so, and let the person end them.
        for (id, words) in self.services.view.pinned(&self.ide) {
            ui.horizontal(|ui| {
                if ui.small_button("Stop Reading").clicked() {
                    acts.push(Act::Unpin(id));
                }
                self.labels
                    .show(ui, &words, c.muted)
                    .widget_info(|| WidgetInfo::labeled(Role::Status, true, &words));
            });
        }
    }

    fn services_detail(&mut self, ui: &mut egui::Ui, key: &RowKey, acts: &mut Vec<Act>) {
        let Some(node) = key.node() else {
            if let Some(c) = self
                .ide
                .service_connections()
                .into_iter()
                .find(|c| c.id == key.connection)
                && let Some(act) = connections_ui::page(ui, &mut self.labels, &c)
            {
                acts.push(Act::About(c.id, act));
            }
            return;
        };
        let tabs = self.services.view.tabs(&self.ide);
        let shown = self.services.view.current_tab(&self.ide);
        if tabs.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for (tab, title) in tabs {
                    let on = tab == shown;
                    let r = ui.selectable_label(on, &title);
                    r.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, &title));
                    if r.clicked() {
                        acts.push(Act::Tab(tab));
                    }
                }
            });
        }
        match shown {
            model::DetailTab::Details => {}
            model::DetailTab::Stream(_) => return self.services_stream(ui),
            model::DetailTab::Measurements => return self.services_measured(ui, key),
        }
        if let Some((_, file)) = self.services.view.file(&self.ide) {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Open File").clicked() {
                    acts.push(Act::OpenFile);
                }
                if !file.kind.fields.is_empty() && ui.button("File Settings…").clicked() {
                    acts.push(Act::FileSettings);
                }
            });
        }
        match self.ide.service_detail(key.connection, node) {
            None | Some(DetailView::Loading) => {
                components::state(
                    ui,
                    &ViewState::Loading {
                        what: "details".into(),
                    },
                );
            }
            Some(DetailView::Failed(why)) => {
                components::state(
                    ui,
                    &ViewState::Error {
                        message: why.clone(),
                        action: None,
                    },
                );
            }
            Some(DetailView::Ready(detail)) => {
                let detail = std::sync::Arc::clone(detail);
                sections(ui, key, &detail, &mut self.services, &mut self.labels, acts);
            }
        }
    }

    fn services_act(&mut self, ctx: &egui::Context, act: Act) {
        let view = &mut self.services.view;
        match act {
            Act::Pick(at, how) => view.pick(at, how),
            Act::Step(at, key) => view.step(at, key),
            Act::Toggle(key) => view.toggle(&key),
            Act::More(key) => self.ide.service_more(key.connection, key.node()),
            Act::Run(action) => view.act(&mut self.ide, &action),
            Act::Refresh => {
                for c in self.ide.service_connections() {
                    self.ide.service_refresh(c.id);
                }
            }
            Act::Filter => view.apply_filter(&mut self.ide),
            Act::Reveal(key, field) => {
                self.services.revealed.toggle(&mut self.ide, &key, field);
            }
            Act::Unpin(id) => self.ide.service_keep_stream(id, false),
            Act::Tab(tab) => view.tab = tab,
            Act::Add => self.services.connections.form = ConnectionForm::add(&self.ide),
            Act::Suggested(at) => {
                let s = self.ide.service_suggestions().get(at);
                self.services.connections.form =
                    s.and_then(|s| ConnectionForm::suggested(&self.ide, s));
            }
            Act::About(id, what) => self.services_about(id, what),
            Act::Cancel(id) => self.ide.service_cancel_operation(id),
            Act::OpenFile => {
                if let Some((_, file)) = view.file(&self.ide) {
                    self.open_file(&file.path);
                }
            }
            Act::FileSettings => {
                view.form = view
                    .file(&self.ide)
                    .and_then(|(service, file)| FieldsForm::of_file(&service, &file));
            }
        }
        ctx.request_repaint();
    }

    /// Sorite's own question before something is removed or run: what the
    /// provider wrote is quoted, never the question itself.
    fn services_question(&mut self, ctx: &egui::Context) {
        let Some(q) = self.ide.service_confirmation().cloned() else {
            return;
        };
        let n = q.targets.len();
        let title = if n == 1 {
            format!("{} on {}?", q.title, q.connection_name)
        } else {
            format!("{} {n} on {}?", q.title, q.connection_name)
        };
        let mut answer = None;
        let labels = &mut self.labels;
        let shown = components::dialog(
            ctx,
            egui::Id::unique("services-question"),
            &title,
            |ui| {
                let t = style::tokens(ui.ctx());
                let c = style::colors(ui.ctx());
                egui::ScrollArea::vertical()
                    .id_salt("services-question-targets")
                    .max_height(t.sizes.list_max)
                    .show(ui, |ui| {
                        for target in &q.targets {
                            labels.show(ui, target, c.text).on_hover_text(target);
                        }
                    });
                if !q.changes.is_empty() {
                    ui.add_space(t.spacing.s);
                    labels
                        .show(ui, CHANGES, c.strong)
                        .widget_info(|| WidgetInfo::labeled(Role::Heading, true, CHANGES));
                    egui::ScrollArea::vertical()
                        .id_salt("services-question-changes")
                        .max_height(t.sizes.list_max)
                        .show(ui, |ui| {
                            for change in &q.changes {
                                // What is agreed to is never cut.
                                ui.add(egui::Label::new(change).wrap());
                            }
                        });
                }
                ui.add_space(t.spacing.s);
                for line in model::consequences(&q) {
                    ui.label(line);
                }
                if let Some(why) = &q.elevated {
                    ui.label(format!("It can do more than usual: {why}"));
                }
                if let Some(at) = &q.endpoint {
                    ui.weak(format!("{} leads to {at}.", q.connection_name));
                }
                if let Some(text) = &q.text {
                    ui.add_space(t.spacing.s);
                    ui.weak(format!("{} says:", q.service));
                    ui.add(egui::Label::new(egui::RichText::new(text).color(c.muted)).wrap());
                }
            },
            |ui| {
                if ui.button(&q.title).clicked() {
                    answer = Some(true);
                }
                if components::safe_button(ui, "Cancel").clicked() {
                    answer = Some(false);
                }
            },
        );
        if shown.escape {
            answer = Some(false);
        }
        if let Some(yes) = answer {
            self.services.view.answer(&mut self.ide, q.id, yes);
            ctx.request_repaint();
        }
    }
}

fn action_icon(offer: &Offer) -> Icon {
    offer
        .action
        .icon
        .as_deref()
        .and_then(model_icons::of_contributed)
        .unwrap_or(Icon::Code)
}

/// The tree. Only the rows in view are drawn.
fn tree(
    ui: &mut egui::Ui,
    view: &mut ServicesView,
    labels: &mut Labels,
    ide: &ide_core::Ide,
) -> Vec<Act> {
    let t = style::tokens(ui.ctx());
    let mut acts = Vec::new();
    let row_h = t
        .sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round());
    let reveal = std::mem::take(&mut view.reveal);
    let focused = view.focused.clone();
    let count = view.rows(ide).len();
    let stop = view
        .rows(ide)
        .iter()
        .position(|r| Some(&r.key) == focused.as_ref() && r.selectable())
        .unwrap_or(0);
    let mut area = egui::ScrollArea::vertical()
        .id_salt("services")
        .auto_shrink(false);
    if reveal {
        // Bring the row the keyboard went to into view.
        let height = ui.available_height();
        let pitch = row_h + ui.spacing().item_spacing.y;
        let top = stop as f32 * pitch;
        let id = ui.make_persistent_id("services-scroll");
        let at = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        if top < at {
            area = area.vertical_scroll_offset(top);
        } else if top + pitch > at + height {
            area = area.vertical_scroll_offset(top + pitch - height);
        }
    }
    let scroll = area.show_rows(ui, row_h, count, |ui, range| {
        for i in range {
            let row = view.rows(ide)[i].clone();
            if let RowKind::Note(kind) = row.kind {
                note(ui, labels, &row, kind, row_h, &mut acts);
                continue;
            }
            let selected = view.is_selected(&row.key);
            // Home and End are the tree's too.
            let id = row_id(&row.key);
            if ui.memory(|m| m.has_focus(id)) {
                for (key, to) in [
                    (egui::Key::Home, TreeKey::Home),
                    (egui::Key::End, TreeKey::End),
                ] {
                    if ui.input_mut(|k| k.consume_key(egui::Modifiers::NONE, key)) {
                        acts.push(Act::Step(i, to));
                    }
                }
                if ui.input_mut(|k| k.consume_key(egui::Modifiers::NONE, egui::Key::Space)) {
                    acts.push(Act::Pick(i, Pick::Toggle));
                }
            }
            let r = components::tree_row(
                ui,
                id,
                row_h,
                &row.name(),
                row.level,
                row.expanded,
                selected,
                i == stop,
            );
            if reveal && i == stop {
                r.response.request_focus();
            }
            // The chosen row's own buttons, at its right end.
            let inline = if view.detail_of() == Some(&row.key) {
                view.offers(ide, ActionPlacement::Inline)
            } else {
                Vec::new()
            };
            let mut free = r.rect;
            if !inline.is_empty() {
                let each = icons::button_side(ui) + ui.spacing().item_spacing.x;
                let width = (inline.len() as f32 * each).min(r.rect.width());
                free.max.x -= width;
                let at = egui::Rect::from_min_max(egui::pos2(free.max.x, r.rect.top()), r.rect.max);
                let mut beside = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("inline", &row.key))
                        .max_rect(at)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                for offer in &inline {
                    let name = format!("{} {}", offer.action.title, row.label);
                    let enabled = offer.refused.is_none();
                    let button =
                        icons::button_enabled(&mut beside, action_icon(offer), &name, enabled);
                    if let Some(why) = &offer.refused {
                        button.on_disabled_hover_text(why);
                    } else if button.clicked() {
                        acts.push(Act::Run(offer.action.id.clone()));
                    }
                }
            }
            let twisty = paint_row(ui, labels, &row, free);
            if r.response.clicked() {
                let on_twisty = r
                    .response
                    .interact_pointer_pos()
                    .is_some_and(|p| twisty.is_some_and(|t| p.x <= t.right()));
                let held = ui.input(|i| i.modifiers);
                if on_twisty {
                    acts.push(Act::Toggle(row.key.clone()));
                } else if held.shift {
                    acts.push(Act::Pick(i, Pick::Range));
                } else if held.command {
                    acts.push(Act::Pick(i, Pick::Toggle));
                } else {
                    acts.push(Act::Pick(i, Pick::Only));
                }
            }
            if r.response.double_clicked() && row.expanded.is_some() {
                acts.push(Act::Toggle(row.key.clone()));
            }
            // A menu is about the selection: take the row into it first.
            if r.response.secondary_clicked() && !selected {
                acts.push(Act::Pick(i, Pick::Only));
            }
            if let Some(key) = r.key {
                acts.push(Act::Step(
                    i,
                    match key {
                        components::TreeKey::Up => TreeKey::Up,
                        components::TreeKey::Down => TreeKey::Down,
                        components::TreeKey::Left => TreeKey::Left,
                        components::TreeKey::Right => TreeKey::Right,
                        components::TreeKey::Enter => TreeKey::Enter,
                    },
                ));
            }
            components::context_menu(ui, &r.response, |ui| {
                menu(ui, view, ide, &row, &mut acts);
            });
        }
    });
    let id = ui.make_persistent_id("services-scroll");
    ui.data_mut(|d| d.insert_temp(id, scroll.state.clamped_offset().y));
    acts
}

fn menu(
    ui: &mut egui::Ui,
    view: &ServicesView,
    ide: &ide_core::Ide,
    row: &Row,
    acts: &mut Vec<Act>,
) {
    let mut any = false;
    // What a row offers beside it is in its menu too, for the keyboard.
    let mut offers = view.offers(ide, ActionPlacement::ContextMenu);
    for o in view.offers(ide, ActionPlacement::Inline) {
        if offers.iter().all(|x| x.action.id != o.action.id) {
            offers.push(o);
        }
    }
    for offer in offers {
        any = true;
        let button = ui
            .add_enabled(
                offer.refused.is_none(),
                egui::Button::new(&offer.action.title),
            )
            .on_disabled_hover_text(offer.refused.as_deref().unwrap_or_default());
        if button.clicked() {
            acts.push(Act::Run(offer.action.id.clone()));
            ui.close();
        }
    }
    if let Some((_, file)) = view.file(ide) {
        any = true;
        if ui.button("Open File").clicked() {
            acts.push(Act::OpenFile);
            ui.close();
        }
        if !file.kind.fields.is_empty() && ui.button("File Settings…").clicked() {
            acts.push(Act::FileSettings);
            ui.close();
        }
    }
    if any {
        ui.separator();
    }
    if ui.button("Copy Name").clicked() {
        ui.ctx().copy_text(row.label.clone());
        ui.close();
    }
    if ui.button("Refresh").clicked() {
        acts.push(Act::Refresh);
        ui.close();
    }
}

/// Draw a row's twisty, icon, name, status and cells. Returns where the
/// twisty is.
fn paint_row(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    row: &Row,
    rect: egui::Rect,
) -> Option<egui::Rect> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let side = t.sizes.icon;
    let mid = rect.center().y;
    let icon_at =
        |x: f32| egui::Rect::from_min_size(egui::pos2(x, mid - side / 2.0), egui::vec2(side, side));
    let mut x = rect.left() + t.spacing.s + (row.level - 1) as f32 * t.sizes.indent;
    let twisty = row.expanded.map(|open| {
        let at = icon_at(x);
        let icon = if open { Icon::Down } else { Icon::Chevron };
        icons::paint(ui.painter(), at, icon, c.muted);
        at
    });
    x += side + t.spacing.s;
    let icon = row
        .icon
        .as_deref()
        .and_then(model_icons::of_contributed)
        .unwrap_or(if row.kind == RowKind::Connection {
            Icon::Box
        } else {
            Icon::File
        });
    icons::paint(ui.painter(), icon_at(x), icon, c.muted);
    x += side + t.spacing.s;
    let mut text = |ui: &egui::Ui, x: &mut f32, words: &str, color| {
        let room = rect.right() - *x - t.spacing.s;
        if words.is_empty() || room < t.spacing.m {
            return;
        }
        let l = labels.lay(ui.ctx(), words, color, room);
        let s = Labels::size(ui.ctx(), &l);
        labels.paint(ui.painter(), egui::pos2(*x, mid - s.y / 2.0), &l);
        *x += s.x + t.spacing.m;
    };
    text(ui, &mut x, &row.label, c.text);
    if let Some((words, how)) = &row.status {
        // A dot in the tone, and the word: never colour alone.
        let color = tone(ui.ctx(), *how);
        let r = t.spacing.s / 2.0;
        if x + 2.0 * r < rect.right() {
            ui.painter().circle_filled(egui::pos2(x + r, mid), r, color);
            x += 2.0 * r + t.spacing.s;
            text(ui, &mut x, words, color);
        }
    }
    text(ui, &mut x, &row.description, c.muted);
    for cell in &row.cells {
        text(ui, &mut x, cell, c.muted);
    }
    twisty
}

/// Words among the rows: reading, an error, a limit, or the next page.
fn note(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    row: &Row,
    kind: NoteKind,
    height: f32,
    acts: &mut Vec<Act>,
) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_height(height);
            ui.add_space(t.spacing.s + row.level as f32 * t.sizes.indent);
            if kind == NoteKind::More {
                if ui.link(&row.label).clicked() {
                    acts.push(Act::More(row.key.clone()));
                }
                return;
            }
            if kind == NoteKind::Error && ui.small_button("Try Again").clicked() {
                acts.push(Act::Refresh);
            }
            let ask = match kind {
                NoteKind::Access => Some(("Allow Access…", About::Access)),
                NoteKind::Disconnected => Some(("Connect", About::Connect)),
                _ => None,
            };
            if let Some((words, what)) = ask
                && ui.small_button(words).clicked()
            {
                acts.push(Act::About(row.key.connection, what));
            }
            let color = if kind == NoteKind::Error {
                c.error
            } else {
                c.muted
            };
            let r = labels.show(ui, &row.label, color);
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &row.label));
            r.on_hover_text(&row.label);
        },
    );
}

/// The sections of a resource's details.
fn sections(
    ui: &mut egui::Ui,
    key: &RowKey,
    detail: &Detail,
    state: &mut ServicesUi,
    labels: &mut Labels,
    acts: &mut Vec<Act>,
) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt(("services-detail", key))
        .auto_shrink(false)
        .show(ui, |ui| {
            labels.show(ui, &detail.title, c.strong);
            for (s, section) in detail.sections.iter().enumerate() {
                ui.push_id(s, |ui| {
                    ui.add_space(t.spacing.m);
                    let title = match section {
                        DetailSection::Fields { title, .. }
                        | DetailSection::Table { title, .. }
                        | DetailSection::Text { title, .. }
                        | DetailSection::Markdown { title, .. } => title,
                    };
                    labels
                        .show(ui, title, c.strong)
                        .widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
                    match section {
                        DetailSection::Fields { rows, .. } => {
                            for (r, field) in rows.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    let from = ui.cursor().left();
                                    labels.show_within(
                                        ui,
                                        &field.key,
                                        c.muted,
                                        t.sizes.field_narrow,
                                    );
                                    let used = ui.cursor().left() - from;
                                    ui.add_space((t.sizes.field_narrow - used).max(0.0));
                                    if field.sensitive {
                                        let on = state.revealed.is(key, (s, r));
                                        let (icon, verb) = if on {
                                            (Icon::Close, "Hide")
                                        } else {
                                            (Icon::Eye, "Show")
                                        };
                                        let name = format!("{verb} {}", field.key);
                                        if icons::button(ui, icon, &name).clicked() {
                                            acts.push(Act::Reveal(key.clone(), (s, r)));
                                        }
                                    }
                                    let mut lines = field.value.lines();
                                    let first = lines.next().unwrap_or_default();
                                    let rest: Vec<&str> = lines.collect();
                                    if rest.is_empty() {
                                        labels.show(ui, first, c.text).on_hover_text(first);
                                    } else {
                                        ui.vertical(|ui| {
                                            for line in std::iter::once(first).chain(rest) {
                                                labels.show(ui, line, c.text).on_hover_text(line);
                                            }
                                        });
                                    }
                                });
                            }
                        }
                        DetailSection::Table { columns, rows, .. } => {
                            table(
                                ui,
                                title,
                                columns,
                                rows.len(),
                                state.cells.entry(s).or_default(),
                                |r, col| rows[r].get(col).map(cell_text).unwrap_or_default(),
                            );
                        }
                        DetailSection::Text { text, .. } => {
                            let lines: Vec<&str> = text.lines().collect();
                            let height = ui.text_style_height(&egui::TextStyle::Body).round();
                            let shown = lines.len().min(TEXT_LINES) as f32;
                            egui::ScrollArea::vertical()
                                .id_salt("text")
                                .max_height(shown * (height + ui.spacing().item_spacing.y) + height)
                                .show_rows(ui, height, lines.len(), |ui, range| {
                                    for line in &lines[range] {
                                        labels.show(ui, line, c.text).on_hover_text(*line);
                                    }
                                });
                        }
                        DetailSection::Markdown { text, .. } => markdown(ui, text),
                    }
                });
            }
            if detail.truncated {
                ui.add_space(t.spacing.m);
                said(ui, "Some of this was cut to fit Sorite's limits.", c.muted);
            }
        });
}

/// A table as high as its rows, up to a limit.
pub(super) fn table(
    ui: &mut egui::Ui,
    title: &str,
    columns: &[String],
    rows: usize,
    current: &mut (usize, usize),
    cell: impl FnMut(usize, usize) -> String,
) {
    let t = style::tokens(ui.ctx());
    let width = (ui.available_width() / columns.len().max(1) as f32).max(t.sizes.field_narrow);
    let columns: Vec<(&str, f32)> = columns.iter().map(|c| (c.as_str(), width)).collect();
    let shown = rows.min(TABLE_ROWS) as f32 + 1.0;
    let height = shown * (t.sizes.row + ui.spacing().item_spacing.y) + t.sizes.scrollbar;
    ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
        components::grid(ui, title, &columns, rows, current, cell);
    });
}

/// Markdown as text only: no links, no images, no HTML.
fn markdown(ui: &mut egui::Ui, text: &str) {
    let t = style::tokens(ui.ctx());
    for line in model::markdown(text) {
        match line {
            MarkdownLine::Heading(words) => {
                ui.strong(words);
            }
            MarkdownLine::Text(runs) => paragraph(ui, &runs, ""),
            MarkdownLine::Bullet(runs) => paragraph(ui, &runs, "•  "),
            MarkdownLine::Code(words) => {
                ui.add(egui::Label::new(egui::RichText::new(words).monospace()).wrap());
            }
            MarkdownLine::Gap => ui.add_space(t.spacing.s),
        }
    }
}

fn paragraph(ui: &mut egui::Ui, runs: &[(String, RunStyle)], lead: &str) {
    let c = style::colors(ui.ctx());
    let mut job = egui::text::LayoutJob::default();
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let mut add = |words: &str, font: &egui::FontId, color| {
        job.append(
            words,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    };
    add(lead, &body, c.muted);
    for (words, how) in runs {
        match how {
            RunStyle::Plain => add(words, &body, c.text),
            RunStyle::Strong => add(words, &body, c.strong),
            RunStyle::Code => add(words, &mono, c.text),
        }
    }
    ui.add(egui::Label::new(job).wrap());
}
