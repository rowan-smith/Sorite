//! The Data Tools window (P4E-007): draws `ide_workbench::model::data_tools`.
//! The tools are asked only while it is shown, and what it holds is
//! forgotten when it is not.

use std::sync::{Arc, Weak};

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::contracts::decorations::RoleRef;
use ide_core::data_tools::tools::convert::Format as Target;
use ide_core::data_tools::tools::diff::Lists;
use ide_core::data_tools::tools::encode::Encoding;
use ide_core::data_tools::tools::table::{self, Table};
use ide_core::data_tools::{Answer, Row, Told};
use ide_core::documents::DocumentId;
use ide_workbench::model::data_tools::{
    DataToolsModel, ToolKind, changed, counted, judged, table_says,
};

use super::{Notice, SoriteApp};
use crate::{components, style};

/// Most characters of a line that are drawn. Copy takes all of them.
const MAX_LINE: usize = 500;

enum Act {
    /// The row, and whether its place in the other text is meant.
    Go(usize, bool),
    /// A byte of the text.
    GoByte(usize),
    /// Order by a column.
    Order(usize),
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
pub(super) fn line(
    ui: &egui::Ui,
    rect: egui::Rect,
    font: &egui::FontId,
    parts: &[(&str, egui::Color32)],
) {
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
        match id {
            ide_core::data_tools::SHOW => {}
            ide_core::data_tools::SHOW_TABLE => {
                self.data_tools.choices.tool = ToolKind::Table;
                self.data_tools.choices.own = false;
            }
            _ => return false,
        }
        self.show_view(ide_core::data_tools::VIEW);
        true
    }

    /// Carry out a step of Rainbow CSV in the active file. Returns whether
    /// `id` was one.
    pub(super) fn run_table_command(&mut self, id: &str) -> bool {
        use ide_core::tables::{COMMANDS, EXTENSION, Step};
        let Some((.., step)) = COMMANDS.iter().find(|c| c.0 == id) else {
            return false;
        };
        debug_assert!(id.starts_with(EXTENSION));
        let doc = self.active().and_then(|d| self.ide.document(d));
        let Some(doc) = doc.filter(|d| matches!(d.language.as_str(), "csv" | "tsv")) else {
            self.notify(Notice::Info("Open a CSV or TSV file first.".into()));
            return true;
        };
        let (doc, at) = (doc.id, doc.selection.head);
        match self.ide.table_step(doc, at, *step) {
            Ok(Some(to)) => {
                self.ide
                    .set_selection(doc, ide_core::text::Selection::caret(to));
                self.views.entry(doc).or_default().scroll_to_caret = true;
                if matches!(step, Step::NextMistake | Step::PreviousMistake)
                    && let Some(what) = self.ide.table_mistake_at(doc, to)
                {
                    self.notify(Notice::Info(ide_core::tables::says(what)));
                }
            }
            Ok(None) => {
                let none = self.ide.table_summary(doc).is_some_and(|s| s.mistakes == 0);
                if none && matches!(step, Step::NextMistake | Step::PreviousMistake) {
                    self.notify(Notice::Info("There is no mistake in this table.".into()));
                }
            }
            Err(why) => self.notify(Notice::Info(why.into())),
        }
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
            Act::Order(column) => {
                self.data_tools.choices.order_by(column);
                ui.ctx().request_repaint();
            }
            Act::GoByte(byte) => match self.data_tools.byte(&self.ide, byte) {
                Some((doc, at)) => self.data_tools_go(doc, at),
                None => self.notify(Notice::Info("The text has changed since.".into())),
            },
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
                    Some((doc, range)) => self.data_tools_go(doc, range.start),
                    None => self.notify(Notice::Info("The text has changed since.".into())),
                }
            }
        }
    }

    /// The place only: a selected value would become the text that is
    /// asked about.
    fn data_tools_go(&mut self, doc: DocumentId, at: usize) {
        self.data_tools.hold(&self.ide, doc, at);
        self.show_document(doc);
        self.ide
            .set_selection(doc, ide_core::text::Selection::caret(at));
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
            ToolKind::Table => {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut choices.filter)
                        .id_salt("data-tools-filter")
                        .desired_width(style::sizes(ui.ctx()).field)
                        .hint_text("Only records with"),
                );
                r.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter Records"));
            }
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
            Answer::Table(table) => {
                said(
                    ui,
                    c.muted,
                    &table_says(table, !model.choices.filter.is_empty()),
                );
                if let Some(asked) = ide.data_tools_question() {
                    let order = model.choices.order;
                    // The colours that Rainbow CSV gives the columns.
                    let colours: Vec<egui::Color32> = (0..6)
                        .filter_map(|i| RoleRef::cycling("editor.bracketNesting", i))
                        .filter_map(|role| ide.colour_role(&role.name()))
                        .map(|c| {
                            egui::Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3])
                        })
                        .collect();
                    act = grid(ui, table, &asked.input.text, order, &colours);
                }
            }
        }
        act
    }
}

