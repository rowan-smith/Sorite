//! Editor workflows: find bar, find in files, keyboard-driven pickers
//! (command palette, quick open, recovery) and the change review dialog.
//!
//! These are presentation only: every action calls the core, which owns
//! searching, edits and file operations.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Key, RichText};
use ide_core::search::{SearchQuery, SearchState};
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

    fn options(&mut self, ui: &mut egui::Ui) {
        ui.toggle_value(&mut self.case_sensitive, "Aa")
            .on_hover_text("Match case");
        ui.toggle_value(&mut self.whole_word, "W")
            .on_hover_text("Whole word");
        ui.toggle_value(&mut self.regex, ".*")
            .on_hover_text("Regular expression");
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
    let mut action = None;
    bar.fields_ids.clear();
    egui::Frame::new()
        .inner_margin(crate::style::margin_small(ui.ctx()))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let response = named(
                    ui.add(
                        egui::TextEdit::singleline(&mut bar.fields.pattern)
                            .hint_text("Find")
                            .desired_width(crate::style::sizes(ui.ctx()).field),
                    ),
                    "Find",
                );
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
                bar.fields.options(ui);
                match status {
                    Ok(s) if s.count == 0 && !bar.fields.pattern.is_empty() => {
                        ui.label(RichText::new("No results").weak());
                    }
                    Ok(FindStatus {
                        count,
                        current: Some(i),
                    }) => {
                        ui.label(RichText::new(format!("{} of {count}", i + 1)).weak());
                    }
                    Ok(s) if s.count > 0 => {
                        ui.label(RichText::new(format!("{} found", s.count)).weak());
                    }
                    Err(err) if !bar.fields.pattern.is_empty() => {
                        ui.label(RichText::new(err).color(ui.visuals().warn_fg_color));
                    }
                    _ => {}
                }
                if ui
                    .button("Prev")
                    .on_hover_text("Previous (Shift+Enter)")
                    .clicked()
                {
                    action = Some(FindAction::Previous);
                }
                if ui.button("Next").on_hover_text("Next (Enter)").clicked() {
                    action = Some(FindAction::Next);
                }
                ui.toggle_value(&mut bar.replace, "Replace");
                if ui.button("×").on_hover_text("Close (Escape)").clicked() {
                    action = Some(FindAction::Close);
                }
            });
            if bar.replace {
                ui.horizontal(|ui| {
                    let field = named(
                        ui.add(
                            egui::TextEdit::singleline(&mut bar.fields.replacement)
                                .hint_text("Replace with")
                                .desired_width(crate::style::sizes(ui.ctx()).field),
                        ),
                        "Replace with",
                    );
                    bar.fields_ids.push(field.id);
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

#[derive(Debug, Default)]
pub struct SearchPanel {
    pub fields: QueryFields,
    pub focus: bool,
}

pub enum SearchAction {
    Run,
    Cancel,
    Open {
        path: PathBuf,
        line: usize,
        column: usize,
    },
    /// Review replacing every result.
    ReplaceAll,
    Close,
}

pub fn search_panel(
    ui: &mut egui::Ui,
    panel: &mut SearchPanel,
    state: &SearchState,
    root: &Path,
) -> Option<SearchAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.strong("Find in Files");
        if ui.small_button("×").on_hover_text("Close").clicked() {
            action = Some(SearchAction::Close);
        }
    });
    let response = named(
        ui.add(
            egui::TextEdit::singleline(&mut panel.fields.pattern)
                .hint_text("Search")
                .desired_width(f32::INFINITY),
        ),
        "Search in files",
    );
    if std::mem::take(&mut panel.focus) {
        response.request_focus();
    }
    if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        action = Some(SearchAction::Run);
    }
    named(
        ui.add(
            egui::TextEdit::singleline(&mut panel.fields.replacement)
                .hint_text("Replace with")
                .desired_width(f32::INFINITY),
        ),
        "Replace with",
    );
    ui.horizontal(|ui| {
        panel.fields.options(ui);
        if ui.button("Search").clicked() {
            action = Some(SearchAction::Run);
        }
    });
    match state {
        SearchState::Idle => {}
        SearchState::Running => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Searching…");
                if ui.button("Stop").clicked() {
                    action = Some(SearchAction::Cancel);
                }
            });
        }
        SearchState::Failed(message) => {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        SearchState::Done(results) => {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{} results in {} files searched",
                    results.hits.len(),
                    results.files_searched
                ));
                if !results.hits.is_empty() && ui.button("Replace All…").clicked() {
                    action = Some(SearchAction::ReplaceAll);
                }
            });
            if let Some(reason) = &results.truncated {
                ui.label(
                    RichText::new(format!("Incomplete: {reason}"))
                        .small()
                        .weak(),
                );
            }
            let row =
                ui.text_style_height(&egui::TextStyle::Body) + crate::style::spacing(ui.ctx()).s;
            egui::ScrollArea::vertical()
                .id_salt("search-results")
                .auto_shrink(false)
                .show_rows(ui, row, results.hits.len(), |ui, range| {
                    for hit in &results.hits[range] {
                        let shown = hit.path.strip_prefix(root).unwrap_or(&hit.path);
                        let text = format!(
                            "{}:{}  {}",
                            shown.display(),
                            hit.line + 1,
                            hit.preview.trim()
                        );
                        if ui.selectable_label(false, text).clicked() {
                            action = Some(SearchAction::Open {
                                path: hit.path.clone(),
                                line: hit.line + 1,
                                column: hit.columns.start + 1,
                            });
                        }
                    }
                });
        }
    }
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
