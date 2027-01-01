//! The Data Tools window (P4E-007): draws `ide_workbench::model::data_tools`.
//! The tools are asked only while it is shown, and what it holds is
//! forgotten when it is not.

use std::sync::{Arc, Weak};

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::data_tools::tools::convert::Format as Target;
use ide_core::data_tools::tools::diff::Lists;
use ide_core::data_tools::tools::encode::Encoding;
use ide_core::data_tools::{Answer, Row, Told};
use ide_core::documents::DocumentId;
use ide_workbench::model::data_tools::{DataToolsModel, ToolKind, changed, counted, judged};

use super::{Notice, SoriteApp};
use crate::{components, style};

/// Most characters of a line that are drawn. Copy takes all of them.
const MAX_LINE: usize = 500;

enum Act {
    /// The row, and whether its place in the other text is meant.
    Go(usize, bool),
    Copy(String),
    OpenResult,
    Replace,
}

/// Where the lines of the shown text begin and end.
#[derive(Default)]
pub(crate) struct Lines {
    of: Weak<Answer>,
    ranges: Vec<std::ops::Range<usize>>,
}

impl Lines {
    fn update(&mut self, answer: &Arc<Answer>, text: &str) {
        if std::ptr::eq(self.of.as_ptr(), Arc::as_ptr(answer)) {
            return;
        }
        self.of = Arc::downgrade(answer);
        let mut at = 0;
        self.ranges = text
            .split_inclusive('\n')
            .map(|line| {
                let start = at;
                at += line.len();
                start..start + line.trim_end_matches(['\n', '\r']).len()
            })
            .collect();
    }
}

fn pick<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    name: &'static str,
    value: &mut T,
    all: &[T],
    label: impl Fn(T) -> &'static str,
) {
    egui::ComboBox::from_id_salt(name)
        .selected_text(label(*value))
        .show_ui(ui, |ui| {
            for one in all {
                ui.selectable_value(value, *one, label(*one));
            }
        })
        .response
        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
}

