//! The text editor widget.
//!
//! The widget owns no text. Each frame it lays out only the visible lines
//! of the core document, paints syntax colours and decoration layers, and
//! translates input into core editing calls. It never repaints on its own:
//! there is no caret blink, so an idle editor costs no CPU.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Align2, CornerRadius, Event, FontId, Galley, Key, Modifiers, Pos2, Rect, Sense, Stroke,
    TextFormat, Vec2, text::CCursor, text::LayoutJob,
};
use ide_core::Ide;
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::text::{EditCommand, Movement, Selection};
use ide_core::theme::Theme;

use crate::style::color;

/// Characters rendered per line; longer lines are cut for responsiveness.
const MAX_RENDER_CHARS: usize = 10_000;
const TEXT_MARGIN: f32 = 8.0;

/// Per-document view state kept by the app (UI state, not document state).
#[derive(Debug, Default)]
pub struct ViewState {
    /// Widest line seen so far, in points; grows as the user scrolls.
    pub content_width: f32,
    pub scroll_to_caret: bool,
}

#[derive(Debug, Default)]
pub struct EditorOutput {
    pub goto_definition: bool,
}

struct VisibleLine {
    line: usize,
    start_char: usize,
    len_chars: usize,
    galley: Arc<Galley>,
}

impl VisibleLine {
    fn x_of(&self, column: usize) -> f32 {
        self.galley
            .pos_from_cursor(CCursor::new(column.min(MAX_RENDER_CHARS)))
            .min
            .x
    }
}

