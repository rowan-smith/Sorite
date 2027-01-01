//! The Regex Playground window (P4E-009): draws
//! `ide_workbench::model::regex_play`. The engine is asked only while it is
//! shown.

use std::ops::Range;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::regex_play as core;
use ide_core::regex_play::{Answer, Mistake};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::regex_play::{
    Page, RegexPlayModel, counted, judged, other_engine, shown, told,
};

use super::data_tools_ui::line;
use super::{Notice, SoriteApp};
use crate::{components, icons, style};

/// The flags by their letter, as the person reads them.
const FLAGS: [(&str, &str); 5] = [
    ("i", "Ignore Case"),
    ("m", "^ and $ at Each Line"),
    ("s", ". Takes Line Ends"),
    ("x", "Blanks and Comments in the Pattern"),
    ("u", "All Scripts for \\w, \\d, \\s and \\b"),
];

enum Act {
    PutBack,
    GoToSource,
    Save,
    Load,
    /// Bytes of the text.
    Select(Range<usize>),
    Copy(String),
}

pub(super) fn said(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

/// A box for some lines, with parts of its text marked: bytes, and how.
pub(super) fn field(
    ui: &mut egui::Ui,
    name: &'static str,
    hint: &str,
    rows: usize,
    text: &mut String,
    marks: &[(Range<usize>, egui::TextFormat)],
) -> egui::Response {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let plain = egui::TextFormat::simple(font.clone(), style::colors(ui.ctx()).text);
    let mut layout = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, width: f32| {
        let text = buffer.as_str();
        let mut job = egui::text::LayoutJob::default();
        let mut at = 0;
        for (range, format) in marks {
            // The marks are of the text before this frame's keys.
            let fits = range.start >= at && text.get(range.clone()).is_some();
            if !fits {
                break;
            }
            job.append(&text[at..range.start], 0.0, plain.clone());
            job.append(&text[range.clone()], 0.0, format.clone());
            at = range.end;
        }
        job.append(&text[at..], 0.0, plain.clone());
        job.wrap.max_width = width;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let r = egui::ScrollArea::vertical()
        .id_salt((name, "box"))
        .max_height(style::sizes(ui.ctx()).list_short)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .id_salt(("regex-playground", name))
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(hint)
                    .layouter(&mut layout),
            )
        })
        .inner;
    r.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, name));
    r
}

impl SoriteApp {
    /// Carry out a command of the playground. Returns whether `id` was one.
    pub(super) fn run_regex_play_command(&mut self, id: &str) -> bool {
        match id {
            core::SHOW => self.show_view(core::VIEW),
            core::OPEN => {
                let caret = self
                    .active()
                    .and_then(|d| Some((d, self.ide.document(d)?.selection.head)));
                let asked = match caret {
                    Some((doc, at)) => self.ide.take_regex(doc, at),
                    None => Err("There is no open file.".into()),
                };
                if let Err(why) = asked {
                    self.notify(Notice::Info(why));
                }
            }
            _ => return false,
        }
        true
    }

    /// Show a pattern that was taken from a file, and forget the question
    /// once the window is not shown.
    pub(super) fn rest_regex_play(&mut self) {
        if let Some(why) = self.ide.regex_missed() {
            self.notify(Notice::Info(why.into()));
        }
        if self.regex_play.adopt(&self.ide) {
            self.show_view(core::VIEW);
        } else if self.regex_play.is_asking() && !self.shell_view_shown(core::VIEW) {
            self.regex_play.rest(&mut self.ide);
        }
    }

