//! A tab that shows a file as bytes (P4E-058): draws
//! `ide_workbench::model::hex_view`. Rows are counted in 64 bits and placed
//! by this file, because a scroll area's positions are not exact enough for
//! a file of some gigabytes.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, Pos2, Rect, Role, Sense, Vec2, WidgetInfo};
use ide_core::hex_view::tools::compare::Comparison;
use ide_core::hex_view::{Bytes, BytesId, LOOK, OPEN, OPEN_ACTIVE};
use ide_workbench::model::hex_view::{self as model, Copy, HexPage, Kind, Move};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::shell::TabKey;

use super::{Dialog, Notice, SoriteApp};
use crate::{components, icons, style};

/// How often what is done with a whole file is drawn.
const PROGRESS: Duration = Duration::from_millis(200);

/// A field that gets the keyboard with the next frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Find,
    GoTo,
}

/// The window's own state of the tabs, by tab and group.
#[derive(Debug, Default)]
pub(crate) struct HexTabs {
    pages: HashMap<(BytesId, usize), HexPage>,
    pub(crate) focus: Option<Field>,
}

impl HexTabs {
    #[cfg(test)]
    pub(crate) fn page(&mut self, id: BytesId, pane: usize) -> &mut HexPage {
        self.pages.entry((id, pane)).or_default()
    }
}

enum Act {
    Find {
        back: bool,
    },
    GoTo,
    Compare,
    /// The difference after the cursor, or before it.
    Change {
        back: bool,
    },
    EndComparison,
    Cancel,
    Reload,
    Copy(Copy),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_hex_command(&mut self, id: &str) -> bool {
        match id {
            OPEN => {
                self.dialog = Some(Dialog::OpenBytes {
                    input: String::new(),
                    compare: None,
                });
            }
            OPEN_ACTIVE => {
                let path = match self.shell.active_tab() {
                    Some(TabKey::Document(doc)) => (self.ide.document(doc))
                        .filter(|d| !d.untitled)
                        .map(|d| (d.path.to_path_buf(), d.is_dirty())),
                    Some(TabKey::Artifact(id)) => {
                        self.ide.artifact(id).map(|a| (a.path.clone(), false))
                    }
                    _ => None,
                };
                match path {
                    Some((path, unsaved)) => {
                        self.open_bytes(&path);
                        if unsaved {
                            self.notify(Notice::Info(
                                "These are the bytes of the saved file, without your changes."
                                    .into(),
                            ));
                        }
                    }
                    None => self.notify(Notice::Info("No file is open in this tab.".into())),
                }
            }
            _ => return false,
        }
        true
    }

    /// Show a file as bytes in a tab.
    pub(super) fn open_bytes(&mut self, path: &Path) -> Option<BytesId> {
        match self.ide.open_bytes(path) {
            Ok(id) => {
                self.shell.open(TabKey::Bytes(id));
                Some(id)
            }
            Err(why) => {
                self.notify(Notice::Warning(why));
                None
            }
        }
    }

    /// Show a part of a file as bytes, selected.
    pub(super) fn open_bytes_at(&mut self, path: &Path, from: u64, len: u64) {
        if let Some(id) = self.open_bytes(path)
            && let Some(size) = self.ide.bytes(id).map(Bytes::size)
        {
            let pane = self.shell.groups.active;
            let page = self.hex.pages.entry((id, pane)).or_default();
            page.select(from, len, size);
        }
    }

