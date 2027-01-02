//! The Translations window (P4E-022): draws
//! `ide_workbench::model::localization`. What it shows is kept up to date
//! while it is there, and every change is one that the person reviews. No
//! text leaves the computer.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::frameworks::Place;
use ide_core::localization::{Change, GO, Group, SHOW, VIEW};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::localization::{
    self as model, Asking, Detail, LISTS, List, Sign, TranslationsModel,
};

use super::data_tools_ui::line;
use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

enum Act {
    Read,
    Cancel,
    Go(Place),
    Change(Change),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

/// A field with its name before it.
fn field(ui: &mut egui::Ui, name: &str, text: &mut String, lines: usize) -> egui::Response {
    let edit = match lines {
        1 => egui::TextEdit::singleline(text),
        n => egui::TextEdit::multiline(text).desired_rows(n),
    };
    let label = ui.label(name);
    ui.add(edit.desired_width(f32::INFINITY))
        .labelled_by(label.id)
}

impl SoriteApp {
    /// Carry out a command of the window. Returns whether `id` was one.
    pub(super) fn run_localization_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => {
                let path = self.active().and_then(|d| self.ide.document(d));
                let path = path.map(|d| d.path.clone());
                let book = self.ide.localization_book();
                if let Some((group, n)) = book.zip(path).and_then(|(b, p)| b.of_file(&p)) {
                    let language = &group.languages[n];
                    let other = (n != 0 && !language.template).then(|| language.name());
                    self.translations.open(&group.id, other);
                }
                self.show_view(VIEW);
            }
            GO => {
                let asked = match self.active() {
                    Some(doc) => self.ide.go_to_translation(doc),
                    None => Err("Open a source file first.".into()),
                };
                if let Err(why) = asked {
                    self.notify(Notice::Info(why));
                }
            }
            _ => return false,
        }
        true
    }

    /// Say whether the window is there, and show the change that is ready
    /// to be reviewed.
    pub(super) fn follow_localization(&mut self) {
        let shown = self.ide.localization_on() && self.shell_view_shown(VIEW);
        self.ide.watch_localization(shown);
        if let Some(proposal) = self.ide.take_localization_proposal() {
            self.preview_refactoring(proposal);
        }
    }

    pub(super) fn localization_view(&mut self, ui: &mut egui::Ui) {
        if let Some(book) = self.ide.localization_book() {
            self.translations.view(book);
        }
        let mut act = None;
        let detail = self.translations.detail();
        if detail.is_some() || self.translations.asking != Asking::Nothing {
            // Beside the rows where there is room for both, else below them.
            let least = style::sizes(ui.ctx()).field;
            let frame = egui::Frame::NONE.inner_margin(style::margin_small(ui.ctx()));
            let id = egui::IdSalt::new("localization-detail");
            let wide = ui.available_width();
            let panel = if wide >= least * 2.0 {
                egui::Panel::right(id).exact_size((wide * 0.4).max(least))
            } else {
                egui::Panel::bottom(id)
            };
            let model = &mut self.translations;
            panel.resizable(false).frame(frame).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("localization-detail")
                    .show(ui, |ui| match (&model.asking, &detail) {
                        (Asking::Nothing, Some(detail)) => detail_view(ui, detail, model, &mut act),
                        _ => asking_view(ui, model, &mut act),
                    });
            });
        }
        let other = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.localization_contents(ui))
            .inner;
        let done = match act.or(other) {
            None => Ok(()),
            Some(Act::Read) => self.ide.read_localization(),
            Some(Act::Cancel) => {
                self.ide.cancel_localization();
                Ok(())
            }
            Some(Act::Go(place)) => {
                let events = self.ide.open_framework_place(&place);
                self.handle_ide_events(events);
                Ok(())
            }
            Some(Act::Change(change)) => {
                let group = self.translations.group().unwrap_or("").to_owned();
                let asked = self.ide.change_translations(&group, change);
                if asked.is_ok() {
                    self.translations.asking = Asking::Nothing;
                }
                asked
            }
        };
        if let Err(why) = done {
            self.notify(Notice::Info(why));
        }
    }

    fn localization_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide,
            translations: model,
            ..
        } = self;
        let ide = &*ide;
        let c = style::colors(ui.ctx());
        let mut act = None;
        if ide.roots().is_empty() {
            status(ui, c.muted, "Open a folder to see its translations.");
            return None;
        }
        let reading = ide.reading_localization();
        if let Some(why) = ide.localization_failure() {
            status(ui, c.error, why);
        }
        let Some(book) = ide.localization_book() else {
            ui.horizontal_wrapped(|ui| {
                if reading {
                    status(ui, c.muted, "Reading the translation files…");
                    if ui.button("Cancel").clicked() {
                        act = Some(Act::Cancel);
                    }
                } else if ui.button("Read the Folder").clicked() {
                    act = Some(Act::Read);
                }
            });
            return act;
        };
        let group = model.group().and_then(|id| book.group(id));
        let language = group.and_then(|g| {
            let mut all = g.languages.iter();
            all.find(|l| Some(l.name().as_str()) == model.language())
        });
        ui.horizontal_wrapped(|ui| {
            if icons::button(ui, Icon::Refresh, "Read the Folder Again").clicked() {
                act = Some(Act::Read);
            }
            if let Some((group, language)) = group.zip(language) {
                status(ui, c.muted, &model::summary(book, group, language));
            }
        });
        for gap in model::gaps(book, model.list) {
            status(ui, c.warning, &gap);
        }
        let group = group?;
        ui.horizontal_wrapped(|ui| {
            if book.groups.len() > 1 {
                let all: Vec<(&str, &str)> = (book.groups.iter())
                    .map(|g| (g.id.as_str(), g.name.as_str()))
                    .collect();
                if let Some(id) = choice(ui, "Files", "localization-group", &all, &group.id) {
                    model.open(&id, None);
                }
            }
            let names: Vec<String> = (group.languages.iter())
                .filter(|l| !l.template)
                .map(|l| l.name())
                .collect();
            let all: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), n.as_str())).collect();
            let now = model.language().unwrap_or("").to_owned();
            if let Some(name) = choice(ui, "Language", "localization-language", &all, &now) {
                model.speak(&name);
            }
            if ui.button("Add Key…").clicked() {
                model.asking = Asking::Key {
                    name: String::new(),
                    text: String::new(),
                };
            }
            if ui.button("Add Language…").clicked() {
                model.asking = Asking::Language {
                    code: String::new(),
                };
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (list, name) in LISTS {
                if ui.selectable_label(model.list == list, name).clicked() {
                    model.list = list;
                }
            }
        });
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.filter)
                .hint_text("Filter by key or text")
                .desired_width(f32::INFINITY),
        );
        let label = "Filter the translations";
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
        model.view(book);
        rows(ui, model, group);
        act
    }
}