    pub(super) fn regex_play_view(&mut self, ui: &mut egui::Ui) {
        let now = std::time::Instant::now();
        if let Some(wait) = self.regex_play.follow(&mut self.ide, now) {
            ui.ctx().request_repaint_after(wait);
        }
        let Some(act) = self.regex_play_draw(ui) else {
            return;
        };
        match act {
            Act::Copy(text) => ui.ctx().copy_text(crate::clipboard::to_system(&text)),
            Act::PutBack => match self.ide.regex_proposal(&self.regex_play.pattern) {
                Ok(proposal) => self.review(proposal),
                Err(why) => self.notify(Notice::Info(why)),
            },
            Act::GoToSource => {
                if let Some((doc, line)) = self.ide.regex_source().map(|s| (s.doc, s.line)) {
                    self.show_document(doc);
                    self.ide.go_to_line(doc, line + 1, None);
                    self.views.entry(doc).or_default().scroll_to_caret = true;
                }
            }
            Act::Save => match self.ide.save_regex(self.regex_play.to_save()) {
                Ok(doc) => self.show_document(doc),
                Err(why) => self.notify(Notice::Info(why)),
            },
            Act::Load => {
                let read = match self.active() {
                    Some(doc) => self.ide.saved_regex(doc),
                    None => Err("Open a saved pattern first.".into()),
                };
                match read {
                    Ok(saved) => self.regex_play.load(&mut self.ide, saved),
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            Act::Select(range) => {
                // The box of the text shows and selects it.
                let text = &self.regex_play.text;
                let (Some(before), Some(inside)) =
                    (text.get(..range.start), text.get(range.clone()))
                else {
                    return;
                };
                let from = before.chars().count();
                let to = from + inside.chars().count();
                let Some(id) = self.regex_text_id else {
                    return;
                };
                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                let at = egui::text::CCursor::new;
                let chosen = egui::text::CCursorRange::two(at(from), at(to));
                state.cursor.set_char_range(Some(chosen));
                state.store(ui.ctx(), id);
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
    }

    fn regex_play_draw(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide,
            regex_play: model,
            regex_text_id,
            ..
        } = self;
        let c = style::colors(ui.ctx());
        let mut act = None;
        let answer = model.answer(ide);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(c.muted, format!("Engine: {}", core::play::ENGINE));
            if let Some(source) = ide.regex_source() {
                let name = ide.document(source.doc).map_or_else(
                    || "a closed file".into(),
                    |d| {
                        d.path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    },
                );
                let place = format!("{name}:{}", source.line + 1);
                let r = ui.link(&place).on_hover_text("Go to this pattern.");
                if r.clicked() {
                    act = Some(Act::GoToSource);
                }
                let changed = model.pattern != source.pattern;
                if ui
                    .add_enabled(changed, egui::Button::new("Put Back…"))
                    .on_hover_text("Review the change that writes this pattern into the file.")
                    .clicked()
                {
                    act = Some(Act::PutBack);
                }
            }
        });
        if let Some(says) = ide.regex_source().and_then(|s| other_engine(s)) {
            said(ui, c.warning, &says);
        }
        let mistake = match answer.as_deref() {
            Some(Err(mistake)) => Some(mistake),
            _ => None,
        };
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let wrong: Vec<_> = mistake
            .filter(|m| !m.range.is_empty())
            .map(|m| (m.range.clone(), egui::TextFormat::simple(font, c.error)))
            .into_iter()
            .collect();
        field(ui, "Pattern", r"(\w+)@(\w+)", 1, &mut model.pattern, &wrong);
        ui.horizontal_wrapped(|ui| {
            let f = &mut model.flags;
            let all = [
                &mut f.ignore_case,
                &mut f.multi_line,
                &mut f.dot_all,
                &mut f.extended,
                &mut f.unicode,
            ];
            for ((letter, name), on) in FLAGS.into_iter().zip(all) {
                components::text_toggle(ui, letter, name, on);
            }
            ui.separator();
            if ui
                .button("Save…")
                .on_hover_text("Write the pattern, the texts and the test cases to a new file.")
                .clicked()
            {
                act = Some(Act::Save);
            }
            if ui
                .button("Load")
                .on_hover_text("Read a saved pattern from the file in the editor.")
                .clicked()
            {
                act = Some(Act::Load);
            }
        });
        if let Some(Mistake { what, .. }) = mistake {
            said(ui, c.error, what);
        }
        ui.horizontal_wrapped(|ui| {
            for page in Page::ALL {
                ui.selectable_value(&mut model.page, page, page.label());
            }
        });
        ui.separator();
        let answer = answer.as_deref().and_then(|a| a.as_ref().ok());
        match model.page {
            Page::Text => {
                if let Some(chosen) = text_page(ui, model, answer, regex_text_id) {
                    act = Some(chosen);
                }
            }
            Page::Cases => cases_page(ui, model, answer),
            Page::Explain => explain_page(ui, model, answer),
        }
        act
    }
}

fn text_page(
    ui: &mut egui::Ui,
    model: &mut RegexPlayModel,
    answer: Option<&Answer>,
    text_id: &mut Option<egui::Id>,
) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let mark = |i: usize| {
        let mut format = egui::TextFormat::simple(font.clone(), c.strong);
        // Two that touch are told apart.
        format.background = if i.is_multiple_of(2) {
            c.selection
        } else {
            c.badge
        };
        format
    };
    let marks: Vec<_> = answer
        .iter()
        .flat_map(|a| &a.found)
        .filter(|m| !m.range.is_empty())
        .enumerate()
        .map(|(i, m)| (m.range.clone(), mark(i)))
        .collect();
    let r = field(
        ui,
        "Text",
        "Type or paste a text. It is not saved.",
        5,
        &mut model.text,
        &marks,
    );
    *text_id = Some(r.id);
    if r.changed() {
        model.typed();
    }
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut model.replace, "Replace with");
        if model.replace {
            let r = ui.add(
                egui::TextEdit::singleline(&mut model.replacement)
                    .id_salt("regex-replacement")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("$1 or ${name} for a group"),
            );
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Replacement"));
        }
    });
    let Some(answer) = answer else {
        return act;
    };
    said(ui, c.muted, &counted(answer));
    match &answer.replaced {
        Some(Ok(text)) => {
            ui.horizontal(|ui| {
                ui.strong("Result");
                let r = ui.small_button("Copy");
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Copy Result"));
                if r.clicked() {
                    act = Some(Act::Copy(text.clone()));
                }
            });
            let height = ui.text_style_height(&egui::TextStyle::Monospace);
            let lines: Vec<&str> = text.split('\n').collect();
            egui::ScrollArea::both()
                .id_salt("regex-result")
                .max_height(style::sizes(ui.ctx()).list_short)
                .auto_shrink([false, true])
                .show_rows(ui, height, lines.len(), |ui, range| {
                    for line in &lines[range] {
                        let shown = egui::RichText::new(shown(line)).monospace();
                        ui.add(egui::Label::new(shown).extend());
                    }
                });
            ui.separator();
        }
        Some(Err(why)) => said(ui, c.error, why),
        None => {}
    }
    // Each match, and below it its groups.
    let each = 1 + answer.names.len();
    let height = components::row_height(ui);
    egui::ScrollArea::vertical()
        .id_salt("regex-matches")
        .auto_shrink(false)
        .show_rows(ui, height, answer.found.len() * each, |ui, rows| {
            for row in rows {
                let (found, group) = (&answer.found[row / each], row % each);
                let (name, range) = match group {
                    0 => (format!("Match {}", row / each + 1), Some(&found.range)),
                    n => {
                        let name = match &answer.names[n - 1] {
                            Some(name) => format!("{n} {name}"),
                            None => format!("Group {n}"),
                        };
                        (name, found.groups[n - 1].as_ref())
                    }
                };
                let says = told(&model.text, &name, range);
                let colour = match (group, range) {
                    (_, None) => c.muted,
                    (0, _) => c.strong,
                    _ => c.text,
                };
                ui.horizontal(|ui| {
                    if group > 0 {
                        ui.add_space(ui.spacing().indent);
                    }
                    let size = egui::vec2(ui.available_width(), height);
                    let button = egui::Button::selectable(false, "").min_size(size);
                    let r = ui.push_id(row, |ui| ui.add(button)).inner;
                    let inside = r.rect.shrink2(ui.spacing().button_padding);
                    line(ui, inside, &font, &[(&says, colour)]);
                    let r = r.on_hover_text("Show it in the text.");
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &says));
                    if r.clicked()
                        && let Some(range) = range
                    {
                        act = Some(Act::Select(range.clone()));
                    }
                });
            }
        });
    act
}