fn said(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

/// One line in `rect`, its end left out where it does not fit.
fn line(ui: &egui::Ui, rect: egui::Rect, font: &egui::FontId, parts: &[(&str, egui::Color32)]) {
    let mut job = egui::text::LayoutJob::default();
    for (text, colour) in parts {
        job.append(text, 0.0, egui::TextFormat::simple(font.clone(), *colour));
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(job);
    let top = rect.center().y - galley.size().y / 2.0;
    let at = egui::pos2(rect.left(), top);
    ui.painter().galley(at, galley, egui::Color32::PLACEHOLDER);
}

impl SoriteApp {
    /// Carry out the command that shows the window. Returns whether `id`
    /// was it.
    pub(super) fn run_data_tools_command(&mut self, id: &str) -> bool {
        if id != ide_core::data_tools::SHOW {
            return false;
        }
        self.show_view(ide_core::data_tools::VIEW);
        true
    }

    /// Forget the question and its answer once the window is not shown.
    pub(super) fn rest_data_tools(&mut self) {
        if self.data_tools.is_asking() && !self.shell_view_shown(ide_core::data_tools::VIEW) {
            self.data_tools.rest(&mut self.ide);
        }
    }

    pub(super) fn data_tools_view(&mut self, ui: &mut egui::Ui) {
        let active = self.active();
        self.data_tools_choices(ui, active);
        let now = std::time::Instant::now();
        if let Some(wait) = self.data_tools.follow(&mut self.ide, active, now) {
            ui.ctx().request_repaint_after(wait);
        }
        ui.separator();
        let Some(act) = self.data_tools_result(ui) else {
            return;
        };
        match act {
            Act::Copy(text) => ui.ctx().copy_text(crate::clipboard::to_system(&text)),
            Act::OpenResult => {
                if let Some(doc) = self.ide.open_data_result() {
                    self.show_document(doc);
                }
            }
            Act::Replace => {
                let Some(answer) = self.data_tools.answer(&self.ide) else {
                    return;
                };
                let Answer::Text { text, .. } = &*answer else {
                    return;
                };
                match self.data_tools.replace(&mut self.ide, text) {
                    Ok(doc) => self.show_document(doc),
                    Err(why) => self.notify(Notice::Info(why.into())),
                }
            }
            Act::Go(row, other) => {
                let Some(answer) = self.data_tools.answer(&self.ide) else {
                    return;
                };
                let (Answer::Matches { rows, .. } | Answer::Changes { rows, .. }) = &*answer else {
                    return;
                };
                let place = rows
                    .get(row)
                    .and_then(|r| self.data_tools.place(&self.ide, r, other));
                match place {
                    Some((doc, range)) => {
                        // The place only: a selected value would become
                        // the text that is asked about.
                        let caret = ide_core::text::Selection::caret(range.start);
                        self.data_tools.hold(&self.ide, doc, range.start);
                        self.show_document(doc);
                        self.ide.set_selection(doc, caret);
                    }
                    None => self.notify(Notice::Info("The text has changed since.".into())),
                }
            }
        }
    }

    fn data_tools_choices(&mut self, ui: &mut egui::Ui, active: Option<DocumentId>) {
        let Self {
            ide,
            data_tools: model,
            ..
        } = self;
        let c = style::colors(ui.ctx());
        let source = model.source(ide, active);
        let others = (model.choices.tool == ToolKind::Compare).then(|| model.others(ide, active));
        let DataToolsModel {
            choices, text, key, ..
        } = model;
        let mut typed = false;
        ui.horizontal_wrapped(|ui| {
            pick(ui, "Tool", &mut choices.tool, &ToolKind::ALL, |t| t.label());
            ui.checkbox(&mut choices.own, "Own text")
                .on_hover_text("Ask about a text you type here, not the one in the editor.");
            if !choices.own {
                ui.add(egui::Label::new(egui::RichText::new(&source).color(c.muted)).truncate());
            }
        });
        ui.add(egui::Label::new(egui::RichText::new(choices.tool.hint()).color(c.muted)).wrap());
        if choices.own {
            let r = egui::ScrollArea::vertical()
                .id_salt("data-tools-own")
                .max_height(style::sizes(ui.ctx()).list_short)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(text)
                            .id_salt("data-tools-text")
                            .desired_rows(4)
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("Type or paste a text. It is not saved."),
                    )
                })
                .inner;
            r.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "Own text"));
            typed |= r.changed();
        }
        ui.horizontal_wrapped(|ui| match choices.tool {
            ToolKind::Query => {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut choices.query)
                        .id_salt("data-tools-query")
                        .return_key(None)
                        .desired_rows(1)
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("$.items[?@.price > 10].name"),
                );
                r.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "JSONPath"));
            }
            ToolKind::Convert => {
                ui.label("To");
                pick(ui, "To", &mut choices.target, &Target::ALL, Target::called);
            }
            ToolKind::Encode | ToolKind::Decode => {
                let encoding = &mut choices.encoding;
                pick(ui, "Encoding", encoding, &Encoding::ALL, Encoding::called);
            }
            ToolKind::Hash => {}
            ToolKind::Token => {
                ui.label("Key");
                let r = ui.add(
                    egui::TextEdit::singleline(key)
                        .id_salt("data-tools-key")
                        .password(true)
                        .desired_width(style::sizes(ui.ctx()).field)
                        .hint_text("Shared secret, to check the signature"),
                );
                r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Key"));
                typed |= r.changed();
            }
            ToolKind::Make => {
                ui.checkbox(&mut choices.schema, "From a JSON Schema")
                    .on_hover_text("Off: the text is an example, and the data looks like it.");
                let count = egui::DragValue::new(&mut choices.count)
                    .range(1..=ide_core::data_tools::tools::generate::MAX_ITEMS);
                let r = ui.add(count.prefix("Items: "));
                r.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, "Items"));
                let r = ui
                    .add(egui::DragValue::new(&mut choices.seed).prefix("Seed: "))
                    .on_hover_text("The same seed makes the same data.");
                r.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, "Seed"));
                pick(ui, "As", &mut choices.target, &Target::ALL, Target::called);
            }
            ToolKind::Compare => {
                let others = others.unwrap_or_default();
                let name = others
                    .iter()
                    .find(|(d, _)| Some(*d) == choices.other)
                    .map_or("Choose an open file", |(_, name)| name);
                ui.label("With");
                egui::ComboBox::from_id_salt("With")
                    .selected_text(name)
                    .show_ui(ui, |ui| {
                        for (doc, name) in &others {
                            ui.selectable_value(&mut choices.other, Some(*doc), name);
                        }
                        if others.is_empty() {
                            ui.label("No other JSON, YAML or TOML file is open.");
                        }
                    })
                    .response
                    .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "With"));
                ui.label("Lists");
                pick(ui, "Lists", &mut choices.lists, &Lists::ALL, Lists::called);
            }
        });
        if typed {
            model.typed();
        }
    }

    fn data_tools_result(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide,
            data_tools: model,
            data_lines: lines,
            ..
        } = self;
        let c = style::colors(ui.ctx());
        if let Some(why) = model.missing() {
            said(ui, c.muted, why);
            return None;
        }
        let Some(answer) = model.answer(ide) else {
            ui.spinner();
            return None;
        };
        let mut act = None;
        match &*answer {
            Answer::Refused(why) => said(ui, c.error, why),
            Answer::Matches { rows, more } | Answer::Changes { rows, more } => {
                said(ui, c.muted, &counted(rows.len(), *more, model.choices.tool));
                let differences = matches!(&*answer, Answer::Changes { .. });
                let has_other = |r: &Row| r.other_range.is_some();
                let font = egui::TextStyle::Monospace.resolve(ui.style());
                // The value, and its place below.
                let height = components::row_height(ui) * 2.0;
                egui::ScrollArea::vertical()
                    .id_salt("data-tools-rows")
                    .auto_shrink(false)
                    .show_rows(ui, height, rows.len(), |ui, range| {
                        for i in range {
                            let row = &rows[i];
                            let (what, value) = if differences {
                                changed(row)
                            } else {
                                ("", row.look.clone().unwrap_or_default())
                            };
                            let mut name = format!("{value}, {}", row.place);
                            let mut place = vec![(row.place.as_str(), c.muted)];
                            if !what.is_empty() {
                                name = format!("{name}, {what}");
                                place.extend([("  ", c.muted), (what, c.warning)]);
                            }
                            let size = egui::vec2(ui.available_width(), height);
                            let button = egui::Button::selectable(false, "").min_size(size);
                            let r = ui.push_id(i, |ui| ui.add(button)).inner;
                            let inside = r.rect.shrink2(ui.spacing().button_padding);
                            let (above, below) = inside.split_top_bottom_at_fraction(0.5);
                            line(ui, above, &font, &[(&value, c.text)]);
                            line(ui, below, &font, &place);
                            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                            if r.clicked() {
                                act = Some(Act::Go(i, row.range.is_none() && has_other(row)));
                            }
                            components::context_menu(ui, &r, |ui| {
                                if row.range.is_some() && ui.button("Go to Value").clicked() {
                                    act = Some(Act::Go(i, false));
                                    ui.close();
                                }
                                if has_other(row) && ui.button("Go to the Other Value").clicked() {
                                    act = Some(Act::Go(i, true));
                                    ui.close();
                                }
                                if ui.button("Copy Path").clicked() {
                                    act = Some(Act::Copy(row.place.clone()));
                                    ui.close();
                                }
                            });
                        }
                    });
            }
            Answer::Text { text, notes, .. } => {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Copy").clicked() {
                        act = Some(Act::Copy(text.clone()));
                    }
                    if ui.button("Open in New Tab").clicked() {
                        act = Some(Act::OpenResult);
                    }
                    if model.can_replace()
                        && ui
                            .button("Replace")
                            .on_hover_text("Put it where the text stands. Undo takes it back.")
                            .clicked()
                    {
                        act = Some(Act::Replace);
                    }
                });
                for note in notes {
                    said(ui, c.warning, note);
                }
                lines.update(&answer, text);
                let height = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::both()
                    .id_salt("data-tools-text-result")
                    .auto_shrink(false)
                    .show_rows(ui, height, lines.ranges.len(), |ui, range| {
                        for i in range {
                            let line = &text[lines.ranges[i].clone()];
                            let shown = match line.char_indices().nth(MAX_LINE) {
                                Some((end, _)) => format!("{}…", &line[..end]),
                                None => line.to_owned(),
                            };
                            let shown = egui::RichText::new(shown).monospace();
                            ui.add(egui::Label::new(shown).extend());
                        }
                    });
            }
            Answer::Hashes(hashes) => {
                egui::ScrollArea::vertical()
                    .id_salt("data-tools-hashes")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        for (hash, digits) in hashes {
                            let name = hash.called();
                            ui.horizontal(|ui| {
                                ui.strong(name);
                                if hash.is_broken() {
                                    ui.colored_label(c.muted, "not for security");
                                }
                                let copy = format!("Copy {name}");
                                let r = ui.small_button("Copy");
                                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &copy));
                                if r.clicked() {
                                    act = Some(Act::Copy(digits.clone()));
                                }
                            });
                            ui.add(
                                egui::Label::new(egui::RichText::new(digits).monospace()).wrap(),
                            );
                        }
                    });
            }
            Answer::Token(told) => token(ui, told),
        }
        act
    }
}

fn token(ui: &mut egui::Ui, told: &Told) {
    let c = style::colors(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt("data-tools-token")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (warn, line) in judged(told) {
                said(ui, if warn { c.warning } else { c.muted }, &line);
            }
            for (name, text) in [("Header", &told.header), ("Claims", &told.claims)] {
                ui.strong(name);
                ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap());
            }
        });
}
