//! The Snapshots window (P4E-065): draws `ide_workbench::model::snapshots`.
//! Nothing is accepted here without the dialog that names each file.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::languages::testing::{TestRef, TestSelection};
use ide_core::resources::ResourceOp;
use ide_core::snapshots::{Change, Item, OF_TEST, SHOW, State, VIEW, Value};
use ide_core::vcs::diff::DiffSide;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::snapshots::{self as model, Kind, SnapshotsModel};

use super::data_tools_ui::line;
use super::image_ui::Pair;
use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

/// How much of the height the list takes beside a chosen snapshot.
const LIST_SHARE: f32 = 0.4; // not a size: a share
/// Rows of a comparison that are shown at least.
const LEAST_ROWS: f32 = 8.0; // not a size: a count

enum Act {
    Again,
    Accept(Vec<usize>),
    Reject(Vec<usize>),
    Undo,
    Open(PathBuf, Option<usize>),
    Compare(usize),
    Run(String, String),
}

fn said(ui: &mut egui::Ui, role: Role, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(role, true, text));
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_snapshots_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => {
                self.snapshots.show_only(None);
                self.show_view(VIEW);
            }
            OF_TEST => {
                let at = match self.active() {
                    Some(doc) => self.ide.snapshot_test_at(doc),
                    None => Err("Open a file first".into()),
                };
                match at {
                    Ok((project, test)) => {
                        let node = self.ide.test_node(&project, &test);
                        let name = node.map_or_else(|| test.clone(), |n| n.item.label);
                        self.snapshots.show_only(Some((project, test, name)));
                        self.show_view(VIEW);
                    }
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            _ => return false,
        }
        true
    }

    /// Once per frame: what was read is kept up to date while the window
    /// shows, and forgotten when it does not.
    pub(super) fn follow_snapshots(&mut self, ctx: &egui::Context) {
        if !self.ide.snapshots_on() {
            self.snapshots.close();
            return;
        }
        if !self.shell_view_shown(VIEW) {
            if self.ide.snapshots().is_some() || self.ide.reading_snapshots() {
                self.ide.close_snapshots();
                self.snapshots.close();
            }
            return;
        }
        self.ide.look_at_snapshots(Instant::now());
        if self.snapshots.follow(self.ide.snapshots()) {
            ctx.request_repaint();
        }
    }

    pub(super) fn snapshots_view(&mut self, ui: &mut egui::Ui) {
        match self.snapshots_contents(ui) {
            None => {}
            Some(Act::Again) => self.ide.read_snapshots(),
            Some(Act::Accept(chosen)) => {
                let change = self.ide.accept_snapshots(&chosen);
                self.review_snapshots(change);
            }
            Some(Act::Reject(chosen)) => {
                let change = self.ide.reject_snapshots(&chosen);
                self.review_snapshots(change);
            }
            Some(Act::Undo) => {
                self.snapshots.error = self.ide.undo_snapshot_change().err();
            }
            Some(Act::Open(path, line)) => self.open_at(&path, line),
            Some(Act::Compare(at)) => self.compare_snapshot(at),
            Some(Act::Run(project, id)) => {
                let only = TestSelection::Items(vec![TestRef::test(id)]);
                self.snapshots.error = self.ide.run_tests(&project, only).err();
            }
        }
    }

    fn review_snapshots(&mut self, change: Result<Change, String>) {
        match change {
            Ok(change) => {
                self.snapshots.error = None;
                self.dialog = Some(Dialog::Snapshots(Box::new(change)));
            }
            Err(why) => self.snapshots.error = Some(why),
        }
    }

    /// The expected file as it is and as it would be, in a comparison tab.
    fn compare_snapshot(&mut self, at: usize) {
        let change = match self.ide.accept_snapshots(&[at]) {
            Ok(change) => change,
            Err(why) => {
                self.snapshots.error = Some(why);
                return;
            }
        };
        let Some((path, text)) = change.text() else {
            return;
        };
        let (path, side) = (path.to_path_buf(), DiffSide::Proposed(text.into()));
        let label = "Expected and new";
        if !self.open_core_comparison(path, DiffSide::Disk, side, "proposed", label) {
            self.notify(Notice::Info("This file cannot be compared".into()));
        }
    }

    pub(super) fn snapshots_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        change: Box<Change>,
    ) -> Option<Dialog> {
        let (mut go, mut keep) = (false, true);
        modal.show(ctx, |ui| {
            let c = style::colors(ui.ctx());
            ui.heading(change.title());
            ui.label("These files change. Undo brings all of them back.");
            let height = ui.ctx().content_rect().height() * LIST_SHARE;
            egui::ScrollArea::vertical()
                .max_height(height)
                .show(ui, |ui| {
                    for step in &change.steps {
                        let text = match &step.op {
                            ResourceOp::Write { path, .. } => {
                                format!("Write {}", self.shown_path(path))
                            }
                            ResourceOp::Delete { path, .. } => {
                                format!("Delete {}", self.shown_path(path))
                            }
                            ResourceOp::Move { from, to } => {
                                let to = self.shown_path(to);
                                format!("Move {} to {to}", self.shown_path(from))
                            }
                            _ => step.description.clone(),
                        };
                        said(ui, Role::ListItem, c.text, &text);
                    }
                });
            ui.horizontal(|ui| {
                let button = ui.button(change.title());
                go = button.clicked();
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if go {
            self.snapshots.error = self.ide.apply_snapshot_change(&change).err();
            return None;
        }
        keep.then_some(Dialog::Snapshots(change))
    }

    fn snapshots_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let mut act = None;
        let undo = self.ide.undoable_snapshot_change().map(str::to_owned);
        let reading = self.ide.reading_snapshots();
        let m = &mut self.snapshots;
        ui.horizontal_wrapped(|ui| {
            if icons::button(ui, Icon::Refresh, "Read Snapshots Again").clicked() {
                act = Some(Act::Again);
            }
            if let Some(all) = m.all_ticked() {
                let mut on = all;
                if ui.checkbox(&mut on, "All").changed() {
                    m.tick_all();
                }
            }
            let ticked = m.ticked();
            if !ticked.is_empty() {
                let n = ticked.len();
                if ui.button(format!("Accept {n} Ticked…")).clicked() {
                    act = Some(Act::Accept(ticked.clone()));
                }
                if ui.button(format!("Reject {n} Ticked…")).clicked() {
                    act = Some(Act::Reject(ticked));
                }
            }
            if let Some(title) = &undo
                && ui.button(format!("Undo {title}")).clicked()
            {
                act = Some(Act::Undo);
            }
            if reading {
                ui.spinner();
            }
        });
        if let Some(why) = &m.error {
            said(ui, Role::Status, c.error, why);
        }
        if let Some(name) = m.only().map(str::to_owned) {
            ui.horizontal_wrapped(|ui| {
                said(ui, Role::Label, c.muted, &format!("Only of {name}"));
                if ui.button("Show All").clicked() {
                    m.show_only(None);
                }
            });
        }
        let mut filter = m.filter().to_owned();
        let field = ui.add(
            egui::TextEdit::singleline(&mut filter)
                .hint_text("Filter by name, file, tool or test")
                .desired_width(f32::INFINITY),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter snapshots"));
        m.set_filter(filter);
        let listing = self.ide.snapshots().cloned();
        m.follow(listing.as_ref());
        for note in listing.iter().flat_map(|l| &l.notes) {
            said(ui, Role::Status, c.warning, note);
        }
        if m.rows().is_empty() {
            let text = model::nothing(listing.as_deref(), m.filter(), m.only().is_some());
            said(ui, Role::Status, c.muted, text);
            return act;
        }
        let room = ui.available_height();
        let chosen = m.chosen().map(|(i, item)| (i, item.clone()));
        let height = match chosen {
            Some(_) => room * LIST_SHARE,
            None => room,
        };
        rows(ui, m, height);
        if let Some((at, item)) = chosen {
            ui.separator();
            let more = self.snapshot_detail(ui, at, &item);
            act = more.or(act);
        }
        act
    }

    fn snapshot_detail(&mut self, ui: &mut egui::Ui, at: usize, item: &Item) -> Option<Act> {
        let height = ui.available_height();
        egui::ScrollArea::vertical()
            .id_salt("snapshot-detail")
            .auto_shrink(false)
            .show(ui, |ui| {
                let top = ui.cursor().top();
                let act = self.snapshot_facts(ui, at, item);
                let used = ui.cursor().top() - top;
                let least = components::row_height(ui) * LEAST_ROWS;
                let left = (height - used - ui.spacing().item_spacing.y).max(least);
                let picture = item
                    .waiting()
                    .is_some_and(|w| matches!(w.new, Value::Picture(_)));
                if picture {
                    self.snapshot_pictures_view(ui, item, left);
                } else if let Some(found) = self.snapshots.lines() {
                    lines(ui, &found, left);
                }
                act
            })
            .inner
    }

    fn snapshot_facts(&mut self, ui: &mut egui::Ui, at: usize, item: &Item) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let mut act = None;
        let name = format!("{}, {}", item.name, item.tool.label());
        said(ui, Role::Heading, c.strong, &name);
        let root = (self.ide.owner_root(&item.file)).map(|w| w.root().to_path_buf());
        let shown = self.shown_path(&item.file);
        said(ui, Role::Label, c.muted, &shown);
        for finding in model::findings(item, ide_workbench::model::test_lab::now()) {
            said(ui, Role::Label, c.text, &finding);
        }
        ui.horizontal_wrapped(|ui| {
            if let State::Waiting(w) = &item.state {
                if ui.button("Accept…").clicked() {
                    act = Some(Act::Accept(vec![at]));
                }
                if w.received.is_some() && ui.button("Reject…").clicked() {
                    act = Some(Act::Reject(vec![at]));
                }
                let text = matches!(w.new, Value::Text(_));
                if text && ui.button("Compare Side by Side").clicked() {
                    act = Some(Act::Compare(at));
                }
            }
            if let Some(test) = &item.test
                && ui.button("Run Test").clicked()
            {
                act = Some(Act::Run(test.project.clone(), test.id.clone()));
            }
            if let Some((path, line)) = &item.source
                && ui.button("Go to Test").clicked()
            {
                let line = line.map(|l| l as usize);
                act = Some(Act::Open(path.clone(), line));
            }
            let made = item.waiting().is_none_or(|w| w.old != Value::None);
            if made && ui.button("Open Expected").clicked() {
                act = Some(Act::Open(item.file.clone(), None));
            }
        });
        if let Some((why, command)) = model::by_tool(item, root.as_deref()) {
            said(ui, Role::Label, c.muted, why);
            if let Some(command) = command {
                ui.horizontal_wrapped(|ui| {
                    let text = egui::RichText::new(&command).monospace();
                    ui.add(egui::Label::new(text).selectable(true).wrap());
                    if ui.button("Copy Command").clicked() {
                        ui.ctx().copy_text(command);
                    }
                });
            }
        }
        act
    }

    fn snapshot_pictures_view(&mut self, ui: &mut egui::Ui, item: &Item, height: f32) {
        let c = style::colors(ui.ctx());
        let t = style::tokens(ui.ctx());
        let m = &mut self.snapshots;
        let old = item.waiting().is_some_and(|w| w.old != Value::None);
        if old {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut m.look.differences, false, "Side by Side");
                ui.selectable_value(&mut m.look.differences, true, "Differences");
                ui.add(egui::DragValue::new(&mut m.leeway.channel).prefix("Tolerance "))
                    .on_hover_text("How much a colour channel may differ, 0 to 255");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut m.area)
                        .hint_text("left, top, width, height")
                        .desired_width(t.sizes.field_narrow),
                );
                field.widget_info(|| {
                    WidgetInfo::labeled(Role::TextInput, true, "Area to leave out")
                });
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let typed = !m.area.trim().is_empty();
                let button = egui::Button::new("Leave Out Area");
                let pressed = ui.add_enabled(typed, button).clicked();
                if typed && (pressed || entered) {
                    m.ignore_area();
                }
                let mut gone = None;
                for (i, area) in m.leeway.ignored.iter().enumerate() {
                    let text = model::area_text(*area);
                    let r = ui.button(format!("{text}  ×"));
                    let name = format!("Compare area {text} again");
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                    if r.clicked() {
                        gone = Some(i);
                    }
                }
                if let Some(i) = gone {
                    m.leeway.ignored.remove(i);
                }
            });
        }
        let found = match self.ide.snapshot_pictures(item, &m.leeway) {
            None => {
                ui.spinner();
                return;
            }
            Some(Err(why)) => {
                said(ui, Role::Status, c.error, why);
                return;
            }
            Some(Ok(found)) => found.clone(),
        };
        for text in model::picture_text(&found) {
            said(ui, Role::Status, c.text, &text);
        }
        // No higher than they need when they fill the width.
        let wide = ui.available_width();
        let each = match found.old.is_some() && !m.look.differences {
            true => wide / 2.0,
            false => wide,
        };
        let shape = |p: &ide_core::artifacts::Picture| p.height as f32 / p.width.max(1) as f32;
        let tall = (found.old.iter().chain([&found.new])).map(|p| shape(p) * each);
        let needed = tall.fold(0.0, f32::max);
        let least = components::row_height(ui) * LEAST_ROWS;
        let size = egui::vec2(wide, height.min(needed.max(least)));
        let area = egui::Rect::from_min_size(ui.cursor().min, size);
        let pair = Pair {
            old: found.old.as_ref().map(|p| (p, "Expected picture")),
            new: (&found.new, "New picture"),
            mask: found.difference.as_ref().map(|d| &d.mask),
        };
        match pair.show(ui, &mut self.artifact_tabs.images, &mut m.look, area) {
            Some(text) => {
                ui.advance_cursor_after_rect(area);
                said(ui, Role::Label, c.muted, &text);
            }
            None => said(
                ui,
                Role::Status,
                c.warning,
                "They are too large to draw here.",
            ),
        }
    }
}