/// A table: the head with the names, and the records in view. A row is one
/// button, so that the keyboard goes from record to record.
fn grid(
    ui: &mut egui::Ui,
    table: &Table,
    text: &str,
    order: Option<(usize, bool)>,
    colours: &[egui::Color32],
) -> Option<Act> {
    /// Narrowest and widest column, in characters.
    const NARROW: usize = 4;
    const WIDE: usize = 32;
    let c = style::colors(ui.ctx());
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let wide = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0'));
    let pad = ui.spacing().button_padding.x;
    let height = components::row_height(ui);
    // Where each column ends; the first is the number of the record.
    let digits = table.index.records.len().to_string().len();
    let mut ends = vec![wide * digits as f32 + pad * 2.0];
    for w in &table.widths {
        // Room for the arrow of the order.
        let chars = (*w + 2).clamp(NARROW, WIDE);
        ends.push(ends[ends.len() - 1] + wide * chars as f32 + pad * 2.0);
    }
    let all = ends[ends.len() - 1];
    let name = |column: usize| {
        let named = table.names.as_ref().and_then(|n| n.get(column));
        named.map_or_else(|| format!("Column {}", column + 1), Clone::clone)
    };
    let mut act = None;
    egui::ScrollArea::horizontal()
        .id_salt("data-tools-table")
        .auto_shrink(false)
        .show_viewport(ui, |ui, seen| {
            ui.set_width(all.max(ui.available_width()));
            ui.spacing_mut().item_spacing.y = 0.0;
            // Only the columns in view.
            let from = ends[1..].partition_point(|e| *e < seen.left());
            let to = ends.partition_point(|e| *e < seen.right());
            let columns = from..to.min(table.columns);
            let cell = |rect: egui::Rect, column: usize| {
                let x = |i: usize| rect.left() + ends[i];
                egui::Rect::from_x_y_ranges(x(column)..=x(column + 1), rect.y_range())
            };
            let size = egui::vec2(ui.available_width(), height);
            let (head, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            for column in columns.clone() {
                let rect = cell(head, column);
                let id = ui.scope_id().with(("head", column));
                let r = ui.interact(rect, id, egui::Sense::click());
                let (arrow, said) = match order {
                    Some((o, false)) if o == column => (" ↑", ", ascending"),
                    Some((o, true)) if o == column => (" ↓", ", descending"),
                    _ => ("", ""),
                };
                let called = name(column).replace(['\n', '\r'], " ");
                let label = format!("Order by {called}{said}");
                r.widget_info(|| WidgetInfo::labeled(Role::ColumnHeader, true, &label));
                if r.hovered() || r.has_focus() {
                    ui.painter()
                        .rect_filled(rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill);
                }
                let colour = colours.get(column % colours.len().max(1));
                let colour = colour.copied().unwrap_or(c.text);
                let inside = rect.shrink2(egui::vec2(pad, 0.0));
                line(ui, inside, &font, &[(&called, colour), (arrow, c.text)]);
                if r.on_hover_text(&label).clicked() {
                    act = Some(Act::Order(column));
                }
            }
            ui.painter().hline(
                head.x_range(),
                head.bottom(),
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
            egui::ScrollArea::vertical()
                .id_salt("data-tools-records")
                .auto_shrink(false)
                .show_rows(ui, height, table.rows.len(), |ui, range| {
                    for i in range {
                        let Some((record, start, own)) = table.row(text, i) else {
                            continue;
                        };
                        let fields = table::places(own, table.index.separator);
                        let size = egui::vec2(ui.available_width(), height);
                        let button = egui::Button::selectable(false, "").min_size(size);
                        let r = ui.push_id(i, |ui| ui.add(button)).inner;
                        let number = (record + 1).to_string();
                        let first = egui::Rect::from_x_y_ranges(
                            r.rect.left()..=r.rect.left() + ends[0],
                            r.rect.y_range(),
                        );
                        line(
                            ui,
                            first.shrink2(egui::vec2(pad, 0.0)),
                            &font,
                            &[(&number, c.muted)],
                        );
                        for column in columns.clone() {
                            let Some((_, value)) = fields.get(column) else {
                                break;
                            };
                            let inside = cell(r.rect, column).shrink2(egui::vec2(pad, 0.0));
                            line(ui, inside, &font, &[(&short(value), c.text)]);
                        }
                        let label = || {
                            let values = fields.iter().take(20).map(|(_, v)| short(v));
                            format!("Record {number}: {}", values.collect::<Vec<_>>().join(", "))
                        };
                        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, label()));
                        // The field under the pointer; with the keyboard the first.
                        let under = |at: Option<egui::Pos2>| {
                            let x = at.map_or(0.0, |p| p.x - r.rect.left());
                            let column = ends.partition_point(|e| *e <= x).saturating_sub(1);
                            column.min(fields.len().saturating_sub(1))
                        };
                        if r.clicked() {
                            let at = fields.get(under(r.interact_pointer_pos()));
                            act = Some(Act::GoByte(start + at.map_or(0, |f| f.0)));
                        }
                        if let Some((_, value)) = fields.get(under(r.hover_pos()))
                            && value.chars().count() > WIDE - 2
                        {
                            r.clone()
                                .on_hover_text(value.chars().take(MAX_LINE).collect::<String>());
                        }
                        components::context_menu(ui, &r, |ui| {
                            // Where the menu was opened, not where the
                            // pointer is now.
                            let id = r.id.with("field");
                            let press = ui.input(|i| i.pointer.secondary_pressed());
                            if press || ui.data(|d| d.get_temp::<usize>(id)).is_none() {
                                let field = under(r.interact_pointer_pos());
                                ui.data_mut(|d| d.insert_temp(id, field));
                            }
                            let field = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0);
                            let Some((at, value)) = fields.get(field) else {
                                return;
                            };
                            if ui.button("Go to Value").clicked() {
                                act = Some(Act::GoByte(start + at));
                                ui.close();
                            }
                            if ui.button("Copy Value").clicked() {
                                act = Some(Act::Copy(value.clone()));
                                ui.close();
                            }
                            if ui.button("Copy Record").clicked() {
                                act = Some(Act::Copy(own.to_owned()));
                                ui.close();
                            }
                        });
                    }
                });
        });
    act
}

/// The beginning of a value, on one line.
fn short(value: &str) -> String {
    let start: String = value.chars().take(64).collect();
    start.replace(['\n', '\r'], " ")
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
