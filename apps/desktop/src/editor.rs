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
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::text::{EditCommand, Movement, Selection};
use ide_core::theme::Theme;
use ide_core::{Ide, Notice};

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
    /// Take keyboard focus on the next frame (Focus Editor).
    pub request_focus: bool,
    /// Screen position under the completed word (completion, hover at the
    /// caret) and above the caret line (signature help), from the last
    /// layout.
    popup_below: Option<Pos2>,
    popup_above: Option<Pos2>,
}

#[derive(Debug, Default)]
pub struct EditorOutput {
    pub goto_definition: bool,
    pub notice: Option<Notice>,
    /// The user typed text this frame (starts the inline debounce).
    pub typed: bool,
    /// The inline suggestion's accept or dismiss key was pressed.
    pub ghost_accept: bool,
    pub ghost_dismiss: bool,
}

/// An inline AI suggestion to draw at `offset` (the caret). It is not part
/// of the document: drawn in italics in a weak colour, with a marker, and
/// only while it matches the document state it was asked for.
#[derive(Debug, Clone)]
pub struct GhostText {
    pub offset: usize,
    pub text: String,
    pub accept: egui::KeyboardShortcut,
    pub dismiss: egui::KeyboardShortcut,
}

/// Pointer rest before hover information is requested.
const HOVER_DELAY: f32 = 0.5;
/// Completion rows visible before the list scrolls.
const COMPLETION_ROWS: f32 = 10.0;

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
    ghost: Option<&GhostText>,
) -> EditorOutput {
    let mut output = EditorOutput::default();
    let theme: Theme = ide.theme().clone();
    let editor_theme = &theme.editor;
    let font_id = FontId::monospace(font_size);
    let (line_height, char_width) =
        ui.fonts_mut(|f| (f.row_height(&font_id), f.glyph_width(&font_id, '0')));
    let widget_id = ui.scope_id().with(("editor", id));
    let view = views.entry(id).or_default();
    if view.request_focus {
        // Kept until it holds: a request made while a dialog is closing is
        // refused for that frame (the modal layer is still on top).
        if ui.memory(|m| m.has_focus(widget_id)) {
            view.request_focus = false;
        } else {
            ui.memory_mut(|m| m.request_focus(widget_id));
        }
    }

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
        // While a popup is open, Escape closes it instead of leaving the
        // editor (egui applies this filter to the next frame's keys).
        let popup_open = ide.completion().is_some_and(|c| c.doc == id)
            || ide.signature_help().is_some_and(|s| s.doc == id)
            || ide.hover().is_some_and(|h| h.doc == id)
            || ghost.is_some();
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                widget_id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: popup_open,
                },
            );
        });
        let events = ui.input(|i| i.events.clone());
        for event in events {
            if handle_event(ui, ide, id, &event, page_lines, ghost, &mut output) {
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

            // Where the debugger is paused, and this file's breakpoints.
            let paused_line = ide
                .debug_position()
                .filter(|(path, _)| *path == doc.path)
                .map(|(_, line)| line as usize);
            if let Some(line) = paused_line.and_then(|l| l.checked_sub(1)) {
                let y = line_top(line);
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(painter.clip_rect().min.x, y),
                        Pos2::new(painter.clip_rect().max.x, y + line_height),
                    ),
                    CornerRadius::ZERO,
                    color(editor_theme.warning).gamma_multiply(0.25),
                );
            }
            let breakpoints: Vec<(u32, bool)> = ide
                .breakpoints()
                .get(&doc.path)
                .map(|lines| {
                    lines
                        .iter()
                        .map(|&line| {
                            let unverified =
                                ide.debug_session().is_some_and(|s| s.state().is_live())
                                    && ide
                                        .breakpoint_status(&doc.path, line)
                                        .is_some_and(|b| !b.verified);
                            (line, unverified)
                        })
                        .collect()
                })
                .unwrap_or_default();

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

            // The debugger's prediction for this file (current stop only).
            let prediction = ide.prediction().for_path(&doc.path);
            if let Some(result) = prediction {
                let muted = color(editor_theme.background).gamma_multiply(0.6);
                let strike = Stroke::new(1.0, color(editor_theme.gutter_foreground));
                for range in crate::prediction_ui::unreachable(result) {
                    for v in visible
                        .iter()
                        .filter(|v| range.contains(&(v.line as u32 + 1)))
                    {
                        let y = line_top(v.line);
                        let width = v.galley.size().x;
                        if width > 0.0 {
                            painter.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(text_x, y),
                                    Vec2::new(width, line_height),
                                ),
                                CornerRadius::ZERO,
                                muted,
                            );
                            painter.line_segment(
                                [
                                    Pos2::new(text_x, y + line_height * 0.5),
                                    Pos2::new(text_x + width, y + line_height * 0.5),
                                ],
                                strike,
                            );
                        }
                    }
                }
                let notes = crate::prediction_ui::notes(result);
                let explanation = crate::prediction_ui::explanation(result);
                for v in &visible {
                    let Some(line_notes) = notes.get(&(v.line as u32 + 1)) else {
                        continue;
                    };
                    let text = line_notes
                        .iter()
                        .map(|n| n.text.as_str())
                        .collect::<Vec<_>>()
                        .join("; ");
                    let failure = line_notes
                        .iter()
                        .any(|n| n.kind == crate::prediction_ui::NoteKind::Failure);
                    let colour = if failure {
                        editor_theme.error
                    } else {
                        editor_theme.gutter_foreground
                    };
                    let rect = painter.text(
                        Pos2::new(
                            text_x + v.galley.size().x + char_width * 2.0,
                            line_top(v.line),
                        ),
                        Align2::LEFT_TOP,
                        text,
                        font_id.clone(),
                        color(colour),
                    );
                    ui.interact(
                        rect,
                        response.id.with(("prediction", v.line)),
                        egui::Sense::hover(),
                    )
                    .on_hover_text(explanation.clone());
                }
            }
            let predicted_next = prediction.and_then(|r| r.next_line());
            let predicted_failure = prediction.and_then(|r| match &r.end {
                ide_core::languages::predict::PredictEnd::Fails { line, .. } => Some(*line),
                _ => None,
            });

            // Caret.
            let caret_rect = visible.iter().find(|v| v.line == caret_line).map(|v| {
                let x = text_x + v.x_of(selection.head - v.start_char);
                Rect::from_min_size(Pos2::new(x, line_top(v.line)), Vec2::new(2.0, line_height))
            });
            // Popups open at the start of the completed word on the caret
            // line, using the actual laid-out glyph positions.
            let anchor = ide
                .completion()
                .filter(|c| c.doc == id)
                .map_or(selection.head, |c| c.anchor);
            let anchor_line = visible
                .iter()
                .find(|v| v.line == caret_line)
                .filter(|v| anchor >= v.start_char && anchor <= v.start_char + v.len_chars);
            let clip = painter.clip_rect();
            match (anchor_line, caret_rect) {
                (Some(v), Some(_)) => {
                    let x = (text_x + v.x_of(anchor - v.start_char)).clamp(clip.min.x, clip.max.x);
                    let top = line_top(v.line);
                    view.popup_below = Some(Pos2::new(x, top + line_height))
                        .filter(|p| clip.y_range().contains(p.y));
                    view.popup_above =
                        Some(Pos2::new(x, top)).filter(|p| clip.y_range().contains(p.y));
                }
                _ => {
                    view.popup_below = None;
                    view.popup_above = None;
                }
            }
            if let (Some(ghost), Some(rect)) = (ghost, caret_rect)
                && ghost.offset == selection.head
                && ide.completion().is_none_or(|c| c.doc != id)
            {
                paint_ghost(
                    &painter,
                    ghost,
                    rect,
                    text_x,
                    line_height,
                    &font_id,
                    editor_theme,
                );
            }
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
                let center = Pos2::new(
                    gutter.min.x + TEXT_MARGIN * 0.75,
                    line_top(v.line) + line_height * 0.5,
                );
                let radius = (line_height * 0.25).min(TEXT_MARGIN * 0.6);
                if let Some((_, unverified)) =
                    breakpoints.iter().find(|(l, _)| *l as usize == v.line + 1)
                {
                    let red = color(editor_theme.error);
                    if *unverified {
                        painter.circle_stroke(center, radius, Stroke::new(1.5, red));
                    } else {
                        painter.circle_filled(center, radius, red);
                    }
                }
                // Predicted next statement and failure: shapes, not only colour.
                let marker_x = gutter.min.x + TEXT_MARGIN * 1.6;
                if predicted_next == Some(v.line as u32 + 1) && paused_line != Some(v.line + 1) {
                    painter.text(
                        Pos2::new(marker_x, line_top(v.line)),
                        Align2::CENTER_TOP,
                        "›",
                        font_id.clone(),
                        color(editor_theme.warning),
                    );
                }
                if predicted_failure == Some(v.line as u32 + 1) {
                    painter.text(
                        Pos2::new(marker_x, line_top(v.line)),
                        Align2::CENTER_TOP,
                        "×",
                        font_id.clone(),
                        color(editor_theme.error),
                    );
                }
                if paused_line == Some(v.line + 1) {
                    let tip = Pos2::new(gutter.min.x + TEXT_MARGIN * 1.6, center.y);
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            Pos2::new(tip.x - radius * 1.6, center.y - radius),
                            tip,
                            Pos2::new(tip.x - radius * 1.6, center.y + radius),
                        ],
                        color(editor_theme.warning),
                        Stroke::NONE,
                    ));
                }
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
            // A click in the gutter sets or clears a breakpoint.
            let in_gutter = response
                .interact_pointer_pos()
                .is_some_and(|pos| gutter.contains(pos));
            if in_gutter && response.clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let line = ((pos.y - origin.y) / line_height).floor().max(0.0) as usize;
                    if line < total_lines {
                        let path = doc.path.clone();
                        if let Err(err) = ide.toggle_breakpoint(&path, line as u32 + 1) {
                            output.notice = Some(Notice::Warning(err));
                        }
                    }
                }
            } else if let Some(pos) = response.interact_pointer_pos()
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
            {
                let decoration = decorations
                    .iter()
                    .rev()
                    .find(|d| d.tooltip.is_some() && d.range.contains(&offset))
                    .and_then(|d| d.tooltip.clone());
                // Hover information from the language server, after the
                // pointer rests on a word.
                let doc = ide.document(id).expect("open");
                let word = doc.text.word_range_at(offset);
                let semantic = ide
                    .hover()
                    .filter(|h| h.doc == id && !word.is_empty() && word.contains(&h.offset))
                    .map(|h| h.text.clone());
                let rest = ui.input(|i| i.pointer.time_since_last_movement());
                if semantic.is_none() && !word.is_empty() && !response.dragged() {
                    if rest >= HOVER_DELAY {
                        // Unsupported servers simply have no hover.
                        let _ = ide.request_hover(id, word.start);
                    } else {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_secs_f32(
                                HOVER_DELAY - rest,
                            ));
                    }
                }
                let text = match (decoration, semantic) {
                    (Some(d), Some(s)) => Some(format!("{d}\n\n{s}")),
                    (d, s) => d.or(s),
                };
                if let Some(text) = text {
                    response.clone().on_hover_text_at_pointer(text);
                }
            } else if ide
                .hover()
                .is_some_and(|h| h.doc == id && h.offset != selection.head)
            {
                ide.clear_hover();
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
    popups(ui, ide, id, view, &font_id, &mut output);
    output
}

