//! Inspected artifacts in the editor area (Phase 3 021 to 025, adopted
//! natively after checkpoint B): a read-only tab per artifact, over
//! `model::artifacts` and the core's artifact store. The left column has
//! the summary, the tree and the symbols; the right one shows the chosen
//! virtual document, whose marked lines lead to another document or to
//! the source.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use ide_core::Notice;
use ide_core::artifacts::{
    ArtifactId, BuildProfile, Comparison, DocumentView, ListingKindInfo, VirtualDocument,
};
use ide_editor_view::{Pos, Sel, View};
use ide_workbench::model::artifacts::{self as model, DocumentSource, Follow, Pages};
use ide_workbench::model::images::below_another;
use ide_workbench::model::shell::TabKey;

use super::{Dialog, SoriteApp};
use crate::text_view;
use crate::workflows::{Picked, Picker};

/// The open document of one artifact tab, with its view (scroll,
/// selection) kept between frames.
pub(super) struct ShownText {
    key: String,
    doc: Arc<VirtualDocument>,
    source: DocumentSource,
    view: View,
}

/// What the artifact tabs keep in the app.
#[derive(Default)]
pub(super) struct ArtifactTabs {
    pub pages: Pages,
    texts: HashMap<ArtifactId, ShownText>,
    pub images: super::image_ui::Images,
    pub fonts: super::font_ui::Fonts,
}

/// A choice the artifact commands ask for.
pub(super) enum ArtifactChoice {
    /// Compare artifact `.0` with one of `.1` (older ones).
    CompareWith(ArtifactId, Vec<(ArtifactId, String)>),
    /// Make a listing of `.0`.
    Listing(PathBuf, Vec<(String, ListingKindInfo, BuildProfile)>),
}

impl ArtifactChoice {
    fn title(&self) -> &'static str {
        match self {
            Self::CompareWith(..) => "Compare With",
            Self::Listing(..) => "Show Compiler Listing",
        }
    }

    fn labels(&self) -> Vec<String> {
        match self {
            Self::CompareWith(_, others) => others.iter().map(|(_, n)| n.clone()).collect(),
            Self::Listing(_, kinds) => kinds.iter().map(|(l, ..)| l.clone()).collect(),
        }
    }
}

impl SoriteApp {
    /// The artifact of the active tab, if it shows one.
    fn active_artifact(&self) -> Option<ArtifactId> {
        self.shell.active_tab().and_then(TabKey::artifact)
    }

    /// Forget what a tab showed of an artifact that is made again.
    pub(super) fn forget_artifact_page(&mut self, id: ArtifactId) {
        self.artifact_tabs.pages.forget(id);
        self.artifact_tabs.texts.remove(&id);
    }