    pub(super) fn open_bytes_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut input: String,
        compare: Option<BytesId>,
    ) -> Option<Dialog> {
        let (mut open, mut keep) = (None, true);
        let (title, ask, go) = match compare {
            Some(_) => ("Compare With Another File", "The other file:", "Compare"),
            None => ("Open a File as Hex", "The file:", "Open"),
        };
        modal.show(ctx, |ui| {
            ui.heading(title);
            let label = ui.label(ask);
            let field = egui::TextEdit::singleline(&mut input);
            let response = ui
                .add(field.desired_width(style::sizes(ui.ctx()).field_wide))
                .labelled_by(label.id);
            response.request_focus();
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                if ui.button(go).clicked() || enter {
                    open = Some(super::expand_home(input.trim()));
                }
                if ui.button("Browse…").clicked()
                    && let Some(file) = rfd::FileDialog::new().pick_file()
                {
                    open = Some(file);
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        match (open, compare) {
            (Some(path), Some(id)) => {
                if let Err(why) = self.ide.compare_bytes(id, &path) {
                    self.notify(Notice::Warning(why));
                }
                None
            }
            (Some(path), None) => {
                self.open_bytes(&path);
                None
            }
            (None, _) => keep.then_some(Dialog::OpenBytes { input, compare }),
        }
    }

    pub(super) fn close_bytes_tab(&mut self, group: usize, id: BytesId) {
        self.hex.pages.remove(&(id, group));
        if !self.shell.close_tab(group, TabKey::Bytes(id), None) {
            self.hex.pages.retain(|(of, _), _| *of != id);
            self.ide.close_bytes(id);
        }
    }

    /// Close the tabs whose file is gone: its folder was closed, or the
    /// extension was switched off.
    pub(super) fn rest_bytes(&mut self) {
        let gone: Vec<(usize, BytesId)> = (self.shell.groups.groups.iter().enumerate())
            .flat_map(|(n, g)| g.tabs.iter().map(move |t| (n, *t)))
            .filter_map(|(n, tab)| match tab {
                TabKey::Bytes(id) if self.ide.bytes(id).is_none() => Some((n, id)),
                _ => None,
            })
            .collect();
        // The last group first: closing one may remove it.
        for (group, id) in gone.into_iter().rev() {
            self.close_bytes_tab(group, id);
        }
    }

    /// The tab of file `id` in editor group `pane`.
    pub(super) fn bytes_pane(&mut self, ui: &mut egui::Ui, id: BytesId, pane: usize) {
        let now = Instant::now();
        self.ide.look_at_bytes(id, now);
        let other = self.ide.bytes(id).and_then(|b| b.compared()).cloned();
        if let Some(other) = &other {
            self.ide.look_at_bytes(other.with, now);
        }
        let mut page = self.hex.pages.remove(&(id, pane)).unwrap_or_default();
        let active = self.shell.groups.active == pane;
        let focus = if active { self.hex.focus.take() } else { None };
        if let Some(file) = self.ide.bytes(id) {
            let compared = other
                .as_ref()
                .filter(|_| file.doing().is_none_or(|(d, _)| d != DOING_COMPARE))
                .and_then(|c| Some((&*c.comparison, self.ide.bytes(c.with)?)));
            let mut want = Vec::new();
            let act = contents(ui, (id, pane), file, compared, &mut page, focus, &mut want);
            // A copy waits for all of its bytes; they fit into what is kept.
            if let Some((_, from, to)) = page.copying {
                self.ide.want_bytes(id, from, to);
            } else if let Some((from, to)) = want.first() {
                self.ide.want_bytes(id, *from, *to);
            }
            if let (Some(c), Some((from, to))) = (&other, want.get(1)) {
                self.ide.want_bytes(c.with, *from, *to);
            }
            if let Some(act) = act {
                self.bytes_act(id, &mut page, act, other.as_ref().map(|c| &*c.comparison));
            }
            if let Some(file) = self.ide.bytes(id) {
                if let Some(text) = page.copied(file) {
                    ui.ctx().copy_text(text);
                }
                if file.doing().is_some() {
                    ui.ctx().request_repaint_after(PROGRESS);
                }
            }
            self.hex.pages.insert((id, pane), page);
        }
        // A change on the disk is noticed while the tab is shown.
        ui.ctx().request_repaint_after(LOOK);
    }

    fn bytes_act(
        &mut self,
        id: BytesId,
        page: &mut HexPage,
        act: Act,
        comparison: Option<&Comparison>,
    ) {
        let size = self.ide.bytes(id).map_or(0, Bytes::size);
        page.problem = None;
        let result = match act {
            Act::Find { back } => page.pattern().and_then(|pattern| {
                let from = page.search_from(back, size);
                page.shown_found = None;
                self.ide.find_bytes(id, pattern, from, back)
            }),
            Act::GoTo => model::offset(&page.go_to, page.cursor, size).map(|at| {
                page.select(at, 1, size);
            }),
            Act::Compare => {
                self.dialog = Some(Dialog::OpenBytes {
                    input: String::new(),
                    compare: Some(id),
                });
                Ok(())
            }
            Act::Change { back } => {
                let (at, _) = page.selected();
                let c = comparison.and_then(|c| {
                    let n = model::next_change(c, at, back)?;
                    c.changes.get(n)
                });
                if let Some(c) = c {
                    page.select(c.old.start, c.old.end - c.old.start, size);
                }
                Ok(())
            }
            Act::EndComparison => {
                self.ide.forget_compared_bytes(id);
                Ok(())
            }
            Act::Cancel => {
                self.ide.cancel_bytes(id);
                Ok(())
            }
            Act::Reload => {
                page.shown_found = None;
                self.ide.reload_bytes(id)
            }
            Act::Copy(what) => {
                page.copy(what);
                return;
            }
        };
        page.problem = result.err();
    }
}

const DOING_COMPARE: ide_core::hex_view::Doing = ide_core::hex_view::Doing::Comparing;

type Compared<'a> = Option<(&'a Comparison, &'a Bytes)>;

fn contents(
    ui: &mut egui::Ui,
    of: (BytesId, usize),
    file: &Bytes,
    compared: Compared,
    page: &mut HexPage,
    focus: Option<Field>,
    want: &mut Vec<(u64, u64)>,
) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let size = file.size();
    if let Some(at) = file.found().and_then(|f| f.at)
        && page.shown_found != Some(at)
    {
        page.shown_found = Some(at);
        page.select(at, file.found().map_or(1, |f| f.len), size);
    }
    let mut act = None;
    egui::Frame::NONE
        .inner_margin(style::margin_small(ui.ctx()))
        .show(ui, |ui| {
            act = fields(ui, of, file, page, focus);
            if file.changed() {
                let text = "The file changed on the disk since.";
                if components::banner(ui, text, &["Read Again"]).is_some() {
                    act = Some(Act::Reload);
                }
            }
            if let Some(why) = file.failure() {
                status(ui, c.error, why);
            }
            if let Some(why) = &page.problem {
                status(ui, c.warning, why);
            } else if let Some(text) = model::doing(file) {
                ui.horizontal(|ui| {
                    status(ui, c.muted, &text);
                    if ui.button("Cancel").clicked() {
                        act = Some(Act::Cancel);
                    }
                });
            } else if let Some(text) = model::found(file) {
                status(ui, c.muted, &text);
            }
            if let Some((comparison, other)) = compared {
                let more = differences(ui, comparison, other, page);
                act = more.or(act.take());
            }
        });
    ui.separator();
    let t = style::tokens(ui.ctx());
    let mut area = ui.available_rect_before_wrap();
    // The numbers below, when there is room for both.
    let line = components::row_height(ui);
    let numbers = line * 4.0 + t.spacing.m * 2.0;
    let below = area.with_min_y((area.max.y - numbers).max(area.min.y));
    area.max.y = below.min.y;
    let mut upper = area;
    if compared.is_some() {
        upper.max.y = area.center().y;
    }
    let changes = compared.map(|(c, _)| (c, false));
    if let Some(what) = grid(ui, of, upper, file, page, changes, want) {
        act = Some(Act::Copy(what));
    }
    if let Some((comparison, other)) = compared {
        let mut shown = page.clone();
        // The other file is shown at the same place.
        let (from, _) = page.in_view();
        shown.top = comparison.place(from) / page.columns;
        let lower = area.with_min_y(upper.max.y);
        let title = Rect::from_min_size(lower.min, Vec2::new(lower.width(), line));
        ui.painter().rect_filled(title, 0.0, c.panel);
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(title.shrink2(Vec2::new(t.spacing.s, 0.0)))
                .id_salt(("bytes-other", of)),
        );
        row.label(egui::RichText::new(other.name()).color(c.muted))
            .on_hover_text(other.path.display().to_string());
        other_grid(
            ui,
            lower.with_min_y(title.max.y),
            other,
            &mut shown,
            comparison,
            want,
        );
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(below.shrink2(Vec2::new(t.spacing.s, t.spacing.s)))
            .id_salt(("bytes-numbers", of)),
    );
    readings(&mut row, page, file);
    ui.advance_cursor_after_rect(area.union(below));
    act
}

