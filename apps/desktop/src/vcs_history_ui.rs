//! The version control history tab (NF-019): a repository's, folder's or
//! file's revisions in the editor area, with graph lanes when the provider
//! draws them, a filter, the selected revision's details and changed files
//! (opened in comparison tabs), and a file annotated as it was in a
//! revision. The core reads pages, lanes, details and annotations;
//! `model::vcs_history` keeps the selection and words the rows. Every
//! piece of text that comes from the repository is laid out by the editor
//! view (labels and text views), not by egui.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::documents::DocumentId;
use ide_core::vcs::history::{AnnotationState, DetailState, RevisionAnnotationState};
use ide_editor_view::View;
use ide_workbench::model::diff::Page as DiffPage;
use ide_workbench::model::explorer::change_mark;
use ide_workbench::model::shell::TabKey;
use ide_workbench::model::vcs_history::{self as model, AnnotatedText, Move};

use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::labels::Labels;
use crate::text_view;

/// Share of the tab's width the revision list takes.
const LIST_SHARE: f32 = 0.58;

/// What the history tabs keep in the app, by the core's view id.
#[derive(Default)]
pub(super) struct HistoryTabs {
    pub pages: model::Pages,
    /// The revision annotation shown in a tab, in place of its details.
    annotations: HashMap<u64, Annotated>,
    /// Labels of annotated documents, by the annotation's buffer
    /// revision and the minute they were worded in ("5 min ago").
    gutter: HashMap<DocumentId, Gutter>,
}

/// The annotation column of a document, worded.
struct Gutter {
    revision: u64,
    minute: i64,
    labels: Vec<model::AnnotationLabel>,
}

/// Share of the left panel's width the annotation column takes.
const GUTTER_SHARE: f32 = 0.8; // not a size: a share
/// Height of a label's row, in label heights, where a line is wrapped.
const ROW_SHARE: f32 = 1.5; // not a size: a ratio

/// A file as it was in a revision, with its labels.
struct Annotated {
    id: u64,
    title: String,
    text: Option<(AnnotatedText, View)>,
}

/// What the tab asks for.
enum Act {
    Select(usize),
    Filter,
    More,
    ShowChange(usize),
    CompareWithCurrent(PathBuf),
    Annotate(PathBuf),
    CloseAnnotation,
}

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// `path` relative to `root` where it is inside it.
fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// Paint `text` with the editor view's layout at `at`, at most `room`
/// wide; returns its width.
fn paint(
    ui: &egui::Ui,
    labels: &mut Labels,
    text: &str,
    color: egui::Color32,
    at: egui::Pos2,
    room: f32,
    mid: f32,
) -> f32 {
    let laid = labels.lay(ui.ctx(), text, color, room.max(0.0));
    let size = Labels::size(ui.ctx(), &laid);
    labels.paint(ui.painter(), egui::pos2(at.x, mid - size.y / 2.0), &laid);
    size.x
}

