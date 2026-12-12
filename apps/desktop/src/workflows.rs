//! Editor workflows: find bar, find in files, keyboard-driven pickers
//! (command palette, quick open, recovery) and the change review dialog.
//!
//! These are presentation only: every action calls the core, which owns
//! searching, edits and file operations.

use std::path::Path;

use eframe::egui::{self, Key, RichText};
use ide_core::search::SearchQuery;
use ide_core::transaction::{EditProposal, FilePreview};

/// Search options shared by the find bar and find in files.
#[derive(Debug, Default, Clone)]
pub struct QueryFields {
    pub pattern: String,
    pub replacement: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

impl QueryFields {
    pub fn query(&self) -> SearchQuery {
        SearchQuery {
            pattern: self.pattern.clone(),
            regex: self.regex,
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            scope: Default::default(),
        }
    }
}

#[derive(Debug, Default)]
pub struct FindBar {
    pub open: bool,
    pub replace: bool,
    pub fields: QueryFields,
    /// Focus the search field on the next frame.
    pub focus: bool,
    /// The bar's text fields as drawn last: find and replace keys work
    /// there (the key map's find-bar context).
    pub fields_ids: Vec<egui::Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindAction {
    Next,
    Previous,
    Replace,
    ReplaceAll,
    Close,
}

/// What the find bar says about its matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindStatus {
    pub count: usize,
    /// The selected match, from 0, when the selection is one.
    pub current: Option<usize>,
}

/// The find (and replace) bar above the editor. `status` is the matches
/// or the pattern error.
/// Give a text field an accessible name. A hint is only placeholder text, so
/// screen readers (and UI tests) need the name set explicitly.
pub fn named(response: egui::Response, name: &str) -> egui::Response {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    response
}

pub fn find_bar(
    ui: &mut egui::Ui,
    bar: &mut FindBar,
    status: &Result<FindStatus, String>,
) -> Option<FindAction> {
    use crate::components;
    use crate::icons;
    use eframe::egui::{Role, WidgetInfo};
    use ide_workbench::model::icons::Icon;

    let t = crate::style::tokens(ui.ctx());
    let c = crate::style::colors(ui.ctx());
    let mut action = None;
    bar.fields_ids.clear();
    // NF-019: the shared toggles and icon buttons (`FindBar.tsx`): the
    // replace row folds out from a chevron, the options and the count sit
    // beside the field, previous, next and close are icon buttons.
    egui::Frame::new()
        .fill(c.panel)
        .inner_margin(crate::style::margin_small(ui.ctx()))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let glyph = if bar.replace {
                    Icon::Down
                } else {
                    Icon::Chevron
                };
                components::icon_toggle(ui, glyph, "Toggle Replace", &mut bar.replace);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut bar.fields.pattern)
                        .hint_text("Find")
                        .desired_width(t.sizes.field),
                );
                response.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Find"));
                let response = named(response, "Find");
                bar.fields_ids.push(response.id);
                if std::mem::take(&mut bar.focus) {
                    response.request_focus();
                }
                if response.has_focus() || response.lost_focus() {
                    ui.input(|i| {
                        if i.key_pressed(Key::Enter) {
                            action = Some(if i.modifiers.shift {
                                FindAction::Previous
                            } else {
                                FindAction::Next
                            });
                        }
                        if i.key_pressed(Key::Escape) {
                            action = Some(FindAction::Close);
                        }
                    });
                    if action == Some(FindAction::Next) || action == Some(FindAction::Previous) {
                        response.request_focus();
                    }
                }
                let f = &mut bar.fields;
                components::text_toggle(ui, "Aa", "Match case", &mut f.case_sensitive);
                components::text_toggle(ui, "W", "Whole word", &mut f.whole_word);
                components::text_toggle(ui, ".*", "Use regular expression", &mut f.regex);
                let (text, color) = match status {
                    Ok(s) if s.count == 0 && !f.pattern.is_empty() => {
                        ("No results".to_owned(), c.error)
                    }
                    Ok(FindStatus {
                        count,
                        current: Some(i),
                    }) => (format!("{} of {count}", i + 1), c.muted),
                    Ok(s) if s.count > 0 => (format!("{} found", s.count), c.muted),
                    // The pattern's error is the core's words, not the
                    // person's text.
                    Err(err) if !f.pattern.is_empty() => (err.clone(), c.error),
                    _ => (String::new(), c.muted),
                };
                if !text.is_empty() {
                    let r = ui.label(RichText::new(&text).color(color));
                    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &text));
                }
                if icons::button(ui, Icon::Up, "Previous Match (Shift+Enter)").clicked() {
                    action = Some(FindAction::Previous);
                }
                if icons::button(ui, Icon::Down, "Next Match (Enter)").clicked() {
                    action = Some(FindAction::Next);
                }
                if icons::button(ui, Icon::Close, "Close (Escape)").clicked() {
                    action = Some(FindAction::Close);
                }
            });
            if bar.replace {
                ui.horizontal(|ui| {
                    // Under the find field, as wide as it.
                    ui.add_space(icons::button_side(ui) + ui.spacing().item_spacing.x);
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut bar.fields.replacement)
                            .hint_text("Replace with")
                            .desired_width(t.sizes.field),
                    );
                    field
                        .widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Replace with"));
                    let field = named(field, "Replace with");
                    bar.fields_ids.push(field.id);
                    if field.has_focus() || field.lost_focus() {
                        ui.input(|i| {
                            if i.key_pressed(Key::Escape) {
                                action = Some(FindAction::Close);
                            }
                        });
                    }
                    if ui.button("Replace").clicked() {
                        action = Some(FindAction::Replace);
                    }
                    if ui.button("Replace All").clicked() {
                        action = Some(FindAction::ReplaceAll);
                    }
                });
            }
        });
    action
}

