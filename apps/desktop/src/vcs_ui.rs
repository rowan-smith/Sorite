//! The Version Control tool window (NF-019). The model is
//! `ide_workbench::model::vcs`: repositories, changed files grouped by
//! the provider's states, change actions, the message operations and the
//! provider's other operations. This draws it and forwards the choices;
//! operations open the shared operation form (plan, review, run).

use std::path::Path;

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::Notice;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::vcs::{Intent, MessageOperation, VcsView};
use ide_workbench::model::vcs_form::OperationForm;

use super::{Dialog, SoriteApp};
use crate::components;
use crate::icons;
use crate::labels::Labels;
use crate::style;
use crate::workflows::named;

/// What a click asks for beyond the model's intents.
enum Ask {
    Intent(Intent),
    Form(Box<OperationForm>),
    Message(MessageOperation),
}

impl SoriteApp {
    pub(super) fn vcs_view(&mut self, ui: &mut egui::Ui) {
        let workspace = self.ide.workspace().map(|w| w.root().to_path_buf());
        let view = self.vcs.view(&mut self.ide, workspace.as_deref());
        let mut asks = Vec::new();
        // Pull and merge requests (Phase 3 037) above the changes, so the
        // changes' list keeps the rest of the window.
        let room = ui.available_height() * 0.6; // not a size: a share of the window
        egui::ScrollArea::vertical()
            .id_salt("vcs-change-requests-scroll")
            .max_height(room)
            .show(ui, |ui| self.change_requests_section(ui));
        // What the changes may affect, before committing (P4-030).
        self.change_impact_section(ui, super::change_impact_ui::Place::VersionControl);
        // History at the point of use (P4-032): read only while open.
        self.history_context_section(ui);
        draw(
            ui,
            &mut self.vcs.message,
            &mut self.labels,
            &view,
            &mut asks,
        );
        for ask in asks {
            match ask {
                Ask::Form(form) => self.dialog = Some(Dialog::VcsOperation(form)),
                Ask::Message(op) => {
                    if let Some(form) = self.vcs.open_message_form(&self.ide, &view, &op) {
                        self.dialog = Some(Dialog::VcsOperation(Box::new(form)));
                    }
                }
                Ask::Intent(intent) => match self.vcs.apply(&mut self.ide, &view, intent) {
                    Ok(then) => {
                        for t in then {
                            match t {
                                Intent::Open(path) => self.open_file(&path),
                                Intent::Compare { path, choice } => {
                                    self.open_comparison(&path, choice);
                                }
                                Intent::History { path, is_dir } => {
                                    let _ = self.open_history(&path, is_dir);
                                }
                                Intent::Merge(path) => self.open_merge(&path),
                                _ => {}
                            }
                        }
                    }
                    Err(e) => self.notify(Notice::Warning(e)),
                },
            }
        }
    }
}

impl SoriteApp {
    /// What the explorer asks version control about `path` (NF-019).
    pub(super) fn explorer_vcs(&mut self, path: &Path, is_dir: bool, ask: crate::explorer::VcsAsk) {
        use crate::explorer::VcsAsk;
        match ask {
            VcsAsk::Changes => self.open_comparison(path, None),
            VcsAsk::Merge => self.open_merge(path),
            VcsAsk::WhyIgnored => {
                let why = self.ide.vcs_explain_ignore(path, is_dir);
                let tracked = self.ide.exclusions().status(path, is_dir).tracked;
                let shown = |p: &Path| -> String {
                    match self.ide.owner_root(p) {
                        Some(w) => p
                            .strip_prefix(w.root())
                            .unwrap_or(p)
                            .to_string_lossy()
                            .into_owned(),
                        None => p.display().to_string(),
                    }
                };
                let name = shown(path);
                let source = why.as_ref().map(|w| shown(&w.source)).unwrap_or_default();
                let via = why
                    .as_ref()
                    .and_then(|w| w.via_parent.as_deref())
                    .map(shown);
                let text = ide_workbench::model::vcs::explain_ignore(
                    &name,
                    why.as_ref(),
                    tracked,
                    &source,
                    via.as_deref(),
                );
                self.notify(Notice::Info(text));
                if let Some(w) = why
                    && self.ide.owner_root(&w.source).is_some()
                {
                    let at = ide_core::text::Utf16Position {
                        line: w.line.saturating_sub(1) as u32,
                        character: 0,
                    };
                    let events = self.ide.open_problem(&w.source, at);
                    self.handle_ide_events(events);
                }
            }
            VcsAsk::Ignore => match self.ide.vcs_propose_ignore(path, is_dir) {
                Ok(proposal) => self.review(proposal),
                Err(e) => self.notify(Notice::Warning(e)),
            },
        }
    }
}