    /// Inspect `path` and show it in a tab.
    pub(super) fn inspect_artifact_path(&mut self, path: &Path) {
        match model::inspect(&mut self.ide, path) {
            Ok(id) => self.shell.open(TabKey::Artifact(id)),
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    /// Inspect Artifact: the selected file of the project tool window, the
    /// active editor's file, or a path typed in a dialog.
    pub(super) fn inspect_artifact_command(&mut self) {
        let path = self
            .active()
            .and_then(|d| self.ide.document(d))
            .filter(|d| !d.untitled)
            .map(|d| d.path.display().to_string())
            .unwrap_or_default();
        self.dialog = Some(Dialog::InspectArtifact { input: path });
    }

    /// Compare Artifacts…: the active artifact with another open one.
    pub(super) fn compare_artifacts_command(&mut self) {
        let Some(id) = self.active_artifact() else {
            self.notify(Notice::Info(
                "Open an inspected artifact first, then compare it with another.".into(),
            ));
            return;
        };
        let others = model::comparable(&self.ide, id);
        if others.is_empty() {
            self.notify(Notice::Info(
                "Inspect another artifact to compare this one with.".into(),
            ));
            return;
        }
        self.dialog = Some(Dialog::ArtifactChoice(
            ArtifactChoice::CompareWith(id, others),
            Picker::default(),
        ));
    }

    /// Cancel Artifact Inspection: the active artifact's work, else all.
    pub(super) fn cancel_artifacts_command(&mut self) {
        let any = match self.active_artifact() {
            Some(id) => self.ide.cancel_artifact(id),
            None => self.ide.cancel_artifacts(),
        };
        if !any {
            self.notify(Notice::Info("No artifact work is running.".into()));
        }
    }

    /// Show Compiler Listing…: the kinds the active file can have.
    pub(super) fn show_listing_command(&mut self) {
        let Some(path) = self
            .active()
            .and_then(|d| self.ide.document(d))
            .filter(|d| !d.untitled)
            .map(|d| d.path.clone())
        else {
            self.notify(Notice::Info(
                "Open a source file to see its compiler listing.".into(),
            ));
            return;
        };
        let choices = model::listing_choices(&self.ide, &path);
        if choices.is_empty() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            self.notify(Notice::Info(format!(
                "No installed language module makes listings of {}.",
                name.unwrap_or_default()
            )));
            return;
        }
        self.dialog = Some(Dialog::ArtifactChoice(
            ArtifactChoice::Listing(path, choices),
            Picker::default(),
        ));
    }

    /// The chooser of an artifact command; `Some` to keep it open.
    pub(super) fn artifact_choice_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        choice: ArtifactChoice,
        mut picker: Picker,
    ) -> Option<Dialog> {
        let labels = choice.labels();
        let filtered: Vec<usize> = (0..labels.len())
            .filter(|i| {
                picker.query.is_empty()
                    || ide_core::search::fuzzy_score(&picker.query, &labels[*i]).is_some()
            })
            .collect();
        let shown: Vec<String> = filtered.iter().map(|&i| labels[i].clone()).collect();
        let mut picked = Picked::Nothing;
        modal.show(ctx, |ui| {
            ui.set_width(crate::style::sizes(ui.ctx()).dialog);
            ui.strong(choice.title());
            picked = crate::workflows::picker(ui, &mut picker, "Filter", &shown);
        });
        match picked {
            Picked::Chosen(i) => {
                let i = filtered[i];
                match choice {
                    ArtifactChoice::CompareWith(id, others) => {
                        let page = self.artifact_tabs.pages.page(id);
                        model::compare(&self.ide, page, others[i].0, id);
                    }
                    ArtifactChoice::Listing(path, kinds) => {
                        let (_, kind, profile) = &kinds[i];
                        match model::listing(&mut self.ide, &path, kind, *profile) {
                            Ok(id) => {
                                // Asking again makes it again: show it anew.
                                self.forget_artifact_page(id);
                                self.shell.open(TabKey::Artifact(id));
                            }
                            Err(why) => self.notify(Notice::Warning(why)),
                        }
                    }
                }
                None
            }
            Picked::Cancelled => None,
            Picked::Nothing => Some(Dialog::ArtifactChoice(choice, picker)),
        }
    }

    /// Close the tab of artifact `id` in `group`; the core forgets the
    /// artifact when no group shows it.
    pub(super) fn close_artifact_tab(&mut self, group: usize, id: ArtifactId) {
        let key = TabKey::Artifact(id);
        let still_open = self.shell.close_tab(group, key, None);
        if !still_open {
            self.artifact_tabs.pages.forget(id);
            self.artifact_tabs.texts.remove(&id);
            self.ide.close_artifact(id);
        }
    }