/// A filter field over a list, driven by the keyboard: Up/Down move,
/// Enter chooses, Escape cancels.
#[derive(Debug, Default)]
pub struct Picker {
    pub query: String,
    pub selected: usize,
}

pub enum Picked {
    Nothing,
    Chosen(usize),
    Cancelled,
}

pub fn picker(ui: &mut egui::Ui, picker: &mut Picker, hint: &str, items: &[String]) -> Picked {
    let before = picker.query.clone();
    let response = named(
        ui.add(
            egui::TextEdit::singleline(&mut picker.query)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        ),
        hint,
    );
    response.request_focus();
    if picker.query != before {
        picker.selected = 0;
    }
    let mut result = Picked::Nothing;
    ui.input(|i| {
        if i.key_pressed(Key::ArrowDown) && !items.is_empty() {
            picker.selected = (picker.selected + 1).min(items.len() - 1);
        }
        if i.key_pressed(Key::ArrowUp) {
            picker.selected = picker.selected.saturating_sub(1);
        }
        if i.key_pressed(Key::Enter) && picker.selected < items.len() {
            result = Picked::Chosen(picker.selected);
        }
        if i.key_pressed(Key::Escape) {
            result = Picked::Cancelled;
        }
    });
    egui::ScrollArea::vertical()
        .max_height(crate::style::sizes(ui.ctx()).list)
        .show(ui, |ui| {
            for (index, item) in items.iter().enumerate() {
                let selected = index == picker.selected;
                let response = ui.selectable_label(selected, item);
                if selected {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    result = Picked::Chosen(index);
                }
            }
        });
    result
}

/// Review of a multi-file change: each edit can be accepted or rejected.
#[derive(Debug)]
pub struct Review {
    pub proposal: EditProposal,
    pub preview: Vec<FilePreview>,
    /// `accepted[change][edit]`, indexed like the proposal.
    pub accepted: Vec<Vec<bool>>,
}