/// One accessible line of repository text, laid out by the editor view.
fn text_line(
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
    /// The labels the annotation column of `doc` shows, one per run.
    #[cfg(test)]
    pub(super) fn annotation_texts(&self, doc: DocumentId) -> Vec<String> {
        self.history_tabs
            .gutter
            .get(&doc)
            .map_or_else(Vec::new, |g| {
                g.labels
                    .iter()
                    .filter(|l| l.start)
                    .map(|l| l.text.clone())
                    .collect()
            })
    }

    /// The subject of the revision selected in history tab `id`.
    #[cfg(test)]
    pub(super) fn history_selected(&self, id: u64) -> Option<String> {
        let page = self.history_tabs.pages.get(id)?;
        let view = self.ide.vcs_history(id)?;
        (page.wanted.is_none())
            .then(|| view.revisions.get(page.selected).map(|r| r.subject.clone()))
            .flatten()
    }

    /// Whether a tab shows a revision annotation that has arrived.
    #[cfg(test)]
    pub(super) fn history_tabs_annotated(&self) -> bool {
        self.history_tabs.annotations.values().any(|a| {
            matches!(
                self.ide.vcs_revision_annotation(a.id),
                Some(ide_core::vcs::history::RevisionAnnotationState::Ready(_))
            )
        })
    }

    /// Open the history of `path` (a repository root: its whole history)
    /// in the editor area.
    pub(super) fn open_history(&mut self, path: &Path, is_dir: bool) -> Option<u64> {
        match self.ide.vcs_open_history(path, is_dir) {
            Ok(id) => {
                self.shell.open(TabKey::History(id));
                Some(id)
            }
            Err(e) => {
                self.notify(Notice::Warning(format!("Could not show history: {e}")));
                None
            }
        }
    }

    /// `vcs.history`: the history of the repository of the active
    /// document, else of the first repository.
    pub(super) fn show_repository_history(&mut self) {
        let path = self
            .active()
            .and_then(|d| self.ide.document(d))
            .map(|d| d.path.clone());
        let repos = self.ide.vcs_repositories();
        let root = path
            .as_ref()
            .and_then(|p| {
                repos
                    .iter()
                    .filter(|r| p.starts_with(&r.root))
                    .max_by_key(|r| r.root.components().count())
            })
            .or(repos.first())
            .map(|r| r.root.clone());
        match root {
            Some(root) => {
                self.open_history(&root, true);
            }
            None => self.notify(Notice::Info(
                "No repository here to show the history of.".into(),
            )),
        }
    }

    /// `vcs.annotate`: line annotations of the active document on or off.
    pub(super) fn toggle_annotations(&mut self) {
        let Some(doc) = self.active() else {
            return;
        };
        let on = self.ide.vcs_document_annotation(doc).is_none();
        if let Err(e) = self.ide.vcs_set_annotate(doc, on) {
            self.notify(Notice::Warning(format!("Could not annotate: {e}")));
        }
        if !on {
            self.history_tabs.gutter.remove(&doc);
        }
    }

    /// The width of the annotation column beside document `doc`, when its
    /// annotations are on.
    pub(super) fn annotation_width(&self, ui: &egui::Ui, doc: DocumentId) -> Option<f32> {
        self.ide.vcs_document_annotation(doc)?;
        Some((crate::style::tokens(ui.ctx()).sizes.left_panel * GUTTER_SHARE).round())
    }

    /// Paint the annotation column of `doc` in `strip`, beside the editor
    /// at `editor` (whose view in pane `pane` was just drawn): each run of
    /// lines from one origin is labelled on its first line. Hover shows the
    /// revision; a click opens the repository history at it.
    pub(super) fn annotation_column(
        &mut self,
        ui: &mut egui::Ui,
        doc: DocumentId,
        pane: usize,
        strip: egui::Rect,
        editor: egui::Rect,
    ) {
        let c = crate::style::colors(ui.ctx());
        let t = crate::style::tokens(ui.ctx());
        ui.painter().rect_filled(strip, 0.0, c.panel);
        let response = ui.interact(
            strip,
            egui::Id::unique(("sorite-annotations", doc, pane)),
            egui::Sense::click(),
        );
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, "Line annotations"));
        let annotation = match self.ide.vcs_document_annotation(doc) {
            Some(AnnotationState::Ready(a)) => a,
            Some(AnnotationState::Loading) => {
                let laid = self
                    .labels
                    .lay(ui.ctx(), "Annotating…", c.muted, strip.width());
                self.labels.paint(
                    ui.painter(),
                    strip.min + egui::vec2(t.spacing.s, t.spacing.xs),
                    &laid,
                );
                return;
            }
            Some(AnnotationState::Failed(e)) => {
                let text = format!("Could not annotate: {e}");
                let laid = self.labels.lay(ui.ctx(), &text, c.warning, strip.width());
                self.labels.paint(
                    ui.painter(),
                    strip.min + egui::vec2(t.spacing.s, t.spacing.xs),
                    &laid,
                );
                return;
            }
            None => return,
        };
        let now = now();
        let minute = now / 60;
        let stale = self
            .history_tabs
            .gutter
            .get(&doc)
            .is_none_or(|g| g.revision != annotation.revision || g.minute != minute);
        if stale {
            let labels = model::annotation_labels(&annotation.lines, &annotation.revisions, now);
            self.history_tabs.gutter.insert(
                doc,
                Gutter {
                    revision: annotation.revision,
                    minute,
                    labels,
                },
            );
        }
        let repo_root = annotation.repo_root.clone();
        let revisions: Vec<String> = annotation.revisions.iter().map(|r| r.id.clone()).collect();
        let Some(view) = self.views.get(&doc).and_then(|v| v.view(pane)) else {
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let origin = (editor.min.y * ppp).round();
        let rows: Vec<(usize, f32, f32)> = view
            .painted()
            .map(|(line, y, h)| (line, (origin + y) / ppp, h / ppp))
            .collect();
        let gutter = &self.history_tabs.gutter[&doc];
        let painter = ui.painter_at(strip);
        let room = strip.width() - 2.0 * t.spacing.s;
        let mut hovered = None;
        let pointer = response.hover_pos();
        for (i, &(line, top, h)) in rows.iter().enumerate() {
            let Some(label) = gutter.labels.get(line) else {
                continue;
            };
            if pointer.is_some_and(|p| p.y >= top && p.y < top + h) {
                hovered = Some(line);
            }
            if !label.start && i != 0 {
                continue;
            }
            if label.start && i != 0 {
                painter.hline(
                    strip.x_range(),
                    top,
                    egui::Stroke::new(t.shape.border, c.border),
                );
            }
            // The first painted line of a run carries its label, even
            // when the run started above.
            let text = if label.start {
                label.text.clone()
            } else {
                gutter.labels[..line]
                    .iter()
                    .rev()
                    .find(|l| l.start)
                    .map(|l| l.text.clone())
                    .unwrap_or_default()
            };
            if text.is_empty() {
                continue;
            }
            let color = match label.kind {
                model::LabelKind::Revision => c.muted,
                model::LabelKind::Uncommitted | model::LabelKind::Unsaved => c.warning,
            };
            let laid = self.labels.lay(ui.ctx(), &text, color, room);
            let size = Labels::size(ui.ctx(), &laid);
            let row = h.min(size.y * ROW_SHARE);
            let y = top + ((row - size.y) / 2.0).max(0.0);
            self.labels
                .paint(&painter, egui::pos2(strip.min.x + t.spacing.s, y), &laid);
        }
        let Some(line) = hovered else {
            return;
        };
        let gutter = &self.history_tabs.gutter[&doc];
        let Some(label) = gutter.labels.get(line) else {
            return;
        };
        let title = label.title.clone();
        let revision = label.revision.and_then(|i| revisions.get(i)).cloned();
        if !title.is_empty() {
            let labels = &mut self.labels;
            response.clone().on_hover_ui_at_pointer(|ui| {
                text_line(ui, labels, &title, c.text);
            });
        }
        if response.clicked()
            && let Some(rev) = revision
        {
            self.show_revision(&repo_root, rev);
        }
    }

    /// Open the history of the repository at `root` with `revision` chosen.
    pub(super) fn show_revision(&mut self, root: &Path, revision: String) {
        if let Some(id) = self.open_history(root, true) {
            self.history_tabs.pages.page(id).wanted = Some(revision);
        }
    }

    /// Close history tab `id` in `group`; the core closes the view when no
    /// group shows it.
    pub(super) fn close_history_tab(&mut self, group: usize, id: u64) {
        if !self.shell.close_tab(group, TabKey::History(id), None) {
            self.history_tabs.pages.forget(id);
            if let Some(a) = self.history_tabs.annotations.remove(&id) {
                self.ide.vcs_close_revision_annotation(a.id);
            }
            self.ide.vcs_close_history(id);
        }
    }

    /// A history tab's name and hover text.
    pub(super) fn history_tab_info(&self, id: u64) -> (String, String) {
        match self.ide.vcs_history(id) {
            Some(v) => (model::title(v), v.repo_root.display().to_string()),
            None => ("History".into(), "This history is closed".into()),
        }
    }

    /// The tab of history view `id` in editor group `pane`.
    pub(super) fn history_pane(&mut self, ui: &mut egui::Ui, id: u64, pane: usize) {
        let t = crate::style::tokens(ui.ctx());
        let c = crate::style::colors(ui.ctx());
        let Some(view) = self.ide.vcs_history(id) else {
            ui.label("This history is closed: the newest four stay open. Open it again.");
            return;
        };
        let title = model::title(view);
        let status = model::status(view);
        let repo_root = view.repo_root.clone();
        let count = view.revisions.len();
        let page = self.history_tabs.pages.page(id);
        page.settle(view);
        let selected = page.selected;
        let selected_id = view.revisions.get(selected).map(|r| r.id.clone());
        let mut act = None;

        // Header: what this is the history of, and the filter, on the
        // panel colour so the fields and the toggle show their extent.
        egui::Frame::new()
            .fill(c.panel)
            .inner_margin(egui::Margin::symmetric(
                t.spacing.m as i8,
                t.spacing.s as i8,
            ))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                // The title on its own line: the filters start at the
                // left whatever the title's width in the system's font.
                text_line(ui, &mut self.labels, &title, c.strong);
                ui.horizontal(|ui| {
                    let page = self.history_tabs.pages.page(id);
                    let text = ui.add(
                        egui::TextEdit::singleline(&mut page.text)
                            .hint_text("Message contains…")
                            .desired_width(t.sizes.left_panel * 0.8),
                    );
                    text.widget_info(|| {
                        WidgetInfo::labeled(Role::SearchInput, true, "Filter by message")
                    });
                    let author = ui.add(
                        egui::TextEdit::singleline(&mut page.author)
                            .hint_text("Author…")
                            .desired_width(t.sizes.left_panel * 0.6),
                    );
                    author.widget_info(|| {
                        WidgetInfo::labeled(Role::SearchInput, true, "Filter by author")
                    });
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (text.lost_focus() || author.lost_focus()) && enter {
                        act = Some(Act::Filter);
                    }
                    if ui.checkbox(&mut page.all, "All branches").changed() {
                        act = Some(Act::Filter);
                    }
                });
            });
        ui.separator();

        let rect = ui.available_rect_before_wrap();
        let list_w = (rect.width() * LIST_SHARE).round();
        let list_rect = egui::Rect::from_min_size(rect.min, egui::vec2(list_w, rect.height()));
        let detail_rect = egui::Rect::from_min_max(
            egui::pos2(list_rect.max.x + t.shape.border, rect.min.y),
            rect.max,
        );
        ui.painter().vline(
            list_rect.max.x,
            rect.y_range(),
            egui::Stroke::new(t.shape.border, c.border),
        );

        // The revisions.
        let mut list_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(list_rect)
                .id_salt(("history-list", pane))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        list_ui.set_clip_rect(list_rect.intersect(ui.clip_rect()));
        let row_h = t.sizes.row;
        let status_h = row_h;
        let scroll_h = (list_rect.height() - status_h).max(row_h);
        let reveal = std::mem::take(&mut self.history_tabs.pages.page(id).reveal);
        let view = self.ide.vcs_history(id).expect("checked above");
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("history-rows", pane, id))
            .max_height(scroll_h)
            .auto_shrink([false, false]);
        if reveal {
            let top = (selected as f32 * row_h - scroll_h / 2.0).max(0.0);
            area = area.vertical_scroll_offset(top);
        }
        let lanes = view.graph.as_deref().map_or(0, model::graph_lanes);
        let lane_w = (row_h * 0.5).round();
        let graph_w = lanes as f32 * lane_w;
        let now = now();
        let mut last_shown = 0;
        area.show_rows(&mut list_ui, row_h, count, |ui, rows| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for i in rows {
                last_shown = i;
                let r = &view.revisions[i];
                let when = model::format_time(r.time, now);
                let name = format!("{}, {}, {}, {}", r.subject, r.author, when, r.short_id);
                let row = components::tree_row(
                    ui,
                    egui::Id::unique(("sorite-history-row", id, i)),
                    row_h,
                    &name,
                    1,
                    None,
                    i == selected,
                    i == selected,
                );
                if reveal && i == selected {
                    row.response.request_focus();
                }
                let mid = row.rect.center().y;
                // Graph lanes.
                if let Some(g) = view.graph.as_ref().and_then(|g| g.get(i)) {
                    let (segments, node) = model::graph_segments(g);
                    let at = |(x, y): (f32, f32)| {
                        egui::pos2(
                            row.rect.left() + t.spacing.s + x * lane_w,
                            row.rect.top() + y * row.rect.height(),
                        )
                    };
                    let stroke = egui::Stroke::new(t.shape.border.max(1.5), c.accent);
                    for s in segments {
                        ui.painter().line_segment([at(s.from), at(s.to)], stroke);
                    }
                    ui.painter()
                        .circle_filled(at(node), lane_w / 4.0 + 1.0, c.accent);
                }
                let mut x = row.rect.left() + t.spacing.s + graph_w + t.spacing.s;
                let right = row.rect.right() - t.spacing.s;
                // Right-aligned: short id, time, author.
                let tail = format!("{}   {}   {}", r.author, when, r.short_id);
                let tail_laid = self.labels.lay(ui.ctx(), &tail, c.muted, list_w * 0.45);
                let tail_w = Labels::size(ui.ctx(), &tail_laid).x;
                let ts = Labels::size(ui.ctx(), &tail_laid);
                self.labels.paint(
                    ui.painter(),
                    egui::pos2(right - tail_w, mid - ts.y / 2.0),
                    &tail_laid,
                );
                let limit = right - tail_w - t.spacing.m;
                for b in &r.refs {
                    let text = model::ref_badge(b);
                    let w = paint(
                        ui,
                        &mut self.labels,
                        &text,
                        if b.current { c.accent } else { c.success },
                        egui::pos2(x, mid),
                        limit - x,
                        mid,
                    );
                    x += w + t.spacing.s;
                }
                paint(
                    ui,
                    &mut self.labels,
                    &r.subject,
                    c.text,
                    egui::pos2(x, mid),
                    limit - x,
                    mid,
                );
                match row.key {
                    Some(TreeKey::Down) => {
                        act =
                            model::move_selection(Move::Down, selected, count, 10).map(Act::Select);
                    }
                    Some(TreeKey::Up) => {
                        act = model::move_selection(Move::Up, selected, count, 10).map(Act::Select);
                    }
                    _ => {}
                }
                if row.response.clicked() {
                    act = Some(Act::Select(i));
                }
            }
        });
        if model::wants_more(view, last_shown.max(selected)) && act.is_none() {
            act = Some(Act::More);
        }
        let status_rect = egui::Rect::from_min_max(
            egui::pos2(list_rect.min.x, list_rect.max.y - status_h),
            list_rect.max,
        );
        let mut status_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(status_rect.shrink2(egui::vec2(t.spacing.s, 0.0)))
                .id_salt(("history-status", pane)),
        );
        status_ui
            .label(egui::RichText::new(&status).color(c.muted))
            .widget_info(|| WidgetInfo::labeled(Role::Status, true, &status));

        // The selected revision, or a file annotated at it.
        let mut detail_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(detail_rect.shrink(t.spacing.m))
                .id_salt(("history-detail", pane))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        detail_ui.set_clip_rect(detail_rect.intersect(ui.clip_rect()));
        if self.history_tabs.annotations.contains_key(&id) {
            self.revision_annotation(&mut detail_ui, id, pane, &mut act);
        } else if let Some(rev) = &selected_id {
            if self.ide.vcs_revision_detail(&repo_root, rev).is_none()
                && let Err(e) = self.ide.vcs_request_revision(&repo_root, rev)
            {
                detail_ui.label(egui::RichText::new(e).color(c.error));
            }
            self.revision_detail(&mut detail_ui, &repo_root, rev, &mut act);
        }

        if let Some(act) = act {
            self.history_act(id, &repo_root, selected_id.as_deref(), act);
        }
    }

    fn revision_detail(
        &mut self,
        ui: &mut egui::Ui,
        repo_root: &Path,
        revision: &str,
        act: &mut Option<Act>,
    ) {
        let c = crate::style::colors(ui.ctx());
        let t = crate::style::tokens(ui.ctx());
        let detail = match self.ide.vcs_revision_detail(repo_root, revision) {
            None | Some(DetailState::Loading) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading the revision…");
                });
                return;
            }
            Some(DetailState::Failed(why)) => {
                ui.label(egui::RichText::new(why).color(c.error));
                return;
            }
            Some(DetailState::Ready(d)) => d.as_ref().clone(),
        };
        egui::ScrollArea::vertical()
            .id_salt(("history-detail-scroll", revision))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let info = &detail.info;
                text_line(ui, &mut self.labels, &info.subject, c.strong);
                text_line(ui, &mut self.labels, &info.id, c.muted);
                let mut who = info.author.clone();
                if !info.email.is_empty() {
                    who.push_str(&format!(" <{}>", info.email));
                }
                who.push_str(&format!(" · {}", model::full_time(info.time)));
                if !detail.committer.is_empty() && detail.committer != info.author {
                    who.push_str(&format!(" · committed by {}", detail.committer));
                }
                if info.parents.len() > 1 {
                    who.push_str(&format!(" · merge of {} parents", info.parents.len()));
                }
                text_line(ui, &mut self.labels, &who, c.muted);
                if !info.refs.is_empty() {
                    let refs: Vec<String> = info.refs.iter().map(model::ref_badge).collect();
                    text_line(ui, &mut self.labels, &refs.join("  "), c.success);
                }
                ui.add_space(t.spacing.s);
                for line in detail.message.lines().take(200) {
                    text_line(ui, &mut self.labels, line, c.text);
                }
                if detail.message_truncated {
                    ui.label(egui::RichText::new("The message is longer.").color(c.muted));
                }
                ui.add_space(t.spacing.m);
                let n = detail.changes.len();
                let heading = format!(
                    "{n} changed file{}{}",
                    if n == 1 { "" } else { "s" },
                    if detail.changes_truncated {
                        " (more not shown)"
                    } else {
                        ""
                    }
                );
                ui.strong(heading);
                for (i, ch) in detail.changes.iter().enumerate() {
                    let (letter, words) = change_mark(ch.change.id());
                    let shown = match &ch.old_path {
                        Some(old) => format!(
                            "{letter}  {} to {}",
                            relative(old, repo_root),
                            relative(&ch.path, repo_root)
                        ),
                        None => format!("{letter}  {}", relative(&ch.path, repo_root)),
                    };
                    ui.horizontal(|ui| {
                        let name = format!("{}, {words}", relative(&ch.path, repo_root));
                        let r = text_line(ui, &mut self.labels, &shown, c.text);
                        r.on_hover_text(words);
                        if ui
                            .small_button("Show Change")
                            .on_hover_text(format!("Show the change to {name}"))
                            .clicked()
                        {
                            *act = Some(Act::ShowChange(i));
                        }
                        let deleted = ch.change.id() == "deleted";
                        if !deleted {
                            if ui.small_button("Compare with Current").clicked() {
                                *act = Some(Act::CompareWithCurrent(ch.path.clone()));
                            }
                            if ui.small_button("Annotate").clicked() {
                                *act = Some(Act::Annotate(ch.path.clone()));
                            }
                        }
                    });
                }
            });
    }

    fn revision_annotation(
        &mut self,
        ui: &mut egui::Ui,
        id: u64,
        pane: usize,
        act: &mut Option<Act>,
    ) {
        let c = crate::style::colors(ui.ctx());
        let Some(a) = self.history_tabs.annotations.get(&id) else {
            return;
        };
        let title = a.title.clone();
        ui.horizontal(|ui| {
            text_line(ui, &mut self.labels, &title, c.strong);
            if ui.button("Back to Details").clicked() {
                *act = Some(Act::CloseAnnotation);
            }
        });
        let a = self.history_tabs.annotations.get_mut(&id).expect("checked");
        match self.ide.vcs_revision_annotation(a.id) {
            None => {
                ui.label("This annotation is closed.");
            }
            Some(RevisionAnnotationState::Loading) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Annotating…");
                });
            }
            Some(RevisionAnnotationState::Failed(why)) => {
                ui.label(egui::RichText::new(why).color(c.error));
            }
            Some(RevisionAnnotationState::Ready(r)) => {
                if a.text.is_none() {
                    let labels =
                        model::revision_labels(&r.annotation.lines, &r.annotation.revisions, now());
                    let text =
                        AnnotatedText::new(&r.text, labels, c.muted.to_srgba_unmultiplied(), 1);
                    let mut view = text_view::new_view();
                    view.set_line_numbers(true);
                    a.text = Some((text, view));
                }
                let (text, view) = a.text.as_mut().expect("set above");
                let theme = ide_workbench::model::tokens::editor_theme(self.ide.theme());
                let ppp = ui.ctx().pixels_per_point();
                self.editor
                    .prepare(ppp, self.ide.fonts().editor_size, &theme);
                let line_text = |l: usize| text.line(l).to_owned();
                let mut follow = false;
                let _ = text_view::show(
                    ui,
                    &mut self.editor,
                    view,
                    text,
                    &line_text,
                    &format!("Annotation: {title}"),
                    pane,
                    &mut follow,
                );
            }
        }
    }

    fn history_act(&mut self, id: u64, repo_root: &Path, revision: Option<&str>, act: Act) {
        match act {
            Act::Select(i) => {
                let page = self.history_tabs.pages.page(id);
                page.selected = i;
                page.reveal = true;
            }
            Act::Filter => {
                let filter = self.history_tabs.pages.page(id).filter();
                if let Err(e) = self.ide.vcs_history_filter(id, filter) {
                    self.notify(Notice::Warning(e));
                }
            }
            Act::More => self.ide.vcs_history_more(id),
            Act::ShowChange(i) => {
                let Some(rev) = revision else {
                    return;
                };
                let path = match self.ide.vcs_revision_detail(repo_root, rev) {
                    Some(DetailState::Ready(d)) => d.changes.get(i).map(|c| c.path.clone()),
                    _ => None,
                };
                let short = self.short_id(id, rev);
                match self.ide.vcs_compare_revision_change(repo_root, rev, i) {
                    Ok(cmp) => {
                        let page =
                            DiffPage::fixed(path.unwrap_or_default(), format!("{short} change"));
                        self.show_fixed_comparison(cmp, page);
                    }
                    Err(e) => self.notify(Notice::Warning(format!("Could not compare: {e}"))),
                }
            }
            Act::CompareWithCurrent(path) => {
                let Some(rev) = revision else {
                    return;
                };
                let short = self.short_id(id, rev);
                match self.ide.vcs_compare_with_current(&path, rev) {
                    Ok(cmp) => {
                        let page = DiffPage::fixed(path, format!("{short} and current"));
                        self.show_fixed_comparison(cmp, page);
                    }
                    Err(e) => self.notify(Notice::Warning(format!("Could not compare: {e}"))),
                }
            }
            Act::Annotate(path) => {
                let Some(rev) = revision else {
                    return;
                };
                let short = self.short_id(id, rev);
                match self.ide.vcs_annotate_revision(&path, rev) {
                    Ok(a) => {
                        let title = format!("{} at {short}", relative(&path, repo_root));
                        if let Some(old) = self.history_tabs.annotations.insert(
                            id,
                            Annotated {
                                id: a,
                                title,
                                text: None,
                            },
                        ) {
                            self.ide.vcs_close_revision_annotation(old.id);
                        }
                    }
                    Err(e) => self.notify(Notice::Warning(format!("Could not annotate: {e}"))),
                }
            }
            Act::CloseAnnotation => {
                if let Some(a) = self.history_tabs.annotations.remove(&id) {
                    self.ide.vcs_close_revision_annotation(a.id);
                }
            }
        }
    }

    fn short_id(&self, id: u64, revision: &str) -> String {
        self.ide
            .vcs_history(id)
            .and_then(|v| v.revisions.iter().find(|r| r.id == revision))
            .map_or_else(
                || revision.chars().take(8).collect(),
                |r| r.short_id.clone(),
            )
    }
}