/// Find, go to, compare.
fn fields(
    ui: &mut egui::Ui,
    of: (BytesId, usize),
    file: &Bytes,
    page: &mut HexPage,
    focus: Option<Field>,
) -> Option<Act> {
    let mut act = None;
    let sizes = style::sizes(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt(("bytes-kind", of))
            .selected_text(page.kind.label())
            .show_ui(ui, |ui| {
                for kind in Kind::ALL {
                    ui.selectable_value(&mut page.kind, kind, kind.label());
                }
            })
            .response
            .widget_info(|| {
                WidgetInfo::labeled(
                    Role::ComboBox,
                    true,
                    format!("Find as, {}", page.kind.label()),
                )
            });
        let hint = match page.kind {
            Kind::Hex => "Find bytes: 7F 45 ?? 46",
            Kind::Text | Kind::Utf16 => "Find text",
        };
        let field = ui.add(
            egui::TextEdit::singleline(&mut page.find)
                .hint_text(hint)
                .desired_width(sizes.field),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Find in the bytes"));
        if focus == Some(Field::Find) {
            field.request_focus();
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let back = ui.input(|i| i.modifiers.shift);
            act = Some(Act::Find { back });
            field.request_focus();
        }
        if icons::button(ui, Icon::Up, "Find Previous").clicked() {
            act = Some(Act::Find { back: true });
        }
        if icons::button(ui, Icon::Down, "Find Next").clicked() {
            act = Some(Act::Find { back: false });
        }
        let field = ui.add(
            egui::TextEdit::singleline(&mut page.go_to)
                .hint_text("Go to offset")
                .desired_width(sizes.field_narrow),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Go to offset"));
        if focus == Some(Field::GoTo) {
            field.request_focus();
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            act = Some(Act::GoTo);
        }
        if file.compared().is_none() && ui.button("Compare With…").clicked() {
            act = Some(Act::Compare);
        }
    });
    act
}

fn differences(
    ui: &mut egui::Ui,
    comparison: &Comparison,
    other: &Bytes,
    page: &HexPage,
) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        status(ui, c.text, &model::compared(comparison, other));
        if !comparison.changes.is_empty() {
            if icons::button(ui, Icon::Up, "Previous Difference").clicked() {
                act = Some(Act::Change { back: true });
            }
            if icons::button(ui, Icon::Down, "Next Difference").clicked() {
                act = Some(Act::Change { back: false });
            }
            let (from, _) = page.selected();
            let here = (comparison.changes.iter())
                .position(|c| c.old.start == from || c.old.contains(&from));
            if let Some(text) = here.and_then(|n| model::change(comparison, n)) {
                status(ui, c.muted, &text);
            }
        }
        if ui.button("End Comparison").clicked() {
            act = Some(Act::EndComparison);
        }
        if other.changed() {
            status(ui, c.warning, "The other file changed since.");
        }
    });
    act
}