fn rows(ui: &mut egui::Ui, m: &mut SnapshotsModel, height: f32) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = m.rows().iter().position(|r| m.is_chosen(r));
    let (mut click, mut key) = (None, None);
    egui::ScrollArea::vertical()
        .id_salt("snapshot-rows")
        .max_height(height)
        .auto_shrink([false, true])
        .show_rows(ui, row_h, m.rows().len(), |ui, range| {
            for i in range {
                let row = &m.rows()[i];
                let level = if row.item.is_some() { 2 } else { 1 };
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("snapshot", &row.key)),
                    row_h,
                    &row.said(),
                    level,
                    row.expanded,
                    Some(i) == chosen,
                    Some(i) == chosen || (chosen.is_none() && i == 0),
                );
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                let icon = t.sizes.icon;
                let sign = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                    egui::vec2(icon, icon),
                );
                if let Some(expanded) = row.expanded {
                    let of = if expanded { Icon::Down } else { Icon::Chevron };
                    icons::paint(ui.painter(), sign, of, c.muted);
                }
                let mut on_box = false;
                if let Some(ticked) = row.ticked {
                    ui.ctx().accesskit_node_builder(r.response.id, |b| {
                        b.set_toggled(ticked.into());
                    });
                    let shape = sign.shrink(t.shape.border);
                    let stroke = egui::Stroke::new(t.shape.border, c.muted);
                    let round = ui.visuals().widgets.inactive.corner_radius;
                    let painter = ui.painter();
                    painter.rect(shape, round, c.input, stroke, egui::StrokeKind::Inside);
                    if ticked {
                        icons::paint(painter, sign, Icon::Check, c.text);
                    }
                    let at = r.response.interact_pointer_pos();
                    on_box = at.is_some_and(|p| sign.expand(t.spacing.s).contains(p));
                }
                *rect.left_mut() += icon + t.spacing.s;
                let more = format!("  {}", row.more);
                line(ui, rect, &font, &[(&row.text, c.text), (&more, c.muted)]);
                if r.response.clicked() {
                    // The space bar has no place, and ticks as the box does.
                    let by_key = r.response.interact_pointer_pos().is_none();
                    let turn = row.expanded.is_some() || on_box || by_key;
                    click = Some((row.clone(), turn));
                }
                if let Some(k) = r.key {
                    key = Some((row.clone(), k));
                }
            }
        });
    if let Some((row, turn)) = click {
        m.choose(&row);
        if turn {
            m.toggle(&row);
        }
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match (k, row.expanded) {
            (TreeKey::Down, _) => m.step(1),
            (TreeKey::Up, _) => m.step(-1),
            (TreeKey::Left, Some(true)) | (TreeKey::Right, Some(false)) => m.toggle(&row),
            (TreeKey::Enter, _) => m.toggle(&row),
            (TreeKey::Left | TreeKey::Right, _) => {}
        }
        ui.ctx().request_repaint();
    }
}

/// The comparison, as a list that a screen reader can go through.
fn lines(ui: &mut egui::Ui, found: &model::Lines, height: f32) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    for note in &found.notes {
        said(ui, Role::Label, c.muted, note);
    }
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let row_h = ui.fonts_mut(|f| f.row_height(&font));
    egui::ScrollArea::both()
        .id_salt("snapshot-lines")
        .max_height(height)
        .auto_shrink([false, true])
        .show_rows(ui, row_h, found.lines.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for l in &found.lines[range] {
                let (colour, word) = match l.kind {
                    Kind::Same => (c.text, "same"),
                    Kind::Old => (c.error, "expected"),
                    Kind::New => (c.success, "new"),
                    Kind::Gap => (c.muted, "left out"),
                };
                let text = format!("{} {}", l.sign(), l.text);
                let text = egui::RichText::new(text).font(font.clone()).color(colour);
                let r = ui.add(egui::Label::new(text).extend());
                let name = format!("{word}: {}", l.text);
                r.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &name));
            }
        });
    ui.add_space(t.spacing.s);
}