pub fn show(
    ui: &mut egui::Ui,
    ide: &mut Ide,
    id: DocumentId,
    views: &mut HashMap<DocumentId, ViewState>,
    font_size: f32,
) -> EditorOutput {
    let mut output = EditorOutput::default();
    let theme: Theme = ide.theme().clone();
    let editor_theme = &theme.editor;
    let font_id = FontId::monospace(font_size);
    let (line_height, char_width) =
        ui.fonts_mut(|f| (f.row_height(&font_id), f.glyph_width(&font_id, '0')));
    let widget_id = ui.scope_id().with(("editor", id));
    let view = views.entry(id).or_default();

    let Some(doc) = ide.document(id) else {
        return output;
    };
    let accessible_name = format!("Editor: {}", doc.file_name());
    let total_lines = doc.text.len_lines();
    let gutter_width =
        (total_lines.to_string().len().max(3) as f32) * char_width + 2.0 * TEXT_MARGIN;
    let page_lines = ((ui.available_height() / line_height).floor() as usize)
        .saturating_sub(1)
        .max(1);

    // Keyboard input goes to the editor only while it has focus.
    let has_focus = ui.memory(|m| m.has_focus(widget_id));
    if has_focus {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                widget_id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: false,
                },
            );
        });
        let events = ui.input(|i| i.events.clone());
        for event in events {
            if handle_event(ui, ide, id, &event, page_lines) {
                view.scroll_to_caret = true;
            }
        }
    }

    if ide.document(id).is_none() {
        return output;
    }
    let total_height = total_lines as f32 * line_height + line_height * 2.0;
    let content_width = view.content_width.max(ui.available_width());

    egui::ScrollArea::both()
        .id_salt(("editor-scroll", id))
        .auto_shrink(false)
        .show_viewport(ui, |ui, viewport| {
            let Some(doc) = ide.document(id) else { return };
            ui.set_min_size(Vec2::new(content_width, total_height));
            let origin = ui.max_rect().min;
            let content_rect = Rect::from_min_size(
                origin,
                Vec2::new(content_width.max(viewport.width()), total_height),
            );
            let response = ui.interact(content_rect, widget_id, Sense::click_and_drag());
            // Screen readers (and UI tests) find the editor by its name.
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, &accessible_name)
            });
            let painter = ui.painter_at(viewport.translate(origin.to_vec2()));
            let text_x = origin.x + gutter_width + TEXT_MARGIN;

            let first = ((viewport.min.y / line_height).floor().max(0.0) as usize)
                .min(total_lines.saturating_sub(1));
            let last = (((viewport.max.y / line_height).ceil() as usize) + 1).min(total_lines);

            // Lay out visible lines with syntax colours.
            let spans = ide.syntax_spans(id, first..last);
            let mut visible = Vec::with_capacity(last - first);
            let mut widest: f32 = 0.0;
            for line in first..last {
                let start_char = doc.text.line_to_char(line);
                let len_chars = doc.text.line_len_chars(line);
                let text: String = doc
                    .text
                    .line(line)
                    .map(|s| s.chars().take(len_chars.min(MAX_RENDER_CHARS)).collect())
                    .unwrap_or_default();
                let job = layout_job(&text, start_char, &spans, &font_id, editor_theme);
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                widest = widest.max(galley.size().x);
                visible.push(VisibleLine {
                    line,
                    start_char,
                    len_chars,
                    galley,
                });
            }
            view.content_width = view
                .content_width
                .max(gutter_width + widest + 4.0 * TEXT_MARGIN);

            let line_top = |line: usize| origin.y + line as f32 * line_height;
            let selection = doc.selection;
            let caret_line = doc.text.char_to_line(selection.head);

            // Background and current line.
            painter.rect_filled(
                painter.clip_rect(),
                CornerRadius::ZERO,
                color(editor_theme.background),
            );
            if selection.is_empty() {
                let y = line_top(caret_line);
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(painter.clip_rect().min.x, y),
                        Pos2::new(painter.clip_rect().max.x, y + line_height),
                    ),
                    CornerRadius::ZERO,
                    color(editor_theme.line_highlight),
                );
            }

            // Decorations, in layer order (backgrounds under text, underlines over it).
            let decorations = ide.decorations(id, first..last);
            let range_rects = |range: &std::ops::Range<usize>| -> Vec<Rect> {
                visible
                    .iter()
                    .filter_map(|v| {
                        let line_end = v.start_char + v.len_chars;
                        if range.end < v.start_char || range.start > line_end {
                            return None;
                        }
                        let from = range.start.max(v.start_char) - v.start_char;
                        let to = range.end.min(line_end) - v.start_char;
                        let x0 = text_x + v.x_of(from);
                        let mut x1 = text_x + v.x_of(to);
                        if range.end > line_end && range.start <= line_end {
                            x1 += char_width * 0.5; // selected line break
                        }
                        (x1 > x0).then(|| {
                            Rect::from_min_max(
                                Pos2::new(x0, line_top(v.line)),
                                Pos2::new(x1, line_top(v.line) + line_height),
                            )
                        })
                    })
                    .collect()
            };
            for decoration in &decorations {
                if let DecorationKind::Background(style) = decoration.kind {
                    let mut fill = color(editor_theme.decoration_color(style));
                    if fill.a() == 255 {
                        fill = fill.gamma_multiply(0.25);
                    }
                    for rect in range_rects(&decoration.range) {
                        painter.rect_filled(rect, CornerRadius::same(2), fill);
                    }
                }
            }
            if !selection.is_empty() {
                for rect in range_rects(&selection.range()) {
                    painter.rect_filled(rect, CornerRadius::ZERO, color(editor_theme.selection));
                }
            }

            for v in &visible {
                painter.galley(
                    Pos2::new(text_x, line_top(v.line)),
                    v.galley.clone(),
                    color(editor_theme.foreground),
                );
                if v.len_chars > MAX_RENDER_CHARS {
                    painter.text(
                        Pos2::new(text_x + v.galley.size().x + char_width, line_top(v.line)),
                        Align2::LEFT_TOP,
                        format!(
                            "… {} more characters not shown",
                            v.len_chars - MAX_RENDER_CHARS
                        ),
                        font_id.clone(),
                        color(editor_theme.gutter_foreground),
                    );
                }
            }

            for decoration in &decorations {
                if let DecorationKind::Underline(style) = decoration.kind {
                    let stroke = Stroke::new(1.2, color(editor_theme.decoration_color(style)));
                    for rect in range_rects(&decoration.range) {
                        squiggle(&painter, rect, stroke);
                    }
                }
            }

            // Caret.
            let caret_rect = visible.iter().find(|v| v.line == caret_line).map(|v| {
                let x = text_x + v.x_of(selection.head - v.start_char);
                Rect::from_min_size(Pos2::new(x, line_top(v.line)), Vec2::new(2.0, line_height))
            });
            if let Some(rect) = caret_rect
                && has_focus
            {
                painter.rect_filled(rect, CornerRadius::ZERO, color(editor_theme.caret));
                ui.output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput {
                        purpose: egui::IMEPurpose::Normal,
                        rect: response.rect,
                        cursor_rect: rect,
                        should_interrupt_composition: false,
                    });
                });
            }

            // Gutter, painted last so it stays fixed during horizontal scroll.
            let gutter = Rect::from_min_size(
                Pos2::new(painter.clip_rect().min.x, painter.clip_rect().min.y),
                Vec2::new(gutter_width, painter.clip_rect().height()),
            );
            painter.rect_filled(
                gutter,
                CornerRadius::ZERO,
                color(editor_theme.gutter_background),
            );
            for v in &visible {
                let number_color = if v.line == caret_line {
                    editor_theme.foreground
                } else {
                    editor_theme.gutter_foreground
                };
                painter.text(
                    Pos2::new(gutter.max.x - TEXT_MARGIN, line_top(v.line)),
                    Align2::RIGHT_TOP,
                    (v.line + 1).to_string(),
                    font_id.clone(),
                    color(number_color),
                );
            }

            // Pointer interaction.
            let char_at = |pos: Pos2| -> Option<usize> {
                let line = ((pos.y - origin.y) / line_height).floor().max(0.0) as usize;
                let v = visible
                    .iter()
                    .find(|v| v.line == line)
                    .or_else(|| visible.last())?;
                let column = v
                    .galley
                    .cursor_from_pos(Vec2::new(pos.x - text_x, line_height * 0.5))
                    .index
                    .0;
                Some(v.start_char + column.min(v.len_chars))
            };
            let modifiers = ui.input(|i| i.modifiers);
            let mut new_selection = None;
            if response.clicked() || response.drag_started() {
                response.request_focus();
            }
            if let Some(pos) = response.interact_pointer_pos()
                && let Some(offset) = char_at(pos)
            {
                if response.double_clicked() {
                    let doc = ide.document(id).expect("open");
                    let word = doc.text.word_range_at(offset);
                    new_selection = Some(Selection::new(word.start, word.end));
                } else if response.drag_started() || response.clicked() {
                    if modifiers.shift {
                        new_selection = Some(Selection::new(selection.anchor, offset));
                    } else {
                        new_selection = Some(Selection::caret(offset));
                    }
                    if response.clicked() && modifiers.command {
                        output.goto_definition = true;
                    }
                } else if response.dragged() {
                    new_selection = Some(Selection::new(selection.anchor, offset));
                }
            }
            if let Some(hover) = response.hover_pos()
                && let Some(offset) = char_at(hover)
                && let Some(tooltip) = decorations
                    .iter()
                    .rev()
                    .find(|d| d.tooltip.is_some() && d.range.contains(&offset))
                    .and_then(|d| d.tooltip.clone())
            {
                response.clone().on_hover_text_at_pointer(tooltip);
            }

            if view.scroll_to_caret {
                view.scroll_to_caret = false;
                let head = ide.document(id).map_or(0, |d| d.selection.head);
                let doc = ide.document(id).expect("open");
                let line = doc.text.char_to_line(head);
                let column = head - doc.text.line_to_char(line);
                let x = visible
                    .iter()
                    .find(|v| v.line == line)
                    .map_or(column as f32 * char_width, |v| v.x_of(column));
                let rect = Rect::from_min_size(
                    Pos2::new(text_x + x - gutter_width - TEXT_MARGIN, line_top(line)),
                    Vec2::new(gutter_width + 3.0 * TEXT_MARGIN, line_height),
                );
                ui.scroll_to_rect(rect, None);
            }

            if let Some(selection) = new_selection {
                ide.set_selection(id, selection);
            }
        });
    output
}

