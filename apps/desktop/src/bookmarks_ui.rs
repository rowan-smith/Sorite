//! The Bookmarks tool window and its commands (P4E-036): draws the rows of
//! `ide_workbench::model::bookmarks` on the shared tree rows, and the words
//! of the chosen bookmark beside them.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::bookmarks::{self as core, BookmarkId, Standing};
use ide_core::documents::DocumentId;
use ide_workbench::model::bookmarks::{GroupBy, Row, Selected};
use ide_workbench::model::icons::Icon;

use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::icons;
use crate::labels::Labels;
use crate::style;

enum Act {
    Open(BookmarkId),
    Name(BookmarkId),
    Remove(Vec<BookmarkId>),
    /// The commands the toolbar repeats.
    Run(&'static str),
}

fn row_id(row: &Row) -> egui::Id {
    match row {
        Row::Group { label, .. } => egui::Id::unique(("sorite-bookmark-group", label)),
        Row::Item(item) => egui::Id::unique(("sorite-bookmark", item.id)),
    }
}

/// A field for one of a bookmark's words, `rest` points short of the width.
fn word(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut String,
    none: &str,
    rest: f32,
) -> egui::Response {
    let width = (ui.available_width() - rest).max(ui.spacing().interact_size.x);
    let field = egui::TextEdit::singleline(value)
        .id_salt(("bookmark", name))
        .hint_text(format!("{name}: {none}"))
        .desired_width(width);
    let r = ui.add(field);
    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, name));
    r
}

impl SoriteApp {
    /// Where the caret of the active file is.
    fn caret_place(&self) -> Option<(DocumentId, usize)> {
        let doc = self.active().and_then(|d| self.ide.document(d))?;
        Some((doc.id, doc.text.char_to_line(doc.selection.head)))
    }

