//! The comparison tab (NF-019): two sides of a file that version control
//! compares, side by side or in one column, in the editor area. The core
//! reads both sides and computes the diff; `model::diff` aligns the rows
//! and turns the chosen rows into the lines a provider action applies
//! (Git: stage or unstage these lines). Both columns are editor-view text
//! views (the text is the person's), scrolled together.

use std::collections::HashMap;
use std::path::Path;

use eframe::egui;
use ide_core::vcs::diff::{ComparisonState, ComparisonView};
use ide_editor_view::{Pos, Sel, View};
use ide_workbench::model::diff::{self as model, Colours, Column, DiffSource, Layout, Page, Row};
use ide_workbench::model::shell::TabKey;

use super::{AxiomApp, Notice};
use crate::labels::Labels;
use crate::present::DIFF_SLOT;
use crate::text_view;

/// Lines of context kept above a change the person moves to.
const SCROLL_CONTEXT: usize = 3;

/// What the comparison tabs keep in the app, by the core's comparison id.
#[derive(Default)]
pub(super) struct DiffTabs {
    pub pages: model::Pages,
    shown: HashMap<u64, Shown>,
    /// Whether a comparison already drew its right column in the diff
    /// slot this frame (a second side-by-side comparison on screen shows
    /// one column instead of sharing the surface).
    slot_taken: u64,
}

/// What a comparison shows now, rebuilt when the core's sides change.
struct Shown {
    key: ShownKey,
    rows: Vec<Row>,
    cut: bool,
    columns: Vec<(DiffSource, View)>,
    /// The column the person last chose lines in.
    active: usize,
    /// The selections of each column last frame (to see which changed).
    last: Vec<Vec<Sel>>,
    /// The top line both columns showed after the last frame.
    top: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct ShownKey {
    left: String,
    right: String,
    hunks: usize,
    layout: Layout,
    colours: [[u8; 4]; 4],
    one_column: bool,
}

/// What the header asks for.
enum Act {
    Layout(Layout),
    Switch(usize),
    Next(bool),
    Apply { action: String, partial: bool },
    Refresh,
    OpenFile,
}

fn tint(c: [u8; 4], alpha: u8) -> [u8; 4] {
    [c[0], c[1], c[2], alpha]
}

/// Lines a selection covers, and whether it is only a caret. A selection
/// that ends at the start of a line does not take that line.
fn chosen(sels: &[Sel]) -> Vec<(std::ops::Range<usize>, bool)> {
    sels.iter()
        .map(|s| {
            let (a, b) = if (s.anchor.line, s.anchor.byte) <= (s.head.line, s.head.byte) {
                (s.anchor, s.head)
            } else {
                (s.head, s.anchor)
            };
            if a == b {
                return (a.line..a.line + 1, true);
            }
            let end = if b.byte == 0 && b.line > a.line {
                b.line
            } else {
                b.line + 1
            };
            (a.line..end, false)
        })
        .collect()
}

/// Paint `text` (the person's: a path, a revision label) with the editor
/// view's layout, as one accessible label.
fn user_text(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    text: &str,
    color: egui::Color32,
) -> egui::Response {
    let room = ui.available_width().max(0.0);
    let laid = labels.lay(ui.ctx(), text, color, room);
    let size = Labels::size(ui.ctx(), &laid);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    labels.paint(ui.painter(), rect.min, &laid);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    response
}

impl AxiomApp {
    /// Open a comparison of `path` in the active editor group: the
    /// provider's comparison `choice`, or with `None` the first one that
    /// shows a change.
    pub(super) fn open_comparison(&mut self, path: &Path, choice: Option<usize>) {
        let Some(offer) = self.ide.vcs_file_offer(path) else {
            self.notify(Notice::Info(
                "No version control comparison for this file".into(),
            ));
            return;
        };
        let choices = model::choices(&offer);
        let chosen = choice.unwrap_or(0);
        let Some(c) = choices.get(chosen).cloned() else {
            self.notify(Notice::Info(
                "No version control comparison for this file".into(),
            ));
            return;
        };
        match self.ide.vcs_compare_named(
            path,
            offer.old_path.clone(),
            c.left.clone(),
            c.right.clone(),
        ) {
            Ok(id) => {
                let page = Page::new(path.to_path_buf(), choices, chosen, choice.is_none());
                self.diff_tabs.pages.insert(id, page);
                self.shell.open(TabKey::Comparison(id));
            }
            Err(e) => self.notify(Notice::Warning(format!("Could not compare: {e}"))),
        }
    }