    /// The tab of artifact `id` in editor group `pane`.
    pub(super) fn artifact_pane(&mut self, ui: &mut egui::Ui, id: ArtifactId, pane: usize) {
        self.artifact_tabs.pages.settle(&mut self.ide, id);
        let Some(entry) = self.ide.artifact(id) else {
            ui.label("This artifact is no longer open.");
            return;
        };
        let t = crate::style::tokens(ui.ctx());
        let c = crate::style::colors(ui.ctx());
        let name = entry.name.clone();
        let subtitle = model::subtitle(entry);
        let status = model::status(entry);
        let busy = entry.busy();
        let path = entry.path.clone();
        let inspection = entry.inspection().cloned();
        let shown = model::shown_document(entry, self.artifact_tabs.pages.page(id));
        let mut act: Option<PaneAct> = None;

        // Header: name, what read it, state, and the actions.
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(
                t.spacing.m as i8,
                t.spacing.s as i8,
            ))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(&name);
                    ui.label(egui::RichText::new("Read-only").color(c.muted));
                    if !subtitle.is_empty() {
                        ui.label(egui::RichText::new(&subtitle).color(c.muted));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if inspection.is_some()
                            && ui
                                .button("Compare With…")
                                .on_hover_text("Compare with another inspected artifact")
                                .clicked()
                        {
                            act = Some(PaneAct::Compare);
                        }
                        if busy && ui.button("Cancel").clicked() {
                            act = Some(PaneAct::Cancel);
                        }
                        if !busy && ui.button("Inspect Again").clicked() {
                            act = Some(PaneAct::Again);
                        }
                    });
                });
                if let Some(status) = &status {
                    ui.label(egui::RichText::new(status).color(c.warning));
                }
            });
        ui.separator();
        let page = self.artifact_tabs.pages.page(id).clone();
        if let Some((other, result)) = &page.comparison {
            let image = inspection.as_ref().is_some_and(|i| !i.pictures.is_empty());
            // The two are seen below.
            let font = inspection.as_ref().is_some_and(|i| !i.fonts.is_empty());
            comparison_block(ui, other, result, image, font, &mut act);
        }
        let Some(inspection) = inspection else {
            self.after_pane(id, act, &path);
            return;
        };

        let rect = ui.available_rect_before_wrap();
        let left_w =
            (rect.width() * LEFT_SHARE).clamp(t.sizes.left_panel * MIN_LEFT, t.sizes.left_panel);
        let left = egui::Rect::from_min_size(rect.min, egui::vec2(left_w, rect.height()));
        let image = !inspection.pictures.is_empty();
        let font = !inspection.fonts.is_empty();
        let inset = if image || font {
            t.spacing.s
        } else {
            t.shape.border
        };
        let right = egui::Rect::from_min_max(egui::pos2(left.max.x + inset, rect.min.y), rect.max);
        ui.painter().vline(
            left.max.x,
            rect.y_range(),
            egui::Stroke::new(t.shape.border, c.border),
        );

        // The left column: summary, warnings, filter, tree, symbols.
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left.shrink(t.spacing.s))
                .id_salt(("artifact-left", pane))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        left_ui.set_clip_rect(left.intersect(ui.clip_rect()));
        let mut filter = page.filter.clone();
        let label = left_ui.label("Filter");
        left_ui
            .add(egui::TextEdit::singleline(&mut filter).hint_text("Entries and symbols"))
            .labelled_by(label.id);
        if filter != page.filter {
            self.artifact_tabs.pages.page(id).filter = filter.clone();
        }
        egui::ScrollArea::vertical()
            .id_salt(("artifact-tree", pane))
            .auto_shrink([false, false])
            .show(&mut left_ui, |ui| {
                if !inspection.summary.is_empty() {
                    egui::CollapsingHeader::new("Summary")
                        .default_open(true)
                        .show(ui, |ui| {
                            egui::Grid::new(("artifact-summary", pane))
                                .num_columns(2)
                                .show(ui, |ui| {
                                    for (k, v) in &inspection.summary {
                                        ui.label(egui::RichText::new(k).color(c.muted));
                                        // The column may cut it off.
                                        ui.label(v).on_hover_text(v);
                                        ui.end_row();
                                    }
                                });
                        });
                }
                if !inspection.warnings.is_empty() {
                    egui::CollapsingHeader::new(format!(
                        "Warnings ({})",
                        inspection.warnings.len()
                    ))
                    // They are all there is to say of a file that could not
                    // be read further.
                    .default_open(
                        inspection.documents.is_empty()
                            && inspection.pictures.is_empty()
                            && inspection.fonts.is_empty(),
                    )
                    .show(ui, |ui| {
                        for w in &inspection.warnings {
                            ui.label(egui::RichText::new(w).color(c.warning));
                        }
                    });
                }
                let (rows, more) = model::rows(&inspection, &filter);
                egui::CollapsingHeader::new("Contents")
                    .default_open(true)
                    .show(ui, |ui| {
                        // Only the first row of the shown document is
                        // marked (a class's members share its document).
                        let mut marked = false;
                        for row in &rows {
                            ui.horizontal(|ui| {
                                ui.add_space(f32::from(row.depth) * t.sizes.indent);
                                let selected = !marked
                                    && row.document.is_some()
                                    && row.document == page.document;
                                marked |= selected;
                                let text = match &row.detail {
                                    Some(d) => format!("{}  {d}", row.label),
                                    None => row.label.clone(),
                                };
                                let response = ui.selectable_label(selected, text);
                                if let Some(w) = row.warning.as_ref().or(row.detail.as_ref()) {
                                    response.clone().on_hover_text(w.clone());
                                }
                                if response.clicked() {
                                    act = match (&row.document, &row.warning) {
                                        (Some(key), _) => Some(PaneAct::Open(key.clone())),
                                        (None, Some(w)) => Some(PaneAct::Notice(w.clone())),
                                        (None, None) => None,
                                    };
                                }
                            });
                        }
                        if more || inspection.truncated {
                            ui.label(
                                egui::RichText::new(
                                    "Not everything is listed: filter to find the rest.",
                                )
                                .color(c.muted),
                            );
                        }
                    });
                let symbols = model::symbols(&inspection, &filter);
                if !symbols.is_empty() {
                    egui::CollapsingHeader::new(format!("Symbols ({})", symbols.len()))
                        .default_open(!filter.is_empty())
                        .show(ui, |ui| {
                            for (index, name, kind) in &symbols {
                                if ui
                                    .selectable_label(false, format!("{name}  {kind}"))
                                    .clicked()
                                {
                                    act = Some(PaneAct::Symbol(*index));
                                }
                            }
                        });
                }
            });

        // The right column: the chosen document.
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(right)
                .id_salt(("artifact-right", pane))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        if image {
            if page.document.is_none() {
                self.picture_view(&mut right_ui, id, pane);
                ui.advance_cursor_after_rect(rect);
                self.after_pane(id, act, &path);
                return;
            }
            if right_ui.button("Show Picture").clicked() {
                act = Some(PaneAct::Picture);
            }
        }
        if font {
            if page.document.is_none() {
                self.font_view(&mut right_ui, id, pane);
                ui.advance_cursor_after_rect(rect);
                self.after_pane(id, act, &path);
                return;
            }
            if right_ui.button("Show Font").clicked() {
                act = Some(PaneAct::Picture);
            }
        }
        if let Some(notice) = &page.notice {
            right_ui.label(egui::RichText::new(notice).color(c.warning));
        }
        match shown {
            None => {
                right_ui.label(
                    egui::RichText::new("Choose an entry on the left to see it.").color(c.muted),
                );
            }
            Some(DocumentView::Loading) => {
                right_ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Making the document…");
                });
            }
            Some(DocumentView::Failed(why)) => {
                right_ui.label(egui::RichText::new(why).color(c.error));
            }
            Some(DocumentView::Ready(doc)) => {
                let key = page.document.clone().unwrap_or_default();
                let mark = c.accent.to_array();
                let texts = &mut self.artifact_tabs.texts;
                let fresh = texts
                    .get(&id)
                    .is_none_or(|s| s.key != key || !Arc::ptr_eq(&s.doc, &doc));
                if fresh {
                    let mut view = text_view::new_view();
                    view.set_line_numbers(true);
                    texts.insert(
                        id,
                        ShownText {
                            key,
                            doc: doc.clone(),
                            source: DocumentSource::new(doc.clone(), mark),
                            view,
                        },
                    );
                }
                let shown = texts.get_mut(&id).expect("inserted above");
                if let Some(line) = page.reveal {
                    let line = (line as usize).saturating_sub(1);
                    shown
                        .view
                        .set_selections(vec![Sel::new(Pos::new(line, 0), Pos::new(line, 0))]);
                    shown
                        .view
                        .scroll_to_line(line.saturating_sub(SCROLL_CONTEXT));
                    self.artifact_tabs.pages.page(id).reveal = None;
                }
                let notes = model::document_notes(&doc);
                right_ui.horizontal(|ui| {
                    ui.strong(&notes[0]);
                    if !doc.mappings.is_empty() && ui.button("Follow Line").clicked() {
                        let line = shown.view.selections()[0].head.line;
                        act = Some(PaneAct::Follow(line as u32 + 1));
                    }
                });
                for note in &notes[1..] {
                    right_ui.label(egui::RichText::new(note).color(c.muted));
                }
                let ppp = right_ui.ctx().pixels_per_point();
                let theme = ide_workbench::model::tokens::editor_theme(self.ide.theme());
                let font_size = self.ide.fonts().editor_size;
                self.editor.prepare(ppp, font_size, &theme);
                let text_rect = right_ui.available_rect_before_wrap();
                let source = &shown.source;
                let line_text = |i: usize| source.line(i).to_owned();
                let mut follow_end = false;
                let _ = text_view::show(
                    &mut right_ui,
                    &mut self.editor,
                    &mut shown.view,
                    source,
                    &line_text,
                    &format!("Artifact: {}", doc.title),
                    pane,
                    &mut follow_end,
                );
                let double = right_ui.input(|i| {
                    i.pointer
                        .button_double_clicked(egui::PointerButton::Primary)
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|p| text_rect.contains(p))
                });
                if double && !doc.mappings.is_empty() {
                    let line = shown.view.selections()[0].head.line;
                    act = Some(PaneAct::Follow(line as u32 + 1));
                }
            }
        }
        ui.advance_cursor_after_rect(rect);
        self.after_pane(id, act, &path);
    }

    fn after_pane(&mut self, id: ArtifactId, act: Option<PaneAct>, path: &Path) {
        let Some(act) = act else {
            return;
        };
        let page = self.artifact_tabs.pages.page(id);
        let followed = match act {
            PaneAct::Open(key) => {
                model::open_document(&mut self.ide, page, id, &key);
                None
            }
            PaneAct::Notice(why) => {
                page.notice = Some(why);
                None
            }
            PaneAct::Symbol(index) => Some(model::follow_symbol(&mut self.ide, page, id, index)),
            PaneAct::Follow(line) => Some(model::follow(&mut self.ide, page, id, line)),
            PaneAct::Cancel => {
                self.ide.cancel_artifact(id);
                None
            }
            PaneAct::Again => {
                // A new inspection of the same file replaces this tab.
                match model::inspect(&mut self.ide, path) {
                    Ok(new) if new != id => {
                        let group = self.shell.groups.active;
                        self.shell.open(TabKey::Artifact(new));
                        self.close_artifact_tab(group, id);
                    }
                    Ok(_) => {
                        self.artifact_tabs.pages.forget(id);
                        self.artifact_tabs.texts.remove(&id);
                    }
                    Err(why) => self.notify(Notice::Warning(why)),
                }
                None
            }
            PaneAct::Compare => {
                self.compare_artifacts_command();
                None
            }
            PaneAct::Picture => {
                page.document = None;
                None
            }
            PaneAct::CloseComparison => {
                page.comparison = None;
                page.look.against = None;
                None
            }
        };
        if let Some(Follow::Source(path, line)) = followed {
            match self.ide.open_file(&path) {
                Ok(doc) => {
                    self.show_document(doc);
                    self.ide.go_to_line(doc, line as usize, None);
                    self.views.entry(doc).or_default().scroll_to_caret = true;
                }
                Err(err) => self.notify(Notice::Error(err.to_string())),
            }
        }
    }
}