impl Review {
    pub fn new(proposal: EditProposal, preview: Vec<FilePreview>) -> Self {
        let accepted = proposal
            .changes
            .iter()
            .map(|c| vec![true; c.edits.len().max(1)])
            .collect();
        Self {
            proposal,
            preview,
            accepted,
        }
    }

    pub fn is_accepted(&self, change: usize, edit: usize) -> bool {
        self.accepted
            .get(change)
            .and_then(|c| c.get(edit))
            .copied()
            .unwrap_or(false)
    }
}

pub enum ReviewAction {
    Apply,
    Cancel,
}

pub fn review(ui: &mut egui::Ui, review: &mut Review, root: Option<&Path>) -> Option<ReviewAction> {
    let mut action = None;
    ui.set_width(crate::style::sizes(ui.ctx()).dialog_wide);
    ui.heading(&review.proposal.title);
    if !review.proposal.explanation.is_empty() {
        ui.label(&review.proposal.explanation);
    }
    for evidence in &review.proposal.evidence {
        ui.label(RichText::new(evidence).small().weak());
    }
    ui.label(
        RichText::new("Changes go into editor buffers. Nothing is saved until you save.")
            .small()
            .weak(),
    );
    ui.separator();
    let added = crate::style::colors(ui.ctx()).success;
    let removed = crate::style::colors(ui.ctx()).error;
    egui::ScrollArea::vertical()
        .max_height(crate::style::sizes(ui.ctx()).list_max)
        .show(ui, |ui| {
            for file in &review.preview {
                let shown = root
                    .and_then(|r| file.path.strip_prefix(r).ok())
                    .unwrap_or(&file.path);
                let all = review.accepted[file.change].iter().all(|a| *a);
                let mut toggle_all = all;
                let label = if file.is_new {
                    format!("{} (new file)", shown.display())
                } else {
                    shown.display().to_string()
                };
                if ui
                    .checkbox(&mut toggle_all, RichText::new(label).strong())
                    .changed()
                {
                    for a in &mut review.accepted[file.change] {
                        *a = toggle_all;
                    }
                }
                for edit in &file.edits {
                    ui.horizontal_top(|ui| {
                        ui.add_space(crate::style::spacing(ui.ctx()).xl);
                        ui.checkbox(&mut review.accepted[file.change][edit.edit], "");
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("line {}", edit.line + 1))
                                    .small()
                                    .weak(),
                            );
                            for line in edit.before.lines() {
                                ui.label(
                                    RichText::new(format!("- {line}"))
                                        .monospace()
                                        .color(removed),
                                );
                            }
                            for line in edit.after.lines() {
                                ui.label(
                                    RichText::new(format!("+ {line}")).monospace().color(added),
                                );
                            }
                        });
                    });
                }
                ui.separator();
            }
        });
    ui.horizontal(|ui| {
        let any = review.accepted.iter().flatten().any(|a| *a);
        if ui
            .add_enabled(any, egui::Button::new("Apply selected"))
            .clicked()
        {
            action = Some(ReviewAction::Apply);
        }
        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            action = Some(ReviewAction::Cancel);
        }
    });
    action
}

/// Parse `line` or `line:column` (one-based).
pub fn parse_line_column(input: &str) -> Option<(usize, Option<usize>)> {
    let mut parts = input.trim().splitn(2, ':');
    let line = parts
        .next()?
        .trim()
        .parse()
        .ok()
        .filter(|l: &usize| *l > 0)?;
    let column = match parts.next() {
        Some(c) => Some(c.trim().parse().ok().filter(|c: &usize| *c > 0)?),
        None => None,
    };
    Some((line, column))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_column_parsing() {
        assert_eq!(parse_line_column("12"), Some((12, None)));
        assert_eq!(parse_line_column(" 3:7 "), Some((3, Some(7))));
        for bad in ["", "0", "x", "3:", "3:0", "-1"] {
            assert_eq!(parse_line_column(bad), None, "{bad}");
        }
    }
}