    /// Show comparison `to` of the same file in place of `id`.
    fn switch_comparison(&mut self, id: u64, to: usize, auto: bool) {
        let Some(mut page) = self.diff_tabs.pages.forget(id) else {
            return;
        };
        self.diff_tabs.shown.remove(&id);
        self.ide.vcs_close_comparison(id);
        let Some(c) = page.choices.get(to).cloned() else {
            return;
        };
        let old_path = self.ide.vcs_file_offer(&page.path).and_then(|o| o.old_path);
        match self
            .ide
            .vcs_compare_named(&page.path, old_path, c.left, c.right)
        {
            Ok(new) => {
                page.chosen = to;
                page.auto = auto;
                page.notice = None;
                self.diff_tabs.pages.insert(new, page);
                self.shell
                    .groups
                    .replace(&TabKey::Comparison(id), TabKey::Comparison(new));
            }
            Err(e) => {
                self.shell.groups.forget(&TabKey::Comparison(id));
                self.notify(Notice::Warning(format!("Could not compare: {e}")));
            }
        }
    }

    /// Close the tab of comparison `id` in `group`; the core forgets the
    /// comparison when no group shows it.
    pub(super) fn close_comparison_tab(&mut self, group: usize, id: u64) {
        let still_open = self.shell.close_tab(group, TabKey::Comparison(id), None);
        if !still_open {
            self.diff_tabs.pages.forget(id);
            self.diff_tabs.shown.remove(&id);
            self.ide.vcs_close_comparison(id);
        }
    }

    /// A comparison tab's name and hover text.
    pub(super) fn comparison_tab_info(&self, id: u64) -> Option<(String, String)> {
        let page = self.diff_tabs.pages.get(id)?;
        let label = page.choice().map(|c| c.label.clone()).unwrap_or_default();
        Some((page.title(), format!("{} ({label})", page.path.display())))
    }

    /// Start of a frame: the diff slot is free again.
    pub(super) fn diff_frame_start(&mut self) {
        self.diff_tabs.slot_taken = 0;
    }