/// Completion list, signature help and keyboard hover, placed at the
/// caret's word.
fn popups(
    ui: &mut egui::Ui,
    ide: &mut Ide,
    id: DocumentId,
    view: &ViewState,
    font_id: &FontId,
    output: &mut EditorOutput,
) {
    let ctx = ui.ctx().clone();
    if let Some(above) = view.popup_above
        && let Some(signature) = ide.signature_help().filter(|s| s.doc == id).cloned()
    {
        egui::Area::new(egui::Id::unique(("signature-help", id)))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(above)
            .interactable(false)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(600.0);
                    let mut job = LayoutJob::default();
                    let normal = TextFormat {
                        font_id: font_id.clone(),
                        color: ui.visuals().text_color(),
                        ..Default::default()
                    };
                    let strong = TextFormat {
                        font_id: font_id.clone(),
                        color: ui.visuals().strong_text_color(),
                        underline: Stroke::new(1.0, ui.visuals().strong_text_color()),
                        ..Default::default()
                    };
                    let chars: Vec<char> = signature.label.chars().collect();
                    let active = signature.active.clone().unwrap_or(0..0);
                    let part = |r: std::ops::Range<usize>| chars[r].iter().collect::<String>();
                    job.append(&part(0..active.start), 0.0, normal.clone());
                    job.append(&part(active.clone()), 0.0, strong);
                    job.append(&part(active.end..chars.len()), 0.0, normal);
                    ui.horizontal(|ui| {
                        if let Some(overloads) = &signature.overloads {
                            ui.weak(overloads);
                        }
                        ui.label(job);
                    });
                    if let Some(doc) = &signature.documentation {
                        ui.separator();
                        ui.label(doc);
                    }
                });
            });
    }
    // Hover requested from the keyboard, at the caret.
    if let Some(below) = view.popup_below
        && let Some(hover) = ide.hover().filter(|h| {
            h.doc == id
                && ide
                    .document(id)
                    .is_some_and(|d| d.selection.head == h.offset)
        })
    {
        let text = hover.text.clone();
        egui::Area::new(egui::Id::unique(("hover", id)))
            .order(egui::Order::Foreground)
            .fixed_pos(below)
            .interactable(false)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(600.0);
                    ui.label(text);
                });
            });
    }
    let Some(below) = view.popup_below else {
        return;
    };
    let Some(completion) = ide.completion().filter(|c| c.doc == id) else {
        return;
    };
    let mut clicked = None;
    egui::Area::new(egui::Id::unique(("completion", id)))
        .order(egui::Order::Foreground)
        .fixed_pos(below)
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(260.0);
                if completion.entries.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Loading suggestions…");
                    });
                    return;
                }
                let row = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                egui::ScrollArea::vertical()
                    .max_height(row * COMPLETION_ROWS)
                    .show(ui, |ui| {
                        for (index, entry) in completion.entries.iter().enumerate() {
                            let selected = index == completion.selected;
                            let mut text = egui::RichText::new(&entry.label).font(font_id.clone());
                            if entry.deprecated {
                                text = text.strikethrough();
                            }
                            let response = ui
                                .horizontal(|ui| {
                                    let r = ui.selectable_label(selected, text);
                                    if let Some(kind) = entry.kind {
                                        ui.weak(kind);
                                    }
                                    if let Some(detail) = &entry.detail {
                                        ui.weak(detail);
                                    }
                                    r
                                })
                                .inner;
                            if selected {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() {
                                clicked = Some(index);
                            }
                        }
                    });
                if let Some(doc) = completion
                    .entries
                    .get(completion.selected)
                    .and_then(|e| e.documentation.as_ref())
                {
                    ui.separator();
                    ui.set_max_width(480.0);
                    ui.label(doc);
                }
                if completion.loading {
                    ui.weak("Updating…");
                }
            });
        });
    if let Some(index) = clicked {
        ide.completion_select(index as isize - completion.selected as isize);
        if let Err(err) = ide.completion_accept() {
            output.notice = Some(Notice::Warning(err));
        }
    }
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