/// One of several by its name. Returns the one that was chosen.
fn choice(
    ui: &mut egui::Ui,
    label: &str,
    id: &str,
    all: &[(&str, &str)],
    now: &str,
) -> Option<String> {
    let shown = all.iter().find(|(id, _)| *id == now).map_or("", |(_, n)| n);
    let mut chosen = None;
    let label = ui.label(label);
    let combo = egui::ComboBox::from_id_salt(id).selected_text(shown);
    let combo = combo.show_ui(ui, |ui| {
        for (id, name) in all {
            if ui.selectable_label(*id == now, *name).clicked() && *id != now {
                chosen = Some((*id).to_owned());
            }
        }
    });
    combo.response.labelled_by(label.id);
    chosen
}

/// What a change needs to be told first.
fn asking_view(ui: &mut egui::Ui, model: &mut TranslationsModel, act: &mut Option<Act>) {
    let c = style::colors(ui.ctx());
    let done = match &mut model.asking {
        Asking::Nothing => return,
        Asking::Key { name, text } => {
            ui.strong("Add a Key");
            field(ui, "Key", name, 1);
            field(ui, "Text", text, 2);
            "Add…"
        }
        Asking::Rename { key, name } => {
            ui.add(egui::Label::new(egui::RichText::new(format!("Rename {key}")).strong()).wrap());
            status(
                ui,
                c.muted,
                "In every language, and where the text of a source asks for it.",
            );
            field(ui, "New name", name, 1);
            "Rename…"
        }
        Asking::Language { code } => {
            ui.strong("Add a Language");
            status(ui, c.muted, "For example de, pt-BR or zh-Hans.");
            field(ui, "Language code", code, 1);
            "Add…"
        }
    };
    ui.horizontal_wrapped(|ui| {
        let change = model.answer();
        let button = ui.add_enabled(change.is_some(), egui::Button::new(done));
        if button.clicked() {
            *act = change.map(Act::Change);
        }
        if ui.button("Cancel").clicked() {
            model.asking = Asking::Nothing;
        }
    });
}