fn row_height(ui: &egui::Ui) -> f32 {
    let t = style::tokens(ui.ctx());
    t.sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round())
}

fn draw(
    ui: &mut egui::Ui,
    message: &mut String,
    labels: &mut Labels,
    view: &VcsView,
    asks: &mut Vec<Ask>,
) {
    let c = style::colors(ui.ctx());
    ui.horizontal(|ui| {
        if view.repos.len() > 1 {
            let label = ui.label("Repository:");
            let current = view
                .repos
                .iter()
                .find(|r| r.chosen)
                .map_or_else(String::new, |r| r.text.clone());
            egui::ComboBox::from_id_salt("vcs-repository")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for r in &view.repos {
                        if ui.selectable_label(r.chosen, &r.text).clicked() {
                            asks.push(Ask::Intent(Intent::ChooseRepository(r.root.clone())));
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        }
        if view.root.is_some()
            && icons::button(ui, Icon::Restart, "Refresh version control status").clicked()
        {
            asks.push(Ask::Intent(Intent::Refresh));
        }
        if view.history
            && let Some(root) = &view.root
            && ui
                .button("History")
                .on_hover_text("Show the repository's history")
                .clicked()
        {
            asks.push(Ask::Intent(Intent::History {
                path: root.clone(),
                is_dir: true,
            }));
        }
        if let Some((text, hover)) = &view.header {
            let r = ui.label(text).on_hover_text(hover);
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, hover));
        }
    });
    // Each running operation with its progress, and Cancel.
    for (run, summary) in &view.runs {
        ui.horizontal(|ui| {
            let r = ui.label(egui::RichText::new(summary).color(style::colors(ui.ctx()).muted));
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, summary));
            if icons::button(ui, Icon::Stop, &format!("Cancel {summary}")).clicked() {
                asks.push(Ask::Intent(Intent::CancelRun(*run)));
            }
        });
    }
    // The provider's operations, as it groups them.
    if let Some(offer) = &view.offer
        && !view.operation_groups.is_empty()
    {
        ui.horizontal_wrapped(|ui| {
            for (group, ops) in &view.operation_groups {
                ui.menu_button(group, |ui| {
                    for &i in ops {
                        if ui
                            .button(format!("{}…", offer.operations[i].label))
                            .clicked()
                        {
                            asks.push(Ask::Form(Box::new(OperationForm::new(offer.clone(), i))));
                            ui.close();
                        }
                    }
                });
            }
        });
    }
    // The message and the operations that take it.
    if !view.message_operations.is_empty() {
        named(
            ui.add(
                egui::TextEdit::multiline(message)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("Message"),
            ),
            "Message",
        );
        ui.horizontal(|ui| {
            for op in &view.message_operations {
                let enabled = !message.trim().is_empty();
                if ui
                    .add_enabled(enabled, egui::Button::new(format!("{}…", op.label)))
                    .on_disabled_hover_text("Type a message first")
                    .clicked()
                {
                    // The form reviews and runs it like any operation.
                    asks.push(Ask::Message(op.clone()));
                }
            }
        });
    }
    // Pending, stale and failed reads (NF-019 with NF-008's slow and
    // disconnecting targets): the list stays while a newer one is read,
    // and a failed read offers to try again.
    if view.refreshing {
        let text = "Refreshing the status… the list may be out of date.";
        let r = ui.label(egui::RichText::new(text).color(style::colors(ui.ctx()).muted));
        r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
    }
    if let Some(note) = &view.note {
        if view.failed {
            let c = style::colors(ui.ctx());
            let r = ui.label(egui::RichText::new(note).color(c.error));
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, note));
            if ui.button("Try Again").clicked() {
                asks.push(Ask::Intent(Intent::Refresh));
            }
        } else {
            ui.weak(note);
        }
    }
    let h = row_height(ui);
    let t = style::tokens(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt("vcs-changes")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (g, group) in view.groups.iter().enumerate() {
                let title = format!("{} ({})", group.title, group.rows.len());
                egui::CollapsingHeader::new(&title)
                    .id_salt(("vcs-group", &group.title))
                    .default_open(true)
                    .show(ui, |ui| {
                        if !view.actions.is_empty() {
                            ui.horizontal(|ui| {
                                for a in &view.actions {
                                    if ui
                                        .small_button(format!("{} All", a.label))
                                        .on_hover_text(format!(
                                            "{} every file in {}",
                                            a.label, group.title
                                        ))
                                        .clicked()
                                    {
                                        asks.push(Ask::Intent(Intent::ApplyGroup {
                                            group: g,
                                            action: a.id.clone(),
                                        }));
                                    }
                                }
                            });
                        }
                        for (i, row) in group.rows.iter().enumerate() {
                            let name = format!("{}, {}", row.text, row.words);
                            let r = components::tree_row(
                                ui,
                                egui::Id::unique(("sorite-", "vcs-change", g, i)),
                                h,
                                &name,
                                2,
                                None,
                                row.selected,
                                i == 0,
                            );
                            let x = r.rect.left() + t.spacing.s;
                            let mid = r.rect.center().y;
                            let letter = labels.lay(ui.ctx(), row.letter, c.muted, t.spacing.l);
                            let ls = Labels::size(ui.ctx(), &letter);
                            labels.paint(ui.painter(), egui::pos2(x, mid - ls.y / 2.0), &letter);
                            let x = x + t.spacing.l + t.spacing.s;
                            let room = (r.rect.right() - x - t.spacing.s).max(0.0);
                            let text = labels.lay(ui.ctx(), &row.text, c.text, room);
                            let ts = Labels::size(ui.ctx(), &text);
                            labels.paint(ui.painter(), egui::pos2(x, mid - ts.y / 2.0), &text);
                            let open = r.response.double_clicked()
                                || r.key == Some(components::TreeKey::Enter)
                                || (r.response.has_focus()
                                    && ui.input(|i| i.key_pressed(Key::Enter)));
                            if open && row.conflict {
                                asks.push(Ask::Intent(Intent::Merge(row.path.clone())));
                            } else if open {
                                asks.push(Ask::Intent(Intent::Compare {
                                    path: row.path.clone(),
                                    choice: None,
                                }));
                            } else if r.response.clicked() {
                                asks.push(Ask::Intent(Intent::Select(row.path.clone())));
                            }
                            r.response.on_hover_text(&row.words).context_menu(|ui| {
                                if row.conflict && ui.button("Open in Merge Editor").clicked() {
                                    asks.push(Ask::Intent(Intent::Merge(row.path.clone())));
                                    ui.close();
                                }
                                if ui.button("Show Changes").clicked() {
                                    asks.push(Ask::Intent(Intent::Compare {
                                        path: row.path.clone(),
                                        choice: None,
                                    }));
                                    ui.close();
                                }
                                for (i, label) in view.comparisons.iter().enumerate() {
                                    let name = format!(
                                        "Compare: {}",
                                        ide_workbench::model::diff::short_label(label)
                                    );
                                    if ui.button(name).clicked() {
                                        asks.push(Ask::Intent(Intent::Compare {
                                            path: row.path.clone(),
                                            choice: Some(i),
                                        }));
                                        ui.close();
                                    }
                                }
                                if view.history && ui.button("Show History").clicked() {
                                    asks.push(Ask::Intent(Intent::History {
                                        path: row.path.clone(),
                                        is_dir: false,
                                    }));
                                    ui.close();
                                }
                                if ui.button("Open File").clicked() {
                                    asks.push(Ask::Intent(Intent::Open(row.path.clone())));
                                    ui.close();
                                }
                                for a in &view.actions {
                                    if ui.button(&a.label).clicked() {
                                        asks.push(Ask::Intent(Intent::Apply {
                                            path: row.path.clone(),
                                            action: a.id.clone(),
                                        }));
                                        ui.close();
                                    }
                                }
                            });
                        }
                    });
            }
            if view.more {
                ui.weak("More changed files than shown.");
            }
        });
}