fn readings(ui: &mut egui::Ui, page: &mut HexPage, file: &Bytes) {
    let c = style::colors(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        status(ui, c.text, &model::place(page, file));
        let order = if page.big {
            "Big-endian"
        } else {
            "Little-endian"
        };
        if ui
            .button(order)
            .on_hover_text("The order in which the bytes of a number are read")
            .clicked()
        {
            page.big = !page.big;
        }
    });
    ui.horizontal_wrapped(|ui| {
        for reading in model::readings(page, file) {
            let text = format!("{}: {}", reading.name, reading.value);
            // A number is not divided between two lines.
            let text = egui::RichText::new(text).monospace().color(c.muted);
            ui.add(egui::Label::new(text).extend());
            ui.add_space(style::spacing(ui.ctx()).m);
        }
    });
}

/// Where things are in a row.
struct Look {
    font: egui::FontId,
    wide: f32,
    row: f32,
    digits: usize,
    left: f32,
    columns: u64,
}

impl Look {
    fn of(ui: &egui::Ui, area: Rect, size: u64) -> Self {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let wide = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let t = style::tokens(ui.ctx());
        let mut look = Self {
            wide,
            row: ui.fonts_mut(|f| f.row_height(&font)) + t.spacing.xs,
            font,
            digits: model::digits(size),
            left: area.min.x + t.spacing.m,
            columns: 16,
        };
        let room = area.width() - t.sizes.scrollbar - 2.0 * t.spacing.m;
        if look.end() - look.left > room {
            look.columns = 8;
        }
        look
    }

