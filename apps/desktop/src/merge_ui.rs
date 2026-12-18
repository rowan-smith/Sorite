//! The three-way merge pane (NF-019): for a conflicted file with an open
//! merge session, the provider-labelled sides (ours, base, theirs) sit
//! above the file's own editor, which is the editable result. The core
//! owns the session, the conflict blocks of the result and every edit
//! (take a side, merge automatically, mark resolved), so undo, unsaved
//! changes and the staleness checks are the editor's and the provider's.
//! `model::merge` words the bar and marks the current block's side lines;
//! text from the repository is laid out by the editor view.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::documents::DocumentId;
use ide_core::vcs::merge::{MergeState, MergeView};
use ide_editor_view::{Pos, View};
use ide_vcs::merge::{Role as SideRole, Take};
use ide_workbench::model::merge::{self as model, SideSource};

use super::{Notice, SoriteApp};
use crate::labels::Labels;
use crate::present::MERGE_SLOT;
use crate::text_view;

/// Share of the pane the sides take above the result.
const SIDES_SHARE: f32 = 0.45; // not a size: a share

/// What the merge panes keep in the app, by file.
#[derive(Default)]
pub(super) struct MergePanes {
    /// The core's view of each open merge, read again when it changes.
    cache: HashMap<PathBuf, Cached>,
    /// The sides' sources and views, made again when the sides change.
    sides: HashMap<PathBuf, Sides>,
    /// The sides' surfaces are taken this frame (one merge at a time).
    slots_taken: bool,
}

struct Cached {
    state: MergeState,
    /// Bumped when the sides were read again.
    generation: u64,
    /// The result's revision the blocks were read from.
    revision: Option<u64>,
}

struct Sides {
    generation: u64,
    views: Vec<(SideRole, Option<(SideSource, View)>)>,
}

/// What the bar asks for.
enum Act {
    Step(bool),
    Take(usize, Take),
    Automatic,
    Resolve,
    Close,
}

/// Paint `text` (the person's: a path, a branch) with the editor view's
/// layout, as one accessible label.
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
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    response
}

impl SoriteApp {
    /// The conflict blocks of the shown merge, once it has loaded.
    #[cfg(test)]
    pub(super) fn merge_ready_blocks(&self) -> Option<usize> {
        self.merge_panes
            .cache
            .values()
            .find_map(|c| match &c.state {
                MergeState::Ready(v) => Some(v.blocks.len()),
                _ => None,
            })
    }

    /// Start of a frame: merges the core changed are read again.
    pub(super) fn merge_frame_start(&mut self) {
        self.merge_panes.slots_taken = false;
        for path in self.ide.vcs_take_merge_changes() {
            if let Some(c) = self.merge_panes.cache.get_mut(&path) {
                c.revision = None;
                c.generation += 1;
            }
        }
        let open = self.ide.vcs_merges();
        self.merge_panes.cache.retain(|p, _| open.contains(p));
        self.merge_panes.sides.retain(|p, _| open.contains(p));
    }

    /// Open `path` with its merge pane.
    pub(super) fn open_merge(&mut self, path: &Path) {
        self.open_file(path);
        if let Err(e) = self.ide.vcs_open_merge(path) {
            self.notify(Notice::Warning(format!("Could not open the merge: {e}")));
        }
    }

    /// The open merge of `doc`'s file, read again when it changed.
    fn merge_of(&mut self, doc: DocumentId) -> Option<(PathBuf, MergeState)> {
        let d = self.ide.document(doc)?;
        let path = d.path.clone();
        let revision = d.revision().0;
        if !self.ide.vcs_merges().contains(&path) {
            return None;
        }
        let stale = self
            .merge_panes
            .cache
            .get(&path)
            .is_none_or(|c| c.revision != Some(revision));
        if stale {
            let state = self.ide.vcs_merge(&path)?;
            let generation = self
                .merge_panes
                .cache
                .get(&path)
                .map_or(1, |c| c.generation);
            // Sides arrive once: a new state from Loading is a new generation.
            let generation = match (&state, self.merge_panes.cache.get(&path)) {
                (MergeState::Ready(_), Some(c)) if !matches!(c.state, MergeState::Ready(_)) => {
                    generation + 1
                }
                _ => generation,
            };
            self.merge_panes.cache.insert(
                path.clone(),
                Cached {
                    state,
                    generation,
                    revision: Some(revision),
                },
            );
        }
        let state = self.merge_panes.cache.get(&path)?.state.clone();
        Some((path, state))
    }

    /// The caret's line in `doc`.
    fn caret_line(&self, doc: DocumentId) -> usize {
        self.ide
            .document(doc)
            .map_or(0, |d| d.text.char_to_line(d.selection.head))
    }

    /// `vcs.nextConflict` / `vcs.previousConflict` in the active document.
    pub(super) fn step_conflict(&mut self, forward: bool) {
        let Some(doc) = self.active() else {
            return;
        };
        match self.merge_of(doc) {
            Some((_, MergeState::Ready(view))) => self.go_to_block(doc, &view, forward),
            _ => self.notify(Notice::Info(
                "Open the file in the merge editor to move between its conflicts.".into(),
            )),
        }
    }