    /// Carry out a command of Bookmarks Plus. Returns whether `id` was one.
    pub(super) fn run_bookmarks_command(&mut self, id: &str) -> bool {
        if !id.starts_with(core::EXTENSION) {
            return false;
        }
        if let Some(number) = id.strip_prefix(core::GO_TO) {
            let number = number.parse::<u8>().ok();
            let all = self.ide.bookmarks().iter();
            let found = all
                .filter(|_| number.is_some())
                .find(|b| b.words.number == number)
                .map(|b| b.id);
            match (found, number) {
                (Some(id), _) => self.open_bookmark(id),
                (None, Some(n)) => {
                    self.notify(Notice::Info(format!("No bookmark has the number {n}.")));
                }
                _ => return false,
            }
            return true;
        }
        match id {
            core::SHOW => self.show_view(core::VIEW),
            core::TOGGLE | core::EDIT => {
                let Some((doc, line)) = self.caret_place() else {
                    self.notify(Notice::Info("Open a file first.".into()));
                    return true;
                };
                let there = self.ide.bookmark_at(doc, line).map(|b| b.id);
                let naming = id == core::EDIT;
                let made = match there.filter(|_| naming) {
                    Some(there) => Ok(Some(there)),
                    None => self.ide.toggle_bookmark(doc, line),
                };
                match made {
                    Ok(Some(id)) if naming => self.name_bookmark(id),
                    Ok(_) => {}
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            core::NEXT | core::PREVIOUS => {
                let from = self.caret_place();
                match self.ide.next_bookmark(from, id == core::NEXT) {
                    Some(id) => self.open_bookmark(id),
                    None => self.notify(Notice::Info("There is no bookmark to go to.".into())),
                }
            }
            core::EXPORT => {
                self.bookmarks.keep(&mut self.ide);
                let group = self.bookmarks.group_to_export().map(str::to_owned);
                match self.ide.export_bookmarks(group.as_deref()) {
                    Ok((doc, left)) => {
                        self.show_document(doc);
                        if left > 0 {
                            self.notify(Notice::Warning(format!(
                                "{left} left out: the file is in no open folder."
                            )));
                        }
                    }
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            core::IMPORT => {
                let Some(doc) = self.active() else {
                    let first = "Open an exported list of bookmarks first.";
                    self.notify(Notice::Info(first.into()));
                    return true;
                };
                match self.ide.import_bookmarks(doc) {
                    Ok(n) => {
                        self.show_view(core::VIEW);
                        let s = if n == 1 { "" } else { "s" };
                        self.notify(Notice::Info(format!("{n} bookmark{s} added.")));
                    }
                    Err(why) => self.notify(Notice::Warning(why)),
                }
            }
            _ => return false,
        }
        true
    }

    fn name_bookmark(&mut self, id: BookmarkId) {
        self.show_view(core::VIEW);
        self.bookmarks.name(&self.ide, id);
    }

    /// Go to a bookmark. Of one whose line is not known only the file is
    /// opened: a guessed line would be taken for the right one.
    fn open_bookmark(&mut self, id: BookmarkId) {
        let Some(path) = self.ide.bookmark(id).map(|b| b.path.clone()) else {
            return;
        };
        let doc = match self.ide.open_file(&path) {
            Ok(doc) => doc,
            Err(err) => return self.notify(Notice::Error(err.to_string())),
        };
        self.show_document(doc);
        self.bookmarks.selected = Some(Selected::Item(id));
        // The file may have changed while it was closed.
        self.ide.find_bookmarks();
        let Some(b) = self.ide.bookmark(id) else {
            return;
        };
        if b.standing == Standing::Lost {
            let text = b.text.trim();
            let was = if text.is_empty() {
                "The line of this bookmark was not found.".to_owned()
            } else {
                format!("The line of this bookmark was not found. It said: {text}")
            };
            return self.notify(Notice::Info(was));
        }
        let line = b.line + 1;
        self.ide.go_to_line(doc, line, None);
        self.views.entry(doc).or_default().scroll_to_caret = true;
    }

    /// Keep what was written once the window is not shown.
    pub(super) fn rest_bookmarks(&mut self) {
        if self.bookmarks.draft.is_some() && !self.shell_view_shown(core::VIEW) {
            self.bookmarks.keep(&mut self.ide);
            self.bookmarks.draft = None;
        }
    }

    pub(super) fn bookmarks_view(&mut self, ui: &mut egui::Ui) {
        self.bookmarks.follow_selected(&mut self.ide);
        if self.bookmarks.draft.is_some() {
            // Beside the rows where there is room for both, else below them.
            let least = style::sizes(ui.ctx()).field;
            let frame = egui::Frame::NONE.inner_margin(style::margin_small(ui.ctx()));
            let id = egui::IdSalt::new("bookmark-words");
            let wide = ui.available_width();
            let panel = if wide >= least * 2.0 {
                egui::Panel::right(id).exact_size((wide * 0.4).max(least))
            } else {
                egui::Panel::bottom(id)
            };
            panel.resizable(false).frame(frame).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("bookmark-words")
                    .show(ui, |ui| self.bookmark_words(ui));
            });
        }
        let act = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.bookmarks_list(ui))
            .inner;
        match act {
            None => {}
            Some(Act::Open(id)) => self.open_bookmark(id),
            Some(Act::Name(id)) => self.name_bookmark(id),
            Some(Act::Remove(ids)) => self.ide.remove_bookmarks(&ids),
            Some(Act::Run(id)) => {
                self.run_bookmarks_command(id);
            }
        }
    }

    fn bookmarks_list(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let act = self.bookmarks_bar(ui);
        self.bookmarks.view(&self.ide);
        let c = style::colors(ui.ctx());
        let status = self.bookmarks.status(self.ide.bookmarks().len());
        let r = ui.label(egui::RichText::new(&status).color(c.muted));
        r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &status));
        if let Some(why) = self.ide.bookmarks_problem() {
            let r = ui.colored_label(c.warning, why);
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, why));
        }
        self.bookmarks_rows(ui).or(act)
    }

    fn bookmarks_bar(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let mut act = None;
        let model = &mut self.bookmarks;
        let narrow = style::sizes(ui.ctx()).field_narrow;
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut model.filter)
                    .hint_text("Filter by name, note, text or file")
                    .desired_width(narrow),
            );
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter bookmarks"));
            egui::ComboBox::from_id_salt("bookmarks-by")
                .selected_text(model.by.label())
                .show_ui(ui, |ui| {
                    for by in GroupBy::ALL {
                        ui.selectable_value(&mut model.by, by, by.label());
                    }
                })
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Group bookmarks"));
            for (icon, name, id) in [
                (Icon::Up, "Previous Bookmark", core::PREVIOUS),
                (Icon::Down, "Next Bookmark", core::NEXT),
            ] {
                if icons::button(ui, icon, name).clicked() {
                    act = Some(Act::Run(id));
                }
            }
            let export = match model.group_to_export() {
                Some(_) => "Export Group",
                None => "Export All",
            };
            if ui.button(export).clicked() {
                act = Some(Act::Run(core::EXPORT));
            }
        });
        act
    }

    /// The fields for the words of the chosen bookmark. They are kept when
    /// a field is left.
    fn bookmark_words(&mut self, ui: &mut egui::Ui) {
        let focus = std::mem::take(&mut self.bookmarks.focus_name);
        let Some((id, words)) = &mut self.bookmarks.draft else {
            return;
        };
        let c = style::colors(ui.ctx());
        let mut left = false;
        let name = word(ui, "Name", &mut words.name, "The line itself", 0.0);
        if focus {
            name.request_focus();
        }
        left |= name.lost_focus();
        ui.horizontal(|ui| {
            let number_w = style::sizes(ui.ctx()).field_narrow * 0.5;
            left |= word(ui, "Group", &mut words.group, "None", number_w).lost_focus();
            let label = |n: Option<u8>| match n {
                Some(n) => n.to_string(),
                None => "No number".to_owned(),
            };
            let before = words.number;
            egui::ComboBox::from_id_salt("bookmark-number")
                .width(ui.available_width())
                .selected_text(label(words.number))
                .show_ui(ui, |ui| {
                    for n in std::iter::once(None).chain((0..=9).map(Some)) {
                        ui.selectable_value(&mut words.number, n, label(n));
                    }
                })
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Number"));
            left |= before != words.number;
        });
        let note = egui::TextEdit::multiline(&mut words.note)
            .id_salt("bookmark-note")
            .hint_text("Note")
            .desired_rows(3)
            .desired_width(f32::INFINITY);
        let note = ui.add(note);
        note.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "Note"));
        left |= note.lost_focus();
        if let Some(b) = self.ide.bookmark(*id)
            && b.standing == Standing::Lost
        {
            let why = "The line was not found in the file: it was removed or changed, \
                       or several lines say the same.";
            let r = ui.add(egui::Label::new(egui::RichText::new(why).color(c.warning)).wrap());
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, why));
        }
        if left {
            self.bookmarks.keep(&mut self.ide);
        }
    }

    fn bookmarks_rows(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            bookmarks: model,
            labels,
            ..
        } = self;
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        let selected = model.selected_index();
        let row_h = components::row_height(ui);
        let icon = t.sizes.icon;
        let mut act = None;
        let mut key = None;
        let mut click = None;
        let mut fold = None;
        egui::ScrollArea::vertical()
            .id_salt("bookmarks-rows")
            .auto_shrink(false)
            .show_rows(ui, row_h, model.rows().len(), |ui, range| {
                for i in range {
                    let row = &model.rows()[i];
                    let tab_stop = Some(i) == selected || (selected.is_none() && i == 0);
                    let (name, level, expanded) = match row {
                        Row::Group {
                            label,
                            count,
                            expanded,
                        } => {
                            let s = if *count == 1 { "" } else { "s" };
                            (format!("{label} {count} bookmark{s}"), 1, Some(*expanded))
                        }
                        Row::Item(item) => (item.says(), 2, None),
                    };
                    let r = components::tree_row(
                        ui,
                        row_id(row),
                        row_h,
                        &name,
                        level,
                        expanded,
                        Some(i) == selected,
                        tab_stop,
                    );
                    let mid = r.rect.center().y;
                    let right = r.rect.right() - t.spacing.s;
                    let paint = |labels: &mut Labels, x: f32, text: &str, colour| {
                        if text.is_empty() || right - x < row_h {
                            return x;
                        }
                        let l = labels.lay(ui.ctx(), text, colour, right - x);
                        let s = Labels::size(ui.ctx(), &l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        x + s.x + t.spacing.m
                    };
                    let sign = |x: f32| {
                        egui::Rect::from_min_size(
                            egui::pos2(x, mid - icon / 2.0),
                            egui::vec2(icon, icon),
                        )
                    };
                    let at = sign(r.rect.left() + t.spacing.s);
                    match row {
                        Row::Group {
                            label,
                            count,
                            expanded,
                        } => {
                            let way = if *expanded { Icon::Down } else { Icon::Chevron };
                            icons::paint(ui.painter(), at, way, c.muted);
                            let id = r.response.id.with("fold");
                            if ui.interact(at, id, egui::Sense::CLICK).clicked() {
                                fold = Some(label.clone());
                            }
                            let x = paint(labels, at.right() + t.spacing.s, label, c.text);
                            paint(labels, x, &count.to_string(), c.muted);
                            components::context_menu(ui, &r.response, |ui| {
                                if ui.button("Remove These Bookmarks").clicked() {
                                    let of = model.rows()[i + 1..].iter();
                                    let ids = of.map_while(|r| match r {
                                        Row::Item(item) => Some(item.id),
                                        Row::Group { .. } => None,
                                    });
                                    act = Some(Act::Remove(ids.collect()));
                                    ui.close();
                                }
                            });
                        }
                        Row::Item(item) => {
                            let lost = item.standing == Standing::Lost;
                            let at = sign(at.right() + t.sizes.indent);
                            let x = at.right() + t.spacing.s;
                            match item.words.number {
                                Some(n) => {
                                    paint(labels, at.left(), &n.to_string(), c.accent);
                                }
                                None => {
                                    let colour = if lost { c.muted } else { c.accent };
                                    icons::paint(ui.painter(), at, Icon::Bookmark, colour);
                                }
                            }
                            let title = if lost { c.muted } else { c.text };
                            let mut x = paint(labels, x, item.title(), title);
                            if lost {
                                x = paint(labels, x, "(line not found)", c.warning);
                            }
                            x = paint(labels, x, &item.place, c.muted);
                            let note = item.words.note.lines().next().unwrap_or_default();
                            paint(labels, x, note, c.muted);
                            components::context_menu(ui, &r.response, |ui| {
                                for (text, what) in [
                                    ("Open", Act::Open(item.id)),
                                    ("Name…", Act::Name(item.id)),
                                    ("Remove Bookmark", Act::Remove(vec![item.id])),
                                ] {
                                    if ui.button(text).clicked() {
                                        act = Some(what);
                                        ui.close();
                                    }
                                }
                            });
                        }
                    }
                    if r.response.clicked() {
                        click = Some(i);
                    }
                    if let Some(k) = r.key {
                        key = Some((i, k));
                    }
                }
            });
        if let Some(label) = fold {
            model.toggle(&label);
            ui.ctx().request_repaint();
        } else if let Some(i) = click {
            model.select(i);
            if let Row::Item(item) = &model.rows()[i] {
                act = Some(Act::Open(item.id));
            }
            ui.ctx().request_repaint();
        }
        if let Some((i, k)) = key {
            if selected.is_none() {
                model.select(i);
            }
            match k {
                TreeKey::Down => model.move_selection(1),
                TreeKey::Up => model.move_selection(-1),
                TreeKey::Left => model.expand_selected(false),
                TreeKey::Right => model.expand_selected(true),
                TreeKey::Enter => match model.selected_index().map(|i| &model.rows()[i]) {
                    Some(Row::Item(item)) => act = Some(Act::Open(item.id)),
                    Some(Row::Group { label, .. }) => {
                        let label = label.clone();
                        model.toggle(&label);
                    }
                    None => {}
                },
            }
            ui.ctx().request_repaint();
            if k != TreeKey::Enter
                && let Some(i) = model.selected_index()
            {
                let id = row_id(&model.rows()[i]);
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
        act
    }
}