    /// The left side of byte `n` of a row. There is a gap after eight.
    fn hex(&self, n: u64) -> f32 {
        let gap = if n >= 8 { 1.0 } else { 0.0 };
        self.left + self.wide * (self.digits as f32 + 2.0 + 3.0 * n as f32 + gap)
    }

    fn text(&self, n: u64) -> f32 {
        self.hex(self.columns - 1) + self.wide * (4.0 + n as f32)
    }

    fn end(&self) -> f32 {
        self.text(self.columns)
    }

    /// The byte of a row under a point.
    fn hit(&self, x: f32) -> u64 {
        let text = self.text(0) - self.wide;
        let n = match x >= text {
            true => ((x - text - self.wide) / self.wide).max(0.0) as u64,
            false => {
                let of = |n: &u64| self.hex(*n) - self.wide / 2.0 <= x;
                (0..self.columns).rev().find(of).unwrap_or(0)
            }
        };
        n.min(self.columns - 1)
    }
}

/// The bytes of the file, with the keyboard and the pointer.
fn grid(
    ui: &mut egui::Ui,
    of: (BytesId, usize),
    area: Rect,
    file: &Bytes,
    page: &mut HexPage,
    changes: Option<(&Comparison, bool)>,
    want: &mut Vec<(u64, u64)>,
) -> Option<Copy> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let size = file.size();
    let look = Look::of(ui, area, size);
    page.fit(look.columns, (area.height() / look.row) as u64, size);

    let inside = area.with_max_x(area.max.x - t.sizes.scrollbar);
    let bar = area.with_min_x(inside.max.x);
    let response = ui.interact(
        inside,
        ui.scope_id().with(("bytes", of)),
        Sense::click_and_drag(),
    );
    let track = ui.interact(
        bar,
        ui.scope_id().with(("bytes-bar", of)),
        Sense::click_and_drag(),
    );
    track.widget_info(|| WidgetInfo::labeled(Role::ScrollBar, true, "Scroll the bytes"));

    let rows = page.all_rows(size);
    let over = rows.saturating_sub(page.rows);
    let thumb = (bar.height() * (page.rows as f64 / rows.max(1) as f64).min(1.0) as f32)
        .max(t.sizes.thumb_min)
        .min(bar.height());
    if let Some(p) = track.interact_pointer_pos() {
        let way = f64::from(bar.height() - thumb).max(1.0);
        let to = f64::from(p.y - bar.min.y - thumb / 2.0) / way;
        page.scroll_to((to.clamp(0.0, 1.0) * over as f64) as u64, size);
    }
    if response.hovered() || track.hovered() {
        let by = ui.input(|i| i.smooth_scroll_delta().y);
        if by != 0.0 {
            // What is less than a row is kept for the next frame.
            let id = ui.scope_id().with(("bytes-wheel", of));
            let left: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
            let moved = (left - by) / look.row;
            ui.data_mut(|d| d.insert_temp(id, (moved - moved.trunc()) * look.row));
            let top = page.top.saturating_add_signed(moved.trunc() as i64);
            page.scroll_to(top, size);
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
    }
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    if let Some(p) = response.interact_pointer_pos()
        && size > 0
        && (response.clicked() || response.dragged())
    {
        // Dragging past an edge scrolls.
        let row = ((p.y - area.min.y) / look.row)
            .floor()
            .clamp(-3.0, page.rows as f32 + 2.0);
        let row = page.top.saturating_add_signed(row as i64);
        let at = row
            .saturating_mul(look.columns)
            .saturating_add(look.hit(p.x));
        let shift = ui.input(|i| i.modifiers.shift);
        let extend = shift || (response.dragged() && !response.drag_started());
        page.put(at, extend, size);
    }
    let mut copy = None;
    if response.has_focus() {
        copy = keys(ui, &response, page, size);
    }
    components::context_menu(ui, &response, |ui| {
        for (name, what) in [
            ("Copy as Hex", Copy::Hex),
            ("Copy as Text", Copy::Text),
            ("Copy as Array", Copy::Array),
            ("Copy Offset", Copy::Offset),
        ] {
            if ui.button(name).clicked() {
                copy = Some(what);
                ui.close();
            }
        }
        if ui.button("Select All").clicked() {
            page.select_all(size);
            ui.close();
        }
    });

    want.push(page.in_view());
    paint(ui, inside, file, page, &look, changes, true);
    if over > 0 {
        let way = f64::from(bar.height() - thumb);
        let top = bar.min.y + (way * (page.top as f64 / over as f64)) as f32;
        let thumb = Rect::from_min_size(
            Pos2::new(bar.min.x + t.spacing.xs, top),
            Vec2::new(t.sizes.scrollbar - 2.0 * t.spacing.xs, thumb),
        );
        let radius = style::radius(t.shape.radius);
        let colour = if track.hovered() { c.muted } else { c.disabled };
        ui.painter().rect_filled(thumb, radius, colour);
    }
    let said = format!("Bytes of {}, {}", file.name(), model::place(page, file));
    response.widget_info(|| WidgetInfo::labeled(Role::Grid, true, &said));
    components::focus_ring(ui, area, &response);
    copy
}