    fn go_to_block(&mut self, doc: DocumentId, view: &MergeView, forward: bool) {
        let line = self.caret_line(doc);
        let Some(i) = model::step_block(&view.blocks, line, forward) else {
            return;
        };
        let start = view.blocks[i].lines.start;
        let Some(d) = self.ide.document(doc) else {
            return;
        };
        let at = d
            .text
            .line_to_char(start.min(d.text.len_lines().saturating_sub(1)));
        self.ide
            .set_selection(doc, ide_core::text::Selection::caret(at));
        let v = self.views.entry(doc).or_default();
        v.scroll_to_caret = true;
    }

    /// Draw the merge pane of `doc` (when its file has an open merge) at
    /// the top of `rect` in editor group `pane`; returns the rest of `rect`
    /// for the result's editor.
    pub(super) fn merge_area(
        &mut self,
        ui: &mut egui::Ui,
        doc: DocumentId,
        pane: usize,
        rect: egui::Rect,
    ) -> egui::Rect {
        let Some((path, state)) = self.merge_of(doc) else {
            return rect;
        };
        let t = crate::style::tokens(ui.ctx());
        let c = crate::style::colors(ui.ctx());
        let mut top_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .id_salt(("merge-pane", pane))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let mut act = None;
        let ready = match &state {
            MergeState::Loading => {
                top_ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading the sides of the conflict…");
                });
                None
            }
            MergeState::Failed(e) => {
                let text = format!("Could not read the conflict: {e}");
                user_text(&mut top_ui, &mut self.labels, &text, c.warning);
                if top_ui.button("Close Merge").clicked() {
                    act = Some(Act::Close);
                }
                None
            }
            MergeState::Ready(view) => Some(view.clone()),
        };
        if let Some(view) = &ready {
            let line = self.caret_line(doc);
            let current = model::current_block(&view.blocks, line);
            let dirty = self.ide.document(doc).is_some_and(|d| d.is_dirty());
            let blocker = model::resolve_blocker(view, dirty);
            let has_base = current
                .and_then(|i| view.blocks.get(i))
                .is_some_and(|b| b.has_base);
            egui::Frame::new()
                .fill(c.panel)
                .inner_margin(egui::Margin::symmetric(
                    t.spacing.m as i8,
                    t.spacing.s as i8,
                ))
                .show(&mut top_ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    user_text(ui, &mut self.labels, &model::title(view), c.strong);
                    ui.horizontal_wrapped(|ui| {
                        let counter = ui.label(model::block_counter(view, current));
                        counter.widget_info(|| {
                            WidgetInfo::labeled(
                                Role::Status,
                                true,
                                model::block_counter(view, current),
                            )
                        });
                        let some = !view.blocks.is_empty();
                        if ui
                            .add_enabled(some, egui::Button::new("Previous Conflict"))
                            .clicked()
                        {
                            act = Some(Act::Step(false));
                        }
                        if ui
                            .add_enabled(some, egui::Button::new("Next Conflict"))
                            .clicked()
                        {
                            act = Some(Act::Step(true));
                        }
                        ui.separator();
                        for (label, take) in [
                            ("Accept Ours", Take::Ours),
                            ("Accept Theirs", Take::Theirs),
                            ("Accept Both", Take::Both),
                        ] {
                            if ui
                                .add_enabled(current.is_some(), egui::Button::new(label))
                                .clicked()
                                && let Some(i) = current
                            {
                                act = Some(Act::Take(i, take));
                            }
                        }
                        if has_base
                            && ui.button("Accept Base").clicked()
                            && let Some(i) = current
                        {
                            act = Some(Act::Take(i, Take::Base));
                        }
                        ui.separator();
                        if view.automatic.is_some()
                            && ui
                                .button("Merge Automatically")
                                .on_hover_text(
                                    "Replace the result with the automatic merge (undoable)",
                                )
                                .clicked()
                        {
                            act = Some(Act::Automatic);
                        }
                        let resolve = ui
                            .add_enabled(blocker.is_none(), egui::Button::new("Mark Resolved"))
                            .on_hover_text("Record the saved result as resolved")
                            .on_disabled_hover_text(blocker.clone().unwrap_or_default());
                        if resolve.clicked() {
                            act = Some(Act::Resolve);
                        }
                        if ui.button("Close Merge").clicked() {
                            act = Some(Act::Close);
                        }
                    });
                    if let Some(b) = &blocker {
                        ui.label(egui::RichText::new(b).color(c.muted));
                    }
                });
            let bar_bottom = top_ui.min_rect().max.y;
            let sides_rect = egui::Rect::from_min_max(
                egui::pos2(rect.min.x, bar_bottom),
                egui::pos2(
                    rect.max.x,
                    (rect.min.y + rect.height() * SIDES_SHARE).max(bar_bottom),
                ),
            );
            self.merge_sides(ui, &path, view, current, sides_rect);
            let split = sides_rect.max.y + t.shape.border;
            ui.painter().hline(
                rect.x_range(),
                sides_rect.max.y,
                egui::Stroke::new(t.shape.border, c.border),
            );
            self.merge_act(doc, &path, view, act);
            return egui::Rect::from_min_max(egui::pos2(rect.min.x, split), rect.max);
        }
        if let Some(Act::Close) = act {
            self.ide.vcs_close_merge(&path);
        }
        let used = top_ui.min_rect().max.y + t.spacing.s;
        egui::Rect::from_min_max(egui::pos2(rect.min.x, used.min(rect.max.y)), rect.max)
    }

    fn merge_act(&mut self, doc: DocumentId, path: &Path, view: &MergeView, act: Option<Act>) {
        let result = match act {
            None => return,
            Some(Act::Step(forward)) => {
                self.go_to_block(doc, view, forward);
                Ok(())
            }
            Some(Act::Take(block, take)) => {
                self.ide.vcs_merge_take(path, block, take, view.revision)
            }
            Some(Act::Automatic) => self.ide.vcs_merge_reset(path),
            Some(Act::Resolve) => self.ide.vcs_merge_resolve(path),
            Some(Act::Close) => {
                self.ide.vcs_close_merge(path);
                Ok(())
            }
        };
        if let Err(e) = result {
            self.notify(Notice::Warning(e));
        }
    }

    /// The sides, read-only, with the current block's lines marked and
    /// in view.
    fn merge_sides(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        view: &MergeView,
        current: Option<usize>,
        rect: egui::Rect,
    ) {
        let t = crate::style::tokens(ui.ctx());
        let c = crate::style::colors(ui.ctx());
        if self.merge_panes.slots_taken {
            let mut note = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            note.label(
                egui::RichText::new("The sides are shown in one editor group at a time.")
                    .color(c.muted),
            );
            return;
        }
        self.merge_panes.slots_taken = true;
        let generation = self.merge_panes.cache.get(path).map_or(0, |c| c.generation);
        let theme = ide_workbench::model::tokens::editor_theme(self.ide.theme());
        let stale = self
            .merge_panes
            .sides
            .get(path)
            .is_none_or(|s| s.generation != generation);
        if stale {
            let number = theme.gutter_foreground.0;
            let accent = c.accent.to_srgba_unmultiplied();
            let mark = [accent[0], accent[1], accent[2], 0x30];
            let views = model::shown_sides(view)
                .into_iter()
                .map(|s| {
                    let shown = s.text.as_ref().map(|text| {
                        (
                            SideSource::new(text, number, mark, generation * 1_000_000),
                            text_view::new_view(),
                        )
                    });
                    (s.role, shown)
                })
                .collect();
            self.merge_panes
                .sides
                .insert(path.to_path_buf(), Sides { generation, views });
        }
        let ppp = ui.ctx().pixels_per_point();
        let font_size = self.ide.settings().font_size;
        self.editor.prepare(ppp, font_size, &theme);
        let sides = model::shown_sides(view);
        let n = sides.len().max(1);
        let gap = t.shape.border;
        let width = ((rect.width() - gap * (n as f32 - 1.0)) / n as f32).max(0.0);
        let entry = self.merge_panes.sides.get_mut(path).expect("made above");
        for (i, side) in sides.iter().enumerate() {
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
                    .max_rect(col.shrink2(egui::vec2(t.spacing.xs, 0.0)))
                    .id_salt(("merge-side", i))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            col_ui.horizontal(|ui| {
                ui.label(egui::RichText::new(model::role_words(side.role)).strong());
                let header = user_text(ui, &mut self.labels, &side.label, c.muted);
                if let Some(detail) = &side.detail {
                    let labels = &mut self.labels;
                    header.on_hover_ui(|ui| {
                        user_text(ui, labels, detail, c.text);
                    });
                }
            });
            let Some((_, Some((src, side_view)))) =
                entry.views.iter_mut().find(|(r, _)| *r == side.role)
            else {
                let note = side.note.as_deref().unwrap_or("Nothing to show");
                col_ui.label(egui::RichText::new(note).color(c.muted));
                continue;
            };
            let range = model::side_range(view, current, side.role);
            if range.is_none() {
                src.mark(0..0);
            }
            if let Some(r) = &range
                && src.marked() != *r
            {
                src.mark(r.clone());
                let top = r.start.saturating_sub(2);
                side_view.scroll_to_line(top);
                let at = Pos {
                    line: r.start,
                    byte: 0,
                };
                side_view.set_selections(vec![ide_editor_view::Sel {
                    anchor: at,
                    head: at,
                    upstream: false,
                }]);
            }
            let name = model::side_name(side, path);
            let line_text = |l: usize| src.line(l).to_owned();
            let mut follow = false;
            let _ = text_view::show(
                &mut col_ui,
                &mut self.editor,
                side_view,
                src,
                &line_text,
                &name,
                MERGE_SLOT + i,
                &mut follow,
            );
        }
    }
}