/// Paint an inline suggestion: the first line after the caret, further
/// lines in a box below it, italic and weak, with a bar on the left so it
/// cannot be mistaken for document text.
fn paint_ghost(
    painter: &egui::Painter,
    ghost: &GhostText,
    caret: Rect,
    text_x: f32,
    line_height: f32,
    font_id: &FontId,
    theme: &ide_core::theme::EditorTheme,
) {
    let mut weak = color(theme.gutter_foreground);
    weak = weak.gamma_multiply(0.9);
    let format = TextFormat {
        font_id: font_id.clone(),
        color: weak,
        italics: true,
        ..Default::default()
    };
    let mut lines = ghost.text.split('\n');
    let first = lines.next().unwrap_or_default();
    let x = caret.max.x + 1.0;
    let mut job = LayoutJob::default();
    job.append(first, 0.0, format.clone());
    let galley = painter.layout_job(job);
    let first_rect = Rect::from_min_size(Pos2::new(x, caret.min.y), galley.size());
    painter.rect_filled(first_rect, CornerRadius::ZERO, color(theme.background));
    painter.galley(first_rect.min, galley, weak);
    let rest: Vec<&str> = lines.collect();
    if rest.is_empty() {
        return;
    }
    let mut job = LayoutJob::default();
    job.append(&rest.join("\n"), 0.0, format);
    let galley = painter.layout_job(job);
    let top = caret.min.y + line_height;
    let block = Rect::from_min_size(
        Pos2::new(text_x, top),
        Vec2::new(galley.size().x + 8.0, galley.size().y),
    );
    painter.rect_filled(block, CornerRadius::same(2), color(theme.background));
    painter.rect_filled(
        Rect::from_min_size(
            block.min - Vec2::new(4.0, 0.0),
            Vec2::new(2.0, block.height()),
        ),
        CornerRadius::ZERO,
        weak,
    );
    painter.galley(block.min, galley, weak);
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
    ghost: Option<&GhostText>,
    output: &mut EditorOutput,
) -> bool {
    match event {
        Event::Text(text) => {
            ide.edit(id, EditCommand::Type(text.clone()));
            output.typed = true;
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
        } => {
            // The semantic popups own keys first; then the inline suggestion.
            if let Some(handled) = popup_key(ide, id, *key, *modifiers, output) {
                return handled;
            }
            if let Some(ghost) = ghost {
                if ghost.accept.logical_key == *key
                    && modifiers.matches_exact(ghost.accept.modifiers)
                {
                    output.ghost_accept = true;
                    return true;
                }
                if ghost.dismiss.logical_key == *key
                    && modifiers.matches_exact(ghost.dismiss.modifiers)
                {
                    output.ghost_dismiss = true;
                    return false;
                }
            }
            handle_key(ide, id, *key, *modifiers, page_lines)
        }
        _ => false,
    }
}