fn layout_job(
    text: &str,
    start_char: usize,
    spans: &[(std::ops::Range<usize>, ide_core::languages::HighlightClass)],
    font_id: &FontId,
    theme: &ide_core::theme::EditorTheme,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let format = |c| TextFormat {
        font_id: font_id.clone(),
        color: color(c),
        ..Default::default()
    };
    let line_chars = text.chars().count();
    let line_end = start_char + line_chars;
    let mut byte_of = text
        .char_indices()
        .map(|(b, _)| b)
        .chain(std::iter::once(text.len()));
    let mut boundaries: Vec<usize> = Vec::with_capacity(line_chars + 1);
    boundaries.extend(&mut byte_of);
    let mut cursor = 0usize; // column
    for (range, class) in spans
        .iter()
        .filter(|(r, _)| r.end > start_char && r.start < line_end)
    {
        let from = range.start.max(start_char) - start_char;
        let to = range.end.min(line_end) - start_char;
        if from > cursor {
            job.append(
                &text[boundaries[cursor]..boundaries[from]],
                0.0,
                format(theme.foreground),
            );
        }
        if to > from.max(cursor) {
            let from = from.max(cursor);
            job.append(
                &text[boundaries[from]..boundaries[to]],
                0.0,
                format(theme.syntax_color(*class)),
            );
        }
        cursor = cursor.max(to);
    }
    if cursor < line_chars {
        job.append(&text[boundaries[cursor]..], 0.0, format(theme.foreground));
    }
    if job.sections.is_empty() {
        job.append("", 0.0, format(theme.foreground));
    }
    job
}