/// What is chosen: what it says, where that is, and what can be done.
fn detail_view(
    ui: &mut egui::Ui,
    detail: &Detail,
    model: &mut TranslationsModel,
    act: &mut Option<Act>,
) {
    let c = style::colors(ui.ctx());
    ui.add(egui::Label::new(egui::RichText::new(&detail.title).strong()).wrap());
    if let Some(note) = &detail.note {
        status(ui, c.muted, note);
    }
    for (form, text) in &detail.source {
        let text = match form.as_str() {
            "" => text.clone(),
            form => format!("{form}: {text}"),
        };
        ui.add(egui::Label::new(text).wrap());
    }
    for said in &detail.said {
        status(ui, c.warning, said);
    }
    if detail.there {
        match &detail.closed {
            Some(why) => status(ui, c.muted, why),
            None => {
                for one in &mut model.fields {
                    let name = match &one.form {
                        Some(form) => format!("{} ({form})", detail.language),
                        None => detail.language.clone(),
                    };
                    field(ui, &name, &mut one.text, 2);
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if detail.closed.is_none() {
                let can = detail.changed || detail.unsure;
                let words = match detail.unsure && !detail.changed {
                    true => "Accept the Guess…",
                    false => "Save Text…",
                };
                if ui.add_enabled(can, egui::Button::new(words)).clicked() {
                    *act = model.save().map(Act::Change);
                }
            }
            if ui.button("Rename Key…").clicked() {
                model.rename();
            }
            if ui.button("Remove Key…").clicked() {
                *act = model.remove().map(Act::Change);
            }
        });
    }
    for (language, text) in &detail.others {
        let text = match text {
            Some(text) => format!("{language}: {text}"),
            None => format!("{language}: no text"),
        };
        ui.add(egui::Label::new(egui::RichText::new(text).color(c.muted)).wrap());
    }
    let mut lead = |ui: &mut egui::Ui, all: &[(String, Place)]| {
        for (words, place) in all {
            if ui.button(words).clicked() {
                *act = Some(Act::Go(place.clone()));
            }
        }
    };
    lead(ui, &detail.files);
    status(ui, c.muted, &detail.uses);
    lead(ui, &detail.places);
}

fn rows(ui: &mut egui::Ui, model: &mut TranslationsModel, group: &Group) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    if model.rows().is_empty() {
        let text = match (model.filter.trim().is_empty(), model.list) {
            (true, List::All) => "There are no texts in these files.",
            (true, List::Missing) => "This language has a text for every key.",
            (true, List::Problems) => "Everything fits.",
            (true, List::NoUse) => "A source was found for every key.",
            (true, List::NotFound) => "Every key that sources ask for is in a file.",
            (false, _) => "Nothing fits.",
        };
        status(ui, c.muted, text);
        return;
    }
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    // The key, what all are compared with, and the chosen language.
    let compared = group.compared && !group.languages[0].template && model.list != List::NotFound;
    let parts: &[f32] = if compared {
        &[0.3, 0.35, 0.35]
    } else {
        &[0.5, 0.5]
    };
    let cells = |rect: egui::Rect| {
        let mut left = rect.left();
        let all = parts.iter().map(|part| {
            let width = rect.width() * part;
            let min = egui::pos2(left, rect.top());
            left += width;
            egui::Rect::from_min_size(min, egui::vec2(width - t.spacing.s, rect.height()))
        });
        all.collect::<Vec<_>>()
    };
    let inner = |rect: egui::Rect| {
        let mut rect = rect.shrink2(egui::vec2(t.spacing.s, 0.0));
        *rect.left_mut() += t.sizes.icon + t.spacing.s;
        rect
    };
    let (first, chosen_name) = (
        group.languages[0].name(),
        model.language().unwrap_or("").to_owned(),
    );
    let last = match model.list {
        List::Problems => "Problem",
        List::NotFound => "Used in",
        _ => chosen_name.as_str(),
    };
    let heads: Vec<&str> = match compared {
        true => vec!["Key", &first, last],
        false => vec!["Key", last],
    };
    let size = egui::vec2(ui.available_width(), row_h);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    for (cell, head) in cells(inner(rect)).into_iter().zip(heads) {
        line(ui, cell, &font, &[(head, c.muted)]);
    }
    let at = model.rows().iter().position(|r| model.is_chosen(r));
    let (mut click, mut key) = (None, None);
    egui::ScrollArea::vertical()
        .id_salt("localization-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, model.rows().len(), |ui, range| {
            for i in range {
                let row = &model.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("localization", i, &row.key)),
                    row_h,
                    &row.said(),
                    1,
                    None,
                    Some(i) == at,
                    Some(i) == at || (at.is_none() && i == 0),
                );
                let rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                let icon = t.sizes.icon;
                let place = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                    egui::vec2(icon, icon),
                );
                match row.sign {
                    Sign::Wrong => icons::paint(ui.painter(), place, Icon::Alert, c.warning),
                    Sign::Open => icons::paint(ui.painter(), place, Icon::Info, c.muted),
                    Sign::None => {}
                }
                let cells = cells(inner(r.rect));
                line(ui, cells[0], &font, &[(&row.name, c.text)]);
                if compared {
                    line(ui, cells[1], &font, &[(&row.source, c.muted)]);
                }
                let quiet = row.sign == Sign::Open && model.list != List::Problems;
                let colour = if quiet { c.muted } else { c.text };
                line(ui, cells[cells.len() - 1], &font, &[(&row.text, colour)]);
                let response = r.response.clone().on_hover_text(row.said());
                if response.clicked() {
                    click = Some(row.clone());
                }
                if let Some(k) = r.key {
                    key = Some((row.clone(), k));
                }
            }
        });
    if let Some(row) = click {
        model.choose(&row);
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match k {
            TreeKey::Down => model.step(1),
            TreeKey::Up => model.step(-1),
            TreeKey::Enter => model.choose(&row),
            TreeKey::Left | TreeKey::Right => {}
        }
        ui.ctx().request_repaint();
    }
}