    /// The tab of comparison `id` in editor group `pane`.
    pub(super) fn comparison_pane(&mut self, ui: &mut egui::Ui, id: u64, pane: usize) {
        let t = crate::style::tokens(ui.ctx());
        let c = crate::style::colors(ui.ctx());
        let Some(page) = self.diff_tabs.pages.get(id).cloned() else {
            ui.label("This comparison is no longer open.");
            return;
        };
        let state = self.ide.vcs_comparison(id).cloned();
        if let Some(state) = &state
            && let Some(next) = page.next_when_empty(state)
        {
            self.switch_comparison(id, next, true);
            ui.ctx().request_repaint();
            return;
        }
        let view = match &state {
            Some(ComparisonState::Ready(v)) => Some(v.as_ref().clone()),
            _ => None,
        };
        let mut act = None;

        // Header: the file, the comparison, the layout, the actions.
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(
                t.spacing.m as i8,
                t.spacing.s as i8,
            ))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    user_text(ui, &mut self.labels, &page.title(), c.strong);
                    if page.choices.len() > 1 {
                        let current = page
                            .choice()
                            .map(|c| model::short_label(&c.label).to_owned())
                            .unwrap_or_default();
                        egui::ComboBox::from_id_salt(("diff-choice", pane))
                            .selected_text(current)
                            .show_ui(ui, |ui| {
                                for (i, choice) in page.choices.iter().enumerate() {
                                    if ui
                                        .selectable_label(
                                            i == page.chosen,
                                            model::short_label(&choice.label),
                                        )
                                        .clicked()
                                        && i != page.chosen
                                    {
                                        act = Some(Act::Switch(i));
                                    }
                                }
                            });
                    }
                    let comparable = view.as_ref().is_some_and(|v| v.diff.is_some());
                    if comparable {
                        if ui
                            .button("Previous Change")
                            .on_hover_text("Move to the previous change")
                            .clicked()
                        {
                            act = Some(Act::Next(false));
                        }
                        if ui
                            .button("Next Change")
                            .on_hover_text("Move to the next change")
                            .clicked()
                        {
                            act = Some(Act::Next(true));
                        }
                        let (label, other) = match page.layout {
                            Layout::SideBySide => ("Unified", Layout::Unified),
                            Layout::Unified => ("Side by Side", Layout::SideBySide),
                        };
                        if ui.button(label).clicked() {
                            act = Some(Act::Layout(other));
                        }
                    }
                    if ui
                        .button("Refresh")
                        .on_hover_text("Read both sides again")
                        .clicked()
                    {
                        act = Some(Act::Refresh);
                    }
                    if ui.button("Open File").clicked() {
                        act = Some(Act::OpenFile);
                    }
                });
                if let Some(v) = &view {
                    ui.horizontal_wrapped(|ui| {
                        let exact = v.diff.as_ref().is_some_and(|d| d.exact);
                        for a in &v.actions {
                            if a.partial && exact && !v.unsaved {
                                let name = format!("{} Selection", a.label);
                                if ui
                                    .button(&name)
                                    .on_hover_text(format!(
                                        "{} the change at the cursor, or the selected lines",
                                        a.label
                                    ))
                                    .clicked()
                                {
                                    act = Some(Act::Apply {
                                        action: a.id.clone(),
                                        partial: true,
                                    });
                                }
                            }
                            if ui.button(format!("{} File", a.label)).clicked() {
                                act = Some(Act::Apply {
                                    action: a.id.clone(),
                                    partial: false,
                                });
                            }
                        }
                    });
                    let same = v.diff.as_ref().is_some_and(|d| d.hunks.is_empty())
                        && v.left.token == v.right.token;
                    let mut lines = vec![format!(
                        "Left: {}. Right: {}.{}",
                        v.left.label,
                        v.right.label,
                        if same { " They are the same." } else { "" }
                    )];
                    lines.extend(model::side_summary(&v.left));
                    lines.extend(model::side_summary(&v.right));
                    lines.extend(model::notes(v));
                    if v.unsaved && !v.actions.is_empty() {
                        lines.push("Save the file to stage or unstage parts of it.".into());
                    }
                    for line in &lines {
                        user_text(ui, &mut self.labels, line, c.muted);
                    }
                }
                if let Some(n) = &page.notice {
                    ui.label(egui::RichText::new(n).color(c.warning));
                }
            });
        ui.separator();

        match &state {
            None => {
                ui.label("This comparison is no longer open.");
            }
            Some(ComparisonState::Loading) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading both sides…");
                });
            }
            Some(ComparisonState::Failed(why)) => {
                ui.label(egui::RichText::new(why).color(c.error));
            }
            Some(ComparisonState::Ready(_)) => {
                if let Some(v) = &view {
                    if v.diff.is_some() {
                        self.comparison_columns(ui, id, pane, v, page.layout);
                    } else {
                        ui.label(
                            egui::RichText::new("Nothing to compare line by line.").color(c.muted),
                        );
                    }
                }
            }
        }

        if let Some(act) = act {
            self.comparison_act(id, act, view.as_ref());
        }
    }

    fn comparison_act(&mut self, id: u64, act: Act, view: Option<&ComparisonView>) {
        match act {
            Act::Layout(layout) => {
                if let Some(p) = self.diff_tabs.pages.get_mut(id) {
                    p.layout = layout;
                }
            }
            Act::Switch(to) => self.switch_comparison(id, to, false),
            Act::Next(forward) => {
                if let Some(shown) = self.diff_tabs.shown.get_mut(&id) {
                    let active = shown.active.min(shown.columns.len().saturating_sub(1));
                    let from = shown.columns[active].1.selections()[0].head.line;
                    if let Some(row) = model::next_change(&shown.rows, from, forward) {
                        let caret = Sel::new(Pos::new(row, 0), Pos::new(row, 0));
                        for (_, v) in &mut shown.columns {
                            v.set_selections(vec![caret]);
                            v.scroll_to_line(row.saturating_sub(SCROLL_CONTEXT));
                        }
                        shown.top = row.saturating_sub(SCROLL_CONTEXT);
                        shown.last = shown
                            .columns
                            .iter()
                            .map(|(_, v)| v.selections().to_vec())
                            .collect();
                    }
                }
            }
            Act::Apply { action, partial } => {
                let Some(v) = view else {
                    return;
                };
                let selection = if partial {
                    let Some(shown) = self.diff_tabs.shown.get(&id) else {
                        return;
                    };
                    let active = shown.active.min(shown.columns.len().saturating_sub(1));
                    let sels = shown.columns[active].1.selections();
                    let hunks = v.diff.as_ref().map(|d| d.hunks.as_slice()).unwrap_or(&[]);
                    match model::selection_of_rows(hunks, &shown.rows, &chosen(sels)) {
                        Some(s) => Some(s),
                        None => {
                            if let Some(p) = self.diff_tabs.pages.get_mut(id) {
                                p.notice = Some(
                                    "Put the cursor on a change, or select lines of changes, first."
                                        .into(),
                                );
                            }
                            return;
                        }
                    }
                } else {
                    None
                };
                if let Some(p) = self.diff_tabs.pages.get_mut(id) {
                    p.notice = None;
                }
                let comparison = selection.as_ref().map(|_| id);
                if let Err(e) = self
                    .ide
                    .vcs_apply_change(&v.path, &action, comparison, selection)
                {
                    self.notify(Notice::Warning(e));
                }
            }
            Act::Refresh => self.ide.vcs_reread_comparison(id),
            Act::OpenFile => {
                if let Some(p) = self.diff_tabs.pages.get(id) {
                    let path = p.path.clone();
                    self.open_file(&path);
                }
            }
        }
    }

    /// The rows of a ready comparison: two columns scrolled together, or
    /// one.
    fn comparison_columns(
        &mut self,
        ui: &mut egui::Ui,
        id: u64,
        pane: usize,
        v: &ComparisonView,
        layout: Layout,
    ) {
        let c = crate::style::colors(ui.ctx());
        let theme = ide_workbench::model::tokens::editor_theme(self.ide.theme());
        let green = crate::style::tokens(ui.ctx())
            .palette
            .tone(ide_core::languages::IconTone::Green);
        let colours = Colours {
            removed: tint(theme.error.0, 0x38),
            added: tint(green.0, 0x38),
            empty: tint(c.muted.to_srgba_unmultiplied(), 0x14),
            number: theme.gutter_foreground.0,
        };
        // A second side-by-side comparison on screen shows one column:
        // the diff surface is already in use this frame.
        let one_column = layout == Layout::Unified
            || (self.diff_tabs.slot_taken != 0 && self.diff_tabs.slot_taken != id + 1);
        let key = ShownKey {
            left: v.left.token.clone(),
            right: v.right.token.clone(),
            hunks: v.diff.as_ref().map_or(0, |d| d.hunks.len()),
            layout,
            colours: [
                colours.removed,
                colours.added,
                colours.empty,
                colours.number,
            ],
            one_column,
        };
        let stale = self.diff_tabs.shown.get(&id).is_none_or(|s| s.key != key);
        if stale {
            let diff = v.diff.as_ref().expect("checked by the caller");
            let (rows, cut) = if one_column {
                model::unified(diff)
            } else {
                model::side_by_side(diff)
            };
            let columns_of: &[Column] = if one_column {
                &[Column::Both]
            } else {
                &[Column::Left, Column::Right]
            };
            let revision = self.diff_tabs.shown.get(&id).map_or(1, |s| {
                s.columns
                    .first()
                    .map_or(1, |(src, _)| ide_editor_view::Source::revision(src) + 1)
            });
            let old_top = self.diff_tabs.shown.get(&id).map_or(0, |s| s.top);
            let columns: Vec<(DiffSource, View)> = columns_of
                .iter()
                .map(|col| {
                    let mut view = text_view::new_view();
                    view.scroll_to_line(old_top.min(rows.len().saturating_sub(1)));
                    (DiffSource::new(v, &rows, *col, colours, revision), view)
                })
                .collect();
            let last = columns
                .iter()
                .map(|(_, v)| v.selections().to_vec())
                .collect();
            self.diff_tabs.shown.insert(
                id,
                Shown {
                    key,
                    rows,
                    cut,
                    columns,
                    active: 0,
                    last,
                    top: old_top,
                },
            );
        }
        if !one_column {
            self.diff_tabs.slot_taken = id + 1;
        }
        let ppp = ui.ctx().pixels_per_point();
        let font_size = self.ide.settings().font_size;
        self.editor.prepare(ppp, font_size, &theme);
        let shown = self.diff_tabs.shown.get_mut(&id).expect("inserted above");
        if shown.cut {
            ui.label(
                egui::RichText::new("The comparison is too long to show in full.").color(c.warning),
            );
        }
        let rect = ui.available_rect_before_wrap();
        let t = crate::style::tokens(ui.ctx());
        let n = shown.columns.len();
        let gap = t.shape.border;
        let width = ((rect.width() - gap * (n as f32 - 1.0)) / n as f32).max(0.0);
        let name = Path::new(&v.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for (i, (src, view)) in shown.columns.iter_mut().enumerate() {
            let min = egui::pos2(rect.min.x + i as f32 * (width + gap), rect.min.y);
            let col = egui::Rect::from_min_size(min, egui::vec2(width, rect.height()));
            if i > 0 {
                ui.painter().vline(
                    col.min.x - gap / 2.0,
                    rect.y_range(),
                    egui::Stroke::new(gap, c.border),
                );
            }
            let mut col_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(col)
                    .id_salt(("diff-column", pane, i))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            let label = match (n, i) {
                (1, _) => format!("Comparison: {name}"),
                (_, 0) => format!("Comparison left: {name}, {}", v.left.label),
                _ => format!("Comparison right: {name}, {}", v.right.label),
            };
            let slot = if i == 0 { pane } else { DIFF_SLOT };
            let line_text = |l: usize| src.line(l).to_owned();
            let mut follow = false;
            let _ = text_view::show(
                &mut col_ui,
                &mut self.editor,
                view,
                src,
                &line_text,
                &label,
                slot,
                &mut follow,
            );
        }
        // The column the person chose lines in last.
        for (i, (_, view)) in shown.columns.iter().enumerate() {
            if shown.last.get(i).map(Vec::as_slice) != Some(view.selections()) {
                shown.active = i;
            }
        }
        shown.last = shown
            .columns
            .iter()
            .map(|(_, v)| v.selections().to_vec())
            .collect();
        // Scrolling one column scrolls the other to the same row.
        if shown.columns.len() == 2 {
            let tops = [shown.columns[0].1.top_line(), shown.columns[1].1.top_line()];
            let moved = if tops[0] != shown.top {
                Some(tops[0])
            } else if tops[1] != shown.top {
                Some(tops[1])
            } else {
                None
            };
            if let Some(top) = moved {
                for (_, v) in &mut shown.columns {
                    if v.top_line() != top {
                        v.scroll_to_line(top);
                    }
                }
                shown.top = top;
                ui.ctx().request_repaint();
            }
        } else if let Some((_, v)) = shown.columns.first() {
            shown.top = v.top_line();
        }
    }
}