fn keys(ui: &egui::Ui, response: &egui::Response, page: &mut HexPage, size: u64) -> Option<Copy> {
    ui.ctx().memory_mut(|m| {
        m.set_focus_lock_filter(
            response.id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    let (to, extend, all, copy) = ui.input(|i| {
        let command = i.modifiers.command;
        let to = [
            (Key::ArrowLeft, Move::Left),
            (Key::ArrowRight, Move::Right),
            (Key::ArrowUp, Move::Up),
            (Key::ArrowDown, Move::Down),
            (Key::PageUp, Move::PageUp),
            (Key::PageDown, Move::PageDown),
            (Key::Home, if command { Move::First } else { Move::Home }),
            (Key::End, if command { Move::Last } else { Move::End }),
        ]
        .into_iter()
        .find_map(|(key, to)| i.key_pressed(key).then_some(to));
        let all = command && i.key_pressed(Key::A);
        let copy = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
        (to, i.modifiers.shift, all, copy)
    });
    if let Some(to) = to {
        page.go(to, extend, size);
    }
    if all {
        page.select_all(size);
    }
    copy.then_some(Copy::Hex)
}

/// The other file of a comparison: it follows the first.
fn other_grid(
    ui: &mut egui::Ui,
    area: Rect,
    file: &Bytes,
    page: &mut HexPage,
    comparison: &Comparison,
    want: &mut Vec<(u64, u64)>,
) {
    let t = style::tokens(ui.ctx());
    let mut look = Look::of(ui, area, file.size());
    look.columns = page.columns;
    page.rows = ((area.height() / look.row) as u64).max(1);
    want.push(page.in_view());
    let inside = area.with_max_x(area.max.x - t.sizes.scrollbar);
    paint(
        ui,
        inside,
        file,
        page,
        &look,
        Some((comparison, true)),
        false,
    );
}

fn paint(
    ui: &mut egui::Ui,
    area: Rect,
    file: &Bytes,
    page: &HexPage,
    look: &Look,
    changes: Option<(&Comparison, bool)>,
    own: bool,
) {
    let c = style::colors(ui.ctx());
    let painter = ui.painter().with_clip_rect(area);
    let size = file.size();
    let chosen = page.selected();
    let found = file.found().and_then(|f| Some((f.at?, f.len)));
    let columns = page.columns;
    for n in 0..page.rows {
        let from = (page.top + n) * columns;
        if from >= size {
            break;
        }
        let top = area.min.y + n as f32 * look.row;
        let rect = Rect::from_min_size(
            Pos2::new(area.min.x, top),
            Vec2::new(area.width(), look.row),
        );
        let bytes = file.some(from, columns as usize);
        for i in 0..bytes.len() as u64 {
            let at = from + i;
            let is_chosen = own && (chosen.0..chosen.1).contains(&at);
            let is_found =
                own && found.is_some_and(|(f, len)| (f..f.saturating_add(len)).contains(&at));
            let is_changed = changes.is_some_and(|(c, new)| c.at(at, new).is_some());
            let colour = match (is_chosen, is_changed, is_found) {
                (true, _, _) => c.selection,
                (_, true, _) => c.warning.gamma_multiply(0.3),
                (_, _, true) => c.accent.gamma_multiply(0.3),
                _ => continue,
            };
            let half = look.wide / 2.0;
            let hex = Rect::from_min_size(
                Pos2::new(look.hex(i) - half, top),
                Vec2::new(look.wide * 3.0, look.row),
            );
            let text =
                Rect::from_min_size(Pos2::new(look.text(i), top), Vec2::new(look.wide, look.row));
            painter.rect_filled(hex, 0.0, colour);
            painter.rect_filled(text, 0.0, colour);
            if own && at == page.cursor {
                let stroke = egui::Stroke::new(style::tokens(ui.ctx()).shape.border, c.accent);
                let inside = egui::StrokeKind::Inside;
                painter.rect_stroke(hex, 0.0, stroke, inside);
                painter.rect_stroke(text, 0.0, stroke, inside);
            }
        }
        let write = |x: f32, text: String, colour| {
            let at = Pos2::new(x, rect.center().y);
            painter.text(
                at,
                egui::Align2::LEFT_CENTER,
                text,
                look.font.clone(),
                colour,
            );
        };
        write(look.left, format!("{from:0w$X}", w = look.digits), c.muted);
        if bytes.is_empty() {
            write(look.hex(0), "…".into(), c.disabled);
        }
        // Two halves, so that the gap between them is where the cells are.
        for (half, part) in bytes.chunks(8).enumerate() {
            let text: Vec<String> = part.iter().map(|b| format!("{b:02X}")).collect();
            write(look.hex(half as u64 * 8), text.join(" "), c.text);
        }
        write(
            look.text(0),
            bytes.iter().map(|b| model::shown(*b)).collect(),
            c.text,
        );
        // One line for a screen reader, which is no stop for the keyboard.
        let id = ui.scope_id().with(("bytes-row", own, n, page.columns));
        let row = ui.interact(rect, id, Sense::hover());
        row.widget_info(|| {
            WidgetInfo::labeled(Role::Label, true, model::said(file, from, columns))
        });
    }
}