impl SoriteApp {
    /// The active document's file.
    pub(super) fn active_path(&self) -> Option<std::path::PathBuf> {
        self.active()
            .and_then(|d| self.ide.document(d))
            .map(|d| d.path.clone())
    }

    /// `vcs.nextChange` / `vcs.previousChange`: the caret to the first
    /// line of the next (previous) change mark of the active document.
    pub(super) fn step_change(&mut self, forward: bool) {
        let Some(doc) = self.active() else {
            return;
        };
        let Some(d) = self.ide.document(doc) else {
            return;
        };
        let line = d.text.char_to_line(d.selection.head);
        let Some(to) = self
            .views
            .get(&doc)
            .and_then(|v| v.step_change(line, forward))
        else {
            self.notify(Notice::Info("No changes in this file".into()));
            return;
        };
        let at = d
            .text
            .line_to_char(to.min(d.text.len_lines().saturating_sub(1)));
        self.ide
            .set_selection(doc, ide_core::text::Selection::caret(at));
        self.views.entry(doc).or_default().scroll_to_caret = true;
    }

    /// `vcs.operations`: pick one of the operations of the repository
    /// owning the active file (else the workspace folder).
    pub(super) fn pick_vcs_operation(&mut self) {
        let Some(path) = self
            .active_path()
            .or_else(|| self.ide.workspace().map(|w| w.root().to_path_buf()))
        else {
            return;
        };
        let offers = self.ide.vcs_operations(&path);
        let offer = offers
            .iter()
            .find(|o| o.target.repository)
            .or_else(|| offers.first())
            .cloned();
        match offer {
            Some(offer) if !offer.operations.is_empty() => {
                self.dialog = Some(Dialog::VcsOperationPicker(
                    Box::new(offer),
                    crate::workflows::Picker::default(),
                ));
            }
            _ => self.notify(Notice::Info(
                "No version control operations for this file".into(),
            )),
        }
    }
}