/// Share of the tab's width the left column takes.
const LEFT_SHARE: f32 = 0.32; // not a size: a share
/// The left column is at least this share of the left dock's width.
const MIN_LEFT: f32 = 0.75; // not a size: a share
/// Lines kept above a revealed line.
const SCROLL_CONTEXT: usize = 3;

/// What the person did in an artifact tab.
enum PaneAct {
    Open(String),
    Notice(String),
    Symbol(usize),
    Follow(u32),
    Cancel,
    Again,
    Compare,
    CloseComparison,
    /// Back from a document of an image to its picture.
    Picture,
}

/// The differences from another artifact, above the columns.
fn comparison_block(
    ui: &mut egui::Ui,
    other: &str,
    result: &Result<Comparison, String>,
    image: bool,
    short: bool,
    act: &mut Option<PaneAct>,
) {
    let c = crate::style::colors(ui.ctx());
    let t = crate::style::tokens(ui.ctx());
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(
            t.spacing.m as i8,
            t.spacing.s as i8,
        ))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Compared with {other}"));
                if ui.button("Close Comparison").clicked() {
                    *act = Some(PaneAct::CloseComparison);
                }
            });
            match result {
                Err(why) => {
                    ui.label(egui::RichText::new(why).color(c.error));
                }
                Ok(cmp) => {
                    if cmp.added.is_empty()
                        && cmp.removed.is_empty()
                        && cmp.changed.is_empty()
                        && cmp.summary.is_empty()
                    {
                        // The pixels are compared below.
                        ui.label(if image {
                            "Size, colours and metadata are the same."
                        } else {
                            "No differences."
                        });
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("artifact-comparison")
                        .max_height(if short {
                            t.sizes.list_short / 2.0
                        } else {
                            t.sizes.list_short
                        })
                        .show(ui, |ui| {
                            let shown = |v: &str| {
                                if v.is_empty() {
                                    "(none)".to_owned()
                                } else {
                                    v.to_owned()
                                }
                            };
                            let listed = |list: &[String]| -> Vec<String> {
                                let below = |p: &str| image && below_another(list, p);
                                list.iter().filter(|p| !below(p)).cloned().collect()
                            };
                            for (name, old, new) in &cmp.summary {
                                ui.label(format!("{name}: {} to {}", shown(old), shown(new)));
                            }
                            for p in listed(&cmp.added) {
                                ui.label(egui::RichText::new(format!("+ {p}")).color(c.success));
                            }
                            for p in listed(&cmp.removed) {
                                ui.label(egui::RichText::new(format!("- {p}")).color(c.error));
                            }
                            for (p, old, new) in &cmp.changed {
                                ui.label(format!("~ {p}: {old} to {new}"));
                            }
                            if cmp.truncated {
                                ui.label(
                                    egui::RichText::new("More differences are not listed.")
                                        .color(c.muted),
                                );
                            }
                        });
                }
            }
        });
    ui.separator();
}