/// Keys for the open completion list (and Escape for signature help).
/// `Some` means the popup used the key and the editor must not.
fn popup_key(
    ide: &mut Ide,
    id: DocumentId,
    key: Key,
    modifiers: Modifiers,
    output: &mut EditorOutput,
) -> Option<bool> {
    let completion = ide.completion().filter(|c| c.doc == id);
    if let Some(completion) = completion
        && !modifiers.command
        && !modifiers.alt
    {
        let page = COMPLETION_ROWS as isize - 1;
        match key {
            Key::ArrowDown => ide.completion_select(1),
            Key::ArrowUp => ide.completion_select(-1),
            Key::PageDown => ide.completion_select(page),
            Key::PageUp => ide.completion_select(-page),
            Key::Enter | Key::Tab if !completion.entries.is_empty() && !modifiers.shift => {
                if let Err(err) = ide.completion_accept() {
                    output.notice = Some(Notice::Warning(err));
                }
                return Some(true);
            }
            Key::Escape => ide.completion_close(),
            _ => return None,
        }
        return Some(false);
    }
    if key == Key::Escape && ide.signature_help().is_some_and(|s| s.doc == id) {
        ide.close_signature_help();
        return Some(false);
    }
    if key == Key::Escape && ide.hover().is_some_and(|h| h.doc == id) {
        ide.clear_hover();
        return Some(false);
    }
    None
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