fn cases_page(ui: &mut egui::Ui, model: &mut RegexPlayModel, answer: Option<&Answer>) {
    let c = style::colors(ui.ctx());
    ui.label("Should match, one on each line");
    let hint = "";
    let a = field(ui, "Should match", hint, 3, &mut model.wanted, &[]);
    ui.label("Should not match, one on each line");
    let b = field(ui, "Should not match", hint, 3, &mut model.unwanted, &[]);
    if a.changed() || b.changed() {
        model.typed();
    }
    let Some(answer) = answer else {
        return;
    };
    let cases = model.cases(answer);
    let all = model.case_count();
    let good = cases.iter().filter(|c| c.passed()).count() == all;
    let colour = match (all, good) {
        (0, _) => c.muted,
        (_, true) => c.success,
        _ => c.error,
    };
    said(ui, colour, &judged(&cases, all));
    if let Some(why) = &answer.stopped {
        said(ui, c.warning, why);
    }
    let height = components::row_height(ui);
    egui::ScrollArea::vertical()
        .id_salt("regex-cases")
        .auto_shrink(false)
        .show_rows(ui, height, cases.len(), |ui, rows| {
            for case in &cases[rows] {
                let text = match case.text.as_str() {
                    "" => "(empty line)".to_owned(),
                    text => shown(text),
                };
                let (mark, colour) = match case.passed() {
                    true => (Icon::Check, c.success),
                    false => (Icon::Close, c.error),
                };
                ui.horizontal(|ui| {
                    let side = ui.text_style_height(&egui::TextStyle::Body);
                    let size = egui::Vec2::splat(side);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    icons::paint(ui.painter(), rect, mark, colour);
                    ui.colored_label(colour, case.says());
                    ui.add(egui::Label::new(egui::RichText::new(text).monospace()).truncate());
                });
            }
        });
}

fn explain_page(ui: &mut egui::Ui, model: &RegexPlayModel, answer: Option<&Answer>) {
    let c = style::colors(ui.ctx());
    let Some(answer) = answer else {
        if model.pattern.is_empty() {
            said(ui, c.muted, "Write a pattern above.");
        }
        return;
    };
    let part = |range: &Range<usize>| shown(model.pattern.get(range.clone()).unwrap_or(""));
    egui::ScrollArea::vertical()
        .id_salt("regex-explanation")
        .auto_shrink(false)
        .show(ui, |ui| {
            // What may go wrong comes first.
            if !answer.notes.is_empty() {
                ui.strong("In Other Engines");
                for note in &answer.notes {
                    ui.horizontal_wrapped(|ui| {
                        let text = egui::RichText::new(part(&note.range));
                        ui.label(text.monospace().color(c.accent));
                        ui.label(&note.says);
                    });
                }
                ui.separator();
            }
            for one in &answer.parts {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(ui.spacing().indent * one.depth as f32);
                    let text = egui::RichText::new(part(&one.range));
                    ui.label(text.monospace().color(c.accent));
                    ui.label(&one.says);
                });
            }
        });
}