/// Base lines a change's preview shows at most.
const PREVIEW_LINES: usize = 20;

impl SoriteApp {
    /// `vcs.revertChange`: the change at the caret back to the base's
    /// lines (one undoable edit).
    pub(super) fn revert_change_at_caret(&mut self) {
        let Some(doc) = self.active() else {
            return;
        };
        let Some(line) = self
            .ide
            .document(doc)
            .map(|d| d.text.char_to_line(d.selection.head))
        else {
            return;
        };
        if !self.revert_change(doc, line) {
            self.notify(Notice::Info("No change on this line".into()));
        }
    }

    /// Put the base's lines back for the change on `line` of `doc`.
    fn revert_change(&mut self, doc: ide_core::documents::DocumentId, line: usize) -> bool {
        use ide_core::text::{EditCommand, Selection};
        let Some(preview) = self.views.get(&doc).and_then(|v| v.change_preview(line)) else {
            return false;
        };
        let Some(text) = self.ide.document(doc).map(|d| d.text.text()) else {
            return false;
        };
        let (range, insert) =
            ide_workbench::model::changes::revert_edit(&text, &preview.mark, &preview.base);
        self.ide
            .set_selection(doc, Selection::new(range.start, range.end));
        self.ide.edit(doc, EditCommand::Insert(insert));
        self.views.entry(doc).or_default().scroll_to_caret = true;
        true
    }

    /// The open change preview (`changes.ts` preview): what the change
    /// replaced, laid out by the editor view, with Revert, Previous and
    /// Next Change, and Close (Escape).
    pub(super) fn change_popup(&mut self, ctx: &egui::Context) {
        let Some(popup) = self.change_preview else {
            return;
        };
        let preview = (self.active() == Some(popup.doc))
            .then(|| self.views.get(&popup.doc))
            .flatten()
            .and_then(|v| v.change_preview(popup.line));
        let Some(preview) = preview else {
            self.change_preview = None;
            return;
        };
        let c = style::colors(ctx);
        let t = style::tokens(ctx);
        enum Do {
            Revert,
            Step(bool),
            Close,
        }
        let mut action = None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = Some(Do::Close);
        }
        let labels = &mut self.labels;
        egui::Area::new(egui::Id::unique("sorite-change-preview"))
            .order(egui::Order::Foreground)
            .fixed_pos(popup.at + egui::vec2(t.spacing.m, t.spacing.m))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(t.sizes.dialog);
                    let title = preview.title();
                    let r = ui.label(egui::RichText::new(&title).strong());
                    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &title));
                    let room = t.sizes.dialog;
                    for text in preview.base.iter().take(PREVIEW_LINES) {
                        let laid = labels.lay(ui.ctx(), text, c.muted, room);
                        let size = crate::labels::Labels::size(ui.ctx(), &laid);
                        let (rect, r) = ui.allocate_exact_size(
                            egui::vec2(size.x.max(t.spacing.m), size.y),
                            egui::Sense::hover(),
                        );
                        labels.paint(ui.painter(), rect.min, &laid);
                        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
                    }
                    if preview.base.len() > PREVIEW_LINES {
                        ui.weak(format!("… {} more", preview.base.len() - PREVIEW_LINES));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Revert").clicked() {
                            action = Some(Do::Revert);
                        }
                        if icons::button(ui, Icon::Up, "Previous Change").clicked() {
                            action = Some(Do::Step(false));
                        }
                        if icons::button(ui, Icon::Down, "Next Change").clicked() {
                            action = Some(Do::Step(true));
                        }
                        if icons::button(ui, Icon::Close, "Close Preview").clicked() {
                            action = Some(Do::Close);
                        }
                    });
                });
            });
        match action {
            Some(Do::Revert) => {
                self.revert_change(popup.doc, popup.line);
                self.change_preview = None;
            }
            Some(Do::Step(forward)) => {
                self.step_change(forward);
                let line = self
                    .ide
                    .document(popup.doc)
                    .map(|d| d.text.char_to_line(d.selection.head));
                if let (Some(line), Some(p)) = (line, self.change_preview.as_mut()) {
                    p.line = line;
                }
            }
            Some(Do::Close) => self.change_preview = None,
            None => {}
        }
    }
}