fn squiggle(painter: &egui::Painter, rect: Rect, stroke: Stroke) {
    let y = rect.max.y - 1.5;
    let step = 3.0;
    let mut x = rect.min.x;
    let mut up = true;
    let mut points = vec![Pos2::new(x, y)];
    while x < rect.max.x {
        x = (x + step).min(rect.max.x);
        points.push(Pos2::new(x, if up { y - 2.0 } else { y }));
        up = !up;
    }
    painter.add(egui::Shape::line(points, stroke));
}

/// Apply one input event. Returns true if the caret may have moved.
fn handle_event(
    ui: &egui::Ui,
    ide: &mut Ide,
    id: DocumentId,
    event: &Event,
    page_lines: usize,
) -> bool {
    match event {
        Event::Text(text) => {
            ide.edit(id, EditCommand::Type(text.clone()));
            true
        }
        Event::Ime(egui::ImeEvent::Commit(text)) if !text.is_empty() => {
            ide.edit(id, EditCommand::Type(text.clone()));
            true
        }
        Event::Paste(text) => {
            ide.edit(id, EditCommand::Insert(text.replace("\r\n", "\n")));
            true
        }
        Event::Copy => {
            if let Some(text) = ide.selected_text(id) {
                ui.ctx().copy_text(text);
            }
            false
        }
        Event::Cut => {
            if let Some(text) = ide.selected_text(id) {
                ui.ctx().copy_text(text);
                ide.edit(id, EditCommand::Backspace);
            }
            true
        }
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => handle_key(ide, id, *key, *modifiers, page_lines),
        _ => false,
    }
}

fn handle_key(
    ide: &mut Ide,
    id: DocumentId,
    key: Key,
    modifiers: Modifiers,
    page_lines: usize,
) -> bool {
    let extend = modifiers.shift;
    let word = modifiers.command || modifiers.alt;
    let movement = match key {
        Key::ArrowLeft if word => Some(Movement::WordLeft),
        Key::ArrowRight if word => Some(Movement::WordRight),
        Key::ArrowLeft => Some(Movement::Left),
        Key::ArrowRight => Some(Movement::Right),
        Key::ArrowUp => Some(Movement::Up),
        Key::ArrowDown => Some(Movement::Down),
        Key::Home if modifiers.command => Some(Movement::DocumentStart),
        Key::End if modifiers.command => Some(Movement::DocumentEnd),
        Key::Home => Some(Movement::LineStart),
        Key::End => Some(Movement::LineEnd),
        Key::PageUp => Some(Movement::PageUp(page_lines)),
        Key::PageDown => Some(Movement::PageDown(page_lines)),
        _ => None,
    };
    if let Some(movement) = movement {
        ide.move_caret(id, movement, extend);
        return true;
    }
    let command = match key {
        Key::Enter => Some(EditCommand::Newline),
        Key::Backspace if word => Some(EditCommand::DeleteWordBackward),
        Key::Backspace => Some(EditCommand::Backspace),
        Key::Delete => Some(EditCommand::DeleteForward),
        Key::Tab if !modifiers.shift => Some(EditCommand::Indent),
        Key::Escape => {
            if let Some(doc) = ide.document(id) {
                let head = doc.selection.head;
                ide.set_selection(id, Selection::caret(head));
            }
            return false;
        }
        _ => None,
    };
    if let Some(command) = command {
        ide.edit(id, command);
        return true;
    }
    false
}
